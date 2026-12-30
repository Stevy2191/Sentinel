//! Public endpoints for email links, under `/api/v2/auth` (no session):
//! "Forgot your password?", the reset page, and accepting an invitation.
//! `/api/v2/acknowledge` is the same for the link in an alert.
//! Sending invitations is an admin action under `/api/v2/users/invitations`
//! (`api/users.rs`). Developer notes: `v2/docs/dev/invitations.md`.

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use secrecy::SecretString;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use super::auth::{UserView, field_error};
use super::security::ClientInfo;
use super::{ApiError, ApiJson, AppState};
use crate::accounts::AccountError;
use crate::accounts::links::LinkError;
use crate::alerts::ack::{self, AckError, AckView};
use crate::mail::MailError;

/// The email-link routes (merged into `/api/v2/auth`).
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/password-reset", post(reset_request))
        .route("/password-reset/check", post(reset_check))
        .route("/password-reset/finish", post(reset_finish))
        .route("/invitation/check", post(invitation_check))
        .route("/invitation/accept", post(invitation_accept))
}

/// The link in an alert (`/api/v2/acknowledge`).
pub fn acknowledge_routes() -> Router<AppState> {
    Router::new()
        .route("/", post(acknowledge))
        .route("/check", post(acknowledge_check))
}

fn ack_error(e: AckError) -> ApiError {
    match e {
        AckError::BadLink => field_error("token", &e.to_string()),
        AckError::Forbidden => ApiError::Forbidden,
        AckError::Store(e) => ApiError::internal(e),
    }
}

/// Maps a link error; `password_field` names the password in the request.
pub(super) fn link_error(e: LinkError, password_field: &str) -> ApiError {
    match e {
        LinkError::NotConfigured(_) | LinkError::Mail(MailError::NotConfigured(_)) => {
            ApiError::Conflict(e.to_string())
        }
        LinkError::Mail(MailError::BadAddress(_)) => field_error("email", &e.to_string()),
        LinkError::Mail(e) => ApiError::Unavailable(e.to_string()),
        LinkError::InvalidLink => field_error("token", &e.to_string()),
        LinkError::Account(AccountError::Password(problems)) => {
            let msg = problems.iter().map(|p| p.message()).collect::<Vec<_>>().join(" ");
            field_error(password_field, &msg)
        }
        LinkError::Account(e @ (AccountError::UsernameTaken | AccountError::EmailTaken)) => {
            ApiError::Conflict(e.to_string())
        }
        LinkError::Account(
            e @ (AccountError::InvalidUsername
            | AccountError::InvalidEmail
            | AccountError::InvalidDisplayName),
        ) => ApiError::BadRequest(e.to_string()),
        LinkError::Account(e) => ApiError::internal(e),
    }
}

/// "Forgot your password?"
#[derive(Debug, Deserialize, ToSchema)]
pub struct ResetRequest {
    /// User name or email address.
    pub login: String,
}

/// A link token (the part after `#token=` in the emailed link).
#[derive(Debug, Deserialize, ToSchema)]
#[schema(as = LinkTokenRequest)]
pub struct TokenRequest {
    /// The token.
    pub token: String,
}

/// Who a reset link is for.
#[derive(Debug, Serialize, ToSchema)]
pub struct ResetLinkView {
    /// The account's user name.
    pub username: String,
}

/// A new password from a reset link.
#[derive(Debug, Deserialize, ToSchema)]
pub struct ResetFinishRequest {
    /// The token.
    pub token: String,
    /// The new password.
    #[schema(value_type = String, format = Password)]
    pub new_password: SecretString,
}

/// The account an invitation will create.
#[derive(Debug, Serialize, ToSchema)]
#[schema(as = InvitationLinkView)]
pub struct InvitationView {
    /// Sign-in name.
    pub username: String,
    /// Name shown in the UI.
    pub display_name: String,
    /// Email address.
    pub email: String,
}

/// Accepting an invitation.
#[derive(Debug, Deserialize, ToSchema)]
#[schema(as = InvitationAcceptRequest)]
pub struct AcceptRequest {
    /// The token.
    pub token: String,
    /// The password to choose.
    #[schema(value_type = String, format = Password)]
    pub password: SecretString,
}

/// Emails a reset link if the user name or email belongs to a local
/// account with an email address. The answer is the same either way (and
/// comes before the email is sent), so it does not reveal accounts.
#[utoipa::path(
    post, path = "/api/v2/auth/password-reset", tag = "auth",
    request_body = ResetRequest,
    responses(
        (status = 202, description = "If the account exists and has an email, a link is on its way"),
        (status = 409, description = "Email or the external URL is not set up", body = super::ErrorBody),
    )
)]
pub async fn reset_request(
    State(state): State<AppState>,
    axum::Extension(client): axum::Extension<ClientInfo>,
    ApiJson(body): ApiJson<ResetRequest>,
) -> Result<StatusCode, ApiError> {
    state
        .accounts
        .links_available()
        .await
        .map_err(|e| link_error(e, "password"))?;
    let accounts = state.accounts.clone();
    tokio::spawn(async move {
        let origin = client.audit_origin();
        if let Err(e) = accounts
            .request_password_reset(&body.login, client.ip, &origin)
            .await
        {
            tracing::warn!(error = %e, "sending a password reset email failed");
        }
    });
    Ok(StatusCode::ACCEPTED)
}

