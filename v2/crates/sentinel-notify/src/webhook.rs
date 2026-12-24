//! A JSON request to any address, for systems without a channel of their
//! own. The body is a template with macros such as `{HOST.NAME}`.

use std::collections::BTreeMap;

use reqwest::Method;
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use secrecy::{ExposeSecret, SecretString};
use serde::Deserialize;
use serde_json::Value;

use crate::message::{clean, cut};
use crate::outbound::{Call, parse_url};
use crate::{Invalid, Message, Outbound, Receipt, SendError};

/// The body when the settings have none.
pub const DEFAULT_TEMPLATE: &str = r#"{
  "event": "{EVENT.KIND}",
  "severity": "{EVENT.SEVERITY}",
  "subject": "{ALERT.SUBJECT}",
  "message": "{ALERT.MESSAGE}",
  "url": "{EVENT.URL}"
}"#;

/// Longest template.
const TEMPLATE_LIMIT: usize = 32 * 1024;
/// Longest value a macro is replaced with.
const VALUE_LIMIT: usize = 10_000;
/// Longest body sent; a template can repeat a macro many times.
const BODY_LIMIT: usize = 1024 * 1024;
const MAX_HEADERS: usize = 20;
/// These belong to the connection, not to the message.
const RESERVED: [&str; 7] = [
    "host",
    "content-length",
    "content-type",
    "transfer-encoding",
    "connection",
    "upgrade",
    "te",
];

/// POST or PUT.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum Verb {
    /// POST.
    #[default]
    Post,
    /// PUT.
    Put,
}

/// An extra header, such as `Authorization`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Header {
    /// Name.
    pub name: String,
    /// Value, treated as a secret.
    pub value: SecretString,
}

/// Settings of a webhook channel.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    /// Where to send. Often holds a token, so it is a secret.
    pub url: SecretString,
    /// Method.
    #[serde(default)]
    pub method: Verb,
    /// Extra headers.
    #[serde(default)]
    pub headers: Vec<Header>,
    /// JSON with macros in its texts; [`DEFAULT_TEMPLATE`] when absent.
    #[serde(default)]
    pub template: Option<String>,
}

impl Settings {
    /// Checks the settings.
    pub fn check(&self) -> Result<(), Invalid> {
        parse_url("url", self.url.expose_secret(), !self.headers.is_empty())?;
        self.header_map()?;
        self.parsed_template().map(drop)
    }

    fn header_map(&self) -> Result<HeaderMap, Invalid> {
        if self.headers.len() > MAX_HEADERS {
            return Err(Invalid::new("headers", format!("At most {MAX_HEADERS} headers.")));
        }
        let mut map = HeaderMap::new();
        for h in &self.headers {
            let name = HeaderName::from_bytes(h.name.trim().as_bytes())
                .map_err(|_| Invalid::new("headers", format!("{:?} is not a header name.", h.name)))?;
            if RESERVED.contains(&name.as_str()) {
                return Err(Invalid::new("headers", format!("Sentinel sets {name} itself.")));
            }
            let mut value = HeaderValue::from_str(h.value.expose_secret())
                .map_err(|_| Invalid::new("headers", format!("The value of {name} is not valid.")))?;
            value.set_sensitive(true);
            map.append(name, value);
        }
        Ok(map)
    }

    fn parsed_template(&self) -> Result<Value, Invalid> {
        let text = self.template.as_deref().unwrap_or(DEFAULT_TEMPLATE);
        if text.len() > TEMPLATE_LIMIT {
            return Err(Invalid::new("template", "The template is longer than 32 KB."));
        }
        serde_json::from_str(text).map_err(|e| {
            Invalid::new(
                "template",
                format!("The template is not valid JSON: {e}. Macros go inside quotes."),
            )
        })
    }
}

