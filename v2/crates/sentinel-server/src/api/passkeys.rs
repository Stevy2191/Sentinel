//! Passkey endpoints under `/api/v2/auth`: adding, listing and removing
//! passkeys, using one as the second step (or step-up), and "Sign in with a
//! passkey" without a user name. Each ceremony is two calls: `.../start`
//! returns a `ceremony` id and the options for the browser's
//! `navigator.credentials.create()` or `.get()`; `.../finish` takes the
//! browser's answer. Developer notes: `v2/docs/dev/passkeys.md`.

use axum::extract::{Path, State};
use axum::http::header::{SET_COOKIE, USER_AGENT};
use axum::http::{Extensions, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use sentinel_store::users::User;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::ToSchema;
use webauthn_rs::prelude::{PublicKeyCredential, RegisterPublicKeyCredential, Url};

use super::auth::{
    CurrentUser, LOCKED_CODE, MfaPending, RecentMfa, STEP_UP_SECONDS, SessionView, Stage, UserView,
    field_error, finish_sign_in, limited_sign_in, load_session, start_session,
};
use super::security::{ClientInfo, normalize_origin};
use super::{ApiError, ApiJson, AppState};
use crate::accounts::AccountError;
use crate::accounts::mfa::MfaCheck;
use crate::accounts::passkeys::{NewPasskey, PasskeyError, PasskeyInfo};
use crate::settings::SettingDef;

/// The passkey routes (merged into `/api/v2/auth`).
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/passkeys", get(list))
        .route("/passkeys/{id}", delete(remove))
        .route("/passkeys/register/start", post(register_start))
        .route("/passkeys/register/finish", post(register_finish))
        .route("/mfa/passkey/start", post(verify_start))
        .route("/mfa/passkey/finish", post(verify_finish))
        .route("/passkey/sign-in/start", post(sign_in_start))
        .route("/passkey/sign-in/finish", post(sign_in_finish))
}

/// The address passkeys are tied to: the external URL setting when set
/// (so passkeys keep working whichever address the admin used to add
/// them), else the address this request came to.
async fn rp_origin(state: &AppState, client: &ClientInfo) -> Result<Url, ApiError> {
    let mut origin = None;
    if let Some(def) = SettingDef::find("general.external_url") {
        let v = state.settings.get(def).await.map_err(ApiError::internal)?;
        origin = v.as_str().and_then(normalize_origin);
    }
    if origin.is_none() {
        let scheme = if client.https { "https" } else { "http" };
        origin = client
            .host
            .as_deref()
            .and_then(|h| normalize_origin(&format!("{scheme}://{h}")));
    }
    origin
        .and_then(|o| Url::parse(&o).ok())
        .ok_or_else(|| ApiError::Conflict("Passkeys need Sentinel to be reached by a host name.".to_owned()))
}

fn passkey_error(e: PasskeyError) -> ApiError {
    match e {
        PasskeyError::NotAvailable(_)
        | PasskeyError::Duplicate
        | PasskeyError::LastFactor
        | PasskeyError::Account(AccountError::SecondStepExists) => ApiError::Conflict(e.to_string()),
        PasskeyError::NotLocal => ApiError::SignInRefused(e.to_string()),
        PasskeyError::Rejected => field_error("credential", &e.to_string()),
        PasskeyError::BadName => field_error("name", &e.to_string()),
        PasskeyError::NotFound => ApiError::NotFound(e.to_string()),
        PasskeyError::Account(e) => ApiError::internal(e),
    }
}

/// Who may add a passkey: someone at sign-in whose account has no second
/// step yet, or a signed-in user who passed the second step recently.
struct Registrant {
    user: User,
    client: ClientInfo,
    /// The pending session, when adding one at sign-in.
    pending: Option<MfaPending>,
}

