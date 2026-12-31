//! `/api/v2/folders`: the folder tree, sites, and settings set on folders.
//! Everyone signed in reads the folders in their scope; changes need the
//! `inventory.edit` permission. Developer notes: `v2/docs/dev/folders.md`.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::Value;
use utoipa::{IntoParams, ToSchema};

use super::auth::{Caller, field_error};
use super::changes::{Op, hold};
use super::{ApiError, ApiJson, AppState};
use crate::access::Permission;
use crate::folders::deletion::Deletion;
use crate::folders::{
    EffectiveSetting, FolderError, FolderInput, FolderListing, FolderView, Folders, SiteInput,
};

/// The `/api/v2/folders` routes.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/", get(list).post(create))
        .route("/{id}", get(read).put(update).delete(remove))
        .route("/{id}/deletion", get(deletion))
        .route("/{id}/move", post(move_folder))
        .route("/{id}/settings", get(settings))
        .route("/{id}/settings/{key}", put(set_setting).delete(unset_setting))
        .merge(super::tags::folder_routes())
}

pub(super) fn folder_error(e: FolderError) -> ApiError {
    match e {
        FolderError::NotFound => ApiError::NotFound(e.to_string()),
        FolderError::Invalid(field, msg) => field_error(field, &msg),
        FolderError::UnknownSetting(_) => ApiError::NotFound(e.to_string()),
        FolderError::NameTaken
        | FolderError::Root
        | FolderError::NotEmpty
        | FolderError::Cycle
        | FolderError::NestedSite
        | FolderError::OthersInside
        | FolderError::InUse(_)
        | FolderError::ScopeRoot => ApiError::Conflict(e.to_string()),
        FolderError::Store(e) => ApiError::internal(e),
    }
}

/// Site details.
#[derive(Debug, Default, Deserialize, ToSchema)]
pub struct SiteRequest {
    /// Postal address.
    #[serde(default)]
    pub address: Option<String>,
    /// Latitude (-90 to 90); give both or neither.
    #[serde(default)]
    pub latitude: Option<f64>,
    /// Longitude (-180 to 180).
    #[serde(default)]
    pub longitude: Option<f64>,
    /// Networks at the site, such as `10.20.0.0/16`.
    #[serde(default)]
    pub networks: Vec<String>,
}

/// A folder's editable fields.
#[derive(Debug, Deserialize, ToSchema)]
pub struct FolderRequest {
    /// Name (1 to 128 characters, no `/`; unique among its siblings).
    pub name: String,
    /// Notes (Markdown).
    #[serde(default)]
    pub notes: String,
    /// Site details; present makes the folder a site, absent makes it a
    /// plain folder.
    #[serde(default)]
    pub site: Option<SiteRequest>,
}

impl From<FolderRequest> for FolderInput {
    fn from(r: FolderRequest) -> Self {
        Self {
            name: r.name,
            notes: r.notes,
            site: r.site.map(|s| SiteInput {
                address: s.address,
                latitude: s.latitude,
                longitude: s.longitude,
                networks: s.networks,
            }),
        }
    }
}

/// A new folder.
#[derive(Debug, Deserialize, ToSchema)]
pub struct NewFolderRequest {
    /// The folder to create it in (1 is "All hosts").
    pub parent_id: i64,
    /// Its fields.
    #[serde(flatten)]
    pub folder: FolderRequest,
}

/// Where to move a folder.
#[derive(Debug, Deserialize, ToSchema)]
pub struct MoveRequest {
    /// The new parent folder.
    pub parent_id: i64,
}

/// A setting's new value.
#[derive(Debug, Deserialize, ToSchema)]
pub struct SettingValueRequest {
    /// The value (a number for intervals and attempts, a name for the time
    /// zone).
    pub value: Value,
}

/// Every folder, with its path, site and number of hosts.
#[utoipa::path(
    get, path = "/api/v2/folders", tag = "folders",
    responses(
        (status = 200, description = "All folders, \"All hosts\" first", body = [FolderListing]),
        (status = 401, description = "Not signed in", body = super::ErrorBody),
    )
)]
pub async fn list(
    State(state): State<AppState>,
    caller: Caller,
) -> Result<Json<Vec<FolderListing>>, ApiError> {
    Ok(Json(
        Folders::new(state.store)
            .list(&caller.access.scope)
            .await
            .map_err(folder_error)?,
    ))
}

