//! What agents report (phase 5, B2): how a host is now, and what it kept while
//! the server was away. The caller has checked the signature.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use sentinel_core::agent::catalog::{self, Metric};
use sentinel_core::agent::frame::Verified;
use sentinel_core::agent::messages::{Answer, Ask, Is, Late, Pace, Refusal, Report, Taken};
use sentinel_store::audit::Origin;
use sentinel_store::{Store, agents as store_agents, hosts};

use super::AgentError;
use super::intake::{self, Admitted};
use super::silence;
use crate::devices::values::{self, Reading, Values};
use crate::ingest::{CheckResult, Ingest};
use crate::push::Windows;

/// Messages with reports that one agent may send in a minute, late ones apart.
const PER_MINUTE: u32 = 20;
/// When the queue is full.
const BUSY: u32 = 30;
/// A report older than this says nothing about now (milliseconds).
const NOW: i64 = 10 * 60 * 1000;
/// The oldest late report that is kept: what an agent keeps, and an hour. The
/// averages are only made again for this long (migration 0201).
const OLDEST: i64 = 25 * 3600 * 1000;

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

/// Takes the reports of all agents. Cheap to clone.
#[derive(Clone, Default)]
pub struct Reports(Arc<Inner>);

struct Inner {
    /// By agent, and whether it was late.
    limits: Mutex<Windows<(i64, bool)>>,
    values: Values,
}

impl Default for Inner {
    fn default() -> Self {
        Self {
            limits: Mutex::new(Windows::new(PER_MINUTE)),
            values: Values::default(),
        }
    }
}

impl std::fmt::Debug for Reports {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Reports")
    }
}

impl Reports {
    /// Takes a message, all of it or nothing: its number counts as used only
    /// when there is room for what it says. So an agent that hears `Later`
    /// can send the same one again.
    pub async fn take<A>(
        &self,
        store: &Store,
        ingest: Option<&Ingest>,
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
        let Some(ingest) = ingest else {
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
            found = Found::new(host, &clock, sent.into());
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
        if let Some((at, readings)) = found.now
            && let Err(e) = self.0.values.keep(store, host, at, &readings).await
        {
            // The next report brings them again.
            tracing::warn!(host, error = %e, "keeping what an agent reported failed");
        }
        Ok(taken)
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
    fn new(host: i64, clock: &Clock, sent: Sent) -> Self {
        let mut found = Self::default();
        match sent {
            Sent::Now(report) => {
                let at = clock.right(report.at);
                let readings = readings(&report, Some(clock.difference()));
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
                        let readings = readings(&report, None);
                        found.graphs.extend(values::graphs(host, at / 1000, &readings));
                    }
                }
            }
        }
        found
    }
}

/// The values of a report that Sentinel knows. Those over the last minute are
/// kept as graphs.
fn readings(report: &Report, clock: Option<f64>) -> Vec<Reading> {
    let mut found = BTreeMap::new();
    let mut add = |name: &'static str, reading: Reading| found.insert(name, reading);
    let gauge = |m: Metric, value: f64| Reading::gauge(m.name, "", m.unit, value);

    for value in report.values.iter().filter(|v| v.instance.is_empty()) {
        let Some(m) = catalog::reported(&value.metric) else {
            continue;
        };
        match &value.is {
            Is::Number(n) if !m.text => add(m.name, gauge(m, *n)),
            Is::Text(t) if m.text => add(m.name, Reading::text(m.name, "", t)),
            _ => continue,
        };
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
        let reading = gauge(m, value);
        let graph = !report.minute.is_empty();
        add(m.name, if graph { reading.graphed() } else { reading });
    }
    for value in report.minute.iter().filter(|v| v.instance.is_empty()) {
        let Some(m) = catalog::reported(&value.metric).filter(|m| !m.text) else {
            continue;
        };
        add(m.name, gauge(m, value.average).graphed());
        if let (Some(name), Some(highest)) = (m.highest, value.highest) {
            add(name, gauge(Metric { name, ..m }, highest).graphed());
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
                value("cpu_util", "", Is::Number(12.5)),
                value("made_up", "", Is::Number(1.0)),
                value("cpu_util", "one of many", Is::Number(1.0)),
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
                metric: "cpu_util".into(),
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
        let found = Found::new(1, &clock, report(TODAY + 2 * HOUR - 4_000).into());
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
        let readings = readings(&report(TODAY), None);
        let names: Vec<&str> = readings.iter().map(|r| r.measured.metric.as_str()).collect();
        assert_eq!(names, ["agent_cpu", "agent_memory", "agent_waiting", "cpu_util"]);
        assert_eq!(value(&readings, "cpu_util"), Some(12.5));
        assert!(readings.iter().all(|r| !r.graph));
    }

    #[test]
    fn a_minute_becomes_graphs() {
        let clock = Clock {
            now: TODAY,
            theirs: TODAY,
        };
        assert!(Found::new(1, &clock, report(TODAY).into()).graphs.is_empty());
        let found = Found::new(1, &clock, with_minute(TODAY).into());
        let names: Vec<&str> = found.graphs[0].values.iter().map(|m| m.metric.as_str()).collect();
        assert_eq!(
            names,
            [
                "agent_cpu",
                "agent_memory",
                "agent_waiting",
                "clock_difference",
                "cpu_util",
                "cpu_util_highest"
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
        let found = Found::new(1, &clock, Late { reports: late }.into());
        assert!(found.now.is_none());
        // One is older than an agent keeps them.
        assert_eq!(found.graphs.len(), 1);
        assert_eq!(found.graphs[0].at, (TODAY - HOUR) / 1000);
        // Nor does an old one that comes as if it were new.
        let old = Found::new(1, &clock, with_minute(TODAY - HOUR).into());
        assert!(old.now.is_none() && old.graphs.len() == 1);
    }

    #[test]
    fn a_busy_server_slows_the_backlog() {
        assert!(pace(0, 10_000).reports > pace(2_000, 10_000).reports);
        assert_eq!(pace(9_000, 10_000).reports, 0);
        assert_eq!(pace(0, 0).reports, 30);
    }
}
