//! Finds the position of a site's address. The server asks, not the browser:
//! OpenStreetMap wants to know which program asks, at most one request per
//! second for all of its users, and answers kept. It also forbids searching
//! while someone types, so a search is a button. Its rules:
//! <https://operations.osmfoundation.org/policies/nominatim/>

use std::collections::VecDeque;
use std::sync::LazyLock;
use std::time::Duration;

use reqwest::header::HeaderMap;
use reqwest::{Method, Url};
use sentinel_notify::Outbound;
use sentinel_notify::outbound::{Call, parse_url};
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;
use tokio::time::{Instant, sleep_until, timeout};
use utoipa::ToSchema;

use crate::settings::{SettingDef, Settings, SettingsError};

const OPENSTREETMAP: &str = "https://nominatim.openstreetmap.org/search";
/// Between two requests.
const PAUSE: Duration = Duration::from_secs(1);
/// How long a search waits for those before it.
const PATIENCE: Duration = Duration::from_secs(10);
/// Answers kept, and for how long.
const KEPT: usize = 100;
const FRESH: Duration = Duration::from_secs(24 * 3600);
/// Most characters of an address, as for a site.
pub const LONGEST: usize = 512;

/// Who is asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum Service {
    /// The public server of OpenStreetMap.
    OpenStreetMap,
    /// A Nominatim server of one's own.
    Own,
}

/// One place that fits.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[schema(as = AddressFound)]
pub struct Found {
    /// The place in full, to choose by.
    pub label: String,
    /// The address as one would write it on a letter.
    pub address: String,
    /// The house number was found, not only the street or the town.
    pub exact: bool,
    /// Latitude.
    pub latitude: f64,
    /// Longitude.
    pub longitude: f64,
}

