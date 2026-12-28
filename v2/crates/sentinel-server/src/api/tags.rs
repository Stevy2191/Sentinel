//! Tags and labels endpoints (task C3): `/api/v2/tags` (groups and "Needs
//! a look"), `/api/v2/labels`, and `/api/v2/hosts/{id}/tags`,
//! `/api/v2/hosts/{id}/labels`, `/api/v2/folders/{id}/tags`. Everyone
//! reads what is in their scope; editing tag groups needs
//! `settings.manage`; tags and labels on hosts and folders, and accepting
//! or dismissing guesses, need `inventory.edit`.
//! Developer notes: `v2/docs/dev/tags.md`.

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use super::auth::{Caller, field_error};
use super::changes::{Op, hold};
use super::{ApiError, ApiJson, AppState};
use crate::access::{Permission, Scope};
use crate::labels::{LabelKeyView, LabelView, Labels};
use crate::tags::{FolderTagView, GroupInput, GroupView, HostTagView, SuggestionView, TagError, Tags};

/// The `/api/v2/tags` routes.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/groups", get(list_groups).post(create_group))
        .route("/groups/{id}", put(update_group).delete(delete_group))
        .route("/reset", post(reset))
        .route("/needs-a-look", get(needs_a_look))
        .route("/needs-a-look/accept", post(accept))
        .route("/needs-a-look/{host_id}/{group_id}", delete(dismiss))
}

/// Routes merged into `/api/v2/hosts`.
pub fn host_routes() -> Router<AppState> {
    Router::new()
        .route("/{id}/tags", get(host_tags))
        .route("/{id}/tags/{group_id}", put(set_host_tag).delete(unset_host_tag))
        .route("/{id}/labels", get(host_labels).put(set_host_labels))
}

/// The `/api/v2/labels` routes.
pub fn label_routes() -> Router<AppState> {
    Router::new().route("/", get(label_keys))
}

/// Routes merged into `/api/v2/folders`.
pub fn folder_routes() -> Router<AppState> {
    Router::new().route("/{id}/tags", get(folder_tags)).route(
        "/{id}/tags/{group_id}",
        put(set_folder_tag).delete(unset_folder_tag),
    )
}

pub(super) fn tag_error(e: TagError) -> ApiError {
    match e {
        TagError::NotFound(_) => ApiError::NotFound(e.to_string()),
        TagError::Invalid(field, msg) => field_error(field, &msg),
        TagError::Taken(_)
        | TagError::BuiltIn
        | TagError::InUse(_)
        | TagError::InHostGroup(_)
        | TagError::InRule(_) => ApiError::Conflict(e.to_string()),
        TagError::Store(e) => ApiError::internal(e),
    }
}

/// A choice in a group request.
#[derive(Debug, Deserialize, ToSchema)]
pub struct ChoiceRequest {
    /// An existing choice's id (to keep or rename it); none for a new one.
    #[serde(default)]
    pub id: Option<i64>,
    /// Name (1 to 64 characters).
    pub name: String,
}

/// A tag group's editable fields.
#[derive(Debug, Deserialize, ToSchema)]
pub struct GroupRequest {
    /// Name (1 to 64 characters; unique, any case).
    pub name: String,
    /// What it drives (at most 500 characters).
    #[serde(default)]
    pub description: String,
    /// Hidden from pickers.
    #[serde(default)]
    pub hidden: bool,
    /// All its choices, in order. Choices left out are deleted (refused
    /// for built-in choices and choices in use). The Site group takes none.
    #[serde(default)]
    pub choices: Vec<ChoiceRequest>,
}

impl From<GroupRequest> for GroupInput {
    fn from(r: GroupRequest) -> Self {
        Self {
            name: r.name,
            description: r.description,
            hidden: r.hidden,
            choices: r.choices.into_iter().map(|c| (c.id, c.name)).collect(),
        }
    }
}

/// A label to set.
#[derive(Debug, Deserialize, ToSchema)]
pub struct LabelRequest {
    /// Key: 1 to 64 letters, digits, `_`, `.` or `-` (lowercased).
    pub key: String,
    /// Value: 1 to 128 characters.
    pub value: String,
}

/// A host's own labels.
#[derive(Debug, Deserialize, ToSchema)]
pub struct LabelsRequest {
    /// All of them (at most 50); labels left out are removed. Automatic
    /// labels are not listed here and stay.
    pub labels: Vec<LabelRequest>,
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

/// Makes a tag group of your own.
#[utoipa::path(post, path = "/api/v2/tags/groups", tag = "tags", request_body = GroupRequest,
    responses((status = 201, body = GroupView), (status = 403, body = super::ErrorBody),
              (status = 409, body = super::ErrorBody), (status = 422, body = super::ErrorBody)))]
pub async fn create_group(
    State(state): State<AppState>,
    user: Caller,
    ApiJson(body): ApiJson<GroupRequest>,
) -> Result<(StatusCode, Json<GroupView>), ApiError> {
    user.require(Permission::SettingsManage)?;
    let input: GroupInput = body.into();
    hold(&state, &user, || Op::SaveTagGroup {
        id: None,
        input: input.clone(),
    })
    .await?;
    let g = Tags::new(state.store)
        .create_group(&input, &user.actor(), &user.origin())
        .await
        .map_err(tag_error)?;
    Ok((StatusCode::CREATED, Json(g)))
}

