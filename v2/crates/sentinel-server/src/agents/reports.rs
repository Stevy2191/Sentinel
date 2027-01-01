//! What agents report (phase 5, B2): how a host is now, and what it kept while
//! the server was away. The caller has checked the signature.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use sentinel_core::agent::catalog::{self, Metric};
use sentinel_core::agent::frame::Verified;
use sentinel_core::agent::messages::{Answer, Ask, Is, Late, Pace, Refusal, Report, Taken};
use sentinel_core::agent::scripts;
use sentinel_store::audit::Origin;
use sentinel_store::{Store, agents as store_agents, hosts};

use super::AgentError;
use super::calls::Calls;
use super::checks::{Checks, Reported};
use super::intake::{self, Admitted};
use super::silence;
use crate::devices::values::{self, Reading, Values};
use crate::ingest::{CheckResult, Ingest};
use crate::push::Windows;
use crate::secrets::KeyRing;

/// Messages with reports that one agent may send in a minute, late ones apart.
const PER_MINUTE: u32 = 20;
/// When the queue is full.
const BUSY: u32 = 30;
/// A report older than this says nothing about now (milliseconds).
const NOW: i64 = 10 * 60 * 1000;
/// The oldest late report that is kept: what an agent keeps, and an hour. The
/// averages are only made again for this long (migration 0201).
const OLDEST: i64 = 25 * 3600 * 1000;
/// Values of disks, cards, services and containers that one host may have in a
/// day. Some become a series, so an agent that makes up names must end
/// somewhere. 100 containers have 1,300 and 300 services as many.
const NAMES: usize = 2_000;
const DAY: i64 = 24 * 3600 * 1000;

/// What came in one message.
#[derive(Debug)]
pub enum Sent {
    Now(Box<Report>),
    Late(Vec<Report>),
}

impl From<Report> for Sent {
    fn from(report: Report) -> Self {
        Self::Now(Box::new(report))
    }
}

impl From<Late> for Sent {
    fn from(late: Late) -> Self {
        Self::Late(late.reports)
    }
}

/// What it takes to take a report.
#[derive(Debug, Clone, Copy)]
pub struct With<'a> {
    pub ingest: Option<&'a Ingest>,
    pub calls: &'a Calls,
    pub keys: &'a Arc<KeyRing>,
}

/// Only for what a check says; as a value it would soon be old.
const EXPLAIN: [&str; 5] = [
    catalog::TOP_CPU.name,
    catalog::TOP_MEMORY.name,
    catalog::LOG_WARNING_LINE.name,
    catalog::LOG_CRITICAL_LINE.name,
    catalog::SCRIPT_NUMBERS.name,
];

/// Lists that an agent reads as a whole or not at all, and what it says next
/// to one even when that is empty.
const LISTS: [(Metric, Option<Metric>); 4] = [
    (catalog::SERVICE_STATE, Some(catalog::SERVICES_TROUBLE)),
    (catalog::CONTAINER_STATE, Some(catalog::CONTAINERS_TROUBLE)),
    (catalog::RAID_STATE, None),
    (catalog::LISTENING_PORT, None),
];

/// Whether this metric is a list, and the report has it. Without it nothing
/// is known: it could not be read.
fn whole(metric: &str, readings: &[Reading]) -> bool {
    let Some((list, beside)) = LISTS.iter().find(|(list, _)| list.name == metric) else {
        return false;
    };
    let says = |m: &Metric| readings.iter().any(|r| r.measured.metric == m.name);
    says(list) || beside.as_ref().is_some_and(says)
}

/// Takes the reports of all agents. Cheap to clone.
#[derive(Clone, Default)]
pub struct Reports(Arc<Inner>);

struct Inner {
    /// By agent, and whether it was late.
    limits: Mutex<Windows<(i64, bool)>>,
    /// By host.
    names: Mutex<HashMap<i64, Names>>,
    values: Values,
    checks: Checks,
}

