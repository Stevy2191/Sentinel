//! What Sentinel 1 and this server say of the same devices, side by side
//! (phase 3, J2): `sentinel-server compare-v1`. It only reads, and it goes
//! away once nobody runs Sentinel 1 any more.
//! Developer notes: `v2/docs/dev/compare-v1.md`.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write as _;
use std::str::FromStr;

use anyhow::Context;
use sqlx::postgres::{PgConnectOptions, PgConnection};
use sqlx::{ConnectOptions, FromRow};

/// Longer lists end with how many more there are.
const LISTED: usize = 40;
/// So many hours are needed to say that a value differs.
const HOURS: usize = 3;
/// Two averages of an hour differ by this share at most: neither server
/// asks at the same second.
const SHARE: f64 = 0.1;
/// So much of the hours may differ, as for a burst that one of them caught.
const ODD_HOURS: f64 = 0.1;

/// A value of Sentinel 1, what it is here, what it has to be multiplied
/// with, and how far apart the two may be in any case.
const SAME: &[(&str, &str, f64, f64)] = &[
    ("if_in_bps", "port.in", 1.0, 20_000.0),
    ("if_out_bps", "port.out", 1.0, 20_000.0),
    // Both directions together: for most ports only that is kept here.
    ("if_errors", "port.errors", 1.0 / 60.0, 0.1),
    ("if_discards", "port.discards", 1.0 / 60.0, 0.1),
    ("ups_charge_pct", "battery_charge", 1.0, 2.0),
    ("ups_runtime_min", "battery_minutes", 1.0, 3.0),
    ("ups_load_pct", "ups_load", 1.0, 2.0),
    ("ups_input_v", "input_voltage", 1.0, 2.0),
    ("ups_output_v", "output_voltage", 1.0, 2.0),
    ("ups_battery_temp_c", "temperature", 1.0, 2.0),
    ("cisco_cpu_5min", "cpu_pct", 1.0, 5.0),
    ("cisco_mem_used_pct", "memory_pct", 1.0, 3.0),
    ("cisco_mem_pool_used_pct", "memory_pct", 1.0, 3.0),
    ("cisco_temp_envmon", "temperature", 1.0, 2.0),
    ("cisco_temp_sensor", "temperature", 1.0, 2.0),
];

/// Averages by hour (Unix seconds).
type Hours = BTreeMap<i64, f64>;

#[derive(Debug, Clone, FromRow)]
struct Device {
    id: String,
    name: String,
    address: String,
    dns_name: String,
    model: String,
    serial: String,
}

#[derive(Debug, Clone, PartialEq, Eq, FromRow)]
struct Port {
    /// What values call it.
    id: String,
    if_index: i64,
    name: String,
    description: String,
    speed: i64,
    state: String,
}

#[derive(Debug, FromRow)]
struct Point {
    metric: String,
    instance: String,
    label: String,
    hour: i64,
    value: f64,
}

/// What came out.
#[derive(Debug, Default)]
pub struct Report {
    /// Devices on both.
    pub devices: usize,
    /// Ports on both.
    pub ports: usize,
    /// Values on both, with enough hours to compare.
    pub values: usize,
    /// Those that agree.
    pub same: usize,
    /// Everything that differs, in words.
    pub differences: Vec<String>,
    /// What was not compared, and why.
    pub notes: Vec<String>,
}

impl std::fmt::Display for Report {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        writeln!(
            f,
            "{} devices and {} ports are in both. Of {} values, {} agree.",
            self.devices, self.ports, self.values, self.same
        )?;
        for (title, lines) in [("Differences", &self.differences), ("Not compared", &self.notes)] {
            writeln!(f, "\n{title}: {}", lines.len())?;
            for l in lines {
                writeln!(f, "  {l}")?;
            }
        }
        Ok(())
    }
}

