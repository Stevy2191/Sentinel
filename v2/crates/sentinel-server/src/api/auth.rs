//! Sign-in sessions: the session cookie, the [`SignedIn`] and
//! [`CurrentUser`] extractors every protected handler uses, and the
//! `/api/v2/auth/*` endpoints.
//!
//! The cookie holds a random 256-bit token; the database keeps only its
//! SHA-256 (`sessions.token_hash`). Cookies are `HttpOnly`,
//! `SameSite=Strict`, and `Secure` with the `__Host-` prefix whenever the
//! request came over HTTPS. Developer notes: `v2/docs/dev/sessions.md`.

use axum::extract::{FromRef, FromRequestParts, State};
use axum::http::header::{AUTHORIZATION, COOKIE, SET_COOKIE, USER_AGENT};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use secrecy::SecretString;
use sentinel_store::audit::{Actor, ActorKind, AuditEvent, Origin, Outcome};
use sentinel_store::sessions::{self, ActiveSession, NewSession};
use sentinel_store::users::User;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use utoipa::ToSchema;

use super::security::ClientInfo;
use super::{ApiError, ApiJson, AppState};
use crate::access::{Access, GrantView, Permission, RoleRef, Scope, TokenScope};
use crate::accounts::mfa::{MfaCheck, MfaStatus, SecondStep, TotpSetup, password_confirms};
use crate::accounts::preferences::Preferences;
use crate::accounts::{AccountError, PasswordSignIn};
use crate::settings::SettingDef;

/// Cookie name over HTTPS (`__Host-`: Secure, Path=/, no Domain).
pub const COOKIE_SECURE: &str = "__Host-sentinel_session";
/// Cookie name over plain HTTP (a homelab without TLS).
pub const COOKIE_PLAIN: &str = "sentinel_session";
/// A session lasts this long after its last use (sliding).
pub const SESSION_TTL_SECONDS: i64 = 30 * 24 * 3600;
/// A session of a Microsoft account lasts this long after the sign-in, used
/// or not: signing in again shows that the person still belongs there.
pub const DIRECTORY_SESSION_SECONDS: i64 = 12 * 3600;
/// A session waiting for the second step lasts this long.
pub const PENDING_TTL_SECONDS: i64 = 10 * 60;
/// Actions that need a recent second step ([`RecentMfa`]) accept one this
/// many seconds old.
pub const STEP_UP_SECONDS: i64 = 5 * 60;

/// The `/api/v2/auth` routes.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/sign-in", post(sign_in))
        .route("/sign-out", post(sign_out))
        .route("/sign-out-everywhere", post(sign_out_everywhere))
        .route("/me", get(me))
        .route("/password", post(change_password))
        .route("/mfa", get(mfa_status))
        .route("/mfa/verify", post(mfa_verify))
        .route("/mfa/authenticator", post(mfa_authenticator_setup))
        .route("/mfa/authenticator/confirm", post(mfa_authenticator_confirm))
        .route("/mfa/step-up", post(mfa_step_up))
        .route("/mfa/recovery-codes", post(mfa_recovery_codes))
        .merge(super::passkeys::routes())
        .merge(super::profile::routes())
        .merge(super::links::routes())
        .merge(super::microsoft::routes())
}

fn token_hash(token: &str) -> [u8; 32] {
    Sha256::digest(token.as_bytes()).into()
}

fn new_token() -> Result<String, ApiError> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(ApiError::internal)?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

/// The session token from the `Cookie` header, if any.
fn cookie_token(headers: &HeaderMap) -> Option<String> {
    headers
        .get_all(COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(name, value)| (*name == COOKIE_SECURE || *name == COOKIE_PLAIN) && !value.is_empty())
        .map(|(_, value)| value.to_owned())
}

fn set_cookie(https: bool, token: &str) -> Result<HeaderValue, ApiError> {
    let (name, secure) = if https {
        (COOKIE_SECURE, "; Secure")
    } else {
        (COOKIE_PLAIN, "")
    };
    HeaderValue::from_str(&format!(
        "{name}={token}; Path=/; HttpOnly; SameSite=Strict; Max-Age={SESSION_TTL_SECONDS}{secure}"
    ))
    .map_err(ApiError::internal)
}

fn clear_cookies(headers: &mut HeaderMap) {
    for v in [
        "__Host-sentinel_session=; Path=/; HttpOnly; SameSite=Strict; Max-Age=0; Secure",
        "sentinel_session=; Path=/; HttpOnly; SameSite=Strict; Max-Age=0",
    ] {
        headers.append(SET_COOKIE, HeaderValue::from_static(v));
    }
}

pub(super) fn client(parts_ext: &axum::http::Extensions) -> ClientInfo {
    parts_ext.get::<ClientInfo>().cloned().unwrap_or(ClientInfo {
        ip: None,
        https: false,
        host: None,
    })
}

/// A user as the API shows it.
#[derive(Debug, Serialize, ToSchema)]
pub struct UserView {
    /// Id.
    pub id: i64,
    /// Sign-in name.
    pub username: String,
    /// Name shown in the UI.
    pub display_name: String,
    /// Email, if set.
    pub email: Option<String>,
    /// `local`, `ad` or `entra`.
    pub source: String,
    /// A new password must be chosen before anything else.
    pub must_change_password: bool,
}

impl From<&User> for UserView {
    fn from(u: &User) -> Self {
        Self {
            id: u.id,
            username: u.username.clone(),
            display_name: u.display_name.clone(),
            email: u.email.clone(),
            source: u.source.clone(),
            must_change_password: u.must_change_password,
        }
    }
}

