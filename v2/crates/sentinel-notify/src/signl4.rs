//! SIGNL4: alarms on phones by push, text and call, with duty schedules of
//! its own. A problem is one alert there; acknowledging or ending it in
//! Sentinel does the same in SIGNL4.

use secrecy::{ExposeSecret, SecretString};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::message::cut;
use crate::outbound::{Call, parse_url};
use crate::{Invalid, Kind, Message, Outbound, Receipt, SendError};

fn service() -> String {
    "https://connect.signl4.com".to_owned()
}

/// Settings of a SIGNL4 channel.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    /// The team secret: the last part of the team's webhook address.
    pub secret: SecretString,
    /// The service's address.
    #[serde(default = "service")]
    pub api_url: String,
}

impl Settings {
    /// Checks the settings.
    pub fn check(&self) -> Result<(), Invalid> {
        self.url().map(drop)
    }

    fn url(&self) -> Result<reqwest::Url, Invalid> {
        let secret = self.secret.expose_secret().trim();
        let fine = !secret.is_empty()
            && secret
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'));
        if !fine {
            return Err(Invalid::new(
                "secret",
                "Enter the team secret: only the part after /webhook/.",
            ));
        }
        let base = self.api_url.trim().trim_end_matches('/');
        parse_url("api_url", &format!("{base}/webhook/{secret}"), true)
    }
}

/// Sends one message.
pub async fn send(out: &Outbound, settings: &Settings, message: &Message) -> Result<Receipt, SendError> {
    let mut call = Call::json("SIGNL4", settings.url()?, &body(message));
    call.secrets.push(settings.secret.expose_secret().trim());
    Ok(out.call(call).await?.into())
}

fn body(m: &Message) -> Value {
    let mut body = json!({
        "Title": cut(&m.clean_subject(), 250),
        "Message": cut(&m.clean_text(), 4000),
        "Severity": m.severity.as_str(),
        "X-S4-SourceSystem": "Sentinel",
    });
    if let Some(first) = m.links.first() {
        body["Link"] = json!(first.url);
    }
    if let Some(key) = &m.key {
        body["X-S4-ExternalID"] = json!(key);
        body["X-S4-Status"] = json!(match m.kind {
            Kind::Recovery => "Resolved",
            Kind::Acknowledged => "Acknowledged",
            Kind::Problem | Kind::Update | Kind::Test => "New",
        });
    }
    body
}
