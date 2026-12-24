//! Text messages through an email gateway: a mobile carrier or a paid
//! service turns an email to `5551234567@sms.example.org` into a text.
//!
//! Several US carriers have closed or are closing their free gateways, so
//! this is for services that offer one; [`crate::texting`] sends through a
//! provider instead. Nothing is sent here: [`email`]
//! gives the email, and the caller sends it with its own mail settings.

use serde::Deserialize;

use crate::message::{clean, cut};
use crate::{Invalid, Message};

/// One text message.
const LIMIT: usize = 160;

/// Settings of an SMS channel.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    /// The gateway for addresses that are only a phone number, such as
    /// `sms.example.org`.
    #[serde(default)]
    pub gateway: Option<String>,
}

/// A text message as an email. It has no subject, since gateways put the
/// subject in the text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GatewayEmail {
    /// Address at the gateway.
    pub to: String,
    /// Text of the message.
    pub text: String,
}

impl Settings {
    /// Checks the settings.
    pub fn check(&self) -> Result<(), Invalid> {
        match &self.gateway {
            Some(g) if !is_domain(g) => Err(Invalid::new(
                "gateway",
                "Enter the part after the @, such as sms.example.org.",
            )),
            _ => Ok(()),
        }
    }

    /// The email address for a phone number or a full gateway address.
    pub fn address(&self, to: &str) -> Result<String, Invalid> {
        let to = to.trim();
        if let Some((name, domain)) = to.split_once('@') {
            let fine = !name.is_empty()
                && name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || ".-_+".contains(c));
            return if fine && is_domain(domain) {
                Ok(to.to_owned())
            } else {
                Err(Invalid::new("address", "This is not an address at a gateway."))
            };
        }
        let digits: String = to.chars().filter(char::is_ascii_digit).collect();
        let only_number = to.chars().all(|c| c.is_ascii_digit() || " ()-.+".contains(c));
        if !only_number || !(7..=15).contains(&digits.len()) {
            return Err(Invalid::new("address", "This is not a phone number."));
        }
        match &self.gateway {
            Some(g) => Ok(format!("{digits}@{g}")),
            None => Err(Invalid::new(
                "address",
                "Set the gateway first, or enter the full address, such as 5551234567@sms.example.org.",
            )),
        }
    }
}

fn is_domain(text: &str) -> bool {
    text.contains('.')
        && text.split('.').all(|part| {
            !part.is_empty()
                && !part.starts_with('-')
                && !part.ends_with('-')
                && part.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        })
}

/// The email to send.
pub fn email(settings: &Settings, to: &str, m: &Message) -> Result<GatewayEmail, Invalid> {
    settings.check()?;
    Ok(GatewayEmail {
        to: settings.address(to)?,
        text: text(m),
    })
}

/// The message as one text message. The first link is kept whole when it
/// fits next to the subject; the text fills what is left.
pub(crate) fn text(m: &Message) -> String {
    let link = m.links.first().map(|l| clean(&l.url)).unwrap_or_default();
    let subject = m.clean_subject();
    let link = if !link.is_empty() && link.len() <= LIMIT / 2 {
        format!("\n{link}")
    } else {
        String::new()
    };
    let words = m.clean_text().split_whitespace().collect::<Vec<_>>().join(" ");
    let body = if words.is_empty() {
        subject
    } else {
        format!("{subject}\n{words}")
    };
    format!("{}{link}", cut_ascii(&body, LIMIT - link.len()))
}

/// Like [`cut`], but with "..": one "…" makes the phone network switch to
/// an alphabet that fits only 70 characters.
fn cut_ascii(text: &str, max: usize) -> String {
    let short = cut(text, max);
    if short.len() == text.len() {
        return short;
    }
    short.replace('…', "..")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Kind, Link, Severity};

    fn message(text: &str) -> Message {
        Message {
            kind: Kind::Problem,
            severity: Severity::High,
            subject: "High: core-sw-01 is down".to_owned(),
            text: text.to_owned(),
            links: vec![Link {
                label: "Open".to_owned(),
                url: "https://sentinel.example.org/problems/1".to_owned(),
            }],
            key: None,
            values: Default::default(),
        }
    }

    #[test]
    fn addresses() -> Result<(), Invalid> {
        let none = Settings::default();
        let some = Settings {
            gateway: Some("sms.example.org".to_owned()),
        };
        assert_eq!(some.address("(555) 123-4567")?, "5551234567@sms.example.org");
        assert_eq!(
            some.address("5551234567@txt.example.net")?,
            "5551234567@txt.example.net"
        );
        assert!(none.address("555 123 4567").is_err());
        assert!(none.address("5551234567@txt.example.net").is_ok());
        assert!(some.address("call me").is_err());
        assert!(some.address("123").is_err());
        assert!(some.address("a@b.example.org, c@example.org").is_err());
        assert!(
            some.address("5551234567@txt.example.net\r\nBcc: x@example.org")
                .is_err()
        );
        let bad = Settings {
            gateway: Some("@sms.example.org".to_owned()),
        };
        assert!(bad.check().is_err());
        Ok(())
    }

    #[test]
    fn one_text_message() -> Result<(), Invalid> {
        let s = Settings::default();
        let to = "5551234567@txt.example.net";
        assert_eq!(
            email(&s, to, &message("Since 14:02\nSite: HQ"))?.text,
            "High: core-sw-01 is down\nSince 14:02 Site: HQ\nhttps://sentinel.example.org/problems/1"
        );
        let long = email(&s, to, &message(&"word ".repeat(100)))?.text;
        assert!(long.len() <= LIMIT && long.is_ascii(), "{long}");
        assert!(
            long.ends_with("..\nhttps://sentinel.example.org/problems/1"),
            "{long}"
        );
        Ok(())
    }
}
