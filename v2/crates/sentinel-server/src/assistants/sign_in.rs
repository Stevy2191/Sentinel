//! Lets in an app that takes no key, such as Claude on the web and on the
//! phone: OAuth 2.1 with PKCE, as the Model Context Protocol asks. The app
//! sends an administrator to Sentinel's page; after a yes it has an assistant
//! of its own, which is nobody's account and is shut out like any other.
//!
//! - Whoever can reach Sentinel may ask, so asking saves nothing: the id of
//!   an app is its own registration with our signature.
//! - A code goes only to the apps in [`Goes`] or to a program on the computer
//!   of the person who said yes.
//!
//! The endpoints for apps are `api::oauth`; the page uses `api::assistants`.

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use sentinel_store::assistants::{self as store, Code};
use sentinel_store::audit::{self, Actor, AuditEvent, Origin, Outcome};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use sqlx::PgConnection;
use url::{Host, Url};

use super::access::{self, KEY_PREFIX, name_taken, right_name, room, secret};
use crate::alerts::text_setting;
use crate::api::auth::Caller;
use crate::api::{ApiError, AppState};
use crate::api_tokens::token_hash;

/// Where apps on the internet reach `/mcp`, if not at the external address.
pub const ADDRESS: &str = "assistants.address";
/// How long a token to ask with works, in seconds; `store::add_tokens`.
pub const LASTS: u32 = 3600;
const REFRESH_PREFIX: &str = "sntlar_";
const CODE_PREFIX: &str = "sntlac_";
/// What our signature on a registration is good for.
const REGISTERED: &str = "assistants:app";
/// Longest address or id of an app.
const LONGEST: usize = 2000;

/// Sentinel's addresses for assistants: from the internet, then its own.
async fn bases(state: &AppState) -> Vec<String> {
    let mut all = Vec::new();
    for key in [ADDRESS, "general.external_url"] {
        all.extend(text_setting(&state.settings, key).await);
    }
    all
}

/// The address that a request to `host` was for. Only addresses from the
/// settings: what a request says about itself proves nothing.
pub async fn base_at(state: &AppState, host: Option<&str>) -> Option<String> {
    let all = bases(state).await;
    let here = all.iter().find(|b| {
        b.split_once("://")
            .is_some_and(|(_, rest)| host.is_some_and(|h| rest.eq_ignore_ascii_case(h)))
    });
    here.or(all.first()).cloned()
}

/// The address whose `/mcp` an app means; the first when it does not say.
async fn base_of(state: &AppState, resource: Option<&str>) -> Option<String> {
    let all = bases(state).await;
    match resource {
        None => all.into_iter().next(),
        Some(r) => all
            .into_iter()
            .find(|b| r.trim_end_matches('/').eq_ignore_ascii_case(&format!("{b}/mcp"))),
    }
}

/// Where a code goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Goes {
    /// A program on the computer of the person.
    Here,
    Claude,
    ChatGpt,
}

impl Goes {
    fn to(uri: &str) -> Option<Self> {
        if uri.len() > LONGEST {
            return None;
        }
        let url = Url::parse(uri).ok()?;
        if url.fragment().is_some() || !url.username().is_empty() || url.password().is_some() {
            return None;
        }
        let here = match url.host()? {
            Host::Domain(d) => d == "localhost",
            Host::Ipv4(ip) => ip.is_loopback(),
            Host::Ipv6(ip) => ip.is_loopback(),
        };
        if here {
            return (url.scheme() == "http").then_some(Self::Here);
        }
        if url.scheme() != "https" || url.port().is_some() || url.query().is_some() {
            return None;
        }
        match (url.host_str()?, url.path()) {
            ("claude.ai" | "claude.com", "/api/mcp/auth_callback") => Some(Self::Claude),
            ("chatgpt.com", "/connector_platform_oauth_redirect") => Some(Self::ChatGpt),
            ("chatgpt.com", p) if p.starts_with("/connector/oauth/") => Some(Self::ChatGpt),
            _ => None,
        }
    }
}

/// Whether two addresses are the same. A program on a computer has another
/// port each time.
fn same(registered: &str, asked: &str) -> bool {
    if registered == asked {
        return true;
    }
    match (Url::parse(registered), Url::parse(asked)) {
        (Ok(a), Ok(b)) => {
            Goes::to(registered) == Some(Goes::Here)
                && Goes::to(asked) == Some(Goes::Here)
                && (a.host_str(), a.path(), a.query()) == (b.host_str(), b.path(), b.query())
        }
        _ => false,
    }
}

/// What an app said about itself; its id is this, signed.
#[derive(Debug, Serialize, Deserialize)]
struct Registered {
    n: String,
    r: Vec<String>,
}

