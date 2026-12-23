//! `/api/v2/hosts/{id}/tools/*`: ping and traceroute from the Sentinel
//! server to a host. They need `tools.use` on the host, only ever go to
//! the address or DNS name stored on it (never to one from the request),
//! run a few at a time and are written to the audit log. Developer notes:
//! `v2/docs/dev/host-pages.md`.

use std::net::IpAddr;
use std::time::Duration;

use axum::extract::{Path, State};
use axum::routing::post;
use axum::{Json, Router};
use sentinel_probes::icmp::{PingOptions, Pinger};
use sentinel_probes::trace::{TraceOptions, trace};
use sentinel_store::audit::{AuditEvent, Outcome};
use serde::Serialize;
use serde_json::json;
use tokio::sync::{Semaphore, SemaphorePermit};
use utoipa::ToSchema;

use super::auth::Caller;
use super::{ApiError, AppState};
use crate::access::Permission;
use crate::hosts::Hosts;

/// Tools running at once, for everyone together.
static SLOTS: Semaphore = Semaphore::const_new(4);

/// Routes nested under `/api/v2/hosts`.
pub fn host_routes() -> Router<AppState> {
    Router::new()
        .route("/{id}/tools/ping", post(ping))
        .route("/{id}/tools/traceroute", post(traceroute))
}

/// A ping's result.
#[derive(Debug, Serialize, ToSchema)]
pub struct PingReply {
    /// The address pinged.
    pub address: String,
    /// Packets sent.
    pub sent: u8,
    /// Packets answered.
    pub received: u8,
    /// Packets lost, in percent.
    pub loss_pct: f64,
    /// Fastest answer (ms); null when nothing came back.
    pub min_ms: Option<f64>,
    /// Average (ms).
    pub avg_ms: Option<f64>,
    /// Slowest answer (ms).
    pub max_ms: Option<f64>,
}

/// One step of a path.
#[derive(Debug, Serialize, ToSchema)]
pub struct HopView {
    /// 1 for the first router.
    pub number: u8,
    /// Who answered; null when nobody did.
    pub address: Option<String>,
    /// Each answer's round-trip time (ms).
    pub times_ms: Vec<f64>,
}

/// A traceroute's result.
#[derive(Debug, Serialize, ToSchema)]
pub struct TracerouteReply {
    /// The address traced.
    pub address: String,
    /// The host itself answered.
    pub reached: bool,
    /// The steps, in order.
    pub hops: Vec<HopView>,
}

/// Checks the permission, finds the host's address, takes a slot and writes
/// the audit entry.
async fn start(
    state: &AppState,
    caller: &Caller,
    id: i64,
    action: &str,
) -> Result<(IpAddr, SemaphorePermit<'static>), ApiError> {
    caller
        .require_on_host(&state.store, Permission::ToolsUse, id)
        .await?;
    let host = Hosts::new(state.store.clone())
        .get(&caller.access.scope, id)
        .await
        .map_err(ApiError::internal)?;
    let target = host
        .address
        .or(host.dns_name)
        .ok_or_else(|| ApiError::Conflict("The host has no address or DNS name.".to_owned()))?;
    let slot = SLOTS.try_acquire().map_err(|_| {
        ApiError::Unavailable("Other tools are still running. Try again in a few seconds.".to_owned())
    })?;
    state
        .store
        .audit(
            &caller.actor(),
            &caller.origin(),
            &AuditEvent {
                action,
                outcome: Outcome::Success,
                target: Some(("host", &id.to_string())),
                detail: json!({ "to": target }),
            },
        )
        .await
        .map_err(ApiError::internal)?;
    let address = sentinel_probes::resolve(&target, Duration::from_secs(5))
        .await
        .map_err(|e| ApiError::Conflict(format!("{e}.")))?;
    Ok((address, slot))
}

/// Pings the host from the Sentinel server.
#[utoipa::path(
    post, path = "/api/v2/hosts/{id}/tools/ping", tag = "hosts",
    params(("id" = i64, Path, description = "Host id")),
    responses(
        (status = 200, description = "What came back", body = PingReply),
        (status = 403, description = "Needs tools.use", body = super::ErrorBody),
        (status = 404, description = "No such host", body = super::ErrorBody),
        (status = 409, description = "No address, or its name was not found", body = super::ErrorBody),
        (status = 503, description = "Too many tools running, or pings are not allowed", body = super::ErrorBody),
    )
)]
pub async fn ping(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<Json<PingReply>, ApiError> {
    let (address, _slot) = start(&state, &caller, id, "tools.ping").await?;
    let r = Pinger::new()
        .ping(address, PingOptions::default())
        .await
        .map_err(|e| ApiError::Unavailable(e.to_string()))?;
    Ok(Json(PingReply {
        address: address.to_string(),
        sent: r.sent,
        received: r.received,
        loss_pct: r.loss_pct(),
        min_ms: r.min(),
        avg_ms: r.avg(),
        max_ms: r.max(),
    }))
}

/// Traces the path from the Sentinel server to the host.
#[utoipa::path(
    post, path = "/api/v2/hosts/{id}/tools/traceroute", tag = "hosts",
    params(("id" = i64, Path, description = "Host id")),
    responses(
        (status = 200, description = "The path", body = TracerouteReply),
        (status = 403, description = "Needs tools.use", body = super::ErrorBody),
        (status = 404, description = "No such host", body = super::ErrorBody),
        (status = 409, description = "No address, or its name was not found", body = super::ErrorBody),
        (status = 503, description = "Too many tools running, or the packets could not be sent", body = super::ErrorBody),
    )
)]
pub async fn traceroute(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<Json<TracerouteReply>, ApiError> {
    let (address, _slot) = start(&state, &caller, id, "tools.traceroute").await?;
    let r = trace(address, TraceOptions::default())
        .await
        .map_err(|e| ApiError::Unavailable(format!("The trace could not be sent: {e}.")))?;
    Ok(Json(TracerouteReply {
        address: address.to_string(),
        reached: r.reached,
        hops: r
            .hops
            .into_iter()
            .map(|h| HopView {
                number: h.number,
                address: h.address.map(|a| a.to_string()),
                times_ms: h.times_ms,
            })
            .collect(),
    }))
}
