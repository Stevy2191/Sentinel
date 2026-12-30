//! `/api/v2/auth/directory`: sign-in with Active Directory, and which groups
//! there give what (administrators). The connection itself is settings,
//! `directory.*`. Developer notes: `v2/docs/dev/active-directory.md`.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use sentinel_directory::Kind;
use sentinel_store::directory::Group;
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use super::auth::{Caller, field_error};
use super::{ApiError, ApiJson, AppState};
use crate::directory::DirectoryError;
use crate::directory::groups::{AddError, Gives};
use crate::roles::{AccessInput, RoleError};

/// The `/api/v2/auth` routes for Active Directory.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/directory", get(overview))
        .route("/directory/sync", post(sync))
        .route("/directory/test", post(test))
        .route("/directory/person", post(person))
        .route("/directory/search", get(search))
        .route("/directory/groups", post(add_group))
        .route("/directory/groups/{id}", put(change_group).delete(remove_group))
}

/// Active Directory as Sentinel uses it.
#[derive(Debug, Serialize, ToSchema)]
pub struct DirectoryView {
    /// Everything is set and it is on.
    pub on: bool,
    /// Keeping up with it.
    pub sync: DirectorySyncView,
    /// Who gets in.
    pub groups: Vec<DirectoryGroupView>,
}

/// How keeping up with it goes.
#[derive(Debug, Serialize, ToSchema)]
pub struct DirectorySyncView {
    /// When it last worked (RFC 3339, UTC).
    pub at: Option<String>,
    /// Why it did not the last time.
    pub error: Option<String>,
    /// How many people get in.
    pub people: i64,
}

/// A group (or one person) there and what it gives.
#[derive(Debug, Serialize, ToSchema)]
pub struct DirectoryGroupView {
    /// Id.
    pub id: i64,
    /// Its id in Active Directory (objectGUID).
    #[schema(value_type = String)]
    pub guid: Uuid,
    /// `group` or `person`.
    pub kind: String,
    /// Name.
    pub name: String,
    /// Roles it gives.
    pub role_ids: Vec<i64>,
    /// Folders and sites its people are limited to; empty: everywhere.
    pub scope: Vec<i64>,
    /// The user group its people are in too, to get alerts with it.
    pub user_group_id: Option<i64>,
    /// How many people get in through it.
    pub people: i64,
    /// Active Directory does not have it any more.
    pub missing: bool,
}

impl DirectoryGroupView {
    fn of(g: Group, people: i64) -> Self {
        Self {
            id: g.id,
            guid: g.guid,
            kind: g.kind,
            name: g.name,
            role_ids: g.roles,
            scope: g.scope,
            user_group_id: g.user_group_id,
            people,
            missing: g.missing,
        }
    }
}

/// A group or person to add.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct DirectoryGroupRequest {
    /// Its id in Active Directory, from the search. A change keeps the one
    /// it has.
    #[schema(value_type = String)]
    pub guid: Uuid,
    /// Role ids (at least one).
    pub role_ids: Vec<i64>,
    /// Folder or site ids; empty: everywhere.
    #[serde(default)]
    pub scope: Vec<i64>,
    /// A user group its people are put in.
    #[serde(default)]
    pub user_group_id: Option<i64>,
}

impl DirectoryGroupRequest {
    fn gives(self) -> Gives {
        Gives {
            access: AccessInput {
                role_ids: self.role_ids,
                scope: self.scope,
            },
            user_group_id: self.user_group_id,
        }
    }
}

/// What a test of the servers found.
#[derive(Debug, Serialize, ToSchema)]
pub struct DirectoryTestView {
    /// Every server, in order.
    pub servers: Vec<DirectoryServerView>,
    /// It works, but could be better.
    pub warnings: Vec<String>,
}

/// One domain controller.
#[derive(Debug, Serialize, ToSchema)]
pub struct DirectoryServerView {
    /// As it is set.
    pub server: String,
    /// What is wrong with it.
    pub error: Option<String>,
}

/// Whom to look for.
#[derive(Debug, Deserialize, ToSchema)]
pub struct DirectoryPersonRequest {
    /// A sign-in name.
    pub username: String,
}

/// Whether someone would get in.
#[derive(Debug, Serialize, ToSchema)]
pub struct DirectoryPersonView {
    /// Name.
    pub name: String,
    /// Windows name.
    pub username: String,
    /// The groups here that let them in.
    pub matched: Vec<String>,
    /// Why they do not get in.
    pub refused: Option<String>,
}

