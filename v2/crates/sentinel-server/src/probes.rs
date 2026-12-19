//! The probes this server runs, as scheduler [`Probe`]s: they read the
//! service's `params`, run a `sentinel_probes` check, and turn the report
//! into a state, an output line and measured values. Task D5: ICMP and TCP.
//! Developer notes: `v2/docs/dev/probes.md`; user-facing:
//! `v2/help/ping-and-port-checks.md`.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use sentinel_probes::icmp::{PingOptions, PingReport, Pinger};
use sentinel_probes::tcp::{self, TcpOptions, TcpReport};
use sentinel_state::ServiceState;
use sentinel_store::metrics::Kind;
use serde_json::Value;

use crate::ingest::Measured;
use crate::scheduler::{CheckSpec, Probe, ProbeFuture, ProbeKind, ProbeOutput, Probes};

/// Every probe this build has.
pub fn all() -> Probes {
    let mut p = Probes::default();
    p.register(ProbeKind::Icmp, Arc::new(Icmp::default()))
        .register(ProbeKind::Tcp, Arc::new(Tcp));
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

fn text(params: &Value, key: &str, max: usize, errors: &mut ParamErrors) -> Option<String> {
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

fn flag(params: &Value, key: &str, default: bool, errors: &mut ParamErrors) -> bool {
    match params.get(key) {
        None | Some(Value::Null) => default,
        Some(Value::Bool(b)) => *b,
        Some(_) => {
            errors.insert(key.to_owned(), "Enter true or false.".to_owned());
            default
        }
    }
}

fn unknown_keys(params: &Value, known: &[&str], errors: &mut ParamErrors) {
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

fn word(s: ServiceState) -> &'static str {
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

fn unknown(why: impl Into<String>) -> ProbeOutput {
    ProbeOutput::new(ServiceState::Unknown, format!("UNKNOWN: {}", why.into()))
}

fn bad_params(errors: &ParamErrors) -> ProbeOutput {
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

/// Checks a service's params for its kind; the errors are per field. Kinds
/// whose probe is not built yet accept any object.
pub fn check_params(kind: ProbeKind, params: &Value) -> Result<(), ParamErrors> {
    match kind {
        ProbeKind::Icmp => PingParams::parse(params).map(|_| ()),
        ProbeKind::Tcp => TcpParams::parse(params).map(|_| ()),
        _ if params.is_object() => Ok(()),
        _ => Err(ParamErrors::from([(
            String::new(),
            "Settings must be an object.".to_owned(),
        )])),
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
        assert!(check_params(ProbeKind::Tcp, &json!({"port": 0})).is_err());
    }
}