/// A signed-in request (password and second step done), including one
/// whose user must change their password first. Use [`CurrentUser`] in
/// almost every handler.
#[derive(Debug, Clone)]
pub struct SignedIn {
    /// The user.
    pub user: User,
    /// The session id.
    pub session_id: i64,
    /// Seconds since the second step was last passed in this session.
    pub mfa_age_seconds: Option<i64>,
    /// The client, after trusted-proxy handling.
    pub client: ClientInfo,
}

impl SignedIn {
    /// The user as an audit actor.
    pub fn actor(&self) -> Actor {
        Actor::user(self.user.id, &self.user.username)
    }

    /// Where the request came from, for the audit log.
    pub fn origin(&self) -> Origin {
        self.client.audit_origin()
    }
}

/// How long a session may go unused, in seconds (0: no limit).
pub(super) async fn idle_seconds(state: &AppState) -> Result<i64, ApiError> {
    let Some(def) = SettingDef::find("security.session_idle_minutes") else {
        return Ok(0);
    };
    let minutes = state.settings.get(def).await.map_err(ApiError::internal)?;
    Ok(minutes.as_i64().unwrap_or(0) * 60)
}

/// Any valid session, full or waiting for the second step.
pub(super) async fn load_session(
    headers: &HeaderMap,
    extensions: &axum::http::Extensions,
    state: &AppState,
) -> Result<(ActiveSession, ClientInfo), ApiError> {
    let token = cookie_token(headers).ok_or(ApiError::Unauthorized)?;
    let session = state
        .store
        .active_session(&token_hash(&token), idle_seconds(state).await?)
        .await
        .map_err(ApiError::internal)?
        .ok_or(ApiError::Unauthorized)?;
    if session.stale && !session.mfa_pending {
        state
            .store
            .touch_session(
                session.id,
                (session.user.source == "local").then_some(SESSION_TTL_SECONDS),
            )
            .await
            .map_err(ApiError::internal)?;
    }
    Ok((session, client(extensions)))
}

impl<S> FromRequestParts<S> for SignedIn
where
    AppState: FromRef<S>,
    S: Send + Sync,
{
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let (session, client) =
            load_session(&parts.headers, &parts.extensions, &AppState::from_ref(state)).await?;
        if session.mfa_pending {
            return Err(ApiError::MfaRequired);
        }
        Ok(Self {
            user: session.user,
            session_id: session.id,
            mfa_age_seconds: session.mfa_age_seconds,
            client,
        })
    }
}

/// A session that has passed the password and waits for the second step.
/// Only the MFA endpoints take it.
#[derive(Debug, Clone)]
pub struct MfaPending {
    /// The user.
    pub user: User,
    /// The pending session's id.
    pub session_id: i64,
    /// The client.
    pub client: ClientInfo,
}

impl<S> FromRequestParts<S> for MfaPending
where
    AppState: FromRef<S>,
    S: Send + Sync,
{
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let (session, client) =
            load_session(&parts.headers, &parts.extensions, &AppState::from_ref(state)).await?;
        if !session.mfa_pending {
            return Err(ApiError::Unauthorized);
        }
        Ok(Self {
            user: session.user,
            session_id: session.id,
            client,
        })
    }
}

/// A signed-in user who may use Sentinel (no pending password change).
#[derive(Debug, Clone)]
pub struct CurrentUser(pub SignedIn);

impl<S> FromRequestParts<S> for CurrentUser
where
    AppState: FromRef<S>,
    S: Send + Sync,
{
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let signed_in = SignedIn::from_request_parts(parts, state).await?;
        if signed_in.user.must_change_password {
            return Err(ApiError::PasswordChangeRequired);
        }
        Ok(Self(signed_in))
    }
}

/// How a [`Caller`] proved who they are.
#[derive(Debug, Clone)]
pub enum Via {
    /// A session cookie (a person in a browser).
    Session {
        /// The session id.
        id: i64,
        /// Seconds since the second step was last passed in it.
        mfa_age_seconds: Option<i64>,
    },
    /// An API token (`Authorization: Bearer ...`).
    Token {
        /// The token id.
        id: i64,
        /// Its name.
        name: String,
        /// Its scope.
        scope: TokenScope,
    },
}

/// A signed-in user (a session as [`CurrentUser`], or an API token) with
/// their role, permissions and scope ([`Access`]; for a token, narrowed to
/// its scope). Handlers that read or change scoped things, or need a
/// permission, take this.
#[derive(Debug, Clone)]
pub struct Caller {
    /// The user (a token's owner).
    pub user: User,
    /// Session or token.
    pub via: Via,
    /// The client, after trusted-proxy handling.
    pub client: ClientInfo,
    /// What they may do and where.
    pub access: Access,
    /// They want a change kept for review (`x-sentinel-review: 1`), where
    /// it can be.
    pub review: bool,
}

impl Caller {
    /// Refuses (403) without this permission.
    pub fn require(&self, p: Permission) -> Result<(), ApiError> {
        if self.access.can(p) {
            Ok(())
        } else {
            Err(ApiError::Forbidden)
        }
    }

    /// Refuses (403) unless the permission is held everywhere (folders,
    /// sites, host groups and other changes that reach many hosts).
    pub fn require_everywhere(&self, p: Permission) -> Result<(), ApiError> {
        if self.access.can_everywhere(p) {
            Ok(())
        } else {
            Err(ApiError::Forbidden)
        }
    }

    /// Refuses unless the permission covers everything and the person is not
    /// limited to some sites. For what shows or changes every site at once.
    pub fn require_all_sites(&self, p: Permission) -> Result<(), ApiError> {
        if self.access.can_everywhere(p) && self.access.scope.is_all() {
            Ok(())
        } else {
            Err(ApiError::Forbidden)
        }
    }

