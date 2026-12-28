//! `/api/v2/user-groups` (phase 2, A4). Reading them needs `users.manage`
//! or `settings.manage` (who gets alerts is a setting); changing them
//! `users.manage`. Developer notes:
//! `v2/docs/dev/time-periods-and-groups.md`.

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, put};
use axum::{Json, Router};

use super::auth::{Caller, field_error};
use super::{ApiError, ApiJson, AppState};
use crate::access::Permission;
use crate::user_groups::{self as groups, UserGroupError, UserGroupInput, UserGroupView};

/// The `/api/v2/user-groups` routes.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/", get(list).post(create))
        .route("/{id}", put(update).delete(remove))
}

fn failed(e: UserGroupError) -> ApiError {
    match e {
        UserGroupError::NotFound => ApiError::NotFound(e.to_string()),
        UserGroupError::Invalid(field, m) => field_error(field, m),
        UserGroupError::NameTaken | UserGroupError::InUse => ApiError::Conflict(e.to_string()),
        UserGroupError::Store(e) => ApiError::internal(e),
    }
}

/// Every user group with its people.
#[utoipa::path(get, path = "/api/v2/user-groups", tag = "user-groups",
    responses((status = 200, body = [UserGroupView]), (status = 403, body = super::ErrorBody)))]
pub async fn list(
    State(state): State<AppState>,
    caller: Caller,
) -> Result<Json<Vec<UserGroupView>>, ApiError> {
    caller
        .require(Permission::UsersManage)
        .or_else(|_| caller.require(Permission::SettingsManage))?;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    groups::list(&mut conn)
        .await
        .map(Json)
        .map_err(ApiError::internal)
}

/// Makes a user group.
#[utoipa::path(post, path = "/api/v2/user-groups", tag = "user-groups", request_body = UserGroupInput,
    responses((status = 201, body = UserGroupView), (status = 403, body = super::ErrorBody),
              (status = 409, body = super::ErrorBody), (status = 422, body = super::ErrorBody)))]
pub async fn create(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(body): ApiJson<UserGroupInput>,
) -> Result<(StatusCode, Json<UserGroupView>), ApiError> {
    caller.require(Permission::UsersManage)?;
    let g = groups::save(&state.store, None, &body, &caller.actor(), &caller.origin())
        .await
        .map_err(failed)?;
    Ok((StatusCode::CREATED, Json(g)))
}

/// Changes a user group (the request replaces who is in it).
#[utoipa::path(put, path = "/api/v2/user-groups/{id}", tag = "user-groups", request_body = UserGroupInput,
    params(("id" = i64, Path, description = "User group id")),
    responses((status = 200, body = UserGroupView), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody), (status = 409, body = super::ErrorBody),
              (status = 422, body = super::ErrorBody)))]
pub async fn update(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
    ApiJson(body): ApiJson<UserGroupInput>,
) -> Result<Json<UserGroupView>, ApiError> {
    caller.require(Permission::UsersManage)?;
    groups::save(&state.store, Some(id), &body, &caller.actor(), &caller.origin())
        .await
        .map(Json)
        .map_err(failed)
}

/// Deletes a user group that is not in use.
#[utoipa::path(delete, path = "/api/v2/user-groups/{id}", tag = "user-groups",
    params(("id" = i64, Path, description = "User group id")),
    responses((status = 204), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody), (status = 409, body = super::ErrorBody)))]
pub async fn remove(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    caller.require(Permission::UsersManage)?;
    groups::delete(&state.store, id, &caller.actor(), &caller.origin())
        .await
        .map_err(failed)?;
    Ok(StatusCode::NO_CONTENT)
}
