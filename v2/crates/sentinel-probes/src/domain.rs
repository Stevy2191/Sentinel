//! Domain expiry: when a registered domain runs out, from RDAP (the
//! registry's JSON service, found through IANA's bootstrap file) or, for
//! registries without RDAP, from WHOIS (port 43, referred by
//! whois.iana.org). Judging (days left) is the server's job; any failure to
//! find the date is reported as such, never as an expired domain.

use std::net::SocketAddr;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::Value;
use time::format_description::well_known::Rfc3339;
use time::{Date, Month, OffsetDateTime};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

use crate::tcp::printable;

/// IANA's RDAP bootstrap file for domains.
pub const IANA_BOOTSTRAP: &str = "https://data.iana.org/rdap/dns.json";

/// IANA's WHOIS server (it refers to each TLD's own server).
pub const IANA_WHOIS: &str = "whois.iana.org:43";

/// How long the bootstrap file is kept.
const BOOTSTRAP_TTL: Duration = Duration::from_secs(24 * 3600);

/// Most bytes read from a WHOIS server or an RDAP answer.
const READ_LIMIT: usize = 256 * 1024;

/// When a domain expires.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DomainReport {
    /// The domain.
    pub domain: String,
    /// Expiry (Unix seconds).
    pub expires: i64,
    /// Expiry as `YYYY-MM-DD` (UTC).
    pub expires_on: String,
    /// The registrar, if the answer names one.
    pub registrar: Option<String>,
    /// `RDAP` or `WHOIS`.
    pub source: &'static str,
}

impl DomainReport {
    /// Whole days left at `now` (Unix seconds); negative once expired.
    pub fn days_left(&self, now: i64) -> i64 {
        (self.expires - now).div_euclid(86_400)
    }
}

/// Why the expiry date could not be found.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DomainError {
    /// Not a domain name Sentinel can look up.
    #[error("{0} is not a valid domain name")]
    Invalid(String),
    /// The registry says it is not registered.
    #[error("the registry has no record of {0}")]
    NotFound(String),
    /// The answer has no expiry date (some registries never publish it).
    #[error("the {via} answer for {domain} has no expiry date")]
    NoDate {
        /// Domain.
        domain: String,
        /// `RDAP` or `WHOIS`.
        via: &'static str,
    },
    /// Neither RDAP nor WHOIS could be asked or understood.
    #[error("the lookup failed: {0}")]
    Lookup(String),
}

/// IANA's RDAP services: (TLDs, base URLs) pairs.
type Bootstrap = Vec<(Vec<String>, Vec<String>)>;

/// Looks up domain expiry. Keeps IANA's bootstrap file for a day.
#[derive(Debug)]
pub struct DomainClient {
    http: reqwest::Client,
    bootstrap_url: String,
    iana_whois: String,
    bootstrap: Mutex<Option<(Instant, Bootstrap)>>,
}

impl DomainClient {
    /// The real services.
    pub fn new() -> Result<Self, DomainError> {
        Self::with(IANA_BOOTSTRAP, IANA_WHOIS)
    }

    /// Other bootstrap and WHOIS servers (tests).
    pub fn with(bootstrap_url: &str, iana_whois: &str) -> Result<Self, DomainError> {
        let http = reqwest::Client::builder()
            .user_agent(concat!("Sentinel/", env!("CARGO_PKG_VERSION"), " (monitoring)"))
            .no_proxy()
            .dns_resolver(crate::names::ExactNames)
            .redirect(reqwest::redirect::Policy::limited(3))
            .build()
            .map_err(|e| DomainError::Lookup(e.to_string()))?;
        Ok(Self {
            http,
            bootstrap_url: bootstrap_url.to_owned(),
            iana_whois: iana_whois.to_owned(),
            bootstrap: Mutex::new(None),
        })
    }

    /// When `domain` expires: RDAP first, WHOIS when the registry has no
    /// RDAP service or it fails (but not when it says "not found").
    pub async fn expiry(&self, domain: &str, timeout: Duration) -> Result<DomainReport, DomainError> {
        let domain = check_domain(domain)?;
        let deadline = Instant::now() + timeout;
        let left = || {
            deadline
                .saturating_duration_since(Instant::now())
                .max(Duration::from_millis(100))
        };
        let rdap = match self.rdap_base(&domain, left()).await {
            Ok(Some(base)) => Some(self.rdap(&base, &domain, left()).await),
            Ok(None) => None,
            Err(e) => Some(Err(e)),
        };
        match rdap {
            Some(Ok(r)) => Ok(r),
            Some(Err(e @ (DomainError::NotFound(_) | DomainError::NoDate { .. }))) => Err(e),
            Some(Err(rdap_err)) => self
                .whois(&domain, left())
                .await
                .map_err(|w| DomainError::Lookup(format!("RDAP: {rdap_err}; WHOIS: {w}"))),
            None => self.whois(&domain, left()).await,
        }
    }

