//! What the IP SLA operations of a Cisco device measure (phase 4, F8): the
//! device itself pings, connects or sends test calls to somewhere, all the
//! time. Developer notes: `v2/docs/dev/ip-sla-and-qos.md`.

use std::collections::BTreeMap;
use std::net::{Ipv4Addr, Ipv6Addr};
use std::time::{Duration, Instant};

use sentinel_profiles::format::{BuiltIn, Recommend, State};
use sentinel_profiles::{Oid as ProfileOid, Profile};
use sentinel_snmp::{Device, SnmpError, Value};

use super::health::{Column, Index, Sample, column, instances, sample};
use super::look::clean;
use super::values::Reading;

/// How an operation went, as a check looks at it.
pub const STATE: &str = "sla_state";
/// How long the answer took, in ms.
pub const RTT: &str = "sla_rtt";
/// How much that varies, in ms.
pub const JITTER: &str = "sla_jitter";
/// Packets that did not arrive.
pub const LOSS: &str = "sla_loss_pct";
/// How good a call would sound, from 1 to 5.
pub const MOS: &str = "sla_mos";
/// What it does.
pub const KIND: &str = "sla_kind";
/// Where it goes.
pub const TARGET: &str = "sla_target";
/// Every how many seconds it runs.
pub const EVERY: &str = "sla_every";

/// `ciscoRttMonMIB`, by the number of the operation.
const MIB: [u32; 9] = [1, 3, 6, 1, 4, 1, 9, 9, 42];
const TAG: [u32; 5] = [1, 2, 1, 1, 3];
const TYPE: [u32; 5] = [1, 2, 1, 1, 4];
const FREQUENCY: [u32; 5] = [1, 2, 1, 1, 6];
const ADDRESS: [u32; 5] = [1, 2, 2, 1, 2];
const URL: [u32; 5] = [1, 2, 2, 1, 15];
const PRECISION: [u32; 5] = [1, 2, 2, 1, 37];
const RUNS: [u32; 5] = [1, 2, 9, 1, 10];
const TIME: [u32; 5] = [1, 2, 10, 1, 1];
const SENSE: [u32; 5] = [1, 2, 10, 1, 2];
/// `rttMonLatestJitterOperEntry`.
const ANSWERS: [u32; 5] = [1, 5, 2, 1, 1];
const SUM: [u32; 5] = [1, 5, 2, 1, 2];
const LOST_THERE: [u32; 5] = [1, 5, 2, 1, 26];
const LOST_BACK: [u32; 5] = [1, 5, 2, 1, 27];
const LOST_SOMEWHERE: [u32; 5] = [1, 5, 2, 1, 29];
const SCORE: [u32; 5] = [1, 5, 2, 1, 42];
const AVERAGE_JITTER: [u32; 5] = [1, 5, 2, 1, 46];

const ACTIVE: i64 = 6;
const MICROSECONDS: i64 = 2;

/// What they are called is read again this often.
const ABOUT_EVERY: Duration = Duration::from_secs(600);

/// What rarely changes about an operation.
#[derive(Debug, Clone, Default, PartialEq)]
struct About {
    name: String,
    kind: i64,
    target: Option<String>,
    every: Option<i64>,
    micro: bool,
}

impl About {
    /// It sends many packets each time, and so knows jitter and loss.
    const fn many(&self) -> bool {
        matches!(self.kind, 9 | 16)
    }
}

/// The operations of a device between polls.
#[derive(Debug, Default)]
pub struct IpSla {
    when: Option<Instant>,
    about: BTreeMap<Index, About>,
}

fn oid(column: [u32; 5]) -> ProfileOid {
    ProfileOid(MIB.iter().chain(&column).copied().collect())
}

/// `RttMonRttType`. The rest are for providers and rare.
const fn kind(n: i64) -> &'static str {
    match n {
        1 => "Ping",
        2 => "Ping of each hop",
        5 => "UDP echo",
        6 => "TCP connect",
        7 => "Web page",
        8 => "DNS lookup",
        9 => "UDP jitter",
        11 => "DHCP",
        12 => "FTP download",
        13 => "Call setup",
        16 => "Ping jitter",
        _ => "Other",
    }
}

