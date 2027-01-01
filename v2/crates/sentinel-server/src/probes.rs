//! The probes this server runs, as scheduler [`Probe`]s: they read the
//! service's `params`, run a `sentinel_probes` check, and turn the report
//! into a state, an output line and measured values. Task D5: ICMP and TCP;
//! D6a: HTTP(S); D6b: TLS certificates; D6c: sign-in for HTTP(S); D7a: DNS;
//! D7b: domain expiry.
//! Developer notes: `v2/docs/dev/probes.md`; user-facing:
//! `v2/help/ping-and-port-checks.md`, `v2/help/website-checks.md`,
//! `v2/help/certificate-checks.md`, `v2/help/dns-checks.md`,
//! `v2/help/domain-expiry.md`.

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use regex::{Regex, RegexBuilder};
use secrecy::ExposeSecret;
use sentinel_probes::cert::{self, CertOptions, CertReport, Trust};
use sentinel_probes::dns::{self, DnsQuery, DnsReport, ServerSerial};
use sentinel_probes::domain::{self, DomainClient, DomainReport};
use sentinel_probes::http::{self, ClientIdentity, HttpAuth, HttpClient, HttpError, HttpReport, HttpRequest};
use sentinel_probes::icmp::{PingOptions, PingReport, Pinger};
use sentinel_probes::tcp::{self, TcpOptions, TcpReport};
use sentinel_profiles::format::{Limits, Pair};
use sentinel_state::threshold::{Memory, Sample};
use sentinel_state::{ServiceState, Timestamp};
use sentinel_store::metrics::Kind;
use serde_json::Value;
use zeroize::Zeroizing;

use crate::ingest::Measured;
use crate::scheduler::{CheckId, CheckSpec, Probe, ProbeFuture, ProbeKind, ProbeOutput, Probes};
use crate::secrets::KeyRing;

/// Every probe this build has; `keys` opens services' sealed secrets.
pub fn all(keys: Arc<KeyRing>) -> Probes {
    let mut p = Probes::default();
    p.register(ProbeKind::Icmp, Arc::new(Icmp::default()))
        .register(ProbeKind::Tcp, Arc::new(Tcp))
        .register(ProbeKind::Http, Arc::new(Http::new(keys)))
        .register(ProbeKind::Tls, Arc::new(Tls))
        .register(ProbeKind::Dns, Arc::new(Dns))
        .register(ProbeKind::Domain, Arc::new(Domain::new()))
        .register(ProbeKind::Date, Arc::new(DateLeft))
        .register(ProbeKind::Latency, Arc::new(Latency::default()))
        .register(
            ProbeKind::Vendor,
            Arc::new(crate::outside::check::Vendor::default()),
        );
    p
}

/// Field errors in a service's params (field -> message).
pub type ParamErrors = BTreeMap<String, String>;

fn ms(v: f64) -> Measured {
    Measured {
        metric: String::new(),
        instance: String::new(),
        kind: Kind::Gauge,
        unit: "ms".to_owned(),
        value: Some((v * 1000.0).round() / 1000.0),
        text: None,
    }
}

fn named(metric: &str, mut m: Measured) -> Measured {
    metric.clone_into(&mut m.metric);
    m
}

/// `1.234` -> `"1.2"`, `123.4` -> `"123"`.
pub fn short(ms: f64) -> String {
    if ms < 10.0 {
        format!("{ms:.1}")
    } else {
        format!("{ms:.0}")
    }
}

fn int(params: &Value, key: &str, min: u64, max: u64, default: u64, errors: &mut ParamErrors) -> u64 {
    match params.get(key) {
        None | Some(Value::Null) => default,
        Some(v) => match v.as_u64() {
            Some(n) if (min..=max).contains(&n) => n,
            _ => {
                errors.insert(
                    key.to_owned(),
                    format!("Enter a whole number from {min} to {max}."),
                );
                default
            }
        },
    }
}

pub(crate) fn text(params: &Value, key: &str, max: usize, errors: &mut ParamErrors) -> Option<String> {
    match params.get(key) {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) if s.is_empty() => None,
        Some(Value::String(s)) if s.chars().count() <= max => Some(s.clone()),
        Some(Value::String(_)) => {
            errors.insert(key.to_owned(), format!("At most {max} characters."));
            None
        }
        Some(_) => {
            errors.insert(key.to_owned(), "Enter text.".to_owned());
            None
        }
    }
}

pub(crate) fn flag(params: &Value, key: &str, default: bool, errors: &mut ParamErrors) -> bool {
    match params.get(key) {
        None | Some(Value::Null) => default,
        Some(Value::Bool(b)) => *b,
        Some(_) => {
            errors.insert(key.to_owned(), "Enter true or false.".to_owned());
            default
        }
    }
}

pub(crate) fn unknown_keys(params: &Value, known: &[&str], errors: &mut ParamErrors) {
    if let Some(map) = params.as_object() {
        for k in map.keys() {
            if !known.contains(&k.as_str()) {
                errors.insert(k.clone(), "Not a setting of this check.".to_owned());
            }
        }
    } else {
        errors.insert(String::new(), "Settings must be an object.".to_owned());
    }
}

// ---------------------------------------------------------------------------
// Ping

/// Ping settings (`services.params` of an `icmp` service).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PingParams {
    /// Echo requests per check (1 to 20, default 5).
    pub count: u8,
    /// Wait for each reply (100 to 10,000 ms, default 1,000).
    pub timeout_ms: u64,
    /// Average round trip for WARNING (ms, default 100).
    pub warn_rtt_ms: u64,
    /// Average round trip for CRITICAL (ms, default 500).
    pub crit_rtt_ms: u64,
    /// Loss for WARNING (%, default 20).
    pub warn_loss_pct: u64,
    /// Loss for CRITICAL (%, default 60).
    pub crit_loss_pct: u64,
}

impl PingParams {
    /// Reads and checks the settings; unset ones take their defaults.
    pub fn parse(params: &Value) -> Result<Self, ParamErrors> {
        let mut e = ParamErrors::new();
        unknown_keys(
            params,
            &[
                "count",
                "timeout_ms",
                "warn_rtt_ms",
                "crit_rtt_ms",
                "warn_loss_pct",
                "crit_loss_pct",
            ],
            &mut e,
        );
        let p = Self {
            count: u8::try_from(int(params, "count", 1, 20, 5, &mut e)).unwrap_or(5),
            timeout_ms: int(params, "timeout_ms", 100, 10_000, 1_000, &mut e),
            warn_rtt_ms: int(params, "warn_rtt_ms", 1, 60_000, 100, &mut e),
            crit_rtt_ms: int(params, "crit_rtt_ms", 1, 60_000, 500, &mut e),
            warn_loss_pct: int(params, "warn_loss_pct", 0, 100, 20, &mut e),
            crit_loss_pct: int(params, "crit_loss_pct", 0, 100, 60, &mut e),
        };
        if p.warn_rtt_ms > p.crit_rtt_ms {
            e.insert(
                "warn_rtt_ms".to_owned(),
                "Must not be above the critical time.".to_owned(),
            );
        }
        if p.warn_loss_pct > p.crit_loss_pct {
            e.insert(
                "warn_loss_pct".to_owned(),
                "Must not be above the critical loss.".to_owned(),
            );
        }
        if e.is_empty() { Ok(p) } else { Err(e) }
    }

    /// Ping options that finish within `limit`.
    pub fn options(&self, limit: Duration) -> PingOptions {
        let mut o = PingOptions {
            count: self.count,
            timeout: Duration::from_millis(self.timeout_ms),
            ..PingOptions::default()
        };
        let budget = limit.saturating_sub(Duration::from_millis(200));
        if o.longest() > budget {
            let gaps = o.gap * u32::from(o.count.saturating_sub(1));
            o.timeout = budget.saturating_sub(gaps).max(Duration::from_millis(100));
        }
        o
    }

    /// Judges a report. A host check only cares whether anything answered.
    pub fn judge(&self, r: &PingReport, host_check: bool) -> ProbeOutput {
        let loss = r.loss_pct();
        let stats = match (r.avg(), r.min(), r.max()) {
            (Some(avg), Some(min), Some(max)) => {
                let mut s = format!(
                    "{} of {} replies, round trip {} ms ({} to {} ms)",
                    r.received,
                    r.sent,
                    short(avg),
                    short(min),
                    short(max)
                );
                if let Some(j) = r.jitter() {
                    s.push_str(&format!(", jitter {} ms", short(j)));
                }
                s
            }
            _ => format!("no replies from {} ({} sent)", r.address, r.sent),
        };
        let mut values = vec![Measured {
            unit: "%".to_owned(),
            value: Some(loss),
            ..named("loss", ms(0.0))
        }];
        for (name, v) in [
            ("rtt_avg", r.avg()),
            ("rtt_min", r.min()),
            ("rtt_max", r.max()),
            ("jitter", r.jitter()),
        ] {
            if let Some(v) = v {
                values.push(named(name, ms(v)));
            }
        }
        let avg = r.avg().unwrap_or(f64::INFINITY);
        let (state, why) = if r.received == 0 {
            (ServiceState::Critical, String::new())
        } else if host_check {
            (ServiceState::Ok, String::new())
        } else if loss >= self.crit_loss_pct as f64 {
            (
                ServiceState::Critical,
                format!("{loss:.0}% loss (limit {}%). ", self.crit_loss_pct),
            )
        } else if avg >= self.crit_rtt_ms as f64 {
            (
                ServiceState::Critical,
                format!("Round trip {} ms (limit {} ms). ", short(avg), self.crit_rtt_ms),
            )
        } else if loss >= self.warn_loss_pct as f64 && self.warn_loss_pct > 0 {
            (
                ServiceState::Warning,
                format!("{loss:.0}% loss (limit {}%). ", self.warn_loss_pct),
            )
        } else if avg >= self.warn_rtt_ms as f64 {
            (
                ServiceState::Warning,
                format!("Round trip {} ms (limit {} ms). ", short(avg), self.warn_rtt_ms),
            )
        } else {
            (ServiceState::Ok, String::new())
        };
        ProbeOutput {
            state,
            output: format!("{}: {why}{}{}", word(state), capitalize(&stats), "."),
            values,
        }
    }
}

pub(crate) fn word(s: ServiceState) -> &'static str {
    match s {
        ServiceState::Ok => "OK",
        ServiceState::Warning => "WARNING",
        ServiceState::Critical => "CRITICAL",
        ServiceState::Unknown => "UNKNOWN",
        ServiceState::Pending => "PENDING",
    }
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
        .unwrap_or_default()
}

pub(crate) fn unknown(why: impl Into<String>) -> ProbeOutput {
    ProbeOutput::new(ServiceState::Unknown, format!("UNKNOWN: {}", why.into()))
}

pub(crate) fn bad_params(errors: &ParamErrors) -> ProbeOutput {
    let list: Vec<String> = errors
        .iter()
        .map(|(k, v)| {
            if k.is_empty() {
                v.clone()
            } else {
                format!("{k}: {v}")
            }
        })
        .collect();
    unknown(format!(
        "The check's settings are not valid ({}).",
        list.join("; ")
    ))
}

/// The ICMP probe.
#[derive(Debug, Default)]
pub struct Icmp {
    pinger: Arc<Pinger>,
}

impl Probe for Icmp {
    fn run(&self, spec: &CheckSpec, timeout: Duration) -> ProbeFuture {
        let pinger = self.pinger.clone();
        let spec = spec.clone();
        Box::pin(async move {
            let host_check = spec.service.is_empty();
            // The host check uses the defaults; its params hold nothing.
            let params = if host_check {
                PingParams::parse(&Value::Object(serde_json::Map::new()))
            } else {
                PingParams::parse(&spec.params)
            };
            let params = match params {
                Ok(p) => p,
                Err(e) => return bad_params(&e),
            };
            let Some(target) = spec.target.as_deref() else {
                return unknown("The host has no address or DNS name to ping.");
            };
            let address = match sentinel_probes::resolve(target, Duration::from_secs(5).min(timeout)).await {
                Ok(a) => a,
                Err(e) => return ProbeOutput::new(ServiceState::Critical, format!("CRITICAL: {e}.")),
            };
            match pinger.ping(address, params.options(timeout)).await {
                Ok(r) => params.judge(&r, host_check),
                // No permission or no socket: Sentinel cannot tell.
                Err(e) => unknown(e.to_string()),
            }
        })
    }
}

// ---------------------------------------------------------------------------
// Latency

