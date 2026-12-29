//! Checks of what agents report (phase 5, D2). The profile of the system says
//! what a server has to watch and from when on it is a problem, as for a
//! device over SNMP, and each report is judged by it. The first report of a
//! host adds the checks that are worth having; what comes later is offered.
//! Developer notes: `v2/docs/dev/agent.md`.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use sentinel_core::agent::{catalog, scripts};
use sentinel_profiles::format::{AgentOs, Limits, Recommend, State};
use sentinel_profiles::library::Library;
use sentinel_state::ServiceState;
use sentinel_store::agents::{self as store_agents, HealthCheck};
use sentinel_store::audit::{Actor, Origin};
use sentinel_store::snmp_devices::Uptime;
use sentinel_store::{Store, StoreError, device_offers};
use sqlx::PgConnection;

use super::own::Own;
use crate::devices::health::{self, Sample};
use crate::devices::remember::{self, News, Offered, Remembered};
use crate::devices::trend::{Graph, Past};
use crate::devices::values::Reading;
use crate::devices::{self, profiles, uptime};
use crate::ingest::{CheckResult, Measured, Verdict};
use crate::rules::{Check, Evaluator};
use crate::secrets::KeyRing;
use crate::services::{ServiceError, ServiceInput, ServiceKind, Services};

/// The kind of these checks.
pub const KIND: &str = device_offers::AGENT;
/// Without this one a report is not whole: the first after a start has
/// nothing that is worked out from two.
const WHOLE: &str = "cpu_pct";
/// How long a server has been up. It has no level: that it started again is
/// what counts.
const UPTIME: &str = "uptime";

/// Ports on which something listens.
const PORTS: &str = catalog::LISTENING_PORT.name;

/// What scripts on the server say.
const SCRIPT: &str = catalog::SCRIPT_CHECK.name;

/// The services and containers that should run and do not, by name.
const SERVICES: &str = "services_trouble";
const CONTAINERS: &str = "containers_trouble";
/// One service.
const SERVICE: &str = catalog::SERVICE_STATE.name;
/// How many of those in trouble are named, as the agent does.
const NAMED: usize = 20;

/// The checks of all agents.
#[derive(Debug)]
pub struct Checks {
    offered: Offered,
    /// By host.
    remembered: Mutex<HashMap<i64, Remembered>>,
}

impl Default for Checks {
    fn default() -> Self {
        Self {
            offered: Offered::new(KIND),
            remembered: Mutex::default(),
        }
    }
}

/// The system of an agent, as profiles call it.
fn os(name: &str) -> Option<AgentOs> {
    match name {
        "linux" => Some(AgentOs::Linux),
        "windows" => Some(AgentOs::Windows),
        _ => None,
    }
}

/// The id of the profile that the host's agent gets.
pub async fn profile(conn: &mut PgConnection, host: i64) -> Result<Option<String>, StoreError> {
    let system = store_agents::system(conn, host).await?;
    let library = profiles::current();
    Ok(system
        .and_then(|s| library.pick_agent(os(&s)?))
        .map(|p| p.id.clone()))
}

/// What a server has to watch, with how it is now. `off` are the services that
/// nobody wants to hear of.
fn samples(library: &Library, os: AgentOs, readings: &[Reading], off: &BTreeSet<String>) -> Vec<Sample> {
    let Some(profile) = library.pick_agent(os) else {
        return Vec::new();
    };
    let of = |metric: &str| {
        let metric = metric.to_owned();
        readings.iter().filter(move |r| r.measured.metric == metric)
    };
    let agents = profile.checks.iter().filter(|(_, c)| c.agent);
    agents
        .flat_map(|(id, c)| {
            of(&c.metric).filter_map(move |r| {
                let value = r.measured.value;
                let word = r.measured.text.as_deref();
                let word = word.map(|text| {
                    let left = (c.metric == SERVICES).then(|| without(readings, off)).flatten();
                    left.unwrap_or_else(|| meaning(&c.metric, text))
                });
                (value.is_some() || word.is_some()).then(|| Sample {
                    value,
                    word,
                    ..health::sample(id, c, &r.measured.instance)
                })
            })
        })
        .collect()
}