    /// The RDAP base URL for the domain's TLD, if it has one.
    async fn rdap_base(&self, domain: &str, timeout: Duration) -> Result<Option<String>, DomainError> {
        let cached = self
            .bootstrap
            .lock()
            .ok()
            .and_then(|b| b.clone())
            .filter(|(at, _)| at.elapsed() < BOOTSTRAP_TTL)
            .map(|(_, s)| s);
        let services = match cached {
            Some(s) => s,
            None => {
                let body = self.get_json(&self.bootstrap_url, timeout).await?;
                let services = parse_bootstrap(&body);
                if services.is_empty() {
                    return Err(DomainError::Lookup("the RDAP bootstrap file is empty".to_owned()));
                }
                if let Ok(mut b) = self.bootstrap.lock() {
                    *b = Some((Instant::now(), services.clone()));
                }
                services
            }
        };
        // The longest matching suffix wins (co.uk over uk).
        let mut best: Option<(usize, String)> = None;
        for (tlds, urls) in &services {
            for tld in tlds {
                let t = tld.to_ascii_lowercase();
                if (domain == t || domain.ends_with(&format!(".{t}")))
                    && best.as_ref().is_none_or(|(len, _)| t.len() > *len)
                    && let Some(url) = urls.iter().find(|u| u.starts_with("https://")).or(urls.first())
                {
                    best = Some((t.len(), url.clone()));
                }
            }
        }
        Ok(best.map(|(_, u)| u))
    }

    async fn get_json(&self, url: &str, timeout: Duration) -> Result<Value, DomainError> {
        let mut res = self
            .http
            .get(url)
            .header(reqwest::header::ACCEPT, "application/rdap+json, application/json")
            .timeout(timeout)
            .send()
            .await
            .map_err(|e| DomainError::Lookup(e.to_string()))?;
        if res.status() == reqwest::StatusCode::NOT_FOUND {
            return Err(DomainError::NotFound(String::new()));
        }
        if !res.status().is_success() {
            return Err(DomainError::Lookup(format!(
                "{url} answered HTTP {}",
                res.status().as_u16()
            )));
        }
        let mut body = Vec::new();
        while let Some(chunk) = res
            .chunk()
            .await
            .map_err(|e| DomainError::Lookup(e.to_string()))?
        {
            if body.len() + chunk.len() > READ_LIMIT * 16 {
                return Err(DomainError::Lookup("the answer is too large".to_owned()));
            }
            body.extend_from_slice(&chunk);
        }
        serde_json::from_slice(&body).map_err(|_| DomainError::Lookup(format!("{url} did not answer JSON")))
    }

    async fn rdap(&self, base: &str, domain: &str, timeout: Duration) -> Result<DomainReport, DomainError> {
        let url = format!("{}/domain/{domain}", base.trim_end_matches('/'));
        let body = match self.get_json(&url, timeout).await {
            Err(DomainError::NotFound(_)) => return Err(DomainError::NotFound(domain.to_owned())),
            other => other?,
        };
        let expires = body["events"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|e| e["eventAction"].as_str() == Some("expiration"))
            .and_then(|e| e["eventDate"].as_str())
            .and_then(parse_date)
            .ok_or_else(|| DomainError::NoDate {
                domain: domain.to_owned(),
                via: "RDAP",
            })?;
        let registrar = body["entities"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|e| {
                e["roles"]
                    .as_array()
                    .is_some_and(|r| r.iter().any(|x| x.as_str() == Some("registrar")))
            })
            .and_then(vcard_name)
            .map(|n| printable(n.as_bytes(), 100));
        Ok(report(domain, expires, registrar, "RDAP"))
    }