/// Why there is no answer.
#[derive(Debug, thiserror::Error)]
pub enum SearchError {
    /// An administrator turned it off.
    #[error("Address search is turned off in Settings.")]
    Off,
    /// Others are searching.
    #[error("Several people are searching right now. Try again in a moment.")]
    Busy,
    /// The service did not answer, or not with places.
    #[error("{0}")]
    Service(String),
    /// Reading the settings failed.
    #[error(transparent)]
    Settings(#[from] SettingsError),
}

/// Who is asked, and where; `None` when search is off.
pub async fn service(settings: &Settings) -> Result<Option<(Service, String)>, SettingsError> {
    let text = async |key: &str| match SettingDef::find(key) {
        Some(def) => Ok::<_, SettingsError>(settings.get(def).await?.as_str().map(str::to_owned)),
        None => Ok(None),
    };
    Ok(match text("maps.search").await?.as_deref() {
        Some("openstreetmap") => Some((Service::OpenStreetMap, OPENSTREETMAP.to_owned())),
        Some("own") => text("maps.search_url").await?.map(|url| (Service::Own, url)),
        _ => None,
    })
}

/// Whether this can be the address of a search server.
pub fn is_server(url: &str) -> bool {
    parse_url("url", url, false).is_ok()
}

/// What was asked before, and when the last request went out.
#[derive(Default)]
struct Past {
    last: Option<Instant>,
    answers: VecDeque<(Url, Instant, Vec<Found>)>,
}

/// One for the whole server, however many people search: it is held during a
/// request, so there is never more than one.
static PAST: LazyLock<Mutex<Past>> = LazyLock::new(Mutex::default);

/// The places that fit an address, the best first.
pub async fn search(settings: &Settings, out: &Outbound, address: &str) -> Result<Vec<Found>, SearchError> {
    let (_, server) = service(settings).await?.ok_or(SearchError::Off)?;
    let address = address.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut url = parse_url("url", &server, false).map_err(|e| SearchError::Service(e.to_string()))?;
    url.query_pairs_mut()
        .append_pair("q", &address)
        .append_pair("format", "jsonv2")
        .append_pair("addressdetails", "1")
        .append_pair("limit", "5");

    let mut past = timeout(PATIENCE, PAST.lock())
        .await
        .map_err(|_| SearchError::Busy)?;
    past.answers.retain(|(_, at, _)| at.elapsed() < FRESH);
    if let Some((_, _, found)) = past.answers.iter().find(|(asked, _, _)| *asked == url) {
        return Ok(found.clone());
    }
    if let Some(last) = past.last {
        sleep_until(last + PAUSE).await;
    }
    // Before the request: it counts even when nobody waits for its answer.
    past.last = Some(Instant::now());
    let answer = out
        .call(Call {
            system: "The address search",
            method: Method::GET,
            url: url.clone(),
            headers: HeaderMap::new(),
            body: None,
            secrets: Vec::new(),
        })
        .await;
    past.last = Some(Instant::now());
    let body = answer.map_err(|e| SearchError::Service(e.message))?.body;
    let found = read(&body)
        .ok_or_else(|| SearchError::Service("The address search did not answer with places.".to_owned()))?;
    if past.answers.len() == KEPT {
        past.answers.pop_front();
    }
    past.answers.push_back((url, Instant::now(), found.clone()));
    Ok(found)
}

/// A place as Nominatim writes it (`format=jsonv2`); numbers are text.
#[derive(Deserialize)]
struct Place {
    lat: String,
    lon: String,
    display_name: String,
    #[serde(default)]
    address: Parts,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Parts {
    house_number: Option<String>,
    road: Option<String>,
    city: Option<String>,
    town: Option<String>,
    village: Option<String>,
    hamlet: Option<String>,
    state: Option<String>,
    #[serde(rename = "ISO3166-2-lvl4")]
    state_code: Option<String>,
    postcode: Option<String>,
    country_code: Option<String>,
}

fn read(body: &[u8]) -> Option<Vec<Found>> {
    let places: Vec<Place> = serde_json::from_slice(body).ok()?;
    Some(places.into_iter().filter_map(found).collect())
}

fn found(p: Place) -> Option<Found> {
    let degrees = |text: &str, most: f64| {
        let n: f64 = text.parse().ok()?;
        // About 10 cm; more digits only fill the form.
        (n.abs() <= most).then(|| (n * 1e6).round() / 1e6)
    };
    let label: String = p
        .display_name
        .chars()
        .filter(|c| !c.is_control())
        .take(LONGEST)
        .collect();
    Some(Found {
        latitude: degrees(&p.lat, 90.0)?,
        longitude: degrees(&p.lon, 180.0)?,
        exact: p.address.house_number.is_some(),
        address: p.address.american().unwrap_or_else(|| label.clone()),
        label,
    })
}

impl Parts {
    /// `100 Main Street, Springfield, TX 77001`. Other countries have an
    /// order of their own; there the place in full does.
    fn american(self) -> Option<String> {
        if self.country_code.as_deref() != Some("us") {
            return None;
        }
        let street = format!("{} {}", self.house_number?, self.road?);
        let town = self.city.or(self.town).or(self.village).or(self.hamlet);
        let state = self
            .state_code
            .and_then(|c| c.strip_prefix("US-").map(str::to_owned))
            .or(self.state);
        let end = [state, self.postcode]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" ");
        let line = [Some(street), town, Some(end).filter(|e| !e.is_empty())]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(", ");
        Some(line.chars().filter(|c| !c.is_control()).take(LONGEST).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_are_read() {
        let body = br#"[
            {"lat":"29.76012345678","lon":"-95.3698","display_name":"100, Main Street, Springfield, Example County, Texas, 77001, United States",
             "address":{"house_number":"100","road":"Main Street","town":"Springfield","state":"Texas","ISO3166-2-lvl4":"US-TX","postcode":"77001","country_code":"us"}},
            {"lat":"29.8","lon":"-95.4","display_name":"Main Street, Springfield, Texas, United States",
             "address":{"road":"Main Street","town":"Springfield","country_code":"us"}},
            {"lat":"52.5","lon":"13.4","display_name":"5, Hauptstrasse, Berlin, 10115, Deutschland",
             "address":{"house_number":"5","road":"Hauptstrasse","city":"Berlin","country_code":"de"}},
            {"lat":"95","lon":"13.4","display_name":"Nowhere"},
            {"lat":"NaN","lon":"13.4","display_name":"Nowhere"}
        ]"#;
        let all = read(body).expect("places");
        assert_eq!(all.len(), 3, "{all:?}");
        assert_eq!(all[0].address, "100 Main Street, Springfield, TX 77001");
        assert_eq!((all[0].latitude, all[0].longitude), (29.760123, -95.3698));
        assert!(all[0].exact && !all[1].exact && all[2].exact);
        assert_eq!(all[1].address, all[1].label);
        assert_eq!(all[2].address, "5, Hauptstrasse, Berlin, 10115, Deutschland");
        assert_eq!(read(b"[]"), Some(vec![]));
        assert_eq!(read(b"<html>"), None);
    }

    #[test]
    fn servers() {
        assert!(is_server(OPENSTREETMAP));
        assert!(is_server("http://10.20.0.9:8080/search"));
        assert!(!is_server("nominatim.example.org/search"));
        assert!(!is_server("https://user:pass@example.org/search"));
    }
}