/// Creates a folder, or a site when `site` is given.
#[utoipa::path(
    post, path = "/api/v2/folders", tag = "folders",
    request_body = NewFolderRequest,
    responses(
        (status = 201, description = "Created", body = FolderView),
        (status = 409, description = "Name taken, or a site inside a site", body = super::ErrorBody),
        (status = 422, description = "A field is wrong", body = super::ErrorBody),
    )
)]
pub async fn create(
    State(state): State<AppState>,
    user: Caller,
    ApiJson(body): ApiJson<NewFolderRequest>,
) -> Result<(StatusCode, Json<FolderView>), ApiError> {
    user.require_everywhere(Permission::InventoryEdit)?;
    let input: FolderInput = body.folder.into();
    hold(&state, &user, || Op::CreateFolder {
        parent: body.parent_id,
        input: input.clone(),
    })
    .await?;
    let view = Folders::new(state.store)
        .create(
            &user.access.scope,
            body.parent_id,
            &input,
            &user.actor(),
            &user.origin(),
        )
        .await
        .map_err(folder_error)?;
    Ok((StatusCode::CREATED, Json(view)))
}

/// One folder.
#[utoipa::path(
    get, path = "/api/v2/folders/{id}", tag = "folders",
    params(("id" = i64, Path, description = "Folder id")),
    responses(
        (status = 200, description = "The folder", body = FolderView),
        (status = 404, description = "No such folder", body = super::ErrorBody),
    )
)]
pub async fn read(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<Json<FolderView>, ApiError> {
    Ok(Json(
        Folders::new(state.store)
            .get(&caller.access.scope, id)
            .await
            .map_err(folder_error)?,
    ))
}

/// Replaces a folder's name, notes and site details.
#[utoipa::path(
    put, path = "/api/v2/folders/{id}", tag = "folders",
    params(("id" = i64, Path, description = "Folder id")),
    request_body = FolderRequest,
    responses(
        (status = 200, description = "Updated", body = FolderView),
        (status = 404, description = "No such folder", body = super::ErrorBody),
        (status = 409, description = "Name taken, or a site inside a site", body = super::ErrorBody),
        (status = 422, description = "A field is wrong", body = super::ErrorBody),
    )
)]
pub async fn update(
    State(state): State<AppState>,
    user: Caller,
    Path(id): Path<i64>,
    ApiJson(body): ApiJson<FolderRequest>,
) -> Result<Json<FolderView>, ApiError> {
    user.require_everywhere(Permission::InventoryEdit)?;
    let input: FolderInput = body.into();
    hold(&state, &user, || Op::UpdateFolder {
        id,
        input: input.clone(),
    })
    .await?;
    Ok(Json(
        Folders::new(state.store)
            .update(&user.access.scope, id, &input, &user.actor(), &user.origin())
            .await
            .map_err(folder_error)?,
    ))
}

/// What deleting this folder takes along, and what has to change first.
/// Nothing is deleted.
#[utoipa::path(
    get, path = "/api/v2/folders/{id}/deletion", tag = "folders",
    params(("id" = i64, Path, description = "Folder id")),
    responses(
        (status = 200, description = "What goes with it, and what is in the way", body = Deletion),
        (status = 404, description = "No such folder", body = super::ErrorBody),
        (status = 409, description = "\"All hosts\", or the folder your access is limited to", body = super::ErrorBody),
    )
)]
pub async fn deletion(
    State(state): State<AppState>,
    user: Caller,
    Path(id): Path<i64>,
) -> Result<Json<Deletion>, ApiError> {
    user.require_everywhere(Permission::InventoryEdit)?;
    Ok(Json(
        Folders::new(state.store)
            .deletion(&user.access.scope, id)
            .await
            .map_err(folder_error)?,
    ))
}

/// Which folders go with the one that is deleted.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct DeleteQuery {
    /// Ids of every folder inside it, with commas, as `/deletion` lists
    /// them. Leave it out for a folder without any.
    #[serde(default)]
    pub with: Option<String>,
}

/// Deletes a folder, with the folders inside it that are named. Refused
/// while a host is in one of them or something uses one.
#[utoipa::path(
    delete, path = "/api/v2/folders/{id}", tag = "folders",
    params(("id" = i64, Path, description = "Folder id"), DeleteQuery),
    responses(
        (status = 204, description = "Deleted"),
        (status = 404, description = "No such folder", body = super::ErrorBody),
        (status = 409, description = "Other folders are inside, a host is, something uses it, or it is \"All hosts\"", body = super::ErrorBody),
        (status = 422, description = "`with` is not a list of ids", body = super::ErrorBody),
    )
)]
pub async fn remove(
    State(state): State<AppState>,
    user: Caller,
    Path(id): Path<i64>,
    Query(query): Query<DeleteQuery>,
) -> Result<StatusCode, ApiError> {
    user.require_everywhere(Permission::InventoryEdit)?;
    let with = query
        .with
        .as_deref()
        .unwrap_or_default()
        .split(',')
        .filter(|t| !t.is_empty())
        .map(|t| t.trim().parse::<i64>())
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| field_error("with", "Give folder ids with commas between them."))?;
    hold(&state, &user, || Op::DeleteFolder {
        id,
        with: with.clone(),
    })
    .await?;
    Folders::new(state.store)
        .delete(&user.access.scope, id, &with, &user.actor(), &user.origin())
        .await
        .map_err(folder_error)?;
    Ok(StatusCode::NO_CONTENT)
}

