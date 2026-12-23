//! `/api/v2/tokens`: API tokens for scripts (task B8). People
//! whose roles let them change something manage their own; administrators
//! also see and revoke everyone's. For people who can only look, making and
//! using a token is refused. Tokens are made only from a browser session after a recent
//! second step, so a token can never make another token. Using a token:
//! `Authorization: Bearer sntl_...` on any endpoint that takes
//! [`Caller`]. Developer notes: `v2/docs/dev/api-tokens.md`.

use axum::extract::rejection::QueryRejection;
use axum::extract::{Path, Query, State};
use axum::http::{Method, StatusCode};
use axum::routing::{delete, get};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use super::auth::{Caller, Via, field_error};
use super::security::ClientInfo;
use super::{ApiError, ApiJson, AppState};
use crate::access::TokenScope;
use crate::api_tokens::{ApiTokens, Found, TokenError, TokenView};

/// The `/api/v2/tokens` routes.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/", get(list).post(create))
        .route("/{id}", delete(revoke))
}

fn token_error(e: TokenError) -> ApiError {
    match e {
        TokenError::Invalid(field, msg) => field_error(field, &msg),
        TokenError::TooMany => ApiError::Conflict(e.to_string()),
        TokenError::NotFound => ApiError::NotFound(e.to_string()),
        TokenError::Random(e) => ApiError::internal(e),
        TokenError::Store(e) => ApiError::internal(e),
    }
}

/// Checks a bearer token for [`Caller`]: unknown, expired or revoked
/// tokens and disabled owners are 401; an owner who must change their
/// password is 403 `password_change_required`; a `read` token may only
/// read (403 otherwise). [`Caller`] then refuses (403) tokens of owners who
/// can only look.
pub(super) async fn authenticate(
    state: &AppState,
    token: &str,
    method: &Method,
    client: &ClientInfo,
) -> Result<Found, ApiError> {
    let found = ApiTokens::new(state.store.clone())
        .authenticate(token, client.ip)
        .await
        .map_err(token_error)?
        .ok_or(ApiError::Unauthorized)?;
    if found.user.must_change_password {
        return Err(ApiError::PasswordChangeRequired);
    }
    if found.scope == TokenScope::Read && !matches!(*method, Method::GET | Method::HEAD) {
        return Err(ApiError::Forbidden);
    }
    Ok(found)
}

/// Which tokens to list.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ListParams {
    /// Everyone's tokens (administrators only); default: your own.
    pub all: Option<bool>,
}

/// A new token.
#[derive(Debug, Deserialize, ToSchema)]
pub struct TokenRequest {
    /// Name, such as `backup script` (1 to 64 characters).
    pub name: String,
    /// What it may do (default `read`).
    #[serde(default = "read")]
    pub scope: TokenScope,
    /// Days until it stops working: 1 to 365 (default 90).
    #[serde(default)]
    pub expires_in_days: Option<i32>,
}

fn read() -> TokenScope {
    TokenScope::Read
}

/// A token just made: the only time the secret is shown.
#[derive(Debug, Serialize, ToSchema)]
pub struct NewTokenView {
    /// The token. Copy it now; Sentinel keeps only a hash.
    pub token: String,
    /// Its details.
    #[serde(flatten)]
    pub details: TokenView,
}

/// Your tokens, or everyone's (`all=true`, administrators).
#[utoipa::path(get, path = "/api/v2/tokens", tag = "tokens", params(ListParams),
    responses((status = 200, body = [TokenView]), (status = 401, body = super::ErrorBody),
              (status = 403, body = super::ErrorBody)))]
pub async fn list(
    State(state): State<AppState>,
    caller: Caller,
    params: Result<Query<ListParams>, QueryRejection>,
) -> Result<Json<Vec<TokenView>>, ApiError> {
    let Query(params) = params.map_err(|e| ApiError::BadRequest(e.body_text()))?;
    let user = if params.all.unwrap_or(false) {
        if !caller.access.admin {
            return Err(ApiError::Forbidden);
        }
        None
    } else {
        Some(caller.user.id)
    };
    Ok(Json(
        ApiTokens::new(state.store)
            .list(user)
            .await
            .map_err(token_error)?,
    ))
}

/// Makes a token for yourself. Needs a browser session with a recent
/// second step (tokens cannot make tokens) and a role that lets you change
/// something.
#[utoipa::path(post, path = "/api/v2/tokens", tag = "tokens", request_body = TokenRequest,
    responses((status = 201, body = NewTokenView), (status = 403, body = super::ErrorBody),
              (status = 409, body = super::ErrorBody), (status = 422, body = super::ErrorBody)))]
pub async fn create(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(body): ApiJson<TokenRequest>,
) -> Result<(StatusCode, Json<NewTokenView>), ApiError> {
    // First, so nobody is asked for a second step in vain.
    if !caller.access.may_have_tokens() {
        return Err(ApiError::Forbidden);
    }
    caller.require_recent_mfa()?;
    let (token, details) = ApiTokens::new(state.store)
        .create(
            &caller.user,
            &body.name,
            body.scope,
            body.expires_in_days,
            &caller.actor(),
            &caller.origin(),
        )
        .await
        .map_err(token_error)?;
    Ok((StatusCode::CREATED, Json(NewTokenView { token, details })))
}

/// Revokes a token: your own, or anyone's if you are an administrator. A
/// token may revoke itself (a script retiring its own key).
#[utoipa::path(delete, path = "/api/v2/tokens/{id}", tag = "tokens",
    params(("id" = i64, Path, description = "Token id")),
    responses((status = 204), (status = 401, body = super::ErrorBody), (status = 404, body = super::ErrorBody)))]
pub async fn revoke(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    // A token revokes only itself; a person their own or, as an
    // administrator, anyone's.
    let (owner, any) = match &caller.via {
        Via::Token { id: own, .. } if *own != id => {
            return Err(ApiError::NotFound(TokenError::NotFound.to_string()));
        }
        Via::Token { .. } => (caller.user.id, false),
        Via::Session { .. } => (caller.user.id, caller.access.admin),
    };
    ApiTokens::new(state.store)
        .revoke(owner, any, id, &caller.actor(), &caller.origin())
        .await
        .map_err(token_error)?;
    Ok(StatusCode::NO_CONTENT)
}