/// What a host has had more than one of today.
#[derive(Debug, Default)]
struct Names {
    day: i64,
    known: HashSet<(&'static str, String)>,
    told: bool,
}

impl Names {
    fn admit(&mut self, host: i64, metric: &'static str, instance: &str) -> bool {
        let key = (metric, instance.to_owned());
        if self.known.contains(&key) {
            return true;
        }
        if self.known.len() >= NAMES {
            if !std::mem::replace(&mut self.told, true) {
                tracing::warn!(
                    host,
                    "an agent sends too many different values; the new ones are skipped"
                );
            }
            return false;
        }
        self.known.insert(key)
    }
}

impl Default for Inner {
    fn default() -> Self {
        Self {
            limits: Mutex::new(Windows::new(PER_MINUTE)),
            names: Mutex::default(),
            values: Values::default(),
            checks: Checks::default(),
        }
    }
}

impl std::fmt::Debug for Reports {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Reports")
    }
}

impl Reports {
    /// The host has no agent any more.
    pub fn forget(&self, host: i64) {
        self.0.checks.forget(host);
    }

    /// Takes a message, all of it or nothing: its number counts as used only
    /// when there is room for what it says. So an agent that hears `Later`
    /// can send the same one again.
    pub async fn take<A>(
        &self,
        store: &Store,
        with: With<'_>,
        frame: &Verified<'_>,
        origin: &Origin,
    ) -> Result<Answer<Taken>, AgentError>
    where
        A: Ask<Reply = Taken> + Into<Sent>,
    {
        let mut tx = store.pool().begin().await?;
        let (agent, host) = match intake::admit(&mut tx, frame.header(), origin).await? {
            Admitted::Yes { agent, host } => (agent, host),
            other => {
                tx.commit().await?;
                return Ok(other.answer().unwrap_or(Answer::Later { seconds: BUSY }));
            }
        };
        let late = A::KIND == Late::KIND;
        if let Some(wait) = self.over(agent, late) {
            return Ok(Answer::Later { seconds: wait });
        }
        let Some(ingest) = with.ingest else {
            return Ok(Answer::Later { seconds: BUSY });
        };
        let Ok(sent) = frame.read::<A>() else {
            // The same bytes will not be better the next time.
            tx.commit().await?;
            return Ok(Answer::Refused {
                reason: Refusal::Unreadable,
                last_number: None,
            });
        };
        let about = hosts::get(&mut tx, host, false)
            .await?
            .filter(|h| h.state == "enabled");
        let clock = Clock {
            now: jiff::Timestamp::now().as_millisecond(),
            theirs: frame.header().time,
        };
        // Of a paused host nothing is kept, as with every other check.
        let mut found = Found::default();
        if let Some(about) = about {
            let mut names = self.names(host, clock.now);
            found = Found::new(host, &clock, sent.into(), &mut names);
            self.0
                .names
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(host, names);
            if !late {
                store_agents::left(&mut tx, agent, None).await?;
                let here = silence::here(&mut tx, host, &about.check_mode, clock.now / 1000).await?;
                found.graphs.extend(here);
            }
        }

        let taken = Answer::Ok(Taken {
            late: pace(ingest.stats().queued, ingest.stats().capacity),
        });
        if found.graphs.is_empty() {
            tx.commit().await?;
        } else {
            let Ok(room) = ingest.room() else {
                return Ok(Answer::Later { seconds: BUSY });
            };
            tx.commit().await?;
            room.fill(found.graphs);
        }
        // It counts as taken: what fails from here on, the next report makes
        // up for.
        if let Some((at, readings)) = found.now {
            let mut kept = readings.clone();
            kept.retain(|r| !EXPLAIN.contains(&r.measured.metric.as_str()));
            if let Err(e) = self.0.values.keep(store, host, at, &kept).await {
                tracing::warn!(host, error = %e, "keeping what an agent reported failed");
            }
            let list = |metric: &str| whole(metric, &readings);
            if let Err(e) = self.0.values.clear(store, host, &kept, list).await {
                tracing::warn!(host, error = %e, "taking away what an agent does not report any more failed");
            }
            let reported = Reported {
                host,
                at,
                readings: &readings,
            };
            let judged = async {
                let eval = with.calls.rules(store).await?;
                self.0.checks.judge(store, with.keys, &eval, reported).await
            };
            match judged.await {
                Ok(results) if results.is_empty() => {}
                Ok(results) => {
                    if let Ok(room) = ingest.room() {
                        room.fill(results);
                    }
                }
                Err(e) => tracing::warn!(host, error = %e, "judging what an agent reported failed"),
            }
        }
        Ok(taken)
    }