/// Compares the last `days` days. `v1` is the address of Sentinel 1's
/// database, best with a user that can only read.
pub async fn compare(v1: &str, v2: &mut PgConnection, days: u32) -> anyhow::Result<Report> {
    let mut v1 = PgConnectOptions::from_str(v1)
        .context("the address of Sentinel 1's database")?
        .options([("default_transaction_read_only", "on")])
        .connect()
        .await
        .context("Sentinel 1's database cannot be reached")?;
    let mut report = Report::default();
    let theirs: Vec<Device> = sqlx::query_as(
        "SELECT id::text AS id, name, host AS address, host AS dns_name, coalesce(model, '') AS model, coalesce(serial, '') AS serial
         FROM devices WHERE enabled ORDER BY lower(name)",
    )
    .fetch_all(&mut v1)
    .await
    .context("this is no database of Sentinel 1 with network devices")?;
    let ours: Vec<Device> = sqlx::query_as(
        "SELECT h.id::text AS id, h.name, coalesce(host(h.address), '') AS address, coalesce(h.dns_name, '') AS dns_name,
                coalesce(i.facts->>'model', '') AS model, coalesce(i.facts->>'serial', '') AS serial
         FROM hosts h JOIN snmp_devices d ON d.host_id = h.id
         LEFT JOIN host_inventory i ON i.host_id = h.id AND i.item = $1 AND i.gone_at IS NULL
         WHERE h.kept_at IS NULL AND d.looked_at IS NOT NULL",
    )
    .bind(sentinel_store::host_inventory::ITSELF)
    .fetch_all(&mut *v2)
    .await?;
    for d in &theirs {
        let Some(o) = twin(d, &ours) else {
            report.notes.push(format!(
                "{}: Sentinel 2 reads no device with its address or name",
                d.name
            ));
            continue;
        };
        report.devices += 1;
        for (what, a, b) in [
            ("model", &d.model, &o.model),
            ("serial number", &d.serial, &o.serial),
        ] {
            if !a.is_empty() && !same_text(a, b) {
                report
                    .differences
                    .push(format!("{}: {what} {a:?} and {b:?}", d.name));
            }
        }
        let a = ports_v1(&mut v1, &d.id).await?;
        let b = ports_v2(v2, &o.id).await?;
        let pairs = ports(&d.name, &a, &b, &mut report);
        let a = points_v1(&mut v1, &d.id, days).await?;
        let b = points_v2(v2, &o.id, days).await?;
        values(&d.name, &pairs, a, b, &mut report);
    }
    Ok(report)
}

/// The same device here: by address, or else by name.
fn twin<'a>(d: &Device, ours: &'a [Device]) -> Option<&'a Device> {
    let by = |f: &dyn Fn(&Device) -> bool| {
        let mut all = ours.iter().filter(|o| f(o));
        // Two of them: neither.
        all.next().filter(|_| all.next().is_none())
    };
    by(&|o| o.address.eq_ignore_ascii_case(&d.address) || o.dns_name.eq_ignore_ascii_case(&d.address))
        .or_else(|| by(&|o| o.name.eq_ignore_ascii_case(&d.name)))
}

/// Not in spaces and case.
fn same_text(a: &str, b: &str) -> bool {
    let plain = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    plain(a) == plain(b)
}

async fn ports_v1(conn: &mut PgConnection, device: &str) -> sqlx::Result<Vec<Port>> {
    sqlx::query_as(
        "SELECT id::text AS id, if_index::bigint AS if_index, coalesce(name, descr, '') AS name,
                coalesce(alias, '') AS description, coalesce(speed_bps, 0) AS speed,
                coalesce(oper_status, '') AS state
         FROM device_interfaces WHERE device_id = $1::uuid AND present ORDER BY if_index",
    )
    .bind(device)
    .fetch_all(conn)
    .await
}

async fn ports_v2(conn: &mut PgConnection, host: &str) -> sqlx::Result<Vec<Port>> {
    sqlx::query_as(
        "SELECT id::text AS id, if_index, name, description, coalesce(speed_bps, 0) AS speed, oper_status AS state
         FROM interfaces WHERE host_id = $1::bigint AND if_index IS NOT NULL AND gone_at IS NULL ORDER BY if_index",
    )
    .bind(host)
    .fetch_all(conn)
    .await
}