/// Registers an app: its id, and the addresses that count. `None` when none
/// of them may get a code.
pub fn register(
    state: &AppState,
    name: Option<&str>,
    redirects: &[String],
) -> Result<Option<(String, Vec<String>)>, ApiError> {
    let good: Vec<String> = redirects
        .iter()
        .take(10)
        .filter(|r| Goes::to(r).is_some())
        .cloned()
        .collect();
    if good.is_empty() {
        return Ok(None);
    }
    let app = Registered {
        n: plain(name.unwrap_or_default()),
        r: good.clone(),
    };
    let text = serde_json::to_vec(&app).map_err(ApiError::internal)?;
    let signature = state.settings.keys().sign(REGISTERED, &text);
    let id = format!(
        "{}.{}",
        URL_SAFE_NO_PAD.encode(&text),
        URL_SAFE_NO_PAD.encode(signature)
    );
    Ok((id.len() <= LONGEST * 2).then_some((id, good)))
}

/// A name that can be shown.
fn plain(name: &str) -> String {
    let name: String = name
        .chars()
        .filter(|c| !c.is_control() && !super::proposals::hidden(*c))
        .take(60)
        .collect();
    match name.trim() {
        "" => "AI app".to_owned(),
        n => n.to_owned(),
    }
}

/// The name of the app with this id, if it may get a code there.
fn app_name(state: &AppState, client_id: &str, redirect_uri: &str) -> Option<(String, Goes)> {
    let goes = Goes::to(redirect_uri)?;
    if client_id.len() > LONGEST * 2 {
        return None;
    }
    // Its id is the address of a page about it. We do not read that page: a
    // stranger could make Sentinel open any address. The code goes to the
    // app that the id names, or stays on this computer.
    if client_id.starts_with("https://") {
        let url = Url::parse(client_id).ok()?;
        let name = match (url.host_str()?, goes) {
            ("claude.ai" | "claude.com", Goes::Claude) => "Claude".to_owned(),
            ("claude.ai" | "claude.com", Goes::Here) => "Claude Code".to_owned(),
            ("chatgpt.com", Goes::ChatGpt) => "ChatGPT".to_owned(),
            (host, Goes::Here) => plain(host),
            _ => return None,
        };
        return Some((name, goes));
    }
    let (text, signature) = client_id.split_once('.')?;
    let text = URL_SAFE_NO_PAD.decode(text).ok()?;
    let signature = URL_SAFE_NO_PAD.decode(signature).ok()?;
    if !state.settings.keys().verify(REGISTERED, &text, &signature) {
        return None;
    }
    let app: Registered = serde_json::from_slice(&text).ok()?;
    app.r
        .iter()
        .any(|r| same(r, redirect_uri))
        .then_some((app.n, goes))
}

/// What an app asks, as it is in the address of Sentinel's page.
#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub struct Request {
    /// Has to be `code`.
    pub response_type: String,
    /// Id of the app.
    pub client_id: String,
    /// Where the answer goes.
    pub redirect_uri: String,
    /// The hash of what only the app knows.
    pub code_challenge: String,
    /// Has to be `S256`.
    pub code_challenge_method: String,
    /// Given back as it is.
    #[serde(default)]
    pub state: Option<String>,
    /// Sentinel's address for assistants.
    #[serde(default)]
    pub resource: Option<String>,
}

/// An app that asks to be let in.
#[derive(Debug, Clone)]
pub struct Asks {
    /// What it calls itself.
    pub app: String,
    /// Whether it is a program on this computer; anybody can write one.
    pub here: bool,
    /// The site that gets the answer.
    pub goes_to: String,
    base: String,
}

impl Asks {
    fn back(&self, request: &Request, answer: (&str, &str)) -> Result<String, ApiError> {
        let mut url = Url::parse(&request.redirect_uri).map_err(ApiError::internal)?;
        url.query_pairs_mut()
            .append_pair(answer.0, answer.1)
            .append_pair("iss", &self.base);
        if let Some(state) = &request.state {
            url.query_pairs_mut().append_pair("state", state);
        }
        Ok(url.into())
    }

    /// Where to go with a no.
    pub fn no(&self, request: &Request) -> Result<String, ApiError> {
        self.back(request, ("error", "access_denied"))
    }
}

