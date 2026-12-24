//! ntfy: push messages to phones, through ntfy.sh or your own server. The
//! address is the topic.

use reqwest::header::{AUTHORIZATION, HeaderValue};
use secrecy::{ExposeSecret, SecretString};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::message::cut;
use crate::outbound::{Call, parse_url};
use crate::webex::bearer;
use crate::{Invalid, Kind, Message, Outbound, Receipt, SendError, Severity};

/// Longer messages arrive as a text file.
const TEXT_LIMIT: usize = 4000;
/// ntfy shows at most three buttons.
const BUTTONS: usize = 3;

fn public_server() -> String {
    "https://ntfy.sh".to_owned()
}

/// Settings of an ntfy channel.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    /// The ntfy server.
    #[serde(default = "public_server")]
    pub url: String,
    /// Access token, for servers or topics that need one.
    #[serde(default)]
    pub token: Option<SecretString>,
}

impl Settings {
    /// Checks the settings.
    pub fn check(&self) -> Result<(), Invalid> {
        let url = parse_url("url", &self.url, self.token.is_some())?;
        if url.path() != "/" || url.query().is_some() {
            return Err(Invalid::new(
                "url",
                "Enter only the server's address; the topic goes with each person.",
            ));
        }
        self.auth().map(drop)
    }

    fn auth(&self) -> Result<Option<HeaderValue>, Invalid> {
        self.token.as_ref().map(|t| bearer("token", t)).transpose()
    }
}

/// Checks a topic.
pub fn check_address(to: &str) -> Result<(), Invalid> {
    let fine = (1..=64).contains(&to.len())
        && to
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'));
    if fine {
        Ok(())
    } else {
        Err(Invalid::new(
            "address",
            "A topic has up to 64 letters, digits, dashes and underscores.",
        ))
    }
}

/// Sends one message.
pub async fn send(
    out: &Outbound,
    settings: &Settings,
    to: &str,
    message: &Message,
) -> Result<Receipt, SendError> {
    let url = parse_url("url", &settings.url, settings.token.is_some())?;
    let mut call = Call::json("ntfy", url, &body(to, message));
    if let Some(auth) = settings.auth()? {
        call.headers.insert(AUTHORIZATION, auth);
    }
    // On a public server, knowing the topic is enough to read it.
    call.secrets.push(to);
    call.secrets
        .extend(settings.token.as_ref().map(ExposeSecret::expose_secret));
    Ok(out.call(call).await?.into())
}

fn body(topic: &str, m: &Message) -> Value {
    let (priority, tag) = match (m.kind, m.severity) {
        (Kind::Recovery, _) => (3, "white_check_mark"),
        (Kind::Acknowledged | Kind::Update | Kind::Test, _) => (3, "information_source"),
        (_, Severity::Disaster) => (5, "rotating_light"),
        (_, Severity::High) => (4, "rotating_light"),
        (_, Severity::Average | Severity::Warning) => (3, "warning"),
        (_, Severity::Info) => (2, "information_source"),
    };
    let actions: Vec<Value> = m
        .links
        .iter()
        .take(BUTTONS)
        .map(|l| json!({ "action": "view", "label": l.label, "url": l.url }))
        .collect();
    let mut body = json!({
        "topic": topic,
        "title": cut(&m.clean_subject(), 250),
        "message": cut(&m.clean_text(), TEXT_LIMIT),
        "priority": priority,
        "tags": [tag],
        "actions": actions,
    });
    if let Some(first) = m.links.first() {
        body["click"] = json!(first.url);
    }
    body
}
