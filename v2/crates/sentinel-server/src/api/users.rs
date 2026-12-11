//! `/api/v2/users`, `/api/v2/roles` and `/api/v2/permissions`: who can do
//! what, and where. Everything needs the `users.manage` permission;
//! changes also need a second step passed in the last few minutes. Nobody
//! grants more than they have (see [`crate::roles`]). Developer notes:
//! `v2/docs/dev/roles.md`.

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{delete, get, put};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use super::auth::{Caller, field_error};
use super::links::link_error;
use super::{ApiError, ApiJson, AppState};
use crate::access::{GrantView, PERMISSIONS, Permission};
use crate::roles::{
    AccessInput, InvitationView, InviteInput, RoleError, RoleInput, RoleView, Roles, UserAccessView,
};

/// The `/api/v2/users` routes.
pub fn user_routes() -> Router<AppState> {
    Router::new()
        .route("/", get(list_users))
        .route("/{id}/access", put(set_access))
        .route("/invitations", get(list_invitations).post(invite))
        .route("/invitations/{id}", delete(revoke))
}

/// The `/api/v2/roles` routes.
pub fn role_routes() -> Router<AppState> {
    Router::new()
        .route("/", get(list_roles).post(create_role))
        .route("/{id}", put(update_role).delete(delete_role))
}

/// The `/api/v2/permissions` route.
pub fn permission_routes() -> Router<AppState> {
    Router::new().route("/", get(permissions))
}

fn role_error(e: RoleError) -> ApiError {
    match e {
        RoleError::NotFound(_) => ApiError::NotFound(e.to_string()),
        RoleError::Invalid(field, msg) => field_error(field, &msg),
        RoleError::NameTaken | RoleError::BuiltIn | RoleError::InUse | RoleError::LastAdmin => {
            ApiError::Conflict(e.to_string())
        }
        RoleError::TooMuch => ApiError::Forbidden,
        RoleError::Link(e) => link_error(e, "password"),
        RoleError::Store(e) => ApiError::internal(e),
    }
}

/// Reads need `users.manage`.
fn may_read(caller: &Caller) -> Result<(), ApiError> {
    caller.require(Permission::UsersManage)
}

/// Changes need `users.manage` and a recent second step.
fn may_change(caller: &Caller) -> Result<(), ApiError> {
    caller.require(Permission::UsersManage)?;
    caller.require_recent_mfa()
}

/// A permission a role can include.
#[derive(Debug, Serialize, ToSchema)]
pub struct PermissionView {
    /// Key, e.g. `inventory.edit`.
    pub key: &'static str,
    /// Short name.
    pub name: &'static str,
    /// What it allows.
    pub description: &'static str,
    /// It is about hosts: a grant can limit it to host groups. Other
    /// permissions are only given everywhere.
    pub on_hosts: bool,
}

/// A role's editable fields.
#[derive(Debug, Deserialize, ToSchema)]
pub struct RoleRequest {
    /// Name (1 to 64 characters; unique, any case).
    pub name: String,
    /// What it is for (at most 500 characters).
    #[serde(default)]
    pub description: String,
    /// What the role allows where, in order (see `GET /api/v2/permissions`).
    #[serde(default)]
    pub grants: Vec<GrantView>,
    /// Shorthand: permission keys given everywhere, added as one more
    /// grant.
    #[serde(default)]
    pub permissions: Vec<String>,
}

impl From<RoleRequest> for RoleInput {
    fn from(r: RoleRequest) -> Self {
        let mut grants = r.grants;
        if !r.permissions.is_empty() {
            grants.push(GrantView {
                permissions: r.permissions,
                everywhere: true,
                host_groups: Vec::new(),
            });
        }
        Self {
            name: r.name,
            description: r.description,
            grants,
        }
    }
}