/// `RttResponseSense` in words.
fn went(sense: i64) -> (State, String) {
    let (state, word) = match sense {
        1 => (State::Ok, "OK"),
        2 => (State::Critical, "Lost its connection"),
        3 => (State::Warning, "Over its threshold"),
        4 => (State::Critical, "No answer in time"),
        5 => (State::Warning, "The one before was still running"),
        6 => (State::Critical, "Could not connect"),
        7 => (State::Warning, "Not sent, the device was too busy"),
        8 => (State::Critical, "Answers in the wrong order"),
        9 => (State::Critical, "The answer was not the expected one"),
        11 => (State::Critical, "The DNS server did not answer"),
        12 => (State::Critical, "Could not connect in time"),
        13 => (State::Critical, "The web server did not answer in time"),
        14 => (State::Critical, "The DNS lookup failed"),
        15 => (State::Critical, "The web server answered with an error"),
        10 | 16 => (State::Critical, "Failed"),
        _ => (State::Unknown, "No result yet"),
    };
    (state, word.to_owned())
}

/// An address, which comes as its bytes.
fn address(v: &Value) -> Option<String> {
    if let Value::Ip(a) = v {
        return Some(a.to_string());
    }
    let b = v.bytes()?;
    if let Ok(four) = <[u8; 4]>::try_from(b) {
        let a = Ipv4Addr::from(four);
        return (!a.is_unspecified()).then(|| a.to_string());
    }
    let a = Ipv6Addr::from(<[u8; 16]>::try_from(b).ok()?);
    (!a.is_unspecified()).then(|| a.to_string())
}

/// What a run with many packets found.
#[derive(Debug, Default, PartialEq)]
struct Many {
    rtt: Option<f64>,
    loss: Option<f64>,
}

fn many(answers: f64, sum: Option<f64>, lost: f64) -> Many {
    let sent = answers + lost;
    Many {
        rtt: sum.filter(|_| answers > 0.0).map(|s| s / answers),
        loss: (sent > 0.0).then(|| (lost / sent * 1000.0).round() / 10.0),
    }
}

impl IpSla {
    /// Reads them, when the profile says that the device can have some.
    pub async fn read(
        &mut self,
        device: &mut Device,
        profile: &Profile,
        out: &mut Vec<Sample>,
        notes: &mut Vec<Reading>,
    ) -> Result<(), SnmpError> {
        let mut checks = profile.checks.iter();
        let Some((id, c)) = checks.find(|(_, c)| c.built_in == Some(BuiltIn::CiscoIpSla)) else {
            return Ok(());
        };
        let now = Instant::now();
        let due = self.when.is_none_or(|w| now - w >= ABOUT_EVERY);
        if self.about.is_empty() && !due {
            return Ok(());
        }
        let sense = column(device, &oid(SENSE)).await?;
        if due || !sense.keys().eq(self.about.keys()) {
            self.about = look(device, &sense).await?;
            self.when = Some(now);
        }
        if sense.is_empty() {
            return Ok(());
        }
        let runs = column(device, &oid(RUNS)).await?;
        let time = column(device, &oid(TIME)).await?;
        let mut jitter: BTreeMap<[u32; 5], Column> = BTreeMap::new();
        if self.about.values().any(About::many) {
            for c in [
                ANSWERS,
                SUM,
                LOST_THERE,
                LOST_BACK,
                LOST_SOMEWHERE,
                SCORE,
                AVERAGE_JITTER,
            ] {
                jitter.insert(c, column(device, &oid(c)).await?);
            }
        }
        for (row, about) in &self.about {
            let Some(sense) = sense.get(row).and_then(Value::int) else {
                continue;
            };
            let name = about.name.as_str();
            let mut note = |metric: &str, text: &str| {
                notes.push(Reading::text(metric, name, text).named(name));
            };
            note(KIND, kind(about.kind));
            if let Some(t) = &about.target {
                note(TARGET, t);
            }
            if let Some(every) = about.every {
                note(EVERY, &every.to_string());
            }
            // What it says of its last run is old when it does not run.
            let active = runs.get(row).and_then(Value::int).is_none_or(|s| s == ACTIVE);
            let word = if active {
                went(sense)
            } else {
                (State::Unknown, "Not running".to_owned())
            };
            out.push(Sample {
                word: Some(word),
                ..sample(id, c, name)
            });
            // 4, 5 and the like: there was no answer to measure.
            if !active || !(matches!(sense, 1 | 3) || about.many() && sense != 0) {
                continue;
            }
            let answered = matches!(sense, 1 | 3);
            let mut add = |metric: &str, what: &str, unit: &str, value: Option<f64>| {
                if let Some(value) = value {
                    out.push(Sample {
                        name: format!("IP SLA {name}, {what}"),
                        metric: metric.to_owned(),
                        unit: unit.to_owned(),
                        value: Some(value),
                        recommend: Recommend::Graph,
                        limits: None,
                        ..sample(id, c, name)
                    });
                }
            };
            let of = |c: [u32; 5]| jitter.get(&c)?.get(row)?.number();
            let ms = |v: f64| if about.micro { v / 1000.0 } else { v };
            let took = time.get(row).and_then(Value::number).filter(|_| answered);
            if let (true, Some(answers)) = (about.many(), of(ANSWERS)) {
                let lost = [LOST_THERE, LOST_BACK, LOST_SOMEWHERE]
                    .into_iter()
                    .filter_map(of)
                    .sum();
                let m = many(answers, of(SUM), lost);
                add(RTT, "time", "ms", m.rtt.map(ms));
                add(LOSS, "lost", "%", m.loss);
                if answers > 0.0 {
                    add(JITTER, "jitter", "ms", of(AVERAGE_JITTER).map(ms));
                    // 0 when it does not work one out.
                    let score = of(SCORE).filter(|s| *s > 0.0);
                    add(MOS, "call quality", "", score.map(|s| s / 100.0));
                }
            } else {
                add(RTT, "time", "ms", took.map(ms));
            }
        }
        Ok(())
    }
}

