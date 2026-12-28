//! Discord, through a channel's webhook.

use secrecy::{ExposeSecret, SecretString};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::message::{color, cut};
use crate::outbound::{Call, parse_url};
use crate::webex::escape;
use crate::{Invalid, Message, Outbound, Receipt, SendError};

/// An embed holds 4,096 characters, of which escapes and links need some.
const LIMIT: usize = 4000;

/// Settings of a Discord channel.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    /// The webhook's address, with `?thread_id=...` for a thread. Anyone who
    /// has it can post, so it is a secret.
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
    let mut url = parse_url("url", settings.url.expose_secret(), true)?;
    // Without it, Discord says nothing when it does not keep the message.
    url.query_pairs_mut().append_pair("wait", "true");
    let done = out.call(Call::json("Discord", url, &body(message))).await?;
    // The answer is the message again.
    Ok(Receipt {
        status: done.status,
        answer: String::new(),
    })
}

fn body(m: &Message) -> Value {
    let text = m.clean_text();
    let links: Vec<String> = m
        .links
        .iter()
        .map(|l| format!("[{}]({})", escape(&l.label), l.url.replace(')', "%29")))
        .collect();
    let links = links.join(" · ");
    let mut room = LIMIT;
    let description = loop {
        let shown: Vec<String> = cut(&text, room).lines().map(plain).collect();
        let all = format!("{}\n\n{links}", shown.join("\n"));
        if all.len() <= LIMIT || room == 0 {
            break all;
        }
        room = room.saturating_sub(500);
    };
    json!({
        "embeds": [{
            "title": cut(&plain(&cut(&m.clean_subject(), 200)), 250),
            "description": cut(description.trim(), LIMIT),
            "color": color(m),
        }],
        // No text from a device may notify anyone.
        "allowed_mentions": { "parse": [] },
    })
}

/// Plain text in Discord's Markdown, which shows `&lt;` as it is.
fn plain(line: &str) -> String {
    escape(line)
        .replace("&lt;", "\\<")
        .replace("&gt;", "\\>")
        .replace("&amp;", "&")
}
