//! Push (heartbeat) checks, task D8: a cron job, backup or script calls
//! its service's secret URL (`/api/v2/push/<token>`) when it runs. Each
//! ping can carry a status, a message and a value. When no ping arrives
//! within the period plus the grace time, the stale sweep makes the
//! service CRITICAL. Tokens are 256 random bits; only their SHA-256 is
//! stored. Developer notes: `v2/docs/dev/push.md`; user-facing:
//! `v2/help/push-checks.md`.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use sentinel_state::ServiceState;
use sentinel_store::metrics::Kind;
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::agents::calls::Calls;
use crate::agents::reports::Reports;
use crate::ingest::{Ingest, Measured};
use crate::probes::ParamErrors;

/// Every push token starts with this, so a leaked one is easy to spot.
pub const TOKEN_PREFIX: &str = "sntp_";

/// The API path a token is sent to.
pub fn path_for(token: &str) -> String {
    format!("/api/v2/push/{token}")
}

/// A new token: the prefix and 256 random bits.
pub fn new_token() -> Result<String, getrandom::Error> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes)?;
    Ok(format!("{TOKEN_PREFIX}{}", URL_SAFE_NO_PAD.encode(bytes)))
}

/// SHA-256 of a token, as stored. `None` when it cannot be a token (so
/// junk never reaches the database).
pub fn token_hash(token: &str) -> Option<[u8; 32]> {
    let rest = token.strip_prefix(TOKEN_PREFIX)?;
    let ok = rest.len() == 43
        && rest
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    ok.then(|| Sha256::digest(token.as_bytes()).into())
}

// ---------------------------------------------------------------------------
// Settings

/// Push settings (`services.params` of a `push` service).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PushParams {
    /// How often a ping is expected, in seconds (default 3600).
    pub period: u64,
    /// How late a ping may be before the service is CRITICAL (default 300).
    pub grace: u64,
    /// Unit of the value a ping carries (`""` when none).
    pub unit: String,
}

impl PushParams {
    /// Reads and checks the settings.
    pub fn parse(params: &Value) -> Result<Self, ParamErrors> {
        let mut e = ParamErrors::new();
        let Some(map) = params.as_object() else {
            e.insert(String::new(), "Settings must be an object.".to_owned());
            return Err(e);
        };
        for k in map.keys() {
            if !["period_seconds", "grace_seconds", "unit"].contains(&k.as_str()) {
                e.insert(k.clone(), "Not a setting of this check.".to_owned());
            }
        }
        let num = |key: &str, min: u64, max: u64, default: u64, e: &mut ParamErrors| match map.get(key) {
            None | Some(Value::Null) => default,
            Some(v) => match v.as_u64().filter(|n| (min..=max).contains(n)) {
                Some(n) => n,
                None => {
                    e.insert(
                        key.to_owned(),
                        format!("Enter a whole number from {min} to {max}."),
                    );
                    default
                }
            },
        };
        let period = num("period_seconds", 60, 31 * 86_400, 3_600, &mut e);
        let grace = num("grace_seconds", 0, 7 * 86_400, 300, &mut e);
        let unit = match map.get("unit") {
            None | Some(Value::Null) => String::new(),
            Some(Value::String(u)) if u.chars().count() <= 16 && !u.chars().any(char::is_control) => {
                u.trim().to_owned()
            }
            Some(_) => {
                e.insert(
                    "unit".to_owned(),
                    "At most 16 characters, such as GB or rows.".to_owned(),
                );
                String::new()
            }
        };
        if e.is_empty() {
            Ok(Self { period, grace, unit })
        } else {
            Err(e)
        }
    }

    /// Seconds after the last ping at which the service is late.
    pub fn deadline(&self) -> i64 {
        i64::try_from(self.period + self.grace).unwrap_or(i64::MAX)
    }
}

// ---------------------------------------------------------------------------
// One ping

/// What a ping said, from the query string or a JSON body.
#[derive(Debug, Clone, PartialEq)]
pub struct Ping {
    /// Its state (default OK).
    pub state: ServiceState,
    /// Its message (printable, at most 1,000 characters).
    pub message: String,
    /// A number to graph.
    pub value: Option<f64>,
}

