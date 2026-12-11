//! Tags endpoints (task C3): `/api/v2/tags` (groups and "Needs a look"),
//! and `/api/v2/hosts/{id}/tags`, `/api/v2/folders/{id}/tags`. Everyone
//! reads what is in their scope; tags on hosts and folders, and accepting
//! or dismissing guesses, need `inventory.edit`.
//! Developer notes: `v2/docs/dev/tags.md`.

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use super::auth::{Caller, field_error};
use super::{ApiError, ApiJson, AppState};
use crate::access::{Permission, Scope};
use crate::tags::{FolderTagView, GroupView, HostTagView, SuggestionView, TagError, Tags};

/// The `/api/v2/tags` routes.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/groups", get(list_groups))
        .route("/needs-a-look", get(needs_a_look))
        .route("/needs-a-look/accept", post(accept))
        .route("/needs-a-look/{host_id}/{group_id}", delete(dismiss))
}

/// Routes merged into `/api/v2/hosts`.
pub fn host_routes() -> Router<AppState> {
    Router::new()
        .route("/{id}/tags", get(host_tags))
        .route("/{id}/tags/{group_id}", put(set_host_tag).delete(unset_host_tag))
}

/// Routes merged into `/api/v2/folders`.
pub fn folder_routes() -> Router<AppState> {
    Router::new().route("/{id}/tags", get(folder_tags)).route(
        "/{id}/tags/{group_id}",
        put(set_folder_tag).delete(unset_folder_tag),
    )
}

fn tag_error(e: TagError) -> ApiError {
    match e {
        TagError::NotFound(_) => ApiError::NotFound(e.to_string()),
        TagError::Invalid(field, msg) => field_error(field, &msg),
        TagError::Store(e) => ApiError::internal(e),
    }
}

/// A tag to set.
#[derive(Debug, Deserialize, ToSchema)]
pub struct TagRequest {
    /// The choice (in the group of the path).
    pub choice_id: i64,
}

/// A guess to accept.
#[derive(Debug, Deserialize, ToSchema)]
pub struct GuessRef {
    /// Host id.
    pub host_id: i64,
    /// Group id.
    pub group_id: i64,
}

/// Guesses to accept ("Accept all" sends them all).
#[derive(Debug, Deserialize, ToSchema)]
pub struct AcceptRequest {
    /// The guesses.
    pub items: Vec<GuessRef>,
}

/// How many guesses were accepted.
#[derive(Debug, Serialize, ToSchema)]
pub struct AcceptedView {
    /// Count.
    pub accepted: usize,
}

/// Every tag group, with choices and host counts (hosts in your scope).
#[utoipa::path(get, path = "/api/v2/tags/groups", tag = "tags",
    responses((status = 200, body = [GroupView]), (status = 401, body = super::ErrorBody)))]
pub async fn list_groups(
    State(state): State<AppState>,
    user: Caller,
) -> Result<Json<Vec<GroupView>>, ApiError> {
    Ok(Json(
        Tags::new(state.store)
            .groups(&user.access.scope)
            .await
            .map_err(tag_error)?,
    ))
}

/// Guesses Sentinel was unsure of, for hosts in your scope.
#[utoipa::path(get, path = "/api/v2/tags/needs-a-look", tag = "tags",
    responses((status = 200, body = [SuggestionView]), (status = 401, body = super::ErrorBody)))]
pub async fn needs_a_look(
    State(state): State<AppState>,
    user: Caller,
) -> Result<Json<Vec<SuggestionView>>, ApiError> {
    Ok(Json(
        Tags::new(state.store)
            .needs_a_look(&user.access.scope)
            .await
            .map_err(tag_error)?,
    ))
}

/// Accepts guesses: each becomes the host's own tag.
#[utoipa::path(post, path = "/api/v2/tags/needs-a-look/accept", tag = "tags", request_body = AcceptRequest,
    responses((status = 200, body = AcceptedView), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody)))]
pub async fn accept(
    State(state): State<AppState>,
    user: Caller,
    ApiJson(body): ApiJson<AcceptRequest>,
) -> Result<Json<AcceptedView>, ApiError> {
    user.require(Permission::InventoryEdit)?;
    let items: Vec<_> = body.items.iter().map(|i| (i.host_id, i.group_id)).collect();
    let accepted = Tags::new(state.store)
        .accept(&user.access.scope, &items, &user.actor(), &user.origin())
        .await
        .map_err(tag_error)?;
    Ok(Json(AcceptedView { accepted }))
}

/// Dismisses a guess; Sentinel does not make it again.
#[utoipa::path(delete, path = "/api/v2/tags/needs-a-look/{host_id}/{group_id}", tag = "tags",
    params(("host_id" = i64, Path, description = "Host id"), ("group_id" = i64, Path, description = "Group id")),
    responses((status = 204), (status = 403, body = super::ErrorBody), (status = 404, body = super::ErrorBody)))]
pub async fn dismiss(
    State(state): State<AppState>,
    user: Caller,
    Path((host, group)): Path<(i64, i64)>,
) -> Result<StatusCode, ApiError> {
    user.require(Permission::InventoryEdit)?;
    Tags::new(state.store)
        .dismiss(&user.access.scope, host, group, &user.actor(), &user.origin())
        .await
        .map_err(tag_error)?;
    Ok(StatusCode::NO_CONTENT)
}