/// Renames, describes or hides a group and replaces its choices.
#[utoipa::path(put, path = "/api/v2/tags/groups/{id}", tag = "tags", request_body = GroupRequest,
    params(("id" = i64, Path, description = "Group id")),
    responses((status = 200, body = GroupView), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody), (status = 409, body = super::ErrorBody),
              (status = 422, body = super::ErrorBody)))]
pub async fn update_group(
    State(state): State<AppState>,
    user: Caller,
    Path(id): Path<i64>,
    ApiJson(body): ApiJson<GroupRequest>,
) -> Result<Json<GroupView>, ApiError> {
    user.require(Permission::SettingsManage)?;
    let input: GroupInput = body.into();
    hold(&state, &user, || Op::SaveTagGroup {
        id: Some(id),
        input: input.clone(),
    })
    .await?;
    Ok(Json(
        Tags::new(state.store)
            .update_group(id, &input, &user.actor(), &user.origin())
            .await
            .map_err(tag_error)?,
    ))
}

/// Deletes a group of your own (built-ins: 409).
#[utoipa::path(delete, path = "/api/v2/tags/groups/{id}", tag = "tags",
    params(("id" = i64, Path, description = "Group id")),
    responses((status = 204), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody), (status = 409, body = super::ErrorBody)))]
pub async fn delete_group(
    State(state): State<AppState>,
    user: Caller,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    user.require(Permission::SettingsManage)?;
    hold(&state, &user, || Op::DeleteTagGroup { id }).await?;
    Tags::new(state.store)
        .delete_group(id, &user.actor(), &user.origin())
        .await
        .map_err(tag_error)?;
    Ok(StatusCode::NO_CONTENT)
}

/// "Reset built-ins to defaults": built-in names, descriptions, order and
/// choices as shipped; your own groups and added choices stay.
#[utoipa::path(post, path = "/api/v2/tags/reset", tag = "tags",
    responses((status = 204), (status = 403, body = super::ErrorBody)))]
pub async fn reset(State(state): State<AppState>, user: Caller) -> Result<StatusCode, ApiError> {
    user.require(Permission::SettingsManage)?;
    hold(&state, &user, || Op::ResetTags).await?;
    Tags::new(state.store)
        .reset_built_ins(&user.actor(), &user.origin())
        .await
        .map_err(tag_error)?;
    Ok(StatusCode::NO_CONTENT)
}

/// Every label key on hosts in your scope, with its values, and the
/// automatic keys Sentinel sets.
#[utoipa::path(get, path = "/api/v2/labels", tag = "tags",
    responses((status = 200, body = [LabelKeyView]), (status = 401, body = super::ErrorBody)))]
pub async fn label_keys(
    State(state): State<AppState>,
    user: Caller,
) -> Result<Json<Vec<LabelKeyView>>, ApiError> {
    Ok(Json(
        Labels::new(state.store)
            .keys(&user.access.scope)
            .await
            .map_err(tag_error)?,
    ))
}

/// A host's labels.
#[utoipa::path(get, path = "/api/v2/hosts/{id}/labels", tag = "tags",
    params(("id" = i64, Path, description = "Host id")),
    responses((status = 200, body = [LabelView]), (status = 404, body = super::ErrorBody)))]
pub async fn host_labels(
    State(state): State<AppState>,
    user: Caller,
    Path(id): Path<i64>,
) -> Result<Json<Vec<LabelView>>, ApiError> {
    Ok(Json(
        Labels::new(state.store)
            .host_labels(&user.access.scope, id)
            .await
            .map_err(tag_error)?,
    ))
}

/// Replaces a host's own labels; automatic labels stay.
#[utoipa::path(put, path = "/api/v2/hosts/{id}/labels", tag = "tags", request_body = LabelsRequest,
    params(("id" = i64, Path, description = "Host id")),
    responses((status = 200, body = [LabelView]), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody), (status = 422, body = super::ErrorBody)))]
pub async fn set_host_labels(
    State(state): State<AppState>,
    user: Caller,
    Path(id): Path<i64>,
    ApiJson(body): ApiJson<LabelsRequest>,
) -> Result<Json<Vec<LabelView>>, ApiError> {
    user.require_on_host(&state.store, Permission::InventoryEdit, id)
        .await?;
    let input: Vec<_> = body.labels.into_iter().map(|l| (l.key, l.value)).collect();
    Ok(Json(
        Labels::new(state.store)
            .set_host_labels(&user.access.scope, id, &input, &user.actor(), &user.origin())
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
    let items: Vec<_> = body.items.iter().map(|i| (i.host_id, i.group_id)).collect();
    let hosts: Vec<_> = items.iter().map(|i| i.0).collect();
    user.require_on_hosts(&state.store, Permission::InventoryEdit, &hosts)
        .await?;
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
    user.require_on_host(&state.store, Permission::InventoryEdit, host)
        .await?;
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
    user.require_on_host(&state.store, Permission::InventoryEdit, id)
        .await?;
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
    user.require_everywhere(Permission::InventoryEdit)?;
    hold(&state, user, || Op::TagFolder { id, group, choice }).await?;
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
