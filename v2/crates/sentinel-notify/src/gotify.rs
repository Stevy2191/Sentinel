//! Gotify: push messages through your own server. The token belongs to one
//! application there, which decides who gets them.

use reqwest::header::{HeaderName, HeaderValue};
use secrecy::{ExposeSecret, SecretString};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::message::cut;
use crate::outbound::{Call, parse_url};
use crate::{Invalid, Kind, Message, Outbound, Receipt, SendError, Severity};

/// Settings of a Gotify channel.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    /// The server, such as `https://gotify.example.org`.
    pub url: String,
    /// Token of the application.
    pub token: SecretString,
}

impl Settings {
    /// Checks the settings.
    pub fn check(&self) -> Result<(), Invalid> {
        self.url()?;
        self.auth().map(drop)
    }

    fn url(&self) -> Result<reqwest::Url, Invalid> {
        let base = self.url.trim().trim_end_matches('/');
        parse_url("url", &format!("{base}/message"), true)
    }

    fn auth(&self) -> Result<HeaderValue, Invalid> {
        let token = self.token.expose_secret().trim();
        let mut value = HeaderValue::from_str(token)
            .ok()
            .filter(|_| !token.is_empty())
            .ok_or_else(|| Invalid::new("token", "Enter the token of a Gotify application."))?;
        value.set_sensitive(true);
        Ok(value)
    }
}

/// Sends one message.
pub async fn send(out: &Outbound, settings: &Settings, message: &Message) -> Result<Receipt, SendError> {
    let mut call = Call::json("Gotify", settings.url()?, &body(message));
    call.headers
        .insert(HeaderName::from_static("x-gotify-key"), settings.auth()?);
    call.secrets.push(settings.token.expose_secret().trim());
    let done = out.call(call).await?;
    // The answer is the message again.
    Ok(Receipt {
        status: done.status,
        answer: String::new(),
    })
}

fn body(m: &Message) -> Value {
    // From 4 on the Android app makes a sound, from 8 on it pops up.
    let priority = match (m.kind, m.severity) {
        (Kind::Recovery | Kind::Acknowledged | Kind::Update | Kind::Test, _) => 4,
        (_, Severity::Disaster) => 10,
        (_, Severity::High) => 8,
        (_, Severity::Average | Severity::Warning) => 5,
        (_, Severity::Info) => 2,
    };
    let mut extras = json!({ "client::display": { "contentType": "text/plain" } });
    if let Some(first) = m.links.first() {
        extras["client::notification"] = json!({ "click": { "url": first.url } });
    }
    json!({
        "title": cut(&m.clean_subject(), 250),
        "message": cut(&m.text_with_links(), 4000),
        "priority": priority,
        "extras": extras,
    })
}