/// What the check of all services says when some of those in trouble are not
/// monitored; `None` when that makes no difference. The agent does not know
/// which: it names them all.
fn without(readings: &[Reading], off: &BTreeSet<String>) -> Option<(State, String)> {
    let trouble = readings.iter().filter_map(|r| {
        let text = r.measured.text.as_deref()?;
        // Those that the agent counts as trouble too.
        let bad = matches!(text.split(',').next(), Some("failed" | "stopped" | "restarting"));
        (r.measured.metric == SERVICE && bad).then_some((r.measured.instance.as_str(), text))
    });
    let (quiet, loud): (Vec<_>, Vec<_>) = trouble.partition(|(name, _)| off.contains(*name));
    if quiet.is_empty() {
        return None;
    }
    let list = |all: &[(&str, &str)]| {
        let names = all
            .iter()
            .take(NAMED)
            .map(|(name, text)| format!("{name} ({text})"));
        let more = all.len().saturating_sub(NAMED);
        let more = if more > 0 {
            format!(" and {more} more")
        } else {
            String::new()
        };
        names.collect::<Vec<_>>().join(", ") + &more
    };
    Some(if loud.is_empty() {
        let quiet = list(&quiet);
        (
            State::Ok,
            format!("Every monitored service runs. Not monitored: {quiet}"),
        )
    } else {
        (State::Warning, list(&loud))
    })
}

/// What a word of an agent means, and how a check says it.
fn meaning(metric: &str, text: &str) -> (State, String) {
    let said = |state| (state, text.to_owned());
    let all = match metric {
        SERVICES => Some("Every service that should run does"),
        CONTAINERS => Some("Every container that should run does, and is well"),
        _ => None,
    };
    if let Some(all) = all {
        return match text {
            "none" => (State::Ok, all.to_owned()),
            _ => said(State::Warning),
        };
    }
    if metric == PORTS {
        return said(State::Ok);
    }
    if metric == SCRIPT {
        let (how, text) = text.split_once(',').unwrap_or((text, ""));
        let state = match how {
            "ok" => State::Ok,
            "warning" => State::Warning,
            "critical" => State::Critical,
            _ => State::Unknown,
        };
        return (state, text.trim_start().to_owned());
    }
    // It says nothing about what it looks at.
    if metric == catalog::SCRIPT_STATE.name {
        let worked = text.starts_with("worked");
        return said(if worked { State::Ok } else { State::Unknown });
    }
    // "failed, exit code 1"
    match text.split(',').next() {
        Some("running" | "starting" | "healthy") => said(State::Ok),
        Some("restarting") => (State::Critical, "it ends and starts again and again".to_owned()),
        Some("paused" | "rebuilding" | "bad sectors" | "worn" | "hot") => said(State::Warning),
        Some("stopped" | "ended" | "failed" | "unhealthy" | "degraded" | "failing") => said(State::Critical),
        _ => said(State::Unknown),
    }
}

/// The programs behind a value that is too high, if the agent named them.
fn why<'a>(metric: &str, readings: &'a [Reading]) -> Option<&'a str> {
    let top = match metric {
        WHOLE => catalog::TOP_CPU,
        "memory_pct" => catalog::TOP_MEMORY,
        _ => return None,
    };
    let found = readings.iter().find(|r| r.measured.metric == top.name)?;
    found.measured.text.as_deref()
}

/// The numbers of a script's check, for its graphs.
fn numbers(check: &str, readings: &[Reading]) -> Vec<Measured> {
    let is = |r: &&Reading| r.measured.metric == catalog::SCRIPT_NUMBERS.name && r.measured.instance == check;
    let text = readings.iter().find(is).and_then(|r| r.measured.text.as_deref());
    let all = scripts::read(text.unwrap_or_default());
    all.into_iter()
        .map(|n| Reading::gauge(&n.name, "", &n.unit, n.value).measured)
        .collect()
}