    /// Refuses unless the permission covers this host: 404 when the host
    /// does not exist or is out of scope, 403 when no grant reaches it.
    pub async fn require_on_host(
        &self,
        store: &sentinel_store::Store,
        p: Permission,
        host: i64,
    ) -> Result<(), ApiError> {
        self.require_on_hosts(store, p, &[host]).await
    }

    /// [`Caller::require_on_host`] for several hosts at once.
    pub async fn require_on_hosts(
        &self,
        store: &sentinel_store::Store,
        p: Permission,
        hosts: &[i64],
    ) -> Result<(), ApiError> {
        self.require(p)?;
        let mut conn = store.pool().acquire().await.map_err(ApiError::internal)?;
        for host in hosts {
            let found = sentinel_store::hosts::get(&mut conn, *host, false)
                .await
                .map_err(ApiError::internal)?
                .filter(|h| self.access.scope.sees_folder(h.folder_id));
            if found.is_none() {
                return Err(ApiError::NotFound("The host was not found.".to_owned()));
            }
        }
        if self.access.can_everywhere(p) {
            return Ok(());
        }
        let members = crate::host_groups::HostGroups::membership(&mut conn)
            .await
            .map_err(ApiError::internal)?;
        if hosts.iter().all(|h| self.access.allows_host(p, *h, &members)) {
            Ok(())
        } else {
            Err(ApiError::Forbidden)
        }
    }

    /// Refuses (403) an API token: for what only a person in a browser does.
    pub fn require_person(&self) -> Result<(), ApiError> {
        match self.via {
            Via::Session { .. } => Ok(()),
            Via::Token { .. } => Err(ApiError::Forbidden),
        }
    }

    /// Refuses unless a person passed the second step in this session in
    /// the last [`STEP_UP_SECONDS`] (403 `mfa_step_up_required`). API
    /// tokens never pass: these actions need a person (403 `forbidden`).
    pub fn require_recent_mfa(&self) -> Result<(), ApiError> {
        match &self.via {
            Via::Session { mfa_age_seconds, .. }
                if mfa_age_seconds.is_some_and(|age| age <= STEP_UP_SECONDS) =>
            {
                Ok(())
            }
            Via::Session { .. } => Err(ApiError::StepUpRequired),
            Via::Token { .. } => Err(ApiError::Forbidden),
        }
    }

    /// The user (or, for a token, the token) as an audit actor.
    pub fn actor(&self) -> Actor {
        match &self.via {
            Via::Session { .. } => Actor::user(self.user.id, &self.user.username),
            Via::Token { id, name, .. } => Actor {
                kind: ActorKind::ApiToken,
                id: Some(*id),
                name: format!("{} (token {name})", self.user.username),
            },
        }
    }

    /// Where the request came from.
    pub fn origin(&self) -> Origin {
        self.client.audit_origin()
    }
}

fn wants_review(headers: &HeaderMap) -> bool {
    headers.get("x-sentinel-review").is_some_and(|v| v == "1")
}

/// The token in an `Authorization` header: `Ok(None)` without the header,
/// `Err` if the header is not `Bearer <token>`.
fn bearer_token(headers: &HeaderMap) -> Result<Option<&str>, ApiError> {
    let Some(value) = headers.get(AUTHORIZATION) else {
        return Ok(None);
    };
    let value = value.to_str().map_err(|_| ApiError::Unauthorized)?;
    match value.split_once(' ') {
        Some((scheme, token)) if scheme.eq_ignore_ascii_case("bearer") && !token.trim().is_empty() => {
            Ok(Some(token.trim()))
        }
        _ => Err(ApiError::Unauthorized),
    }
}

impl<S> FromRequestParts<S> for Caller
where
    AppState: FromRef<S>,
    S: Send + Sync,
{
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let app = AppState::from_ref(state);
        // A request with an Authorization header is judged by it alone,
        // never by a cookie sent alongside.
        if let Some(token) = bearer_token(&parts.headers)? {
            let found =
                super::tokens::authenticate(&app, token, &parts.method, &client(&parts.extensions)).await?;
            let access = Access::load(&app.store, found.user.id)
                .await
                .map_err(ApiError::internal)?;
            // Tokens from before their role changed wait until it changes
            // back.
            if !access.may_have_tokens() {
                return Err(ApiError::Forbidden);
            }
            let access = access.limit_to(found.scope);
            return Ok(Self {
                user: found.user,
                via: Via::Token {
                    id: found.id,
                    name: found.name,
                    scope: found.scope,
                },
                client: client(&parts.extensions),
                access,
                review: wants_review(&parts.headers),
            });
        }
        let CurrentUser(signed_in) = CurrentUser::from_request_parts(parts, state).await?;
        let access = Access::load(&app.store, signed_in.user.id)
            .await
            .map_err(ApiError::internal)?;
        Ok(Self {
            user: signed_in.user,
            via: Via::Session {
                id: signed_in.session_id,
                mfa_age_seconds: signed_in.mfa_age_seconds,
            },
            client: signed_in.client,
            access,
            review: wants_review(&parts.headers),
        })
    }
}

/// A signed-in user whose second step in this session is at most
/// [`STEP_UP_SECONDS`] old: for sensitive actions ("ask for MFA again
/// before this"). Otherwise 403 `mfa_step_up_required`; the UI then asks
/// for a code and calls `POST /api/v2/auth/mfa/step-up`.
#[derive(Debug, Clone)]
pub struct RecentMfa(pub SignedIn);

