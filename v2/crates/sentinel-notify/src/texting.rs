//! Text messages through a provider that you have an account with: Twilio,
//! Telnyx or Plivo. The address is a phone number.
//!
//! Every message is one text of at most 160 characters. A provider says
//! only that it took the message; what the phone network does with it later
//! is in the provider's own log.

use reqwest::header::AUTHORIZATION;
use secrecy::{ExposeSecret, SecretString};
use serde::Deserialize;
use serde_json::json;

use crate::outbound::{Call, basic, parse_url};
use crate::webex::bearer;
use crate::{Invalid, Message, Outbound, Receipt, SendError, sms};

fn twilio() -> String {
    "https://api.twilio.com".to_owned()
}
fn telnyx() -> String {
    "https://api.telnyx.com".to_owned()
}
fn plivo() -> String {
    "https://api.plivo.com".to_owned()
}

/// Settings of a Twilio channel.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Twilio {
    /// Account SID (`AC...`).
    pub account: String,
    /// SID of an API key (`SK...`), so that the account's own token stays
    /// out of Sentinel. Without one, `secret` is the account's token.
    #[serde(default)]
    pub api_key: Option<String>,
    /// Secret of the API key, or the account's token.
    pub secret: SecretString,
    /// Number to send from, or the SID of a messaging service (`MG...`).
    pub from: String,
    /// The service's address.
    #[serde(default = "twilio")]
    pub api_url: String,
}

/// Settings of a Telnyx channel.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Telnyx {
    /// API key.
    pub token: SecretString,
    /// Number to send from.
    pub from: String,
    /// The service's address.
    #[serde(default = "telnyx")]
    pub api_url: String,
}

/// Settings of a Plivo channel.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plivo {
    /// Auth ID.
    pub account: String,
    /// Auth token.
    pub secret: SecretString,
    /// Number to send from.
    pub from: String,
    /// The service's address.
    #[serde(default = "plivo")]
    pub api_url: String,
}

/// A phone number with its country: `+15551234567`. Ten digits without a
/// country are a number in the US or Canada.
pub fn number(field: &'static str, text: &str) -> Result<String, Invalid> {
    let text = text.trim();
    let digits: String = text.chars().filter(char::is_ascii_digit).collect();
    let tidy = text
        .strip_prefix('+')
        .unwrap_or(text)
        .chars()
        .all(|c| c.is_ascii_digit() || " ()-.".contains(c));
    let number = match (text.starts_with('+'), digits.len()) {
        (true, 8..=15) if !digits.starts_with('0') => Some(digits),
        (false, 10) if digits.starts_with(|c| ('2'..='9').contains(&c)) => Some(format!("1{digits}")),
        (false, 11) if digits.starts_with('1') => Some(digits),
        _ => None,
    };
    number.filter(|_| tidy).map(|n| format!("+{n}")).ok_or_else(|| {
        Invalid::new(
            field,
            "Enter a phone number, such as 555-123-4567, or with its country: +44 20 7946 0000.",
        )
    })
}

fn is_id(text: &str) -> bool {
    (8..=64).contains(&text.len()) && text.chars().all(|c| c.is_ascii_alphanumeric())
}

fn has(secret: &SecretString, field: &'static str) -> Result<(), Invalid> {
    if secret.expose_secret().trim().is_empty() {
        return Err(Invalid::new(field, "This is needed."));
    }
    Ok(())
}

impl Twilio {
    /// Checks the settings.
    pub fn check(&self) -> Result<(), Invalid> {
        let id = |text: &str, start: &str| is_id(text.trim()) && text.trim().starts_with(start);
        if !id(&self.account, "AC") {
            return Err(Invalid::new(
                "account",
                "Enter the Account SID; it starts with AC.",
            ));
        }
        if self.api_key.as_deref().is_some_and(|k| !id(k, "SK")) {
            return Err(Invalid::new(
                "api_key",
                "Enter the SID of the API key; it starts with SK.",
            ));
        }
        if !id(&self.from, "MG") {
            number("from", &self.from)?;
        }
        has(&self.secret, "secret")?;
        self.url().map(drop)
    }

    fn url(&self) -> Result<reqwest::Url, Invalid> {
        let (base, account) = (self.api_url.trim().trim_end_matches('/'), self.account.trim());
        parse_url(
            "api_url",
            &format!("{base}/2010-04-01/Accounts/{account}/Messages.json"),
            true,
        )
    }

