//! System health: `GET /api/v2/system/health` (task D10) and its last 24
//! hours, for the System health page. Needs `settings.manage`. Developer notes:
//! `v2/docs/dev/self-monitoring.md`.

use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Serialize;
use utoipa::ToSchema;

use super::auth::Caller;
use super::status::{GraphSeries, GraphView};
use super::{ApiError, AppState, backups};
use crate::access::Permission;
use crate::backups::update::{self, NotStarted};
use crate::health::{self, SystemHealth};
use crate::heartbeat::{self, Heartbeat, HeartbeatError};
use crate::updates::{self, Build, Found, Sources};
use sentinel_notify::Outbound;
use sentinel_probes::names::ExactNames;
use sentinel_store::metrics::{self, Resolution};

/// The `/api/v2/system` routes.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/health", get(read))
        .route("/health/history", get(history))
        .route("/heartbeat", post(heartbeat))
        .route("/about", get(about))
        .route("/updates/check", post(check_updates))
        .route("/update", post(update_now))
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

/// Which Sentinel this is.
#[derive(Debug, Serialize, ToSchema)]
pub struct About {
    /// Its version.
    pub version: &'static str,
    /// The build that runs; `null` when somebody built it themselves.
    pub build: Option<Build>,
    /// Seconds since it started.
    pub uptime_seconds: u64,
    /// PostgreSQL's version.
    pub postgres: String,
    /// TimescaleDB's version.
    pub timescale: String,
    /// Whether there is a newer one; `null` without *Manage settings*.
    pub updates: Option<Updates>,
}

/// The looking for a newer Sentinel.
#[derive(Debug, Serialize, ToSchema)]
pub struct Updates {
    /// It looks by itself, once a day.
    pub look: bool,
    /// What the last look found.
    #[serde(flatten)]
    pub found: Found,
    /// Whether it can be updated from here; `false` when the service of the
    /// machine that does so is not there. `null` when you may not.
    pub button: Option<bool>,
    /// The update that is under way, or the last one.
    pub progress: Option<update::Progress>,
}

/// Which Sentinel this is, and with *Manage settings* whether there is a newer one.
#[utoipa::path(
    get, path = "/api/v2/system/about", tag = "system",
    responses((status = 200, description = "About this Sentinel", body = About))
)]
pub async fn about(
    State(state): State<AppState>,
    user: Caller,
    desk: backups::Found,
) -> Result<Json<About>, ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let (postgres, timescale) = sentinel_store::health::db_versions(&mut conn)
        .await
        .map_err(ApiError::internal)?;
    drop(conn);
    let updates = if user.access.can(Permission::SettingsManage) {
        Some(Updates {
            look: updates::is_on(&state.settings).await,
            found: updates::found(),
            button: desk
                .as_ref()
                .filter(|_| user.access.admin)
                .map(|d| update::is_ready(d)),
            progress: desk.as_ref().and_then(|d| update::progress(d)),
        })
    } else {
        None
    };
    Ok(Json(About {
        version: env!("CARGO_PKG_VERSION"),
        build: updates::installed(),
        uptime_seconds: health::uptime(),
        postgres,
        timescale,
        updates,
    }))
}

/// Looks for a newer Sentinel now.
#[utoipa::path(
    post, path = "/api/v2/system/updates/check", tag = "system",
    responses(
        (status = 200, description = "What it found; `error` says why it could not look", body = Found),
        (status = 403, description = "Needs Manage settings", body = super::ErrorBody),
        (status = 409, description = "Somebody built this Sentinel themselves", body = super::ErrorBody),
    )
)]
pub async fn check_updates(user: Caller) -> Result<Json<Found>, ApiError> {
    user.require(Permission::SettingsManage)?;
    let mine = updates::installed().ok_or_else(|| {
        ApiError::Conflict(
            "This Sentinel is not from a published image, so it cannot be compared.".to_owned(),
        )
    })?;
    let out = updates::client().map_err(ApiError::internal)?;
    Ok(Json(updates::check(&out, &Sources::default(), &mine).await))
}

/// Updates Sentinel: a backup first, then the newest version. `GET
/// /system/about` tells how far it is; meanwhile the server starts anew. Needs
/// an Administrator and a recent second step.
#[utoipa::path(
    post, path = "/api/v2/system/update", tag = "system",
    responses(
        (status = 202, description = "It began"),
        (status = 403, description = "Pass the second step again first (`mfa_step_up_required`)", body = super::ErrorBody),
        (status = 409, description = "It did not, and why", body = super::ErrorBody),
    )
)]
pub async fn update_now(user: Caller, desk: backups::Found) -> Result<StatusCode, ApiError> {
    let desk = backups::desk(desk, &user)?;
    user.require_recent_mfa()?;
    update::start(&desk, user.actor(), user.origin()).map_err(|e| match e {
        NotStarted::Backup(e) => backups::backups_error(e),
        e => ApiError::Conflict(e.to_string()),
    })?;
    Ok(StatusCode::ACCEPTED)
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