impl<S> FromRequestParts<S> for RecentMfa
where
    AppState: FromRef<S>,
    S: Send + Sync,
{
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let CurrentUser(signed_in) = CurrentUser::from_request_parts(parts, state).await?;
        if !signed_in
            .mfa_age_seconds
            .is_some_and(|age| age <= STEP_UP_SECONDS)
        {
            return Err(ApiError::StepUpRequired);
        }
        Ok(Self(signed_in))
    }
}

/// What kind of session to start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Stage {
    /// After the password: only MFA endpoints accept it.
    MfaPending,
    /// After the second step, or the password of an account without one.
    Full,
    /// A replacement for a full session (after a password change).
    Renewed,
}

/// Starts a session for `user` and returns the cookie to set.
pub(super) async fn start_session(
    state: &AppState,
    user: &User,
    client: &ClientInfo,
    agent: Option<&str>,
    stage: Stage,
) -> Result<HeaderValue, ApiError> {
    let token = new_token()?;
    let agent: Option<String> = agent.map(|a| a.chars().take(256).collect());
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    sessions::insert(
        &mut conn,
        &NewSession {
            token_hash: &token_hash(&token),
            user_id: user.id,
            token_version: user.token_version,
            ttl_seconds: if stage == Stage::MfaPending {
                PENDING_TTL_SECONDS
            } else if user.source != "local" {
                DIRECTORY_SESSION_SECONDS
            } else {
                SESSION_TTL_SECONDS
            },
            source_ip: client.ip,
            user_agent: agent.as_deref(),
            mfa_pending: stage == Stage::MfaPending,
            mfa_done: stage == Stage::Full,
        },
    )
    .await
    .map_err(ApiError::internal)?;
    set_cookie(client.https, &token)
}

/// Sign-in details.
#[derive(Debug, Deserialize, ToSchema)]
pub struct SignInRequest {
    /// User name (any case).
    pub username: String,
    /// Password.
    #[schema(value_type = String, format = Password)]
    pub password: SecretString,
}

/// Who is signed in.
#[derive(Debug, Serialize, ToSchema)]
pub struct SessionView {
    /// The user.
    pub user: UserView,
}

/// What sign-in needs next.
#[derive(Debug, Clone, Copy, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum NextStep {
    /// Pass the second step: a code from the authenticator app or a
    /// recovery code (`POST /api/v2/auth/mfa/verify`), or a passkey
    /// (`POST /api/v2/auth/mfa/passkey/start`, then `.../finish`).
    Mfa,
    /// Set up a second step first: an authenticator app (`POST
    /// /api/v2/auth/mfa/authenticator`, then `.../confirm`) or a passkey
    /// (`POST /api/v2/auth/passkeys/register/start`, then `.../finish`).
    MfaSetup,
    /// Nothing: signed in. The account needs no second step.
    Done,
}

/// The second steps an account has set up. Said only after a right password.
#[derive(Debug, Clone, Copy, Serialize, ToSchema)]
pub struct SecondSteps {
    /// An authenticator app.
    pub authenticator: bool,
    /// At least one passkey.
    pub passkey: bool,
}

/// The password was right; `next` says whether a second step comes next.
#[derive(Debug, Serialize, ToSchema)]
pub struct SignInView {
    /// The user.
    pub user: UserView,
    /// What to do next.
    pub next: NextStep,
    /// What the account can use for `mfa` (a recovery code always works too).
    pub second_steps: SecondSteps,
}

/// Runs a sign-in `check` under the per-address limit: refused (429)
/// before `check` starts when the client's address has failed too often.
pub(super) async fn limited_sign_in(
    state: &AppState,
    origin: &Origin,
    check: impl Future<Output = Result<PasswordSignIn, ApiError>>,
) -> Result<User, ApiError> {
    let attempt = state
        .accounts
        .begin_sign_in(origin)
        .await
        .map_err(ApiError::internal)?
        .map_err(|b| ApiError::TooManySignIns(b.retry_after))?;
    match check.await {
        Ok(PasswordSignIn::Ok(user)) => {
            attempt.forgive();
            Ok(user)
        }
        Ok(PasswordSignIn::Failed | PasswordSignIn::Locked(_)) => Err(ApiError::InvalidCredentials),
        Ok(PasswordSignIn::Disabled) => Err(ApiError::AccountDisabled),
        Err(e) => {
            // The server's trouble, not a wrong guess.
            if e.status().is_server_error() {
                attempt.forgive();
            }
            Err(e)
        }
    }
}

/// What Sentinel's own second step is for an account.
pub(super) async fn next_step(state: &AppState, user: i64) -> Result<(NextStep, SecondSteps), ApiError> {
    let status = state
        .accounts
        .mfa_status(user)
        .await
        .map_err(ApiError::internal)?;
    let second_steps = SecondSteps {
        authenticator: status.authenticator,
        passkey: status.passkeys > 0,
    };
    let next = if status.any() {
        NextStep::Mfa
    } else {
        NextStep::MfaSetup
    };
    Ok((next, second_steps))
}