/// A report of a host, to be judged.
#[derive(Debug, Clone, Copy)]
pub struct Reported<'a> {
    pub host: i64,
    /// When it was so (seconds).
    pub at: i64,
    pub readings: &'a [Reading],
}

impl Checks {
    fn remembered(&self) -> MutexGuard<'_, HashMap<i64, Remembered>> {
        self.remembered.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The host has no agent any more; the next one starts anew.
    pub fn forget(&self, host: i64) {
        self.offered.forget(host);
        self.remembered().remove(&host);
    }

    /// What a report means for the checks of its host.
    pub async fn judge(
        &self,
        store: &Store,
        keys: &Arc<KeyRing>,
        eval: &Evaluator,
        reported: Reported<'_>,
    ) -> Result<Vec<CheckResult>, StoreError> {
        let Reported { host, at, readings } = reported;
        if !readings.iter().any(|r| r.measured.metric == WHOLE) {
            return Ok(Vec::new());
        }
        let (system, off) = {
            let mut conn = store.pool().acquire().await?;
            (
                store_agents::system(&mut conn, host).await?,
                device_offers::ignored(&mut conn, host, KIND, SERVICE).await?,
            )
        };
        let Some(os) = system.as_deref().and_then(os) else {
            return Ok(Vec::new());
        };
        let samples = samples(&profiles::current(), os, readings, &off);
        if let Some(news) = self.offered.news(store, host, &samples).await? {
            write(store, keys, host, &news, &samples, at).await?;
            self.offered.written(news);
        }

        let checks = {
            let mut conn = store.pool().acquire().await?;
            store_agents::health_checks(&mut conn, host).await?
        };
        let watched: Vec<Watched<'_>> = checks
            .iter()
            .filter_map(|c| Watched::new(c, eval, host, &samples))
            .collect();
        if !self.remembered().contains_key(&host) {
            let remembered = Remembered::read(store, host, at).await?;
            self.remembered().entry(host).or_insert(remembered);
        }
        self.before(store, host, &watched, at).await?;

        let mut all = self.remembered();
        let mem = all.entry(host).or_default();
        let own: Vec<(&str, Own)> = checks
            .iter()
            .filter_map(|c| Some((c.name.as_str(), Own::parse(&c.params)?.ok()?)))
            .collect();
        let there =
            |name: &str| watched.iter().any(|w| w.name == name) || own.iter().any(|(own, _)| *own == name);
        mem.levels.retain(|name, _| there(name));
        mem.missing.retain(|name, _| there(name));
        mem.past.retain(|name, _| there(name));
        let result = |name: &str, verdict, output| CheckResult {
            host_id: host,
            service: name.to_owned(),
            at,
            verdict,
            output,
            values: Vec::new(),
            passive: false,
        };
        let mut judged: Vec<CheckResult> = Vec::new();
        for (name, settings) in &own {
            if let Some((state, output)) = settings.judge(name, readings, mem) {
                judged.push(result(name, Verdict::Service(state), output));
            }
        }
        judged.extend(watched.iter().filter_map(|w| {
            let (verdict, mut output) = w.judge(at, mem)?;
            let bad = matches!(
                verdict,
                Verdict::Service(ServiceState::Warning | ServiceState::Critical)
            );
            if let Some(why) = w.sample.filter(|_| bad).and_then(|s| why(&s.metric, readings)) {
                output = format!("{output} Using the most: {why}.");
            }
            let mut result = result(w.name, verdict, output);
            if let Some(s) = w.sample.filter(|s| s.metric == SCRIPT) {
                result.values = numbers(&s.instance, readings);
            }
            Some(result)
        }));
        Ok(judged)
    }

