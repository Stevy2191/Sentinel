//! `/api/v2/hosts/{id}/history`, `/problems` and `/changes`: what happened
//! to a host and its services. Everyone who sees the host reads the first
//! two; who changed what needs `inventory.edit` on the host. Developer
//! notes: `v2/docs/dev/host-pages.md`.

use axum::extract::{Path, Query, State};
use axum::routing::get;
use axum::{Json, Router};
use sentinel_store::{history, hosts, services};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::PgConnection;
use utoipa::{IntoParams, ToSchema};

use super::auth::Caller;
use super::{ApiError, AppState};
use crate::access::{Permission, Scope};

/// Routes nested under `/api/v2/hosts`.
pub fn host_routes() -> Router<AppState> {
    Router::new()
        .route("/{id}/history", get(state_changes))
        .route("/{id}/problems", get(problems))
        .route("/{id}/changes", get(changes))
        .route("/{id}/metrics", get(metrics))
}

/// Which rows.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct HistoryParams {
    /// Only this service; 0 for the host check. Default: everything.
    pub service_id: Option<i64>,
    /// Leave out states that were still being retried (default false).
    pub hard: Option<bool>,
    /// Rows to return, 1 to 200 (default 50).
    pub limit: Option<i64>,
    /// Rows to skip.
    pub offset: Option<i64>,
}

impl HistoryParams {
    fn rows(&self) -> history::Rows {
        history::Rows {
            limit: self.limit.unwrap_or(50).clamp(1, 200),
            offset: self.offset.unwrap_or(0).max(0),
        }
    }
}

/// One page of state changes.
#[derive(Debug, Serialize, ToSchema)]
pub struct StateChangePage {
    /// The page's rows.
    pub items: Vec<StateChangeView>,
    /// How many there are in all.
    pub total: i64,
}

/// One page of problems.
#[derive(Debug, Serialize, ToSchema)]
pub struct PastProblemPage {
    /// The page's rows.
    pub items: Vec<PastProblemView>,
    /// How many there are in all.
    pub total: i64,
}

/// One page of configuration changes.
#[derive(Debug, Serialize, ToSchema)]
pub struct ConfigChangePage {
    /// The page's rows.
    pub items: Vec<ConfigChangeView>,
    /// How many there are in all.
    pub total: i64,
}

/// A check changed state.
#[derive(Debug, Serialize, ToSchema)]
pub struct StateChangeView {
    /// Id; higher is newer.
    pub id: i64,
    /// When (RFC 3339).
    pub at: String,
    /// The service's name; empty for the host check.
    pub service: String,
    /// The service's id, if it still exists.
    pub service_id: Option<i64>,
    /// State before; null for the first result.
    pub old_state: Option<String>,
    /// New state.
    pub state: String,
    /// `soft` while it is retried, then `hard`.
    pub state_type: String,
    /// What the check said (untrusted text).
    pub output: String,
}

/// A problem, open or closed.
#[derive(Debug, Serialize, ToSchema)]
pub struct PastProblemView {
    /// Id.
    pub id: i64,
    /// Service name; empty for the host check.
    pub service: String,
    /// The service's id, if it still exists.
    pub service_id: Option<i64>,
    /// Trigger name; empty for the check's own state.
    pub trigger: String,
    /// `information`, `warning`, `average`, `high` or `disaster`.
    pub severity: String,
    /// Latest output (untrusted text).
    pub output: String,
    /// Opened (RFC 3339).
    pub opened_at: String,
    /// Closed (RFC 3339); null while open.
    pub closed_at: Option<String>,
    /// Why it closed.
    pub close_note: String,
    /// Times raised while open.
    pub times_fired: i32,
    /// The problem that causes it: nobody is told about this one.
    pub root_id: Option<i64>,
}

/// A configuration change.
#[derive(Debug, Serialize, ToSchema)]
pub struct ConfigChangeView {
    /// Id; higher is newer.
    pub id: i64,
    /// When (RFC 3339).
    pub at: String,
    /// Who made it.
    pub actor: String,
    /// `host`, `host_setting` or `service`.
    pub object_type: String,
    /// `create`, `update` or `delete`.
    pub action: String,
    /// The host's or service's name, or the setting's key.
    pub name: String,
    /// What changed: a list of `{path, before, after}`, secrets hidden.
    #[schema(value_type = Vec<Object>)]
    pub diff: Value,
}

/// 404 unless the host exists and is in the caller's scope.
async fn visible(conn: &mut PgConnection, scope: &Scope, id: i64) -> Result<(), ApiError> {
    hosts::get(conn, id, false)
        .await
        .map_err(ApiError::internal)?
        .filter(|h| scope.sees_folder(h.folder_id))
        .map(|_| ())
        .ok_or_else(|| ApiError::NotFound("The host was not found.".to_owned()))
}

/// The service's name for the filter: `None` for no filter, `""` for the
/// host check.
async fn service_name(
    conn: &mut PgConnection,
    host_id: i64,
    service_id: Option<i64>,
) -> Result<Option<String>, ApiError> {
    match service_id {
        None => Ok(None),
        Some(0) => Ok(Some(String::new())),
        Some(id) => services::get(conn, id, false)
            .await
            .map_err(ApiError::internal)?
            .filter(|s| s.host_id == host_id)
            .map(|s| Some(s.name))
            .ok_or_else(|| ApiError::NotFound("The service was not found.".to_owned())),
    }
}

