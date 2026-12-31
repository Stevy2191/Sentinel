//! Site-to-site VPN tunnels of a firewall (phase 4, F6): up or down, where
//! they go and how much goes through. Developer notes:
//! `v2/docs/dev/vpn-tunnels.md`.
//!
//! A FortiGate has a row for each phase 2. People know the phase 1 as "the
//! tunnel", so its rows are one here.

use std::collections::BTreeMap;
use std::net::Ipv4Addr;
use std::time::{Duration, Instant};

use ipnet::Ipv4Subnets;
use sentinel_profiles::format::{BuiltIn, Recommend, State};
use sentinel_profiles::{Oid as ProfileOid, Profile};
use sentinel_snmp::{Device, SnmpError, Value};

use super::health::{Column, Index, Sample, column, instances, sample};
use super::look::clean;
use super::values::Reading;

/// The state of a tunnel, as a check looks at it.
pub const STATE: &str = "tunnel_state";
/// What comes in through it.
pub const IN: &str = "tunnel_in";
/// What goes out through it.
pub const OUT: &str = "tunnel_out";
/// The address of its other end.
pub const GATEWAY: &str = "tunnel_gateway";
/// The address of its end here.
pub const LOCAL: &str = "tunnel_local";
/// The networks behind the other end.
pub const NETWORKS: &str = "tunnel_networks";

/// `fgVpnTunEntry`, by phase 1 and phase 2: all but dial-up tunnels.
const FORTINET: [u32; 13] = [1, 3, 6, 1, 4, 1, 12356, 101, 12, 2, 2, 1, 0];
const PHASE_1: u32 = 2;
const PHASE_2: u32 = 3;
const REMOTE: u32 = 4;
const HERE: u32 = 6;
const FIRST: u32 = 11;
const LAST: u32 = 12;
const BYTES_IN: u32 = 18;
const BYTES_OUT: u32 = 19;
const STATUS: u32 = 20;
const UP: i64 = 2;

/// Names and addresses are read again this often.
const ABOUT_EVERY: Duration = Duration::from_secs(600);
/// Many devices renew their counters only every few seconds.
const SHORTEST: Duration = Duration::from_secs(20);
/// Networks of one tunnel that are named.
const MOST_NETWORKS: usize = 12;

/// What rarely changes about a tunnel.
#[derive(Debug, Clone, Default, PartialEq)]
struct About {
    gateway: Option<Ipv4Addr>,
    local: Option<Ipv4Addr>,
    networks: Vec<String>,
    /// What each part of it is called.
    parts: BTreeMap<Index, String>,
}

/// The tunnels of a device between polls.
#[derive(Debug, Default)]
pub struct Tunnels {
    when: Option<Instant>,
    rows: Vec<Index>,
    /// By name.
    about: BTreeMap<String, About>,
    /// Bytes in and out by row, and when they were read.
    counters: Option<(Instant, BTreeMap<Index, [u64; 2]>)>,
}

fn oid(n: u32) -> ProfileOid {
    let mut all = FORTINET.to_vec();
    if let Some(last) = all.last_mut() {
        *last = n;
    }
    ProfileOid(all)
}

fn ip(v: Option<&Value>) -> Option<Ipv4Addr> {
    match v? {
        Value::Ip(a) => Some(*a),
        _ => None,
    }
}

/// The networks from a first to a last address, as people write them.
fn networks(first: Option<Ipv4Addr>, last: Option<Ipv4Addr>) -> Vec<String> {
    let (Some(first), Some(last)) = (first, last) else {
        return Vec::new();
    };
    if first.is_unspecified() && (last.is_unspecified() || last.is_broadcast()) {
        return vec!["0.0.0.0/0".to_owned()];
    }
    // Some give the mask instead of the last address; then nothing is sure.
    if last < first {
        return Vec::new();
    }
    let all: Vec<_> = Ipv4Subnets::new(first, last, 0).take(3).collect();
    match all[..] {
        [one] => vec![one.to_string()],
        _ => vec![format!("{first} to {last}")],
    }
}

/// What a phase 2 is called: its name, unless that is the one of the tunnel,
/// and the network it is for. One name can stand for several networks.
fn part(name: Option<String>, networks: &[String]) -> String {
    match (name, networks.first()) {
        (Some(name), Some(net)) => format!("{name} ({net})"),
        (Some(one), None) => one,
        (None, Some(net)) => net.clone(),
        (None, None) => "a part".to_owned(),
    }
}

/// The state of a tunnel, from those of its parts: which are up.
fn state(parts: &[(&str, bool)]) -> (State, String) {
    let down: Vec<&str> = parts.iter().filter(|p| !p.1).map(|p| p.0).collect();
    if down.is_empty() {
        (State::Ok, "Up".to_owned())
    } else if down.len() == parts.len() {
        (State::Critical, "Down".to_owned())
    } else {
        (State::Warning, format!("Up, but not for {}", down.join(", ")))
    }
}