/// Checks a reset link before showing the "choose a new password" form.
#[utoipa::path(
    post, path = "/api/v2/auth/password-reset/check", tag = "auth",
    request_body = TokenRequest,
    responses(
        (status = 200, description = "The link works", body = ResetLinkView),
        (status = 422, description = "Used, expired or wrong (`fields.token`)", body = super::ErrorBody),
    )
)]
pub async fn reset_check(
    State(state): State<AppState>,
    ApiJson(body): ApiJson<TokenRequest>,
) -> Result<Json<ResetLinkView>, ApiError> {
    let user = state
        .accounts
        .reset_link_user(&body.token)
        .await
        .map_err(|e| link_error(e, "new_password"))?
        .ok_or_else(|| link_error(LinkError::InvalidLink, "new_password"))?;
    Ok(Json(ResetLinkView {
        username: user.username,
    }))
}

/// Sets a new password from a reset link. Every session of the account
/// ends; sign in again (with the second step).
#[utoipa::path(
    post, path = "/api/v2/auth/password-reset/finish", tag = "auth",
    request_body = ResetFinishRequest,
    responses(
        (status = 204, description = "Password changed; sign in again"),
        (status = 422, description = "Bad link (`fields.token`) or a rule broken (`fields.new_password`)", body = super::ErrorBody),
    )
)]
pub async fn reset_finish(
    State(state): State<AppState>,
    axum::Extension(client): axum::Extension<ClientInfo>,
    ApiJson(body): ApiJson<ResetFinishRequest>,
) -> Result<StatusCode, ApiError> {
    state
        .accounts
        .finish_password_reset(&body.token, &body.new_password, &client.audit_origin())
        .await
        .map_err(|e| link_error(e, "new_password"))?;
    Ok(StatusCode::NO_CONTENT)
}

/// Checks an invitation link before showing the "choose your password"
/// form.
#[utoipa::path(
    post, path = "/api/v2/auth/invitation/check", tag = "auth",
    request_body = TokenRequest,
    responses(
        (status = 200, description = "The invitation is open", body = InvitationView),
        (status = 422, description = "Used, revoked, expired or wrong (`fields.token`)", body = super::ErrorBody),
    )
)]
pub async fn invitation_check(
    State(state): State<AppState>,
    ApiJson(body): ApiJson<TokenRequest>,
) -> Result<Json<InvitationView>, ApiError> {
    let inv = state
        .accounts
        .invitation(&body.token)
        .await
        .map_err(|e| link_error(e, "password"))?
        .ok_or_else(|| link_error(LinkError::InvalidLink, "password"))?;
    Ok(Json(InvitationView {
        username: inv.username,
        display_name: inv.display_name,
        email: inv.email,
    }))
}

/// Accepts an invitation: creates the account with the chosen password.
/// Then sign in as usual; the second step is set up at the first sign-in.
#[utoipa::path(
    post, path = "/api/v2/auth/invitation/accept", tag = "auth",
    request_body = AcceptRequest,
    responses(
        (status = 201, description = "Account created; sign in next", body = UserView),
        (status = 409, description = "The user name or email was taken meanwhile", body = super::ErrorBody),
        (status = 422, description = "Bad link (`fields.token`) or a rule broken (`fields.password`)", body = super::ErrorBody),
    )
)]
pub async fn invitation_accept(
    State(state): State<AppState>,
    axum::Extension(client): axum::Extension<ClientInfo>,
    ApiJson(body): ApiJson<AcceptRequest>,
) -> Result<Response, ApiError> {
    let (user, _) = state
        .accounts
        .accept_invitation(&body.token, &body.password, &client.audit_origin())
        .await
        .map_err(|e| link_error(e, "password"))?;
    Ok((StatusCode::CREATED, Json(UserView::from(&user))).into_response())
}

/// What the "Acknowledge" link in an alert is for. Changes nothing.
#[utoipa::path(
    post, path = "/api/v2/acknowledge/check", tag = "problems",
    request_body = TokenRequest,
    responses(
        (status = 200, description = "The link works", body = AckView),
        (status = 422, description = "Used, expired or wrong (`fields.token`)", body = super::ErrorBody),
    )
)]
pub async fn acknowledge_check(
    State(state): State<AppState>,
    ApiJson(body): ApiJson<TokenRequest>,
) -> Result<Json<AckView>, ApiError> {
    ack::check(&state.store, &state.settings, &body.token)
        .await
        .map(Json)
        .map_err(ack_error)
}

/// Acknowledges the problems of an alert with the link in it, in the name
/// of the person it was sent to. Works once.
#[utoipa::path(
    post, path = "/api/v2/acknowledge", tag = "problems",
    request_body = TokenRequest,
    responses(
        (status = 200, description = "Done; how they are now", body = AckView),
        (status = 403, description = "The person may not acknowledge them", body = super::ErrorBody),
        (status = 422, description = "Used, expired or wrong (`fields.token`)", body = super::ErrorBody),
    )
)]
pub async fn acknowledge(
    State(state): State<AppState>,
    axum::Extension(client): axum::Extension<ClientInfo>,
    ApiJson(body): ApiJson<TokenRequest>,
) -> Result<Json<AckView>, ApiError> {
    ack::acknowledge(&state.store, &state.settings, &body.token, &client.audit_origin())
        .await
        .map(Json)
        .map_err(ack_error)
}