/// What to look for.
#[derive(Debug, Deserialize, IntoParams)]
pub struct DirectorySearch {
    /// The start of a name.
    pub q: String,
}

/// Something in Active Directory.
#[derive(Debug, Serialize, ToSchema)]
pub struct DirectoryEntryView {
    /// Its id there.
    #[schema(value_type = String)]
    pub guid: Uuid,
    /// `group` or `person`.
    pub kind: String,
    /// Name.
    pub name: String,
    /// Where a group is; the Windows name of a person.
    pub detail: String,
    /// Why it cannot be added.
    pub refused: Option<String>,
}

fn directory_error(e: DirectoryError) -> ApiError {
    if e.is_internal() {
        ApiError::internal(e)
    } else {
        ApiError::Conflict(e.to_string())
    }
}

fn role_error(e: RoleError) -> ApiError {
    match e {
        RoleError::Invalid(field, why) => field_error(field, &why),
        RoleError::NotFound(_) => ApiError::NotFound(e.to_string()),
        e => ApiError::internal(e),
    }
}

fn require_admin(caller: &Caller) -> Result<(), ApiError> {
    if caller.access.admin {
        Ok(())
    } else {
        Err(ApiError::Forbidden)
    }
}

/// Active Directory: whether it is on, how keeping up goes, and who gets in
/// (administrators).
#[utoipa::path(get, path = "/api/v2/auth/directory", tag = "auth",
    responses((status = 200, body = DirectoryView), (status = 403, body = super::ErrorBody)))]
pub async fn overview(
    State(state): State<AppState>,
    caller: Caller,
) -> Result<Json<DirectoryView>, ApiError> {
    require_admin(&caller)?;
    let directory = state.accounts.directory();
    let (sync, groups, people) = directory.overview().await.map_err(ApiError::internal)?;
    Ok(Json(DirectoryView {
        on: directory.is_on().await.map_err(ApiError::internal)?,
        sync: DirectorySyncView {
            at: sync.at,
            error: sync.error,
            people,
        },
        groups: groups
            .into_iter()
            .map(|(g, n)| DirectoryGroupView::of(g, n))
            .collect(),
    }))
}

/// Brings every account up to date now (administrators).
#[utoipa::path(post, path = "/api/v2/auth/directory/sync", tag = "auth",
    responses((status = 204, description = "Up to date"), (status = 403, body = super::ErrorBody),
              (status = 409, description = "It did not work, and why; nothing changed", body = super::ErrorBody)))]
pub async fn sync(State(state): State<AppState>, caller: Caller) -> Result<StatusCode, ApiError> {
    require_admin(&caller)?;
    let directory = state.accounts.directory();
    if !directory.is_on().await.map_err(ApiError::internal)? {
        return Err(ApiError::Conflict(
            "Active Directory is not turned on.".to_owned(),
        ));
    }
    directory.sync().await.map_err(directory_error)?;
    Ok(StatusCode::NO_CONTENT)
}

/// Asks every domain controller with the saved settings (administrators).
#[utoipa::path(post, path = "/api/v2/auth/directory/test", tag = "auth",
    responses((status = 200, body = DirectoryTestView), (status = 403, body = super::ErrorBody),
              (status = 409, description = "Something is not set, and what", body = super::ErrorBody)))]
pub async fn test(
    State(state): State<AppState>,
    caller: Caller,
) -> Result<Json<DirectoryTestView>, ApiError> {
    require_admin(&caller)?;
    caller.require_person()?;
    let found = state.accounts.directory().test().await.map_err(directory_error)?;
    Ok(Json(DirectoryTestView {
        servers: found
            .servers
            .into_iter()
            .map(|(server, error)| DirectoryServerView { server, error })
            .collect(),
        warnings: found.warnings,
    }))
}

/// Whether someone would get in, and through what (administrators). No
/// password is needed.
#[utoipa::path(post, path = "/api/v2/auth/directory/person", tag = "auth", request_body = DirectoryPersonRequest,
    responses((status = 200, body = DirectoryPersonView), (status = 403, body = super::ErrorBody),
              (status = 409, description = "Active Directory does not answer, and why", body = super::ErrorBody),
              (status = 422, description = "Nobody has this name", body = super::ErrorBody)))]
