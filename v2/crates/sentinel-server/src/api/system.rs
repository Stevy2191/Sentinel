//! System health: `GET /api/v2/system/health` (task D10), for the System
//! health page. Needs `settings.manage`. Developer notes:
//! `v2/docs/dev/self-monitoring.md`.

use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router};

use super::auth::Caller;
use super::{ApiError, AppState};
use crate::access::Permission;
use crate::health::{self, SystemHealth};

/// The `/api/v2/system` routes.
pub fn routes() -> Router<AppState> {
    Router::new().route("/health", get(read))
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