    async fn whois(&self, domain: &str, timeout: Duration) -> Result<DomainReport, DomainError> {
        let deadline = Instant::now() + timeout;
        let left = || {
            deadline
                .saturating_duration_since(Instant::now())
                .max(Duration::from_millis(100))
        };
        let tld = domain.rsplit('.').next().unwrap_or(domain);
        let iana = whois_query(&self.iana_whois, tld, left()).await?;
        let server = iana
            .lines()
            .find_map(|l| {
                let l = l.trim();
                l.strip_prefix("refer:").or_else(|| l.strip_prefix("whois:"))
            })
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| DomainError::Lookup(format!("no WHOIS server is known for .{tld}")))?;
        if !server
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == ':')
        {
            return Err(DomainError::Lookup(
                "IANA named an invalid WHOIS server".to_owned(),
            ));
        }
        let addr = if server.contains(':') {
            server.to_owned()
        } else {
            format!("{server}:43")
        };
        let text = whois_query(&addr, domain, left()).await?;
        let lower = text.to_ascii_lowercase();
        if [
            "no match",
            "not found",
            "no data found",
            "no entries found",
            "status: free",
            "domain not found",
        ]
        .iter()
        .any(|w| lower.contains(w))
        {
            return Err(DomainError::NotFound(domain.to_owned()));
        }
        let expires = whois_field(&text, EXPIRY_KEYS)
            .and_then(|v| parse_date(&v))
            .ok_or_else(|| DomainError::NoDate {
                domain: domain.to_owned(),
                via: "WHOIS",
            })?;
        let registrar = whois_field(&text, &["registrar:"]).map(|r| printable(r.as_bytes(), 100));
        Ok(report(domain, expires, registrar, "WHOIS"))
    }
}

/// WHOIS lines that hold the expiry date (lowercase, with the colon).
const EXPIRY_KEYS: &[&str] = &[
    "registry expiry date:",
    "registrar registration expiration date:",
    "expiration date:",
    "expiry date:",
    "expire date:",
    "expires on:",
    "expires:",
    "expire:",
    "paid-till:",
    "valid until:",
];

fn report(domain: &str, expires: i64, registrar: Option<String>, source: &'static str) -> DomainReport {
    let date = OffsetDateTime::from_unix_timestamp(expires)
        .map(|d| format!("{:04}-{:02}-{:02}", d.year(), u8::from(d.month()), d.day()))
        .unwrap_or_default();
    DomainReport {
        domain: domain.to_owned(),
        expires,
        expires_on: date,
        registrar,
        source,
    }
}

/// A lowercase domain name of letters, digits and hyphens (punycode for
/// other scripts), at least two labels, no final dot.
pub fn check_domain(domain: &str) -> Result<String, DomainError> {
    let d = domain.trim().trim_end_matches('.').to_ascii_lowercase();
    let ok = d.len() <= 253
        && d.split('.').count() >= 2
        && d.split('.').all(|l| {
            !l.is_empty()
                && l.len() <= 63
                && !l.starts_with('-')
                && !l.ends_with('-')
                && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        });
    if ok {
        Ok(d)
    } else {
        Err(DomainError::Invalid(domain.trim().to_owned()))
    }
}

fn parse_bootstrap(v: &Value) -> Vec<(Vec<String>, Vec<String>)> {
    let strings = |v: &Value| -> Vec<String> {
        v.as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect()
    };
    v["services"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|s| Some((strings(s.get(0)?), strings(s.get(1)?))))
        .collect()
}

/// The `fn` (full name) of an RDAP entity's vCard.
fn vcard_name(entity: &Value) -> Option<String> {
    entity["vcardArray"][1]
        .as_array()?
        .iter()
        .find(|p| p[0].as_str() == Some("fn"))
        .and_then(|p| p[3].as_str())
        .map(str::to_owned)
}

/// The value after the first line starting with one of `keys` (any case).
fn whois_field(text: &str, keys: &[&str]) -> Option<String> {
    for key in keys {
        for line in text.lines() {
            let t = line.trim();
            if t.len() >= key.len() && t[..key.len()].eq_ignore_ascii_case(key) {
                let v = t[key.len()..].trim();
                if !v.is_empty() {
                    return Some(v.to_owned());
                }
            }
        }
    }
    None
}