/// Checks the user name and password and sets a session cookie that only
/// the second step accepts (for 10 minutes). An account that needs no second
/// step is signed in at once (`next`: `done`).
#[utoipa::path(
    post, path = "/api/v2/auth/sign-in", tag = "auth",
    request_body = SignInRequest,
    responses(
        (status = 200, description = "Password right; a cookie for the second step, or for the session, is set", body = SignInView),
        (status = 401, description = "Wrong user name or password, or locked (`invalid_credentials`)", body = super::ErrorBody),
        (status = 403, description = "The account is disabled (`account_disabled`)", body = super::ErrorBody),
        (status = 429, description = "Too many failed sign-ins from this address (`rate_limited`, with `Retry-After`)", body = super::ErrorBody),
    )
)]
pub async fn sign_in(
    State(state): State<AppState>,
    headers: HeaderMap,
    axum::Extension(client): axum::Extension<ClientInfo>,
    ApiJson(body): ApiJson<SignInRequest>,
) -> Result<Response, ApiError> {
    let origin = client.audit_origin();
    let user = limited_sign_in(&state, &origin, async {
        state
            .accounts
            .check_password(&body.username, &body.password, &origin)
            .await
            .map_err(ApiError::internal)
    })
    .await?;
    let (mut next, second_steps) = next_step(&state, user.id).await?;
    let mut stage = Stage::MfaPending;
    if user.source == "local" && !user.second_step_required {
        next = NextStep::Done;
        stage = Stage::Full;
    }
    let agent = headers.get(USER_AGENT).and_then(|v| v.to_str().ok());
    let cookie = start_session(&state, &user, &client, agent, stage).await?;
    let mut res = Json(SignInView {
        user: (&user).into(),
        next,
        second_steps,
    })
    .into_response();
    res.headers_mut().append(SET_COOKIE, cookie);
    Ok(res)
}

/// Ends this session and clears the cookie. Always succeeds.
#[utoipa::path(
    post, path = "/api/v2/auth/sign-out", tag = "auth",
    responses((status = 204, description = "Signed out"))
)]
pub async fn sign_out(
    State(state): State<AppState>,
    headers: HeaderMap,
    extensions: axum::http::Extensions,
) -> Result<Response, ApiError> {
    if let Ok((session, client)) = load_session(&headers, &extensions, &state).await {
        state
            .store
            .delete_session(session.id)
            .await
            .map_err(ApiError::internal)?;
        let s = SignedIn {
            user: session.user,
            session_id: session.id,
            mfa_age_seconds: session.mfa_age_seconds,
            client,
        };
        audit(&state, &s, "auth.sign_out", json!({})).await?;
    }
    let mut res = axum::http::StatusCode::NO_CONTENT.into_response();
    clear_cookies(res.headers_mut());
    Ok(res)
}

/// Ends every session of the signed-in user, on every device.
#[utoipa::path(
    post, path = "/api/v2/auth/sign-out-everywhere", tag = "auth",
    responses(
        (status = 204, description = "Every session ended"),
        (status = 401, description = "Not signed in", body = super::ErrorBody),
    )
)]
pub async fn sign_out_everywhere(
    State(state): State<AppState>,
    session: SignedIn,
) -> Result<Response, ApiError> {
    let n = state
        .store
        .delete_user_sessions(session.user.id)
        .await
        .map_err(ApiError::internal)?;
    audit(
        &state,
        &session,
        "auth.sign_out_everywhere",
        json!({ "sessions": n }),
    )
    .await?;
    let mut res = axum::http::StatusCode::NO_CONTENT.into_response();
    clear_cookies(res.headers_mut());
    Ok(res)
}

/// The signed-in user.
#[utoipa::path(
    get, path = "/api/v2/auth/me", tag = "auth",
    responses(
        (status = 200, description = "The signed-in user and their access", body = MeView),
        (status = 401, description = "Not signed in", body = super::ErrorBody),
    )
)]
pub async fn me(State(state): State<AppState>, session: SignedIn) -> Result<Json<MeView>, ApiError> {
    let access = Access::load(&state.store, session.user.id)
        .await
        .map_err(ApiError::internal)?;
    Ok(Json(MeView {
        user: (&session.user).into(),
        access: AccessView::from(&access),
        preferences: Preferences::load(&state.store, session.user.id)
            .await
            .map_err(ApiError::internal)?,
        server: ServerLook {
            name: setting(&state, "general.server_name").await?,
            theme: setting(&state, "look.theme").await?,
            fun: setting(&state, "look.fun").await?,
            eye: setting(&state, "look.eye").await?,
        },
    }))
}

/// What a user may do and where, for the UI to show or hide actions. The
/// server checks every request itself.
#[derive(Debug, Serialize, ToSchema)]
pub struct AccessView {
    /// Their roles.
    pub roles: Vec<RoleRef>,
    /// Administrator (every permission, everywhere).
    pub admin: bool,
    /// Permission keys held anywhere, e.g. `inventory.edit`. Host
    /// permissions may be limited to host groups: see `grants`.
    pub permissions: Vec<&'static str>,
    /// What they may do where (every role's grants together).
    pub grants: Vec<GrantView>,
    /// Folders and sites they are limited to; empty means everywhere.
    pub scope: Vec<i64>,
    /// Whether they may have API tokens (`api.use`).
    pub tokens: bool,
    /// The page their roles open after signing in; `start_page` in
    /// `preferences` goes first. The UI opens the Overview for a page that
    /// they may not see.
    pub start_page: Option<String>,
}

impl From<&Access> for AccessView {
    fn from(a: &Access) -> Self {
        Self {
            roles: a.roles.clone(),
            admin: a.admin,
            permissions: a.permission_keys(),
            grants: a.grants.iter().map(GrantView::from).collect(),
            scope: match &a.scope {
                Scope::All => Vec::new(),
                Scope::Folders { roots, .. } => roots.clone(),
            },
            tokens: a.may_have_tokens(),
            start_page: a.start_page.clone(),
        }
    }
}

/// The signed-in user and their access.
#[derive(Debug, Serialize, ToSchema)]
pub struct MeView {
    /// The user.
    pub user: UserView,
    /// Role, permissions and scope.
    pub access: AccessView,
    /// What they picked for themselves.
    pub preferences: Preferences,
    /// The server's name, and the look for who picked nothing.
    pub server: ServerLook,
}

