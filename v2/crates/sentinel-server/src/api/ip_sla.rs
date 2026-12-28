//! `GET /api/v2/hosts/{id}/ip-sla` and `/qos` (phase 4, F8): what a Cisco
//! device measures itself, and its QoS classes. Checks of them are added
//! through its offers. Developer notes: `v2/docs/dev/ip-sla-and-qos.md`.

use axum::extract::{Path, State};
use axum::routing::get;
use axum::{Json, Router};
use sentinel_store::{hosts, ip_sla};
use serde::Serialize;
use sqlx::PgConnection;
use utoipa::ToSchema;

use super::auth::Caller;
use super::{ApiError, AppState};

/// Routes of one host.
pub fn host_routes() -> Router<AppState> {
    Router::new()
        .route("/{id}/ip-sla", get(operations))
        .route("/{id}/qos", get(classes))
}

/// An IP SLA operation of a Cisco device.
#[derive(Debug, Serialize, ToSchema)]
pub struct SlaOperation {
    /// Its tag, or `Operation 10` (untrusted text); also `instance` in its
    /// offers.
    pub name: String,
    /// How its last run went, in words: `OK`, `No answer in time`.
    pub says: String,
    /// When that was read (Unix seconds).
    pub at: i64,
    /// What it does, such as `Ping` or `UDP jitter`.
    pub kind: Option<String>,
    /// Address or URL it goes to (untrusted text).
    pub target: Option<String>,
    /// Every how many seconds it runs.
    pub every_seconds: Option<i64>,
    /// How long the answer took, in ms.
    pub rtt_ms: Option<f64>,
    /// How much that varies, in ms.
    pub jitter_ms: Option<f64>,
    /// Lost packets, in percent.
    pub loss_pct: Option<f64>,
    /// How good a call would sound, from 1 (bad) to 5.
    pub mos: Option<f64>,
    /// The check of it; null when nobody is told when it fails.
    pub service_id: Option<i64>,
    /// `enabled`, `disabled` or `paused`.
    pub service_state: Option<String>,
    /// Since when it is like this (Unix seconds); only with a check.
    pub since: Option<i64>,
    /// `rtt_ms` over the last 24 hours: Unix seconds, ms.
    pub day: Vec<(i64, f64)>,
}

/// A QoS class on a port.
#[derive(Debug, Serialize, ToSchema)]
pub struct QosClass {
    /// Its `instance` in the offers of the host.
    pub instance: String,
    /// The port, as the device calls it.
    pub port: String,
    /// The port in Sentinel.
    pub port_id: Option<i64>,
    /// Its description on the device (untrusted text).
    pub description: Option<String>,
    /// `in` or `out`.
    pub direction: String,
    /// The class, with those it is in: `shaped / voice` (untrusted text).
    pub class: String,
    /// What wants to go through, in bits per second.
    pub bps: Option<f64>,
    /// How much of that is dropped, in percent.
    pub dropped_pct: Option<f64>,
    /// The check of its drops; null when nobody is told.
    pub service_id: Option<i64>,
    /// `enabled`, `disabled` or `paused`.
    pub service_state: Option<String>,
    /// What the check says, such as `WARNING`.
    pub status: Option<String>,
    /// `bps` over the last 24 hours: Unix seconds, bits per second.
    pub day: Vec<(i64, f64)>,
}

/// The QoS classes of a device.
#[derive(Debug, Serialize, ToSchema)]
pub struct Qos {
    /// By port.
    pub classes: Vec<QosClass>,
    /// The device has more of them than Sentinel reads.
    pub more: bool,
}

async fn seen(conn: &mut PgConnection, caller: &Caller, id: i64) -> Result<(), ApiError> {
    hosts::get(conn, id, false)
        .await
        .map_err(ApiError::internal)?
        .filter(|h| caller.access.scope.sees_folder(h.folder_id))
        .map(|_| ())
        .ok_or_else(|| ApiError::NotFound("The host was not found.".to_owned()))
}

fn day_of(all: &[ip_sla::Point], instance: &str) -> Vec<(i64, f64)> {
    all.iter()
        .filter(|p| p.instance == instance)
        .map(|p| (p.at, p.value))
        .collect()
}

/// The IP SLA operations of a Cisco device. Empty for other devices.
#[utoipa::path(get, path = "/api/v2/hosts/{id}/ip-sla", tag = "devices",
    params(("id" = i64, Path, description = "Host id")),
    responses((status = 200, body = Vec<SlaOperation>), (status = 404, body = super::ErrorBody)))]
pub async fn operations(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<Json<Vec<SlaOperation>>, ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    seen(&mut conn, &caller, id).await?;
    let all = ip_sla::operations(&mut conn, id)
        .await
        .map_err(ApiError::internal)?;
    if all.is_empty() {
        return Ok(Json(Vec::new()));
    }
    let day = ip_sla::day(&mut conn, id, "sla_rtt")
        .await
        .map_err(ApiError::internal)?;
    let view = |o: ip_sla::Operation| SlaOperation {
        day: day_of(&day, &o.name),
        name: o.name,
        says: o.word,
        at: o.at,
        kind: o.kind,
        target: o.target,
        every_seconds: o.every.and_then(|e| e.parse().ok()),
        rtt_ms: o.rtt,
        jitter_ms: o.jitter,
        loss_pct: o.loss,
        mos: o.mos,
        service_id: o.service_id,
        service_state: o.service_state,
        since: o.since.filter(|_| o.status.is_some()),
    };
    Ok(Json(all.into_iter().map(view).collect()))
}

/// The QoS classes on the ports of a Cisco device, with what they drop.
/// Empty for other devices.
#[utoipa::path(get, path = "/api/v2/hosts/{id}/qos", tag = "devices",
    params(("id" = i64, Path, description = "Host id")),
    responses((status = 200, body = Qos), (status = 404, body = super::ErrorBody)))]
pub async fn classes(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<Json<Qos>, ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    seen(&mut conn, &caller, id).await?;
    let all = ip_sla::classes(&mut conn, id).await.map_err(ApiError::internal)?;
    if all.is_empty() {
        return Ok(Json(Qos {
            classes: Vec::new(),
            more: false,
        }));
    }
    let more = ip_sla::left_out(&mut conn, id)
        .await
        .map_err(ApiError::internal)?;
    let day = ip_sla::day(&mut conn, id, "qos_offered")
        .await
        .map_err(ApiError::internal)?;
    let view = |c: ip_sla::Class| QosClass {
        day: day_of(&day, &c.instance),
        instance: c.instance,
        port: c.port,
        port_id: c.port_id,
        description: c.description.filter(|d| !d.is_empty()),
        direction: c.way,
        class: c.class,
        bps: c.bps,
        dropped_pct: c.dropped,
        service_id: c.service_id,
        service_state: c.service_state,
        status: c.status,
    };
    Ok(Json(Qos {
        classes: all.into_iter().map(view).collect(),
        more,
    }))
}