/// Unix seconds from the date formats registries use: RFC 3339
/// (`2027-08-13T04:00:00Z`), `2027-08-13`, `2027.08.13`, `2027/08/13`,
/// `2027-08-13 04:00:00`, `13-Aug-2027`, `13.08.2027`. A date without a
/// time is midnight UTC.
pub fn parse_date(s: &str) -> Option<i64> {
    let s = s.trim();
    if let Ok(t) = OffsetDateTime::parse(s, &Rfc3339) {
        return Some(t.unix_timestamp());
    }
    let first = s.split(|c: char| c.is_whitespace() || c == 'T').next()?;
    let parts: Vec<&str> = first.split(['-', '.', '/']).collect();
    if parts.len() != 3 {
        return None;
    }
    let num = |p: &str| p.parse::<u32>().ok();
    let month_name = |p: &str| {
        let m = p.get(..3)?.to_ascii_lowercase();
        let i = [
            "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
        ]
        .iter()
        .position(|x| *x == m)?;
        u32::try_from(i + 1).ok()
    };
    let (y, m, d) = if parts[0].len() == 4 {
        (num(parts[0])?, num(parts[1])?, num(parts[2])?)
    } else if parts[2].len() == 4 {
        (
            num(parts[2])?,
            num(parts[1]).or_else(|| month_name(parts[1]))?,
            num(parts[0])?,
        )
    } else {
        return None;
    };
    let month = Month::try_from(u8::try_from(m).ok()?).ok()?;
    let date = Date::from_calendar_date(i32::try_from(y).ok()?, month, u8::try_from(d).ok()?).ok()?;
    Some(date.midnight().assume_utc().unix_timestamp())
}