/// Who asks. An error stays on Sentinel's page: an address that is not
/// right gets nothing, not even a no.
pub async fn asks(state: &AppState, caller: &Caller, request: &Request) -> Result<Asks, ApiError> {
    access::require(caller)?;
    if !super::enabled(&state.settings)
        .await
        .map_err(ApiError::internal)?
    {
        return Err(ApiError::Conflict(
            "AI assistants are turned off. Turn them on first, then connect again.".to_owned(),
        ));
    }
    let wrong = |why: &str| ApiError::BadRequest(format!("{why} Start again in the app."));
    let (app, goes) = app_name(state, &request.client_id, &request.redirect_uri)
        .ok_or_else(|| wrong("Sentinel does not know this app, or where its answer would go."))?;
    let challenge = &request.code_challenge;
    if request.response_type != "code"
        || request.code_challenge_method != "S256"
        || URL_SAFE_NO_PAD.decode(challenge).map(|c| c.len()) != Ok(32)
        || request.state.as_ref().is_some_and(|s| s.len() > LONGEST)
    {
        return Err(wrong("The app asked in a way that Sentinel does not take."));
    }
    if bases(state).await.is_empty() {
        return Err(ApiError::Conflict(
            "Set Sentinel's external address first (Admin > Settings), then connect again.".to_owned(),
        ));
    }
    let base = base_of(state, request.resource.as_deref())
        .await
        .ok_or_else(|| wrong("The app asked for another address than Sentinel's."))?;
    let goes_to = Url::parse(&request.redirect_uri)
        .ok()
        .and_then(|u| u.host_str().map(str::to_owned))
        .unwrap_or_default();
    Ok(Asks {
        app,
        here: goes == Goes::Here,
        goes_to,
        base,
    })
}

/// Says yes: the app gets an assistant with this name, or the one that has
/// it if that signs in too. Returns where to go.
pub async fn allow(
    state: &AppState,
    caller: &Caller,
    request: &Request,
    name: &str,
    may_propose: bool,
) -> Result<String, ApiError> {
    let asks = asks(state, caller, request).await?;
    let name = right_name(name)?;
    let code = secret(CODE_PREFIX)?;
    let mut tx = state.store.pool().begin().await.map_err(ApiError::internal)?;
    let all = store::all(&mut tx).await.map_err(ApiError::internal)?;
    let known = all
        .into_iter()
        .find(|a| a.name.to_lowercase() == name.to_lowercase());
    let (id, action) = match known {
        Some(a) if a.signs_in => {
            store::lock(&mut tx, a.id)
                .await
                .map_err(ApiError::internal)?
                .ok_or_else(name_taken)?;
            store::change(&mut tx, a.id, true, may_propose)
                .await
                .map_err(ApiError::internal)?;
            if !may_propose {
                store::reject_all(&mut tx, a.id, "It only looks now.")
                    .await
                    .map_err(ApiError::internal)?;
            }
            (a.id, "assistant.connect")
        }
        Some(_) => return Err(name_taken()),
        None => {
            room(&mut tx).await?;
            let id = store::add_signs_in(&mut tx, name, may_propose)
                .await
                .map_err(ApiError::internal)?
                .ok_or_else(name_taken)?;
            (id, "assistant.add")
        }
    };
    let new = Code {
        assistant_id: id,
        client_hash: token_hash(&request.client_id).to_vec(),
        redirect_uri: request.redirect_uri.clone(),
        challenge: request.code_challenge.clone(),
    };
    store::add_code(&mut tx, &token_hash(&code), &new)
        .await
        .map_err(ApiError::internal)?;
    let detail = json!({
        "name": name, "may_propose": may_propose, "app": asks.app, "signs_in_from": asks.goes_to,
    });
    access::note(&mut tx, caller, action, id, detail).await?;
    tx.commit().await.map_err(ApiError::internal)?;
    asks.back(request, ("code", &code))
}

/// New tokens for an app.
#[derive(Debug)]
pub struct Tokens {
    /// To ask with, for [`LASTS`] seconds.
    pub access: String,
    /// To get the next ones with, once.
    pub refresh: String,
}

/// Why an app gets no tokens, in the words of OAuth.
#[derive(Debug)]
pub enum No {
    /// The code or token is wrong, used or old, or the assistant is shut out.
    Grant,
    /// Tokens for another address.
    Target,
    /// Our own fault.
    Internal(ApiError),
}

fn internal(e: impl std::fmt::Display) -> No {
    No::Internal(ApiError::internal(e))
}

async fn give(conn: &mut PgConnection, id: i64, client_hash: &[u8]) -> Result<Tokens, No> {
    let tokens = Tokens {
        access: secret(KEY_PREFIX).map_err(No::Internal)?,
        refresh: secret(REFRESH_PREFIX).map_err(No::Internal)?,
    };
    let (a, r) = (token_hash(&tokens.access), token_hash(&tokens.refresh));
    store::add_tokens(conn, id, client_hash, &a, &r)
        .await
        .map_err(internal)?;
    Ok(tokens)
}

/// The assistant, locked, unless it is shut out.
async fn let_in(conn: &mut PgConnection, id: i64) -> Result<(), No> {
    match store::lock(conn, id).await.map_err(internal)? {
        Some(a) if a.enabled => Ok(()),
        _ => Err(No::Grant),
    }
}