/// Bits per second between two readings. Nothing when a counter began again,
/// as when the tunnel was built anew.
fn rate(
    before: &BTreeMap<Index, [u64; 2]>,
    now: &BTreeMap<Index, [u64; 2]>,
    rows: &[&Index],
    passed: Duration,
) -> Option<[f64; 2]> {
    let mut sum = [0_u64; 2];
    for row in rows {
        let (a, b) = (before.get(*row)?, now.get(*row)?);
        for i in 0..2 {
            sum[i] = sum[i].checked_add(b[i].checked_sub(a[i])?)?;
        }
    }
    #[expect(clippy::cast_precision_loss, reason = "a rate needs no 64 bits")]
    let of = |n: u64| (n as f64 * 8.0 / passed.as_secs_f64()).round();
    Some(sum.map(of))
}

impl Tunnels {
    /// Reads them, when the profile says that the device has some.
    pub async fn read(
        &mut self,
        device: &mut Device,
        profile: &Profile,
        out: &mut Vec<Sample>,
        notes: &mut Vec<Reading>,
    ) -> Result<(), SnmpError> {
        let mut checks = profile.checks.iter();
        let Some((id, c)) = checks.find(|(_, c)| c.built_in == Some(BuiltIn::FortinetTunnels)) else {
            return Ok(());
        };
        let now = Instant::now();
        let due = self.when.is_none_or(|w| now - w >= ABOUT_EVERY);
        // A device without any is not asked at every poll.
        if self.rows.is_empty() && !due {
            return Ok(());
        }
        let status = column(device, &oid(STATUS)).await?;
        if due || !status.keys().eq(self.rows.iter()) {
            self.look(device, &status).await?;
            self.when = Some(now);
        }
        if status.is_empty() {
            self.counters = None;
            return Ok(());
        }
        let mut counters: BTreeMap<Index, [u64; 2]> = BTreeMap::new();
        for (i, n) in [BYTES_IN, BYTES_OUT].into_iter().enumerate() {
            for (row, v) in column(device, &oid(n)).await? {
                let v = match v {
                    Value::Counter64(v) => v,
                    Value::Counter32(v) => v.into(),
                    _ => continue,
                };
                counters.entry(row).or_default()[i] = v;
            }
        }
        let read = Instant::now();
        let before = self.counters.as_ref();
        let too_soon = before.is_some_and(|(at, _)| read - *at < SHORTEST);
        for (name, about) in &self.about {
            let up = |row| status.get(row).and_then(Value::int) == Some(UP);
            let parts: Vec<(&str, bool)> = about.parts.iter().map(|(r, n)| (n.as_str(), up(r))).collect();
            out.push(Sample {
                word: Some(state(&parts)),
                ..sample(id, c, name)
            });
            let rows: Vec<&Index> = about.parts.keys().collect();
            let rates = before
                .filter(|_| !too_soon)
                .and_then(|(at, old)| rate(old, &counters, &rows, read - *at));
            for (n, metric, way) in [(0, IN, "in"), (1, OUT, "out")] {
                let Some(rates) = rates else { break };
                out.push(Sample {
                    name: format!("VPN tunnel {name}, {way}"),
                    metric: metric.to_owned(),
                    unit: "bps".to_owned(),
                    value: Some(rates[n]),
                    recommend: Recommend::Graph,
                    ..sample(id, c, name)
                });
            }
            let mut note = |metric: &str, text: &str| {
                notes.push(Reading::text(metric, name.as_str(), text).named(name.as_str()));
            };
            for (metric, address) in [(GATEWAY, about.gateway), (LOCAL, about.local)] {
                if let Some(a) = address {
                    note(metric, &a.to_string());
                }
            }
            if !about.networks.is_empty() {
                note(NETWORKS, &about.networks.join(", "));
            }
        }
        if !too_soon {
            self.counters = Some((read, counters));
        }
        Ok(())
    }

    /// Reads what they are called and where they go.
    async fn look(&mut self, device: &mut Device, status: &Column) -> Result<(), SnmpError> {
        self.rows = status.keys().cloned().collect();
        self.about.clear();
        if status.is_empty() {
            return Ok(());
        }
        let mut columns: BTreeMap<u32, Column> = BTreeMap::new();
        for n in [PHASE_1, PHASE_2, REMOTE, HERE, FIRST, LAST] {
            columns.insert(n, column(device, &oid(n)).await?);
        }
        self.about = gathered(&self.rows, &columns);
        Ok(())
    }
}

