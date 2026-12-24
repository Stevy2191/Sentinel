//! `/api/v2/nagios` (phase 2, G1 and G2): bringing over a Nagios setup, and
//! laying its log beside Sentinel's problems. An import makes hosts, groups
//! of people and time periods, so all of it needs `inventory.edit`
//! everywhere, `users.manage` and `settings.manage`. Developer notes:
//! `v2/docs/dev/nagios-import.md`.

use axum::extract::{DefaultBodyLimit, FromRequest, Request, State};
use axum::routing::post;
use axum::{Json, Router};
use serde::Deserialize;
use utoipa::ToSchema;

use super::auth::{Caller, field_error};
use super::{ApiError, ApiJson, AppState};
use crate::access::Permission;
use crate::nagios::compare::{self, CompareRequest, CompareView};
use crate::nagios::{Import, ImportError, ImportRequest, PlanView};

/// Files are large: `objects.cache` of a few hundred hosts is a few MB.
const MAX_FILES_BODY: usize = 32 << 20;

/// The `/api/v2/nagios` routes.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/preview", post(preview))
        .route("/import", post(import))
        .route("/compare", post(compare))
        .layer(DefaultBodyLimit::max(MAX_FILES_BODY))
}

fn failed(e: ImportError) -> ApiError {
    match e {
        ImportError::Invalid(field, m) => field_error(field, &m),
        ImportError::Stale | ImportError::Failed(..) => ApiError::Conflict(e.to_string()),
        ImportError::Store(e) => ApiError::internal(e),
    }
}

fn allowed(caller: &Caller) -> Result<(), ApiError> {
    // The comparison names hosts of every site.
    caller.require_all_sites(Permission::InventoryEdit)?;
    caller.require(Permission::UsersManage)?;
    caller.require(Permission::SettingsManage)
}

fn importer(state: &AppState) -> Import {
    Import::new(state.store.clone(), state.settings.key_ring())
}

/// An import to do, with the plan the person looked at.
#[derive(Debug, Deserialize, ToSchema)]
pub struct ImportRunRequest {
    /// `preview_id` of that plan.
    pub preview_id: String,
    /// The same files and choices.
    #[serde(flatten)]
    pub import: ImportRequest,
}

/// Shows what an import would do. Changes nothing and keeps nothing.
#[utoipa::path(post, path = "/api/v2/nagios/preview", tag = "nagios", request_body = ImportRequest,
    responses((status = 200, description = "What it would do", body = PlanView),
              (status = 403, body = super::ErrorBody), (status = 413, body = super::ErrorBody),
              (status = 422, body = super::ErrorBody)))]
pub async fn preview(
    State(state): State<AppState>,
    caller: Caller,
    request: Request,
) -> Result<Json<PlanView>, ApiError> {
    // Before reading something this large.
    allowed(&caller)?;
    let ApiJson(body) = ApiJson::<ImportRequest>::from_request(request, &state).await?;
    importer(&state).preview(&body).await.map(Json).map_err(failed)
}

/// Does an import exactly as looked at, all or nothing; 409 when it would
/// now do something else (look again), or when something could not be made.
#[utoipa::path(post, path = "/api/v2/nagios/import", tag = "nagios", request_body = ImportRunRequest,
    responses((status = 200, description = "Done", body = PlanView),
              (status = 403, body = super::ErrorBody), (status = 409, body = super::ErrorBody),
              (status = 413, body = super::ErrorBody), (status = 422, body = super::ErrorBody)))]
pub async fn import(
    State(state): State<AppState>,
    caller: Caller,
    request: Request,
) -> Result<Json<PlanView>, ApiError> {
    allowed(&caller)?;
    let ApiJson(body) = ApiJson::<ImportRunRequest>::from_request(request, &state).await?;
    let done = importer(&state)
        .run(
            &caller.access,
            &body.import,
            &body.preview_id,
            &caller.actor(),
            &caller.origin(),
        )
        .await
        .map_err(failed)?;
    super::services::nudge(&state).await;
    Ok(Json(done))
}

/// Lays Nagios's log beside Sentinel's problems: what both found, and what
/// only one of them did. Keeps nothing.
#[utoipa::path(post, path = "/api/v2/nagios/compare", tag = "nagios", request_body = CompareRequest,
    responses((status = 200, description = "Side by side", body = CompareView),
              (status = 403, body = super::ErrorBody), (status = 413, body = super::ErrorBody)))]
pub async fn compare(
    State(state): State<AppState>,
    caller: Caller,
    request: Request,
) -> Result<Json<CompareView>, ApiError> {
    allowed(&caller)?;
    let ApiJson(body) = ApiJson::<CompareRequest>::from_request(request, &state).await?;
    compare::run(&state.store, body)
        .await
        .map(Json)
        .map_err(ApiError::internal)
}