/// Pings in a run of a latency check, and the time from one to the next:
/// they fill most of a minute, so a short break is not missed.
const LATENCY_PINGS: u8 = 20;
const LATENCY_GAP: Duration = Duration::from_millis(2500);
/// An answer that takes longer counts as lost.
const LATENCY_WAIT: Duration = Duration::from_secs(2);

/// Settings of a `latency` service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LatencyParams {
    /// Whom to ask when it is not the host itself: the router of a provider,
    /// seen from the firewall in front of it.
    pub target: Option<String>,
    /// The circuit it shows.
    pub circuit: Option<i64>,
    /// Typical round trip for WARNING (ms, default 100).
    pub warn_rtt_ms: u64,
    /// Typical round trip for CRITICAL (ms, default 500).
    pub crit_rtt_ms: u64,
    /// Loss for WARNING (%, default 10).
    pub warn_loss_pct: u64,
    /// Loss for CRITICAL (%, default 50).
    pub crit_loss_pct: u64,
}

impl LatencyParams {
    /// Reads and checks the settings.
    pub fn parse(params: &Value) -> Result<Self, ParamErrors> {
        let mut e = ParamErrors::new();
        unknown_keys(
            params,
            &[
                "target",
                "circuit",
                "warn_rtt_ms",
                "crit_rtt_ms",
                "warn_loss_pct",
                "crit_loss_pct",
            ],
            &mut e,
        );
        let target = text(params, "target", 253, &mut e).map(|t| t.trim().to_lowercase());
        if let Some(t) = &target {
            let known = match t.parse::<std::net::IpAddr>() {
                Ok(ip) => !crate::tools::targets::never(ip),
                Err(_) => crate::hosts::dns_name(Some(t)).is_ok_and(|n| n.is_some()),
            };
            if !known {
                e.insert("target".to_owned(), "Enter an address or a DNS name.".to_owned());
            }
        }
        let circuit = params.get("circuit").filter(|v| !v.is_null()).map(|v| {
            v.as_i64().filter(|id| *id > 0).unwrap_or_else(|| {
                e.insert("circuit".to_owned(), "Choose a circuit.".to_owned());
                0
            })
        });
        let p = Self {
            target,
            circuit,
            warn_rtt_ms: int(params, "warn_rtt_ms", 1, 2_000, 100, &mut e),
            crit_rtt_ms: int(params, "crit_rtt_ms", 1, 2_000, 500, &mut e),
            warn_loss_pct: int(params, "warn_loss_pct", 1, 100, 10, &mut e),
            crit_loss_pct: int(params, "crit_loss_pct", 1, 100, 50, &mut e),
        };
        if p.warn_rtt_ms > p.crit_rtt_ms {
            e.insert(
                "warn_rtt_ms".to_owned(),
                "Must not be above the critical time.".to_owned(),
            );
        }
        if p.warn_loss_pct > p.crit_loss_pct {
            e.insert(
                "warn_loss_pct".to_owned(),
                "Must not be above the critical loss.".to_owned(),
            );
        }
        if e.is_empty() { Ok(p) } else { Err(e) }
    }

    /// Judges the pings of a minute, and boils them down to five numbers.
    pub fn judge(&self, r: &PingReport) -> ProbeOutput {
        let loss = r.loss_pct();
        let mut values = vec![Measured {
            unit: "%".to_owned(),
            value: Some(loss),
            ..named("loss", ms(0.0))
        }];
        for (name, v) in [
            ("rtt_median", r.median()),
            ("rtt_min", r.min()),
            ("rtt_max", r.max()),
            ("jitter", r.jitter()),
        ] {
            if let Some(v) = v {
                values.push(named(name, ms(v)));
            }
        }
        let (Some(typical), Some(best), Some(worst)) = (r.median(), r.min(), r.max()) else {
            return ProbeOutput {
                state: ServiceState::Critical,
                output: format!("CRITICAL: No answer from {} to {} pings.", r.address, r.sent),
                values,
            };
        };
        #[expect(clippy::cast_precision_loss, reason = "small limits")]
        let over = |limit: u64, v: f64| v >= limit as f64;
        let lost = |limit: u64| format!("{loss:.0}% lost (limit {limit}%). ");
        let slow = |limit: u64| format!("{} ms is slow (limit {limit} ms). ", short(typical));
        let (state, why) = if over(self.crit_loss_pct, loss) {
            (ServiceState::Critical, lost(self.crit_loss_pct))
        } else if over(self.crit_rtt_ms, typical) {
            (ServiceState::Critical, slow(self.crit_rtt_ms))
        } else if over(self.warn_loss_pct, loss) {
            (ServiceState::Warning, lost(self.warn_loss_pct))
        } else if over(self.warn_rtt_ms, typical) {
            (ServiceState::Warning, slow(self.warn_rtt_ms))
        } else {
            (ServiceState::Ok, String::new())
        };
        ProbeOutput {
            state,
            output: format!(
                "{}: {why}Typically {} ms ({} to {} ms), {} of {} answered.",
                word(state),
                short(typical),
                short(best),
                short(worst),
                r.received,
                r.sent
            ),
            values,
        }
    }
}

/// Pings a target all through the minute.
#[derive(Debug, Default)]
pub struct Latency {
    pinger: Arc<Pinger>,
}

impl Probe for Latency {
    fn run(&self, spec: &CheckSpec, timeout: Duration) -> ProbeFuture {
        let pinger = self.pinger.clone();
        let spec = spec.clone();
        Box::pin(async move {
            let params = match LatencyParams::parse(&spec.params) {
                Ok(p) => p,
                Err(e) => return bad_params(&e),
            };
            let Some(target) = params.target.as_deref().or(spec.target.as_deref()) else {
                return unknown("The host has no address or DNS name to ping.");
            };
            let address = match sentinel_probes::resolve(target, Duration::from_secs(5).min(timeout)).await {
                Ok(a) => a,
                Err(e) => return ProbeOutput::new(ServiceState::Critical, format!("CRITICAL: {e}.")),
            };
            let options = PingOptions {
                count: LATENCY_PINGS,
                gap: LATENCY_GAP,
                timeout: LATENCY_WAIT,
                ..PingOptions::default()
            };
            match pinger.ping(address, options).await {
                Ok(r) => params.judge(&r),
                Err(e) => unknown(e.to_string()),
            }
        })
    }
}

// ---------------------------------------------------------------------------
// TCP

/// TCP settings (`services.params` of a `tcp` service; the host TCP check
/// has only `port`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TcpParams {
    /// Port (required).
    pub port: u16,
    /// Text to send after connecting.
    pub send: Option<String>,
    /// Text the answer must contain.
    pub expect: Option<String>,
    /// Start TLS after connecting.
    pub tls: bool,
    /// Check the certificate (default on).
    pub tls_verify: bool,
    /// Name for TLS, if not the host's DNS name.
    pub server_name: Option<String>,
    /// Connect time for WARNING (ms).
    pub warn_ms: Option<u64>,
    /// Connect time for CRITICAL (ms).
    pub crit_ms: Option<u64>,
}

impl TcpParams {
    /// Reads and checks the settings.
    pub fn parse(params: &Value) -> Result<Self, ParamErrors> {
        let mut e = ParamErrors::new();
        unknown_keys(
            params,
            &[
                "port",
                "send",
                "expect",
                "tls",
                "tls_verify",
                "server_name",
                "warn_ms",
                "crit_ms",
            ],
            &mut e,
        );
        let port = match params.get("port").and_then(Value::as_u64) {
            Some(p) if (1..=65535).contains(&p) => u16::try_from(p).unwrap_or(0),
            _ => {
                e.insert("port".to_owned(), "Enter a port from 1 to 65535.".to_owned());
                0
            }
        };
        let opt = |key: &str, e: &mut ParamErrors| {
            params
                .get(key)
                .filter(|v| !v.is_null())
                .map(|_| int(params, key, 1, 60_000, 0, e))
        };
        let p = Self {
            port,
            send: text(params, "send", 1000, &mut e),
            expect: text(params, "expect", 200, &mut e),
            tls: flag(params, "tls", false, &mut e),
            tls_verify: flag(params, "tls_verify", true, &mut e),
            server_name: text(params, "server_name", 253, &mut e),
            warn_ms: opt("warn_ms", &mut e),
            crit_ms: opt("crit_ms", &mut e),
        };
        if let (Some(w), Some(c)) = (p.warn_ms, p.crit_ms)
            && w > c
        {
            e.insert(
                "warn_ms".to_owned(),
                "Must not be above the critical time.".to_owned(),
            );
        }
        if e.is_empty() { Ok(p) } else { Err(e) }
    }

    fn options(&self, limit: Duration) -> TcpOptions {
        TcpOptions {
            port: self.port,
            timeout: limit
                .saturating_sub(Duration::from_millis(200))
                .max(Duration::from_millis(500)),
            tls: self.tls,
            tls_verify: self.tls_verify,
            server_name: self.server_name.clone(),
            send: self.send.clone(),
            expect: self.expect.clone(),
        }
    }

    /// Judges a report.
    pub fn judge(&self, r: &TcpReport) -> ProbeOutput {
        let mut values = vec![named("connect_time", ms(r.connect_ms))];
        let mut said = format!("Port {} answered in {} ms", self.port, short(r.connect_ms));
        if let Some(t) = r.tls_ms {
            values.push(named("tls_time", ms(t)));
            said.push_str(&format!(", TLS in {} ms", short(t)));
        }
        if let Some(t) = r.response_ms {
            values.push(named("response_time", ms(t)));
        }
        if r.expect_found == Some(false) {
            let expect = self.expect.as_deref().unwrap_or_default();
            let answer = if r.answer.is_empty() {
                "nothing came back".to_owned()
            } else {
                format!("it said \"{}\"", r.answer)
            };
            return ProbeOutput {
                state: ServiceState::Critical,
                output: format!("CRITICAL: {said}, but \"{expect}\" was not in the answer ({answer})."),
                values,
            };
        }
        let (state, why) = match (self.crit_ms, self.warn_ms) {
            (Some(c), _) if r.connect_ms >= c as f64 => (ServiceState::Critical, format!(" (limit {c} ms)")),
            (_, Some(w)) if r.connect_ms >= w as f64 => (ServiceState::Warning, format!(" (limit {w} ms)")),
            _ => (ServiceState::Ok, String::new()),
        };
        ProbeOutput {
            state,
            output: format!("{}: {said}{why}.", word(state)),
            values,
        }
    }
}

/// The TCP probe.
#[derive(Debug, Default)]
pub struct Tcp;

impl Probe for Tcp {
    fn run(&self, spec: &CheckSpec, timeout: Duration) -> ProbeFuture {
        let spec = spec.clone();
        Box::pin(async move {
            let params = match TcpParams::parse(&spec.params) {
                Ok(p) => p,
                Err(e) => return bad_params(&e),
            };
            let Some(target) = spec.target.as_deref() else {
                return unknown("The host has no address or DNS name to connect to.");
            };
            let address = match sentinel_probes::resolve(target, Duration::from_secs(5).min(timeout)).await {
                Ok(a) => a,
                Err(e) => return ProbeOutput::new(ServiceState::Critical, format!("CRITICAL: {e}.")),
            };
            let name = target.parse::<std::net::IpAddr>().is_err().then_some(target);
            match tcp::check(address, name, &params.options(timeout)).await {
                Ok(r) => params.judge(&r),
                // Refused, timed out, TLS or network error: the port is not
                // usable.
                Err(e) => ProbeOutput::new(ServiceState::Critical, format!("CRITICAL: {e}")),
            }
        })
    }
}

// ---------------------------------------------------------------------------
// HTTP(S)

/// Header names that carry secrets. They are refused in plain settings so
/// a password or token never sits unsealed in `services.params`.
pub(crate) fn secret_header(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    matches!(n.as_str(), "authorization" | "proxy-authorization" | "cookie")
        || [
            "token", "secret", "password", "passwd", "api-key", "apikey", "auth",
        ]
        .iter()
        .any(|w| n.contains(w))
}

/// Accepted status codes, as ranges (`"200-299,301"`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusCodes(Vec<(u16, u16)>);

impl StatusCodes {
    /// Reads `"200-399"`, `"200,204"`, `"2xx,301"`; codes 100 to 599.
    pub fn parse(s: &str) -> Option<Self> {
        let mut out = Vec::new();
        for part in s.split(',').map(str::trim).filter(|p| !p.is_empty()) {
            let code = |t: &str| t.trim().parse::<u16>().ok().filter(|c| (100..=599).contains(c));
            let range = if let Some(d) = part.strip_suffix("xx").or_else(|| part.strip_suffix("XX")) {
                let d = d.parse::<u16>().ok().filter(|d| (1..=5).contains(d))?;
                (d * 100, d * 100 + 99)
            } else if let Some((a, b)) = part.split_once('-') {
                let (a, b) = (code(a)?, code(b)?);
                if a > b {
                    return None;
                }
                (a, b)
            } else {
                let c = code(part)?;
                (c, c)
            };
            out.push(range);
        }
        (!out.is_empty() && out.len() <= 20).then_some(Self(out))
    }

