//! Pushover: push messages to phones and desktops. The address is the key of
//! a person or a group.

use secrecy::{ExposeSecret, SecretString};
use serde::Deserialize;

use crate::message::cut;
use crate::outbound::{Call, parse_url};
use crate::{Invalid, Kind, Message, Outbound, Receipt, SendError, Severity};

/// An emergency sounds again this often, in seconds...
const AGAIN: &str = "60";
/// ...for at most this long. Pushover stops after 50 times.
const FOR: &str = "3000";

fn service() -> String {
    "https://api.pushover.net".to_owned()
}

/// Settings of a Pushover channel.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    /// API token of an application made for Sentinel.
    pub token: SecretString,
    /// Disasters sound every minute until someone confirms them in the
    /// Pushover app, or the problem is acknowledged or over.
    #[serde(default)]
    pub emergency: bool,
    /// The service's address.
    #[serde(default = "service")]
    pub api_url: String,
}

fn is_key(text: &str) -> bool {
    text.len() == 30 && text.chars().all(|c| c.is_ascii_alphanumeric())
}

impl Settings {
    /// Checks the settings.
    pub fn check(&self) -> Result<(), Invalid> {
        if !is_key(self.token.expose_secret().trim()) {
            return Err(Invalid::new(
                "token",
                "Enter the application's token: 30 letters and digits.",
            ));
        }
        self.url("messages.json").map(drop)
    }

    fn url(&self, path: &str) -> Result<reqwest::Url, Invalid> {
        let base = self.api_url.trim().trim_end_matches('/');
        parse_url("api_url", &format!("{base}/1/{path}"), true)
    }
}

/// Checks a key.
pub fn check_address(to: &str) -> Result<(), Invalid> {
    if is_key(to) {
        Ok(())
    } else {
        Err(Invalid::new(
            "address",
            "Enter the user or group key from Pushover: 30 letters and digits.",
        ))
    }
}

/// Sends one message.
pub async fn send(out: &Outbound, settings: &Settings, to: &str, m: &Message) -> Result<Receipt, SendError> {
    let token = settings.token.expose_secret().trim();
    let priority = match (m.kind, m.severity) {
        (Kind::Recovery | Kind::Acknowledged | Kind::Update | Kind::Test, _) => "0",
        (_, Severity::Disaster) if settings.emergency => "2",
        (_, Severity::High | Severity::Disaster) => "1",
        (_, Severity::Average | Severity::Warning) => "0",
        (_, Severity::Info) => "-1",
    };
    let title = cut(&m.clean_subject(), 250);
    let text = m.clean_text();
    // It refuses an empty message.
    let text = if text.trim().is_empty() { &title } else { &text };
    // It shows one link apart from the text; the others go into it.
    let more: String = m
        .links
        .iter()
        .skip(1)
        .map(|l| format!("\n{}: {}", l.label, l.url))
        .filter(|l| l.len() <= 400)
        .take(1)
        .collect();
    let text = cut(text, 1000 - more.chars().count()) + &more;
    let mut fields = vec![
        ("token", token),
        ("user", to),
        ("title", &title),
        ("message", &text),
        ("priority", priority),
    ];
    if let Some(l) = m.links.first().filter(|l| l.url.len() <= 512) {
        fields.push(("url", &l.url));
        fields.push(("url_title", &l.label));
    }
    if priority == "2" {
        fields.push(("retry", AGAIN));
        fields.push(("expire", FOR));
        fields.extend(m.key.as_deref().map(|k| ("tags", k)));
    }
    let mut call = Call::form("Pushover", settings.url("messages.json")?, &fields);
    call.secrets.extend([token, to]);
    let sent = out.call(call).await?;

    let quiet = matches!(m.kind, Kind::Recovery | Kind::Acknowledged) && settings.emergency;
    if let Some(key) = m.key.as_deref().filter(|_| quiet) {
        let url = settings.url(&format!("receipts/cancel_by_tag/{key}.json"))?;
        let mut call = Call::form("Pushover", url, &[("token", token)]);
        call.secrets.push(token);
        // The message is out; sending it again would not be better. At
        // worst the phone sounds until the 50 minutes are over.
        let _ = out.call(call).await;
    }
    Ok(sent.into())
}
