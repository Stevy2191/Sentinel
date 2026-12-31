//! What a check of a port says (phase 3, D5). One check answers for all of
//! a port: whether it is up, how full it is, errors, its speed, and whether
//! it keeps going up and down. A port that has trouble is one problem.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::time::{Duration, Instant};

use sentinel_profiles::format::Limits;
use sentinel_state::threshold::{Memory, Sample, number};
use sentinel_state::{ServiceState, Timestamp};
use sentinel_store::interfaces::{Kind, Seen};
use serde_json::Value;

use super::port_hour::{Flow, Hour};
use super::trend::{self, Past};
use crate::folders::resolve::InheritedDef;
use crate::rules;

/// Percent of its speed, of the busier direction.
pub const USED: &str = "port_used";
/// Per second, both directions.
pub const ERRORS: &str = "port_errors";
/// Per second, both directions.
pub const DISCARDS: &str = "port_discards";
/// Damaged packets that it gets, per second in most of the last hour.
pub const DAMAGED: &str = "port_damaged";
/// Percent of its packets that it drops in most of the last hour.
pub const DROPPED: &str = "port_dropped";
/// What a check of a port has levels for.
pub const METRICS: [&str; 5] = [USED, ERRORS, DISCARDS, DAMAGED, DROPPED];
/// What is seen over an hour, and the same at a poll. Who sets levels for the
/// second alone has said what is a problem: the first has none then.
pub const OVER_AN_HOUR: [(&str, &str); 2] = [(DAMAGED, ERRORS), (DROPPED, DISCARDS)];

/// Changes are counted for this long.
const FLAPS_FOR: Duration = Duration::from_secs(600);
/// So many changes in that time are too many. Down and up again is two.
const FLAPS: usize = 3;

/// How a port is at a poll.
#[derive(Debug, Clone, Default)]
pub struct PortNow {
    /// What the device says of it.
    pub seen: Seen,
    /// By metric, as far as known: the first poll has nothing to compare
    /// its counters with.
    pub values: BTreeMap<&'static str, f64>,
    /// How often it went up or down in the last ten minutes.
    pub changes: usize,
    /// The speed it has when nothing is wrong.
    pub usual_bps: Option<i64>,
    /// Of a bundle: how many of its ports are up, and how many there are.
    pub members: Option<(usize, usize)>,
    /// What is wrong with its optic or the power it gives, in words.
    pub trouble: Vec<String>,
    /// What it lost since the poll before.
    pub flow: Flow,
    /// Its device counts the bytes that it drops, not the packets.
    pub counts_bytes: bool,
}

/// When a port went up and down.
#[derive(Debug, Default)]
pub struct Flaps {
    /// How it was, and its `ifLastChange` then.
    before: Option<(String, Option<u32>)>,
    changes: VecDeque<Instant>,
}

impl Flaps {
    /// Compares with the poll before and says how many changes there were
    /// lately. `last_change` tells of those between two polls: when the
    /// state is the same but that moved, it went there and back. `uptime`
    /// is of the same clock.
    pub fn next(&mut self, at: Instant, state: &str, last_change: Option<u32>, uptime: Option<u32>) -> usize {
        // Some devices give the time now instead. It says nothing then.
        let last_change = last_change
            .zip(uptime)
            .filter(|(l, u)| l.saturating_add(200) < *u)
            .map(|(l, _)| l);
        if let Some((was, when)) = &self.before {
            let moved = last_change.zip(*when).is_some_and(|(now, then)| now != then);
            let times = if was != state {
                1
            } else if moved {
                2
            } else {
                0
            };
            self.changes.extend(std::iter::repeat_n(at, times));
        }
        let when = last_change.or_else(|| self.before.as_ref().and_then(|(_, w)| *w));
        self.before = Some((state.to_owned(), when));
        while self
            .changes
            .front()
            .is_some_and(|t| at.saturating_duration_since(*t) >= FLAPS_FOR)
        {
            self.changes.pop_front();
        }
        self.changes.len()
    }
}

/// The levels of a metric when nothing is set for them.
pub fn usual_levels(metric: &str) -> Option<Limits> {
    let def = InheritedDef::find(&rules::levels_key(metric)).filter(|_| METRICS.contains(&metric))?;
    serde_json::from_value((def.default)()).ok()
}

/// "1 Gbit/s".
pub fn speed(bps: i64) -> String {
    #[expect(clippy::cast_precision_loss, reason = "speeds are far below 2^52")]
    let v = bps as f64;
    let (by, unit) = match bps {
        1_000_000_000.. => (1e9, "Gbit/s"),
        1_000_000.. => (1e6, "Mbit/s"),
        1_000.. => (1e3, "kbit/s"),
        _ => (1.0, "bit/s"),
    };
    format!("{} {unit}", number(v / by))
}

