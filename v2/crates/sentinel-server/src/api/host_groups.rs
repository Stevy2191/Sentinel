//! `/api/v2/host-groups` and `/api/v2/hosts/{id}/groups` (task C4). Everyone
//! signed in reads the groups, with members limited to their scope; changes
//! need `inventory.edit` everywhere and access to every site. Developer notes:
//! `v2/docs/dev/host-groups.md`.

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Json, Router};
use serde::Deserialize;
use utoipa::ToSchema;

use super::auth::{Caller, field_error};
use super::changes::{Op, hold};
use super::{ApiError, ApiJson, AppState};
use crate::access::Permission;
use crate::host_groups::{
    ConditionInput, GroupRef, HostGroupError, HostGroupInput, HostGroupView, HostGroups, MemberView,
};

/// The `/api/v2/host-groups` routes.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/", get(list).post(create))
        .route("/{id}", get(read).put(update).delete(remove))
        .route("/{id}/members", get(members))
}

/// Routes merged into `/api/v2/hosts`.
pub fn host_routes() -> Router<AppState> {
    Router::new().route("/{id}/groups", get(host_groups))
}

pub(super) fn group_error(e: HostGroupError) -> ApiError {
    match e {
        HostGroupError::NotFound(_) => ApiError::NotFound(e.to_string()),
        HostGroupError::Invalid(field, msg) => field_error(field, &msg),
        HostGroupError::NameTaken
        | HostGroupError::InRole(_)
        | HostGroupError::InRule(_)
        | HostGroupError::InCredential(_) => ApiError::Conflict(e.to_string()),
        HostGroupError::Scoped => ApiError::Forbidden,
        HostGroupError::Store(e) => ApiError::internal(e),
    }
}

/// A host group's fields.
#[derive(Debug, Deserialize, ToSchema)]
pub struct HostGroupRequest {
    /// Name (1 to 64 characters; unique, any case).
    pub name: String,
    /// What it is for (at most 500 characters).
    #[serde(default)]
    pub description: String,
    /// Conditions (at most 50). Conditions on the same thing are
    /// alternatives; different things must all match.
    #[serde(default)]
    pub conditions: Vec<ConditionInput>,
    /// Hosts picked by hand (at most 2,000).
    #[serde(default)]
    pub hosts: Vec<i64>,
}

impl From<HostGroupRequest> for HostGroupInput {
    fn from(r: HostGroupRequest) -> Self {
        Self {
            name: r.name,
            description: r.description,
            conditions: r.conditions,
            hosts: r.hosts,
        }
    }
}

/// Every host group, with member counts in your scope.
#[utoipa::path(get, path = "/api/v2/host-groups", tag = "host-groups",
    responses((status = 200, body = [HostGroupView]), (status = 401, body = super::ErrorBody)))]
pub async fn list(State(state): State<AppState>, user: Caller) -> Result<Json<Vec<HostGroupView>>, ApiError> {
    Ok(Json(
        HostGroups::new(state.store)
            .list(&user.access.scope)
            .await
            .map_err(group_error)?,
    ))
}

/// One host group.
#[utoipa::path(get, path = "/api/v2/host-groups/{id}", tag = "host-groups",
    params(("id" = i64, Path, description = "Host group id")),
    responses((status = 200, body = HostGroupView), (status = 404, body = super::ErrorBody)))]
pub async fn read(
    State(state): State<AppState>,
    user: Caller,
    Path(id): Path<i64>,
) -> Result<Json<HostGroupView>, ApiError> {
    Ok(Json(
        HostGroups::new(state.store)
            .get(&user.access.scope, id)
            .await
            .map_err(group_error)?,
    ))
}

/// A host group's members in your scope.
#[utoipa::path(get, path = "/api/v2/host-groups/{id}/members", tag = "host-groups",
    params(("id" = i64, Path, description = "Host group id")),
    responses((status = 200, body = [MemberView]), (status = 404, body = super::ErrorBody)))]
pub async fn members(
    State(state): State<AppState>,
    user: Caller,
    Path(id): Path<i64>,
) -> Result<Json<Vec<MemberView>>, ApiError> {
    Ok(Json(
        HostGroups::new(state.store)
            .members(&user.access.scope, id)
            .await
            .map_err(group_error)?,
    ))
}

/// Makes a host group.
#[utoipa::path(post, path = "/api/v2/host-groups", tag = "host-groups", request_body = HostGroupRequest,
    responses((status = 201, body = HostGroupView), (status = 403, body = super::ErrorBody),
              (status = 409, body = super::ErrorBody), (status = 422, body = super::ErrorBody)))]
pub async fn create(
    State(state): State<AppState>,
    user: Caller,
    ApiJson(body): ApiJson<HostGroupRequest>,
) -> Result<(StatusCode, Json<HostGroupView>), ApiError> {
    user.require_everywhere(Permission::InventoryEdit)?;
    let input: HostGroupInput = body.into();
    hold(&state, &user, || Op::SaveHostGroup {
        id: None,
        input: input.clone(),
    })
    .await?;
    let g = HostGroups::new(state.store)
        .create(&user.access.scope, &input, &user.actor(), &user.origin())
        .await
        .map_err(group_error)?;
    Ok((StatusCode::CREATED, Json(g)))
}

/// Changes a host group (the request replaces conditions and picked hosts).
#[utoipa::path(put, path = "/api/v2/host-groups/{id}", tag = "host-groups", request_body = HostGroupRequest,
    params(("id" = i64, Path, description = "Host group id")),
    responses((status = 200, body = HostGroupView), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody), (status = 409, body = super::ErrorBody),
              (status = 422, body = super::ErrorBody)))]
pub async fn update(
    State(state): State<AppState>,
    user: Caller,
    Path(id): Path<i64>,
    ApiJson(body): ApiJson<HostGroupRequest>,
) -> Result<Json<HostGroupView>, ApiError> {
    user.require_everywhere(Permission::InventoryEdit)?;
    let input: HostGroupInput = body.into();
    hold(&state, &user, || Op::SaveHostGroup {
        id: Some(id),
        input: input.clone(),
    })
    .await?;
    Ok(Json(
        HostGroups::new(state.store)
            .update(&user.access.scope, id, &input, &user.actor(), &user.origin())
            .await
            .map_err(group_error)?,
    ))
}

/// Deletes a host group.
#[utoipa::path(delete, path = "/api/v2/host-groups/{id}", tag = "host-groups",
    params(("id" = i64, Path, description = "Host group id")),
    responses((status = 204), (status = 403, body = super::ErrorBody), (status = 404, body = super::ErrorBody)))]
pub async fn remove(
    State(state): State<AppState>,
    user: Caller,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    user.require_everywhere(Permission::InventoryEdit)?;
    hold(&state, &user, || Op::DeleteHostGroup { id }).await?;
    HostGroups::new(state.store)
        .delete(&user.access.scope, id, &user.actor(), &user.origin())
        .await
        .map_err(group_error)?;
    Ok(StatusCode::NO_CONTENT)
}

/// The host groups a host is in.
#[utoipa::path(get, path = "/api/v2/hosts/{id}/groups", tag = "host-groups",
    params(("id" = i64, Path, description = "Host id")),
    responses((status = 200, body = [GroupRef]), (status = 404, body = super::ErrorBody)))]
pub async fn host_groups(
    State(state): State<AppState>,
    user: Caller,
    Path(id): Path<i64>,
) -> Result<Json<Vec<GroupRef>>, ApiError> {
    Ok(Json(
        HostGroups::new(state.store)
            .of_host(&user.access.scope, id)
            .await
            .map_err(group_error)?,
    ))
}
