//! Requests to other systems, with the limits every channel shares:
//!
//! - Redirects are never followed. A followed redirect can carry a token to
//!   another host, and turns a POST into a GET that looks like success.
//! - 10 seconds from start to finish, at most 64 KiB of the answer read
//!   (more for systems that answer with long lists).
//! - Tokens only go over https (or to this same machine).
//! - Secrets, and the address itself (for Teams it *is* the secret), are
//!   taken out of answers and errors, since both end up in the delivery log.

use std::time::Duration;

use base64::Engine;
use reqwest::dns::Resolve;
use reqwest::header::{CONTENT_TYPE, HeaderMap, HeaderValue, LOCATION, RETRY_AFTER};
use reqwest::{Client, Method, Url, redirect};
use serde_json::Value;

use crate::Invalid;
use crate::message::{clean, cut};

/// Whole request, connect to last byte.
pub const TIMEOUT: Duration = Duration::from_secs(10);
/// Most bytes of an answer read.
pub const BODY_LIMIT: usize = 64 * 1024;
/// Most bytes of an answer kept for the delivery log.
pub const LOG_LIMIT: usize = 2000;
/// The longest wait an outside system can ask for.
pub const MAX_WAIT: Duration = Duration::from_secs(3600);

/// The other system took the message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Receipt {
    /// HTTP status.
    pub status: u16,
    /// The start of its answer, without secrets, for the delivery log.
    pub answer: String,
}

/// Whether trying again can help.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Retry {
    /// No: the settings, the address or the message is wrong.
    No,
    /// Yes, at the caller's own pace.
    Yes,
    /// Yes, but not before this long.
    After(Duration),
}

/// Why a message was not sent.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct SendError {
    /// What went wrong, for the administrator. Holds no secrets.
    pub message: String,
    /// HTTP status, when there was an answer.
    pub status: Option<u16>,
    /// The start of the answer, without secrets, for the delivery log.
    pub answer: String,
    /// Whether to try again.
    pub retry: Retry,
    /// The request may have been carried out all the same: it was sent, but
    /// no answer came. Trying again can send the message twice.
    pub maybe_done: bool,
}

impl SendError {
    /// An error found before anything was sent; trying again won't help.
    pub fn not_sent(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            status: None,
            answer: String::new(),
            retry: Retry::No,
            maybe_done: false,
        }
    }
}

/// An answer with a 2xx status.
#[derive(Debug, Clone)]
pub struct Answer {
    /// HTTP status.
    pub status: u16,
    /// The body, up to the limit. Not cleaned: may hold secrets.
    pub body: Vec<u8>,
    /// The start of the body, safe to log.
    pub log: String,
}

impl From<Answer> for Receipt {
    fn from(a: Answer) -> Self {
        Self {
            status: a.status,
            answer: a.log,
        }
    }
}

/// One request.
#[derive(Debug)]
pub struct Call<'a> {
    /// The system's name for error messages ("Webex").
    pub system: &'a str,
    /// Method.
    pub method: Method,
    /// Address.
    pub url: Url,
    /// Extra headers.
    pub headers: HeaderMap,
    /// Body and its content type.
    pub body: Option<(&'static str, Vec<u8>)>,
    /// Values that must not show up in the log.
    pub secrets: Vec<&'a str>,
}

impl<'a> Call<'a> {
    /// A POST of a JSON value.
    pub fn json(system: &'a str, url: Url, body: &Value) -> Self {
        Self {
            system,
            method: Method::POST,
            url,
            headers: HeaderMap::new(),
            body: Some(("application/json", body.to_string().into_bytes())),
            secrets: Vec::new(),
        }
    }

    /// A POST of form fields.
    pub fn form(system: &'a str, url: Url, fields: &[(&str, &str)]) -> Self {
        let mut form = url.clone();
        form.query_pairs_mut().clear().extend_pairs(fields);
        Self {
            system,
            method: Method::POST,
            url,
            headers: HeaderMap::new(),
            body: Some((
                "application/x-www-form-urlencoded",
                form.query().unwrap_or_default().as_bytes().to_vec(),
            )),
            secrets: Vec::new(),
        }
    }
}

/// An `Authorization` header with a user name and password.
pub(crate) fn basic(user: &str, password: &str) -> Result<HeaderValue, Invalid> {
    let both = base64::engine::general_purpose::STANDARD.encode(format!("{user}:{password}"));
    let mut value = HeaderValue::from_str(&format!("Basic {both}"))
        .map_err(|_| Invalid::new("settings", "The user name or password is not valid."))?;
    value.set_sensitive(true);
    Ok(value)
}

/// The shared HTTP client. Cheap to clone; keep one.
#[derive(Debug, Clone)]
pub struct Outbound {
    client: Client,
    body_limit: usize,
}

