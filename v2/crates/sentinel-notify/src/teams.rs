//! Microsoft Teams, through a Workflows webhook ("When a Teams webhook
//! request is received"). The older Office 365 connectors are retired.
//!
//! The workflow answers 202 as soon as it has the message; if it then fails
//! to post it, only the workflow's own run history shows that.

use secrecy::{ExposeSecret, SecretString};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::message::cut;
use crate::outbound::{Call, parse_url};
use crate::{Invalid, Kind, Message, Outbound, Receipt, SendError, Severity};

/// Teams refuses messages over about 28 KB; this leaves room for the card
/// around the text and for JSON escapes.
const TEXT_LIMIT: usize = 10_000;
const SUBJECT_LIMIT: usize = 500;

/// Settings of a Teams channel. The address decides the team and channel
/// (or chat) the message lands in.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    /// Workflow address. It holds its own signature, so it is a secret.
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
    Ok(out
        .call(Call::json("Microsoft Teams", url, &body(message)))
        .await?
        .into())
}

/// An Adaptive Card. The text goes in text runs, which show it as it is; a
/// `TextBlock` would read it as Markdown.
fn body(m: &Message) -> Value {
    let color = match (m.kind, m.severity) {
        (Kind::Recovery, _) => "Good",
        (Kind::Acknowledged | Kind::Update | Kind::Test, _) => "Accent",
        (_, Severity::High | Severity::Disaster) => "Attention",
        (_, Severity::Average | Severity::Warning) => "Warning",
        (_, Severity::Info) => "Default",
    };
    let subject = cut(&m.clean_subject(), SUBJECT_LIMIT);
    let mut blocks = vec![json!({
        "type": "RichTextBlock",
        "inlines": [{
            "type": "TextRun", "text": subject,
            "weight": "Bolder", "size": "Medium", "color": color,
        }],
    })];
    let text = cut(&m.clean_text(), TEXT_LIMIT);
    blocks.extend(text.lines().map(|line| {
        json!({
            "type": "RichTextBlock",
            "spacing": if line.trim().is_empty() { "Medium" } else { "Small" },
            // Teams drops a card with an empty run.
            "inlines": [{ "type": "TextRun", "text": if line.is_empty() { " " } else { line } }],
        })
    }));
    let actions: Vec<Value> = m
        .links
        .iter()
        .map(|l| json!({ "type": "Action.OpenUrl", "title": l.label, "url": l.url }))
        .collect();
    json!({
        "type": "message",
        "summary": subject,
        "attachments": [{
            "contentType": "application/vnd.microsoft.card.adaptive",
            "contentUrl": null,
            "content": {
                "$schema": "http://adaptivecards.io/schemas/adaptive-card.json",
                "type": "AdaptiveCard",
                "version": "1.2",
                "msteams": { "width": "Full" },
                "fallbackText": subject,
                "body": blocks,
                "actions": actions,
            },
        }],
    })
}