    /// The code is accepted.
    pub fn accepts(&self, code: u16) -> bool {
        self.0.iter().any(|(a, b)| (*a..=*b).contains(&code))
    }
}

impl std::fmt::Display for StatusCodes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let parts: Vec<String> = self
            .0
            .iter()
            .map(|(a, b)| if a == b { a.to_string() } else { format!("{a}-{b}") })
            .collect();
        f.write_str(&parts.join(","))
    }
}

/// Website settings (`services.params` of an `http` service).
#[derive(Debug, Clone)]
pub struct HttpParams {
    /// Full `http(s)://` URL, or a path (`/health`) on the host's own name
    /// over HTTPS.
    pub url: String,
    /// Method (default GET).
    pub method: String,
    /// Extra headers (no secrets: see [`secret_header`]).
    pub headers: Vec<(String, String)>,
    /// Request body.
    pub body: Option<String>,
    /// Follow redirects (default on).
    pub follow_redirects: bool,
    /// Check the certificate (default on).
    pub tls_verify: bool,
    /// Accepted status codes (default 200-399).
    pub status_codes: StatusCodes,
    /// Text that must be on the page (case-sensitive).
    pub keyword: Option<String>,
    /// Text that must NOT be on the page (case-sensitive).
    pub keyword_absent: Option<String>,
    /// Where to look in a JSON answer (`data.status`).
    pub json_path: Option<String>,
    /// What must be there (compared as text).
    pub json_equals: Option<String>,
    /// Response time for WARNING (ms).
    pub warn_ms: Option<u64>,
    /// Response time for CRITICAL (ms).
    pub crit_ms: Option<u64>,
    /// Sign-in: none, basic (user name + sealed `password`) or bearer
    /// (sealed `token`).
    pub auth: HttpAuthKind,
    /// User name for basic sign-in.
    pub username: Option<String>,
    /// Client certificate (PEM); its key is the sealed `client_key`.
    pub client_cert: Option<String>,
    /// Finds a number on the page: its first group, or all of it. Without
    /// one, what is at `json_path` counts when it is a number.
    pub value_pattern: Option<Regex>,
    /// Unit of that number.
    pub value_unit: String,
    /// When that number is a problem.
    pub value_limits: Limits,
}

/// The fields of [`HttpParams::value_limits`].
const VALUE_LEVELS: [&str; 4] = [
    "value_warn_high",
    "value_crit_high",
    "value_warn_low",
    "value_crit_low",
];

/// Reads the limits of a number on a page.
fn value_limits(params: &Value, e: &mut ParamErrors) -> Limits {
    let mut all = [None; 4];
    for (level, key) in all.iter_mut().zip(VALUE_LEVELS) {
        match params.get(key) {
            None | Some(Value::Null) => {}
            Some(v) => {
                *level = v.as_f64().filter(|n| n.is_finite());
                if level.is_none() {
                    e.insert(key.to_owned(), "Enter a number.".to_owned());
                }
            }
        }
    }
    let [warn_high, crit_high, warn_low, crit_low] = all;
    let mut say = |key: &str, why: &str| {
        e.entry(key.to_owned()).or_insert_with(|| why.to_owned());
    };
    if matches!((warn_high, crit_high), (Some(w), Some(c)) if w > c) {
        say("value_crit_high", "It must be higher than the one for a warning.");
    }
    if matches!((warn_low, crit_low), (Some(w), Some(c)) if w < c) {
        say("value_crit_low", "It must be lower than the one for a warning.");
    }
    let high = [warn_high, crit_high].into_iter().flatten().reduce(f64::min);
    let low = [warn_low, crit_low].into_iter().flatten().reduce(f64::max);
    if matches!((low, high), (Some(l), Some(h)) if l >= h) {
        let key = if warn_low.is_some() {
            "value_warn_low"
        } else {
            "value_crit_low"
        };
        say(key, "Every value would be a problem.");
    }
    let pair = |warning: Option<f64>, critical: Option<f64>| {
        (warning.is_some() || critical.is_some()).then_some(Pair {
            warning,
            critical,
            ok: None,
        })
    };
    Limits {
        high: pair(warn_high, crit_high),
        low: pair(warn_low, crit_low),
        ..Limits::default()
    }
}

/// `1,234.5` is a number too.
fn number_in(text: &str) -> Option<f64> {
    let text = text.trim().replace(',', "");
    text.parse().ok().filter(|n: &f64| n.is_finite())
}

/// How a website check signs in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HttpAuthKind {
    /// No sign-in.
    None,
    /// User name and password.
    Basic,
    /// A token.
    Bearer,
}

impl HttpParams {
    /// The sealed secrets these settings use (field names).
    pub fn secrets_needed(&self) -> Vec<&'static str> {
        let mut out = Vec::new();
        match self.auth {
            HttpAuthKind::Basic => out.push("password"),
            HttpAuthKind::Bearer => out.push("token"),
            HttpAuthKind::None => {}
        }
        if self.client_cert.is_some() {
            out.push("client_key");
        }
        out
    }
}

/// Secrets a website check can hold.
pub const HTTP_SECRETS: [&str; 3] = ["password", "token", "client_key"];

const METHODS: [&str; 7] = ["GET", "HEAD", "POST", "PUT", "PATCH", "DELETE", "OPTIONS"];

impl HttpParams {
    /// Reads and checks the settings.
    pub fn parse(params: &Value) -> Result<Self, ParamErrors> {
        let mut e = ParamErrors::new();
        unknown_keys(
            params,
            &[
                "url",
                "method",
                "headers",
                "body",
                "follow_redirects",
                "tls_verify",
                "status_codes",
                "keyword",
                "keyword_absent",
                "json_path",
                "json_equals",
                "warn_ms",
                "crit_ms",
                "auth",
                "username",
                "client_cert",
                "value_pattern",
                "value_unit",
                VALUE_LEVELS[0],
                VALUE_LEVELS[1],
                VALUE_LEVELS[2],
                VALUE_LEVELS[3],
            ],
            &mut e,
        );
        let url = match text(params, "url", 2000, &mut e) {
            Some(u) if u.starts_with('/') => u,
            Some(u) => match reqwest::Url::parse(&u) {
                Ok(p) if matches!(p.scheme(), "http" | "https") && p.host_str().is_some() => {
                    if p.username().is_empty() && p.password().is_none() {
                        u
                    } else {
                        e.insert(
                            "url".to_owned(),
                            "Leave the user name and password out of the URL.".to_owned(),
                        );
                        String::new()
                    }
                }
                _ => {
                    e.insert(
                        "url".to_owned(),
                        "Enter a URL that starts with http:// or https://, or a path such as /health."
                            .to_owned(),
                    );
                    String::new()
                }
            },
            None => {
                if !e.contains_key("url") {
                    e.insert("url".to_owned(), "Enter the address to check.".to_owned());
                }
                String::new()
            }
        };
        let method = text(params, "method", 10, &mut e)
            .map(|m| m.to_ascii_uppercase())
            .unwrap_or_else(|| "GET".to_owned());
        if !METHODS.contains(&method.as_str()) {
            e.insert("method".to_owned(), format!("Use one of {}.", METHODS.join(", ")));
        }
        let mut headers = Vec::new();
        match params.get("headers") {
            None | Some(Value::Null) => {}
            Some(Value::Object(map)) if map.len() <= 20 => {
                for (k, v) in map {
                    let value = v.as_str().unwrap_or_default();
                    let ok_name = !k.is_empty()
                        && k.len() <= 100
                        && k.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b));
                    if !ok_name || !v.is_string() || value.len() > 1000 || value.chars().any(char::is_control)
                    {
                        e.insert(format!("headers.{k}"), "Not a valid header.".to_owned());
                    } else if secret_header(k) {
                        e.insert(
                            format!("headers.{k}"),
                            "Secrets can't go in plain headers. Use the check's sign-in settings.".to_owned(),
                        );
                    } else {
                        headers.push((k.clone(), value.to_owned()));
                    }
                }
            }
            Some(_) => {
                e.insert(
                    "headers".to_owned(),
                    "Enter up to 20 name and value pairs.".to_owned(),
                );
            }
        }
        let status_codes = match text(params, "status_codes", 200, &mut e) {
            None => StatusCodes(vec![(200, 399)]),
            Some(s) => StatusCodes::parse(&s).unwrap_or_else(|| {
                e.insert(
                    "status_codes".to_owned(),
                    "Enter codes or ranges from 100 to 599, such as 200-299,301 or 2xx.".to_owned(),
                );
                StatusCodes(vec![(200, 399)])
            }),
        };
        let opt = |key: &str, e: &mut ParamErrors| {
            params
                .get(key)
                .filter(|v| !v.is_null())
                .map(|_| int(params, key, 1, 120_000, 0, e))
        };
        let p = Self {
            url,
            method,
            headers,
            body: text(params, "body", 10_000, &mut e),
            follow_redirects: flag(params, "follow_redirects", true, &mut e),
            tls_verify: flag(params, "tls_verify", true, &mut e),
            status_codes,
            keyword: text(params, "keyword", 200, &mut e),
            keyword_absent: text(params, "keyword_absent", 200, &mut e),
            json_path: text(params, "json_path", 200, &mut e),
            json_equals: text(params, "json_equals", 200, &mut e),
            warn_ms: opt("warn_ms", &mut e),
            crit_ms: opt("crit_ms", &mut e),
            auth: match text(params, "auth", 10, &mut e).as_deref() {
                None | Some("none") => HttpAuthKind::None,
                Some("basic") => HttpAuthKind::Basic,
                Some("bearer") => HttpAuthKind::Bearer,
                Some(_) => {
                    e.insert("auth".to_owned(), "Use none, basic or bearer.".to_owned());
                    HttpAuthKind::None
                }
            },
            username: text(params, "username", 200, &mut e),
            client_cert: text(params, "client_cert", 16_000, &mut e),
            value_pattern: text(params, "value_pattern", 500, &mut e).and_then(|p| {
                let made = RegexBuilder::new(&p).size_limit(1 << 20).build();
                if made.is_err() {
                    e.insert(
                        "value_pattern".to_owned(),
                        "This is not a regular expression.".to_owned(),
                    );
                }
                made.ok()
            }),
            value_unit: text(params, "value_unit", 20, &mut e).unwrap_or_default(),
            value_limits: value_limits(params, &mut e),
        };
        if p.value_pattern.is_some() && p.json_path.is_some() {
            e.insert(
                "value_pattern".to_owned(),
                "Take the number from the JSON answer or with a pattern, not both.".to_owned(),
            );
        }
        let limited = p.value_limits != Limits::default();
        if limited && (p.json_equals.is_some() || (p.value_pattern.is_none() && p.json_path.is_none())) {
            let (key, why) = if p.json_equals.is_some() {
                ("json_equals", "Choose limits for a number or a text, not both.")
            } else {
                ("json_path", "Say where the number is.")
            };
            e.insert(key.to_owned(), why.to_owned());
        }
        if p.auth == HttpAuthKind::Basic
            && p.username
                .as_deref()
                .is_none_or(|u| u.contains(':') || u.chars().any(char::is_control))
        {
            e.insert(
                "username".to_owned(),
                "Enter the user name (no colon).".to_owned(),
            );
        }
        if let Some(c) = &p.client_cert
            && let Err(why) = sentinel_probes::http::check_cert_pem(c)
        {
            e.insert("client_cert".to_owned(), why);
        }
        if (p.auth != HttpAuthKind::None || p.client_cert.is_some())
            && !p.url.is_empty()
            && !p.url.starts_with('/')
            && !p.url.starts_with("https://")
        {
            e.insert(
                "url".to_owned(),
                "Sign-in and client certificates need an https:// address.".to_owned(),
            );
        }
        if p.json_equals.is_some() && p.json_path.is_none() {
            e.insert(
                "json_path".to_owned(),
                "Say where to look for the value.".to_owned(),
            );
        }
        if let (Some(w), Some(c)) = (p.warn_ms, p.crit_ms)
            && w > c
        {
            e.insert(
                "warn_ms".to_owned(),
                "Must not be above the critical time.".to_owned(),
            );
        }
        if e.is_empty() { Ok(p) } else { Err(e) }
    }

    /// The URL to ask: a path goes to `https://<target><path>`.
    pub fn full_url(&self, target: Option<&str>) -> Option<String> {
        if !self.url.starts_with('/') {
            return Some(self.url.clone());
        }
        let t = target?;
        let host = if t.parse::<std::net::Ipv6Addr>().is_ok() {
            format!("[{t}]")
        } else {
            t.to_owned()
        };
        Some(format!("https://{host}{}", self.url))
    }

    /// Which server the address is on (`https://portal.example.org`);
    /// `None`: the host's own.
    pub fn server(&self) -> Option<String> {
        let url = reqwest::Url::parse(&self.url).ok()?;
        Some(url.origin().ascii_serialization())
    }

    fn request(&self, url: String, limit: Duration) -> HttpRequest {
        HttpRequest {
            url,
            method: self.method.clone(),
            headers: self.headers.clone(),
            body: self.body.clone(),
            follow_redirects: self.follow_redirects,
            tls_verify: self.tls_verify,
            timeout: limit
                .saturating_sub(Duration::from_millis(200))
                .max(Duration::from_millis(500)),
            auth: None,
            identity: None,
        }
    }

    /// Judges a report.
    pub fn judge(&self, r: &HttpReport) -> ProbeOutput {
        let t = r.response_ms as f64;
        let mut values = vec![
            named("response_time", ms(t)),
            Measured {
                unit: String::new(),
                value: Some(f64::from(r.status)),
                ..named("status_code", ms(0.0))
            },
            Measured {
                unit: "B".to_owned(),
                value: Some(r.size as f64),
                ..named("size", ms(0.0))
            },
        ];
        let said = format!(
            "HTTP {} in {} ms ({})",
            r.status,
            short(t),
            size(r.size, r.truncated)
        );
        let fail = |why: String| ProbeOutput {
            state: ServiceState::Critical,
            output: format!("CRITICAL: {said}, but {why}."),
            values: values.clone(),
        };
        if !self.status_codes.accepts(r.status) {
            let moved = r
                .location
                .as_deref()
                .map(|l| format!(", it points to {}", tcp::printable(l.as_bytes(), 200)))
                .unwrap_or_default();
            return fail(format!("the expected status is {}{moved}", self.status_codes));
        }
        let page = String::from_utf8_lossy(&r.body);
        let searched = if r.truncated {
            " (only the first 1 MiB was searched)"
        } else {
            ""
        };
        if let Some(k) = &self.keyword
            && !page.contains(k.as_str())
        {
            return fail(format!("\"{k}\" was not on the page{searched}"));
        }
        if let Some(k) = &self.keyword_absent
            && page.contains(k.as_str())
        {
            return fail(format!("\"{k}\" was on the page"));
        }
        // A number people chose, and where it is.
        let mut number = None;
        let shown = |t: &str| tcp::printable(t.as_bytes(), 100);
        if let Some(pattern) = &self.value_pattern {
            let Some(found) = pattern.captures(&page) else {
                return fail(format!("nothing on the page fits the pattern{searched}"));
            };
            let found = found.get(1).or_else(|| found.get(0)).map_or("", |m| m.as_str());
            number = Some(number_in(found).ok_or_else(|| format!("\"{}\" is not a number", shown(found))));
        }
        if let Some(path) = &self.json_path {
            let json: Value = match serde_json::from_slice(&r.body) {
                Ok(v) => v,
                Err(_) => return fail("the answer is not JSON".to_owned()),
            };
            match (http::json_path(&json, path), &self.json_equals) {
                (None, _) => return fail(format!("the answer has no {path}")),
                (Some(found), Some(want)) => {
                    let got = match found {
                        Value::String(s) => s.clone(),
                        other => other.to_string(),
                    };
                    if &got != want {
                        return fail(format!("{path} is \"{}\", not \"{want}\"", shown(&got)));
                    }
                }
                (Some(found), None) => {
                    let n = match found {
                        Value::Number(n) => n.as_f64(),
                        Value::String(s) => number_in(s),
                        _ => None,
                    };
                    number = Some(n.ok_or_else(|| format!("{path} is not a number")));
                }
            }
        }
        let limited = self.value_limits != Limits::default();
        let mut judged = (ServiceState::Ok, String::new());
        match number {
            Some(Ok(n)) => {
                values.push(Measured {
                    unit: self.value_unit.clone(),
                    value: Some(n),
                    ..named("value", ms(0.0))
                });
                let sample = Sample {
                    at: Timestamp(0),
                    value: n,
                    total: None,
                };
                let limits = self.value_limits.thresholds(&self.value_unit);
                let (state, text) = limits.evaluate(sample, &mut Memory::default());
                judged = (state, format!("{text}, "));
            }
            // Only there to be found, as before there were limits.
            Some(Err(_)) if !limited && self.value_pattern.is_none() => {}
            Some(Err(why)) => return fail(why),
            None => {}
        }
        let (worse, value) = judged;
        let (state, why) = match (self.crit_ms, self.warn_ms) {
            (Some(c), _) if r.response_ms >= c => (ServiceState::Critical, format!(" (limit {c} ms)")),
            (_, Some(w)) if r.response_ms >= w => (ServiceState::Warning, format!(" (limit {w} ms)")),
            _ => (ServiceState::Ok, String::new()),
        };
        let state = if worse.rank() > state.rank() { worse } else { state };
        ProbeOutput {
            state,
            output: format!("{}: {value}{said}{why}.", word(state)),
            values,
        }
    }
}

