//! QoS classes on the ports of a Cisco device (phase 4, F8): how much of
//! each kind of traffic goes through, and how much is dropped. Developer
//! notes: `v2/docs/dev/ip-sla-and-qos.md`.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use sentinel_profiles::format::{BuiltIn, Recommend};
use sentinel_profiles::{Oid as ProfileOid, Profile};
use sentinel_snmp::{Device, Oid, SnmpError, Value};

use super::health::{Column, Sample, column, none_if_refused, sample};
use super::look::clean;
use super::values::Reading;

/// How much of a class is dropped, as a check looks at it.
pub const DROPPED: &str = "qos_dropped_pct";
/// What wants to go through, in bits per second.
pub const OFFERED: &str = "qos_offered";
/// The port it is on.
pub const PORT: &str = "qos_port";
/// `in` or `out`.
pub const WAY: &str = "qos_way";
/// Its name, with that of the class it is in.
pub const CLASS: &str = "qos_class";
/// Classes that there are, when not all are read.
pub const LEFT_OUT: &str = "qos_left_out";

/// `cbQosMIBObjects`.
const MIB: [u32; 10] = [1, 3, 6, 1, 4, 1, 9, 9, 166, 1];
/// By policy.
const DIRECTION: [u32; 4] = [1, 1, 1, 3];
const PORT_INDEX: [u32; 4] = [1, 1, 1, 4];
/// By policy and object.
const CONFIG: [u32; 4] = [5, 1, 1, 2];
const TYPE: [u32; 4] = [5, 1, 1, 3];
const PARENT: [u32; 4] = [5, 1, 1, 4];
/// By what `CONFIG` says.
const CLASS_NAME: [u32; 4] = [7, 1, 1, 1];
/// By policy and object.
const BYTES: [u32; 4] = [15, 1, 1, 6];
const BYTES_DROPPED: [u32; 4] = [15, 1, 1, 17];
/// `ifName`.
const PORT_NAME: [u32; 11] = [1, 3, 6, 1, 2, 1, 31, 1, 1, 1, 1];

const OUT: i64 = 2;
const IS_CLASS: i64 = 2;

const ABOUT_EVERY: Duration = Duration::from_secs(600);
/// Many devices renew their counters only every few seconds.
const SHORTEST: Duration = Duration::from_secs(20);
/// Classes that are read. A switch with a policy on every port has a
/// thousand of them.
const MOST: usize = 200;

/// A class on a port.
#[derive(Debug, Clone, PartialEq)]
struct Class {
    policy: u32,
    object: u32,
    port: String,
    way: &'static str,
    name: String,
}

impl Class {
    fn called(&self) -> String {
        format!("{} {} {}", self.port, self.way, self.name)
    }
}

/// The classes of a device between polls.
#[derive(Debug, Default)]
pub struct Qos {
    when: Option<Instant>,
    classes: Vec<Class>,
    left_out: bool,
    /// Bytes that came and that were dropped, by place in the list, and when
    /// they were read.
    counters: Option<(Instant, Vec<Option<[u64; 2]>>)>,
}

fn oid(c: [u32; 4], below: &[u32]) -> ProfileOid {
    ProfileOid(MIB.iter().chain(&c).chain(below).copied().collect())
}

/// Bits per second, and percent dropped. Nothing when a counter began again.
fn between(before: [u64; 2], now: [u64; 2], passed: Duration) -> Option<(f64, f64)> {
    let [came, dropped] = [now[0].checked_sub(before[0])?, now[1].checked_sub(before[1])?];
    #[expect(clippy::cast_precision_loss, reason = "a rate needs no 64 bits")]
    let [came, dropped] = [came as f64, dropped as f64];
    let part = if came > 0.0 {
        (dropped / came * 100.0).min(100.0)
    } else {
        0.0
    };
    Some((
        (came * 8.0 / passed.as_secs_f64()).round(),
        (part * 100.0).round() / 100.0,
    ))
}

/// The classes of a policy, with those they are in: "shaped / voice".
fn classes(rows: &BTreeMap<u32, [i64; 3]>, names: &Column) -> Vec<(u32, String)> {
    let named = |config: i64| {
        let config = u32::try_from(config).ok()?;
        clean(&names.get(&vec![config])?.text()?)
    };
    let mut all = Vec::new();
    for (object, [config, kind, parent]) in rows {
        if *kind != IS_CLASS {
            continue;
        }
        let Some(mut name) = named(*config) else { continue };
        // Between a class and the one it is in there is a policy.
        let mut above = *parent;
        for _ in 0..8 {
            let Some([config, kind, parent]) = u32::try_from(above).ok().and_then(|a| rows.get(&a)) else {
                break;
            };
            if *kind == IS_CLASS
                && let Some(outer) = named(*config)
            {
                name = format!("{outer} / {name}");
            }
            above = *parent;
        }
        all.push((*object, name));
    }
    all
}