/// What every signed-in page needs from the settings.
#[derive(Debug, Serialize, ToSchema)]
pub struct ServerLook {
    /// The server's name.
    pub name: String,
    /// Theme for people who picked none: `dark`, `light` or `system`.
    pub theme: String,
    /// Jokes, for people who did not choose.
    pub fun: bool,
    /// The eye in the logo moves (`look.eye`).
    pub eye: bool,
}

pub(super) async fn setting<T: serde::de::DeserializeOwned>(
    state: &AppState,
    key: &str,
) -> Result<T, ApiError> {
    let def = SettingDef::find(key).ok_or_else(|| ApiError::internal(format!("{key} is not registered")))?;
    let value = state.settings.get(def).await.map_err(ApiError::internal)?;
    serde_json::from_value(value).map_err(ApiError::internal)
}

/// A password change.
#[derive(Debug, Deserialize, ToSchema)]
pub struct ChangePasswordRequest {
    /// The current password.
    #[schema(value_type = String, format = Password)]
    pub current_password: SecretString,
    /// The new password.
    #[schema(value_type = String, format = Password)]
    pub new_password: SecretString,
}

/// Changes the signed-in user's password. Every other session of the user
/// ends; this browser gets a new session.
#[utoipa::path(
    post, path = "/api/v2/auth/password", tag = "auth",
    request_body = ChangePasswordRequest,
    responses(
        (status = 200, description = "Changed; a new session cookie is set", body = SessionView),
        (status = 401, description = "Not signed in", body = super::ErrorBody),
        (status = 422, description = "Wrong current password or a rule broken (`fields`)", body = super::ErrorBody),
    )
)]
pub async fn change_password(
    State(state): State<AppState>,
    headers: HeaderMap,
    session: SignedIn,
    ApiJson(body): ApiJson<ChangePasswordRequest>,
) -> Result<Response, ApiError> {
    let origin = session.origin();
    let field =
        |name: &str, msg: String| ApiError::Validation([(name.to_owned(), msg)].into_iter().collect());
    match state
        .accounts
        .check_password(&session.user.username, &body.current_password, &origin)
        .await
        .map_err(ApiError::internal)?
    {
        PasswordSignIn::Ok(_) => {}
        PasswordSignIn::Locked(_) => {
            return Err(field(
                "current_password",
                "Too many wrong passwords. Wait 15 minutes and try again.".to_owned(),
            ));
        }
        PasswordSignIn::Failed | PasswordSignIn::Disabled => {
            return Err(field(
                "current_password",
                "The current password is wrong.".to_owned(),
            ));
        }
    }
    match state
        .accounts
        .set_password(
            session.user.id,
            &body.new_password,
            false,
            &session.actor(),
            &origin,
        )
        .await
    {
        Ok(_) => {}
        Err(AccountError::Password(problems)) => {
            let msg = problems.iter().map(|p| p.message()).collect::<Vec<_>>().join(" ");
            return Err(field("new_password", msg));
        }
        Err(AccountError::NotLocal) => {
            return Err(field("new_password", AccountError::NotLocal.to_string()));
        }
        Err(e) => return Err(ApiError::internal(e)),
    }
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let user = sentinel_store::users::get(&mut conn, session.user.id)
        .await
        .map_err(ApiError::internal)?
        .ok_or(ApiError::Unauthorized)?;
    drop(conn);
    let agent = headers.get(USER_AGENT).and_then(|v| v.to_str().ok());
    let cookie = start_session(&state, &user, &session.client, agent, Stage::Renewed).await?;
    let mut res = Json(SessionView { user: (&user).into() }).into_response();
    res.headers_mut().append(SET_COOKIE, cookie);
    Ok(res)
}

/// A second step: a code from the authenticator app, or a recovery code.
#[derive(Debug, Deserialize, ToSchema)]
pub struct MfaCodeRequest {
    /// The 6-digit code from the authenticator app.
    pub code: Option<String>,
    /// A recovery code (`xxxx-xxxx-xxxx-xxxx`), instead of `code`.
    pub recovery_code: Option<String>,
}

impl MfaCodeRequest {
    fn step(&self) -> Result<SecondStep<'_>, ApiError> {
        match (self.code.as_deref(), self.recovery_code.as_deref()) {
            (Some(c), None) => Ok(SecondStep::Code(c)),
            (None, Some(r)) => Ok(SecondStep::RecoveryCode(r)),
            _ => Err(field_error(
                "code",
                "Enter the code from your authenticator app, or a recovery code.",
            )),
        }
    }
}

pub(super) fn field_error(name: &str, message: &str) -> ApiError {
    ApiError::Validation([(name.to_owned(), message.to_owned())].into_iter().collect())
}

const WRONG_CODE: &str = "That code is wrong or was already used. Enter the current code.";
pub(super) const LOCKED_CODE: &str = "Too many wrong codes. Wait 15 minutes, then sign in again.";

/// Replaces a pending session with a full one; returns the cookie.
pub(super) async fn finish_sign_in(
    state: &AppState,
    pending: &MfaPending,
    headers: &HeaderMap,
) -> Result<HeaderValue, ApiError> {
    state
        .store
        .delete_session(pending.session_id)
        .await
        .map_err(ApiError::internal)?;
    let agent = headers.get(USER_AGENT).and_then(|v| v.to_str().ok());
    start_session(state, &pending.user, &pending.client, agent, Stage::Full).await
}

/// The signed-in user's second steps, and whether one was passed lately.
#[derive(Debug, Serialize, ToSchema)]
pub struct MfaView {
    /// What is set up.
    #[serde(flatten)]
    pub status: MfaStatus,
    /// One was passed in this session in the last 5 minutes, so sensitive
    /// actions go through.
    pub recent: bool,
    /// The account signs in with Microsoft, which can confirm it too
    /// (`POST /api/v2/auth/microsoft/confirm`).
    pub microsoft: bool,
    /// Signing in asks for a second step after the password.
    pub required: bool,
    /// The password confirms sensitive actions (`password` in
    /// `POST /api/v2/auth/mfa/step-up`), as no second step is asked for.
    pub password: bool,
}

