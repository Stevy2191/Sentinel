//! Sign in with Microsoft (Entra ID): OpenID Connect with the
//! authorization code flow, PKCE, state and nonce, for one organization.
//!
//! The browser goes to Microsoft and comes back to a page of the web app,
//! which hands the code to the API. What has to match (state, nonce, the
//! PKCE verifier) waits in a sealed cookie of that browser, so nothing is
//! kept on the server and a link made by someone else leads nowhere.
//!
//! [`groups`] decides who gets in and what they get; [`token`] checks what
//! Microsoft signed. Developer notes: `v2/docs/dev/microsoft-sign-in.md`;
//! user-facing: `v2/help/sign-in-with-microsoft.md`.

pub mod groups;
pub mod token;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use reqwest::header::HeaderMap;
use reqwest::{Method, Url};
use secrecy::{ExposeSecret, SecretString};
use sentinel_notify::outbound::{Answer, Call, Outbound, SendError};
use sentinel_store::{Store, StoreError};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::settings::{SettingDef, Settings, SettingsError};
use token::Claims;

/// Where Microsoft signs people in.
pub const AUTHORITY: &str = "https://login.microsoftonline.com";
/// The page of the web app that Microsoft sends people back to.
pub const RETURN_PATH: &str = "/sign-in/microsoft";
/// How long someone may take at Microsoft.
pub const WAIT_SECONDS: i64 = 15 * 60;
/// A sign-in at Microsoft this many seconds ago still counts as recent.
const RECENT_SECONDS: i64 = crate::api::auth::STEP_UP_SECONDS;
/// Clocks may differ this much.
const SKEW_SECONDS: i64 = 60;

const COOKIE_CONTEXT: &str = "microsoft_sign_in";
const SYSTEM: &str = "Microsoft";

/// Why it did not work.
#[derive(Debug, thiserror::Error)]
pub enum MicrosoftError {
    /// Something has to be set first; says what.
    #[error("{0}")]
    NotSetUp(&'static str),
    /// Nobody is waiting for this answer in this browser.
    #[error("That took too long, or was started in another browser. Try again.")]
    Expired,
    /// Microsoft, or the person there, said no; or what it sent is wrong.
    /// For administrators, since it can name settings.
    #[error("{0}")]
    Refused(String),
    /// Microsoft could not be reached.
    #[error("{0}")]
    Unreachable(String),
    /// Nobody gave this person access.
    #[error("{0}")]
    NoAccess(String),
    /// Another account has the name.
    #[error(
        "An account named {0} is already in Sentinel, and it is not a Microsoft one. Ask an \
         administrator to delete or keep using that one."
    )]
    NameTaken(String),
    /// Database failure.
    #[error(transparent)]
    Store(#[from] StoreError),
    /// Settings failure.
    #[error(transparent)]
    Settings(#[from] SettingsError),
    /// Randomness or sealing failed.
    #[error("{0}")]
    Internal(String),
}

impl From<sqlx::Error> for MicrosoftError {
    fn from(e: sqlx::Error) -> Self {
        Self::Store(e.into())
    }
}

/// What a trip to Microsoft is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Purpose {
    /// Signing in.
    SignIn,
    /// "Confirm it is you" for a sensitive action.
    Confirm,
    /// An administrator tries the settings.
    Test,
}

/// What waits in the browser meanwhile.
#[derive(Serialize, Deserialize)]
struct Waiting {
    purpose: Purpose,
    state: String,
    nonce: String,
    verifier: String,
    /// The app, so that a change of settings ends it.
    client: String,
    until: i64,
}

/// A trip to Microsoft: where to send the browser, and what to put in its
/// cookie.
#[derive(Debug)]
pub struct Trip {
    /// Address at Microsoft.
    pub url: String,
    /// Sealed cookie value.
    pub cookie: String,
}

/// Who came back, as Microsoft says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Person {
    /// Tenant id / object id: who they are for good.
    pub external_id: String,
    /// Object id.
    pub object_id: String,
    /// Sign-in name at Microsoft.
    pub username: String,
    /// Name.
    pub name: String,
    /// Email, if it told one.
    pub email: Option<String>,
    /// Object ids of their groups.
    pub groups: Vec<String>,
    /// They are in more groups than fit; `groups` is empty.
    pub too_many_groups: bool,
    /// Microsoft says it asked for a second step.
    pub second_step: bool,
    /// Seconds since they last proved who they are to Microsoft, if told.
    pub signed_in_ago: Option<i64>,
}