fn gathered(rows: &[Index], columns: &BTreeMap<u32, Column>) -> BTreeMap<String, About> {
    let of = |n: u32, row: &Index| columns.get(&n).and_then(|c| c.get(row));
    let text = |n: u32, row: &Index| of(n, row).and_then(Value::text).and_then(|t| clean(&t));
    // The first number of a row says which phase 1 it is of.
    let mut tunnels: BTreeMap<Index, Vec<&Index>> = BTreeMap::new();
    for row in rows {
        tunnels
            .entry(row.iter().take(1).copied().collect())
            .or_default()
            .push(row);
    }
    let names = tunnels.iter().map(|(n, rows)| {
        let name = rows
            .iter()
            .find_map(|r| text(PHASE_1, r))
            .or_else(|| rows.iter().find_map(|r| text(PHASE_2, r)));
        (n.clone(), name)
    });
    let names = instances(&names.collect());
    let mut all = BTreeMap::new();
    for (n, rows) in tunnels {
        let Some(name) = names.get(&n) else { continue };
        let address = |c: u32| {
            rows.iter()
                .find_map(|r| ip(of(c, r)))
                .filter(|a| !a.is_unspecified())
        };
        let mut about = About {
            gateway: address(REMOTE),
            local: address(HERE),
            ..About::default()
        };
        for row in rows {
            let behind = networks(ip(of(FIRST, row)), ip(of(LAST, row)));
            let part = part(text(PHASE_2, row).filter(|n| n != name), &behind);
            for net in behind {
                if about.networks.len() < MOST_NETWORKS && !about.networks.contains(&net) {
                    about.networks.push(net);
                }
            }
            about.parts.insert(row.clone(), part);
        }
        all.insert(name.clone(), about);
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a(text: &str) -> Option<Ipv4Addr> {
        text.parse().ok()
    }

    #[test]
    fn networks_as_people_write_them() {
        let of = |first: &str, last: &str| networks(a(first), a(last)).join(", ");
        assert_eq!(of("10.20.40.0", "10.20.43.255"), "10.20.40.0/22");
        assert_eq!(of("10.20.40.7", "10.20.40.7"), "10.20.40.7/32");
        assert_eq!(of("10.20.40.10", "10.20.40.20"), "10.20.40.10 to 10.20.40.20");
        assert_eq!(of("0.0.0.0", "255.255.255.255"), "0.0.0.0/0");
        assert_eq!(of("0.0.0.0", "0.0.0.0"), "0.0.0.0/0");
        assert_eq!(of("10.20.40.0", "0.0.0.0"), "");
    }

    #[test]
    fn a_tunnel_is_as_good_as_its_parts() {
        assert_eq!(state(&[("a", true), ("b", true)]).1, "Up");
        assert_eq!(state(&[("a", false)]), (State::Critical, "Down".to_owned()));
        assert_eq!(
            state(&[("lan", true), ("phones", false)]),
            (State::Warning, "Up, but not for phones".to_owned())
        );
    }

    #[test]
    fn a_counter_that_began_again_is_a_gap() {
        let at = |n: &[(u32, u64, u64)]| {
            n.iter()
                .map(|(r, i, o)| (vec![1, *r], [*i, *o]))
                .collect::<BTreeMap<Index, [u64; 2]>>()
        };
        let (one, two) = (vec![1, 1], vec![1, 2]);
        let minute = Duration::from_secs(60);
        let before = at(&[(1, 1000, 0), (2, 500, 60)]);
        let rows = [&one, &two];
        assert_eq!(
            rate(&before, &at(&[(1, 1600, 0), (2, 650, 120)]), &rows, minute),
            Some([100.0, 8.0])
        );
        assert_eq!(
            rate(&before, &at(&[(1, 10, 0), (2, 900, 60)]), &rows, minute),
            None
        );
        assert_eq!(
            rate(&before, &at(&[(1, 1600, 0)]), &rows, minute),
            None,
            "a part is new"
        );
    }

    #[test]
    fn rows_of_one_phase_1_are_one_tunnel() {
        let rows = vec![vec![1, 1], vec![1, 2], vec![2, 1]];
        let text = |all: [&str; 3]| -> Column {
            rows.iter()
                .cloned()
                .zip(all.map(|t| Value::Bytes(t.into())))
                .collect()
        };
        let ips = |all: [&str; 3]| -> Column {
            rows.iter()
                .cloned()
                .zip(all.map(|t| Value::Ip(a(t).unwrap_or(Ipv4Addr::UNSPECIFIED))))
                .collect()
        };
        let columns = BTreeMap::from([
            (PHASE_1, text(["annex", "annex", "shop"])),
            (PHASE_2, text(["lan", "phones", "shop"])),
            (REMOTE, ips(["203.0.113.20", "203.0.113.20", "0.0.0.0"])),
            (FIRST, ips(["10.20.40.0", "10.20.44.0", "10.20.70.0"])),
            (LAST, ips(["10.20.43.255", "10.20.44.255", "10.20.70.255"])),
        ]);
        let all = gathered(&rows, &columns);
        assert_eq!(all.keys().collect::<Vec<_>>(), ["annex", "shop"]);
        assert_eq!(all["annex"].networks, ["10.20.40.0/22", "10.20.44.0/24"]);
        assert_eq!(all["annex"].parts[&vec![1, 2]], "phones (10.20.44.0/24)");
        // It has the name of the tunnel.
        assert_eq!(all["shop"].parts[&vec![2, 1]], "10.20.70.0/24");
        assert_eq!(
            (all["annex"].gateway, all["shop"].gateway),
            (a("203.0.113.20"), None)
        );
    }
}