/// The key of what a metric of a check remembers. A check's name has no tab.
fn key(name: &str, metric: &str) -> String {
    format!("{name}\t{metric}")
}

/// Whose memory this is.
pub fn owner(key: &str) -> &str {
    key.split('\t').next().unwrap_or_default()
}

/// What a poll means for a check of a port. `None` when it is too early to
/// say: it was in trouble before Sentinel started, and its counters were
/// read only once since.
pub fn judge(
    now: Option<&PortNow>,
    name: &str,
    at: i64,
    levels: &BTreeMap<String, Limits>,
    memory: &mut HashMap<String, Memory>,
    mut past: Option<&mut Past>,
    hour: &mut Hour,
) -> Option<(ServiceState, String)> {
    let Some(now) = now else {
        let text = "The device does not have this port any more.";
        return Some((ServiceState::Unknown, text.to_owned()));
    };
    // As it was before the start, for each of its values.
    let recalled = memory.remove(name);
    if let Some(m) = recalled {
        for metric in METRICS {
            memory.insert(key(name, metric), m);
        }
    }
    let s = &now.seen;
    if s.admin_status == "down" {
        return Some((ServiceState::Ok, "Shut down on the device.".to_owned()));
    }
    let often =
        (now.changes >= FLAPS).then(|| format!("went up or down {} times in 10 minutes", now.changes));
    let down = match s.oper_status.as_str() {
        "down" | "lower_layer_down" => Some((ServiceState::Critical, "The port is down")),
        "not_present" => Some((
            ServiceState::Critical,
            "The port is down: a part of it is missing",
        )),
        "up" | "dormant" => None,
        "testing" => Some((ServiceState::Unknown, "In a test mode")),
        _ => Some((ServiceState::Unknown, "The device does not know how it is")),
    };
    if let Some((state, text)) = down {
        let more = often.iter().chain(&now.trouble).map(|m| format!(", {m}"));
        return Some((state, format!("{text}{}.", more.collect::<String>())));
    }
    let mut state = ServiceState::Ok;
    let mut wrong: Vec<String> = Vec::new();
    let mut warn = |text: String| {
        state = ServiceState::Warning;
        wrong.push(text);
    };
    if let Some((up, all)) = now.members.filter(|(up, all)| up < all) {
        warn(format!("{up} of {all} ports are up"));
    }
    if let Some(often) = often {
        warn(often);
    }
    now.trouble.iter().cloned().for_each(&mut warn);
    if s.duplex.as_deref() == Some("half") && s.kind == Kind::Physical {
        warn("half duplex".to_owned());
    }
    if let Some((is, usual)) = s.speed_bps.zip(now.usual_bps).filter(|(i, u)| i < u) {
        warn(format!("runs at {}, usually {}", speed(is), speed(usual)));
    }
    if recalled.is_some() && now.values.is_empty() && wrong.is_empty() {
        return None;
    }
    if !now.values.is_empty() {
        hour.add(at, &now.flow);
    }
    let levels_of = |metric: &str| {
        let own = levels.get(metric).copied().or_else(|| usual_levels(metric));
        own.unwrap_or_default()
    };
    let full = levels_of(USED).high.and_then(|p| p.warning.or(p.critical));
    let mut busy = None;
    let mut told = Vec::new();
    for metric in METRICS {
        let value = match metric {
            DAMAGED => hour.damaged(),
            DROPPED => hour.dropped(full),
            _ => now.values.get(metric).copied(),
        };
        let Some(value) = value else {
            continue;
        };
        let own = levels_of(metric);
        let mut limits = own.thresholds("");
        limits.unit = match metric {
            USED => " % used",
            ERRORS | DAMAGED => " errors/s",
            DROPPED => " %",
            _ => " discards/s",
        }
        .to_owned();
        limits.label = match metric {
            DAMAGED => " for most of the last hour",
            DROPPED => " of its packets dropped for most of the last hour",
            _ => "",
        }
        .to_owned();
        let sample = Sample {
            at: Timestamp(at),
            value,
            total: None,
        };
        let more = past
            .as_mut()
            .filter(|_| metric == USED)
            .and_then(|p| p.judge(&own, "%", value, at));
        let said = limits.evaluate(sample, memory.entry(key(name, metric)).or_default());
        let (is, text) = trend::with(said, more);
        if is != ServiceState::Ok {
            state = if is.rank() > state.rank() { is } else { state };
            // Once is enough.
            let known = OVER_AN_HOUR
                .iter()
                .any(|(h, now)| *h == metric && told.contains(now));
            if !known {
                wrong.push(text);
            }
            told.push(metric);
        } else if metric == USED {
            busy = Some(text);
        }
    }
    let rate = s.speed_bps.filter(|b| *b > 0).map(speed);
    let said = if wrong.is_empty() {
        [rate, busy].into_iter().flatten().collect()
    } else {
        wrong
    };
    let all: Vec<String> = std::iter::once("Up".to_owned()).chain(said).collect();
    Some((state, format!("{}.", all.join(", "))))
}