impl Person {
    /// Whether they proved who they are within the last minutes.
    pub fn is_recent(&self) -> bool {
        self.signed_in_ago
            .is_some_and(|s| s <= RECENT_SECONDS + SKEW_SECONDS)
    }
}

/// What is set.
#[derive(Debug)]
struct Config {
    tenant: String,
    client: String,
    secret: SecretString,
    back: String,
}

/// The service. Cheap to clone.
#[derive(Debug, Clone)]
pub struct Microsoft {
    store: Store,
    settings: Settings,
    authority: String,
}

fn def(key: &str) -> Result<&'static SettingDef, MicrosoftError> {
    SettingDef::find(key).ok_or_else(|| MicrosoftError::Internal(format!("{key} is not registered")))
}

fn random() -> Result<String, MicrosoftError> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| MicrosoftError::Internal(e.to_string()))?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

fn now() -> i64 {
    jiff::Timestamp::now().as_second()
}

impl Microsoft {
    /// The service, for the real Microsoft.
    pub fn new(store: Store, settings: Settings) -> Self {
        Self {
            store,
            settings,
            authority: AUTHORITY.to_owned(),
        }
    }

    /// The same with another address for Microsoft (tests).
    #[must_use]
    pub fn at(mut self, authority: &str) -> Self {
        authority.trim_end_matches('/').clone_into(&mut self.authority);
        self
    }

    async fn text(&self, key: &str) -> Result<Option<String>, MicrosoftError> {
        Ok(self
            .settings
            .get(def(key)?)
            .await?
            .as_str()
            .filter(|s| !s.is_empty())
            .map(str::to_owned))
    }

    async fn on(&self, key: &str) -> Result<bool, MicrosoftError> {
        Ok(self.settings.get(def(key)?).await? == Value::Bool(true))
    }

    /// Whether people can sign in with it: switched on, and everything set.
    pub async fn is_on(&self) -> Result<bool, MicrosoftError> {
        if !self.on("microsoft.enabled").await? {
            return Ok(false);
        }
        match self.config().await {
            Ok(_) => Ok(true),
            Err(MicrosoftError::NotSetUp(_)) => Ok(false),
            Err(e) => Err(e),
        }
    }

    /// Whether the organization makes sure that Microsoft always asks for a
    /// second step, so that Sentinel does not have to.
    pub async fn vouches(&self) -> Result<bool, MicrosoftError> {
        self.on("microsoft.always_second_step").await
    }

    /// The address Microsoft sends people back to; `None` while Sentinel's
    /// own address is not set.
    pub async fn return_address(&self) -> Result<Option<String>, MicrosoftError> {
        Ok(self
            .text("general.external_url")
            .await?
            .map(|u| format!("{u}{RETURN_PATH}")))
    }

    async fn config(&self) -> Result<Config, MicrosoftError> {
        let missing = MicrosoftError::NotSetUp;
        Ok(Config {
            tenant: self
                .text("microsoft.tenant_id")
                .await?
                .ok_or(missing("Enter the directory (tenant) ID first."))?,
            client: self
                .text("microsoft.client_id")
                .await?
                .ok_or(missing("Enter the application (client) ID first."))?,
            secret: self
                .settings
                .get_secret(def("microsoft.client_secret")?)
                .await?
                .ok_or(missing("Enter the client secret first."))?,
            back: self
                .return_address()
                .await?
                .ok_or(missing("Set Sentinel's address in Admin > Settings first."))?,
        })
    }