    /// What this host has had today. Its reports come one after another.
    fn names(&self, host: i64, now: i64) -> Names {
        let mut all = self.0.names.lock().unwrap_or_else(PoisonError::into_inner);
        let names = all.remove(&host).unwrap_or_default();
        let day = now.div_euclid(DAY);
        if names.day == day {
            names
        } else {
            Names {
                day,
                ..Names::default()
            }
        }
    }

    /// Seconds to wait, for an agent that sends too much.
    fn over(&self, agent: i64, late: bool) -> Option<u32> {
        let mut limits = self.0.limits.lock().unwrap_or_else(PoisonError::into_inner);
        limits.hit(&(agent, late), Instant::now()).map(seconds)
    }
}

pub(super) fn seconds(wait: Duration) -> u32 {
    u32::try_from(wait.as_secs()).unwrap_or(BUSY).max(1)
}

/// How fast the backlog of an agent may come, so that live checks go first
/// when many agents return together.
fn pace(queued: u64, capacity: u64) -> Pace {
    let (reports, seconds) = match queued.saturating_mul(100) / capacity.max(1) {
        0..10 => (30, 30),
        10..50 => (15, 60),
        // The answer to the next report says when to go on.
        _ => (0, 60),
    };
    Pace { reports, seconds }
}

/// The host's clock is not trusted: times are corrected by how far it is off.
struct Clock {
    /// The server's (milliseconds).
    now: i64,
    /// The host's, when it sent this.
    theirs: i64,
}

impl Clock {
    /// Seconds that the host is ahead.
    fn difference(&self) -> f64 {
        #[allow(clippy::cast_precision_loss, reason = "a difference in milliseconds")]
        let ms = self.theirs.saturating_sub(self.now) as f64;
        // Tenths: the way here takes time too.
        (ms / 100.0).round() / 10.0
    }

    /// When something was, by the server's clock; never later than now.
    fn right(&self, at: i64) -> i64 {
        let ago = self.theirs.saturating_sub(at).max(0);
        self.now.saturating_sub(ago)
    }
}

/// What a message says about its host.
#[derive(Debug, Default)]
struct Found {
    /// How it is now, and when that was (seconds).
    now: Option<(i64, Vec<Reading>)>,
    /// What goes on to be judged and kept as graphs.
    graphs: Vec<CheckResult>,
}

impl Found {
    fn new(host: i64, clock: &Clock, sent: Sent, names: &mut Names) -> Self {
        let mut admit = |metric, instance: &str| names.admit(host, metric, instance);
        let mut found = Self::default();
        match sent {
            Sent::Now(report) => {
                let at = clock.right(report.at);
                let readings = readings(&report, Some(clock.difference()), &mut admit);
                if clock.now - at <= OLDEST {
                    found.graphs.extend(values::graphs(host, at / 1000, &readings));
                }
                if clock.now - at <= NOW {
                    found.now = Some((at / 1000, readings));
                }
            }
            Sent::Late(reports) => {
                for report in reports {
                    let at = clock.right(report.at);
                    if clock.now - at <= OLDEST {
                        let readings = readings(&report, None, &mut admit);
                        found.graphs.extend(values::graphs(host, at / 1000, &readings));
                    }
                }
            }
        }
        found
    }
}

