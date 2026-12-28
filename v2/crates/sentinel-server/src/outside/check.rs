//! The check of kind `vendor`: what a vendor's status page says.

use std::time::Duration;

use sentinel_probes::http::{HttpClient, HttpReport, HttpRequest};
use sentinel_state::ServiceState;
use serde_json::Value;

use super::feed::{self, Edition, Feed};
use crate::probes::{ParamErrors, bad_params, text, unknown, unknown_keys, word};
use crate::scheduler::{CheckSpec, Probe, ProbeFuture, ProbeOutput};
use crate::triggers::now;

/// Most parts that one check watches.
const MAX_PARTS: usize = 50;
/// How long one try takes when a person gives a link.
const TRY: Duration = Duration::from_secs(8);

/// Settings of a `vendor` service (`services.params`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VendorParams {
    /// Its status feed (JSON, RSS or Atom).
    pub url: String,
    /// Only these parts count; in a feed of notices, only notices with one of
    /// these words. Empty: all.
    pub parts: Vec<String>,
    /// Only this edition counts, for a feed that has several.
    pub edition: Option<Edition>,
    /// Only trouble in these regions counts, for a feed that says where.
    pub regions: Vec<String>,
}

/// A web address without a user name or password in it.
pub fn web_address(text: &str) -> Option<reqwest::Url> {
    reqwest::Url::parse(text).ok().filter(|u| {
        matches!(u.scheme(), "http" | "https")
            && u.host_str().is_some()
            && u.username().is_empty()
            && u.password().is_none()
    })
}

impl VendorParams {
    /// Reads and checks the settings.
    pub fn parse(params: &Value) -> Result<Self, ParamErrors> {
        let mut e = ParamErrors::new();
        unknown_keys(params, &["url", "parts", "edition", "regions"], &mut e);
        let url = text(params, "url", 2000, &mut e).unwrap_or_default();
        if web_address(&url).is_none() {
            e.entry("url".to_owned())
                .or_insert_with(|| "Enter the address of a status feed, with https://.".to_owned());
        }
        let mut names = |key: &str| {
            let all: Option<Vec<String>> = match params.get(key) {
                None | Some(Value::Null) => Some(Vec::new()),
                Some(Value::Array(all)) if all.len() <= MAX_PARTS => all
                    .iter()
                    .map(|p| {
                        let p = p.as_str()?.trim();
                        (!p.is_empty() && p.chars().count() <= 200).then(|| p.to_owned())
                    })
                    .collect(),
                Some(_) => None,
            };
            all.unwrap_or_else(|| {
                e.insert(
                    key.to_owned(),
                    format!("At most {MAX_PARTS} {key}, each with 1 to 200 characters."),
                );
                Vec::new()
            })
        };
        let (parts, regions) = (names("parts"), names("regions"));
        let edition = match params.get("edition") {
            None | Some(Value::Null) => None,
            Some(v) => serde_json::from_value(v.clone()).unwrap_or_else(|_| {
                e.insert(
                    "edition".to_owned(),
                    "Choose commercial or government.".to_owned(),
                );
                None
            }),
        };
        if e.is_empty() {
            Ok(Self {
                url,
                parts,
                edition,
                regions,
            })
        } else {
            Err(e)
        }
    }
}

fn read(r: &HttpReport) -> Result<Feed, String> {
    if !(200..300).contains(&r.status) {
        return Err(format!("Their status page answered with {}.", r.status));
    }
    if r.truncated {
        return Err("Their status feed is longer than 1 MB.".to_owned());
    }
    feed::read(&r.body).map_err(str::to_owned)
}

/// Asks status pages.
#[derive(Debug)]
pub struct Vendor {
    client: Result<HttpClient, String>,
}

impl Default for Vendor {
    fn default() -> Self {
        Self {
            client: HttpClient::new().map_err(|e| e.to_string()),
        }
    }
}

impl Probe for Vendor {
    fn run(&self, spec: &CheckSpec, timeout: Duration) -> ProbeFuture {
        let client = self.client.clone();
        let spec = spec.clone();
        Box::pin(async move {
            let params = match VendorParams::parse(&spec.params) {
                Ok(p) => p,
                Err(e) => return bad_params(&e),
            };
            let client = match client {
                Ok(c) => c,
                Err(e) => return unknown(format!("The web client could not start: {e}")),
            };
            // A status page that does not answer says nothing about the service.
            let answer = client.send(&HttpRequest::get(&params.url, timeout)).await;
            match answer
                .map_err(|e| format!("Their status page: {e}"))
                .and_then(|r| read(&r))
            {
                Ok(feed) => {
                    let feed = feed.narrowed(params.edition, &params.regions);
                    let (state, said) = feed.judge(&params.parts, now());
                    ProbeOutput::new(state, format!("{}: {said}", word(state)))
                }
                Err(why) => ProbeOutput::new(ServiceState::Unknown, format!("UNKNOWN: {why}")),
            }
        })
    }
}

/// Where the feed of a status page may be: itself, the usual places, and what
/// the page names.
fn places(link: &reqwest::Url) -> Vec<reqwest::Url> {
    ["/api/v2/summary.json", "/index.json"]
        .iter()
        .filter_map(|p| link.join(p).ok())
        .collect()
}

/// Finds the feed behind the link that a person gave.
pub async fn look(link: &reqwest::Url) -> Result<(String, Feed), String> {
    let client = HttpClient::new().map_err(|e| e.to_string())?;
    let first = client
        .send(&HttpRequest::get(link.as_str(), TRY))
        .await
        .map_err(|e| e.to_string())?;
    if let Ok(feed) = read(&first) {
        return Ok((link.to_string(), feed));
    }
    // It may have led elsewhere.
    let at = reqwest::Url::parse(&first.final_url).unwrap_or_else(|_| link.clone());
    let mut next = places(&at);
    let html = String::from_utf8_lossy(&first.body).into_owned();
    next.extend(feed::linked(&html).iter().filter_map(|l| at.join(l).ok()));
    next.extend(["/history.rss", "/rss"].iter().filter_map(|p| at.join(p).ok()));
    for url in next
        .into_iter()
        .filter(|u| matches!(u.scheme(), "http" | "https"))
    {
        if let Ok(r) = client.send(&HttpRequest::get(url.as_str(), TRY)).await
            && let Ok(feed) = read(&r)
        {
            return Ok((url.to_string(), feed));
        }
    }
    Err("No status feed was found there. If the page has a link to an RSS feed, enter that.".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn settings() {
        let ok = VendorParams::parse(&json!({"url": "https://status.example.org/rss", "parts": [" Mail "]}));
        assert_eq!(ok.map(|p| p.parts), Ok(vec!["Mail".to_owned()]));
        for bad in [
            json!({}),
            json!({"url": "ftp://status.example.org"}),
            json!({"url": "https://a:b@status.example.org"}),
            json!({"url": "https://status.example.org", "parts": "Mail"}),
            json!({"url": "https://status.example.org", "parts": [""]}),
            json!({"url": "https://status.example.org", "color": 1}),
            json!({"url": "https://status.example.org", "edition": "private"}),
            json!({"url": "https://status.example.org", "regions": "EMEA"}),
        ] {
            assert!(VendorParams::parse(&bad).is_err(), "{bad}");
        }
    }
}