    pub(crate) async fn send(&self, out: &Outbound, to: &str, m: &Message) -> Result<Receipt, SendError> {
        let to = number("address", to)?;
        let text = sms::text(m);
        let from = self.from.trim();
        let service = from.starts_with("MG");
        let from = if service {
            from.to_owned()
        } else {
            number("from", from)?
        };
        let fields = [
            ("To", to.as_str()),
            (if service { "MessagingServiceSid" } else { "From" }, &from),
            ("Body", &text),
        ];
        let secret = self.secret.expose_secret().trim();
        let user = self.api_key.as_deref().unwrap_or(&self.account).trim();
        let mut call = Call::form("Twilio", self.url()?, &fields);
        call.headers.insert(AUTHORIZATION, basic(user, secret)?);
        call.secrets.push(secret);
        accepted(out, call).await
    }
}

impl Telnyx {
    /// Checks the settings.
    pub fn check(&self) -> Result<(), Invalid> {
        number("from", &self.from)?;
        bearer("token", &self.token)?;
        self.url().map(drop)
    }

    fn url(&self) -> Result<reqwest::Url, Invalid> {
        let base = self.api_url.trim().trim_end_matches('/');
        parse_url("api_url", &format!("{base}/v2/messages"), true)
    }

    pub(crate) async fn send(&self, out: &Outbound, to: &str, m: &Message) -> Result<Receipt, SendError> {
        let body = json!({
            "from": number("from", &self.from)?,
            "to": number("address", to)?,
            "text": sms::text(m),
            "type": "SMS",
        });
        let mut call = Call::json("Telnyx", self.url()?, &body);
        call.headers.insert(AUTHORIZATION, bearer("token", &self.token)?);
        call.secrets.push(self.token.expose_secret());
        accepted(out, call).await
    }
}

impl Plivo {
    /// Checks the settings.
    pub fn check(&self) -> Result<(), Invalid> {
        if !is_id(self.account.trim()) {
            return Err(Invalid::new("account", "Enter the Auth ID."));
        }
        number("from", &self.from)?;
        has(&self.secret, "secret")?;
        self.url().map(drop)
    }

    fn url(&self) -> Result<reqwest::Url, Invalid> {
        let (base, account) = (self.api_url.trim().trim_end_matches('/'), self.account.trim());
        parse_url("api_url", &format!("{base}/v1/Account/{account}/Message/"), true)
    }

    pub(crate) async fn send(&self, out: &Outbound, to: &str, m: &Message) -> Result<Receipt, SendError> {
        let body = json!({
            "src": number("from", &self.from)?,
            "dst": number("address", to)?,
            "text": sms::text(m),
        });
        let secret = self.secret.expose_secret().trim();
        let mut call = Call::json("Plivo", self.url()?, &body);
        call.headers
            .insert(AUTHORIZATION, basic(self.account.trim(), secret)?);
        call.secrets.push(secret);
        accepted(out, call).await
    }
}

/// The answers are long and repeat the message; what matters of them is the
/// id to look for in the provider's log.
async fn accepted(out: &Outbound, call: Call<'_>) -> Result<Receipt, SendError> {
    let done = out.call(call).await?;
    let v: serde_json::Value = serde_json::from_slice(&done.body).unwrap_or_default();
    let id = ["/sid", "/data/id", "/message_uuid/0"]
        .iter()
        .find_map(|p| v.pointer(p)?.as_str())
        .map(|id| format!("Message {}", crate::message::cut(&crate::message::clean(id), 100)));
    Ok(Receipt {
        status: done.status,
        answer: id.unwrap_or_default(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers() {
        let ok = |t: &str| number("address", t).ok();
        for us in ["(555) 123-4567", "+1 555 123 4567", "1.555.123.4567"] {
            assert_eq!(ok(us).as_deref(), Some("+15551234567"), "{us}");
        }
        assert_eq!(ok("+44 20 7946 0000").as_deref(), Some("+442079460000"));
        for bad in [
            "",
            "call me",
            "123",
            "0555 123 456",
            "442079460000",
            "555-123-4567 x12",
            "+1555123+4567",
        ] {
            assert_eq!(ok(bad), None, "{bad}");
        }
    }
}
