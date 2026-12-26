//! `/api/v2/hosts/{id}/tools/*`: ping and traceroute from the Sentinel
//! server to a host, for the buttons on its page. They need `tools.use` on
//! the host, only ever go to the address or DNS name stored on it (never to
//! one from the request), and are runs like all others (`net_tools`).
//! Developer notes: `v2/docs/dev/network-tools.md`.

use axum::extract::{Path, State};
use axum::routing::post;
use axum::{Json, Router};
use serde::Serialize;
use utoipa::ToSchema;

use super::auth::Caller;
use super::net_tools::{ToolAsk, begin};
use super::{ApiError, AppState};
use crate::access::Permission;
use crate::hosts::Hosts;
use crate::tools::found::Found;
use crate::tools::job::{Options, Tool};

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

/// Runs a tool on the host's own address or DNS name and waits for its end.
async fn run(
    state: &AppState,
    caller: &Caller,
    id: i64,
    tool: Tool,
    options: Options,
) -> Result<(String, Found), ApiError> {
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
    let ask = ToolAsk {
        tool,
        target: target.clone(),
        options,
        from: None,
    };
    let (_, end) = begin(state, caller, &ask).await.map_err(|e| match e {
        ApiError::Validation(why) => ApiError::Conflict(why.into_values().next().unwrap_or_default()),
        e => e,
    })?;
    let end = end
        .await
        .map_err(|_| ApiError::Unavailable("Sentinel is stopping.".to_owned()))?;
    match end.error {
        Some(e) => Err(ApiError::Unavailable(e)),
        None => Ok((target, end.found)),
    }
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
    let options = Options {
        count: Some(5),
        every_ms: Some(200),
        ..Options::default()
    };
    let (address, found) = run(&state, &caller, id, Tool::Ping, options).await?;
    let Found::Ping { answers, .. } = found else {
        return Err(ApiError::internal("a ping found something else"));
    };
    let times: Vec<f64> = answers.iter().filter_map(|a| a.ms).collect();
    let (sent, received) = (answers.len(), times.len());
    Ok(Json(PingReply {
        address,
        sent: u8::try_from(sent).unwrap_or(u8::MAX),
        received: u8::try_from(received).unwrap_or(u8::MAX),
        loss_pct: (sent - received) as f64 * 100.0 / sent.max(1) as f64,
        min_ms: times.iter().copied().reduce(f64::min),
        avg_ms: (received > 0).then(|| times.iter().sum::<f64>() / received as f64),
        max_ms: times.iter().copied().reduce(f64::max),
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
    let (address, found) = run(&state, &caller, id, Tool::Traceroute, Options::default()).await?;
    let Found::Path { reached, steps, .. } = found else {
        return Err(ApiError::internal("a traceroute found something else"));
    };
    Ok(Json(TracerouteReply {
        address,
        reached,
        hops: steps
            .into_iter()
            .map(|s| HopView {
                number: s.number,
                address: s.addresses.into_iter().next(),
                times_ms: s.times_ms.into_iter().flatten().collect(),
            })
            .collect(),
    }))
}