/// Sends one message.
pub async fn send(
    out: &Outbound,
    settings: &Settings,
    to: &str,
    message: &Message,
) -> Result<Receipt, SendError> {
    let url = parse_url("url", settings.url.expose_secret(), !settings.headers.is_empty())?;
    let body = render(settings.parsed_template()?, &values(to, message));
    let mut call = Call::json("The webhook", url, &body);
    if call.body.as_ref().is_some_and(|(_, b)| b.len() > BODY_LIMIT) {
        return Err(SendError::not_sent("The filled-in template is larger than 1 MB."));
    }
    call.method = match settings.method {
        Verb::Post => Method::POST,
        Verb::Put => Method::PUT,
    };
    call.headers = settings.header_map()?;
    call.secrets
        .extend(settings.headers.iter().map(|h| h.value.expose_secret()));
    Ok(out.call(call).await?.into())
}

fn values(to: &str, m: &Message) -> BTreeMap<String, String> {
    let mut all: BTreeMap<String, String> = [
        ("ALERT.SUBJECT", m.clean_subject()),
        ("ALERT.MESSAGE", m.clean_text()),
        ("ALERT.SENDTO", to.to_owned()),
        ("EVENT.KIND", m.kind.as_str().to_owned()),
        ("EVENT.SEVERITY", m.severity.as_str().to_owned()),
        (
            "EVENT.URL",
            m.links.first().map(|l| l.url.clone()).unwrap_or_default(),
        ),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v))
    .collect();
    // The ones above are for machines; a value for people doesn't replace them.
    for (k, v) in &m.values {
        all.entry(k.clone()).or_insert_with(|| clean(v));
    }
    all.into_iter().map(|(k, v)| (k, cut(&v, VALUE_LIMIT))).collect()
}

/// Fills the macros in every text of the template. The template is parsed
/// first, so no value can change the shape of the JSON.
fn render(template: Value, values: &BTreeMap<String, String>) -> Value {
    match template {
        Value::String(s) => Value::String(fill(&s, values)),
        Value::Array(a) => a.into_iter().map(|v| render(v, values)).collect(),
        Value::Object(o) => o.into_iter().map(|(k, v)| (k, render(v, values))).collect(),
        other => other,
    }
}

/// Replaces `{MACRO}` once, left to right: a value that looks like a macro
/// stays as it is, and so does a macro nobody knows.
fn fill(text: &str, values: &BTreeMap<String, String>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        rest = &rest[start..];
        let known = rest
            .find('}')
            .and_then(|end| Some((end, values.get(&rest[1..end])?)));
        match known {
            Some((end, value)) => {
                out.push_str(value);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('{');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn values_never_change_the_shape() {
        let values = BTreeMap::from([
            (
                "HOST.NAME".to_owned(),
                r#"sw","admin":true,"x":"{HOST.IP}"#.to_owned(),
            ),
            ("HOST.IP".to_owned(), "10.20.0.1".to_owned()),
        ]);
        let t = json!({ "h": "{HOST.NAME}", "n": 5, "list": ["at {HOST.IP}", "{NOPE} {", null] });
        assert_eq!(
            render(t, &values),
            json!({ "h": r#"sw","admin":true,"x":"{HOST.IP}"#, "n": 5,
                    "list": ["at 10.20.0.1", "{NOPE} {", null] })
        );
    }

    #[test]
    fn settings_are_checked() -> Result<(), serde_json::Error> {
        let field = |v: Value| -> Result<Option<&'static str>, serde_json::Error> {
            Ok(serde_json::from_value::<Settings>(v)?
                .check()
                .err()
                .map(|e| e.field))
        };
        assert_eq!(field(json!({ "url": "https://example.org/hook" }))?, None);
        assert_eq!(field(json!({ "url": "http://10.20.0.9/hook" }))?, None);
        let auth = json!([{ "name": "Authorization", "value": "Bearer abc" }]);
        assert_eq!(
            field(json!({ "url": "https://example.org", "headers": auth }))?,
            None
        );
        assert_eq!(
            field(json!({ "url": "http://10.20.0.9/", "headers": auth }))?,
            Some("url")
        );
        let host = json!([{ "name": "Host", "value": "other" }]);
        assert_eq!(
            field(json!({ "url": "https://example.org", "headers": host }))?,
            Some("headers")
        );
        assert_eq!(
            field(json!({ "url": "https://example.org", "template": "{\"a\": {HOST.NAME}}" }))?,
            Some("template")
        );
        Ok(())
    }
}