/// The longest message kept.
pub const MESSAGE_LIMIT: usize = 1_000;

/// Reads a ping's fields (`status`, `msg` or `message`, `value`). A field
/// that is wrong is an error naming it; unknown fields are ignored (cron
/// one-liners add cache-busters).
pub fn read_ping(fields: &HashMap<String, String>) -> Result<Ping, ParamErrors> {
    let mut e = ParamErrors::new();
    let state = match fields.get("status").map(|s| s.trim().to_ascii_lowercase()) {
        None => ServiceState::Ok,
        Some(s) => match s.as_str() {
            "" | "ok" | "up" | "success" | "0" => ServiceState::Ok,
            "warning" | "warn" | "1" => ServiceState::Warning,
            "critical" | "crit" | "down" | "fail" | "failed" | "error" | "2" => ServiceState::Critical,
            "unknown" | "3" => ServiceState::Unknown,
            // Other exit codes: something went wrong.
            n if n.parse::<u8>().is_ok() => ServiceState::Critical,
            _ => {
                e.insert(
                    "status".to_owned(),
                    "Use ok, warning, critical, unknown or an exit code.".to_owned(),
                );
                ServiceState::Unknown
            }
        },
    };
    let raw = fields
        .get("msg")
        .or_else(|| fields.get("message"))
        .map_or("", String::as_str);
    let message = sentinel_probes::tcp::printable(raw.as_bytes(), MESSAGE_LIMIT);
    let value = match fields.get("value").map(|v| v.trim()) {
        None | Some("") => None,
        Some(v) => match v.parse::<f64>() {
            Ok(n) if n.is_finite() => Some(n),
            _ => {
                e.insert("value".to_owned(), "Enter a number.".to_owned());
                None
            }
        },
    };
    if e.is_empty() {
        Ok(Ping {
            state,
            message,
            value,
        })
    } else {
        Err(e)
    }
}

/// The output line and values for a ping.
pub fn ping_output(ping: &Ping, unit: &str) -> (String, Vec<Measured>) {
    let word = match ping.state {
        ServiceState::Ok => "OK",
        ServiceState::Warning => "WARNING",
        ServiceState::Critical => "CRITICAL",
        _ => "UNKNOWN",
    };
    let shown = match (ping.message.is_empty(), ping.value) {
        (true, None) => "Ping received".to_owned(),
        (true, Some(v)) => format!("Ping received, value {v}{}", spaced(unit)),
        (false, None) => ping.message.clone(),
        (false, Some(v)) => format!("{} (value {v}{})", ping.message, spaced(unit)),
    };
    let end = if shown.ends_with(['.', '!', '?']) { "" } else { "." };
    let values = ping
        .value
        .map(|v| Measured {
            metric: "value".to_owned(),
            instance: String::new(),
            kind: Kind::Gauge,
            unit: unit.to_owned(),
            value: Some(v),
            text: None,
        })
        .into_iter()
        .collect();
    (format!("{word}: {shown}{end}"), values)
}

fn spaced(unit: &str) -> String {
    if unit.is_empty() {
        String::new()
    } else {
        format!(" {unit}")
    }
}

/// What the stale sweep says when a push service is late.
pub fn late_output(quiet_for: i64, p: &PushParams) -> String {
    format!(
        "CRITICAL: No ping for {} (expected every {}, {} grace).",
        human(quiet_for),
        human(i64::try_from(p.period).unwrap_or(i64::MAX)),
        human(i64::try_from(p.grace).unwrap_or(i64::MAX))
    )
}

/// `90` -> `1 min 30 s`, `7200` -> `2 h`, `90000` -> `1 d 1 h`.
pub fn human(secs: i64) -> String {
    let s = secs.max(0);
    let (d, h, m, sec) = (s / 86_400, s % 86_400 / 3_600, s % 3_600 / 60, s % 60);
    let parts: Vec<String> = [(d, "d"), (h, "h"), (m, "min"), (sec, "s")]
        .iter()
        .filter(|(n, _)| *n > 0)
        .take(2)
        .map(|(n, u)| format!("{n} {u}"))
        .collect();
    if parts.is_empty() {
        "0 s".to_owned()
    } else {
        parts.join(" ")
    }
}