impl Qos {
    /// Reads them, when the profile says that the device can have some.
    pub async fn read(
        &mut self,
        device: &mut Device,
        profile: &Profile,
        out: &mut Vec<Sample>,
        notes: &mut Vec<Reading>,
    ) -> Result<(), SnmpError> {
        let mut checks = profile.checks.iter();
        let Some((id, c)) = checks.find(|(_, c)| c.built_in == Some(BuiltIn::CiscoQos)) else {
            return Ok(());
        };
        let now = Instant::now();
        if self.when.is_none_or(|w| now - w >= ABOUT_EVERY) {
            let before = std::mem::take(&mut self.classes);
            self.look(device).await?;
            if self.classes != before {
                self.counters = None;
            }
            self.when = Some(now);
        }
        if self.classes.is_empty() {
            return Ok(());
        }
        let below = |c: [u32; 4], k: &Class| Oid::from_slice(&oid(c, &[k.policy, k.object]).0);
        let ask: Vec<Oid> = self
            .classes
            .iter()
            .flat_map(|k| [below(BYTES, k), below(BYTES_DROPPED, k)])
            .collect();
        let got = none_if_refused(device.get(&ask).await)?;
        let read = Instant::now();
        let counters: Vec<Option<[u64; 2]>> = ask
            .chunks(2)
            .map(|two| {
                let of = |o: &Oid| got.get(o).and_then(Value::counter);
                Some([of(&two[0])?, of(&two[1]).unwrap_or_default()])
            })
            .collect();
        let before = self.counters.as_ref();
        let too_soon = before.is_some_and(|(at, _)| read - *at < SHORTEST);
        for (i, class) in self.classes.iter().enumerate() {
            let called = class.called();
            for (metric, text) in [
                (PORT, class.port.as_str()),
                (WAY, class.way),
                (CLASS, class.name.as_str()),
            ] {
                notes.push(Reading::text(metric, called.as_str(), text).named(called.as_str()));
            }
            let rates = before.filter(|_| !too_soon).and_then(|(at, old)| {
                let (old, new) = ((*old.get(i)?)?, (*counters.get(i)?)?);
                between(old, new, read - *at)
            });
            let Some((offered, dropped)) = rates else { continue };
            out.push(Sample {
                value: Some(dropped),
                ..sample(id, c, &called)
            });
            out.push(Sample {
                name: format!("QoS traffic {called}"),
                metric: OFFERED.to_owned(),
                unit: "bps".to_owned(),
                value: Some(offered),
                recommend: Recommend::Graph,
                limits: None,
                ..sample(id, c, &called)
            });
        }
        if self.left_out {
            notes.push(Reading::text(LEFT_OUT, "", "yes"));
        }
        if !too_soon {
            self.counters = Some((read, counters));
        }
        Ok(())
    }

    /// Reads which classes there are, those for what goes out first: that is
    /// where a port gets full.
    async fn look(&mut self, device: &mut Device) -> Result<(), SnmpError> {
        self.left_out = false;
        let ports = column(device, &oid(PORT_INDEX, &[])).await?;
        if ports.is_empty() {
            return Ok(());
        }
        let directions = column(device, &oid(DIRECTION, &[])).await?;
        let port_names = column(device, &ProfileOid(PORT_NAME.to_vec())).await?;
        let class_names = column(device, &oid(CLASS_NAME, &[])).await?;
        let mut policies: Vec<(bool, i64, u32)> = ports
            .iter()
            .filter_map(|(row, port)| {
                let out = directions.get(row).and_then(Value::int) == Some(OUT);
                Some((!out, port.int()?, *row.last()?))
            })
            .collect();
        policies.sort_unstable();
        for (goes_in, port, policy) in policies {
            if self.classes.len() >= MOST {
                self.left_out = true;
                break;
            }
            // Of the device itself, such as its control plane.
            let name = u32::try_from(port).ok().and_then(|p| port_names.get(&vec![p]));
            let port = name
                .and_then(Value::text)
                .and_then(|t| clean(&t))
                .unwrap_or_else(|| format!("Port {port}"));
            let mut rows: BTreeMap<u32, [i64; 3]> = BTreeMap::new();
            for (i, c) in [CONFIG, TYPE, PARENT].into_iter().enumerate() {
                for (row, v) in column(device, &oid(c, &[policy])).await? {
                    if let (Some(object), Some(v)) = (row.last(), v.int()) {
                        rows.entry(*object).or_default()[i] = v;
                    }
                }
            }
            for (object, name) in classes(&rows, &class_names) {
                if self.classes.len() >= MOST {
                    self.left_out = true;
                    break;
                }
                let class = Class {
                    policy,
                    object,
                    port: port.clone(),
                    way: if goes_in { "in" } else { "out" },
                    name,
                };
                // Two policies the same way on one port: the first counts.
                if !self.classes.iter().any(|k| k.called() == class.called()) {
                    self.classes.push(class);
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drops_are_a_part_of_what_came() {
        let minute = Duration::from_secs(60);
        assert_eq!(
            between([1000, 10], [751_000, 7510], minute),
            Some((100_000.0, 1.0))
        );
        assert_eq!(between([5, 5], [5, 5], minute), Some((0.0, 0.0)));
        assert_eq!(between([5, 5], [1, 0], minute), None, "it began again");
    }

    #[test]
    fn a_class_within_another() {
        let names: Column = [(100, "shaped"), (101, "voice"), (102, "class-default")]
            .map(|(n, t)| (vec![n], Value::Bytes(t.into())))
            .into();
        // Policy, class, policy in it, its classes, and what one does.
        let rows = BTreeMap::from([
            (1, [50, 1, 0]),
            (2, [100, 2, 1]),
            (3, [51, 1, 2]),
            (4, [101, 2, 3]),
            (5, [60, 4, 4]),
            (6, [102, 2, 3]),
        ]);
        let all: Vec<String> = classes(&rows, &names).into_iter().map(|c| c.1).collect();
        assert_eq!(all, ["shaped", "shaped / voice", "shaped / class-default"]);
    }
}
