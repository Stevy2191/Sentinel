//! `/api/v2/auth/...` for "Your profile": preferences, signed-in browsers
//! and changing the authenticator app. Password, passkeys and recovery
//! codes are in `auth.rs` and `passkeys.rs`. Developer notes:
//! `v2/docs/dev/sessions.md`, `mfa.md` and `web.md`.

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{delete, get, patch, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::json;
use utoipa::ToSchema;

use super::auth::{CurrentUser, RecentMfa, audit, field_error, idle_seconds};
use super::{ApiError, ApiJson, AppState};
use crate::accounts::mfa::{AuthenticatorChange, TotpSetup};
use crate::accounts::preferences::{Preferences, PreferencesChange, PreferencesError};

/// The routes, merged into `/api/v2/auth`.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/preferences", patch(change_preferences))
        .route("/sessions", get(sessions))
        .route("/sessions/{id}", delete(end_session))
        .route("/sign-out-others", post(sign_out_others))
        .route("/authenticator", post(authenticator_start))
        .route("/authenticator/confirm", post(authenticator_confirm))
}

/// Changes your own preferences (they come with `GET /auth/me`).
#[utoipa::path(
    patch, path = "/api/v2/auth/preferences", tag = "auth",
    request_body = PreferencesChange,
    responses(
        (status = 200, description = "All preferences after the change", body = Preferences),
        (status = 401, description = "Not signed in", body = super::ErrorBody),
        (status = 422, description = "A value is wrong", body = super::ErrorBody),
    )
)]
pub async fn change_preferences(
    State(state): State<AppState>,
    CurrentUser(session): CurrentUser,
    ApiJson(body): ApiJson<PreferencesChange>,
) -> Result<Json<Preferences>, ApiError> {
    Preferences::change(&state.store, session.user.id, &body)
        .await
        .map(Json)
        .map_err(|e| match e {
            PreferencesError::Invalid(field, why) => field_error(field, why),
            PreferencesError::Store(e) => ApiError::internal(e),
        })
}

/// A browser you are signed in on.
#[derive(Debug, Serialize, ToSchema)]
pub struct SessionInfo {
    /// Session id.
    pub id: i64,
    /// This is the browser asking.
    pub current: bool,
    /// Signed in at.
    pub created_at: String,
    /// Last used (to the minute).
    pub last_seen_at: String,
    /// Address it signed in from.
    pub source_ip: Option<String>,
    /// The browser's user agent.
    pub user_agent: Option<String>,
}

/// Browsers you are signed in on, last used first.
#[utoipa::path(
    get, path = "/api/v2/auth/sessions", tag = "auth",
    responses(
        (status = 200, description = "Your sessions", body = [SessionInfo]),
        (status = 401, description = "Not signed in", body = super::ErrorBody),
    )
)]
pub async fn sessions(
    State(state): State<AppState>,
    CurrentUser(session): CurrentUser,
) -> Result<Json<Vec<SessionInfo>>, ApiError> {
    let rows = state
        .store
        .user_sessions(session.user.id, idle_seconds(&state).await?)
        .await
        .map_err(ApiError::internal)?;
    Ok(Json(
        rows.into_iter()
            .map(|r| SessionInfo {
                current: r.id == session.session_id,
                id: r.id,
                created_at: r.created_at,
                last_seen_at: r.last_seen_at,
                source_ip: r.source_ip.map(|ip| ip.to_string()),
                user_agent: r.user_agent,
            })
            .collect(),
    ))
}

/// Signs one of your browsers out.
#[utoipa::path(
    delete, path = "/api/v2/auth/sessions/{id}", tag = "auth",
    params(("id" = i64, Path, description = "Session id")),
    responses(
        (status = 204, description = "Signed out"),
        (status = 401, description = "Not signed in", body = super::ErrorBody),
        (status = 404, description = "Not one of your sessions", body = super::ErrorBody),
    )
)]
pub async fn end_session(
    State(state): State<AppState>,
    CurrentUser(session): CurrentUser,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    if !state
        .store
        .delete_own_session(session.user.id, id)
        .await
        .map_err(ApiError::internal)?
    {
        return Err(ApiError::NotFound("No such session.".to_owned()));
    }
    audit(&state, &session, "auth.session_ended", json!({ "session": id })).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Signs you out in every browser but this one.
#[utoipa::path(
    post, path = "/api/v2/auth/sign-out-others", tag = "auth",
    responses(
        (status = 204, description = "Every other session ended"),
        (status = 401, description = "Not signed in", body = super::ErrorBody),
    )
)]
pub async fn sign_out_others(
    State(state): State<AppState>,
    CurrentUser(session): CurrentUser,
) -> Result<StatusCode, ApiError> {
    let n = state
        .store
        .delete_other_sessions(session.user.id, session.session_id)
        .await
        .map_err(ApiError::internal)?;
    audit(&state, &session, "auth.sign_out_others", json!({ "sessions": n })).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Starts adding an authenticator app, or replacing the one you have,
/// which keeps working until the new one is confirmed. Needs a recent
/// second step.
#[utoipa::path(
    post, path = "/api/v2/auth/authenticator", tag = "auth",
    responses(
        (status = 200, description = "A new secret to scan", body = TotpSetup),
        (status = 401, description = "Not signed in", body = super::ErrorBody),
        (status = 403, description = "Pass the second step again first (`mfa_step_up_required`)", body = super::ErrorBody),
    )
)]
pub async fn authenticator_start(
    State(state): State<AppState>,
    RecentMfa(session): RecentMfa,
) -> Result<Json<TotpSetup>, ApiError> {
    state
        .accounts
        .begin_authenticator_change(&session.user)
        .await
        .map(Json)
        .map_err(ApiError::internal)
}

/// A code from the new authenticator app.
#[derive(Debug, Deserialize, ToSchema)]
pub struct AuthenticatorCode {
    /// The 6-digit code.
    pub code: String,
}

/// The new authenticator app is in use.
#[derive(Debug, Serialize, ToSchema)]
pub struct AuthenticatorDone {
    /// When this was the account's first second step: ten recovery codes,
    /// shown only now. Otherwise the ones it has stay.
    pub recovery_codes: Option<Vec<String>>,
}

/// Puts the new authenticator app in use. As the account's first second
/// step, sign-in asks for it from now on.
#[utoipa::path(
    post, path = "/api/v2/auth/authenticator/confirm", tag = "auth",
    request_body = AuthenticatorCode,
    responses(
        (status = 200, description = "The new app is in use; save any recovery codes", body = AuthenticatorDone),
        (status = 401, description = "Not signed in", body = super::ErrorBody),
        (status = 403, description = "Pass the second step again first (`mfa_step_up_required`)", body = super::ErrorBody),
        (status = 422, description = "Wrong code", body = super::ErrorBody),
    )
)]
pub async fn authenticator_confirm(
    State(state): State<AppState>,
    RecentMfa(session): RecentMfa,
    ApiJson(body): ApiJson<AuthenticatorCode>,
) -> Result<Json<AuthenticatorDone>, ApiError> {
    match state
        .accounts
        .confirm_authenticator_change(&session.user, &body.code, &session.origin())
        .await
        .map_err(ApiError::internal)?
    {
        AuthenticatorChange::Done(recovery_codes) => Ok(Json(AuthenticatorDone { recovery_codes })),
        AuthenticatorChange::WrongCode => Err(field_error(
            "code",
            "That code does not match. Check that the app's clock is right and enter the current code.",
        )),
    }
}
