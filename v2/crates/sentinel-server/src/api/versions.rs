//! `/api/v2/config-versions`: earlier versions of the configuration. Only
//! people who may change all of it. Developer notes:
//! `v2/docs/dev/config-versions.md`.

use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::Value;
use utoipa::{IntoParams, ToSchema};

use super::auth::Caller;
use super::{ApiError, ApiJson, AppState};
use crate::access::Permission;
use crate::versions::{self, ImportPlan, RestorePlan, Section, VersionError, VersionView, Who};

/// Largest file to import.
const MAX_FILE: usize = 4 * 1024 * 1024;

/// The routes.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/", get(list))
        .route("/export", get(export))
        .merge(
            Router::new()
                .route("/import/preview", post(preview_import))
                .route("/import", post(import))
                .layer(DefaultBodyLimit::max(MAX_FILE)),
        )
        .route("/{id}/document", get(document))
        .route("/{id}/preview", post(preview))
        .route("/{id}/restore", post(restore))
}

fn version_error(e: VersionError) -> ApiError {
    match e {
        VersionError::NotFound => ApiError::NotFound(e.to_string()),
        VersionError::Changed | VersionError::Same | VersionError::Unreadable(_) => {
            ApiError::Conflict(e.to_string())
        }
        VersionError::Store(e) => ApiError::internal(e),
    }
}

/// It touches everything these two cover, at every site.
fn may(caller: &Caller) -> Result<(), ApiError> {
    caller.require_all_sites(Permission::InventoryEdit)?;
    caller.require_all_sites(Permission::SettingsManage)
}

/// Which page.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct VersionParams {
    /// Only versions older than this one (its id).
    pub before: Option<i64>,
}

/// Saved versions, newest first, 50 at a time.
#[utoipa::path(get, path = "/api/v2/config-versions", tag = "config versions", params(VersionParams),
    responses((status = 200, body = [VersionView]), (status = 403, body = super::ErrorBody)))]
pub async fn list(
    State(state): State<AppState>,
    caller: Caller,
    Query(p): Query<VersionParams>,
) -> Result<Json<Vec<VersionView>>, ApiError> {
    may(&caller)?;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    versions::list(&mut conn, p.before, 50)
        .await
        .map(Json)
        .map_err(ApiError::internal)
}

/// All of the configuration in a version, by name and without secrets.
#[utoipa::path(get, path = "/api/v2/config-versions/{id}/document", tag = "config versions",
    params(("id" = i64, Path, description = "Version")),
    responses((status = 200, body = Object), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody)))]
pub async fn document(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    may(&caller)?;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    versions::document(&mut conn, id)
        .await
        .map(Json)
        .map_err(version_error)
}

/// What going back to a version would do. Nothing is changed.
#[utoipa::path(post, path = "/api/v2/config-versions/{id}/preview", tag = "config versions",
    params(("id" = i64, Path, description = "Version")),
    responses((status = 200, body = RestorePlan), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody), (status = 409, body = super::ErrorBody)))]
pub async fn preview(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<Json<RestorePlan>, ApiError> {
    may(&caller)?;
    let who = Who {
        actor: &caller.actor(),
        origin: &caller.origin(),
    };
    versions::preview(&state.store, &state.settings, id, who)
        .await
        .map(Json)
        .map_err(version_error)
}

/// Goes ahead.
#[derive(Debug, Deserialize, ToSchema)]
pub struct RestoreRequest {
    /// `based_on` of the preview.
    pub based_on: String,
}

/// Goes back to a version. Needs a second step of the last 5 minutes, and a
/// preview that still holds.
#[utoipa::path(post, path = "/api/v2/config-versions/{id}/restore", tag = "config versions",
    params(("id" = i64, Path, description = "Version")), request_body = RestoreRequest,
    responses((status = 200, body = RestorePlan),
              (status = 403, description = "Pass the second step again first (`mfa_step_up_required`)", body = super::ErrorBody),
              (status = 404, body = super::ErrorBody),
              (status = 409, description = "Something changed since the preview", body = super::ErrorBody)))]