/// Checks the levels a check of a port has of its own, by metric.
pub fn own_levels(levels: &Value) -> Result<(), String> {
    let all = levels.as_object().ok_or("The levels are by what they are for.")?;
    all.iter().try_for_each(|(metric, v)| {
        if METRICS.contains(&metric.as_str()) {
            super::own_levels(Some(metric), v)
        } else {
            Err(format!("A port has levels for: {}.", METRICS.join(", ")))
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn up() -> PortNow {
        PortNow {
            seen: Seen {
                kind: Kind::Physical,
                admin_status: "up".to_owned(),
                oper_status: "up".to_owned(),
                speed_bps: Some(1_000_000_000),
                ..Seen::default()
            },
            ..PortNow::default()
        }
    }

    fn once(now: &PortNow) -> (ServiceState, String) {
        judge(
            Some(now),
            "Interface 1",
            0,
            &BTreeMap::new(),
            &mut HashMap::new(),
            None,
            &mut Hour::default(),
        )
        .expect("it says something")
    }

    #[test]
    fn how_a_port_is() {
        let with = |f: fn(&mut PortNow)| {
            let mut p = up();
            f(&mut p);
            once(&p)
        };
        let is = |state, text: &str| (state, text.to_owned());
        assert_eq!(with(|_| {}), is(ServiceState::Ok, "Up, 1 Gbit/s."));
        assert_eq!(
            with(|p| p.seen.oper_status = "down".to_owned()),
            is(ServiceState::Critical, "The port is down.")
        );
        assert_eq!(
            with(|p| {
                p.seen.oper_status = "down".to_owned();
                p.seen.admin_status = "down".to_owned();
            }),
            is(ServiceState::Ok, "Shut down on the device.")
        );
        assert_eq!(
            with(|p| p.changes = 4),
            is(
                ServiceState::Warning,
                "Up, went up or down 4 times in 10 minutes."
            )
        );
        assert_eq!(
            with(|p| p.members = Some((1, 2))),
            is(ServiceState::Warning, "Up, 1 of 2 ports are up.")
        );
        assert_eq!(with(|p| p.members = Some((2, 2))).0, ServiceState::Ok);
        assert_eq!(
            with(|p| p.trouble = vec!["its optic is too hot".to_owned()]),
            is(ServiceState::Warning, "Up, its optic is too hot.")
        );
        assert_eq!(
            with(|p| {
                p.usual_bps = Some(1_000_000_000);
                p.seen.speed_bps = Some(100_000_000);
                p.seen.duplex = Some("half".to_owned());
            }),
            is(
                ServiceState::Warning,
                "Up, half duplex, runs at 100 Mbit/s, usually 1 Gbit/s."
            )
        );
        assert_eq!(
            judge(
                None,
                "x",
                0,
                &BTreeMap::new(),
                &mut HashMap::new(),
                None,
                &mut Hour::default()
            )
            .expect("it says something")
            .0,
            ServiceState::Unknown
        );
    }

    #[test]
    fn levels_wait_their_minutes() {
        let mut p = up();
        p.values = BTreeMap::from([(USED, 91.0), (ERRORS, 0.0), (DISCARDS, 40.0)]);
        let mut memory = HashMap::new();
        let mut at = |minutes: i64, p: &PortNow, levels: &BTreeMap<String, Limits>| {
            judge(
                Some(p),
                "Interface 1",
                minutes * 60,
                levels,
                &mut memory,
                None,
                &mut Hour::default(),
            )
            .expect("it says something")
        };
        let none = BTreeMap::new();
        let (state, text) = at(0, &p, &none);
        assert_eq!(state, ServiceState::Ok);
        assert_eq!(
            text,
            "Up, 1 Gbit/s, 91 % used, WARN at 80 % used (for 0 of 10 min so far)."
        );
        assert_eq!(
            at(10, &p, &none),
            (
                ServiceState::Warning,
                "Up, 91 % used, WARN at 80 % used.".to_owned()
            )
        );
        let own: Limits = serde_json::from_str(r#"{"high":{"critical":90}}"#).expect("it says something");
        let own = BTreeMap::from([(USED.to_owned(), own)]);
        assert_eq!(at(11, &p, &own).0, ServiceState::Critical);
        p.values.insert(USED, 3.0);
        assert_eq!(
            at(12, &p, &none),
            (ServiceState::Ok, "Up, 1 Gbit/s, 3 % used.".to_owned())
        );
    }

    #[test]
    fn what_is_lost_all_the_time() {
        // 143 of 13,000 packets a second, and one damaged every five.
        let mut rates = [None; 12];
        (rates[1], rates[2], rates[5], rates[7]) = (Some(130e6), Some(0.2), Some(143.0), Some(13_000.0));
        let mut p = up();
        p.flow = Flow::of(&rates, p.seen.speed_bps, false);
        p.values = BTreeMap::from([(USED, 13.0), (ERRORS, 0.2), (DISCARDS, 143.0)]);
        let after = |minutes: i64, p: &PortNow, levels: &BTreeMap<String, Limits>| {
            let (mut memory, mut hour) = (HashMap::new(), Hour::default());
            let mut said = None;
            for m in 0..=minutes {
                said = judge(Some(p), "x", m * 60, levels, &mut memory, None, &mut hour);
            }
            said.expect("it says something")
        };
        let none = BTreeMap::new();
        assert_eq!(after(30, &p, &none).0, ServiceState::Ok, "it may be a burst");
        assert_eq!(
            after(40, &p, &none),
            (
                ServiceState::Warning,
                "Up, 0.2 errors/s for most of the last hour, WARN at 0.1 errors/s, 1.09 % of its packets \
                 dropped for most of the last hour, WARN at 0.1 %."
                    .to_owned()
            )
        );
        // The quick level says it already.
        p.values.insert(ERRORS, 3.0);
        let text = after(40, &p, &none).1;
        assert_eq!(text.matches("errors/s, WARN").count(), 1, "{text}");
        let never = |m: &str| (m.to_owned(), Limits::default());
        let quiet = BTreeMap::from([never(ERRORS), never(DAMAGED), never(DROPPED)]);
        assert_eq!(after(90, &p, &quiet).0, ServiceState::Ok);
    }

    #[test]
    fn trouble_from_before_a_start_goes_on() {
        let bad = Memory {
            level_state: Some(ServiceState::Warning),
            breach_since: Some(Timestamp(-100_000)),
            ..Memory::default()
        };
        let mut memory = HashMap::from([("Interface 1".to_owned(), bad)]);
        let mut p = up();
        let none = BTreeMap::new();
        assert_eq!(
            judge(
                Some(&p),
                "Interface 1",
                0,
                &none,
                &mut memory,
                None,
                &mut Hour::default()
            ),
            None
        );
        p.values.insert(USED, 91.0);
        let then = judge(
            Some(&p),
            "Interface 1",
            60,
            &none,
            &mut memory,
            None,
            &mut Hour::default(),
        )
        .expect("it says something");
        assert_eq!(then.0, ServiceState::Warning);
        assert!(memory.keys().all(|k| owner(k) == "Interface 1"));
    }

    #[test]
    fn changes_are_counted() {
        let mut f = Flaps::default();
        let start = Instant::now();
        let at = |minutes: u64| start + Duration::from_secs(minutes * 60);
        let up = Some(1_000_000);
        assert_eq!(f.next(at(0), "up", Some(500), up), 0);
        assert_eq!(f.next(at(1), "up", Some(500), up), 0);
        assert_eq!(f.next(at(2), "down", Some(900), up), 1);
        assert_eq!(f.next(at(3), "down", Some(1300), up), 3, "up and down between");
        assert_eq!(f.next(at(4), "up", None, up), 4);
        assert_eq!(
            f.next(at(5), "up", Some(1_000_050), up),
            4,
            "the time now says nothing"
        );
        assert_eq!(f.next(at(12), "up", None, up), 3);
        assert_eq!(f.next(at(14), "up", None, up), 0);
    }

    #[test]
    fn speeds_in_words() {
        assert_eq!(speed(2_500_000_000), "2.5 Gbit/s");
        assert_eq!(speed(100_000_000), "100 Mbit/s");
        assert_eq!(speed(64_000), "64 kbit/s");
    }

    #[test]
    fn own_levels_by_metric() {
        let ok = serde_json::json!({"port_used": {"high": {"warning": 90}}, "port_errors": {}});
        assert!(own_levels(&ok).is_ok());
        for bad in [
            serde_json::json!({"cpu_pct": {}}),
            serde_json::json!({"port_used": {"high": {"warning": 101}}}),
            serde_json::json!([]),
        ] {
            assert!(own_levels(&bad).is_err(), "{bad}");
        }
        assert!(METRICS.iter().all(|m| usual_levels(m).is_some()));
    }
}