/// Roles and a scope to give someone.
#[derive(Debug, Deserialize, ToSchema)]
pub struct AccessRequest {
    /// Role ids (at least one); they may do what any of them allows.
    #[serde(default)]
    pub role_ids: Vec<i64>,
    /// Shorthand for one role.
    #[serde(default)]
    pub role_id: Option<i64>,
    /// Folders or sites the account is limited to (with everything
    /// below them); empty: everywhere. Administrators are never limited.
    #[serde(default)]
    pub scope: Vec<i64>,
}

impl From<AccessRequest> for AccessInput {
    fn from(r: AccessRequest) -> Self {
        Self {
            role_ids: r.role_ids.into_iter().chain(r.role_id).collect(),
            scope: r.scope,
        }
    }
}

/// Someone to invite.
#[derive(Debug, Deserialize, ToSchema)]
pub struct InviteRequest {
    /// Sign-in name the account will get.
    pub username: String,
    /// Name shown.
    pub display_name: String,
    /// Where to send the link.
    pub email: String,
    /// Role ids (at least one).
    #[serde(default)]
    pub role_ids: Vec<i64>,
    /// Shorthand for one role.
    #[serde(default)]
    pub role_id: Option<i64>,
    /// Scope; empty: everywhere.
    #[serde(default)]
    pub scope: Vec<i64>,
}

/// A sent invitation.
#[derive(Debug, Serialize, ToSchema)]
pub struct InvitedView {
    /// The invitation's id.
    pub id: i64,
}

/// Every permission a role can include.
#[utoipa::path(get, path = "/api/v2/permissions", tag = "users",
    responses((status = 200, body = [PermissionView]), (status = 403, body = super::ErrorBody)))]
pub async fn permissions(caller: Caller) -> Result<Json<Vec<PermissionView>>, ApiError> {
    may_read(&caller)?;
    Ok(Json(
        PERMISSIONS
            .iter()
            .map(|(_, i)| PermissionView {
                key: i.key,
                name: i.name,
                description: i.description,
                on_hosts: i.on_hosts,
            })
            .collect(),
    ))
}

/// Every role, built-in ones first.
#[utoipa::path(get, path = "/api/v2/roles", tag = "users",
    responses((status = 200, body = [RoleView]), (status = 403, body = super::ErrorBody)))]
pub async fn list_roles(
    State(state): State<AppState>,
    caller: Caller,
) -> Result<Json<Vec<RoleView>>, ApiError> {
    may_read(&caller)?;
    Ok(Json(Roles::new(state.store).list().await.map_err(role_error)?))
}

/// Makes a custom role.
#[utoipa::path(post, path = "/api/v2/roles", tag = "users", request_body = RoleRequest,
    responses((status = 201, body = RoleView), (status = 403, body = super::ErrorBody),
              (status = 409, body = super::ErrorBody), (status = 422, body = super::ErrorBody)))]
pub async fn create_role(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(body): ApiJson<RoleRequest>,
) -> Result<(StatusCode, Json<RoleView>), ApiError> {
    may_change(&caller)?;
    let role = Roles::new(state.store)
        .create(&caller.access, &body.into(), &caller.actor(), &caller.origin())
        .await
        .map_err(role_error)?;
    Ok((StatusCode::CREATED, Json(role)))
}

/// Changes a custom role; everyone who has it is signed out.
#[utoipa::path(put, path = "/api/v2/roles/{id}", tag = "users", request_body = RoleRequest,
    params(("id" = i64, Path, description = "Role id")),
    responses((status = 200, body = RoleView), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody), (status = 409, body = super::ErrorBody),
              (status = 422, body = super::ErrorBody)))]
pub async fn update_role(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
    ApiJson(body): ApiJson<RoleRequest>,
) -> Result<Json<RoleView>, ApiError> {
    may_change(&caller)?;
    Ok(Json(
        Roles::new(state.store)
            .update(
                &caller.access,
                id,
                &body.into(),
                &caller.actor(),
                &caller.origin(),
            )
            .await
            .map_err(role_error)?,
    ))
}