pub async fn restore(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
    ApiJson(body): ApiJson<RestoreRequest>,
) -> Result<Json<RestorePlan>, ApiError> {
    may(&caller)?;
    // A version can say where credentials may be used.
    caller.require_all_sites(Permission::CredentialsManage)?;
    caller.require_recent_mfa()?;
    let who = Who {
        actor: &caller.actor(),
        origin: &caller.origin(),
    };
    versions::restore(&state.store, &state.settings, id, &body.based_on, who)
        .await
        .map(Json)
        .map_err(version_error)
}

/// What to export.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ExportParams {
    /// Sections, with commas between them; everything without it.
    #[param(example = "folders,rules")]
    pub sections: Option<String>,
}

/// The configuration as it is now, by name and without secrets, as a file to
/// import. Credentials and alert channels are never in it. With only some
/// sections, the time periods, tag groups and host groups they refer to come
/// along.
#[utoipa::path(get, path = "/api/v2/config-versions/export", tag = "config versions", params(ExportParams),
    responses((status = 200, body = Object), (status = 400, body = super::ErrorBody),
              (status = 403, body = super::ErrorBody)))]
pub async fn export(
    State(state): State<AppState>,
    caller: Caller,
    Query(p): Query<ExportParams>,
) -> Result<Json<Value>, ApiError> {
    may(&caller)?;
    let sections: Vec<Section> = p
        .sections
        .iter()
        .flat_map(|s| s.split(','))
        .filter(|s| !s.is_empty())
        .map(|s| serde_json::from_value(Value::from(s)))
        .collect::<Result<_, _>>()
        .map_err(|_| ApiError::BadRequest("There is no such section.".to_owned()))?;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    versions::export(&mut conn, &sections)
        .await
        .map(Json)
        .map_err(ApiError::internal)
}

/// A file to import.
#[derive(Debug, Deserialize, ToSchema)]
pub struct ImportRequest {
    /// The file: what `export` or a version's `document` gave.
    #[schema(value_type = Object)]
    pub document: Value,
    /// `based_on` of the preview; only to go ahead.
    #[serde(default)]
    pub based_on: String,
}

/// What importing a file would do. Nothing is changed.
#[utoipa::path(post, path = "/api/v2/config-versions/import/preview", tag = "config versions",
    request_body = ImportRequest,
    responses((status = 200, body = ImportPlan), (status = 403, body = super::ErrorBody),
              (status = 409, description = "The file cannot be used", body = super::ErrorBody)))]
pub async fn preview_import(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(body): ApiJson<ImportRequest>,
) -> Result<Json<ImportPlan>, ApiError> {
    may(&caller)?;
    let who = Who {
        actor: &caller.actor(),
        origin: &caller.origin(),
    };
    versions::preview_import(&state.store, &state.settings, &body.document, who)
        .await
        .map(Json)
        .map_err(version_error)
}

/// Imports a file: adds and changes what is in it, and removes nothing.
/// Needs a second step of the last 5 minutes, and a preview that still holds.
#[utoipa::path(post, path = "/api/v2/config-versions/import", tag = "config versions",
    request_body = ImportRequest,
    responses((status = 200, body = ImportPlan),
              (status = 403, description = "Pass the second step again first (`mfa_step_up_required`)", body = super::ErrorBody),
              (status = 409, description = "Something changed since the preview", body = super::ErrorBody)))]
pub async fn import(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(body): ApiJson<ImportRequest>,
) -> Result<Json<ImportPlan>, ApiError> {
    may(&caller)?;
    // A file can say which credentials a folder uses.
    caller.require_all_sites(Permission::CredentialsManage)?;
    caller.require_recent_mfa()?;
    let who = Who {
        actor: &caller.actor(),
        origin: &caller.origin(),
    };
    versions::import(&state.store, &state.settings, &body.document, &body.based_on, who)
        .await
        .map(Json)
        .map_err(version_error)
}