async fn registrant(
    state: &AppState,
    headers: &HeaderMap,
    extensions: &Extensions,
) -> Result<Registrant, ApiError> {
    let (session, client) = load_session(headers, extensions, state).await?;
    if session.mfa_pending {
        let status = state
            .accounts
            .mfa_status(session.user.id)
            .await
            .map_err(ApiError::internal)?;
        if status.authenticator || status.passkeys > 0 {
            return Err(ApiError::Conflict(AccountError::SecondStepExists.to_string()));
        }
        return Ok(Registrant {
            user: session.user.clone(),
            client: client.clone(),
            pending: Some(MfaPending {
                user: session.user,
                session_id: session.id,
                client,
            }),
        });
    }
    if session.user.must_change_password {
        return Err(ApiError::PasswordChangeRequired);
    }
    if !session.mfa_age_seconds.is_some_and(|age| age <= STEP_UP_SECONDS) {
        return Err(ApiError::StepUpRequired);
    }
    Ok(Registrant {
        user: session.user,
        client,
        pending: None,
    })
}

/// A challenge for the browser.
#[derive(Debug, Serialize, ToSchema)]
pub struct CeremonyView {
    /// Send this back with the browser's answer.
    pub ceremony: String,
    /// Options for `navigator.credentials.create()` (adding) or `.get()`
    /// (signing in), in WebAuthn JSON form (binary fields base64url).
    #[schema(value_type = Object)]
    pub options: Value,
}

/// The browser's answer to an "add a passkey" challenge.
#[derive(Debug, Deserialize, ToSchema)]
pub struct RegisterFinishRequest {
    /// From `.../register/start`.
    pub ceremony: String,
    /// A name for the passkey, such as "Work laptop" (1 to 64 characters).
    pub name: String,
    /// The `PublicKeyCredential` from `navigator.credentials.create()`.
    #[schema(value_type = Object)]
    pub credential: RegisterPublicKeyCredential,
}

/// A passkey was added.
#[derive(Debug, Serialize, ToSchema)]
pub struct PasskeyAddedView {
    /// The user.
    pub user: UserView,
    /// The new passkey's id.
    pub passkey_id: i64,
    /// When this was the account's first second step: ten recovery codes,
    /// shown only now.
    pub recovery_codes: Option<Vec<String>>,
}

/// The browser's answer to a passkey check.
#[derive(Debug, Deserialize, ToSchema)]
pub struct PasskeyFinishRequest {
    /// From `.../start`.
    pub ceremony: String,
    /// The `PublicKeyCredential` from `navigator.credentials.get()`.
    #[schema(value_type = Object)]
    pub credential: PublicKeyCredential,
}

/// The signed-in user's passkeys.
#[utoipa::path(
    get, path = "/api/v2/auth/passkeys", tag = "auth",
    responses(
        (status = 200, description = "Passkeys, oldest first", body = [PasskeyInfo]),
        (status = 401, description = "Not signed in", body = super::ErrorBody),
    )
)]
pub async fn list(
    State(state): State<AppState>,
    CurrentUser(session): CurrentUser,
) -> Result<Json<Vec<PasskeyInfo>>, ApiError> {
    Ok(Json(
        state
            .accounts
            .passkeys(session.user.id)
            .await
            .map_err(passkey_error)?,
    ))
}

/// Starts adding a passkey: at sign-in for an account with no second step
/// yet, or later after a recent second step.
#[utoipa::path(
    post, path = "/api/v2/auth/passkeys/register/start", tag = "auth",
    responses(
        (status = 200, description = "Options for `navigator.credentials.create()`", body = CeremonyView),
        (status = 401, description = "Not signed in", body = super::ErrorBody),
        (status = 403, description = "Pass the second step again first (`mfa_step_up_required`)", body = super::ErrorBody),
        (status = 409, description = "Passkeys cannot work at this address, or a second step already exists at sign-in", body = super::ErrorBody),
    )
)]
pub async fn register_start(
    State(state): State<AppState>,
    headers: HeaderMap,
    extensions: Extensions,
) -> Result<Json<CeremonyView>, ApiError> {
    let who = registrant(&state, &headers, &extensions).await?;
    let origin = rp_origin(&state, &who.client).await?;
    let (ceremony, options) = state
        .accounts
        .passkey_register_start(&who.user, &origin)
        .await
        .map_err(passkey_error)?;
    Ok(Json(CeremonyView { ceremony, options }))
}

