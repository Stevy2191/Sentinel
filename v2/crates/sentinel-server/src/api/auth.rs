//! Sign-in sessions: the session cookie, the [`SignedIn`] and
//! [`CurrentUser`] extractors every protected handler uses, and the
//! `/api/v2/auth/*` endpoints.
//!
//! The cookie holds a random 256-bit token; the database keeps only its
//! SHA-256 (`sessions.token_hash`). Cookies are `HttpOnly`,
//! `SameSite=Strict`, and `Secure` with the `__Host-` prefix whenever the
//! request came over HTTPS. Developer notes: `v2/docs/dev/sessions.md`.

use axum::extract::{FromRef, FromRequestParts, State};
use axum::http::header::{COOKIE, SET_COOKIE, USER_AGENT};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use secrecy::SecretString;
use sentinel_store::audit::{Actor, AuditEvent, Origin, Outcome};
use sentinel_store::sessions::{self, NewSession};
use sentinel_store::users::User;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use utoipa::ToSchema;

use super::security::ClientInfo;
use super::{ApiError, ApiJson, AppState};
use crate::accounts::{AccountError, PasswordSignIn};
use crate::settings::SettingDef;

/// Cookie name over HTTPS (`__Host-`: Secure, Path=/, no Domain).
pub const COOKIE_SECURE: &str = "__Host-sentinel_session";
/// Cookie name over plain HTTP (a homelab without TLS).
pub const COOKIE_PLAIN: &str = "sentinel_session";
/// A session lasts this long after its last use (sliding).
pub const SESSION_TTL_SECONDS: i64 = 30 * 24 * 3600;

/// The `/api/v2/auth` routes.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/sign-in", post(sign_in))
        .route("/sign-out", post(sign_out))
        .route("/sign-out-everywhere", post(sign_out_everywhere))
        .route("/me", get(me))
        .route("/password", post(change_password))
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

fn client(parts_ext: &axum::http::Extensions) -> ClientInfo {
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

/// A signed-in request, including one whose user must change their
/// password first. Use [`CurrentUser`] in almost every handler.
#[derive(Debug, Clone)]
pub struct SignedIn {
    /// The user.
    pub user: User,
    /// The session id.
    pub session_id: i64,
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

impl<S> FromRequestParts<S> for SignedIn
where
    AppState: FromRef<S>,
    S: Send + Sync,
{
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let state = AppState::from_ref(state);
        let token = cookie_token(&parts.headers).ok_or(ApiError::Unauthorized)?;
        let idle_minutes = match SettingDef::find("security.session_idle_minutes") {
            Some(def) => state
                .settings
                .get(def)
                .await
                .map_err(ApiError::internal)?
                .as_i64()
                .unwrap_or(0),
            None => 0,
        };
        let session = state
            .store
            .active_session(&token_hash(&token), idle_minutes * 60)
            .await
            .map_err(ApiError::internal)?
            .ok_or(ApiError::Unauthorized)?;
        if session.stale {
            state
                .store
                .touch_session(session.id, SESSION_TTL_SECONDS)
                .await
                .map_err(ApiError::internal)?;
        }
        Ok(Self {
            user: session.user,
            session_id: session.id,
            client: client(&parts.extensions),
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

/// Starts a session for `user` and returns the cookie to set.
async fn start_session(
    state: &AppState,
    user: &User,
    client: &ClientInfo,
    agent: Option<&str>,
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
            ttl_seconds: SESSION_TTL_SECONDS,
            source_ip: client.ip,
            user_agent: agent.as_deref(),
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

/// Signs in with a user name and password and sets the session cookie.
#[utoipa::path(
    post, path = "/api/v2/auth/sign-in", tag = "auth",
    request_body = SignInRequest,
    responses(
        (status = 200, description = "Signed in; the session cookie is set", body = SessionView),
        (status = 401, description = "Wrong user name or password, or locked (`invalid_credentials`)", body = super::ErrorBody),
        (status = 403, description = "The account is disabled (`account_disabled`)", body = super::ErrorBody),
    )
)]
pub async fn sign_in(
    State(state): State<AppState>,
    headers: HeaderMap,
    axum::Extension(client): axum::Extension<ClientInfo>,
    ApiJson(body): ApiJson<SignInRequest>,
) -> Result<Response, ApiError> {
    let origin = client.audit_origin();
    let outcome = state
        .accounts
        .check_password(&body.username, &body.password, &origin)
        .await
        .map_err(ApiError::internal)?;
    let user = match outcome {
        PasswordSignIn::Ok(user) => user,
        PasswordSignIn::Failed | PasswordSignIn::Locked(_) => return Err(ApiError::InvalidCredentials),
        PasswordSignIn::Disabled => return Err(ApiError::AccountDisabled),
    };
    let agent = headers.get(USER_AGENT).and_then(|v| v.to_str().ok());
    let cookie = start_session(&state, &user, &client, agent).await?;
    let mut res = Json(SessionView { user: (&user).into() }).into_response();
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
    session: Result<SignedIn, ApiError>,
) -> Result<Response, ApiError> {
    if let Ok(s) = session {
        state
            .store
            .delete_session(s.session_id)
            .await
            .map_err(ApiError::internal)?;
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
        (status = 200, description = "The signed-in user", body = SessionView),
        (status = 401, description = "Not signed in", body = super::ErrorBody),
    )
)]
pub async fn me(session: SignedIn) -> Json<SessionView> {
    Json(SessionView {
        user: (&session.user).into(),
    })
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
    let cookie = start_session(&state, &user, &session.client, agent).await?;
    let mut res = Json(SessionView { user: (&user).into() }).into_response();
    res.headers_mut().append(SET_COOKIE, cookie);
    Ok(res)
}

async fn audit(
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
