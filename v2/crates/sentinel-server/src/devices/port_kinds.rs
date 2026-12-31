//! What kinds of errors a port has: damaged on the way, a bad signal, too
//! long or too short packets. From EtherLike-MIB, which switches of all makers
//! have. Read with all ports, every five minutes, for ports that ever had an
//! error. Developer notes: `v2/docs/dev/devices.md`.

use std::collections::{BTreeMap, HashMap};
use std::time::{Duration, Instant};

use sentinel_snmp::{Device, Oid, SnmpError, Value};

use super::traffic::{Count, Moved, moved, restarted};
use super::values::Reading;

/// `dot3StatsEntry`, by the number of the port.
const DOT3: [u32; 10] = [1, 3, 6, 1, 2, 1, 10, 7, 2, 1];
/// `ifInErrors`.
const IN_ERRORS: [u32; 10] = [1, 3, 6, 1, 2, 1, 2, 2, 1, 14];
/// `locIfInRunts`, only Cisco: packets that are too short.
const RUNTS: [u32; 12] = [1, 3, 6, 1, 4, 1, 9, 2, 2, 1, 1, 10];
const CISCO: [u32; 7] = [1, 3, 6, 1, 4, 1, 9];

/// Where each kind is counted: a metric, the columns that make it, and
/// whether `ifInErrors` has it too.
const KINDS: [(&str, &[u32], bool); 5] = [
    // Alignment and FCS.
    ("port.err_crc", &[2, 3], true),
    ("port.err_symbol", &[18], true),
    ("port.err_long", &[13], true),
    ("port.err_inside", &[16], true),
    // Late and excessive collisions, on the way out.
    ("port.err_late", &[8, 9], false),
];
const SHORT: &str = "port.err_short";
const OTHER: &str = "port.err_other";

/// A port that is asked about.
#[derive(Debug, Clone)]
pub struct Port {
    /// Its number now.
    pub number: u32,
    /// Its id.
    pub id: i64,
    /// Its name.
    pub name: String,
}

/// The counters of a port at one moment.
#[derive(Debug, Clone, Default)]
struct Counted {
    total: Option<u64>,
    /// By metric: its counters.
    kinds: BTreeMap<&'static str, Vec<u64>>,
}

/// One port between polls.
#[derive(Debug, Clone)]
struct Before {
    at: Instant,
    uptime: Option<u32>,
    counted: Counted,
    /// Errors of a known kind that are not in the total yet: a switch does
    /// not renew all its counters at once.
    ahead: u64,
    /// There were some of no known kind.
    others: bool,
}

/// The kinds of errors of the ports of a device between polls.
#[derive(Debug, Default)]
pub struct Kinds {
    ports: HashMap<i64, Before>,
}

/// How far a counter went; `None` when it began again.
fn step(before: u64, now: u64, passed: Duration) -> Option<u64> {
    let count = |value| Count { value, wide: false };
    match moved(count(before), count(now), passed) {
        Moved::On(by) | Moved::Around(by) => Some(by),
        Moved::Back => None,
    }
}

impl Before {
    /// Takes the next reading: how many there were of each kind since, or
    /// `None` when that is not sure.
    fn next(&mut self, at: Instant, uptime: Option<u32>, now: Counted) -> Option<Vec<(&'static str, u64)>> {
        let passed = at.saturating_duration_since(self.at);
        let again = matches!((self.uptime, uptime), (Some(a), Some(b)) if restarted(a, b, passed));
        let was = std::mem::replace(&mut self.counted, now);
        (self.at, self.uptime) = (at, uptime);
        let mut out = Vec::new();
        let mut known = 0;
        let mut sure = !again;
        for (metric, values) in &self.counted.kinds {
            let Some(old) = was.kinds.get(metric).filter(|o| o.len() == values.len()) else {
                continue;
            };
            let steps: Option<Vec<u64>> = old
                .iter()
                .zip(values)
                .map(|(a, b)| step(*a, *b, passed))
                .collect();
            let Some(steps) = steps else {
                sure = false;
                continue;
            };
            let by = steps.iter().sum();
            if KINDS.iter().any(|(m, _, inside)| m == metric && *inside) || *metric == SHORT {
                known += by;
            }
            // One that never happened is not worth a graph.
            if values.iter().any(|v| *v > 0) {
                out.push((*metric, by));
            }
        }
        let total = was
            .total
            .zip(self.counted.total)
            .and_then(|(a, b)| step(a, b, passed));
        if !sure {
            self.ahead = 0;
            return None;
        }
        if let Some(total) = total {
            let known = known + self.ahead;
            let other = total.saturating_sub(known);
            // Some switches never count a kind in the total.
            self.ahead = known.saturating_sub(total).min(1000);
            self.others |= other > 0;
            if self.others {
                out.push((OTHER, other));
            }
        }
        Some(out)
    }
}