/// Tokens for a code. Earlier ones of the same assistant stop working.
pub async fn trade_code(
    state: &AppState,
    code: &str,
    client_id: &str,
    redirect_uri: &str,
    verifier: &str,
    resource: Option<&str>,
) -> Result<Tokens, No> {
    if base_of(state, resource).await.is_none() {
        return Err(No::Target);
    }
    let mut tx = state.store.pool().begin().await.map_err(internal)?;
    let found = store::take_code(&mut tx, &token_hash(code))
        .await
        .map_err(internal)?
        .ok_or(No::Grant)?;
    let right = found.client_hash == token_hash(client_id)
        && found.redirect_uri == redirect_uri
        && (43..=128).contains(&verifier.len())
        && found.challenge == URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    if !right {
        // The code is used up all the same.
        tx.commit().await.map_err(internal)?;
        return Err(No::Grant);
    }
    let_in(&mut tx, found.assistant_id).await?;
    store::remove_tokens(&mut tx, found.assistant_id)
        .await
        .map_err(internal)?;
    let tokens = give(&mut tx, found.assistant_id, &found.client_hash).await?;
    tx.commit().await.map_err(internal)?;
    Ok(tokens)
}

/// The next tokens. A refresh token that comes back after it was used is in
/// two hands: then all of them stop working, and the app signs in again.
pub async fn refresh(
    state: &AppState,
    token: &str,
    client_id: &str,
    resource: Option<&str>,
) -> Result<Tokens, No> {
    if base_of(state, resource).await.is_none() {
        return Err(No::Target);
    }
    let mut tx = state.store.pool().begin().await.map_err(internal)?;
    let found = store::use_refresh(&mut tx, &token_hash(token))
        .await
        .map_err(internal)?
        .ok_or(No::Grant)?;
    if found.client_hash != token_hash(client_id) {
        return Err(No::Grant);
    }
    if found.stale {
        store::remove_tokens(&mut tx, found.assistant_id)
            .await
            .map_err(internal)?;
        let id = found.assistant_id.to_string();
        let name = store::lock(&mut tx, found.assistant_id)
            .await
            .map_err(internal)?
            .map(|a| a.name);
        audit::audit(
            &mut tx,
            &Actor::system("assistants"),
            &Origin::default(),
            &AuditEvent {
                action: "assistant.signed_out",
                outcome: Outcome::Denied,
                target: Some(("assistant", &id)),
                detail: json!({ "name": name, "why": "A token was used twice." }),
            },
        )
        .await
        .map_err(internal)?;
        tx.commit().await.map_err(internal)?;
        return Err(No::Grant);
    }
    // Rolled back when it is shut out: the token still works once let in.
    let_in(&mut tx, found.assistant_id).await?;
    let tokens = give(&mut tx, found.assistant_id, &found.client_hash).await?;
    tx.commit().await.map_err(internal)?;
    Ok(tokens)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_name_of_an_app_hides_nothing() {
        assert_eq!(plain("Cla\u{202e}ude\u{200b}\n"), "Claude");
        assert_eq!(plain("\u{200b} \u{feff}"), "AI app");
    }

    #[test]
    fn a_code_goes_only_to_known_apps_or_stays_on_the_computer() {
        for (uri, goes) in [
            ("https://claude.ai/api/mcp/auth_callback", Some(Goes::Claude)),
            ("https://claude.com/api/mcp/auth_callback", Some(Goes::Claude)),
            ("https://chatgpt.com/connector/oauth/abc", Some(Goes::ChatGpt)),
            ("http://localhost:3118/callback", Some(Goes::Here)),
            ("http://127.0.0.1/callback", Some(Goes::Here)),
            ("http://[::1]:9/x", Some(Goes::Here)),
            ("https://claude.ai/other", None),
            ("https://claude.ai/api/mcp/auth_callback?to=x", None),
            ("https://claude.ai:8443/api/mcp/auth_callback", None),
            ("http://claude.ai/api/mcp/auth_callback", None),
            ("https://claude.ai.example.org/api/mcp/auth_callback", None),
            ("https://claude.ai@example.org/api/mcp/auth_callback", None),
            ("https://chatgpt.com/connector/oauth/../../x", None),
            ("http://localhost.example.org/callback", None),
            ("http://localhost/callback#x", None),
            ("javascript:alert(1)", None),
            ("claude://callback", None),
        ] {
            assert_eq!(Goes::to(uri), goes, "{uri}");
        }
    }

    #[test]
    fn a_program_may_use_another_port_and_nothing_else() {
        let at = "http://localhost/callback";
        assert!(same(at, "http://localhost:3118/callback"));
        assert!(!same(at, "http://localhost:3118/other"));
        assert!(!same(at, "http://127.0.0.1:3118/callback"));
        assert!(!same(
            "https://chatgpt.com/connector/oauth/a",
            "https://chatgpt.com/connector/oauth/b"
        ));
    }
}