/// `512 B`, `5.2 KB`, `1.0 MB+`.
fn size(bytes: usize, truncated: bool) -> String {
    let more = if truncated { "+" } else { "" };
    #[allow(clippy::cast_precision_loss)]
    let b = bytes as f64;
    if bytes < 1024 {
        format!("{bytes} B{more}")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB{more}", b / 1024.0)
    } else {
        format!("{:.1} MB{more}", b / (1024.0 * 1024.0))
    }
}

/// The HTTP(S) probe. One shared client set, so connections are reused.
#[derive(Debug)]
pub struct Http {
    client: Result<HttpClient, String>,
    keys: Option<Arc<KeyRing>>,
}

impl Http {
    /// A website probe that opens sealed secrets with `keys`.
    pub fn new(keys: Arc<KeyRing>) -> Self {
        Self {
            keys: Some(keys),
            ..Self::default()
        }
    }
}

impl Default for Http {
    /// Without a key ring: checks that sign in are UNKNOWN.
    fn default() -> Self {
        Self {
            client: HttpClient::new().map_err(|e| e.to_string()),
            keys: None,
        }
    }
}

/// The sealing context of a service's secret field. Bound to the service
/// id, so a sealed value copied to another service or field won't open.
pub fn secret_context(service_id: i64, field: &str) -> String {
    format!("service:{service_id}:{field}")
}

/// Opens one of a check's sealed secrets.
pub(crate) fn open_secret(
    keys: Option<&KeyRing>,
    spec: &CheckSpec,
    field: &str,
) -> Result<Zeroizing<String>, String> {
    let CheckId::Service(id) = spec.id else {
        return Err("Host checks have no secrets.".to_owned());
    };
    open_secret_of(keys, id, &spec.secrets, field)
}

/// A sealed secret of a service.
pub(crate) fn open_secret_of(
    keys: Option<&KeyRing>,
    id: i64,
    secrets: &Value,
    field: &str,
) -> Result<Zeroizing<String>, String> {
    let Some(sealed) = secrets.get(field).and_then(Value::as_str) else {
        return Err(format!("The {} is not set.", secret_label(field)));
    };
    let keys = keys.ok_or_else(|| "Secrets can't be opened here.".to_owned())?;
    keys.open_str(&secret_context(id, field), sealed)
        .map(|s| Zeroizing::new(s.expose_secret().to_owned()))
        .map_err(|_| format!("The {} could not be opened: enter it again.", secret_label(field)))
}

/// A secret field in words.
pub fn secret_label(field: &str) -> &str {
    match field {
        "password" => "password",
        "token" => "token",
        "client_key" => "client certificate's key",
        other => other,
    }
}

impl Probe for Http {
    fn run(&self, spec: &CheckSpec, timeout: Duration) -> ProbeFuture {
        let client = self.client.clone();
        let keys = self.keys.clone();
        let spec = spec.clone();
        Box::pin(async move {
            let client = match client {
                Ok(c) => c,
                Err(e) => return unknown(format!("The web client could not start: {e}")),
            };
            let params = match HttpParams::parse(&spec.params) {
                Ok(p) => p,
                Err(e) => return bad_params(&e),
            };
            let Some(url) = params.full_url(spec.target.as_deref()) else {
                return unknown("The URL is a path, but the host has no address or DNS name.");
            };
            let mut req = params.request(url, timeout);
            let open = |field| open_secret(keys.as_deref(), &spec, field);
            req.auth = match params.auth {
                HttpAuthKind::None => None,
                HttpAuthKind::Basic => match open("password") {
                    Ok(password) => Some(HttpAuth::Basic {
                        username: params.username.clone().unwrap_or_default(),
                        password,
                    }),
                    Err(why) => return unknown(why),
                },
                HttpAuthKind::Bearer => match open("token") {
                    Ok(t) => Some(HttpAuth::Bearer(t)),
                    Err(why) => return unknown(why),
                },
            };
            if let Some(cert_pem) = &params.client_cert {
                match open("client_key") {
                    Ok(key_pem) => {
                        req.identity = Some(ClientIdentity {
                            cert_pem: cert_pem.clone(),
                            key_pem,
                        });
                    }
                    Err(why) => return unknown(why),
                }
            }
            match client.send(&req).await {
                Ok(r) => params.judge(&r),
                Err(HttpError::Invalid(why)) => unknown(why),
                Err(e) => ProbeOutput::new(ServiceState::Critical, format!("CRITICAL: {e}")),
            }
        })
    }
}

// ---------------------------------------------------------------------------
// TLS certificate

/// Certificate settings (`services.params` of a `tls` service).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TlsParams {
    /// Port (default 443).
    pub port: u16,
    /// Name to check, if not the host's DNS name.
    pub server_name: Option<String>,
    /// Days left for WARNING (default 30).
    pub warn_days: u64,
    /// Days left for CRITICAL (default 14).
    pub crit_days: u64,
    /// A certificate that is not trusted or not for the name is CRITICAL
    /// (default on). Off for self-signed devices: expiry is still watched.
    pub check_chain: bool,
}

impl TlsParams {
    /// Reads and checks the settings.
    pub fn parse(params: &Value) -> Result<Self, ParamErrors> {
        let mut e = ParamErrors::new();
        unknown_keys(
            params,
            &["port", "server_name", "warn_days", "crit_days", "check_chain"],
            &mut e,
        );
        let p = Self {
            port: u16::try_from(int(params, "port", 1, 65535, 443, &mut e)).unwrap_or(443),
            server_name: text(params, "server_name", 253, &mut e),
            warn_days: int(params, "warn_days", 1, 365, 30, &mut e),
            crit_days: int(params, "crit_days", 0, 365, 14, &mut e),
            check_chain: flag(params, "check_chain", true, &mut e),
        };
        if p.warn_days < p.crit_days {
            e.insert(
                "warn_days".to_owned(),
                "Must not be below the critical days.".to_owned(),
            );
        }
        if e.is_empty() { Ok(p) } else { Err(e) }
    }

    fn options(&self, limit: Duration) -> CertOptions {
        CertOptions {
            port: self.port,
            server_name: self.server_name.clone(),
            timeout: limit
                .saturating_sub(Duration::from_millis(200))
                .max(Duration::from_millis(500)),
            trust: Trust::Platform,
        }
    }

    /// Judges a report at `now` (Unix seconds).
    pub fn judge(&self, r: &CertReport, now: i64) -> ProbeOutput {
        let days = r.days_left(now);
        #[allow(clippy::cast_precision_loss)]
        let values = vec![
            Measured {
                unit: "d".to_owned(),
                value: Some(days as f64),
                ..named("days_left", ms(0.0))
            },
            named("handshake_time", ms(r.handshake_ms as f64)),
        ];
        let name = tcp::printable(r.name.as_bytes(), 253);
        let issuer = tcp::printable(r.issuer.as_bytes(), 100);
        let date = tcp::printable(r.expires_on.as_bytes(), 10);
        let out = |state: ServiceState, text: String| ProbeOutput {
            state,
            output: format!("{}: {text}.", word(state)),
            values: values.clone(),
        };
        if days < 0 {
            return out(
                ServiceState::Critical,
                format!("The certificate for {name} expired on {date} ({})", ago(-days)),
            );
        }
        let when = match days {
            0 => "today".to_owned(),
            1 => "in 1 day".to_owned(),
            n => format!("in {n} days"),
        };
        let said = format!(
            "Certificate for {name} expires {when} ({date}), issued by {issuer}, {}",
            r.protocol
        );
        if let Some(why) = &r.chain_error
            && self.check_chain
        {
            return out(ServiceState::Critical, format!("{said}, but {why}"));
        }
        let unchecked = if r.chain_error.is_some() {
            " (trust not checked)"
        } else {
            ""
        };
        let d = days.unsigned_abs();
        if d < self.crit_days {
            return out(
                ServiceState::Critical,
                format!("{said}{unchecked} (limit {} days)", self.crit_days),
            );
        }
        if d < self.warn_days {
            return out(
                ServiceState::Warning,
                format!("{said}{unchecked} (limit {} days)", self.warn_days),
            );
        }
        if !r.weak.is_empty() {
            return out(
                ServiceState::Warning,
                format!("{said}{unchecked}, but it uses {}", r.weak.join(" and ")),
            );
        }
        out(ServiceState::Ok, format!("{said}{unchecked}"))
    }
}