/// Lays the ports beside each other: which one of theirs is which of ours.
fn ports(
    device: &str,
    theirs: &[Port],
    ours: &[Port],
    report: &mut Report,
) -> HashMap<String, (String, String)> {
    let mut pairs = HashMap::new();
    let mut says = |what: String| report.differences.push(format!("{device}: {what}"));
    let here: HashMap<i64, &Port> = ours.iter().map(|p| (p.if_index, p)).collect();
    let mut missing: Vec<&str> = Vec::new();
    for a in theirs {
        let Some(b) = here.get(&a.if_index) else {
            missing.push(&a.name);
            continue;
        };
        report.ports += 1;
        pairs.insert(a.id.clone(), (b.id.clone(), b.name.clone()));
        if a.speed > 0 && a.speed != b.speed {
            says(format!("{}: speed {} and {}", b.name, a.speed, b.speed));
        }
        if !same_text(&a.description, &b.description) {
            says(format!(
                "{}: description {:?} and {:?}",
                b.name, a.description, b.description
            ));
        }
        // Both write it their own way: "lowerLayerDown", "lower_layer_down".
        let plain = |s: &str| s.replace('_', "").to_lowercase();
        if !a.state.is_empty() && plain(&a.state) != plain(&b.state) {
            says(format!("{}: {} and {} right now", b.name, a.state, b.state));
        }
    }
    let there: HashSet<i64> = theirs.iter().map(|p| p.if_index).collect();
    let new: Vec<&str> = ours
        .iter()
        .filter(|p| !there.contains(&p.if_index))
        .map(|p| p.name.as_str())
        .collect();
    for (which, names) in [("only in Sentinel 1", missing), ("only in Sentinel 2", new)] {
        if !names.is_empty() {
            says(format!("ports {which}: {}", listed(&names)));
        }
    }
    pairs
}

fn listed(names: &[&str]) -> String {
    let mut out = names.iter().take(LISTED).copied().collect::<Vec<_>>().join(", ");
    if names.len() > LISTED {
        write!(out, " and {} more", names.len() - LISTED).ok();
    }
    out
}

async fn points_v1(conn: &mut PgConnection, device: &str, days: u32) -> sqlx::Result<Vec<Point>> {
    sqlx::query_as(
        "SELECT v.metric, coalesce(s.interface_id::text, s.instance) AS instance, s.label,
                extract(epoch FROM r.bucket)::bigint AS hour, sum(r.vsum / r.n)::float8 AS value
         FROM metrics.series s JOIN metrics.samples_1h r ON r.series_id = s.id
         CROSS JOIN LATERAL (SELECT regexp_replace(s.metric, '^if_(in|out)_(errors|discards)_pm$', 'if_\\2') AS metric) v
         WHERE s.device_id = $1::uuid AND v.metric = ANY($2) AND r.n > 0
           AND r.bucket >= now() - make_interval(days => $3) AND r.bucket < date_trunc('hour', now())
         GROUP BY 1, 2, 3, 4",
    )
    .bind(device)
    .bind(SAME.iter().map(|s| s.0).collect::<Vec<_>>())
    .bind(i32::try_from(days).unwrap_or(i32::MAX))
    .fetch_all(conn)
    .await
}

async fn points_v2(conn: &mut PgConnection, host: &str, days: u32) -> sqlx::Result<Vec<Point>> {
    sqlx::query_as(
        "SELECT s.metric, s.instance, s.instance AS label,
                extract(epoch FROM r.bucket)::bigint AS hour, r.avg AS value
         FROM series s JOIN metrics_1h r ON r.series_id = s.id
         WHERE s.host_id = $1::bigint AND s.service = '@device' AND s.metric = ANY($2) AND r.avg IS NOT NULL
           AND r.bucket >= now() - make_interval(days => $3) AND r.bucket < date_trunc('hour', now())",
    )
    .bind(host)
    .bind(SAME.iter().map(|s| s.1).collect::<Vec<_>>())
    .bind(i32::try_from(days).unwrap_or(i32::MAX))
    .fetch_all(conn)
    .await
}

/// By value and which one, with what people call that one.
fn grouped(points: Vec<Point>) -> BTreeMap<String, BTreeMap<String, (String, Hours)>> {
    let mut out: BTreeMap<String, BTreeMap<String, (String, Hours)>> = BTreeMap::new();
    for p in points {
        let one = out.entry(p.metric).or_default().entry(p.instance).or_default();
        one.0 = p.label;
        one.1.insert(p.hour, p.value);
    }
    out
}