/// Reads what they are called and where they go.
async fn look(device: &mut Device, sense: &Column) -> Result<BTreeMap<Index, About>, SnmpError> {
    if sense.is_empty() {
        return Ok(BTreeMap::new());
    }
    let mut columns: BTreeMap<[u32; 5], Column> = BTreeMap::new();
    for c in [TAG, TYPE, FREQUENCY, ADDRESS, URL, PRECISION] {
        columns.insert(c, column(device, &oid(c)).await?);
    }
    Ok(gathered(sense, &columns))
}

fn gathered(rows: &Column, columns: &BTreeMap<[u32; 5], Column>) -> BTreeMap<Index, About> {
    let of = |c: [u32; 5], row: &Index| columns.get(&c)?.get(row);
    let int = |c: [u32; 5], row: &Index| of(c, row).and_then(Value::int);
    let text = |c: [u32; 5], row: &Index| of(c, row).and_then(Value::text).and_then(|t| clean(&t));
    // Its number is set by a person and stays.
    let label = |row: &Index| {
        let number = row.last().copied().unwrap_or_default();
        text(TAG, row).unwrap_or_else(|| format!("Operation {number}"))
    };
    let names = rows.keys().map(|r| (r.clone(), Some(label(r)))).collect();
    instances(&names)
        .into_iter()
        .map(|(row, name)| {
            let about = About {
                name,
                kind: int(TYPE, &row).unwrap_or_default(),
                target: text(URL, &row).or_else(|| of(ADDRESS, &row).and_then(address)),
                every: int(FREQUENCY, &row).filter(|n| *n > 0),
                micro: int(PRECISION, &row) == Some(MICROSECONDS),
            };
            (row, about)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loss_counts_all_that_did_not_come_back() {
        let of = |answers, sum, lost| many(answers, Some(sum), lost);
        assert_eq!(
            of(995.0, 19900.0, 5.0),
            Many {
                rtt: Some(20.0),
                loss: Some(0.5)
            }
        );
        assert_eq!(
            of(0.0, 0.0, 10.0),
            Many {
                rtt: None,
                loss: Some(100.0)
            }
        );
        assert_eq!(of(0.0, 0.0, 0.0), Many::default());
    }

    #[test]
    fn an_address_comes_as_bytes() {
        let of = |b: &[u8]| address(&Value::Bytes(b.to_vec()));
        assert_eq!(of(&[10, 20, 0, 1]).as_deref(), Some("10.20.0.1"));
        assert_eq!(of(&[0; 4]), None);
        assert_eq!(of(b"x"), None);
        let mut six = [0; 16];
        (six[0], six[1], six[15]) = (0x20, 0x01, 1);
        assert_eq!(of(&six).as_deref(), Some("2001::1"));
    }

    #[test]
    fn operations_are_called_by_tag_or_number() {
        let rows: Column = [10, 11, 20].map(|n| (vec![n], Value::Int(1))).into();
        let tags: Column = [(vec![10], Value::Bytes(b"annex".to_vec()))].into();
        let all = gathered(&rows, &BTreeMap::from([(TAG, tags)]));
        let names: Vec<&str> = all.values().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["annex", "Operation 11", "Operation 20"]);
    }
}