/// The signed-in user's MFA state.
#[utoipa::path(
    get, path = "/api/v2/auth/mfa", tag = "auth",
    responses(
        (status = 200, description = "Second steps set up, recovery codes left", body = MfaView),
        (status = 401, description = "Not signed in", body = super::ErrorBody),
    )
)]
pub async fn mfa_status(State(state): State<AppState>, session: SignedIn) -> Result<Json<MfaView>, ApiError> {
    let status = state
        .accounts
        .mfa_status(session.user.id)
        .await
        .map_err(ApiError::internal)?;
    Ok(Json(MfaView {
        password: password_confirms(&session.user, &status),
        required: session.user.source != "local" || session.user.second_step_required,
        status,
        recent: session.mfa_age_seconds.is_some_and(|age| age <= STEP_UP_SECONDS),
        microsoft: session.user.source == "entra",
    }))
}

/// The second sign-in step. On success the session becomes a full one
/// (with a new cookie).
#[utoipa::path(
    post, path = "/api/v2/auth/mfa/verify", tag = "auth",
    request_body = MfaCodeRequest,
    responses(
        (status = 200, description = "Signed in; a new cookie is set", body = SessionView),
        (status = 401, description = "No session waiting for the second step", body = super::ErrorBody),
        (status = 422, description = "Wrong, reused or missing code; or locked", body = super::ErrorBody),
    )
)]
pub async fn mfa_verify(
    State(state): State<AppState>,
    headers: HeaderMap,
    pending: MfaPending,
    ApiJson(body): ApiJson<MfaCodeRequest>,
) -> Result<Response, ApiError> {
    let step = body.step()?;
    match state
        .accounts
        .check_second_step(&pending.user, step, &pending.client.audit_origin())
        .await
        .map_err(ApiError::internal)?
    {
        MfaCheck::Ok => {}
        MfaCheck::Failed => return Err(field_error("code", WRONG_CODE)),
        MfaCheck::Locked(_) => {
            state
                .store
                .delete_session(pending.session_id)
                .await
                .map_err(ApiError::internal)?;
            return Err(field_error("code", LOCKED_CODE));
        }
    }
    let cookie = finish_sign_in(&state, &pending, &headers).await?;
    let mut res = Json(SessionView {
        user: (&pending.user).into(),
    })
    .into_response();
    res.headers_mut().append(SET_COOKIE, cookie);
    Ok(res)
}

/// Starts setting up an authenticator app (during sign-in, for an account
/// that has none). Show `otpauth_uri` as a QR code and `secret` as text.
#[utoipa::path(
    post, path = "/api/v2/auth/mfa/authenticator", tag = "auth",
    responses(
        (status = 200, description = "A new secret to scan", body = TotpSetup),
        (status = 401, description = "No session waiting for the second step", body = super::ErrorBody),
        (status = 409, description = "A second step is already set up", body = super::ErrorBody),
    )
)]
pub async fn mfa_authenticator_setup(
    State(state): State<AppState>,
    pending: MfaPending,
) -> Result<Json<TotpSetup>, ApiError> {
    state
        .accounts
        .begin_totp(&pending.user)
        .await
        .map_err(ApiError::internal)?
        .map(Json)
        .ok_or_else(|| {
            ApiError::Conflict(
                "A second step (an authenticator app or a passkey) is already set up for this \
                 account. Use it, or ask an administrator to reset it."
                    .to_owned(),
            )
        })
}

/// Recovery codes, shown once.
#[derive(Debug, Serialize, ToSchema)]
pub struct RecoveryCodesView {
    /// The user.
    pub user: UserView,
    /// Ten codes; each works once. Shown only now.
    pub recovery_codes: Vec<String>,
}

/// Finishes setting up the authenticator with a code from it, signs in,
/// and returns recovery codes to save.
#[utoipa::path(
    post, path = "/api/v2/auth/mfa/authenticator/confirm", tag = "auth",
    request_body = MfaCodeRequest,
    responses(
        (status = 200, description = "Set up and signed in; save the recovery codes", body = RecoveryCodesView),
        (status = 401, description = "No session waiting for the second step", body = super::ErrorBody),
        (status = 422, description = "Wrong code", body = super::ErrorBody),
    )
)]
pub async fn mfa_authenticator_confirm(
    State(state): State<AppState>,
    headers: HeaderMap,
    pending: MfaPending,
    ApiJson(body): ApiJson<MfaCodeRequest>,
) -> Result<Response, ApiError> {
    let code = body
        .code
        .as_deref()
        .ok_or_else(|| field_error("code", "Enter the 6-digit code your authenticator app shows."))?;
    let codes = state
        .accounts
        .confirm_totp(&pending.user, code, &pending.client.audit_origin())
        .await
        .map_err(|e| match e {
            AccountError::SecondStepExists => ApiError::Conflict(e.to_string()),
            e => ApiError::internal(e),
        })?
        .ok_or_else(|| {
            field_error(
                "code",
                "That code does not match. Check that the app's clock is right and enter the current code.",
            )
        })?;
    let cookie = finish_sign_in(&state, &pending, &headers).await?;
    let mut res = Json(RecoveryCodesView {
        user: (&pending.user).into(),
        recovery_codes: codes,
    })
    .into_response();
    res.headers_mut().append(SET_COOKIE, cookie);
    Ok(res)
}

