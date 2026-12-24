//! Signed requests for events (webhooks out), as the Standard Webhooks
//! specification has them (<https://www.standardwebhooks.com/>): any of its
//! libraries can check that a request came from here and was not changed.
//!
//! - `webhook-id`: the same for every try, so a second one can be told.
//! - `webhook-timestamp`: Unix seconds of this try, against replays.
//! - `webhook-signature`: `v1,` and the base64 of HMAC-SHA256 over
//!   `id.timestamp.body`.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use hmac::{Hmac, KeyInit, Mac};
use reqwest::Method;
use reqwest::header::{CONTENT_TYPE, HeaderMap, HeaderName, HeaderValue};
use secrecy::{ExposeSecret, SecretString};
use sha2::Sha256;

use crate::outbound::{Call, parse_url};
use crate::webhook::{Header, header_map};
use crate::{Invalid, Outbound, Receipt, SendError};

/// What a key starts with.
pub const KEY_PREFIX: &str = "whsec_";
/// Fewest and most bytes of a key.
const KEY_BYTES: std::ops::RangeInclusive<usize> = 24..=64;

/// Where to send, and what to sign with.
#[derive(Debug, Clone)]
pub struct Target {
    /// Address. Often holds a token, so it is a secret.
    pub url: SecretString,
    /// Extra headers.
    pub headers: Vec<Header>,
    /// `whsec_` and the key in base64.
    pub key: SecretString,
}

impl Target {
    /// Checks the settings.
    pub fn check(&self) -> Result<(), Invalid> {
        parse_url("url", self.url.expose_secret(), !self.headers.is_empty())?;
        let map = header_map(&self.headers)?;
        if let Some(name) = map.keys().find(|n| n.as_str().starts_with("webhook-")) {
            return Err(Invalid::new("headers", format!("Sentinel sets {name} itself.")));
        }
        self.mac().map(drop)
    }

    fn mac(&self) -> Result<Hmac<Sha256>, Invalid> {
        let wrong = || Invalid::new("key", "The key is not valid.");
        let bytes = self
            .key
            .expose_secret()
            .strip_prefix(KEY_PREFIX)
            .and_then(|k| STANDARD.decode(k).ok())
            .filter(|k| KEY_BYTES.contains(&k.len()))
            .ok_or_else(wrong)?;
        Hmac::new_from_slice(&bytes).map_err(|_| wrong())
    }

    /// The signature of a body.
    pub fn sign(&self, id: &str, timestamp: i64, body: &str) -> Result<String, Invalid> {
        let mut mac = self.mac()?;
        mac.update(format!("{id}.{timestamp}.{body}").as_bytes());
        Ok(format!("v1,{}", STANDARD.encode(mac.finalize().into_bytes())))
    }
}

/// Sends one event.
pub async fn send(
    out: &Outbound,
    to: &Target,
    id: &str,
    timestamp: i64,
    body: String,
) -> Result<Receipt, SendError> {
    to.check()?;
    let url = parse_url("url", to.url.expose_secret(), !to.headers.is_empty())?;
    let signature = to.sign(id, timestamp, &body)?;
    let mut headers: HeaderMap = header_map(&to.headers)?;
    // Sentinel sets it; `Call` adds the one for the body.
    headers.remove(CONTENT_TYPE);
    for (name, value) in [
        ("webhook-id", id),
        ("webhook-timestamp", &timestamp.to_string()),
        ("webhook-signature", &signature),
    ] {
        let value =
            HeaderValue::from_str(value).map_err(|_| SendError::not_sent("The event's id is not valid."))?;
        headers.insert(HeaderName::from_static(name), value);
    }
    let mut call = Call {
        system: "The webhook",
        method: Method::POST,
        url,
        headers,
        body: Some(("application/json", body.into_bytes())),
        secrets: Vec::new(),
    };
    call.secrets
        .extend(to.headers.iter().map(|h| h.value.expose_secret()));
    Ok(out.call(call).await?.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signs_like_the_specification() -> Result<(), Invalid> {
        // The example of the specification's own libraries.
        let t = Target {
            url: "https://example.org/hook".to_owned().into(),
            headers: Vec::new(),
            key: "whsec_MfKQ9r8GKYqrTwjUPD8ILPZIo2LaLaSw".to_owned().into(),
        };
        t.check()?;
        assert_eq!(
            t.sign(
                "msg_p5jXN8AQM9LWM0D4loKWxJek",
                1_614_265_330,
                r#"{"test": 2432232314}"#
            )?,
            "v1,g0hM9SsE+OTPJTGt/tmIKtSyZlE3uFJELVlNIOLJ1OE="
        );
        Ok(())
    }

    #[test]
    fn keeps_its_own_headers() {
        let t = |name: &str, key: &str| Target {
            url: "https://example.org/hook".to_owned().into(),
            headers: vec![Header {
                name: name.to_owned(),
                value: "x".to_owned().into(),
            }],
            key: key.to_owned().into(),
        };
        let key = "whsec_MfKQ9r8GKYqrTwjUPD8ILPZIo2LaLaSw";
        assert!(t("Authorization", key).check().is_ok());
        assert_eq!(t("Webhook-Id", key).check().map_err(|e| e.field), Err("headers"));
        assert_eq!(
            t("Authorization", "whsec_c2hvcnQ=").check().map_err(|e| e.field),
            Err("key")
        );
        assert_eq!(
            t("Authorization", "secret").check().map_err(|e| e.field),
            Err("key")
        );
    }
}