/// Finishes adding a passkey. At sign-in this also finishes signing in
/// (a new cookie is set); the first second step comes with recovery codes.
#[utoipa::path(
    post, path = "/api/v2/auth/passkeys/register/finish", tag = "auth",
    request_body = RegisterFinishRequest,
    responses(
        (status = 200, description = "Added; save any recovery codes", body = PasskeyAddedView),
        (status = 401, description = "Not signed in", body = super::ErrorBody),
        (status = 403, description = "Pass the second step again first (`mfa_step_up_required`)", body = super::ErrorBody),
        (status = 409, description = "Already registered, or passkeys cannot work here", body = super::ErrorBody),
        (status = 422, description = "Bad name, or the answer did not verify", body = super::ErrorBody),
    )
)]
pub async fn register_finish(
    State(state): State<AppState>,
    headers: HeaderMap,
    extensions: Extensions,
    ApiJson(body): ApiJson<RegisterFinishRequest>,
) -> Result<Response, ApiError> {
    let who = registrant(&state, &headers, &extensions).await?;
    let origin = rp_origin(&state, &who.client).await?;
    let (passkey_id, recovery_codes) = state
        .accounts
        .passkey_register_finish(
            &who.user,
            &NewPasskey {
                ceremony: &body.ceremony,
                name: &body.name,
                credential: &body.credential,
                during_sign_in: who.pending.is_some(),
            },
            &origin,
            &who.client.audit_origin(),
        )
        .await
        .map_err(passkey_error)?;
    let mut res = Json(PasskeyAddedView {
        user: (&who.user).into(),
        passkey_id,
        recovery_codes,
    })
    .into_response();
    if let Some(pending) = &who.pending {
        let cookie = finish_sign_in(&state, pending, &headers).await?;
        res.headers_mut().append(SET_COOKIE, cookie);
    }
    Ok(res)
}

/// Removes a passkey. Needs a recent second step; the last second step of
/// an account cannot be removed.
#[utoipa::path(
    delete, path = "/api/v2/auth/passkeys/{id}", tag = "auth",
    params(("id" = i64, Path, description = "Passkey id")),
    responses(
        (status = 204, description = "Removed"),
        (status = 401, description = "Not signed in", body = super::ErrorBody),
        (status = 403, description = "Pass the second step again first (`mfa_step_up_required`)", body = super::ErrorBody),
        (status = 404, description = "No such passkey", body = super::ErrorBody),
        (status = 409, description = "It is the account's only second step", body = super::ErrorBody),
    )
)]
pub async fn remove(
    State(state): State<AppState>,
    RecentMfa(session): RecentMfa,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    state
        .accounts
        .passkey_remove(&session.user, id, &session.origin())
        .await
        .map_err(passkey_error)?;
    Ok(StatusCode::NO_CONTENT)
}

/// The session a passkey check is for: one waiting for the second step,
/// or a signed-in one stepping up.
async fn checker(
    state: &AppState,
    headers: &HeaderMap,
    extensions: &Extensions,
) -> Result<(User, ClientInfo, Option<MfaPending>, i64), ApiError> {
    let (session, client) = load_session(headers, extensions, state).await?;
    if session.mfa_pending {
        let pending = MfaPending {
            user: session.user.clone(),
            session_id: session.id,
            client: client.clone(),
        };
        return Ok((session.user, client, Some(pending), session.id));
    }
    if session.user.must_change_password {
        return Err(ApiError::PasswordChangeRequired);
    }
    Ok((session.user, client, None, session.id))
}

/// Starts a passkey check: the second sign-in step, or stepping up.
#[utoipa::path(
    post, path = "/api/v2/auth/mfa/passkey/start", tag = "auth",
    responses(
        (status = 200, description = "Options for `navigator.credentials.get()`", body = CeremonyView),
        (status = 401, description = "Not signed in", body = super::ErrorBody),
        (status = 404, description = "No passkey set up", body = super::ErrorBody),
        (status = 409, description = "Passkeys cannot work at this address", body = super::ErrorBody),
    )
)]
pub async fn verify_start(
    State(state): State<AppState>,
    headers: HeaderMap,
    extensions: Extensions,
) -> Result<Json<CeremonyView>, ApiError> {
    let (user, client, _, _) = checker(&state, &headers, &extensions).await?;
    let origin = rp_origin(&state, &client).await?;
    let (ceremony, options) = state
        .accounts
        .passkey_verify_start(&user, &origin)
        .await
        .map_err(passkey_error)?;
    Ok(Json(CeremonyView { ceremony, options }))
}