async fn step_up_with_password(
    state: &AppState,
    session: &SignedIn,
    password: &SecretString,
) -> Result<(), ApiError> {
    let status = state
        .accounts
        .mfa_status(session.user.id)
        .await
        .map_err(ApiError::internal)?;
    if !password_confirms(&session.user, &status) {
        return Err(field_error(
            "password",
            "This account confirms with its second step, not with the password.",
        ));
    }
    match state
        .accounts
        .confirm_password(&session.user, password, &session.origin())
        .await
        .map_err(ApiError::internal)?
    {
        MfaCheck::Ok => {}
        MfaCheck::Failed => return Err(field_error("password", "The password is wrong.")),
        MfaCheck::Locked(_) => {
            return Err(field_error(
                "password",
                "Too many wrong passwords. Wait 15 minutes and try again.",
            ));
        }
    }
    state
        .store
        .mark_session_mfa(session.session_id)
        .await
        .map_err(ApiError::internal)
}

/// A second step, or the password of an account that needs none.
#[derive(Debug, Deserialize, ToSchema)]
pub struct StepUpRequest {
    /// The code.
    #[serde(flatten)]
    pub step: MfaCodeRequest,
    /// The password, instead of a code, when `GET /api/v2/auth/mfa` says
    /// `password`.
    #[serde(default)]
    #[schema(value_type = Option<String>, format = Password)]
    pub password: Option<SecretString>,
}

/// Passes the second step again in this session, for actions that need a
/// recent one (`mfa_step_up_required`). An account that needs no second step
/// gives its password.
#[utoipa::path(
    post, path = "/api/v2/auth/mfa/step-up", tag = "auth",
    request_body = StepUpRequest,
    responses(
        (status = 204, description = "Recent second step recorded"),
        (status = 401, description = "Not signed in", body = super::ErrorBody),
        (status = 422, description = "Wrong, reused or missing code; or locked", body = super::ErrorBody),
    )
)]
pub async fn mfa_step_up(
    State(state): State<AppState>,
    CurrentUser(session): CurrentUser,
    ApiJson(body): ApiJson<StepUpRequest>,
) -> Result<Response, ApiError> {
    if let Some(password) = &body.password {
        step_up_with_password(&state, &session, password).await?;
        return Ok(axum::http::StatusCode::NO_CONTENT.into_response());
    }
    let step = body.step.step()?;
    match state
        .accounts
        .check_second_step(&session.user, step, &session.origin())
        .await
        .map_err(ApiError::internal)?
    {
        MfaCheck::Ok => {}
        MfaCheck::Failed => return Err(field_error("code", WRONG_CODE)),
        MfaCheck::Locked(_) => return Err(field_error("code", LOCKED_CODE)),
    }
    state
        .store
        .mark_session_mfa(session.session_id)
        .await
        .map_err(ApiError::internal)?;
    Ok(axum::http::StatusCode::NO_CONTENT.into_response())
}

/// New recovery codes; the old ones stop working. Needs a recent second
/// step.
#[utoipa::path(
    post, path = "/api/v2/auth/mfa/recovery-codes", tag = "auth",
    responses(
        (status = 200, description = "New codes, shown once", body = RecoveryCodesView),
        (status = 401, description = "Not signed in", body = super::ErrorBody),
        (status = 403, description = "Pass the second step again first (`mfa_step_up_required`)", body = super::ErrorBody),
    )
)]
pub async fn mfa_recovery_codes(
    State(state): State<AppState>,
    RecentMfa(session): RecentMfa,
) -> Result<Json<RecoveryCodesView>, ApiError> {
    let codes = state
        .accounts
        .regenerate_recovery_codes(&session.user, &session.origin())
        .await
        .map_err(ApiError::internal)?;
    Ok(Json(RecoveryCodesView {
        user: (&session.user).into(),
        recovery_codes: codes,
    }))
}

pub(super) async fn audit(
    state: &AppState,
    s: &SignedIn,
    action: &str,
    detail: serde_json::Value,
) -> Result<(), ApiError> {
    state
        .store
        .audit(
            &s.actor(),
            &s.origin(),
            &AuditEvent {
                action,
                outcome: Outcome::Success,
                target: Some(("user", &s.user.id.to_string())),
                detail,
            },
        )
        .await
        .map_err(ApiError::internal)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cookie_token_is_found_among_others() {
        let mut h = HeaderMap::new();
        h.append(
            COOKIE,
            HeaderValue::from_static("theme=dark; sentinel_session=abc; x=y"),
        );
        assert_eq!(cookie_token(&h).as_deref(), Some("abc"));
        let mut h = HeaderMap::new();
        h.append(COOKIE, HeaderValue::from_static("__Host-sentinel_session=def"));
        assert_eq!(cookie_token(&h).as_deref(), Some("def"));
        let mut h = HeaderMap::new();
        h.append(
            COOKIE,
            HeaderValue::from_static("sentinel_session=; other_sentinel_session=zzz"),
        );
        assert_eq!(cookie_token(&h), None);
    }

    #[test]
    fn cookies_are_http_only_strict_and_secure_over_https() -> Result<(), ApiError> {
        let c = set_cookie(true, "tok")?;
        let c = c.to_str().unwrap_or_default();
        assert!(c.starts_with("__Host-sentinel_session=tok; Path=/; HttpOnly; SameSite=Strict"));
        assert!(c.ends_with("; Secure"));
        let c = set_cookie(false, "tok")?;
        assert!(!c.to_str().unwrap_or_default().contains("Secure"));
        let t = new_token()?;
        assert_eq!(t.len(), 43, "256 bits, base64url");
        assert_ne!(t, new_token()?);
        Ok(())
    }
}