    /// Reads what was before, for checks that compare with it.
    async fn before(
        &self,
        store: &Store,
        host: i64,
        watched: &[Watched<'_>],
        at: i64,
    ) -> Result<(), StoreError> {
        let mut due: Vec<(&Watched<'_>, &Sample, Limits, Past, bool)> = Vec::new();
        {
            let all = self.remembered();
            let mem = all.get(&host);
            for w in watched {
                let Some(sample) = w.sample else { continue };
                let limits = sample.levels(w.own);
                let past = mem.and_then(|m| m.past.get(w.name)).cloned().unwrap_or_default();
                if past.due(&limits, at) {
                    let was = mem.and_then(|m| m.levels.get(w.name)?.level_state);
                    due.push((w, sample, limits, past, was == Some(ServiceState::Warning)));
                }
            }
        }
        if due.is_empty() {
            return Ok(());
        }
        let mut conn = store.pool().acquire().await?;
        for (_, sample, limits, past, bad) in &mut due {
            let graph = Graph {
                metrics: vec![sample.metric.clone()],
                instance: sample.instance.clone(),
                factor: 1.0,
            };
            past.read(&mut conn, host, &graph, limits, at, *bad).await?;
        }
        drop(conn);
        let mut all = self.remembered();
        let mem = all.entry(host).or_default();
        mem.past.extend(
            due.into_iter()
                .map(|(w, _, _, past, _)| (w.name.to_owned(), past)),
        );
        Ok(())
    }
}

/// Writes down what a host offers. The first time it also adds the checks
/// that are worth having, all or none, but for what is watched already: one
/// full disk is one problem.
async fn write(
    store: &Store,
    keys: &Arc<KeyRing>,
    host: i64,
    news: &News,
    samples: &[Sample],
    at: i64,
) -> Result<(), StoreError> {
    let mut tx = store.pool().begin().await?;
    let first = !device_offers::any(&mut tx, host, KIND).await?;
    let twice = news.write(&mut tx, at).await?;
    if first {
        let services = Services::new(store.clone(), Arc::clone(keys));
        let (actor, origin) = (Actor::system("agents"), Origin::default());
        let wanted = samples.iter().filter(|s| s.recommend == Recommend::Watch);
        for s in wanted.filter(|s| !twice.contains(&(s.metric.clone(), s.instance.clone()))) {
            let input = ServiceInput {
                name: s.name.chars().take(128).collect(),
                kind: ServiceKind::Agent,
                params: s.params(),
                secrets: Default::default(),
            };
            let mut one = sqlx::Acquire::begin(&mut *tx).await?;
            match services.create_in(&mut one, host, &input, &actor, &origin).await {
                Ok(_) => one.commit().await?,
                Err(ServiceError::Store(e)) => return Err(e),
                // It stays an offer.
                Err(e) => {
                    tracing::warn!(error = %e, host_id = host, check = s.check, "a server got one check less");
                    one.rollback().await?;
                }
            }
        }
    }
    tx.commit().await?;
    Ok(())
}

/// A check, and what it looks at in this report.
struct Watched<'a> {
    name: &'a str,
    /// Its levels, when they are not those of the profile.
    own: Option<Limits>,
    /// `None`: the report does not have it.
    sample: Option<&'a Sample>,
    /// The port, when that is what it looks at and the agent named others.
    port: Option<String>,
    /// It is what a script says.
    script: bool,
}

impl<'a> Watched<'a> {
    fn new(c: &'a HealthCheck, eval: &Evaluator, host: i64, samples: &'a [Sample]) -> Option<Self> {
        let (metric, instance) = devices::wants(&c.params)?;
        let check = Check {
            name: &c.name,
            kind: KIND,
            port_role: None,
        };
        let ports = metric == PORTS && samples.iter().any(|s| s.metric == PORTS);
        Some(Self {
            name: &c.name,
            own: devices::levels(eval, host, check, &c.params).remove(&metric),
            sample: samples
                .iter()
                .find(|s| (&s.metric, &s.instance) == (&metric, &instance)),
            port: ports.then_some(instance),
            script: metric == SCRIPT,
        })
    }

