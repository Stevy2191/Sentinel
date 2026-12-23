//! `/api/v2/setup`: first-run setup. Creating the first admin needs no
//! session but the setup code from the server's log; the optional steps
//! need that admin, fully signed in (second step set up). Developer
//! notes: `v2/docs/dev/first-run-setup.md`.

use axum::extract::State;
use axum::http::header::{SET_COOKIE, USER_AGENT};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use secrecy::SecretString;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use super::auth::{CurrentUser, NextStep, SecondSteps, SignInView, Stage, field_error, start_session};
use super::security::ClientInfo;
use super::{ApiError, ApiJson, AppState};
use crate::accounts::AccountError;
use crate::setup::{AdminInput, BasicsInput, Setup, SetupError, SetupStep};

/// The `/api/v2/setup` routes.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/", get(status))
        .route("/account", post(account))
        .route("/basics", post(basics))
        .route("/finish", post(finish))
}

fn setup_error(e: SetupError) -> ApiError {
    match e {
        SetupError::Closed | SetupError::NotSetupAdmin => ApiError::Conflict(e.to_string()),
        SetupError::WrongCode => field_error("code", &e.to_string()),
        SetupError::Invalid(field, msg) => field_error(field, &msg),
        SetupError::Account(AccountError::Password(problems)) => {
            let msg = problems.iter().map(|p| p.message()).collect::<Vec<_>>().join(" ");
            field_error("password", &msg)
        }
        SetupError::Account(e @ AccountError::InvalidUsername) => field_error("username", &e.to_string()),
        SetupError::Account(e @ AccountError::InvalidEmail) => field_error("email", &e.to_string()),
        SetupError::Account(e @ AccountError::InvalidDisplayName) => {
            field_error("display_name", &e.to_string())
        }
        SetupError::Account(e) => ApiError::internal(e),
        SetupError::Random(e) => ApiError::internal(e),
        SetupError::Store(e) => ApiError::internal(e),
    }
}

/// Where setup stands.
#[derive(Debug, Serialize, ToSchema)]
pub struct SetupView {
    /// `account`: show the setup page; `continue`: the admin exists, the
    /// optional steps are open to them; `done`: show sign-in.
    pub step: SetupStep,
}

/// The first admin.
#[derive(Debug, Deserialize, ToSchema)]
pub struct AccountRequest {
    /// The setup code from the server's log (dashes and case do not
    /// matter).
    pub code: String,
    /// Sign-in name.
    pub username: String,
    /// Your name.
    #[serde(default)]
    pub display_name: String,
    /// Email, for alerts and password reset.
    #[serde(default)]
    pub email: Option<String>,
    /// Password (at least 14 characters).
    #[schema(value_type = String, format = Password)]
    pub password: SecretString,
}

/// Server basics; anything left out is not changed.
#[derive(Debug, Default, Deserialize, ToSchema)]
pub struct BasicsRequest {
    /// Name shown in the title bar and in messages.
    #[serde(default)]
    pub server_name: Option<String>,
    /// The address people and agents use, e.g. `https://monitor.example.org`.
    #[serde(default)]
    pub external_url: Option<String>,
    /// Time zone for "All hosts", e.g. `America/Chicago`.
    #[serde(default)]
    pub time_zone: Option<String>,
}

/// Where setup stands; the web UI shows `/setup` or sign-in from this.
#[utoipa::path(
    get, path = "/api/v2/setup", tag = "setup",
    responses((status = 200, description = "The setup step", body = SetupView))
)]
pub async fn status(State(state): State<AppState>) -> Result<Json<SetupView>, ApiError> {
    let step = Setup::new(state.store).step().await.map_err(setup_error)?;
    Ok(Json(SetupView { step }))
}

/// Creates the first admin and starts a session in which they set up the
/// second step (authenticator app or passkey, with recovery codes).
#[utoipa::path(
    post, path = "/api/v2/setup/account", tag = "setup",
    request_body = AccountRequest,
    responses(
        (status = 201, description = "Created; a cookie for setting up the second step is set", body = SignInView),
        (status = 409, description = "Already set up", body = super::ErrorBody),
        (status = 422, description = "Wrong setup code (`fields.code`) or a field is wrong", body = super::ErrorBody),
    )
)]
pub async fn account(
    State(state): State<AppState>,
    headers: HeaderMap,
    axum::Extension(client): axum::Extension<ClientInfo>,
    ApiJson(body): ApiJson<AccountRequest>,
) -> Result<Response, ApiError> {
    let user = Setup::new(state.store.clone())
        .create_admin(
            &state.accounts,
            &AdminInput {
                code: &body.code,
                username: &body.username,
                display_name: &body.display_name,
                email: body.email.as_deref(),
                password: &body.password,
            },
            &client.audit_origin(),
        )
        .await
        .map_err(setup_error)?;
    let agent = headers.get(USER_AGENT).and_then(|v| v.to_str().ok());
    let cookie = start_session(&state, &user, &client, agent, Stage::MfaPending).await?;
    let mut res = (
        StatusCode::CREATED,
        Json(SignInView {
            user: (&user).into(),
            next: NextStep::MfaSetup,
            second_steps: SecondSteps {
                authenticator: false,
                passkey: false,
            },
        }),
    )
        .into_response();
    res.headers_mut().append(SET_COOKIE, cookie);
    Ok(res)
}

/// Step 2: server name, address and time zone.
#[utoipa::path(
    post, path = "/api/v2/setup/basics", tag = "setup",
    request_body = BasicsRequest,
    responses(
        (status = 204, description = "Saved"),
        (status = 401, description = "Not signed in", body = super::ErrorBody),
        (status = 409, description = "Setup is done, or this is not the setup admin", body = super::ErrorBody),
        (status = 422, description = "A value is wrong", body = super::ErrorBody),
    )
)]
pub async fn basics(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    ApiJson(body): ApiJson<BasicsRequest>,
) -> Result<StatusCode, ApiError> {
    Setup::new(state.store.clone())
        .basics(
            &state.settings,
            &user.user,
            &BasicsInput {
                server_name: body.server_name,
                external_url: body.external_url,
                time_zone: body.time_zone,
            },
            &user.actor(),
            &user.origin(),
        )
        .await
        .map_err(setup_error)?;
    Ok(StatusCode::NO_CONTENT)
}

/// Ends setup; the remaining steps are skipped.
#[utoipa::path(
    post, path = "/api/v2/setup/finish", tag = "setup",
    responses(
        (status = 204, description = "Setup is done"),
        (status = 401, description = "Not signed in", body = super::ErrorBody),
        (status = 409, description = "Already done, or this is not the setup admin", body = super::ErrorBody),
    )
)]
pub async fn finish(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
) -> Result<StatusCode, ApiError> {
    Setup::new(state.store)
        .finish(&user.user, &user.actor(), &user.origin())
        .await
        .map_err(setup_error)?;
    Ok(StatusCode::NO_CONTENT)
}