fn ago(days: i64) -> String {
    match days {
        1 => "1 day ago".to_owned(),
        n => format!("{n} days ago"),
    }
}

/// The TLS certificate probe.
#[derive(Debug, Default)]
pub struct Tls;

impl Probe for Tls {
    fn run(&self, spec: &CheckSpec, timeout: Duration) -> ProbeFuture {
        let spec = spec.clone();
        Box::pin(async move {
            let params = match TlsParams::parse(&spec.params) {
                Ok(p) => p,
                Err(e) => return bad_params(&e),
            };
            let Some(target) = spec.target.as_deref() else {
                return unknown("The host has no address or DNS name to connect to.");
            };
            let address = match sentinel_probes::resolve(target, Duration::from_secs(5).min(timeout)).await {
                Ok(a) => a,
                Err(e) => return ProbeOutput::new(ServiceState::Critical, format!("CRITICAL: {e}.")),
            };
            let name = target.parse::<std::net::IpAddr>().is_err().then_some(target);
            match cert::check(address, name, &params.options(timeout)).await {
                Ok(r) => params.judge(&r, unix_now()),
                Err(e @ cert::CertError::Name(_)) => unknown(e.to_string()),
                Err(e) => ProbeOutput::new(ServiceState::Critical, format!("CRITICAL: {e}")),
            }
        })
    }
}

fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

// ---------------------------------------------------------------------------
// DNS

/// DNS settings (`services.params` of a `dns` service).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DnsParams {
    /// Name to look up (default: the host's DNS name or address).
    pub name: Option<String>,
    /// Record type (default A).
    pub rtype: String,
    /// Server to ask (`10.20.0.2` or `10.20.0.2:5353`); the system's
    /// resolvers when `None`.
    pub server: Option<SocketAddr>,
    /// Values that must be in the answer.
    pub expect: Vec<String>,
    /// The answer must be exactly `expect`, nothing more.
    pub expect_only: bool,
    /// Compare the SOA serial on every name server (SOA only).
    pub check_serials: bool,
    /// Response time for WARNING (ms).
    pub warn_ms: Option<u64>,
    /// Response time for CRITICAL (ms).
    pub crit_ms: Option<u64>,
}

/// Lowercase, no final dot, single spaces: how answers are compared.
fn dns_norm(s: &str) -> String {
    s.split_whitespace()
        .map(|t| t.trim_end_matches('.').to_ascii_lowercase())
        .collect::<Vec<_>>()
        .join(" ")
}

impl DnsParams {
    /// Reads and checks the settings.
    pub fn parse(params: &Value) -> Result<Self, ParamErrors> {
        let mut e = ParamErrors::new();
        unknown_keys(
            params,
            &[
                "name",
                "type",
                "server",
                "expect",
                "expect_only",
                "check_serials",
                "warn_ms",
                "crit_ms",
            ],
            &mut e,
        );
        let rtype = text(params, "type", 10, &mut e)
            .map(|t| t.to_ascii_uppercase())
            .unwrap_or_else(|| "A".to_owned());
        if dns::record_type(&rtype).is_none() {
            e.insert(
                "type".to_owned(),
                format!("Use one of {}.", dns::TYPES.join(", ")),
            );
        }
        let name = text(params, "name", 253, &mut e);
        if let Some(n) = &name
            && (n.chars().any(|c| c.is_whitespace() || c.is_control()) || n.starts_with('.'))
        {
            e.insert(
                "name".to_owned(),
                "Enter a DNS name, such as www.example.org.".to_owned(),
            );
        }
        let server = text(params, "server", 60, &mut e).and_then(|s| {
            let parsed = s.parse::<SocketAddr>().ok().or_else(|| {
                s.parse::<std::net::IpAddr>()
                    .ok()
                    .map(|ip| SocketAddr::new(ip, 53))
            });
            if parsed.is_none() {
                e.insert(
                    "server".to_owned(),
                    "Enter an IP address, such as 10.20.0.2 or 10.20.0.2:5353.".to_owned(),
                );
            }
            parsed
        });
        let mut expect = Vec::new();
        match params.get("expect") {
            None | Some(Value::Null) => {}
            Some(Value::Array(items)) if items.len() <= 20 => {
                for v in items {
                    match v.as_str() {
                        Some(s)
                            if !s.trim().is_empty() && s.len() <= 255 && !s.chars().any(char::is_control) =>
                        {
                            expect.push(s.trim().to_owned());
                        }
                        _ => {
                            e.insert(
                                "expect".to_owned(),
                                "Each value must be text of 1 to 255 characters.".to_owned(),
                            );
                        }
                    }
                }
            }
            Some(_) => {
                e.insert("expect".to_owned(), "Enter a list of up to 20 values.".to_owned());
            }
        }
        let opt = |key: &str, e: &mut ParamErrors| {
            params
                .get(key)
                .filter(|v| !v.is_null())
                .map(|_| int(params, key, 1, 60_000, 0, e))
        };
        let p = Self {
            name,
            server,
            expect,
            expect_only: flag(params, "expect_only", false, &mut e),
            check_serials: flag(params, "check_serials", false, &mut e),
            warn_ms: opt("warn_ms", &mut e),
            crit_ms: opt("crit_ms", &mut e),
            rtype,
        };
        if p.expect_only && p.expect.is_empty() {
            e.insert(
                "expect".to_owned(),
                "Enter the values the answer must be.".to_owned(),
            );
        }
        if p.check_serials && p.rtype != "SOA" {
            e.insert("check_serials".to_owned(), "Only for SOA lookups.".to_owned());
        }
        if let (Some(w), Some(c)) = (p.warn_ms, p.crit_ms)
            && w > c
        {
            e.insert(
                "warn_ms".to_owned(),
                "Must not be above the critical time.".to_owned(),
            );
        }
        if e.is_empty() { Ok(p) } else { Err(e) }
    }

    /// The query for `target` (the host's name or address).
    pub fn query(&self, target: Option<&str>, limit: Duration) -> Option<DnsQuery> {
        Some(DnsQuery {
            name: self.name.clone().or_else(|| target.map(str::to_owned))?,
            rtype: dns::record_type(&self.rtype)?,
            server: self.server,
            timeout: limit
                .saturating_sub(Duration::from_millis(300))
                .max(Duration::from_millis(500)),
        })
    }

    /// Judges a report; `serials` when `check_serials` is on.
    pub fn judge(&self, r: &DnsReport, serials: Option<&[ServerSerial]>) -> ProbeOutput {
        let mut values = vec![
            named("response_time", ms(r.response_ms)),
            Measured {
                unit: String::new(),
                value: Some(r.answers.len() as f64),
                ..named("answers", ms(0.0))
            },
        ];
        if let Some(s) = r.serial {
            values.push(Measured {
                unit: String::new(),
                value: Some(f64::from(s)),
                ..named("serial", ms(0.0))
            });
        }
        let shown: Vec<String> = r
            .answers
            .iter()
            .take(10)
            .map(|a| tcp::printable(a.as_bytes(), 100))
            .collect();
        let more = if r.answers.len() > 10 {
            format!(" and {} more", r.answers.len() - 10)
        } else {
            String::new()
        };
        let said = format!(
            "{} {}: {}{more} ({} ms)",
            tcp::printable(r.name.as_bytes(), 253),
            self.rtype,
            shown.join(", "),
            short(r.response_ms)
        );
        let out = |state: ServiceState, why: String| ProbeOutput {
            state,
            output: format!("{}: {said}{why}.", word(state)),
            values: values.clone(),
        };
        let got: Vec<String> = r.answers.iter().map(|a| dns_norm(a)).collect();
        let missing: Vec<&String> = self
            .expect
            .iter()
            .filter(|x| !got.contains(&dns_norm(x)))
            .collect();
        if !missing.is_empty() {
            let list: Vec<String> = missing.iter().map(|m| (*m).clone()).collect();
            let verb = if list.len() == 1 { "was" } else { "were" };
            return out(
                ServiceState::Critical,
                format!(", but {} {verb} not in the answer", list.join(", ")),
            );
        }
        if self.expect_only {
            let wanted: Vec<String> = self.expect.iter().map(|x| dns_norm(x)).collect();
            let extra: Vec<String> = r
                .answers
                .iter()
                .filter(|a| !wanted.contains(&dns_norm(a)))
                .map(|a| tcp::printable(a.as_bytes(), 100))
                .collect();
            if !extra.is_empty() {
                let verb = if extra.len() == 1 { "was" } else { "were" };
                return out(
                    ServiceState::Critical,
                    format!(", but {} {verb} not expected", extra.join(", ")),
                );
            }
        }
        if let (Some(c), _) = (self.crit_ms, self.warn_ms)
            && r.response_ms >= c as f64
        {
            return out(ServiceState::Critical, format!(" (limit {c} ms)"));
        }
        if let Some(w) = self.warn_ms
            && r.response_ms >= w as f64
        {
            return out(ServiceState::Warning, format!(" (limit {w} ms)"));
        }
        if let Some(list) = serials {
            let mut seen: Vec<u32> = list
                .iter()
                .filter_map(|s| s.serial.as_ref().ok().copied())
                .collect();
            seen.sort_unstable();
            seen.dedup();
            let failed: Vec<String> = list
                .iter()
                .filter_map(|s| {
                    s.serial
                        .as_ref()
                        .err()
                        .map(|why| tcp::printable(why.as_bytes(), 150))
                })
                .collect();
            let each = || {
                list.iter()
                    .map(|s| match &s.serial {
                        Ok(n) => format!("{} {n}", tcp::printable(s.server.as_bytes(), 100)),
                        Err(_) => format!("{} no answer", tcp::printable(s.server.as_bytes(), 100)),
                    })
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            if seen.len() > 1 {
                return out(
                    ServiceState::Warning,
                    format!(", but the name servers disagree on the serial ({})", each()),
                );
            }
            if !failed.is_empty() {
                return out(
                    ServiceState::Warning,
                    format!(", but not every name server answered ({})", failed.join("; ")),
                );
            }
        }
        out(ServiceState::Ok, String::new())
    }
}

/// The DNS probe.
#[derive(Debug, Default)]
pub struct Dns;

impl Probe for Dns {
    fn run(&self, spec: &CheckSpec, timeout: Duration) -> ProbeFuture {
        let spec = spec.clone();
        Box::pin(async move {
            let params = match DnsParams::parse(&spec.params) {
                Ok(p) => p,
                Err(e) => return bad_params(&e),
            };
            let Some(query) = params.query(spec.target.as_deref(), timeout) else {
                return unknown("Enter the name to look up: the host has no DNS name or address.");
            };
            let report = match dns::lookup(&query).await {
                Ok(r) => r,
                Err(e @ dns::DnsError::Invalid(_)) => return unknown(format!("{e}.")),
                Err(e) => return ProbeOutput::new(ServiceState::Critical, format!("CRITICAL: {e}.")),
            };
            let serials = if params.check_serials {
                Some(dns::serials(&query, 53).await.unwrap_or_else(|e| {
                    vec![ServerSerial {
                        server: "the zone".to_owned(),
                        serial: Err(format!("its name servers could not be listed: {e}")),
                    }]
                }))
            } else {
                None
            };
            params.judge(&report, serials.as_deref())
        })
    }
}

// ---------------------------------------------------------------------------
// Domain expiry

/// Domain expiry settings (`services.params` of a `domain` service).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DomainParams {
    /// The registered domain (default: the last two labels of the host's
    /// DNS name; set it for names under `co.uk` and the like).
    pub domain: Option<String>,
    /// Days left for WARNING (default 30).
    pub warn_days: u64,
    /// Days left for CRITICAL (default 7).
    pub crit_days: u64,
}