/// Moves a folder, with everything in it.
#[utoipa::path(
    post, path = "/api/v2/folders/{id}/move", tag = "folders",
    params(("id" = i64, Path, description = "Folder id")),
    request_body = MoveRequest,
    responses(
        (status = 200, description = "Moved", body = FolderView),
        (status = 404, description = "No such folder", body = super::ErrorBody),
        (status = 409, description = "Into itself, a site into a site, name taken, or \"All hosts\"", body = super::ErrorBody),
    )
)]
pub async fn move_folder(
    State(state): State<AppState>,
    user: Caller,
    Path(id): Path<i64>,
    ApiJson(body): ApiJson<MoveRequest>,
) -> Result<Json<FolderView>, ApiError> {
    user.require_everywhere(Permission::InventoryEdit)?;
    hold(&state, &user, || Op::MoveFolder {
        id,
        parent: body.parent_id,
    })
    .await?;
    Ok(Json(
        Folders::new(state.store)
            .move_to(
                &user.access.scope,
                id,
                body.parent_id,
                &user.actor(),
                &user.origin(),
            )
            .await
            .map_err(folder_error)?,
    ))
}

/// Every inherited setting at this folder: its value and where it comes
/// from (set here, an ancestor folder, or the global default).
#[utoipa::path(
    get, path = "/api/v2/folders/{id}/settings", tag = "folders",
    params(("id" = i64, Path, description = "Folder id")),
    responses(
        (status = 200, description = "Settings and their sources", body = [EffectiveSetting]),
        (status = 404, description = "No such folder", body = super::ErrorBody),
    )
)]
pub async fn settings(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<Json<Vec<EffectiveSetting>>, ApiError> {
    Ok(Json(
        Folders::new(state.store)
            .effective_settings(&caller.access.scope, id)
            .await
            .map_err(folder_error)?,
    ))
}

/// Sets a setting on this folder; folders below inherit it.
#[utoipa::path(
    put, path = "/api/v2/folders/{id}/settings/{key}", tag = "folders",
    params(
        ("id" = i64, Path, description = "Folder id"),
        ("key" = String, Path, description = "Setting key, e.g. check.interval_seconds"),
    ),
    request_body = SettingValueRequest,
    responses(
        (status = 204, description = "Set"),
        (status = 404, description = "No such folder or setting", body = super::ErrorBody),
        (status = 422, description = "Value not accepted (`fields.value`)", body = super::ErrorBody),
    )
)]
pub async fn set_setting(
    State(state): State<AppState>,
    user: Caller,
    Path((id, key)): Path<(i64, String)>,
    ApiJson(body): ApiJson<SettingValueRequest>,
) -> Result<StatusCode, ApiError> {
    user.require_everywhere(Permission::InventoryEdit)?;
    hold(&state, &user, || Op::SetFolderSetting {
        id,
        key: key.clone(),
        value: body.value.clone(),
    })
    .await?;
    Folders::new(state.store)
        .set_setting(
            &user.access.scope,
            id,
            &key,
            &body.value,
            &user.actor(),
            &user.origin(),
        )
        .await
        .map_err(folder_error)?;
    Ok(StatusCode::NO_CONTENT)
}

/// Removes a setting from this folder, so it inherits again.
#[utoipa::path(
    delete, path = "/api/v2/folders/{id}/settings/{key}", tag = "folders",
    params(
        ("id" = i64, Path, description = "Folder id"),
        ("key" = String, Path, description = "Setting key"),
    ),
    responses(
        (status = 204, description = "Removed (or was not set here)"),
        (status = 404, description = "No such setting", body = super::ErrorBody),
    )
)]
pub async fn unset_setting(
    State(state): State<AppState>,
    user: Caller,
    Path((id, key)): Path<(i64, String)>,
) -> Result<StatusCode, ApiError> {
    user.require_everywhere(Permission::InventoryEdit)?;
    hold(&state, &user, || Op::UnsetFolderSetting { id, key: key.clone() }).await?;
    Folders::new(state.store)
        .unset_setting(&user.access.scope, id, &key, &user.actor(), &user.origin())
        .await
        .map_err(folder_error)?;
    Ok(StatusCode::NO_CONTENT)
}