/// Finishes a passkey check. At sign-in the session becomes a full one (a
/// new cookie is set); when stepping up, the step is recorded.
#[utoipa::path(
    post, path = "/api/v2/auth/mfa/passkey/finish", tag = "auth",
    request_body = PasskeyFinishRequest,
    responses(
        (status = 200, description = "Passed", body = SessionView),
        (status = 401, description = "Not signed in", body = super::ErrorBody),
        (status = 422, description = "The answer did not verify; or locked", body = super::ErrorBody),
    )
)]
pub async fn verify_finish(
    State(state): State<AppState>,
    headers: HeaderMap,
    extensions: Extensions,
    ApiJson(body): ApiJson<PasskeyFinishRequest>,
) -> Result<Response, ApiError> {
    let (user, client, pending, session_id) = checker(&state, &headers, &extensions).await?;
    let origin = rp_origin(&state, &client).await?;
    match state
        .accounts
        .passkey_verify_finish(
            &user,
            &body.ceremony,
            &body.credential,
            &origin,
            &client.audit_origin(),
        )
        .await
        .map_err(passkey_error)?
    {
        MfaCheck::Ok => {}
        MfaCheck::Failed => return Err(passkey_error(PasskeyError::Rejected)),
        MfaCheck::Locked(_) => {
            if pending.is_some() {
                state
                    .store
                    .delete_session(session_id)
                    .await
                    .map_err(ApiError::internal)?;
            }
            return Err(field_error("credential", LOCKED_CODE));
        }
    }
    let mut res = Json(SessionView { user: (&user).into() }).into_response();
    match &pending {
        Some(pending) => {
            let cookie = finish_sign_in(&state, pending, &headers).await?;
            res.headers_mut().append(SET_COOKIE, cookie);
        }
        None => state
            .store
            .mark_session_mfa(session_id)
            .await
            .map_err(ApiError::internal)?,
    }
    Ok(res)
}

/// Starts "Sign in with a passkey" (no user name needed).
#[utoipa::path(
    post, path = "/api/v2/auth/passkey/sign-in/start", tag = "auth",
    responses(
        (status = 200, description = "Options for `navigator.credentials.get()`", body = CeremonyView),
        (status = 409, description = "Passkeys cannot work at this address", body = super::ErrorBody),
    )
)]
pub async fn sign_in_start(
    State(state): State<AppState>,
    axum::Extension(client): axum::Extension<ClientInfo>,
) -> Result<Json<CeremonyView>, ApiError> {
    let origin = rp_origin(&state, &client).await?;
    let (ceremony, options) = state
        .accounts
        .passkey_sign_in_start(&origin)
        .await
        .map_err(passkey_error)?;
    Ok(Json(CeremonyView { ceremony, options }))
}

/// Finishes "Sign in with a passkey". A passkey is both steps at once, so
/// this signs in fully and sets the session cookie.
#[utoipa::path(
    post, path = "/api/v2/auth/passkey/sign-in/finish", tag = "auth",
    request_body = PasskeyFinishRequest,
    responses(
        (status = 200, description = "Signed in; a cookie is set", body = SessionView),
        (status = 401, description = "Unknown passkey, did not verify, or locked (`invalid_credentials`)", body = super::ErrorBody),
        (status = 403, description = "The account is disabled (`account_disabled`)", body = super::ErrorBody),
        (status = 429, description = "Too many failed sign-ins from this address (`rate_limited`, with `Retry-After`)", body = super::ErrorBody),
    )
)]
pub async fn sign_in_finish(
    State(state): State<AppState>,
    headers: HeaderMap,
    axum::Extension(client): axum::Extension<ClientInfo>,
    ApiJson(body): ApiJson<PasskeyFinishRequest>,
) -> Result<Response, ApiError> {
    let origin = rp_origin(&state, &client).await?;
    let from = client.audit_origin();
    let user = limited_sign_in(&state, &from, async {
        state
            .accounts
            .passkey_sign_in_finish(&body.ceremony, &body.credential, &origin, &from)
            .await
            .map_err(passkey_error)
    })
    .await?;
    let agent = headers.get(USER_AGENT).and_then(|v| v.to_str().ok());
    let cookie = start_session(&state, &user, &client, agent, Stage::Full).await?;
    let mut res = Json(SessionView { user: (&user).into() }).into_response();
    res.headers_mut().append(SET_COOKIE, cookie);
    Ok(res)
}