fn values(
    device: &str,
    pairs: &HashMap<String, (String, String)>,
    theirs: Vec<Point>,
    ours: Vec<Point>,
    report: &mut Report,
) {
    let (theirs, ours) = (grouped(theirs), grouped(ours));
    let none = BTreeMap::new();
    for (theirs_is, ours_is, times, near) in SAME {
        let Some(a) = theirs.get(*theirs_is) else { continue };
        let b = ours.get(*ours_is).unwrap_or(&none);
        let mut alone = 0;
        for (instance, (label, hours)) in a {
            let found = if theirs_is.starts_with("if_") {
                pairs
                    .get(instance)
                    .and_then(|(id, name)| Some((name.clone(), &b.get(id)?.1)))
            } else {
                b.iter()
                    .find(|(i, _)| !label.is_empty() && same_text(i, label))
                    // There is only one, whatever it is called.
                    .or_else(|| b.iter().next().filter(|_| a.len() == 1 && b.len() == 1))
                    .map(|(i, (_, h))| (i.clone(), h))
            };
            let Some((name, here)) = found else {
                alone += 1;
                continue;
            };
            match apart(hours, here, *times, *near) {
                None => alone += 1,
                Some(odd) => {
                    report.values += 1;
                    if odd.is_empty() {
                        report.same += 1;
                    } else {
                        let of = if name.is_empty() {
                            String::new()
                        } else {
                            format!("{name}: ")
                        };
                        report.differences.push(format!("{device}: {of}{ours_is}: {odd}"));
                    }
                }
            }
        }
        if alone > 0 {
            report.notes.push(format!(
                "{device}: {alone} of {} {theirs_is}: Sentinel 2 keeps no graph of it, or not long enough",
                a.len()
            ));
        }
    }
}

/// How two rows of averages differ, in words; empty when they agree. `None`
/// without enough hours in both.
fn apart(theirs: &Hours, ours: &Hours, times: f64, near: f64) -> Option<String> {
    let both: Vec<(i64, f64, f64)> = theirs
        .iter()
        .filter_map(|(hour, a)| Some((*hour, a * times, *ours.get(hour)?)))
        .collect();
    if both.len() < HOURS {
        return None;
    }
    let far = |a: f64, b: f64| (a - b).abs() > near.max(SHARE * a.abs().max(b.abs()));
    let odd: Vec<_> = both.iter().filter(|(_, a, b)| far(*a, *b)).collect();
    #[allow(clippy::cast_precision_loss)]
    if (odd.len() as f64) <= ODD_HOURS * both.len() as f64 {
        return Some(String::new());
    }
    let worst = odd
        .iter()
        .max_by(|x, y| (x.1 - x.2).abs().total_cmp(&(y.1 - y.2).abs()))?;
    let when = jiff::Timestamp::from_second(worst.0)
        .map(|t| t.strftime("%Y-%m-%d %H:%M UTC").to_string())
        .unwrap_or_default();
    Some(format!(
        "{} of {} hours differ, most at {when}: {} and {}",
        odd.len(),
        both.len(),
        short(worst.1),
        short(worst.2)
    ))
}

fn short(n: f64) -> String {
    if n.abs() >= 1_000.0 {
        format!("{n:.0}")
    } else {
        format!("{n:.1}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hours(values: &[f64]) -> Hours {
        (0..).step_by(3600).zip(values.iter().copied()).collect()
    }

    #[test]
    fn small_differences_do_not_count() {
        let same = |a: &[f64], b: &[f64], times, near| {
            apart(&hours(a), &hours(b), times, near).map(|s| s.is_empty())
        };
        // Within a tenth, or within what is near anyway.
        assert_eq!(
            same(&[1e6, 2e6, 3e6], &[1.05e6, 1.9e6, 3e6], 1.0, 2e4),
            Some(true)
        );
        assert_eq!(same(&[10.0, 0.0, 5.0], &[900.0, 0.0, 20.0], 1.0, 2e4), Some(true));
        // One hour of twenty can be a burst.
        let (a, mut b) = ([50.0; 20], [50.0; 20]);
        b[3] = 90.0;
        assert_eq!(same(&a, &b, 1.0, 2.0), Some(true));
        assert_eq!(same(&[50.0; 4], &[60.0; 4], 1.0, 2.0), Some(false));
        // Too little to say.
        assert_eq!(same(&[50.0; 2], &[60.0; 4], 1.0, 2.0), None);
        let said = apart(&hours(&[50.0; 4]), &hours(&[50.0, 60.0, 80.0, 60.0]), 1.0, 2.0);
        assert_eq!(
            said.as_deref(),
            Some("3 of 4 hours differ, most at 1970-01-01 02:00 UTC: 50.0 and 80.0")
        );
    }
}
