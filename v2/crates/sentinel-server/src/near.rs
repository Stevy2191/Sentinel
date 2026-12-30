//! How close each check is to the value where it warns: 88% of a disk that
//! warns at 90% is 0.98 of the way. For the Overview's "Closest to limits"
//! and heat maps. Developer notes: `v2/docs/dev/overview-pages.md`.

use sentinel_profiles::format::{Limits, Pair};
use sentinel_store::StoreError;
use sentinel_store::overview_boxes::{self, Reading};
use serde_json::Value;
use sqlx::PgConnection;

use crate::rules::{Check, Evaluator};
use crate::{agents, devices};

/// A check with a limit, and how close it is.
#[derive(Debug, Clone, PartialEq)]
pub struct Near {
    /// Service.
    pub service_id: i64,
    /// Its host.
    pub host_id: i64,
    /// Service name.
    pub service: String,
    /// What was measured.
    pub metric: String,
    /// The value now.
    pub value: f64,
    /// Its unit.
    pub unit: String,
    /// Where it warns.
    pub limit: f64,
    /// It warns when the value is lower, not higher.
    pub below: bool,
    /// How far along it is: 0 is far away, 1 and more is at the limit.
    pub part: f64,
}

/// How close a value is to the first limit it would reach: (part, limit,
/// below).
fn closest(value: f64, limits: &Limits) -> Option<(f64, f64, bool)> {
    let first = |p: Option<Pair>| p.and_then(|p| p.warning.or(p.critical));
    // Shares make sense only of numbers above zero.
    let high = first(limits.high)
        .filter(|l| *l > 0.0)
        .map(|l| ((value / l).max(0.0), l, false));
    let low = first(limits.low)
        .filter(|l| *l > 0.0)
        .map(|l| (if value > 0.0 { l / value } else { f64::INFINITY }, l, true));
    [high, low]
        .into_iter()
        .flatten()
        .max_by(|a, b| a.0.total_cmp(&b.0))
}

/// Limits that are in the settings of a check itself. The usual ones are
/// those of `probes.rs`.
fn of_settings(kind: &str, metric: &str, params: &Value) -> Limits {
    let number = |key: &str| params.get(key).and_then(Value::as_f64);
    let pair = |warning: Option<f64>, critical: Option<f64>| {
        (warning.is_some() || critical.is_some()).then_some(Pair {
            warning,
            critical,
            ..Pair::default()
        })
    };
    let high = |key: &str, usual: f64| pair(Some(number(key).unwrap_or(usual)), None);
    let mut out = Limits::default();
    match (kind, metric) {
        ("icmp" | "latency", "rtt_avg" | "rtt_median") => out.high = high("warn_rtt_ms", 100.0),
        ("icmp", "loss") => out.high = high("warn_loss_pct", 20.0),
        ("latency", "loss") => out.high = high("warn_loss_pct", 10.0),
        ("tcp", "connect_time") | ("http" | "dns", "response_time") => {
            out.high = pair(number("warn_ms"), number("crit_ms"));
        }
        ("tls" | "domain", "days_left") => out.low = high("warn_days", 30.0),
        ("date", "days_left") => out.low = high("warn_days", 60.0),
        ("http", "value") => {
            out.high = pair(number("value_warn_high"), number("value_crit_high"));
            out.low = pair(number("value_warn_low"), number("value_crit_low"));
        }
        ("snmp", "value") => {
            out.high = pair(number("warn_high"), number("crit_high"));
            out.low = pair(number("warn_low"), number("crit_low"));
        }
        _ => {}
    }
    out
}

/// The limits that go for a reading: the check's own, a rule's, or the usual.
fn limits(eval: &Evaluator, r: &Reading) -> Limits {
    if !devices::metrics(&r.params).contains(&r.metric.as_str()) {
        return of_settings(&r.kind, &r.metric, &r.params);
    }
    let check = Check {
        name: &r.service,
        kind: &r.kind,
        port_role: r.port_role.as_deref(),
    };
    if let Some(set) = devices::levels(eval, r.host_id, check, &r.params).get(&r.metric) {
        return *set;
    }
    let profile = match r.kind.as_str() {
        "snmp" => devices::profile_levels(r.profile.as_deref(), &r.metric),
        "agent" => r
            .system
            .as_deref()
            .and_then(agents::checks::profile_of)
            .and_then(|p| devices::profile_levels(Some(&p), &r.metric)),
        _ => None,
    };
    profile
        .map(|(_, limits)| limits)
        .or_else(|| devices::port_check::usual_levels(&r.metric))
        .unwrap_or_default()
}

/// Every check that has a limit, the closest first. A check that looks at
/// several numbers is there once, with the closest of them.
pub async fn all(conn: &mut PgConnection) -> Result<Vec<Near>, StoreError> {
    let readings = overview_boxes::readings(conn).await?;
    if readings.is_empty() {
        return Ok(Vec::new());
    }
    let eval = Evaluator::load(conn).await?;
    let mut out: Vec<Near> = readings
        .into_iter()
        .filter_map(|r| {
            let (part, limit, below) = closest(r.value, &limits(&eval, &r))?;
            Some(Near {
                service_id: r.id,
                host_id: r.host_id,
                service: r.service,
                metric: r.metric,
                value: r.value,
                unit: r.unit,
                limit,
                below,
                part,
            })
        })
        .collect();
    out.sort_by(|a, b| b.part.total_cmp(&a.part).then(a.service_id.cmp(&b.service_id)));
    let mut seen = std::collections::HashSet::new();
    out.retain(|n| seen.insert(n.service_id));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn part(kind: &str, metric: &str, params: &Value, value: f64) -> Option<(f64, f64, bool)> {
        closest(value, &of_settings(kind, metric, params))
    }

    #[test]
    fn how_close_a_value_is_to_its_limit() {
        assert_eq!(
            part("icmp", "rtt_avg", &json!({}), 50.0),
            Some((0.5, 100.0, false))
        );
        let own = json!({"warn_rtt_ms": 40});
        assert_eq!(part("icmp", "rtt_avg", &own, 50.0), Some((1.25, 40.0, false)));
        // Fewer days left is closer.
        assert_eq!(
            part("tls", "days_left", &json!({}), 60.0),
            Some((0.5, 30.0, true))
        );
        let expired = part("tls", "days_left", &json!({}), -2.0).map(|p| p.0);
        assert_eq!(expired, Some(f64::INFINITY));
        // No limit was set.
        assert_eq!(part("http", "response_time", &json!({}), 60.0), None);
        // The closer of two limits counts.
        let both = json!({"warn_high": 80, "crit_low": 10});
        assert_eq!(part("snmp", "value", &both, 20.0), Some((0.5, 10.0, true)));
        assert_eq!(part("snmp", "value", &both, 60.0), Some((0.75, 80.0, false)));
    }
}
