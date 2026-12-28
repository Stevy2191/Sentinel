//! PagerDuty, through the Events API v2. A problem is one incident there;
//! acknowledging or ending it in Sentinel does the same in PagerDuty.

use secrecy::{ExposeSecret, SecretString};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::message::cut;
use crate::outbound::{Call, parse_url};
use crate::{Invalid, Kind, Message, Outbound, Receipt, SendError, Severity};

fn service() -> String {
    "https://events.pagerduty.com".to_owned()
}

/// Settings of a PagerDuty channel.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    /// Integration key of a service ("Events API v2").
    pub key: SecretString,
    /// The service's address; `https://events.eu.pagerduty.com` for accounts
    /// in the EU.
    #[serde(default = "service")]
    pub api_url: String,
}

impl Settings {
    /// Checks the settings.
    pub fn check(&self) -> Result<(), Invalid> {
        let key = self.key.expose_secret().trim();
        if key.len() != 32 || !key.chars().all(|c| c.is_ascii_alphanumeric()) {
            return Err(Invalid::new(
                "key",
                "Enter the integration key: 32 letters and digits.",
            ));
        }
        self.url().map(drop)
    }

    fn url(&self) -> Result<reqwest::Url, Invalid> {
        let base = self.api_url.trim().trim_end_matches('/');
        parse_url("api_url", &format!("{base}/v2/enqueue"), true)
    }
}

/// Sends one message.
pub async fn send(out: &Outbound, settings: &Settings, message: &Message) -> Result<Receipt, SendError> {
    let key = settings.key.expose_secret().trim();
    let mut call = Call::json("PagerDuty", settings.url()?, &body(key, message));
    call.secrets.push(key);
    Ok(out.call(call).await?.into())
}

fn body(routing_key: &str, m: &Message) -> Value {
    let action = match (m.kind, &m.key) {
        (Kind::Recovery, Some(_)) => "resolve",
        (Kind::Acknowledged, Some(_)) => "acknowledge",
        _ => "trigger",
    };
    let mut body = json!({
        "routing_key": routing_key,
        "event_action": action,
        "client": "Sentinel",
        "payload": {
            "summary": cut(&m.clean_subject(), 1000),
            "source": m.values.get("HOST.NAME").filter(|h| !h.is_empty()).map_or("Sentinel", String::as_str),
            "severity": match m.severity {
                Severity::Disaster => "critical",
                Severity::High => "error",
                Severity::Average | Severity::Warning => "warning",
                Severity::Info => "info",
            },
            "custom_details": { "message": cut(&m.clean_text(), 10_000) },
        },
        "links": m.links.iter().map(|l| json!({ "href": l.url, "text": l.label })).collect::<Vec<_>>(),
    });
    if let Some(key) = &m.key {
        body["dedup_key"] = json!(key);
    }
    if let Some(first) = m.links.first() {
        body["client_url"] = json!(first.url);
    }
    body
}