impl DomainParams {
    /// Reads and checks the settings.
    pub fn parse(params: &Value) -> Result<Self, ParamErrors> {
        let mut e = ParamErrors::new();
        unknown_keys(params, &["domain", "warn_days", "crit_days"], &mut e);
        let p = Self {
            domain: text(params, "domain", 253, &mut e),
            warn_days: int(params, "warn_days", 1, 365, 30, &mut e),
            crit_days: int(params, "crit_days", 0, 365, 7, &mut e),
        };
        if let Some(d) = &p.domain
            && domain::check_domain(d).is_err()
        {
            e.insert(
                "domain".to_owned(),
                "Enter a registered domain such as example.org.".to_owned(),
            );
        }
        if p.warn_days < p.crit_days {
            e.insert(
                "warn_days".to_owned(),
                "Must not be below the critical days.".to_owned(),
            );
        }
        if e.is_empty() { Ok(p) } else { Err(e) }
    }

    /// The domain to look up for `target` (the host's DNS name or
    /// address); `None` when there is no setting and the target is an
    /// address or a single label.
    pub fn domain_for(&self, target: Option<&str>) -> Option<String> {
        if let Some(d) = &self.domain {
            return Some(d.clone());
        }
        let t = target?.trim().trim_end_matches('.');
        if t.parse::<std::net::IpAddr>().is_ok() || t.starts_with('[') {
            return None;
        }
        let labels: Vec<&str> = t.split('.').collect();
        (labels.len() >= 2).then(|| labels[labels.len() - 2..].join(".").to_ascii_lowercase())
    }

    /// Judges a report at `now` (Unix seconds).
    pub fn judge(&self, r: &DomainReport, now: i64) -> ProbeOutput {
        let days = r.days_left(now);
        #[allow(clippy::cast_precision_loss)]
        let values = vec![Measured {
            unit: "d".to_owned(),
            value: Some(days as f64),
            ..named("days_left", ms(0.0))
        }];
        let name = tcp::printable(r.domain.as_bytes(), 253);
        let date = tcp::printable(r.expires_on.as_bytes(), 10);
        let by = r
            .registrar
            .as_deref()
            .map(|g| format!(", registrar {}", tcp::printable(g.as_bytes(), 100)))
            .unwrap_or_default();
        let out = |state: ServiceState, text: String| ProbeOutput {
            state,
            output: format!("{}: {text}.", word(state)),
            values: values.clone(),
        };
        if days < 0 {
            return out(
                ServiceState::Critical,
                format!("The domain {name} expired on {date} ({}){by}", ago(-days)),
            );
        }
        let when = match days {
            0 => "today".to_owned(),
            1 => "in 1 day".to_owned(),
            n => format!("in {n} days"),
        };
        let said = format!("Domain {name} expires {when} ({date}){by} (from {})", r.source);
        let d = days.unsigned_abs();
        if d < self.crit_days {
            return out(
                ServiceState::Critical,
                format!("{said}, limit {} days", self.crit_days),
            );
        }
        if d < self.warn_days {
            return out(
                ServiceState::Warning,
                format!("{said}, limit {} days", self.warn_days),
            );
        }
        out(ServiceState::Ok, said)
    }
}

/// The domain expiry probe. A failed lookup is UNKNOWN, never CRITICAL:
/// registries go quiet or rate-limit, and that says nothing about the
/// domain.
#[derive(Debug)]
pub struct Domain {
    client: Option<Arc<DomainClient>>,
}

impl Domain {
    /// Uses IANA's RDAP bootstrap and WHOIS.
    pub fn new() -> Self {
        Self {
            client: DomainClient::new().ok().map(Arc::new),
        }
    }
}

impl Default for Domain {
    fn default() -> Self {
        Self::new()
    }
}

impl Probe for Domain {
    fn run(&self, spec: &CheckSpec, timeout: Duration) -> ProbeFuture {
        let spec = spec.clone();
        let client = self.client.clone();
        Box::pin(async move {
            let params = match DomainParams::parse(&spec.params) {
                Ok(p) => p,
                Err(e) => return bad_params(&e),
            };
            let Some(client) = client else {
                return unknown("The domain lookup client could not start.");
            };
            let Some(name) = params.domain_for(spec.target.as_deref()) else {
                return unknown("Enter the domain to watch: the host has no DNS name.");
            };
            match client
                .expiry(&name, timeout.saturating_sub(Duration::from_millis(500)))
                .await
            {
                Ok(r) => params.judge(&r, unix_now()),
                Err(e) => unknown(format!(
                    "{}.",
                    capitalize(&tcp::printable(e.to_string().as_bytes(), 300))
                )),
            }
        })
    }
}

// Days until a date

/// Settings of a `date` service. [`crate::custom_fields`] writes them; the
/// scheduler adds the time zone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DateParams {
    /// The day.
    pub date: jiff::civil::Date,
    /// WARNING from this many days before.
    pub warn_days: u64,
    /// CRITICAL from this many days before.
    pub high_days: u64,
    /// Where the day begins (default: UTC).
    pub time_zone: Option<String>,
}

impl DateParams {
    /// Reads and checks the settings.
    pub fn parse(params: &Value) -> Result<Self, ParamErrors> {
        let mut e = ParamErrors::new();
        unknown_keys(
            params,
            &["field_id", "date", "warn_days", "high_days", "time_zone"],
            &mut e,
        );
        let date = params
            .get("date")
            .and_then(Value::as_str)
            .and_then(|d| d.parse().ok());
        if date.is_none() {
            e.insert("date".to_owned(), "Enter a date such as 2027-03-01.".to_owned());
        }
        let warn_days = int(params, "warn_days", 1, 3650, 60, &mut e);
        let high_days = int(params, "high_days", 0, 3650, 14, &mut e);
        let time_zone = text(params, "time_zone", 64, &mut e);
        match date {
            Some(date) if e.is_empty() => Ok(Self {
                date,
                warn_days,
                high_days,
                time_zone,
            }),
            _ => Err(e),
        }
    }

    /// The day it is at `now`, where the host is.
    fn today(&self, now: jiff::Timestamp) -> jiff::civil::Date {
        let zone = self
            .time_zone
            .as_deref()
            .and_then(|z| jiff::tz::TimeZone::get(z).ok())
            .unwrap_or(jiff::tz::TimeZone::UTC);
        now.to_zoned_datetime(zone).date()
    }

    /// Judges it on the day `today`.
    pub fn judge(&self, today: jiff::civil::Date) -> ProbeOutput {
        let days = i64::from((self.date - today).get_days());
        let date = self.date.strftime("%B %-d, %Y");
        let left = days.unsigned_abs();
        let (state, limit) = if days <= 0 || left <= self.high_days {
            (ServiceState::Critical, self.high_days)
        } else if left <= self.warn_days {
            (ServiceState::Warning, self.warn_days)
        } else {
            (ServiceState::Ok, 0)
        };
        let text = match days {
            0 => format!("{date} is today"),
            1 => format!("{date} is tomorrow"),
            d if d < 0 => format!("{date} was {}", ago(-d)),
            d if limit > 0 => format!("{date} is in {d} days, limit {limit} days"),
            d => format!("{date} is in {d} days"),
        };
        #[allow(clippy::cast_precision_loss)]
        let value = Measured {
            unit: "d".to_owned(),
            value: Some(days as f64),
            ..named("days_left", ms(0.0))
        };
        ProbeOutput {
            state,
            output: format!("{}: {text}.", word(state)),
            values: vec![value],
        }
    }
}

/// How long until a date. Asks nobody anything.
#[derive(Debug, Default)]
pub struct DateLeft;

impl Probe for DateLeft {
    fn run(&self, spec: &CheckSpec, _: Duration) -> ProbeFuture {
        let out = match DateParams::parse(&spec.params) {
            Ok(p) => p.judge(p.today(jiff::Timestamp::now())),
            Err(e) => bad_params(&e),
        };
        Box::pin(std::future::ready(out))
    }
}

