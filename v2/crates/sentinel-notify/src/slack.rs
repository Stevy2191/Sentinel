//! Slack, through an incoming webhook. The address decides the workspace and
//! the channel.

use secrecy::{ExposeSecret, SecretString};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::message::{color, cut};
use crate::outbound::{Call, parse_url};
use crate::{Invalid, Message, Outbound, Receipt, SendError};

/// Slack allows 3,000 characters in a section.
const TEXT_LIMIT: usize = 2900;

/// Settings of a Slack channel.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    /// The webhook's address. Anyone who has it can post, so it is a secret.
    pub url: SecretString,
}

impl Settings {
    /// Checks the settings.
    pub fn check(&self) -> Result<(), Invalid> {
        parse_url("url", self.url.expose_secret(), true).map(drop)
    }
}

/// Sends one message.
pub async fn send(out: &Outbound, settings: &Settings, message: &Message) -> Result<Receipt, SendError> {
    let url = parse_url("url", settings.url.expose_secret(), true)?;
    Ok(out.call(Call::json("Slack", url, &body(message))).await?.into())
}

/// `<!channel>` would notify everyone and `<https://...|text>` is a link;
/// neither works without the angle brackets.
fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn body(m: &Message) -> Value {
    let subject = cut(&m.clean_subject(), 500);
    let text = cut(&m.clean_text(), TEXT_LIMIT);
    let mut blocks = Vec::new();
    if !text.trim().is_empty() {
        blocks.push(json!({
            "type": "section",
            "text": { "type": "plain_text", "text": text, "emoji": false },
        }));
    }
    if !m.links.is_empty() {
        // Buttons would need an app that answers when they are pressed.
        let links: Vec<String> = m
            .links
            .iter()
            .map(|l| format!("<{}|{}>", escape(&l.url).replace('|', "%7C"), escape(&l.label)))
            .collect();
        blocks.push(json!({
            "type": "context",
            "elements": [{ "type": "mrkdwn", "text": links.join("  |  ") }],
        }));
    }
    json!({
        "text": escape(&subject),
        // The subject comes from devices: no bold, no code.
        "mrkdwn": false,
        "unfurl_links": false,
        "unfurl_media": false,
        "attachments": [{ "color": format!("#{:06x}", color(m)), "blocks": blocks }],
    })
}