impl Outbound {
    /// Builds the client with the caller's name lookup (the server passes
    /// `sentinel_probes::names::ExactNames`). Proxies from the environment
    /// are ignored, as for checks.
    pub fn new(names: impl Resolve + 'static) -> Result<Self, SendError> {
        let client = Client::builder()
            .user_agent(concat!("Sentinel/", env!("CARGO_PKG_VERSION")))
            .no_proxy()
            .dns_resolver(names)
            .redirect(redirect::Policy::none())
            .timeout(TIMEOUT)
            .pool_idle_timeout(Duration::from_secs(30))
            .build()
            .map_err(|e| SendError::not_sent(format!("Setting up HTTP failed: {e}.")))?;
        Ok(Self {
            client,
            body_limit: BODY_LIMIT,
        })
    }

    /// The same, but it reads longer answers.
    #[must_use]
    pub fn with_body_limit(mut self, bytes: usize) -> Self {
        self.body_limit = bytes;
        self
    }

    /// Sends a request. Anything but a 2xx answer is an error.
    pub async fn call(&self, call: Call<'_>) -> Result<Answer, SendError> {
        let system = call.system;
        let hide = Hide::new(&call);
        let mut req = self.client.request(call.method, call.url).headers(call.headers);
        if let Some((kind, body)) = call.body {
            req = req.header(CONTENT_TYPE, kind).body(body);
        }
        let failed = |e: reqwest::Error| {
            let connected = !e.is_connect();
            let message = if e.is_timeout() {
                format!("{system} did not answer within {} seconds.", TIMEOUT.as_secs())
            } else if connected {
                format!("The connection to {system} broke: {}.", chain(e))
            } else {
                format!("Could not connect to {system}: {}.", chain(e))
            };
            SendError {
                message: hide.apply(&message),
                status: None,
                answer: String::new(),
                retry: Retry::Yes,
                maybe_done: connected,
            }
        };
        let mut res = req.send().await.map_err(failed)?;
        let status = res.status();
        let retry_after = res
            .headers()
            .get(RETRY_AFTER)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.trim().parse().ok())
            .map(|s| Duration::from_secs(s).min(MAX_WAIT));
        let moved_to = res
            .headers()
            .get(LOCATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| res.url().join(v).ok())
            .and_then(|u| u.host_str().map(str::to_owned));
        let mut body = Vec::new();
        loop {
            match res.chunk().await {
                Ok(Some(chunk)) => {
                    let room = self.body_limit - body.len();
                    body.extend_from_slice(&chunk[..chunk.len().min(room)]);
                    if body.len() == self.body_limit {
                        break;
                    }
                }
                Ok(None) => break,
                // The status decides; the rest of the text is only for the log.
                Err(_) => break,
            }
        }
        let log = cut(&hide.apply(&clean(&String::from_utf8_lossy(&body))), LOG_LIMIT);
        if status.is_success() {
            return Ok(Answer {
                status: status.as_u16(),
                body,
                log,
            });
        }
        let code = status.as_u16();
        let message = if status.is_redirection() {
            let to = moved_to.map(|h| format!(" to {h}")).unwrap_or_default();
            format!("{system} answered with a redirect{to} ({code}). Set the final address instead.")
        } else {
            match reason(&body) {
                Some(why) => format!("{system} answered {code}: {}", hide.apply(&why)),
                None => format!("{system} answered {code}."),
            }
        };
        let retry = match code {
            408 | 425 | 429 | 500..=599 => retry_after.map_or(Retry::Yes, Retry::After),
            _ => Retry::No,
        };
        Err(SendError {
            message,
            status: Some(code),
            answer: log,
            retry,
            // A gateway gave up waiting; the system behind it may not have.
            maybe_done: code == 504,
        })
    }
}

/// The explanation in a JSON error, wherever the usual APIs put it.
fn reason(body: &[u8]) -> Option<String> {
    let mut v: Value = serde_json::from_slice(body).ok()?;
    // Pushover and PagerDuty: ["..."]; Telnyx: [{"detail": "..."}].
    if let Some(first) = v.pointer("/errors/0") {
        let first = first.as_str().or_else(|| first.get("detail")?.as_str());
        if let Some(why) = first.map(str::to_owned) {
            v = serde_json::json!({ "message": why });
        }
    }
    ["message", "error_description", "error"]
        .iter()
        .find_map(|k| match v.get(k)? {
            Value::String(s) => Some(s.as_str()),
            Value::Object(o) => o.get("message")?.as_str(),
            _ => None,
        })
        .map(|s| cut(clean(s).trim(), 300))
        .filter(|s| !s.is_empty())
}