    /// Starts a trip.
    pub async fn begin(&self, purpose: Purpose) -> Result<Trip, MicrosoftError> {
        // A test comes before switching it on.
        if purpose != Purpose::Test && !self.is_on().await? {
            return Err(MicrosoftError::NotSetUp("Sign in with Microsoft is not set up."));
        }
        let c = self.config().await?;
        let waiting = Waiting {
            purpose,
            state: random()?,
            nonce: random()?,
            verifier: random()?,
            client: format!("{}/{}", c.tenant, c.client),
            until: now() + WAIT_SECONDS,
        };
        let mut url = self.endpoint(&c, "oauth2/v2.0/authorize")?;
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(waiting.verifier.as_bytes()));
        {
            let mut q = url.query_pairs_mut();
            q.append_pair("client_id", &c.client)
                .append_pair("response_type", "code")
                .append_pair("response_mode", "query")
                .append_pair("redirect_uri", &c.back)
                .append_pair("scope", "openid profile email")
                .append_pair("state", &waiting.state)
                .append_pair("nonce", &waiting.nonce)
                .append_pair("code_challenge", &challenge)
                .append_pair("code_challenge_method", "S256");
            // Ask again, even in a browser that is signed in there. The
            // answer is checked: the address can be changed on its way.
            if purpose == Purpose::Confirm {
                q.append_pair("prompt", "login");
            }
        }
        let plain = serde_json::to_string(&waiting).map_err(|e| MicrosoftError::Internal(e.to_string()))?;
        let cookie = self
            .settings
            .keys()
            .seal_str(COOKIE_CONTEXT, &plain)
            .map_err(|e| MicrosoftError::Internal(e.to_string()))?;
        Ok(Trip {
            url: url.into(),
            cookie,
        })
    }

    fn endpoint(&self, c: &Config, path: &str) -> Result<Url, MicrosoftError> {
        Url::parse(&format!("{}/{}/{path}", self.authority, c.tenant))
            .map_err(|e| MicrosoftError::Internal(e.to_string()))
    }

    /// The trip a browser comes back from, by its cookie.
    pub fn returning(&self, cookie: Option<&str>, state: &str) -> Result<Returning, MicrosoftError> {
        let opened = self
            .settings
            .keys()
            .open_str(COOKIE_CONTEXT, cookie.ok_or(MicrosoftError::Expired)?)
            .map_err(|_| MicrosoftError::Expired)?;
        let waiting: Waiting =
            serde_json::from_str(opened.expose_secret()).map_err(|_| MicrosoftError::Expired)?;
        if waiting.state != state || waiting.until < now() {
            return Err(MicrosoftError::Expired);
        }
        Ok(Returning(waiting))
    }

    /// Trades the code for who the person is.
    pub async fn finish(&self, trip: Returning, code: &str) -> Result<Person, MicrosoftError> {
        let waiting = trip.0;
        if waiting.purpose != Purpose::Test && !self.is_on().await? {
            return Err(MicrosoftError::Expired);
        }
        let c = self.config().await?;
        if waiting.client != format!("{}/{}", c.tenant, c.client) {
            return Err(MicrosoftError::Expired);
        }
        let http = Outbound::new(sentinel_probes::names::ExactNames).map_err(|e| internal(&e))?;
        let form = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("client_id", &c.client)
            .append_pair("client_secret", c.secret.expose_secret())
            .append_pair("grant_type", "authorization_code")
            .append_pair("code", code)
            .append_pair("redirect_uri", &c.back)
            .append_pair("code_verifier", &waiting.verifier)
            .append_pair("scope", "openid profile email")
            .finish();
        let answer = http
            .call(Call {
                system: SYSTEM,
                method: Method::POST,
                url: self.endpoint(&c, "oauth2/v2.0/token")?,
                headers: HeaderMap::new(),
                body: Some(("application/x-www-form-urlencoded", form.into_bytes())),
                secrets: vec![c.secret.expose_secret(), code, &waiting.verifier],
            })
            .await
            .map_err(failed)?;
        let id_token = json(&answer)?
            .get("id_token")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| MicrosoftError::Refused("Microsoft sent no ID token.".to_owned()))?;
        // Fetched each time: sign-ins are rare, and the keys change.
        let keys = http
            .call(Call {
                system: SYSTEM,
                method: Method::GET,
                url: self.endpoint(&c, "discovery/v2.0/keys")?,
                headers: HeaderMap::new(),
                body: None,
                secrets: Vec::new(),
            })
            .await
            .map_err(failed)?;
        let claims = token::verify(&id_token, &json(&keys)?).map_err(MicrosoftError::Refused)?;
        person(
            claims,
            &c,
            &waiting.nonce,
            &format!("{AUTHORITY}/{}/v2.0", c.tenant),
            now(),
        )
        .map_err(MicrosoftError::Refused)
    }
}

/// A trip whose browser came back with the right state.
pub struct Returning(Waiting);

impl Returning {
    /// What it was for.
    pub fn purpose(&self) -> Purpose {
        self.0.purpose
    }
}

fn internal(e: &SendError) -> MicrosoftError {
    MicrosoftError::Internal(e.message.clone())
}

fn failed(e: SendError) -> MicrosoftError {
    match e.status {
        Some(s) if s < 500 => MicrosoftError::Refused(e.message),
        _ => MicrosoftError::Unreachable(e.message),
    }
}

fn json(a: &Answer) -> Result<Value, MicrosoftError> {
    serde_json::from_slice(&a.body)
        .map_err(|_| MicrosoftError::Refused("Microsoft sent something that is not JSON.".to_owned()))
}