// ---------------------------------------------------------------------------
// Rate limits

/// Fixed one-minute windows per key.
#[derive(Debug)]
pub(crate) struct Windows<K> {
    limit: u32,
    map: HashMap<K, (Instant, u32)>,
}

impl<K: std::hash::Hash + Eq + Clone> Windows<K> {
    pub(crate) fn new(limit: u32) -> Self {
        Self {
            limit,
            map: HashMap::new(),
        }
    }

    /// Counts a hit; `Some(retry after)` when over the limit.
    pub(crate) fn hit(&mut self, key: &K, now: Instant) -> Option<Duration> {
        if self.map.len() > 50_000 {
            self.map
                .retain(|_, (start, _)| now.duration_since(*start) < WINDOW);
        }
        let entry = self.map.entry(key.clone()).or_insert((now, 0));
        if now.duration_since(entry.0) >= WINDOW {
            *entry = (now, 0);
        }
        entry.1 += 1;
        (entry.1 > self.limit).then(|| WINDOW.saturating_sub(now.duration_since(entry.0)))
    }
}

const WINDOW: Duration = Duration::from_secs(60);

/// Pings per service per minute.
pub const PINGS_PER_MINUTE: u32 = 30;
/// Unknown tokens per client address per minute.
pub const MISSES_PER_MINUTE: u32 = 20;

/// Where pings and the reports of agents go: the ingest pipeline and the rate
/// limits. Cheap to clone.
#[derive(Debug, Clone, Default)]
pub struct PushIntake {
    /// The pipeline; `None` where it is not running (some tests).
    pub ingest: Option<Ingest>,
    /// What agents report.
    pub reports: Reports,
    /// What agents are asked to do.
    pub calls: Calls,
    limits: Arc<Mutex<Limits>>,
}

#[derive(Debug)]
struct Limits {
    pings: Windows<i64>,
    misses: Windows<Option<IpAddr>>,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            pings: Windows::new(PINGS_PER_MINUTE),
            misses: Windows::new(MISSES_PER_MINUTE),
        }
    }
}

impl PushIntake {
    /// Feeding this pipeline.
    pub fn new(ingest: Ingest) -> Self {
        Self {
            ingest: Some(ingest),
            reports: Reports::default(),
            calls: Calls::default(),
            limits: Arc::default(),
        }
    }

    /// Whether `client` may try another token; `Some(retry after)` when it
    /// has sent too many unknown ones.
    pub fn miss_blocked(&self, client: Option<IpAddr>) -> Option<Duration> {
        let l = self.limits.lock().ok()?;
        let entry = l.misses.map.get(&client)?;
        let used = Instant::now().duration_since(entry.0);
        (entry.1 >= l.misses.limit && used < WINDOW).then(|| WINDOW.saturating_sub(used))
    }

    /// Counts an unknown token from `client`.
    pub fn miss(&self, client: Option<IpAddr>) {
        if let Ok(mut l) = self.limits.lock() {
            let _ = l.misses.hit(&client, Instant::now());
        }
    }

