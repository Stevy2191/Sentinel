//! Webex messaging, as a bot. The address is a person's email or the id of
//! a space the bot was added to.

use reqwest::header::{AUTHORIZATION, HeaderValue};
use secrecy::{ExposeSecret, SecretString};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::message::cut;
use crate::outbound::{Call, parse_url};
use crate::{Invalid, Message, Outbound, Receipt, SendError};

/// Webex's API, unless the settings say otherwise.
pub const API: &str = "https://webexapis.com/v1";
/// Most bytes Webex takes, for the plain text and for the Markdown.
const LIMIT: usize = 7439;

fn api() -> String {
    API.to_owned()
}

/// Settings of a Webex channel.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    /// The bot's access token.
    pub token: SecretString,
    /// Address of the API. Webex for Government has its own.
    #[serde(default = "api")]
    pub api_url: String,
}

impl Settings {
    /// Checks the settings.
    pub fn check(&self) -> Result<(), Invalid> {
        parse_url("api_url", &self.api_url, true)?;
        bearer("token", &self.token).map(drop)
    }
}

/// An `Authorization: Bearer` value.
pub(crate) fn bearer(field: &'static str, token: &SecretString) -> Result<HeaderValue, Invalid> {
    let token = token.expose_secret().trim();
    let mut value = HeaderValue::from_str(&format!("Bearer {token}"))
        .ok()
        .filter(|_| !token.is_empty() && !token.contains(char::is_whitespace))
        .ok_or_else(|| Invalid::new(field, "This is not an access token."))?;
    value.set_sensitive(true);
    Ok(value)
}

/// Checks an address: an email address or a space id.
pub fn check_address(to: &str) -> Result<(), Invalid> {
    let fine = match to.split_once('@') {
        Some((name, domain)) => !name.is_empty() && domain.contains('.') && !to.contains(char::is_whitespace),
        // Space ids are long base64 text.
        None => to.len() >= 20 && to.chars().all(|c| c.is_ascii_alphanumeric() || "-_=".contains(c)),
    };
    if fine {
        Ok(())
    } else {
        Err(Invalid::new(
            "address",
            "Enter a person's email address or the id of a Webex space.",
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
    let base = settings.api_url.trim().trim_end_matches('/');
    let url = parse_url("api_url", &format!("{base}/messages"), true)?;
    let mut call = Call::json("Webex", url, &body(to, message));
    call.headers
        .insert(AUTHORIZATION, bearer("token", &settings.token)?);
    call.secrets.push(settings.token.expose_secret());
    Ok(out.call(call).await?.into())
}

fn body(to: &str, m: &Message) -> Value {
    let subject = cut(&m.clean_subject(), 500);
    let text = m.clean_text();
    // Escapes make the Markdown longer than the text, so shorten the text
    // until both fit.
    let mut room = LIMIT;
    let (plain, markdown) = loop {
        let text = cut(&text, room);
        let plain = plain(&subject, &text, m);
        let markdown = markdown(&subject, &text, m);
        if plain.len().max(markdown.len()) <= LIMIT || room == 0 {
            break (plain, markdown);
        }
        room = room.saturating_sub(500);
    };
    let field = if to.contains('@') {
        "toPersonEmail"
    } else {
        "roomId"
    };
    json!({ field: to, "text": cut(&plain, LIMIT), "markdown": markdown })
}

fn plain(subject: &str, text: &str, m: &Message) -> String {
    let mut out = format!("{subject}\n{text}");
    for l in &m.links {
        out.push_str(&format!("\n{}: {}", l.label, l.url));
    }
    out
}

fn markdown(subject: &str, text: &str, m: &Message) -> String {
    let mut lines = vec![format!("**{}**", escape(subject))];
    lines.extend(text.lines().map(escape));
    if !m.links.is_empty() {
        let links: Vec<String> = m
            .links
            .iter()
            .map(|l| format!("[{}]({})", escape(&l.label), l.url.replace(')', "%29")))
            .collect();
        lines.push(links.join(" · "));
    }
    // Two spaces: a line break instead of one running paragraph.
    lines.join("  \n")
}

/// Plain text as Markdown: no links, no formatting, and above all no
/// mentions (`<@all>` would notify the whole space).
pub(crate) fn escape(line: &str) -> String {
    let mut out = String::with_capacity(line.len() + 8);
    let body = line.trim_start();
    // Headings, lists, quotes and rules only count at the start of a line.
    if body.starts_with(['#', '-', '+', '=']) {
        out.push('\\');
    }
    let digits = body.chars().take_while(char::is_ascii_digit).count();
    let list = digits > 0 && body[digits..].starts_with(['.', ')']);
    for (i, c) in body.chars().enumerate() {
        match c {
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '&' => out.push_str("&amp;"),
            '\\' | '`' | '*' | '_' | '[' | ']' | '~' | '|' => {
                out.push('\\');
                out.push(c);
            }
            '.' | ')' if list && i == digits => {
                out.push('\\');
                out.push(c);
            }
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Kind, Severity};

    #[test]
    fn markdown_from_devices_stays_text() {
        assert_eq!(
            escape("<@all> [x](http://e.org) *b* `c`"),
            r"&lt;@all&gt; \[x\](http://e.org) \*b\* \`c\`"
        );
        assert_eq!(escape("# Title"), r"\# Title");
        assert_eq!(escape("- item"), r"\- item");
        assert_eq!(escape("12. item"), r"12\. item");
        assert_eq!(escape("10.20.0.1 is down"), r"10\.20.0.1 is down");
        assert_eq!(escape("core-sw-01"), "core-sw-01");
    }

    #[test]
    fn addresses() {
        assert!(check_address("alex@example.org").is_ok());
        assert!(check_address("Y2lzY29zcGFyazovL3VzL1JPT00vMTIz").is_ok());
        assert!(check_address("alex").is_err());
        assert!(check_address("a b@example.org").is_err());
        assert!(check_address("").is_err());
    }

    #[test]
    fn long_text_fits_and_keeps_its_links() {
        let m = Message {
            kind: Kind::Problem,
            severity: Severity::High,
            subject: "s".to_owned(),
            text: "<é>".repeat(5000),
            links: vec![crate::Link {
                label: "Open".to_owned(),
                url: "https://sentinel.example.org/problems/1".to_owned(),
            }],
            key: None,
            values: Default::default(),
        };
        let b = body("alex@example.org", &m);
        for k in ["text", "markdown"] {
            let s = b[k].as_str().unwrap_or_default();
            assert!(s.len() <= LIMIT && s.len() > LIMIT / 4, "{k}: {}", s.len());
            assert!(s.contains("https://sentinel.example.org/problems/1"), "{k}");
        }
    }
}
