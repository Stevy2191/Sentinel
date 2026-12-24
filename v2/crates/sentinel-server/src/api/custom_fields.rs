//! `/api/v2/custom-fields` and `/api/v2/hosts/{id}/custom-fields` (phase 3,
//! I3). Everyone reads; changing the fields needs `settings.manage`,
//! filling them in `inventory.edit` on the host. Developer notes:
//! `v2/docs/dev/custom-fields.md`.

use std::collections::BTreeMap;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, put};
use axum::{Json, Router};
use serde::Deserialize;
use utoipa::ToSchema;

use super::auth::Caller;
use super::services::nudge;
use super::{ApiError, ApiJson, AppState};
use crate::access::Permission;
use crate::custom_fields::{CustomFields, FieldError, FieldInput, FieldView, HostFieldView};

/// The `/api/v2/custom-fields` routes.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/", get(list).post(create))
        .route("/{id}", put(update).delete(remove))
}

/// Routes merged into `/api/v2/hosts`.
pub fn host_routes() -> Router<AppState> {
    Router::new().route("/{id}/custom-fields", get(host_fields).put(set_host_fields))
}

fn failed(e: FieldError) -> ApiError {
    match e {
        FieldError::NotFound(_) => ApiError::NotFound(e.to_string()),
        FieldError::Invalid(fields) => ApiError::Validation(fields),
        FieldError::NameTaken | FieldError::InUse(..) | FieldError::TooMany => {
            ApiError::Conflict(e.to_string())
        }
        FieldError::Store(e) => ApiError::internal(e),
    }
}

/// What to fill in on a host.
#[derive(Debug, Deserialize, ToSchema)]
pub struct HostFieldsRequest {
    /// Field id to value (a date as `2027-03-01`); `null` or an empty text
    /// empties it. Fields that are not named stay as they are.
    pub values: BTreeMap<i64, Option<String>>,
}

/// Every field, and on how many hosts in your scope it is filled in.
#[utoipa::path(get, path = "/api/v2/custom-fields", tag = "custom-fields",
    responses((status = 200, body = [FieldView]), (status = 401, body = super::ErrorBody)))]
pub async fn list(State(state): State<AppState>, caller: Caller) -> Result<Json<Vec<FieldView>>, ApiError> {
    CustomFields::new(state.store)
        .list(&caller.access.scope)
        .await
        .map(Json)
        .map_err(failed)
}

/// Adds a field.
#[utoipa::path(post, path = "/api/v2/custom-fields", tag = "custom-fields", request_body = FieldInput,
    responses((status = 201, body = FieldView), (status = 403, body = super::ErrorBody),
              (status = 409, body = super::ErrorBody), (status = 422, body = super::ErrorBody)))]
pub async fn create(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(body): ApiJson<FieldInput>,
) -> Result<(StatusCode, Json<FieldView>), ApiError> {
    caller.require(Permission::SettingsManage)?;
    let f = CustomFields::new(state.store)
        .create(&caller.access.scope, &body, &caller.actor(), &caller.origin())
        .await
        .map_err(failed)?;
    Ok((StatusCode::CREATED, Json(f)))
}

/// Changes a field. Its reminders follow at once.
#[utoipa::path(put, path = "/api/v2/custom-fields/{id}", tag = "custom-fields", request_body = FieldInput,
    params(("id" = i64, Path, description = "Field id")),
    responses((status = 200, body = FieldView), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody), (status = 409, body = super::ErrorBody),
              (status = 422, body = super::ErrorBody)))]
pub async fn update(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
    ApiJson(body): ApiJson<FieldInput>,
) -> Result<Json<FieldView>, ApiError> {
    caller.require(Permission::SettingsManage)?;
    let f = CustomFields::new(state.store.clone())
        .update(&caller.access.scope, id, &body, &caller.actor(), &caller.origin())
        .await
        .map_err(failed)?;
    nudge(&state).await;
    Ok(Json(f))
}

/// Deletes a field, what every host has in it, and its reminders.
#[utoipa::path(delete, path = "/api/v2/custom-fields/{id}", tag = "custom-fields",
    params(("id" = i64, Path, description = "Field id")),
    responses((status = 204), (status = 403, body = super::ErrorBody), (status = 404, body = super::ErrorBody)))]
pub async fn remove(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    caller.require(Permission::SettingsManage)?;
    CustomFields::new(state.store.clone())
        .delete(id, &caller.actor(), &caller.origin())
        .await
        .map_err(failed)?;
    nudge(&state).await;
    Ok(StatusCode::NO_CONTENT)
}

/// The fields for a host, filled in or not.
#[utoipa::path(get, path = "/api/v2/hosts/{id}/custom-fields", tag = "custom-fields",
    params(("id" = i64, Path, description = "Host id")),
    responses((status = 200, body = [HostFieldView]), (status = 404, body = super::ErrorBody)))]
pub async fn host_fields(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<Json<Vec<HostFieldView>>, ApiError> {
    CustomFields::new(state.store)
        .of_host(&caller.access.scope, id)
        .await
        .map(Json)
        .map_err(failed)
}

/// Fills in fields of a host. A date with a reminder becomes a check on it.
#[utoipa::path(put, path = "/api/v2/hosts/{id}/custom-fields", tag = "custom-fields",
    request_body = HostFieldsRequest,
    params(("id" = i64, Path, description = "Host id")),
    responses((status = 200, body = [HostFieldView]), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody), (status = 422, body = super::ErrorBody)))]
pub async fn set_host_fields(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
    ApiJson(body): ApiJson<HostFieldsRequest>,
) -> Result<Json<Vec<HostFieldView>>, ApiError> {
    caller
        .require_on_host(&state.store, Permission::InventoryEdit, id)
        .await?;
    let (actor, origin) = (caller.actor(), caller.origin());
    let fields = CustomFields::new(state.store.clone())
        .set_on_host(&caller.access.scope, id, &body.values, &actor, &origin)
        .await
        .map_err(failed)?;
    nudge(&state).await;
    Ok(Json(fields))
}