    /// `None` when this report cannot say.
    fn judge(&self, at: i64, mem: &mut Remembered) -> Option<(Verdict, String)> {
        let Some(sample) = self.sample else {
            return remember::missed(&mut mem.missing, self.name).then(|| {
                // A port closes when its program stops: that is what this
                // check is for.
                if let Some(port) = &self.port {
                    let output = format!("{port}: nothing listens on it any more.");
                    return (Verdict::Service(ServiceState::Critical), output);
                }
                if self.script {
                    let output = "No script on the server says anything about this any more.";
                    return (Verdict::Service(ServiceState::Unknown), output.to_owned());
                }
                let output = "The server does not have this any more.";
                (Verdict::Gone, output.to_owned())
            });
        };
        mem.missing.remove(self.name);
        if let Some((state, text)) = sample.word.as_ref().filter(|_| self.script) {
            let (state, plain) = match state {
                State::Ok => (ServiceState::Ok, "OK"),
                State::Warning => (ServiceState::Warning, "Warning"),
                State::Critical => (ServiceState::Critical, "Critical"),
                State::Unknown | State::Skip => (ServiceState::Unknown, "Unknown"),
            };
            // As the script says it.
            let text = if text.is_empty() { plain } else { text };
            return Some((Verdict::Service(state), text.to_owned()));
        }
        if sample.metric == UPTIME {
            let (state, output) = restarted(sample.value.unwrap_or_default(), at);
            let verdict = match state {
                // Servers start again for updates all the time.
                ServiceState::Warning => Verdict::Notice,
                state => Verdict::Service(state),
            };
            return Some((verdict, output));
        }
        let levels = mem.levels.entry(self.name.to_owned()).or_default();
        let (state, output) = sample.judge(at, self.own, None, levels, mem.past.get_mut(self.name));
        Some((Verdict::Service(state), output))
    }
}

/// Whether the server started again a moment ago.
pub(crate) fn restarted(up: f64, at: i64) -> (ServiceState, String) {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "seconds; far too many become the most"
    )]
    let booted_at = at.saturating_sub(up.max(0.0) as i64);
    let up = Uptime {
        ticks: 0,
        of: KIND.to_owned(),
        seen_at: at,
        booted_at,
        restarted_at: Some(booted_at),
        up_before: None,
    };
    uptime::judge(Some(&up), at)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn readings() -> Vec<Reading> {
        vec![
            Reading::gauge("cpu_pct", "", "%", 12.0),
            Reading::gauge("storage_pct", "/", "%", 40.0),
            Reading::gauge("storage_pct", "/srv", "%", 96.0),
            Reading::gauge("cpu_pct_highest", "", "%", 99.0),
        ]
    }

    #[test]
    fn a_report_becomes_what_can_be_watched() {
        let all = samples(
            &profiles::current(),
            AgentOs::Linux,
            &readings(),
            &BTreeSet::new(),
        );
        let names: Vec<&str> = all.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["CPU", "Storage /", "Storage /srv"]);
    }

    #[test]
    fn services_that_do_not_run_are_a_problem() {
        let readings = [
            Reading::text("service_state", "backup", "failed, exit code 3"),
            Reading::text("service_state", "cron", "running"),
            Reading::text("services_trouble", "", "backup (failed, exit code 3)"),
        ];
        let all = samples(&profiles::current(), AgentOs::Linux, &readings, &BTreeSet::new());
        let mut mem = Remembered::default();
        let mut judged: Vec<(&str, Recommend, ServiceState, String)> = all
            .iter()
            .map(|s| {
                let (state, output) =
                    s.judge(0, None, None, mem.levels.entry(String::new()).or_default(), None);
                (s.name.as_str(), s.recommend, state, output)
            })
            .collect();
        judged.sort_by_key(|j| j.0);
        let is = |i: usize| (judged[i].0, judged[i].1, judged[i].2, judged[i].3.as_str());
        assert_eq!(
            is(0),
            (
                "Service backup",
                Recommend::Offer,
                ServiceState::Critical,
                "backup: failed, exit code 3."
            )
        );
        assert_eq!(
            is(1),
            (
                "Service cron",
                Recommend::Offer,
                ServiceState::Ok,
                "cron: running."
            )
        );
        assert_eq!(
            is(2),
            (
                "Services",
                Recommend::Watch,
                ServiceState::Warning,
                "backup (failed, exit code 3)."
            )
        );
        for (text, state) in [
            ("healthy, being checked 25 %", State::Ok),
            ("rebuilding, 12 %", State::Warning),
            ("degraded, 1 disk is missing", State::Critical),
            ("failed, inactive", State::Critical),
        ] {
            assert_eq!(meaning("raid_state", text), (state, text.to_owned()));
        }
        for (text, state) in [
            ("healthy", State::Ok),
            ("hot, 61 °C", State::Warning),
            ("worn, 92 % of its life is used", State::Warning),
            ("bad sectors, 8 could not be read", State::Warning),
            ("failing, it says so itself", State::Critical),
            ("unknown, it was not read for a day", State::Unknown),
        ] {
            assert_eq!(meaning("disk_health", text), (state, text.to_owned()));
        }
        assert_eq!(meaning(SERVICES, "none").0, State::Ok);
        assert_eq!(meaning(CONTAINERS, "none").0, State::Ok);
        assert_eq!(meaning(CONTAINERS, "web (unhealthy)").0, State::Warning);
        assert_eq!(meaning("container_state", "unhealthy").0, State::Critical);
        assert_eq!(
            meaning("container_state", "restarting, exit code 1").0,
            State::Critical
        );
    }

    #[test]
    fn services_that_are_not_monitored_are_left_out() {
        let service = |name: &str, text: &str| Reading::text(SERVICE, name, text);
        let mut readings = vec![
            service("backup", "failed, exit code 3"),
            service("cron", "running"),
            service("snapd", "stopped"),
            Reading::text(SERVICES, "", "backup (failed, exit code 3), snapd (stopped)"),
        ];
        let says = |readings: &[Reading], off: &[&str]| {
            let off = off.iter().map(|&name| name.to_owned()).collect();
            let all = samples(&profiles::current(), AgentOs::Linux, readings, &off);
            all.into_iter()
                .find(|s| s.metric == SERVICES)
                .and_then(|s| s.word)
        };
        let warning = |text: &str| Some((State::Warning, text.to_owned()));
        let both = warning("backup (failed, exit code 3), snapd (stopped)");
        assert_eq!(says(&readings, &[]), both);
        // One that runs makes no difference, nor does one that is not there.
        assert_eq!(says(&readings, &["cron", "gone"]), both);
        assert_eq!(
            says(&readings, &["snapd"]),
            warning("backup (failed, exit code 3)")
        );
        let ok = "Every monitored service runs. Not monitored: snapd (stopped)";
        readings.remove(0);
        assert_eq!(says(&readings, &["snapd"]), Some((State::Ok, ok.to_owned())));
    }

    #[test]
    fn what_a_script_says_is_the_result() {
        let readings = [
            Reading::text("script_check", "Backup age", "warning, 27 hours old"),
            Reading::text("script_check", "Mail", "ok, "),
            Reading::text("script_numbers", "Backup age", "hours=27 size=1.5GB"),
            Reading::text("script_state", "backup.sh", "failed, it printed nothing"),
        ];
        let all = samples(&profiles::current(), AgentOs::Linux, &readings, &BTreeSet::new());
        let mut mem = Remembered::default();
        let mut judge = |name: &str, sample: Option<&Sample>, script| {
            let watched = Watched {
                name,
                own: None,
                sample,
                port: None,
                script,
            };
            watched.judge(0, &mut mem)
        };
        let of = |name: &str| all.iter().find(|s| s.name == name);
        let is = |state, text: &str| Some((Verdict::Service(state), text.to_owned()));
        assert_eq!(
            judge("a", of("Backup age"), true),
            is(ServiceState::Warning, "27 hours old")
        );
        assert_eq!(judge("b", of("Mail"), true), is(ServiceState::Ok, "OK"));
        assert_eq!(
            judge("c", of("Script backup.sh"), false),
            is(ServiceState::Unknown, "backup.sh: failed, it printed nothing.")
        );
        assert_eq!((judge("d", None, true), judge("d", None, true)), (None, None));
        assert_eq!(
            judge("d", None, true),
            is(
                ServiceState::Unknown,
                "No script on the server says anything about this any more."
            )
        );
        let kept = numbers("Backup age", &readings);
        let kept: Vec<_> = kept
            .iter()
            .map(|m| (m.metric.as_str(), m.value, m.unit.as_str()))
            .collect();
        assert_eq!(kept, [("hours", Some(27.0), ""), ("size", Some(1.5), "GB")]);
        assert!(numbers("Mail", &readings).is_empty());
    }

    #[test]
    fn what_is_missing_is_gone_after_a_while() {
        let all = samples(
            &profiles::current(),
            AgentOs::Linux,
            &readings(),
            &BTreeSet::new(),
        );
        let mut mem = Remembered::default();
        let full = Watched {
            name: "Storage /srv",
            own: None,
            sample: all.get(2),
            port: None,
            script: false,
        };
        let judged = full.judge(0, &mut mem);
        assert_eq!(
            judged.map(|j| j.0),
            Some(Verdict::Service(ServiceState::Critical))
        );
        let gone = Watched { sample: None, ..full };
        assert!(gone.judge(60, &mut mem).is_none());
        assert!(gone.judge(120, &mut mem).is_none());
        assert_eq!(gone.judge(180, &mut mem).map(|j| j.0), Some(Verdict::Gone));
    }

    #[test]
    fn a_port_that_closed_is_critical() {
        let readings = |ports: &[&str]| -> Vec<Reading> {
            let open = |p: &&str| Reading::text("listening_port", *p, "open to the network, nginx");
            ports.iter().map(open).collect()
        };
        let all = samples(
            &profiles::current(),
            AgentOs::Linux,
            &readings(&["22/tcp", "443/tcp"]),
            &BTreeSet::new(),
        );
        let check = |sample| Watched {
            name: "Port 443/tcp",
            own: None,
            sample,
            port: Some("443/tcp".to_owned()),
            script: false,
        };
        assert_eq!(
            (all[1].name.as_str(), all[1].recommend),
            ("Port 443/tcp", Recommend::Offer)
        );
        let mut mem = Remembered::default();
        let ok = Verdict::Service(ServiceState::Ok);
        assert_eq!(
            check(all.get(1)).judge(0, &mut mem),
            Some((ok, "443/tcp: open to the network, nginx.".to_owned()))
        );
        assert_eq!(check(None).judge(60, &mut mem), None);
        assert_eq!(check(None).judge(120, &mut mem), None);
        assert_eq!(
            check(None).judge(180, &mut mem),
            Some((
                Verdict::Service(ServiceState::Critical),
                "443/tcp: nothing listens on it any more.".to_owned()
            ))
        );
    }

    #[test]
    fn a_server_that_started_again_says_so() {
        let (state, output) = restarted(300.0, 1_000_000);
        assert_eq!(
            (state, output.as_str()),
            (ServiceState::Warning, "It started again.")
        );
        let (state, output) = restarted(864_000.0, 1_000_000);
        assert_eq!((state, output.as_str()), (ServiceState::Ok, "Up for 10 days."));
    }
}