/// Sends `query` to a WHOIS server and reads the answer.
async fn whois_query(server: &str, query: &str, timeout: Duration) -> Result<String, DomainError> {
    let run = async {
        let unreachable =
            |e: &dyn std::fmt::Display| DomainError::Lookup(format!("could not reach {server}: {e}"));
        let (name, port) = server
            .rsplit_once(':')
            .and_then(|(n, p)| Some((n, p.parse::<u16>().ok()?)))
            .ok_or_else(|| unreachable(&"no port"))?;
        let addrs: Vec<SocketAddr> = crate::names::lookup(name)
            .await
            .map_err(|e| unreachable(&e))?
            .into_iter()
            .map(|ip| SocketAddr::new(ip, port))
            .collect();
        let mut s = TcpStream::connect(addrs.as_slice())
            .await
            .map_err(|e| unreachable(&e))?;
        s.write_all(format!("{query}\r\n").as_bytes())
            .await
            .map_err(|e| DomainError::Lookup(e.to_string()))?;
        let mut out = Vec::new();
        let mut buf = [0_u8; 4096];
        loop {
            let n = s
                .read(&mut buf)
                .await
                .map_err(|e| DomainError::Lookup(e.to_string()))?;
            if n == 0 || out.len() >= READ_LIMIT {
                break;
            }
            out.extend_from_slice(&buf[..n]);
        }
        Ok(String::from_utf8_lossy(&out).into_owned())
    };
    tokio::time::timeout(timeout, run)
        .await
        .map_err(|_| DomainError::Lookup(format!("{server} did not answer in time")))?
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;

    #[test]
    fn dates_and_names() {
        let aug13 = 1_818_115_200; // 2027-08-13 00:00 UTC
        assert_eq!(parse_date("2027-08-13T00:00:00Z"), Some(aug13));
        assert_eq!(parse_date("2027-08-13T04:00:00Z"), Some(aug13 + 4 * 3600));
        for s in [
            "2027-08-13",
            "2027.08.13",
            "2027/08/13",
            "2027-08-13 04:00:00",
            "13-Aug-2027",
            "13.08.2027",
            "2027-08-13T04:00:00.0Z extra",
        ] {
            let got = parse_date(s);
            assert!(
                got.is_some_and(|t| (aug13..aug13 + 86_400).contains(&t)),
                "{s}: {got:?}"
            );
        }
        assert_eq!(parse_date("soon"), None);
        assert_eq!(parse_date("2027-13-40"), None);
        assert_eq!(check_domain("Example.ORG."), Ok("example.org".to_owned()));
        assert!(check_domain("localhost").is_err());
        assert!(check_domain("bad_name.org").is_err());
        assert!(check_domain("evil.org\r\nquery").is_err());
        assert_eq!(
            whois_field(
                "Domain: example.org\nRegistry Expiry Date: 2027-08-13T04:00:00Z\n",
                EXPIRY_KEYS
            ),
            Some("2027-08-13T04:00:00Z".to_owned())
        );
    }

    /// An HTTP server answering each path from `routes` (404 otherwise).
    async fn http(routes: Vec<(String, String)>) -> std::io::Result<String> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let base = format!("http://{}", listener.local_addr()?);
        tokio::spawn(async move {
            while let Ok((mut s, _)) = listener.accept().await {
                let routes = routes.clone();
                tokio::spawn(async move {
                    let mut buf = vec![0_u8; 4096];
                    let n = s.read(&mut buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]).to_string();
                    let path = req.split_whitespace().nth(1).unwrap_or("/").to_owned();
                    let reply = match routes.iter().find(|(p, _)| *p == path) {
                        Some((_, body)) => format!(
                            "HTTP/1.1 200 OK\r\ncontent-type: application/rdap+json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                            body.len()
                        ),
                        None => "HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
                            .to_owned(),
                    };
                    let _ = s.write_all(reply.as_bytes()).await;
                });
            }
        });
        Ok(base)
    }

    /// A WHOIS server: answers each query from `answers` ("" otherwise).
    async fn whois_server(answers: Vec<(String, String)>) -> std::io::Result<String> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?.to_string();
        tokio::spawn(async move {
            while let Ok((mut s, _)) = listener.accept().await {
                let answers = answers.clone();
                tokio::spawn(async move {
                    let mut buf = [0_u8; 512];
                    let n = s.read(&mut buf).await.unwrap_or(0);
                    let q = String::from_utf8_lossy(&buf[..n]).trim().to_owned();
                    let a = answers
                        .iter()
                        .find(|(k, _)| *k == q)
                        .map(|(_, v)| v.clone())
                        .unwrap_or_default();
                    let _ = s.write_all(a.as_bytes()).await;
                    let _ = s.shutdown().await;
                });
            }
        });
        Ok(addr)
    }

    #[tokio::test]
    async fn rdap_then_whois() -> Result<(), Box<dyn std::error::Error>> {
        // WHOIS: IANA refers .test to a registry server.
        let registry = whois_server(vec![
            (
                "old.test".to_owned(),
                "Domain Name: OLD.TEST\r\nRegistrar: Example Registrar, Inc.\r\nRegistry Expiry Date: 2027-08-13T04:00:00Z\r\n".to_owned(),
            ),
            ("gone.test".to_owned(), "No match for \"GONE.TEST\".\r\n".to_owned()),
            ("quiet.test".to_owned(), "Domain Name: QUIET.TEST\r\n".to_owned()),
        ])
        .await?;
        let iana = whois_server(vec![(
            "test".to_owned(),
            format!("domain: TEST\nrefer: {registry}\n"),
        )])
        .await?;

        // RDAP for .example only.
        let rdap = http(vec![(
            "/rdap/domain/example.example".to_owned(),
            serde_json::json!({
                "objectClassName": "domain",
                "ldhName": "example.example",
                "events": [
                    {"eventAction": "registration", "eventDate": "2001-01-01T00:00:00Z"},
                    {"eventAction": "expiration", "eventDate": "2027-08-13T04:00:00Z"}
                ],
                "entities": [{"roles": ["registrar"], "vcardArray": ["vcard", [["version", {}, "text", "4.0"], ["fn", {}, "text", "Example Registrar, Inc."]]]}]
            })
            .to_string(),
        )])
        .await?;
        let bootstrap = http(vec![(
            "/dns.json".to_owned(),
            serde_json::json!({"services": [[["example"], [format!("{rdap}/rdap/")]]]}).to_string(),
        )])
        .await?;
        let c = DomainClient::with(&format!("{bootstrap}/dns.json"), &iana)?;
        let t = Duration::from_secs(3);

        let r = c.expiry("Example.Example", t).await?;
        assert_eq!((r.source, r.expires_on.as_str()), ("RDAP", "2027-08-13"));
        assert_eq!(r.registrar.as_deref(), Some("Example Registrar, Inc."));
        assert_eq!(
            c.expiry("missing.example", t).await,
            Err(DomainError::NotFound("missing.example".to_owned()))
        );

        let w = c.expiry("old.test", t).await?;
        assert_eq!((w.source, w.expires_on.as_str()), ("WHOIS", "2027-08-13"));
        assert_eq!(w.registrar.as_deref(), Some("Example Registrar, Inc."));
        assert_eq!(
            c.expiry("gone.test", t).await,
            Err(DomainError::NotFound("gone.test".to_owned()))
        );
        assert!(matches!(
            c.expiry("quiet.test", t).await,
            Err(DomainError::NoDate { via: "WHOIS", .. })
        ));
        // .nowhere: no RDAP, and IANA knows no WHOIS server.
        assert!(matches!(
            c.expiry("x.nowhere", t).await,
            Err(DomainError::Lookup(_))
        ));
        assert!(matches!(
            c.expiry("not a domain", t).await,
            Err(DomainError::Invalid(_))
        ));
        Ok(())
    }
}