    /// Counts a ping for a service; `Some(retry after)` when over the limit.
    pub fn ping_limited(&self, service_id: i64) -> Option<Duration> {
        self.limits.lock().ok()?.pings.hit(&service_id, Instant::now())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn fields(list: &[(&str, &str)]) -> HashMap<String, String> {
        list.iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    #[test]
    fn tokens() -> Result<(), getrandom::Error> {
        let t = new_token()?;
        assert!(
            t.starts_with(TOKEN_PREFIX) && t.len() == TOKEN_PREFIX.len() + 43,
            "{t}"
        );
        assert_ne!(t, new_token()?);
        assert!(token_hash(&t).is_some());
        assert_eq!(token_hash("sntp_short"), None);
        assert_eq!(token_hash(&t.replace(TOKEN_PREFIX, "sntl_")), None);
        assert_eq!(
            token_hash(&format!("{TOKEN_PREFIX}{}", "a".repeat(42) + "/")),
            None
        );
        assert_eq!(path_for("sntp_x"), "/api/v2/push/sntp_x");
        Ok(())
    }

    #[test]
    fn settings() {
        let p = PushParams::parse(&json!({})).unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(
            (p.period, p.grace, p.unit.as_str(), p.deadline()),
            (3_600, 300, "", 3_900)
        );
        let p = PushParams::parse(&json!({"period_seconds": 86400, "grace_seconds": 3600, "unit": "GB"}))
            .unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!((p.period, p.grace, p.unit.as_str()), (86_400, 3_600, "GB"));
        let e = PushParams::parse(&json!({"period_seconds": 10, "grace_seconds": -1, "unit": 5, "x": 1}))
            .err()
            .unwrap_or_default();
        assert_eq!(e.len(), 4, "{e:?}");
        assert!(PushParams::parse(&json!([])).is_err());
    }

    #[test]
    fn pings() {
        let p = read_ping(&fields(&[])).unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(
            (p.state, p.message.as_str(), p.value),
            (ServiceState::Ok, "", None)
        );
        for (s, want) in [
            ("warning", ServiceState::Warning),
            ("DOWN", ServiceState::Critical),
            ("2", ServiceState::Critical),
            ("3", ServiceState::Unknown),
            ("127", ServiceState::Critical),
            ("0", ServiceState::Ok),
        ] {
            assert_eq!(
                read_ping(&fields(&[("status", s)])).map(|p| p.state),
                Ok(want),
                "{s}"
            );
        }
        let p = read_ping(&fields(&[("msg", "Backup done\u{1b}[31m"), ("value", "12.5")]))
            .unwrap_or_else(|e| panic!("{e:?}"));
        assert!(!p.message.contains('\u{1b}'), "{}", p.message);
        assert_eq!(p.value, Some(12.5));
        let e = read_ping(&fields(&[("status", "great"), ("value", "NaN")]))
            .err()
            .unwrap_or_default();
        assert!(e.contains_key("status") && e.contains_key("value"), "{e:?}");
        let long = read_ping(&fields(&[("message", &"x".repeat(5000))])).unwrap_or_else(|e| panic!("{e:?}"));
        assert!(long.message.chars().count() <= MESSAGE_LIMIT + 3);
    }

    #[test]
    fn outputs() {
        let ping = |state, message: &str, value| Ping {
            state,
            message: message.to_owned(),
            value,
        };
        assert_eq!(
            ping_output(&ping(ServiceState::Ok, "", None), "").0,
            "OK: Ping received."
        );
        let (out, values) = ping_output(&ping(ServiceState::Warning, "Backup slow", Some(41.0)), "GB");
        assert_eq!(out, "WARNING: Backup slow (value 41 GB).");
        assert_eq!(
            (values[0].metric.as_str(), values[0].unit.as_str()),
            ("value", "GB")
        );
        assert_eq!(
            ping_output(&ping(ServiceState::Critical, "Failed!", None), "").0,
            "CRITICAL: Failed!"
        );
        let p = PushParams::parse(&json!({})).unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(
            late_output(4_000, &p),
            "CRITICAL: No ping for 1 h 6 min (expected every 1 h, 5 min grace)."
        );
        assert_eq!(human(0), "0 s");
        assert_eq!(human(90_061), "1 d 1 h");
    }

    #[test]
    fn rate_limits() {
        let intake = PushIntake::default();
        for _ in 0..PINGS_PER_MINUTE {
            assert_eq!(intake.ping_limited(7), None);
        }
        assert!(intake.ping_limited(7).is_some());
        assert_eq!(intake.ping_limited(8), None, "per service");
        let ip: Option<IpAddr> = "192.0.2.7".parse().ok();
        for _ in 0..MISSES_PER_MINUTE {
            assert_eq!(intake.miss_blocked(ip), None);
            intake.miss(ip);
        }
        assert!(intake.miss_blocked(ip).is_some());
        assert_eq!(intake.miss_blocked("192.0.2.8".parse().ok()), None);
    }
}