pub async fn person(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(body): ApiJson<DirectoryPersonRequest>,
) -> Result<Json<DirectoryPersonView>, ApiError> {
    require_admin(&caller)?;
    caller.require_person()?;
    let directory = state.accounts.directory();
    let Some((person, groups)) = directory.who(&body.username).await.map_err(directory_error)? else {
        return Err(field_error(
            "username",
            "Nobody in Active Directory has this name.",
        ));
    };
    let refused = match person.out_of_use {
        Some(why) => Some(format!("{}.", why.reason())),
        None if groups.is_empty() => Some("In none of the groups here.".to_owned()),
        None => None,
    };
    Ok(Json(DirectoryPersonView {
        name: person.name,
        username: person.account,
        matched: groups.into_iter().map(|g| g.name).collect(),
        refused,
    }))
}

/// Groups and people whose name starts with `q` (administrators).
#[utoipa::path(get, path = "/api/v2/auth/directory/search", tag = "auth", params(DirectorySearch),
    responses((status = 200, body = [DirectoryEntryView]), (status = 403, body = super::ErrorBody),
              (status = 409, description = "Active Directory does not answer, and why", body = super::ErrorBody)))]
pub async fn search(
    State(state): State<AppState>,
    caller: Caller,
    Query(asked): Query<DirectorySearch>,
) -> Result<Json<Vec<DirectoryEntryView>>, ApiError> {
    require_admin(&caller)?;
    let q: String = asked.q.chars().take(128).collect();
    let found = state
        .accounts
        .directory()
        .search(&q)
        .await
        .map_err(directory_error)?;
    Ok(Json(
        found
            .into_iter()
            .map(|e| DirectoryEntryView {
                refused: e
                    .refused()
                    .map(str::to_owned)
                    .or_else(|| e.out_of_use.map(|why| format!("{}.", why.reason()))),
                detail: match e.kind {
                    Kind::Group => e.place(),
                    Kind::Person => e.account,
                },
                kind: match e.kind {
                    Kind::Group => "group",
                    Kind::Person => "person",
                }
                .to_owned(),
                guid: e.guid,
                name: e.name,
            })
            .collect(),
    ))
}

/// Adds a group or person. Its people have an account within moments.
#[utoipa::path(post, path = "/api/v2/auth/directory/groups", tag = "auth", request_body = DirectoryGroupRequest,
    responses((status = 201, body = DirectoryGroupView), (status = 403, body = super::ErrorBody),
              (status = 409, description = "Active Directory does not answer, and why", body = super::ErrorBody),
              (status = 422, body = super::ErrorBody)))]
pub async fn add_group(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(body): ApiJson<DirectoryGroupRequest>,
) -> Result<(StatusCode, Json<DirectoryGroupView>), ApiError> {
    require_admin(&caller)?;
    caller.require_person()?;
    let directory = state.accounts.directory();
    let group = directory
        .add_group(body.guid, &body.gives(), &caller.actor(), &caller.origin())
        .await
        .map_err(|e| match e {
            AddError::Directory(e) => directory_error(e),
            AddError::Role(e) => role_error(e),
        })?;
    directory.wake();
    Ok((StatusCode::CREATED, Json(DirectoryGroupView::of(group, 0))))
}

/// Changes what a group gives; its people have it at once.
#[utoipa::path(put, path = "/api/v2/auth/directory/groups/{id}", tag = "auth",
    params(("id" = i64, Path, description = "Group id")), request_body = DirectoryGroupRequest,
    responses((status = 204, description = "Changed"), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody), (status = 422, body = super::ErrorBody)))]
pub async fn change_group(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
    ApiJson(body): ApiJson<DirectoryGroupRequest>,
) -> Result<StatusCode, ApiError> {
    require_admin(&caller)?;
    caller.require_person()?;
    state
        .accounts
        .directory()
        .change_group(id, &body.gives(), &caller.actor(), &caller.origin())
        .await
        .map_err(role_error)?;
    Ok(StatusCode::NO_CONTENT)
}

/// Takes a group away; its people lose what it gave at once.
#[utoipa::path(delete, path = "/api/v2/auth/directory/groups/{id}", tag = "auth",
    params(("id" = i64, Path, description = "Group id")),
    responses((status = 204, description = "Gone"), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody)))]
pub async fn remove_group(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    require_admin(&caller)?;
    caller.require_person()?;
    state
        .accounts
        .directory()
        .remove_group(id, &caller.actor(), &caller.origin())
        .await
        .map_err(role_error)?;
    Ok(StatusCode::NO_CONTENT)
}
