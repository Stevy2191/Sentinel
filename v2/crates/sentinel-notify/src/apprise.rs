//! Apprise: passes a message on to one or more of over 100 services. It
//! needs an Apprise API server that you run; which services it uses is set
//! there, under a configuration key.

use reqwest::header::AUTHORIZATION;
use secrecy::{ExposeSecret, SecretString};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::message::cut;
use crate::outbound::{Call, basic, parse_url};
use crate::{Invalid, Kind, Message, Outbound, Receipt, SendError, Severity};

/// Settings of an Apprise channel.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    /// The Apprise API server, such as `https://apprise.example.org`.
    pub url: String,
    /// The configuration key. Who knows it can send, so it is a secret.
    pub key: SecretString,
    /// Only to the services with this tag there; `all` for every one.
    #[serde(default)]
    pub tag: Option<String>,
    /// User name, if the server asks for one.
    #[serde(default)]
    pub user: Option<String>,
    /// Password.
    #[serde(default)]
    pub password: Option<SecretString>,
}

impl Settings {
    /// Checks the settings.
    pub fn check(&self) -> Result<(), Invalid> {
        if self.tag.as_ref().is_some_and(|t| t.len() > 200) {
            return Err(Invalid::new("tag", "Keep the tag under 200 characters."));
        }
        if self.user.is_some() != self.password.is_some() {
            return Err(Invalid::new("password", "Enter both a user name and a password."));
        }
        self.url().map(drop)
    }

    fn url(&self) -> Result<reqwest::Url, Invalid> {
        let key = self.key.expose_secret().trim();
        let fine = (1..=128).contains(&key.len())
            && key
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'));
        if !fine {
            return Err(Invalid::new(
                "key",
                "A key has up to 128 letters, digits, dashes and underscores.",
            ));
        }
        let base = self.url.trim().trim_end_matches('/');
        parse_url("url", &format!("{base}/notify/{key}"), true)
    }
}

/// Sends one message.
pub async fn send(out: &Outbound, settings: &Settings, message: &Message) -> Result<Receipt, SendError> {
    let mut call = Call::json("Apprise", settings.url()?, &body(settings, message));
    if let (Some(user), Some(password)) = (&settings.user, &settings.password) {
        call.headers
            .insert(AUTHORIZATION, basic(user, password.expose_secret())?);
        call.secrets.push(password.expose_secret());
    }
    call.secrets.push(settings.key.expose_secret().trim());
    out.call(call).await.map(Receipt::from).map_err(|mut e| {
        if e.status == Some(424) {
            // Some of its services may have got it, so not again.
            e.message = "Apprise could not reach all of its services, or none has this tag.".to_owned();
            e.maybe_done = true;
        }
        e
    })
}

fn body(settings: &Settings, m: &Message) -> Value {
    let mut body = json!({
        "title": cut(&m.clean_subject(), 250),
        "body": cut(&m.text_with_links(), 10_000),
        "format": "text",
        "type": match (m.kind, m.severity) {
            (Kind::Recovery, _) => "success",
            (Kind::Acknowledged | Kind::Update | Kind::Test, _) => "info",
            (_, Severity::High | Severity::Disaster) => "failure",
            (_, Severity::Average | Severity::Warning) => "warning",
            (_, Severity::Info) => "info",
        },
    });
    if let Some(tag) = settings.tag.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
        body["tag"] = json!(tag);
    }
    body
}