/// State changes of a host and its services, newest first.
#[utoipa::path(
    get, path = "/api/v2/hosts/{id}/history", tag = "hosts",
    params(("id" = i64, Path, description = "Host id"), HistoryParams),
    responses(
        (status = 200, description = "State changes", body = StateChangePage),
        (status = 404, description = "No such host or service", body = super::ErrorBody),
    )
)]
pub async fn state_changes(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
    Query(p): Query<HistoryParams>,
) -> Result<Json<StateChangePage>, ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    visible(&mut conn, &caller.access.scope, id).await?;
    let service = service_name(&mut conn, id, p.service_id).await?;
    let (rows, total) = history::state_changes(
        &mut conn,
        id,
        service.as_deref(),
        p.hard.unwrap_or(false),
        p.rows(),
    )
    .await
    .map_err(ApiError::internal)?;
    Ok(Json(StateChangePage {
        items: rows
            .into_iter()
            .map(|c| StateChangeView {
                id: c.id,
                at: c.at,
                service: c.service,
                service_id: c.service_id,
                old_state: c.old_state,
                state: c.state,
                state_type: c.state_type,
                output: c.output,
            })
            .collect(),
        total,
    }))
}

/// Problems of a host and its services: open ones first, then closed ones,
/// newest first.
#[utoipa::path(
    get, path = "/api/v2/hosts/{id}/problems", tag = "hosts",
    params(("id" = i64, Path, description = "Host id"), HistoryParams),
    responses(
        (status = 200, description = "Problems", body = PastProblemPage),
        (status = 404, description = "No such host or service", body = super::ErrorBody),
    )
)]
pub async fn problems(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
    Query(p): Query<HistoryParams>,
) -> Result<Json<PastProblemPage>, ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    visible(&mut conn, &caller.access.scope, id).await?;
    let service = service_name(&mut conn, id, p.service_id).await?;
    let (rows, total) = history::problems(&mut conn, id, service.as_deref(), p.rows())
        .await
        .map_err(ApiError::internal)?;
    Ok(Json(PastProblemPage {
        items: rows
            .into_iter()
            .map(|p| PastProblemView {
                id: p.id,
                service: p.service,
                service_id: p.service_id,
                trigger: p.trigger,
                severity: p.severity,
                output: p.output,
                opened_at: p.opened_at,
                closed_at: p.closed_at,
                close_note: p.close_note,
                times_fired: p.times_fired,
                root_id: p.root_id,
            })
            .collect(),
        total,
    }))
}

/// Who changed the host, its own settings or its services, newest first.
#[utoipa::path(
    get, path = "/api/v2/hosts/{id}/changes", tag = "hosts",
    params(("id" = i64, Path, description = "Host id"), HistoryParams),
    responses(
        (status = 200, description = "Changes", body = ConfigChangePage),
        (status = 403, description = "Needs inventory.edit", body = super::ErrorBody),
        (status = 404, description = "No such host", body = super::ErrorBody),
    )
)]
pub async fn changes(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
    Query(p): Query<HistoryParams>,
) -> Result<Json<ConfigChangePage>, ApiError> {
    caller
        .require_on_host(&state.store, Permission::InventoryEdit, id)
        .await?;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let (rows, total) = history::config_changes(&mut conn, id, p.rows())
        .await
        .map_err(ApiError::internal)?;
    Ok(Json(ConfigChangePage {
        items: rows
            .into_iter()
            .map(|c| ConfigChangeView {
                id: c.id,
                at: c.at,
                actor: c.actor,
                object_type: c.object_type,
                action: c.action,
                name: c.name,
                diff: c.diff,
            })
            .collect(),
        total,
    }))
}

/// A metric a host's checks have measured.
#[derive(Debug, Serialize, ToSchema)]
pub struct MetricView {
    /// The service's name; empty for the host check.
    pub service: String,
    /// The name to use in a trigger expression.
    pub metric: String,
    /// Which one, when there are several; empty otherwise.
    pub instance: String,
    /// Unit.
    pub unit: String,
}

/// What a host's checks have measured so far, at most 500: the names a
/// trigger expression can use.
#[utoipa::path(
    get, path = "/api/v2/hosts/{id}/metrics", tag = "hosts",
    params(("id" = i64, Path, description = "Host id")),
    responses(
        (status = 200, description = "Metrics by service", body = [MetricView]),
        (status = 404, description = "No such host", body = super::ErrorBody),
    )
)]
pub async fn metrics(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<Json<Vec<MetricView>>, ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    visible(&mut conn, &caller.access.scope, id).await?;
    let rows = history::metrics_of(&mut conn, id, 500)
        .await
        .map_err(ApiError::internal)?;
    Ok(Json(
        rows.into_iter()
            .map(|m| MetricView {
                service: m.service,
                metric: m.metric,
                instance: m.instance,
                unit: m.unit,
            })
            .collect(),
    ))
}