/// Checks that the claims are for us, now, and from this organization.
fn person(claims: Claims, c: &Config, nonce: &str, issuer: &str, now: i64) -> Result<Person, String> {
    if claims.aud != c.client {
        return Err("The ID token is for another application.".to_owned());
    }
    if !claims.tid.eq_ignore_ascii_case(&c.tenant) || claims.iss != issuer {
        return Err("The ID token comes from another organization.".to_owned());
    }
    if claims.exp + SKEW_SECONDS < now || claims.nbf.is_some_and(|t| t - SKEW_SECONDS > now) {
        return Err(
            "The ID token is not valid now. Check that the clock of the Sentinel server is right.".to_owned(),
        );
    }
    if claims.nonce.as_deref() != Some(nonce) {
        return Err("The ID token belongs to another sign-in.".to_owned());
    }
    let username = claims
        .preferred_username
        .filter(|u| !u.is_empty())
        .unwrap_or_else(|| claims.oid.clone());
    let object_id = claims.oid.to_ascii_lowercase();
    Ok(Person {
        external_id: format!("{}/{object_id}", c.tenant),
        object_id,
        name: claims
            .name
            .unwrap_or_default()
            .chars()
            .filter(|ch| !ch.is_control())
            .take(128)
            .collect(),
        email: claims
            .email
            .or_else(|| Some(username.clone()))
            .filter(|e| crate::accounts::valid_email(e)),
        username,
        too_many_groups: claims.groups.is_none() && (claims.hasgroups || claims.claim_names.is_some()),
        groups: claims
            .groups
            .unwrap_or_default()
            .iter()
            .map(|g| g.to_ascii_lowercase())
            .collect(),
        second_step: claims.amr.iter().any(|m| m == "mfa" || m == "multipleauthn"),
        signed_in_ago: claims.auth_time.map(|t| (now - t).max(0)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const TENANT: &str = "11111111-2222-4333-8444-555555555555";

    fn claims() -> Claims {
        Claims {
            iss: "https://issuer".to_owned(),
            aud: "app".to_owned(),
            tid: TENANT.to_owned(),
            oid: "AAAAAAAA-2222-4333-8444-555555555555".to_owned(),
            exp: 1000,
            nbf: Some(900),
            nonce: Some("n".to_owned()),
            preferred_username: Some("alex@example.org".to_owned()),
            name: Some("Alex".to_owned()),
            ..Claims::default()
        }
    }

    fn check(claims: Claims, now: i64) -> Result<Person, String> {
        let c = Config {
            tenant: TENANT.to_owned(),
            client: "app".to_owned(),
            secret: String::new().into(),
            back: String::new(),
        };
        person(claims, &c, "n", "https://issuer", now)
    }

    #[test]
    fn claims_must_be_for_us_and_now() {
        let p = check(claims(), 950).expect("fine");
        assert_eq!(
            p.external_id,
            format!("{TENANT}/aaaaaaaa-2222-4333-8444-555555555555")
        );
        assert_eq!(p.email.as_deref(), Some("alex@example.org"));
        assert!(!p.second_step && !p.is_recent() && !p.too_many_groups);
        let bad: [fn(&mut Claims); 6] = [
            |c| c.aud = "other".to_owned(),
            |c| c.iss = "https://evil".to_owned(),
            |c| c.tid = "9188040d-6c67-4c5b-b112-36a304b66dad".to_owned(),
            |c| c.nonce = None,
            |c| c.nonce = Some("m".to_owned()),
            |c| c.exp = 800,
        ];
        for (i, change) in bad.iter().enumerate() {
            let mut c = claims();
            change(&mut c);
            assert!(check(c, 950).is_err(), "{i}");
        }
        assert!(check(claims(), 800).is_err(), "not valid yet");
    }

    #[test]
    fn what_microsoft_says_about_the_sign_in() {
        let mut c = claims();
        c.amr = vec!["pwd".to_owned(), "mfa".to_owned()];
        c.auth_time = Some(940);
        c.hasgroups = true;
        let p = check(c, 950).expect("fine");
        assert!(p.second_step && p.is_recent() && p.too_many_groups);
        let mut c = claims();
        c.amr = vec!["pwd".to_owned()];
        c.auth_time = Some(0);
        c.groups = Some(vec!["AB".to_owned()]);
        let p = check(c, 950).expect("fine");
        assert!(!p.second_step && !p.is_recent() && !p.too_many_groups);
        assert_eq!(p.groups, ["ab"]);
    }
}
