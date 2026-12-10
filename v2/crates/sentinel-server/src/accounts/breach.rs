//! The breached-password check.
//!
//! Online, it uses the k-anonymity range API of Have I Been Pwned: only the
//! first 5 hex characters of the password's SHA-1 leave the server, and the
//! answer (padded with fake entries) lists every hash with that prefix.
//! Offline, it uses the list an admin loaded with
//! `sentinel-server load-breached-passwords`. With neither, the password is
//! accepted and the caller shows a notice that it was not checked.

use std::time::Duration;

use secrecy::{ExposeSecret, SecretString};
use sentinel_store::Store;
use serde::Serialize;
use sha1::{Digest, Sha1};

/// The public range API.
pub const DEFAULT_API: &str = "https://api.pwnedpasswords.com";

/// What the check found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BreachStatus {
    /// Not in any list we could check.
    NotFound,
    /// In a breach list.
    Breached,
    /// No list could be checked (no internet and no offline list). The UI
    /// says so.
    NotChecked,
}

/// SHA-1 of the password, as the lists use.
pub fn sha1(password: &SecretString) -> [u8; 20] {
    Sha1::digest(password.expose_secret().as_bytes()).into()
}

fn hex_upper(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02X}")).collect()
}

/// Parses one line of an offline list: a SHA-1 in hex, optionally followed
/// by `:count` (the format Have I Been Pwned publishes).
pub fn parse_list_line(line: &str) -> Option<[u8; 20]> {
    let hex = line.trim().split(':').next()?.trim();
    if hex.len() != 40 {
        return None;
    }
    let mut out = [0u8; 20];
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(hex.get(i * 2..i * 2 + 2)?, 16).ok()?;
    }
    Some(out)
}

/// Checks passwords against the online API and the offline list.
#[derive(Debug, Clone)]
pub struct BreachChecker {
    client: Option<reqwest::Client>,
    api: String,
}

impl Default for BreachChecker {
    fn default() -> Self {
        Self::with_api(DEFAULT_API)
    }
}

impl BreachChecker {
    /// A checker using another API address (tests run a local one).
    pub fn with_api(api: &str) -> Self {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(5))
            .user_agent(concat!("sentinel/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(
                |e| tracing::warn!(error = %e, "no HTTP client; breached-password check is offline only"),
            )
            .ok();
        Self {
            client,
            api: api.trim_end_matches('/').to_owned(),
        }
    }

    /// Checks a password. `online` is the
    /// `security.breached_password_check_online` setting.
    pub async fn check(&self, store: &Store, password: &SecretString, online: bool) -> BreachStatus {
        let hash = sha1(password);
        let offline = store.is_breached_offline(&hash).await;
        if offline.as_ref().is_ok_and(|found| *found) {
            return BreachStatus::Breached;
        }
        if online {
            match self.check_online(&hash).await {
                Ok(true) => return BreachStatus::Breached,
                Ok(false) => return BreachStatus::NotFound,
                Err(e) => tracing::warn!(
                    error = %e,
                    "online breached-password check failed; using the offline list if loaded"
                ),
            }
        }
        match store.breached_offline_count().await {
            Ok(n) if n > 0 && offline.is_ok() => BreachStatus::NotFound,
            _ => BreachStatus::NotChecked,
        }
    }

    async fn check_online(&self, hash: &[u8; 20]) -> Result<bool, String> {
        let client = self.client.as_ref().ok_or("no HTTP client")?;
        let hex = hex_upper(hash);
        let (prefix, suffix) = hex.split_at(5);
        let body = client
            .get(format!("{}/range/{prefix}", self.api))
            .header("Add-Padding", "true")
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(|e| e.without_url().to_string())?
            .text()
            .await
            .map_err(|e| e.to_string())?;
        Ok(body.lines().any(|line| {
            let mut parts = line.trim().split(':');
            let found = parts.next().is_some_and(|s| s.eq_ignore_ascii_case(suffix));
            // Padding entries have a count of 0.
            let count = parts
                .next()
                .and_then(|c| c.trim().parse::<u64>().ok())
                .unwrap_or(0);
            found && count > 0
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha1_and_list_lines() {
        // SHA-1("password") is well known.
        let h = sha1(&SecretString::from("password"));
        assert_eq!(hex_upper(&h), "5BAA61E4C9B93F3F0682250B6CF8331B7EE68FD8");
        assert_eq!(
            parse_list_line("5BAA61E4C9B93F3F0682250B6CF8331B7EE68FD8:10434004"),
            Some(h)
        );
        assert_eq!(
            parse_list_line(" 5baa61e4c9b93f3f0682250b6cf8331b7ee68fd8 "),
            Some(h)
        );
        assert_eq!(parse_list_line("5BAA61E4"), None);
        assert_eq!(parse_list_line("ZZAA61E4C9B93F3F0682250B6CF8331B7EE68FD8"), None);
        assert_eq!(parse_list_line(""), None);
    }
}
