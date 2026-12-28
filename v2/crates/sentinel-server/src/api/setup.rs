//! `/api/v2/setup`: first-run setup. Creating the first admin needs no
//! session but the setup code from the server's log; the optional steps
//! need that admin, fully signed in (second step set up). Developer
//! notes: `v2/docs/dev/first-run-setup.md`.

use axum::extract::{Path, Query, Request, State};
use axum::http::header::{SET_COOKIE, USER_AGENT};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use secrecy::{ExposeSecret, SecretString};
use sentinel_backup::BackupError;
use sentinel_backup::key::BackupKey;
use sentinel_store::audit::Actor;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use super::auth::{CurrentUser, NextStep, SecondSteps, SignInView, Stage, field_error, start_session};
use super::backups::{Found, MAX_PART, PartParams, UploadView, backups_error, file_error, restore_error};
use super::security::ClientInfo;
use super::{ApiError, ApiJson, AppState};
use crate::accounts::AccountError;
use crate::backups::desk::{Desk, Job};
use crate::backups::restore::RestoreFailed;
use crate::setup::{AdminInput, BasicsInput, Setup, SetupError, SetupStep};

/// The `/api/v2/setup` routes.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/", get(status))
        .route("/account", post(account))
        .route("/restore", post(restore))
        .route("/restore/uploads", post(restore_start))
        .route("/restore/uploads/{id}", put(restore_part).get(restore_state))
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

fn desk(found: Found) -> Result<Desk, ApiError> {
    found
        .map(|axum::Extension(d)| d)
        .ok_or_else(|| ApiError::NotFound("This server makes no backups.".to_owned()))
}

fn first(desk: &Desk, id: &str) -> Result<(), ApiError> {
    if desk.is_first(id) {
        return Ok(());
    }
    Err(ApiError::NotFound(
        "This upload is no longer there. Begin again.".to_owned(),
    ))
}

/// Starts to restore a backup of another server.
#[derive(Debug, Deserialize, ToSchema)]
pub struct RestoreStartRequest {
    /// The setup code from the server's log.
    pub code: String,
}

/// Begins to upload a backup to a server without accounts, instead of
/// creating the first admin.
#[utoipa::path(post, path = "/api/v2/setup/restore/uploads", tag = "setup",
    request_body = RestoreStartRequest,
    responses(
        (status = 201, body = UploadView),
        (status = 409, description = "Already set up, or no place for backups", body = super::ErrorBody),
        (status = 422, description = "Wrong setup code (`fields.code`)", body = super::ErrorBody)))]
pub async fn restore_start(
    State(state): State<AppState>,
    axum::Extension(client): axum::Extension<ClientInfo>,
    found: Found,
    ApiJson(body): ApiJson<RestoreStartRequest>,
) -> Result<(StatusCode, Json<UploadView>), ApiError> {
    let desk = desk(found)?;
    Setup::new(state.store)
        .may_restore(&body.code, &client.audit_origin())
        .await
        .map_err(setup_error)?;
    let id = desk.first_upload().map_err(backups_error)?;
    Ok((StatusCode::CREATED, Json(UploadView { id })))
}

/// A part of the file, up to 32 MB, as `application/octet-stream`.
#[utoipa::path(put, path = "/api/v2/setup/restore/uploads/{id}", tag = "setup",
    params(("id" = String, Path, description = "The upload"),
           ("at" = u64, Query, description = "How much came before it, in bytes")),
    responses((status = 204), (status = 404, body = super::ErrorBody), (status = 409, body = super::ErrorBody)))]
pub async fn restore_part(
    State(state): State<AppState>,
    found: Found,
    Path(id): Path<String>,
    Query(params): Query<PartParams>,
    req: Request,
) -> Result<StatusCode, ApiError> {
    // Nobody has signed in: before anything of it is read.
    let desk = desk(found)?;
    first(&desk, &id)?;
    Setup::new(state.store).still_empty().await.map_err(setup_error)?;
    let part = axum::body::to_bytes(req.into_body(), MAX_PART)
        .await
        .map_err(|_| ApiError::Conflict("The part is too large or broke off.".to_owned()))?;
    tokio::task::spawn_blocking(move || desk.add_part(&id, params.at, &part))
        .await
        .map_err(ApiError::internal)?
        .map_err(file_error)?;
    Ok(StatusCode::NO_CONTENT)
}

/// The backup to restore.
#[derive(Debug, Deserialize, ToSchema)]
pub struct RestoreRequest {
    /// The complete upload.
    pub upload: String,
    /// The backup key of the server it was made on.
    #[schema(value_type = String, format = Password)]
    pub key: SecretString,
}

/// Restores the uploaded backup, with its own backup key. When it succeeds
/// the server starts anew and knows the upload no more; when it fails,
/// nothing has changed.
#[utoipa::path(post, path = "/api/v2/setup/restore", tag = "setup", request_body = RestoreRequest,
    responses(
        (status = 202, description = "Started; ask for the upload how it goes"),
        (status = 404, body = super::ErrorBody),
        (status = 409, body = super::ErrorBody),
        (status = 422, description = "Not a backup (`fields.file`) or not its key (`fields.key`)", body = super::ErrorBody)))]
pub async fn restore(
    State(state): State<AppState>,
    axum::Extension(client): axum::Extension<ClientInfo>,
    found: Found,
    ApiJson(body): ApiJson<RestoreRequest>,
) -> Result<StatusCode, ApiError> {
    let desk = desk(found)?;
    first(&desk, &body.upload)?;
    Setup::new(state.store).still_empty().await.map_err(setup_error)?;
    let key = BackupKey::parse(body.key.expose_secret())
        .map_err(|_| field_error("key", "This is not a backup key."))?;
    desk.restore_first(
        &body.upload,
        key,
        Actor::system("first-run setup"),
        client.audit_origin(),
    )
    .await
    .map_err(|e| match e {
        RestoreFailed::Backup(BackupError::WrongKeyOrDamaged) => {
            field_error("key", "This key does not belong to the backup.")
        }
        RestoreFailed::Backup(BackupError::NotABackup) => {
            field_error("file", "This file is not a Sentinel backup.")
        }
        e => restore_error(e),
    })?;
    Ok(StatusCode::ACCEPTED)
}

/// How the restore goes.
#[utoipa::path(get, path = "/api/v2/setup/restore/uploads/{id}", tag = "setup",
    params(("id" = String, Path, description = "The upload")),
    responses((status = 200, description = "Null before it started", body = Option<Job>),
              (status = 404, description = "The server has started anew", body = super::ErrorBody)))]
pub async fn restore_state(found: Found, Path(id): Path<String>) -> Result<Json<Option<Job>>, ApiError> {
    let desk = desk(found)?;
    first(&desk, &id)?;
    Ok(Json(desk.job()))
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
