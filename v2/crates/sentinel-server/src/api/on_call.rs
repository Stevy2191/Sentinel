//! `/api/v2/on-call` (phase 3, I5): who of a group is on duty. Reading it
//! needs `users.manage` or `settings.manage`, like user groups; changing it
//! takes the same as changing alert actions. Turning it on or off is the
//! setting `on_call.enabled`. Developer notes: `v2/docs/dev/on-call.md`.

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};

use super::alerts::may_manage;
use super::auth::{Caller, field_error};
use super::{ApiError, ApiJson, AppState};
use crate::access::Permission;
use crate::health::now;
use crate::on_call::{self, CoverInput, DutyView, OnCallError, OnCallView, RotationInput, RotationView};

/// The `/api/v2/on-call` routes.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/", get(read))
        .route("/{group_id}", put(save).delete(remove))
        .route("/{group_id}/covers", post(add_cover))
        .route("/covers/{id}", delete(remove_cover))
}

fn failed(e: OnCallError) -> ApiError {
    match e {
        OnCallError::NotFound(_) => ApiError::NotFound(e.to_string()),
        OnCallError::Invalid(field, m) => field_error(field, m),
        OnCallError::Overlap => ApiError::Conflict(e.to_string()),
        OnCallError::Settings(e) => ApiError::internal(e),
        OnCallError::Store(e) => ApiError::internal(e),
    }
}

/// Whether on-call is on, and who is on duty when.
#[utoipa::path(get, path = "/api/v2/on-call", tag = "on-call",
    responses((status = 200, body = OnCallView), (status = 403, body = super::ErrorBody)))]
pub async fn read(State(state): State<AppState>, caller: Caller) -> Result<Json<OnCallView>, ApiError> {
    caller
        .require(Permission::UsersManage)
        .or_else(|_| caller.require(Permission::SettingsManage))?;
    on_call::view(&state.store, &state.settings, now())
        .await
        .map(Json)
        .map_err(failed)
}

/// Sets the turns of a user group (the request replaces all of it).
#[utoipa::path(put, path = "/api/v2/on-call/{group_id}", tag = "on-call", request_body = RotationInput,
    params(("group_id" = i64, Path, description = "User group id")),
    responses((status = 200, body = RotationView), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody), (status = 422, body = super::ErrorBody)))]
pub async fn save(
    State(state): State<AppState>,
    caller: Caller,
    Path(group_id): Path<i64>,
    ApiJson(body): ApiJson<RotationInput>,
) -> Result<Json<RotationView>, ApiError> {
    may_manage(&caller)?;
    on_call::save(&state.store, group_id, &body, &caller.actor(), &caller.origin())
        .await
        .map(Json)
        .map_err(failed)
}

/// Ends the turns of a user group: the whole group is told again.
#[utoipa::path(delete, path = "/api/v2/on-call/{group_id}", tag = "on-call",
    params(("group_id" = i64, Path, description = "User group id")),
    responses((status = 204), (status = 403, body = super::ErrorBody), (status = 404, body = super::ErrorBody)))]
pub async fn remove(
    State(state): State<AppState>,
    caller: Caller,
    Path(group_id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    may_manage(&caller)?;
    on_call::delete(&state.store, group_id, &caller.actor(), &caller.origin())
        .await
        .map_err(failed)?;
    Ok(StatusCode::NO_CONTENT)
}

/// Lets someone of the group take over for a while, such as during a
/// vacation. Two covers of a group cannot overlap.
#[utoipa::path(post, path = "/api/v2/on-call/{group_id}/covers", tag = "on-call", request_body = CoverInput,
    params(("group_id" = i64, Path, description = "User group id")),
    responses((status = 201, body = DutyView), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody), (status = 409, body = super::ErrorBody),
              (status = 422, body = super::ErrorBody)))]
pub async fn add_cover(
    State(state): State<AppState>,
    caller: Caller,
    Path(group_id): Path<i64>,
    ApiJson(body): ApiJson<CoverInput>,
) -> Result<(StatusCode, Json<DutyView>), ApiError> {
    may_manage(&caller)?;
    let (actor, origin) = (caller.actor(), caller.origin());
    let d = on_call::add_cover(&state.store, group_id, &body, now(), &actor, &origin)
        .await
        .map_err(failed)?;
    Ok((StatusCode::CREATED, Json(d)))
}

/// Takes a cover away.
#[utoipa::path(delete, path = "/api/v2/on-call/covers/{id}", tag = "on-call",
    params(("id" = i64, Path, description = "Cover id")),
    responses((status = 204), (status = 403, body = super::ErrorBody), (status = 404, body = super::ErrorBody)))]
pub async fn remove_cover(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    may_manage(&caller)?;
    on_call::delete_cover(&state.store, id, now(), &caller.actor(), &caller.origin())
        .await
        .map_err(failed)?;
    Ok(StatusCode::NO_CONTENT)
}