impl Kinds {
    /// Reads them for these ports.
    pub async fn read(
        &mut self,
        device: &mut Device,
        object_id: Option<&Oid>,
        uptime: Option<u32>,
        ahead: Duration,
        ports: &[Port],
    ) -> Result<Vec<Reading>, SnmpError> {
        let cisco = object_id.is_some_and(|o| o.starts_with(&Oid::from_slice(&CISCO)));
        let mut out = Vec::new();
        for p in ports {
            let of = |column: u32| Oid::from_slice(&DOT3).child(column).child(p.number);
            let total = Oid::from_slice(&IN_ERRORS).child(p.number);
            let runts = Oid::from_slice(&RUNTS).child(p.number);
            let mut ask = vec![total.clone()];
            ask.extend(
                KINDS
                    .iter()
                    .flat_map(|(_, columns, _)| columns.iter().map(|c| of(*c))),
            );
            if cisco {
                ask.push(runts.clone());
            }
            let at = Instant::now() + ahead;
            let got = match device.get(&ask).await {
                Err(e) if e.answered() => continue,
                got => got?,
            };
            let count = |o: &Oid| {
                got.get(o)
                    .and_then(Value::int)
                    .and_then(|v| u64::try_from(v).ok())
            };
            let mut now = Counted {
                total: count(&total),
                kinds: BTreeMap::new(),
            };
            for (metric, columns, _) in KINDS {
                let values: Vec<u64> = columns.iter().filter_map(|c| count(&of(*c))).collect();
                if !values.is_empty() {
                    now.kinds.insert(metric, values);
                }
            }
            if let Some(v) = count(&runts) {
                now.kinds.insert(SHORT, vec![v]);
            }
            // It tells no kinds: that all are "other" is no news.
            if now.kinds.is_empty() {
                self.ports.remove(&p.id);
                continue;
            }
            let Some(before) = self.ports.get_mut(&p.id) else {
                let first = Before {
                    at,
                    uptime,
                    counted: now,
                    ahead: 0,
                    others: false,
                };
                self.ports.insert(p.id, first);
                continue;
            };
            let passed = at.saturating_duration_since(before.at).as_secs_f64().max(1.0);
            for (metric, by) in before.next(at, uptime, now).unwrap_or_default() {
                #[expect(clippy::cast_precision_loss, reason = "a rate needs no 64 bits")]
                let rate = by as f64 / passed;
                out.push(
                    Reading::gauge(metric, p.id.to_string(), "/s", rate)
                        .named(&p.name)
                        .graphed(),
                );
            }
        }
        self.ports.retain(|id, _| ports.iter().any(|p| p.id == *id));
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn counted(total: u64, kinds: &[(&'static str, u64)]) -> Counted {
        Counted {
            total: Some(total),
            kinds: kinds.iter().map(|(m, v)| (*m, vec![*v])).collect(),
        }
    }

    /// What each reading, five minutes after the other, says.
    fn run(all: Vec<Counted>) -> Vec<Option<Vec<(&'static str, u64)>>> {
        let start = Instant::now();
        let mut all = all.into_iter();
        let mut before = Before {
            at: start,
            uptime: None,
            counted: all.next().unwrap_or_default(),
            ahead: 0,
            others: false,
        };
        let step = Duration::from_secs(300);
        (1..)
            .zip(all)
            .map(|(n, c)| before.next(start + step * n, None, c))
            .collect()
    }

    #[test]
    fn what_no_kind_explains_is_other() {
        const CRC: &str = "port.err_crc";
        const LATE: &str = "port.err_late";
        let got = run(vec![
            counted(1000, &[(CRC, 900), (LATE, 0)]),
            counted(1010, &[(CRC, 910), (LATE, 0)]),
            // The total is renewed a bit later than the kind.
            counted(1010, &[(CRC, 915), (LATE, 0)]),
            counted(1015, &[(CRC, 915), (LATE, 0)]),
            // Collisions are on the way out: not in this total.
            counted(1022, &[(CRC, 917), (LATE, 3)]),
            counted(1022, &[(CRC, 917), (LATE, 3)]),
            // Cleared by hand.
            counted(0, &[(CRC, 0), (LATE, 0)]),
        ]);
        assert_eq!(
            got,
            [
                Some(vec![(CRC, 10)]),
                Some(vec![(CRC, 5)]),
                Some(vec![(CRC, 0)]),
                Some(vec![(CRC, 2), (LATE, 3), (OTHER, 5)]),
                Some(vec![(CRC, 0), (LATE, 0), (OTHER, 0)]),
                None,
            ]
        );
    }
}