/// Checks a service's params for its kind; the errors are per field.
pub fn check_params(kind: ProbeKind, params: &Value) -> Result<(), ParamErrors> {
    match kind {
        ProbeKind::Icmp => PingParams::parse(params).map(|_| ()),
        ProbeKind::Tcp => TcpParams::parse(params).map(|_| ()),
        ProbeKind::Http => HttpParams::parse(params).map(|_| ()),
        ProbeKind::Tls => TlsParams::parse(params).map(|_| ()),
        ProbeKind::Dns => DnsParams::parse(params).map(|_| ()),
        ProbeKind::Domain => DomainParams::parse(params).map(|_| ()),
        ProbeKind::Snmp => crate::devices::check_params(params),
        ProbeKind::Media => crate::media::check_params(params),
        ProbeKind::Virt => crate::virt::check_params(params),
        ProbeKind::Date => DateParams::parse(params).map(|_| ()),
        ProbeKind::Latency => LatencyParams::parse(params).map(|_| ()),
        ProbeKind::Vendor => crate::outside::check::VendorParams::parse(params).map(|_| ()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn report(rtts: &[f64], sent: u8) -> PingReport {
        PingReport {
            address: "10.20.0.10"
                .parse()
                .unwrap_or(std::net::IpAddr::from([0, 0, 0, 0])),
            sent,
            received: u8::try_from(rtts.len()).unwrap_or(0),
            rtts: rtts.to_vec(),
        }
    }

    #[test]
    fn latency_in_five_numbers() {
        let p = LatencyParams::parse(&json!({})).unwrap_or_else(|e| panic!("{e:?}"));
        // 20 pings fill the minute and leave time to look up a name.
        let longest = LATENCY_GAP * u32::from(LATENCY_PINGS - 1) + LATENCY_WAIT + Duration::from_secs(5);
        assert!(longest < Duration::from_secs(58), "{longest:?}");
        let out = p.judge(&report(&[4.0, 5.0, 30.0], 3));
        assert_eq!(
            (out.state, out.output.as_str()),
            (
                ServiceState::Ok,
                "OK: Typically 5.0 ms (4.0 to 30 ms), 3 of 3 answered."
            )
        );
        let names: Vec<_> = out.values.iter().map(|v| v.metric.as_str()).collect();
        assert_eq!(names, vec!["loss", "rtt_median", "rtt_min", "rtt_max", "jitter"]);
        let out = p.judge(&report(&[4.0; 17], 20));
        assert_eq!(out.state, ServiceState::Warning);
        assert!(
            out.output.starts_with("WARNING: 15% lost (limit 10%). "),
            "{}",
            out.output
        );
        assert_eq!(p.judge(&report(&[150.0, 160.0], 2)).state, ServiceState::Warning);
        let out = p.judge(&report(&[], 20));
        assert_eq!((out.state, out.values.len()), (ServiceState::Critical, 1));

        let e = LatencyParams::parse(&json!({
            "target": "169.254.169.254", "circuit": "a", "warn_loss_pct": 60, "colour": 1
        }))
        .err()
        .unwrap_or_default();
        assert_eq!(
            e.keys().map(String::as_str).collect::<Vec<_>>(),
            vec!["circuit", "colour", "target", "warn_loss_pct"]
        );
        let own = LatencyParams::parse(&json!({"target": " GW.example.net ", "circuit": 3}));
        assert_eq!(
            own.map(|p| (p.target, p.circuit)),
            Ok((Some("gw.example.net".to_owned()), Some(3)))
        );
    }

    #[test]
    fn ping_settings() {
        let p = PingParams::parse(&json!({})).unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(
            (
                p.count,
                p.warn_rtt_ms,
                p.crit_rtt_ms,
                p.warn_loss_pct,
                p.crit_loss_pct
            ),
            (5, 100, 500, 20, 60)
        );
        let e = PingParams::parse(&json!({"count": 50, "warn_rtt_ms": 900, "colour": 1}))
            .err()
            .unwrap_or_default();
        assert_eq!(
            e.keys().cloned().collect::<Vec<_>>(),
            vec!["colour", "count", "warn_rtt_ms"]
        );
        assert!(PingParams::parse(&json!([1])).is_err());
        // Fits the scheduler's limit: 5 x 200 ms gaps + timeout <= 2 s - margin.
        let o = PingParams::parse(&json!({"timeout_ms": 5000})).map(|p| p.options(Duration::from_secs(2)));
        assert_eq!(o.map(|o| o.longest() <= Duration::from_millis(1800)), Ok(true));
    }

    #[test]
    fn ping_verdicts() {
        let p = PingParams::parse(&json!({})).unwrap_or_else(|e| panic!("{e:?}"));
        let ok = p.judge(&report(&[1.0, 1.5, 0.9, 1.2, 1.4], 5), false);
        assert_eq!(ok.state, ServiceState::Ok);
        assert_eq!(
            ok.output,
            "OK: 5 of 5 replies, round trip 1.2 ms (0.9 to 1.5 ms), jitter 0.4 ms."
        );
        let names: Vec<&str> = ok.values.iter().map(|v| v.metric.as_str()).collect();
        assert_eq!(names, vec!["loss", "rtt_avg", "rtt_min", "rtt_max", "jitter"]);

        let slow = p.judge(&report(&[150.0; 5], 5), false);
        assert_eq!(slow.state, ServiceState::Warning);
        assert!(
            slow.output
                .starts_with("WARNING: Round trip 150 ms (limit 100 ms). 5 of 5"),
            "{}",
            slow.output
        );
        assert_eq!(
            p.judge(&report(&[1.0, 1.0], 5), false).state,
            ServiceState::Critical,
            "60% loss"
        );
        assert_eq!(
            p.judge(&report(&[1.0; 4], 5), false).state,
            ServiceState::Warning,
            "20% loss"
        );

        let gone = p.judge(&report(&[], 5), false);
        assert_eq!(gone.state, ServiceState::Critical);
        assert_eq!(gone.output, "CRITICAL: No replies from 10.20.0.10 (5 sent).");
        assert_eq!(gone.values.len(), 1, "only loss");

        // Host check: slow or lossy is still up.
        assert_eq!(p.judge(&report(&[900.0], 5), true).state, ServiceState::Ok);
        assert_eq!(p.judge(&report(&[], 5), true).state, ServiceState::Critical);
    }

    #[test]
    fn tcp_settings_and_verdicts() {
        assert!(
            TcpParams::parse(&json!({}))
                .err()
                .is_some_and(|e| e.contains_key("port"))
        );
        let p = TcpParams::parse(&json!({"port": 25, "expect": "ESMTP", "warn_ms": 50, "crit_ms": 200}))
            .unwrap_or_else(|e| panic!("{e:?}"));
        assert!(p.tls_verify, "verification is on unless turned off");
        let base = TcpReport {
            address: "10.20.0.10:25"
                .parse()
                .unwrap_or_else(|_| std::net::SocketAddr::from(([0, 0, 0, 0], 0))),
            connect_ms: 3.12,
            tls_ms: None,
            response_ms: Some(20.0),
            expect_found: Some(true),
            answer: "220 mail ESMTP".to_owned(),
        };
        let ok = p.judge(&base);
        assert_eq!(
            (ok.state, ok.output.as_str()),
            (ServiceState::Ok, "OK: Port 25 answered in 3.1 ms.")
        );
        let slow = p.judge(&TcpReport {
            connect_ms: 80.0,
            ..base.clone()
        });
        assert_eq!(
            (slow.state, slow.output.as_str()),
            (
                ServiceState::Warning,
                "WARNING: Port 25 answered in 80 ms (limit 50 ms)."
            )
        );
        let wrong = p.judge(&TcpReport {
            expect_found: Some(false),
            answer: "554 go away".to_owned(),
            ..base
        });
        assert_eq!(wrong.state, ServiceState::Critical);
        assert_eq!(
            wrong.output,
            "CRITICAL: Port 25 answered in 3.1 ms, but \"ESMTP\" was not in the answer (it said \"554 go away\")."
        );
        assert!(check_params(ProbeKind::Http, &json!({"url": "https://example.org"})).is_ok());
        assert!(check_params(ProbeKind::Domain, &json!({"anything": 1})).is_err());
        assert!(check_params(ProbeKind::Domain, &json!({"domain": "example.org"})).is_ok());
        assert!(check_params(ProbeKind::Tcp, &json!({"port": 0})).is_err());
    }

    fn page(status: u16, body: &str) -> HttpReport {
        HttpReport {
            status,
            final_url: "https://www.example.org/".to_owned(),
            location: None,
            response_ms: 120,
            size: body.len(),
            truncated: false,
            body: body.as_bytes().to_vec(),
            content_type: None,
        }
    }

    #[test]
    fn status_codes() {
        let c = StatusCodes::parse("2xx, 301,400-404").unwrap_or_else(|| panic!("parses"));
        assert!(c.accepts(204) && c.accepts(301) && c.accepts(404));
        assert!(!c.accepts(302) && !c.accepts(500));
        assert_eq!(c.to_string(), "200-299,301,400-404");
        for bad in ["", "abc", "99", "600", "404-400", "7xx"] {
            assert!(StatusCodes::parse(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn http_settings() {
        let e = HttpParams::parse(&json!({})).err().unwrap_or_default();
        assert!(e.contains_key("url"));
        for bad in ["ftp://x", "example.org", "https://user:pw@example.org/"] {
            assert!(HttpParams::parse(&json!({"url": bad})).is_err(), "{bad}");
        }
        let e = HttpParams::parse(&json!({
            "url": "/health",
            "method": "brew",
            "headers": {"Authorization": "Bearer x", "X-Api-Key": "k", "Accept": "text/html"},
            "json_equals": "up",
            "warn_ms": 900, "crit_ms": 100,
            "status_codes": "999",
        }))
        .err()
        .unwrap_or_default();
        for k in [
            "method",
            "headers.Authorization",
            "headers.X-Api-Key",
            "json_path",
            "warn_ms",
            "status_codes",
        ] {
            assert!(e.contains_key(k), "{k}: {e:?}");
        }
        assert!(!e.contains_key("headers.Accept"));
        let p = HttpParams::parse(&json!({"url": "/health"})).unwrap_or_else(|e| panic!("{e:?}"));
        assert!(p.tls_verify && p.follow_redirects);
        assert_eq!(p.method, "GET");
        assert_eq!(
            p.full_url(Some("web-01.example.org")).as_deref(),
            Some("https://web-01.example.org/health")
        );
        assert_eq!(
            p.full_url(Some("fd00::5")).as_deref(),
            Some("https://[fd00::5]/health")
        );
        assert_eq!(p.full_url(None), None);
    }

    #[test]
    fn http_verdicts() {
        let p = HttpParams::parse(
            &json!({"url": "https://www.example.org/", "keyword": "Welcome", "warn_ms": 100, "crit_ms": 500}),
        )
        .unwrap_or_else(|e| panic!("{e:?}"));
        let ok = p.judge(&HttpReport {
            response_ms: 40,
            ..page(200, "<h1>Welcome</h1>")
        });
        assert_eq!(
            (ok.state, ok.output.as_str()),
            (ServiceState::Ok, "OK: HTTP 200 in 40 ms (16 B).")
        );
        assert_eq!(ok.values.len(), 3);
        let slow = p.judge(&page(200, "Welcome"));
        assert_eq!(
            (slow.state, slow.output.as_str()),
            (
                ServiceState::Warning,
                "WARNING: HTTP 200 in 120 ms (7 B) (limit 100 ms)."
            )
        );
        let missing = p.judge(&page(200, "Maintenance"));
        assert_eq!(missing.state, ServiceState::Critical);
        assert_eq!(
            missing.output,
            "CRITICAL: HTTP 200 in 120 ms (11 B), but \"Welcome\" was not on the page."
        );
        let down = p.judge(&page(503, "Welcome"));
        assert_eq!(
            down.output,
            "CRITICAL: HTTP 503 in 120 ms (7 B), but the expected status is 200-399."
        );
        let moved = HttpParams::parse(&json!({"url": "http://www.example.org/", "status_codes": "200"}))
            .unwrap_or_else(|e| panic!("{e:?}"))
            .judge(&HttpReport {
                location: Some("https://www.example.org/\x1b[2J".to_owned()),
                ..page(301, "")
            });
        assert_eq!(
            moved.output,
            "CRITICAL: HTTP 301 in 120 ms (0 B), but the expected status is 200, it points to https://www.example.org/ [2J."
        );

        let j = HttpParams::parse(&json!({"url": "https://api.example.org/health", "json_path": "$.checks[0].state", "json_equals": "up"}))
            .unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(
            j.judge(&page(200, r#"{"checks":[{"state":"up"}]}"#)).state,
            ServiceState::Ok
        );
        assert_eq!(
            j.judge(&page(200, r#"{"checks":[{"state":"down"}]}"#)).output,
            "CRITICAL: HTTP 200 in 120 ms (29 B), but $.checks[0].state is \"down\", not \"up\"."
        );
        assert!(
            j.judge(&page(200, "<html>"))
                .output
                .ends_with("but the answer is not JSON.")
        );
        assert!(
            j.judge(&page(200, "{}"))
                .output
                .ends_with("but the answer has no $.checks[0].state.")
        );
        let n = HttpParams::parse(
            &json!({"url": "https://x.example.org/", "json_path": "count", "json_equals": "3"}),
        )
        .unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(n.judge(&page(200, r#"{"count":3}"#)).state, ServiceState::Ok);
        let absent = HttpParams::parse(&json!({"url": "https://x.example.org/", "keyword_absent": "Error"}))
            .unwrap_or_else(|e| panic!("{e:?}"));
        assert!(
            absent
                .judge(&page(200, "Fatal Error"))
                .output
                .ends_with("but \"Error\" was on the page.")
        );
        assert_eq!(size(2048, false), "2.0 KB");
        assert_eq!(size(1024 * 1024, true), "1.0 MB+");
    }

    #[test]
    fn a_number_on_a_page() {
        let judge = |more: Value, body: &str| {
            let mut all = json!({"url": "https://x.example.org/"});
            for (k, v) in more.as_object().into_iter().flatten() {
                all[k] = v.clone();
            }
            HttpParams::parse(&all)
                .unwrap_or_else(|e| panic!("{e:?}"))
                .judge(&page(200, body))
        };
        let levels = json!({"json_path": "queue.jobs", "value_unit": "jobs",
                            "value_warn_high": 10, "value_crit_high": 50});
        let r = judge(levels.clone(), r#"{"queue":{"jobs":12}}"#);
        assert_eq!(
            r.output,
            "WARNING: 12 jobs, WARN at 10 jobs, HTTP 200 in 120 ms (21 B)."
        );
        let kept = r.values.iter().find(|v| v.metric == "value").expect("a graph");
        assert_eq!((kept.value, kept.unit.as_str()), (Some(12.0), "jobs"));
        assert!(
            judge(levels, r#"{"queue":{"jobs":"many"}}"#)
                .output
                .ends_with("but queue.jobs is not a number.")
        );
        // Without limits it is only a graph, or only has to be there.
        assert_eq!(judge(json!({"json_path": "n"}), r#"{"n":"7"}"#).values.len(), 4);
        assert_eq!(
            judge(json!({"json_path": "n"}), r#"{"n":"x"}"#).state,
            ServiceState::Ok
        );

        let pattern = json!({"value_pattern": r"Visitors: ([\d,]+)", "value_warn_low": 1500});
        let r = judge(pattern.clone(), "<b>Visitors: 1,234</b>");
        assert_eq!(r.state, ServiceState::Warning, "{}", r.output);
        assert!(
            judge(pattern, "nobody")
                .output
                .ends_with("but nothing on the page fits the pattern.")
        );
        for (wrong, field) in [
            (json!({"value_warn_high": 1}), "json_path"),
            (json!({"value_pattern": "("}), "value_pattern"),
            (json!({"value_pattern": "x", "json_path": "y"}), "value_pattern"),
            (
                json!({"json_path": "y", "json_equals": "1", "value_warn_low": 1}),
                "json_equals",
            ),
            (
                json!({"json_path": "y", "value_warn_low": 5, "value_warn_high": 5}),
                "value_warn_low",
            ),
            (json!({"json_path": "y", "value_warn_low": "a"}), "value_warn_low"),
        ] {
            let mut all = wrong.clone();
            all["url"] = json!("https://x.example.org/");
            let e = HttpParams::parse(&all).expect_err("is refused");
            assert_eq!(e.keys().collect::<Vec<_>>(), [field], "{wrong}");
        }
    }

    fn certificate(days: i64) -> CertReport {
        let now = 1_800_000_000;
        CertReport {
            address: std::net::SocketAddr::from(([10, 20, 0, 10], 443)),
            name: "www.example.org".to_owned(),
            handshake_ms: 12,
            protocol: "TLS 1.3".to_owned(),
            chain_error: None,
            chain_len: 2,
            not_before: now - 86_400 * 60,
            not_after: now + 86_400 * days + 3600,
            expires_on: "2027-03-18".to_owned(),
            subject: "www.example.org".to_owned(),
            issuer: "R11".to_owned(),
            names: vec!["www.example.org".to_owned()],
            key: "EC 256".to_owned(),
            signature: "ecdsa-with-SHA256".to_owned(),
            weak: Vec::new(),
            self_signed: false,
        }
    }

    #[test]
    fn certificate_settings_and_verdicts() {
        let now = 1_800_000_000;
        let p = TlsParams::parse(&json!({})).unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(
            (p.port, p.warn_days, p.crit_days, p.check_chain),
            (443, 30, 14, true)
        );
        let e = TlsParams::parse(&json!({"warn_days": 5, "crit_days": 10, "port": 0, "x": 1}))
            .err()
            .unwrap_or_default();
        for k in ["warn_days", "port", "x"] {
            assert!(e.contains_key(k), "{k}: {e:?}");
        }

        let ok = p.judge(&certificate(89), now);
        assert_eq!(
            (ok.state, ok.output.as_str()),
            (
                ServiceState::Ok,
                "OK: Certificate for www.example.org expires in 89 days (2027-03-18), issued by R11, TLS 1.3."
            )
        );
        assert_eq!(ok.values[0].value, Some(89.0));
        let soon = p.judge(&certificate(20), now);
        assert_eq!(soon.state, ServiceState::Warning);
        assert!(
            soon.output.ends_with("TLS 1.3 (limit 30 days)."),
            "{}",
            soon.output
        );
        assert_eq!(p.judge(&certificate(13), now).state, ServiceState::Critical);
        assert!(
            p.judge(&certificate(1), now)
                .output
                .contains("expires in 1 day (")
        );
        assert!(p.judge(&certificate(0), now).output.contains("expires today ("));
        let gone = p.judge(&certificate(-3), now);
        assert_eq!(
            gone.output,
            "CRITICAL: The certificate for www.example.org expired on 2027-03-18 (3 days ago)."
        );

        let untrusted = CertReport {
            chain_error: Some("the certificate is not for www.example.org".to_owned()),
            ..certificate(200)
        };
        let bad = p.judge(&untrusted, now);
        assert_eq!(bad.state, ServiceState::Critical);
        assert!(
            bad.output
                .ends_with(", but the certificate is not for www.example.org.")
        );
        let relaxed = TlsParams::parse(&json!({"check_chain": false})).unwrap_or_else(|e| panic!("{e:?}"));
        let r = relaxed.judge(&untrusted, now);
        assert_eq!(r.state, ServiceState::Ok);
        assert!(r.output.ends_with("TLS 1.3 (trust not checked)."), "{}", r.output);

        let weak = CertReport {
            weak: vec!["an RSA key of 1024 bits (2048 or more is safe)".to_owned()],
            ..certificate(200)
        };
        let w = p.judge(&weak, now);
        assert_eq!(w.state, ServiceState::Warning);
        assert!(
            w.output
                .ends_with("but it uses an RSA key of 1024 bits (2048 or more is safe).")
        );
    }

    #[test]
    fn website_sign_in_settings() {
        let basic = HttpParams::parse(&json!({"url": "/login", "auth": "basic", "username": "monitor"}))
            .unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(basic.secrets_needed(), vec!["password"]);
        let e = HttpParams::parse(
            &json!({"url": "http://x.example.org/", "auth": "token", "client_cert": "nope"}),
        )
        .err()
        .unwrap_or_default();
        for k in ["auth", "client_cert"] {
            assert!(e.contains_key(k), "{k}: {e:?}");
        }
        let e =
            HttpParams::parse(&json!({"url": "http://x.example.org/", "auth": "basic", "username": "a:b"}))
                .err()
                .unwrap_or_default();
        for k in ["url", "username"] {
            assert!(e.contains_key(k), "{k}: {e:?}");
        }
        let bearer = HttpParams::parse(&json!({"url": "https://x.example.org/", "auth": "bearer"}))
            .unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(bearer.secrets_needed(), vec!["token"]);
        assert_eq!(secret_context(7, "token"), "service:7:token");
    }

    fn answer(answers: &[&str]) -> DnsReport {
        DnsReport {
            name: "www.example.org".to_owned(),
            answers: answers.iter().map(|a| (*a).to_owned()).collect(),
            response_ms: 12.0,
            serial: None,
        }
    }

    #[test]
    fn dns_settings_and_verdicts() {
        let e = DnsParams::parse(
            &json!({"type": "ANY", "server": "dns.example.org", "expect_only": true,
            "check_serials": true, "name": "bad name", "expect": "x"}),
        )
        .err()
        .unwrap_or_default();
        for k in ["type", "server", "expect", "check_serials", "name"] {
            assert!(e.contains_key(k), "{k}: {e:?}");
        }
        let p = DnsParams::parse(&json!({"server": "10.20.0.2"})).unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(
            p.server,
            Some(
                "10.20.0.2:53"
                    .parse()
                    .unwrap_or_else(|_| SocketAddr::from(([0, 0, 0, 0], 0)))
            )
        );
        let q = p.query(Some("web-01.example.org"), Duration::from_secs(10));
        assert_eq!(q.map(|q| q.name), Some("web-01.example.org".to_owned()));
        assert!(p.query(None, Duration::from_secs(10)).is_none());

        let ok = p.judge(&answer(&["10.20.0.10", "10.20.0.11"]), None);
        assert_eq!(
            (ok.state, ok.output.as_str()),
            (
                ServiceState::Ok,
                "OK: www.example.org A: 10.20.0.10, 10.20.0.11 (12 ms)."
            )
        );
        let want = DnsParams::parse(&json!({"expect": ["10.20.0.10", "10.20.0.12"]}))
            .unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(
            want.judge(&answer(&["10.20.0.10", "10.20.0.11"]), None).output,
            "CRITICAL: www.example.org A: 10.20.0.10, 10.20.0.11 (12 ms), but 10.20.0.12 was not in the answer."
        );
        let only =
            DnsParams::parse(&json!({"type": "mx", "expect": ["10 Mail.Example.org."], "expect_only": true}))
                .unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(
            only.judge(&answer(&["10 mail.example.org"]), None).state,
            ServiceState::Ok
        );
        assert!(
            only.judge(&answer(&["10 mail.example.org", "20 evil.example.net"]), None)
                .output
                .ends_with("but 20 evil.example.net was not expected.")
        );
        let slow =
            DnsParams::parse(&json!({"warn_ms": 10, "crit_ms": 100})).unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(
            slow.judge(&answer(&["10.20.0.10"]), None).state,
            ServiceState::Warning
        );

        let soa = DnsParams::parse(&json!({"type": "SOA", "check_serials": true}))
            .unwrap_or_else(|e| panic!("{e:?}"));
        let same = [
            ServerSerial {
                server: "ns1.example.org".to_owned(),
                serial: Ok(5),
            },
            ServerSerial {
                server: "ns2.example.org".to_owned(),
                serial: Ok(5),
            },
        ];
        assert_eq!(
            soa.judge(
                &answer(&["ns1.example.org hostmaster.example.org 5"]),
                Some(&same)
            )
            .state,
            ServiceState::Ok
        );
        let drift = [
            ServerSerial {
                server: "ns1.example.org".to_owned(),
                serial: Ok(5),
            },
            ServerSerial {
                server: "ns2.example.org".to_owned(),
                serial: Ok(4),
            },
        ];
        let d = soa.judge(
            &answer(&["ns1.example.org hostmaster.example.org 5"]),
            Some(&drift),
        );
        assert_eq!(d.state, ServiceState::Warning);
        assert!(
            d.output
                .ends_with("disagree on the serial (ns1.example.org 5, ns2.example.org 4)."),
            "{}",
            d.output
        );
    }
    fn domain_report(expires: i64, registrar: Option<&str>) -> DomainReport {
        DomainReport {
            domain: "example.org".to_owned(),
            expires,
            expires_on: "2027-08-13".to_owned(),
            registrar: registrar.map(str::to_owned),
            source: "RDAP",
        }
    }

    #[test]
    fn domain_settings_and_names() {
        let p = DomainParams::parse(&json!({})).unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!((p.warn_days, p.crit_days, p.domain.as_deref()), (30, 7, None));
        assert_eq!(
            p.domain_for(Some("www.shop.Example.org.")),
            Some("example.org".to_owned())
        );
        assert_eq!(p.domain_for(Some("10.20.0.10")), None);
        assert_eq!(p.domain_for(Some("core-sw-01")), None);
        assert_eq!(p.domain_for(None), None);
        let uk = DomainParams::parse(&json!({"domain": "example.co.uk"})).unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(
            uk.domain_for(Some("www.example.co.uk")),
            Some("example.co.uk".to_owned())
        );
        let e = DomainParams::parse(&json!({"domain": "bad name", "warn_days": 3, "crit_days": 10, "x": 1}))
            .err()
            .unwrap_or_default();
        assert!(
            e.contains_key("domain") && e.contains_key("warn_days") && e.contains_key("x"),
            "{e:?}"
        );
    }

    #[test]
    fn domain_judging() {
        let p = DomainParams::parse(&json!({})).unwrap_or_else(|e| panic!("{e:?}"));
        let now = 1_800_000_000;
        let day = 86_400;
        let ok = p.judge(
            &domain_report(now + 90 * day + 60, Some("Example Registrar\u{7}")),
            now,
        );
        assert_eq!(ok.state, ServiceState::Ok);
        assert!(
            ok.output.starts_with(
                "OK: Domain example.org expires in 90 days (2027-08-13), registrar Example Registrar"
            ),
            "{}",
            ok.output
        );
        assert!(!ok.output.contains('\u{7}'));
        assert_eq!(ok.values[0].metric, "days_left");
        assert_eq!(ok.values[0].value, Some(90.0));
        assert_eq!(
            p.judge(&domain_report(now + 20 * day + 60, None), now).state,
            ServiceState::Warning
        );
        let crit = p.judge(&domain_report(now + 3 * day + 60, None), now);
        assert_eq!(crit.state, ServiceState::Critical);
        assert!(crit.output.ends_with("limit 7 days."), "{}", crit.output);
        let gone = p.judge(&domain_report(now - 2 * day, None), now);
        assert_eq!(gone.state, ServiceState::Critical);
        assert!(
            gone.output.contains("expired on 2027-08-13 (2 days ago)"),
            "{}",
            gone.output
        );
    }

    #[tokio::test]
    async fn domain_lookup_failure_is_unknown() {
        let probe = Domain::new();
        let mut spec = CheckSpec {
            id: CheckId::Service(1),
            host_id: 1,
            service: "Domain".to_owned(),
            kind: ProbeKind::Domain,
            target: Some("10.20.0.10".to_owned()),
            params: json!({}),
            secrets: json!({}),
            interval: 43_200,
            retry_interval: 3_600,
            max_attempts: 3,
            device: None,
        };
        let out = probe.run(&spec, Duration::from_secs(5)).await;
        assert_eq!(out.state, ServiceState::Unknown);
        assert!(out.output.contains("Enter the domain"), "{}", out.output);
        spec.params = json!({"domain": "nope"});
        assert_eq!(
            probe.run(&spec, Duration::from_secs(5)).await.state,
            ServiceState::Unknown
        );
    }

    #[test]
    fn dates() {
        let day = |d: &str| d.parse().unwrap_or(jiff::civil::Date::ZERO);
        let p = DateParams::parse(
            &json!({"field_id": 4, "date": "2027-03-01", "warn_days": 60, "high_days": 14}),
        )
        .unwrap_or_else(|e| panic!("{e:?}"));
        for (today, said) in [
            ("2026-12-24", "OK: March 1, 2027 is in 67 days."),
            (
                "2026-12-31",
                "WARNING: March 1, 2027 is in 60 days, limit 60 days.",
            ),
            (
                "2027-02-14",
                "WARNING: March 1, 2027 is in 15 days, limit 60 days.",
            ),
            (
                "2027-02-15",
                "CRITICAL: March 1, 2027 is in 14 days, limit 14 days.",
            ),
            ("2027-02-28", "CRITICAL: March 1, 2027 is tomorrow."),
            ("2027-03-01", "CRITICAL: March 1, 2027 is today."),
            ("2027-03-02", "CRITICAL: March 1, 2027 was 1 day ago."),
        ] {
            assert_eq!(p.judge(day(today)).output, said);
        }
        // Still the day before in Texas.
        let now = "2027-03-01T03:00:00Z"
            .parse()
            .unwrap_or(jiff::Timestamp::UNIX_EPOCH);
        assert_eq!(p.today(now), day("2027-03-01"));
        let there = DateParams {
            time_zone: Some("America/Chicago".to_owned()),
            ..p
        };
        assert_eq!(there.today(now), day("2027-02-28"));
        assert!(DateParams::parse(&json!({"date": "2027-02-30"})).is_err());
    }
}