/// Deletes a custom role nobody has.
#[utoipa::path(delete, path = "/api/v2/roles/{id}", tag = "users",
    params(("id" = i64, Path, description = "Role id")),
    responses((status = 204), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody), (status = 409, body = super::ErrorBody)))]
pub async fn delete_role(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    may_change(&caller)?;
    Roles::new(state.store)
        .delete(&caller.access, id, &caller.actor(), &caller.origin())
        .await
        .map_err(role_error)?;
    Ok(StatusCode::NO_CONTENT)
}

/// Every account with its role and scope.
#[utoipa::path(get, path = "/api/v2/users", tag = "users",
    responses((status = 200, body = [UserAccessView]), (status = 403, body = super::ErrorBody)))]
pub async fn list_users(
    State(state): State<AppState>,
    caller: Caller,
) -> Result<Json<Vec<UserAccessView>>, ApiError> {
    may_read(&caller)?;
    Ok(Json(Roles::new(state.store).users().await.map_err(role_error)?))
}

/// Gives an account a role and scope; its sessions end so the change
/// applies at once.
#[utoipa::path(put, path = "/api/v2/users/{id}/access", tag = "users", request_body = AccessRequest,
    params(("id" = i64, Path, description = "User id")),
    responses((status = 200, body = UserAccessView), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody), (status = 409, body = super::ErrorBody),
              (status = 422, body = super::ErrorBody)))]
pub async fn set_access(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
    ApiJson(body): ApiJson<AccessRequest>,
) -> Result<Json<UserAccessView>, ApiError> {
    may_change(&caller)?;
    Ok(Json(
        Roles::new(state.store)
            .set_access(
                &caller.access,
                id,
                &body.into(),
                &caller.actor(),
                &caller.origin(),
            )
            .await
            .map_err(role_error)?,
    ))
}

/// Open invitations.
#[utoipa::path(get, path = "/api/v2/users/invitations", tag = "users",
    responses((status = 200, body = [InvitationView]), (status = 403, body = super::ErrorBody)))]
pub async fn list_invitations(
    State(state): State<AppState>,
    caller: Caller,
) -> Result<Json<Vec<InvitationView>>, ApiError> {
    may_read(&caller)?;
    Ok(Json(
        Roles::new(state.store).invitations().await.map_err(role_error)?,
    ))
}

/// Invites someone by email with a role and scope.
#[utoipa::path(post, path = "/api/v2/users/invitations", tag = "users", request_body = InviteRequest,
    responses((status = 201, body = InvitedView), (status = 403, body = super::ErrorBody),
              (status = 409, body = super::ErrorBody), (status = 422, body = super::ErrorBody),
              (status = 503, body = super::ErrorBody)))]
pub async fn invite(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(body): ApiJson<InviteRequest>,
) -> Result<(StatusCode, Json<InvitedView>), ApiError> {
    may_change(&caller)?;
    let input = InviteInput {
        username: body.username,
        display_name: body.display_name,
        email: body.email,
        access: AccessInput {
            role_ids: body.role_ids.into_iter().chain(body.role_id).collect(),
            scope: body.scope,
        },
    };
    let id = Roles::new(state.store)
        .invite(
            &state.accounts,
            &caller.access,
            &input,
            &caller.actor(),
            &caller.origin(),
        )
        .await
        .map_err(role_error)?;
    Ok((StatusCode::CREATED, Json(InvitedView { id })))
}

/// Revokes an open invitation.
#[utoipa::path(delete, path = "/api/v2/users/invitations/{id}", tag = "users",
    params(("id" = i64, Path, description = "Invitation id")),
    responses((status = 204), (status = 403, body = super::ErrorBody), (status = 404, body = super::ErrorBody)))]
pub async fn revoke(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    may_change(&caller)?;
    if Roles::new(state.store)
        .revoke(
            &state.accounts,
            &caller.access,
            id,
            &caller.actor(),
            &caller.origin(),
        )
        .await
        .map_err(role_error)?
    {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::NotFound("The invitation was not found.".to_owned()))
    }
}
