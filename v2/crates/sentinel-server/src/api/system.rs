//! System health: `GET /api/v2/system/health` (task D10) and its last 24
//! hours, for the System health page. Needs `settings.manage`. Developer notes:
//! `v2/docs/dev/self-monitoring.md`.

use axum::extract::State;
use axum::routing::{get, post};
use axum::{Json, Router};

use super::auth::Caller;
use super::status::{GraphSeries, GraphView};
use super::{ApiError, AppState};
use crate::access::Permission;
use crate::health::{self, SystemHealth};
use crate::heartbeat::{self, Heartbeat, HeartbeatError};
use sentinel_notify::Outbound;
use sentinel_probes::names::ExactNames;
use sentinel_store::metrics::{self, Resolution};

/// The `/api/v2/system` routes.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/health", get(read))
        .route("/health/history", get(history))
        .route("/heartbeat", post(heartbeat))
}

/// How Sentinel itself is doing: rates, each part's state and storage.
#[utoipa::path(
    get, path = "/api/v2/system/health", tag = "system",
    responses(
        (status = 200, description = "System health", body = SystemHealth),
        (status = 403, description = "Needs Manage settings", body = super::ErrorBody),
    )
)]
pub async fn read(State(state): State<AppState>, user: Caller) -> Result<Json<SystemHealth>, ApiError> {
    user.require(Permission::SettingsManage)?;
    let h = health::snapshot(&state.store, state.checks.as_ref(), state.push.ingest.as_ref())
        .await
        .map_err(ApiError::internal)?;
    Ok(Json(h))
}

/// Sends a heartbeat to the saved address now, as a test; it counts there
/// like any other.
#[utoipa::path(
    post, path = "/api/v2/system/heartbeat", tag = "system",
    responses(
        (status = 200, description = "It arrived", body = Heartbeat),
        (status = 403, description = "Needs Manage settings", body = super::ErrorBody),
        (status = 409, description = "It did not, and why", body = super::ErrorBody),
    )
)]
pub async fn heartbeat(State(state): State<AppState>, user: Caller) -> Result<Json<Heartbeat>, ApiError> {
    user.require(Permission::SettingsManage)?;
    let out = Outbound::new(ExactNames).map_err(ApiError::internal)?;
    match heartbeat::send(&state.settings, &out).await {
        Ok(()) => Ok(Json(heartbeat::status(true))),
        Err(HeartbeatError::Settings(e)) => Err(ApiError::internal(e)),
        Err(e) => Err(ApiError::Conflict(e.to_string())),
    }
}

/// The machine's processor, memory and disk use over the last 24 hours, in
/// 5-minute averages.
#[utoipa::path(
    get, path = "/api/v2/system/health/history", tag = "system",
    responses(
        (status = 200, description = "Recent measurements", body = GraphView),
        (status = 403, description = "Needs Manage settings", body = super::ErrorBody),
    )
)]
pub async fn history(State(state): State<AppState>, user: Caller) -> Result<Json<GraphView>, ApiError> {
    user.require(Permission::SettingsManage)?;
    let to = health::now();
    let from = to - 86_400;
    let mut series = Vec::new();
    let host = state
        .store
        .setting(health::HOST_SETTING)
        .await
        .map_err(ApiError::internal)?;
    if let Some(host) = host.and_then(|v| v.as_i64()) {
        let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
        for name in health::DRAWN {
            let found = sentinel_store::health::series_of(&mut conn, host, name)
                .await
                .map_err(ApiError::internal)?;
            let Some((id, unit)) = found else { continue };
            let points = metrics::read(&mut conn, id, from, to + 1, Resolution::FiveMinutes)
                .await
                .map_err(ApiError::internal)?;
            series.push(GraphSeries {
                metric: (*name).to_owned(),
                instance: String::new(),
                unit,
                points: points.into_iter().map(|b| (b.at, b.avg)).collect(),
            });
        }
    }
    Ok(Json(GraphView { from, to, series }))
}