/// A host's tag in every group, and where each comes from.
#[utoipa::path(get, path = "/api/v2/hosts/{id}/tags", tag = "tags",
    params(("id" = i64, Path, description = "Host id")),
    responses((status = 200, body = [HostTagView]), (status = 404, body = super::ErrorBody)))]
pub async fn host_tags(
    State(state): State<AppState>,
    user: Caller,
    Path(id): Path<i64>,
) -> Result<Json<Vec<HostTagView>>, ApiError> {
    Ok(Json(
        Tags::new(state.store)
            .host_tags(&user.access.scope, id)
            .await
            .map_err(tag_error)?,
    ))
}

async fn host_tag(
    state: AppState,
    user: &Caller,
    id: i64,
    group: i64,
    choice: Option<i64>,
) -> Result<Json<Vec<HostTagView>>, ApiError> {
    user.require(Permission::InventoryEdit)?;
    Ok(Json(
        Tags::new(state.store)
            .set_host_tag(
                &user.access.scope,
                id,
                group,
                choice,
                &user.actor(),
                &user.origin(),
            )
            .await
            .map_err(tag_error)?,
    ))
}

/// Sets the host's own tag in a group.
#[utoipa::path(put, path = "/api/v2/hosts/{id}/tags/{group_id}", tag = "tags", request_body = TagRequest,
    params(("id" = i64, Path, description = "Host id"), ("group_id" = i64, Path, description = "Group id")),
    responses((status = 200, body = [HostTagView]), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody), (status = 422, body = super::ErrorBody)))]
pub async fn set_host_tag(
    State(state): State<AppState>,
    user: Caller,
    Path((id, group)): Path<(i64, i64)>,
    ApiJson(body): ApiJson<TagRequest>,
) -> Result<Json<Vec<HostTagView>>, ApiError> {
    host_tag(state, &user, id, group, Some(body.choice_id)).await
}

/// Clears the host's own tag in a group (folders and auto-fill apply again).
#[utoipa::path(delete, path = "/api/v2/hosts/{id}/tags/{group_id}", tag = "tags",
    params(("id" = i64, Path, description = "Host id"), ("group_id" = i64, Path, description = "Group id")),
    responses((status = 200, body = [HostTagView]), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody)))]
pub async fn unset_host_tag(
    State(state): State<AppState>,
    user: Caller,
    Path((id, group)): Path<(i64, i64)>,
) -> Result<Json<Vec<HostTagView>>, ApiError> {
    host_tag(state, &user, id, group, None).await
}

/// A folder's own tags (hosts below it inherit them).
#[utoipa::path(get, path = "/api/v2/folders/{id}/tags", tag = "tags",
    params(("id" = i64, Path, description = "Folder id")),
    responses((status = 200, body = [FolderTagView]), (status = 404, body = super::ErrorBody)))]
pub async fn folder_tags(
    State(state): State<AppState>,
    user: Caller,
    Path(id): Path<i64>,
) -> Result<Json<Vec<FolderTagView>>, ApiError> {
    Ok(Json(
        Tags::new(state.store)
            .folder_tags(&user.access.scope, id)
            .await
            .map_err(tag_error)?,
    ))
}

async fn folder_tag(
    state: AppState,
    user: &Caller,
    id: i64,
    group: i64,
    choice: Option<i64>,
) -> Result<Json<Vec<FolderTagView>>, ApiError> {
    user.require(Permission::InventoryEdit)?;
    let scope: &Scope = &user.access.scope;
    Ok(Json(
        Tags::new(state.store)
            .set_folder_tag(scope, id, group, choice, &user.actor(), &user.origin())
            .await
            .map_err(tag_error)?,
    ))
}

/// Sets a folder's tag in a group, for every host below it.
#[utoipa::path(put, path = "/api/v2/folders/{id}/tags/{group_id}", tag = "tags", request_body = TagRequest,
    params(("id" = i64, Path, description = "Folder id"), ("group_id" = i64, Path, description = "Group id")),
    responses((status = 200, body = [FolderTagView]), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody), (status = 422, body = super::ErrorBody)))]
pub async fn set_folder_tag(
    State(state): State<AppState>,
    user: Caller,
    Path((id, group)): Path<(i64, i64)>,
    ApiJson(body): ApiJson<TagRequest>,
) -> Result<Json<Vec<FolderTagView>>, ApiError> {
    folder_tag(state, &user, id, group, Some(body.choice_id)).await
}

/// Clears a folder's tag in a group.
#[utoipa::path(delete, path = "/api/v2/folders/{id}/tags/{group_id}", tag = "tags",
    params(("id" = i64, Path, description = "Folder id"), ("group_id" = i64, Path, description = "Group id")),
    responses((status = 200, body = [FolderTagView]), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody)))]
pub async fn unset_folder_tag(
    State(state): State<AppState>,
    user: Caller,
    Path((id, group)): Path<(i64, i64)>,
) -> Result<Json<Vec<FolderTagView>>, ApiError> {
    folder_tag(state, &user, id, group, None).await
}