/// The value that an agent calls so, if Sentinel knows it and it may be kept.
fn known(name: &str, instance: &str, admit: &mut impl FnMut(&'static str, &str) -> bool) -> Option<Metric> {
    let m = catalog::reported(name).filter(|m| m.many != instance.is_empty())?;
    let fits = !m.many || (!instance.chars().any(char::is_control) && admit(m.name, instance));
    fits.then_some(m)
}

/// The values of a report that Sentinel knows. Those over the last minute are
/// kept as graphs.
fn readings(
    report: &Report,
    clock: Option<f64>,
    admit: &mut impl FnMut(&'static str, &str) -> bool,
) -> Vec<Reading> {
    let mut found = BTreeMap::new();
    let gauge = |m: Metric, instance: &str, value: f64| Reading::gauge(m.name, instance, m.unit, value);

    for value in &report.values {
        let Some(m) = known(&value.metric, &value.instance, admit) else {
            continue;
        };
        let reading = match &value.is {
            Is::Number(n) if !m.text => gauge(m, &value.instance, *n),
            Is::Text(t) if m.name == catalog::SCRIPT_NUMBERS.name => {
                // Each becomes a series, so there is an end to new names.
                let mut numbers = scripts::read(t);
                numbers.retain(|n| admit(m.name, &format!("{} {}", value.instance, n.name)));
                Reading::text(m.name, value.instance.as_str(), &scripts::write(&numbers))
            }
            Is::Text(t) if m.text => Reading::text(m.name, value.instance.as_str(), t),
            _ => continue,
        };
        found.insert((m.name, value.instance.as_str()), reading);
    }
    // The agent's own, once a minute like the others.
    let own = [
        Some((catalog::AGENT_CPU, report.agent.cpu_percent)),
        #[allow(clippy::cast_precision_loss, reason = "an agent uses megabytes")]
        Some((catalog::AGENT_MEMORY, report.agent.memory_bytes as f64)),
        Some((catalog::AGENT_WAITING, f64::from(report.agent.waiting))),
        clock.map(|difference| (catalog::CLOCK_DIFFERENCE, difference)),
    ];
    for (m, value) in own.into_iter().flatten() {
        let reading = gauge(m, "", value);
        let graph = !report.minute.is_empty();
        found.insert((m.name, ""), if graph { reading.graphed() } else { reading });
    }
    for value in &report.minute {
        let instance = value.instance.as_str();
        let Some(m) = known(&value.metric, instance, admit).filter(|m| m.graph && !m.text) else {
            continue;
        };
        found.insert((m.name, instance), gauge(m, instance, value.average).graphed());
        if let (Some(name), Some(highest)) = (m.highest, value.highest) {
            let highest = gauge(Metric { name, ..m }, instance, highest).graphed();
            found.insert((name, instance), highest);
        }
    }
    found.into_values().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use sentinel_core::agent::messages::{Average, Own, Value};

    const HOUR: i64 = 3600 * 1000;
    const TODAY: i64 = 1_800_000_000_000;

    fn report(at: i64) -> Report {
        let value = |metric: &str, instance: &str, is| Value {
            metric: metric.into(),
            instance: instance.into(),
            is,
        };
        Report {
            at,
            values: vec![
                value("cpu_pct", "", Is::Number(12.5)),
                value("made_up", "", Is::Number(1.0)),
                value("cpu_pct", "one of many", Is::Number(1.0)),
                value("clock_difference", "", Is::Number(77.0)),
            ],
            minute: Vec::new(),
            agent: Own {
                cpu_percent: 0.2,
                memory_bytes: 20_000_000,
                waiting: 3,
            },
        }
    }

    fn with_minute(at: i64) -> Report {
        Report {
            minute: vec![Average {
                metric: "cpu_pct".into(),
                instance: String::new(),
                average: 40.0,
                highest: Some(95.0),
            }],
            ..report(at)
        }
    }

    fn value(readings: &[Reading], metric: &str) -> Option<f64> {
        let found = readings.iter().find(|r| r.measured.metric == metric)?;
        found.measured.value
    }

    #[test]
    fn a_wrong_clock_is_corrected() {
        // Two hours ahead.
        let clock = Clock {
            now: TODAY,
            theirs: TODAY + 2 * HOUR,
        };
        assert!((clock.difference() - 7200.0).abs() < 0.01);
        let found = Found::new(
            1,
            &clock,
            report(TODAY + 2 * HOUR - 4_000).into(),
            &mut Names::default(),
        );
        let (at, readings) = found.now.unwrap_or_default();
        assert_eq!(at, TODAY / 1000 - 4);
        // The server's own, and not what the agent says it is.
        assert_eq!(value(&readings, "clock_difference"), Some(7200.0));
        // Later than now is now, and odd numbers do no harm.
        assert_eq!(clock.right(TODAY + 9 * HOUR), TODAY);
        assert_eq!(clock.right(i64::MAX), TODAY);
        let odd = Clock {
            now: TODAY,
            theirs: i64::MIN,
        };
        assert!(odd.difference() < 0.0);
        assert_eq!(odd.right(i64::MAX), TODAY);
        assert!(odd.right(i64::MIN) <= TODAY);
    }

    #[test]
    fn only_known_values_are_kept() {
        let readings = readings(&report(TODAY), None, &mut |_, _| true);
        let names: Vec<&str> = readings.iter().map(|r| r.measured.metric.as_str()).collect();
        assert_eq!(names, ["agent_cpu", "agent_memory", "agent_waiting", "cpu_pct"]);
        assert_eq!(value(&readings, "cpu_pct"), Some(12.5));
        assert!(readings.iter().all(|r| !r.graph));
    }

    #[test]
    fn each_disk_and_core_has_its_own() {
        let mut from = with_minute(TODAY);
        let value = |metric: &str, instance: &str, n| Value {
            metric: metric.into(),
            instance: instance.into(),
            is: Is::Number(n),
        };
        from.values.extend([
            value("storage_pct", "/", 40.0),
            value("storage_pct", "/home", 60.0),
            value("storage_pct", "", 1.0),
            value("storage_pct", "/odd\n", 1.0),
            value("cpu_core_pct", "0", 5.0),
        ]);
        let average = |metric: &str, instance: &str| Average {
            metric: metric.into(),
            instance: instance.into(),
            average: 41.0,
            highest: None,
        };
        // A core is kept as it is now, whatever the agent sends.
        from.minute
            .extend([average("storage_pct", "/"), average("cpu_core_pct", "0")]);
        let readings = readings(&from, None, &mut |_, _| true);
        let of = |metric: &str| -> Vec<(&str, Option<f64>, bool)> {
            let found = readings.iter().filter(|r| r.measured.metric == metric);
            found
                .map(|r| (r.measured.instance.as_str(), r.measured.value, r.graph))
                .collect()
        };
        assert_eq!(
            of("storage_pct"),
            [("/", Some(41.0), true), ("/home", Some(60.0), false)]
        );
        assert_eq!(of("cpu_core_pct"), [("0", Some(5.0), false)]);
    }

    #[test]
    fn made_up_names_end_somewhere() {
        let mut names = Names::default();
        for n in 0..NAMES {
            assert!(names.admit(1, "storage_pct", &format!("/{n}")));
        }
        assert!(!names.admit(1, "storage_pct", "/one more"));
        // Those that were there go on.
        assert!(names.admit(1, "storage_pct", "/0"));

        let all = Reports::default();
        names.day = 5;
        all.0
            .names
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(1, names);
        assert!(!all.names(1, 5 * DAY + 1).admit(1, "storage_pct", "/one more"));
        assert!(all.names(1, 6 * DAY).admit(1, "storage_pct", "/one more"));
    }

    #[test]
    fn a_minute_becomes_graphs() {
        let clock = Clock {
            now: TODAY,
            theirs: TODAY,
        };
        assert!(
            Found::new(1, &clock, report(TODAY).into(), &mut Names::default())
                .graphs
                .is_empty()
        );
        let found = Found::new(1, &clock, with_minute(TODAY).into(), &mut Names::default());
        let names: Vec<&str> = found.graphs[0].values.iter().map(|m| m.metric.as_str()).collect();
        assert_eq!(
            names,
            [
                "agent_cpu",
                "agent_memory",
                "agent_waiting",
                "clock_difference",
                "cpu_pct",
                "cpu_pct_highest"
            ]
        );
    }

    #[test]
    fn late_reports_say_nothing_about_now() {
        let clock = Clock {
            now: TODAY,
            theirs: TODAY,
        };
        let late = vec![with_minute(TODAY - HOUR), with_minute(TODAY - 30 * HOUR)];
        let found = Found::new(1, &clock, Late { reports: late }.into(), &mut Names::default());
        assert!(found.now.is_none());
        // One is older than an agent keeps them.
        assert_eq!(found.graphs.len(), 1);
        assert_eq!(found.graphs[0].at, (TODAY - HOUR) / 1000);
        // Nor does an old one that comes as if it were new.
        let old = Found::new(1, &clock, with_minute(TODAY - HOUR).into(), &mut Names::default());
        assert!(old.now.is_none() && old.graphs.len() == 1);
    }

    #[test]
    fn a_busy_server_slows_the_backlog() {
        assert!(pace(0, 10_000).reports > pace(2_000, 10_000).reports);
        assert_eq!(pace(9_000, 10_000).reports, 0);
        assert_eq!(pace(0, 0).reports, 30);
    }
}