/// The error with its causes, without the address.
fn chain(e: reqwest::Error) -> String {
    let e = e.without_url();
    let mut out = e.to_string();
    let mut src = std::error::Error::source(&e);
    while let Some(s) = src {
        let t = s.to_string();
        if !out.contains(&t) {
            out.push_str(": ");
            out.push_str(&t);
        }
        src = s.source();
    }
    out
}

/// Takes secrets out of text.
struct Hide(Vec<String>);

impl Hide {
    /// Shorter values would blank out ordinary words.
    const MIN: usize = 6;

    fn new(call: &Call<'_>) -> Self {
        let mut all: Vec<String> = call.secrets.iter().map(|s| (*s).to_owned()).collect();
        // A server may repeat the headers it got.
        for value in call.headers.values().filter(|v| v.is_sensitive()) {
            if let Ok(text) = value.to_str() {
                all.push(text.rsplit(' ').next().unwrap_or(text).to_owned());
                all.push(text.to_owned());
            }
        }
        // Webhook addresses carry their secret in the path or the query.
        if call.url.path().len() > 1 {
            all.push(call.url.path().to_owned());
        }
        all.extend(call.url.query().map(str::to_owned));
        all.extend(call.url.query_pairs().map(|(_, v)| v.into_owned()));
        // As it reads inside JSON text.
        let escaped: Vec<String> = all.iter().map(|s| s.replace('/', "\\/")).collect();
        all.extend(escaped);
        all.retain(|s| s.len() >= Self::MIN);
        // Longest first, so a part never breaks up the whole.
        all.sort_by_key(|s| std::cmp::Reverse(s.len()));
        all.dedup();
        Self(all)
    }

    fn apply(&self, text: &str) -> String {
        self.0.iter().fold(text.to_owned(), |t, s| t.replace(s, "***"))
    }
}

/// Reads an address from the settings. With `secret` (a token goes along,
/// or the address is one) it must be https, unless it is this machine.
pub fn parse_url(field: &'static str, text: &str, secret: bool) -> Result<Url, Invalid> {
    let url = Url::parse(text.trim())
        .ok()
        .filter(|u| matches!(u.scheme(), "http" | "https") && u.host_str().is_some())
        .ok_or_else(|| Invalid::new(field, "Enter a full address that starts with https://."))?;
    if !url.username().is_empty() || url.password().is_some() {
        return Err(Invalid::new(
            field,
            "Leave the user name and password out of the address.",
        ));
    }
    if secret && url.scheme() != "https" && !is_loopback(&url) {
        return Err(Invalid::new(
            field,
            "Use an address that starts with https://: tokens are never sent unencrypted.",
        ));
    }
    Ok(url)
}

fn is_loopback(url: &Url) -> bool {
    let host = url.host_str().unwrap_or_default();
    host == "localhost"
        || host
            .trim_matches(['[', ']'])
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses() {
        let ok = |t: &str, secret| parse_url("url", t, secret).is_ok();
        assert!(ok("https://example.org/hook", true));
        assert!(ok("http://10.20.0.9:8123/api/webhook/x", false));
        assert!(!ok("http://10.20.0.9:8123/", true));
        assert!(ok("http://127.0.0.1:80/", true));
        assert!(ok("http://[::1]:80/", true));
        assert!(!ok("http://127.0.0.1.example.org/", true));
        assert!(!ok("https://user:pass@example.org/", false));
        assert!(!ok("ftp://example.org/", false));
        assert!(!ok("file:///etc/passwd", false));
        assert!(!ok("example.org", false));
    }

    #[test]
    fn a_repeated_authorization_header_stays_out_of_the_log() -> Result<(), Box<dyn std::error::Error>> {
        let url = Url::parse("https://example.org/")?;
        let mut call = Call::json("Example", url, &Value::Null);
        call.headers
            .insert(reqwest::header::AUTHORIZATION, basic("noc", "s3cret-pw")?);
        // noc:s3cret-pw
        let text = Hide::new(&call).apply("got Authorization: Basic bm9jOnMzY3JldC1wdw==");
        assert_eq!(text, "got Authorization: ***");
        Ok(())
    }

    #[test]
    fn reasons() {
        assert_eq!(
            reason(br#"{"message":"No such room"}"#).as_deref(),
            Some("No such room")
        );
        assert_eq!(reason(br#"{"error":{"message":"x"}}"#).as_deref(), Some("x"));
        assert_eq!(
            reason(br#"{"code":40301,"error":"forbidden"}"#).as_deref(),
            Some("forbidden")
        );
        assert_eq!(
            reason(br#"{"message":"Event object is invalid","errors":["'routing_key' is missing"]}"#)
                .as_deref(),
            Some("'routing_key' is missing")
        );
        assert_eq!(
            reason(br#"{"errors":[{"code":"10009","detail":"No key found"}]}"#).as_deref(),
            Some("No key found")
        );
        assert_eq!(reason(b"<html>"), None);
    }
}
