//! Sign-ins for devices (phase 3, B1): `/api/v2/credentials`. Developer
//! notes: `v2/docs/dev/credentials.md`.

use axum::extract::rejection::QueryRejection;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Json, Router};
use serde::Deserialize;
use utoipa::IntoParams;

use super::auth::Caller;
use super::{ApiError, ApiJson, AppState};
use crate::access::Permission;
use crate::credentials::{self, At, CredentialChoice, CredentialError, CredentialInput, CredentialView};

/// Routes merged into `/api/v2`.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/credentials", get(list).post(create))
        .route("/credentials/choices", get(choices))
        .route("/credentials/{id}", get(read).put(update).delete(remove))
}

fn error(e: CredentialError) -> ApiError {
    match e {
        CredentialError::NotFound => ApiError::NotFound(e.to_string()),
        CredentialError::Invalid(fields) => ApiError::Validation(fields),
        CredentialError::NotNow(why) => ApiError::Conflict(why),
        CredentialError::Secrets(e) => ApiError::internal(e),
        CredentialError::Store(e) => ApiError::internal(e),
    }
}

fn may_see(caller: &Caller) -> Result<(), ApiError> {
    caller.require_all_sites(Permission::CredentialsManage)
}

/// Whoever says where a credential is sent could have it sent to themselves.
fn may_change(caller: &Caller) -> Result<(), ApiError> {
    may_see(caller)?;
    caller.require_recent_mfa()
}

/// Credentials, by name, without their secrets.
#[utoipa::path(get, path = "/api/v2/credentials", tag = "credentials",
    responses((status = 200, body = [CredentialView]), (status = 403, body = super::ErrorBody)))]
pub async fn list(
    State(state): State<AppState>,
    caller: Caller,
) -> Result<Json<Vec<CredentialView>>, ApiError> {
    may_see(&caller)?;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let all = credentials::list(&mut conn, &state.settings).await;
    all.map(Json).map_err(ApiError::internal)
}

/// Where to choose for: one of the two, or neither for a rule.
#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
#[serde(default)]
pub struct ChoiceParams {
    /// The hosts of this folder.
    pub folder_id: Option<i64>,
    /// This host.
    pub host_id: Option<i64>,
}

/// Credentials to choose from in the setting `snmp.credentials`, by name,
/// for people who may change hosts.
#[utoipa::path(get, path = "/api/v2/credentials/choices", tag = "credentials", params(ChoiceParams),
    responses((status = 200, body = [CredentialChoice]), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody)))]
pub async fn choices(
    State(state): State<AppState>,
    caller: Caller,
    query: Result<Query<ChoiceParams>, QueryRejection>,
) -> Result<Json<Vec<CredentialChoice>>, ApiError> {
    caller.require(Permission::InventoryEdit)?;
    let Query(q) = query.map_err(|e| ApiError::BadRequest(e.body_text()))?;
    let scope = &caller.access.scope;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let at = match (q.host_id, q.folder_id) {
        (Some(_), Some(_)) => {
            return Err(ApiError::BadRequest(
                "Ask about a folder or a host, not both.".to_owned(),
            ));
        }
        (Some(id), None) => {
            sentinel_store::hosts::get(&mut conn, id, false)
                .await
                .map_err(ApiError::internal)?
                .filter(|h| scope.sees_folder(h.folder_id))
                .ok_or_else(|| ApiError::NotFound("The host was not found.".to_owned()))?;
            At::Host(id)
        }
        (None, Some(id)) => {
            sentinel_store::folders::get(&mut conn, id)
                .await
                .map_err(ApiError::internal)?
                .filter(|f| scope.sees_folder(f.id))
                .ok_or_else(|| ApiError::NotFound("The folder was not found.".to_owned()))?;
            At::Folder(id)
        }
        (None, None) => At::Anywhere,
    };
    let all = credentials::choices(&mut conn, scope, at).await;
    all.map(Json).map_err(ApiError::internal)
}

/// One credential, without its secrets.
#[utoipa::path(get, path = "/api/v2/credentials/{id}", tag = "credentials",
    params(("id" = i64, Path, description = "Credential id")),
    responses((status = 200, body = CredentialView), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody)))]
pub async fn read(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<Json<CredentialView>, ApiError> {
    may_see(&caller)?;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let one = credentials::get(&mut conn, &state.settings, id).await;
    one.map(Json).map_err(error)
}

async fn save(
    state: &AppState,
    caller: &Caller,
    id: Option<i64>,
    body: &CredentialInput,
) -> Result<CredentialView, ApiError> {
    may_change(caller)?;
    credentials::save(
        &state.store,
        &state.settings,
        id,
        body,
        &caller.actor(),
        &caller.origin(),
    )
    .await
    .map_err(error)
}

/// Makes a credential (asks for a recent MFA code).
#[utoipa::path(post, path = "/api/v2/credentials", tag = "credentials", request_body = CredentialInput,
    responses((status = 201, body = CredentialView), (status = 403, body = super::ErrorBody),
              (status = 409, body = super::ErrorBody), (status = 422, body = super::ErrorBody)))]
pub async fn create(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(body): ApiJson<CredentialInput>,
) -> Result<(StatusCode, Json<CredentialView>), ApiError> {
    let made = save(&state, &caller, None, &body).await?;
    Ok((StatusCode::CREATED, Json(made)))
}

/// Changes a credential (asks for a recent MFA code). Secrets that are left
/// out stay.
#[utoipa::path(put, path = "/api/v2/credentials/{id}", tag = "credentials", request_body = CredentialInput,
    params(("id" = i64, Path, description = "Credential id")),
    responses((status = 200, body = CredentialView), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody), (status = 422, body = super::ErrorBody)))]
pub async fn update(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
    ApiJson(body): ApiJson<CredentialInput>,
) -> Result<Json<CredentialView>, ApiError> {
    save(&state, &caller, Some(id), &body).await.map(Json)
}

/// Deletes a credential that nothing uses (asks for a recent MFA code).
#[utoipa::path(delete, path = "/api/v2/credentials/{id}", tag = "credentials",
    params(("id" = i64, Path, description = "Credential id")),
    responses((status = 204, description = "Deleted"), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody),
              (status = 409, description = "It is still used; the message says where", body = super::ErrorBody)))]
pub async fn remove(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    may_change(&caller)?;
    credentials::delete(
        &state.store,
        &state.settings,
        id,
        &caller.actor(),
        &caller.origin(),
    )
    .await
    .map_err(error)?;
    Ok(StatusCode::NO_CONTENT)
}
