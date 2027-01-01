//! The ingest pipeline (task D3): every check result goes through here.
//!
//! Probes, the scheduler (D4), push checks (D8) and later agents submit
//! [`CheckResult`]s to a bounded channel. One worker:
//!
//! 1. judges the state at once, in its own transaction: the host row and
//!    the check's status row are locked, the open problem is read from the
//!    problems table (the truth, #23), [`sentinel_state::step`] runs, and
//!    its events open, update or close the problem (one open problem per
//!    key, #24) and save the status (its own table, #33);
//! 2. keeps the latest value of every series in memory;
//! 3. buffers the measured values and writes them with `COPY` at most every
//!    second or every 5,000 rows.
//!
//! Results for paused or disabled hosts are dropped (#30), and so are host
//! check results of hosts without a host check. A full channel
//! refuses [`Ingest::submit`] (counted) or makes [`Ingest::submit_wait`]
//! wait: that is the back-pressure. Developer notes: `v2/docs/dev/ingest.md`.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use sentinel_state::machine::{Problem as EngineProblem, stale};
use sentinel_state::state::Kind as StateKind;
use sentinel_state::{Config, Event, HostState, Input, ServiceState, Severity, StateType, Status, step};
use sentinel_store::device_values::DEVICE;
use sentinel_store::metrics::{self, Kind, SeriesKey};
use sentinel_store::moved::{self, Away};
use sentinel_store::problems::{self, ProblemKey, StatusRow};
use sentinel_store::{Store, StoreError, hosts, redundancy, services, telling};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::json;
use sqlx::PgConnection;
use tokio::sync::{mpsc, oneshot};
use utoipa::ToSchema;

use crate::agents::silence;
use crate::devices;
use crate::media;
use crate::parents;
use crate::rules::{Check, Evaluator};
use crate::scheduler::ProbeKind;
use crate::virt;

/// What a check found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// A host check (service `""`).
    Host(HostState),
    /// A service check.
    Service(ServiceState),
    /// A WARNING of a service check that is only good to know: a problem of
    /// severity Information.
    Notice,
    /// What a service check looks at is not there any more: its problem
    /// closes, and the check waits.
    Gone,
    /// Nothing to judge: only what was measured of a device, for the service
    /// name [`sentinel_store::device_values::DEVICE`].
    Values,
}

/// One measured value of a result.
#[derive(Debug, Clone, PartialEq)]
pub struct Measured {
    /// Metric name (`rtt_avg`).
    pub metric: String,
    /// Which one (an interface); `""` when there is one.
    pub instance: String,
    /// Gauge, counter or text.
    pub kind: Kind,
    /// Unit.
    pub unit: String,
    /// A number, or ...
    pub value: Option<f64>,
    /// ... text.
    pub text: Option<String>,
}

/// A check result.
#[derive(Debug, Clone, PartialEq)]
pub struct CheckResult {
    /// The host.
    pub host_id: i64,
    /// The service; `""` for the host check.
    pub service: String,
    /// When it ran (seconds since the epoch).
    pub at: i64,
    /// What it found.
    pub verdict: Verdict,
    /// What it said.
    pub output: String,
    /// What it measured.
    pub values: Vec<Measured>,
    /// Reported in by itself (a push ping): a bad state is HARD at once,
    /// there is no re-check to confirm it.
    pub passive: bool,
}

/// The latest value of a series.
#[derive(Debug, Clone, PartialEq)]
pub struct Latest {
    /// When (seconds).
    pub at: i64,
    /// Number.
    pub value: Option<f64>,
    /// Text.
    pub text: Option<String>,
}

/// Pipeline counters, for System health (D10).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, ToSchema)]
pub struct IngestStats {
    /// Results waiting in the channel.
    pub queued: u64,
    /// Channel size.
    pub capacity: u64,
    /// Results accepted.
    pub accepted: u64,
    /// Results refused because the channel was full.
    pub refused: u64,
    /// Results judged.
    pub judged: u64,
    /// Values written.
    pub points_written: u64,
    /// Batches written.
    pub flushes: u64,
    /// Rows in the last batch.
    pub last_flush_rows: u64,
    /// How long the last batch took (ms).
    pub last_flush_ms: u64,
    /// Failures (judging or writing).
    pub errors: u64,
}

/// Pipeline sizes.
#[derive(Debug, Clone, Copy)]
pub struct IngestConfig {
    /// Results the channel holds.
    pub capacity: usize,
    /// Write a batch at this many values ...
    pub batch_rows: usize,
    /// ... or this long after the first one was buffered.
    pub batch_wait: Duration,
    /// Re-read rules and settings this often.
    pub settings_ttl: Duration,
}

impl Default for IngestConfig {
    fn default() -> Self {
        Self {
            capacity: 10_000,
            batch_rows: 5_000,
            batch_wait: Duration::from_secs(1),
            settings_ttl: Duration::from_secs(5),
        }
    }
}

/// The channel is full; try again later.
#[derive(Debug, thiserror::Error)]
#[error("The ingest queue is full.")]
pub struct Full;

enum Msg {
    Result(Box<CheckResult>),
    Together(Vec<CheckResult>),
    Flush(oneshot::Sender<()>),
}

#[derive(Default)]
struct Counters {
    accepted: AtomicU64,
    refused: AtomicU64,
    judged: AtomicU64,
    points: AtomicU64,
    flushes: AtomicU64,
    last_rows: AtomicU64,
    last_ms: AtomicU64,
    errors: AtomicU64,
}

struct Shared {
    latest: RwLock<HashMap<i64, Latest>>,
    counters: Counters,
    capacity: usize,
}

/// A handle to the pipeline; cheap to clone.
#[derive(Clone)]
pub struct Ingest {
    tx: mpsc::Sender<Msg>,
    shared: Arc<Shared>,
}

impl std::fmt::Debug for Ingest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Ingest").field("stats", &self.stats()).finish()
    }
}

impl Ingest {
    /// Starts the worker.
    pub fn start(store: Store, config: IngestConfig) -> Self {
        let (tx, rx) = mpsc::channel(config.capacity.max(1));
        let shared = Arc::new(Shared {
            latest: RwLock::new(HashMap::new()),
            counters: Counters::default(),
            capacity: config.capacity.max(1),
        });
        let worker = Worker {
            store,
            config,
            shared: shared.clone(),
            judge: Judge::default(),
            series: HashMap::new(),
            buffer: Vec::new(),
            first_buffered: None,
        };
        tokio::spawn(worker.run(rx));
        Self { tx, shared }
    }

    /// Hands a result over; refused when the channel is full.
    pub fn submit(&self, result: CheckResult) -> Result<(), Full> {
        match self.tx.try_send(Msg::Result(Box::new(result))) {
            Ok(()) => {
                self.shared.counters.accepted.fetch_add(1, Ordering::Relaxed);
                Ok(())
            }
            Err(_) => {
                self.shared.counters.refused.fetch_add(1, Ordering::Relaxed);
                Err(Full)
            }
        }
    }

    /// Hands a result over, waiting while the channel is full.
    pub async fn submit_wait(&self, result: CheckResult) -> Result<(), Full> {
        self.tx
            .send(Msg::Result(Box::new(result)))
            .await
            .map_err(|_| Full)?;
        self.shared.counters.accepted.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }

    /// Hands over what was found in one go, waiting while the channel is
    /// full. The results of one host that follow each other are judged in
    /// one transaction.
    pub async fn submit_all(&self, results: Vec<CheckResult>) -> Result<(), Full> {
        if results.is_empty() {
            return Ok(());
        }
        let n = results.len() as u64;
        self.tx.send(Msg::Together(results)).await.map_err(|_| Full)?;
        self.shared.counters.accepted.fetch_add(n, Ordering::Relaxed);
        Ok(())
    }

    /// Room for what an agent sent, before it is told that it was taken.
    /// Refused when the channel is full; the agent then keeps it.
    pub fn room(&self) -> Result<Room<'_>, Full> {
        match self.tx.try_reserve() {
            Ok(permit) => Ok(Room {
                permit,
                counters: &self.shared.counters,
            }),
            Err(_) => {
                self.shared.counters.refused.fetch_add(1, Ordering::Relaxed);
                Err(Full)
            }
        }
    }

    /// Waits until everything submitted so far is judged and written.
    pub async fn flush(&self) {
        let (done, wait) = oneshot::channel();
        if self.tx.send(Msg::Flush(done)).await.is_ok() {
            let _ = wait.await;
        }
    }

    /// The latest value of a series written through this pipeline.
    pub fn latest(&self, series_id: i64) -> Option<Latest> {
        self.shared
            .latest
            .read()
            .ok()
            .and_then(|l| l.get(&series_id).cloned())
    }

    /// The counters.
    pub fn stats(&self) -> IngestStats {
        let c = &self.shared.counters;
        let capacity = self.shared.capacity as u64;
        IngestStats {
            queued: capacity.saturating_sub(self.tx.capacity() as u64),
            capacity,
            accepted: c.accepted.load(Ordering::Relaxed),
            refused: c.refused.load(Ordering::Relaxed),
            judged: c.judged.load(Ordering::Relaxed),
            points_written: c.points.load(Ordering::Relaxed),
            flushes: c.flushes.load(Ordering::Relaxed),
            last_flush_rows: c.last_rows.load(Ordering::Relaxed),
            last_flush_ms: c.last_ms.load(Ordering::Relaxed),
            errors: c.errors.load(Ordering::Relaxed),
        }
    }
}

/// A place in the channel; given back when it is dropped.
pub struct Room<'a> {
    permit: mpsc::Permit<'a, Msg>,
    counters: &'a Counters,
}

impl Room<'_> {
    /// Hands results over, as [`Ingest::submit_all`] does. Cannot fail.
    pub fn fill(self, results: Vec<CheckResult>) {
        let n = results.len() as u64;
        self.permit.send(Msg::Together(results));
        self.counters.accepted.fetch_add(n, Ordering::Relaxed);
    }
}

/// Judges results; holds the rules evaluator for a few seconds at a time.
#[derive(Default)]
pub struct Judge {
    eval: Option<(Instant, Arc<Evaluator>)>,
    ttl: Option<Duration>,
}

/// How a redundancy group is ([`crate::redundancy`]).
#[derive(Debug)]
pub struct GroupResult<'a> {
    /// The group.
    pub group: i64,
    /// The host and name of its check.
    pub check: Option<(i64, &'a str)>,
    /// Now (seconds).
    pub at: i64,
    /// Its state; `None` when nobody knows, which judges nothing.
    pub state: Option<&'a str>,
    /// The state of its check.
    pub verdict: ServiceState,
    /// The severity of a problem now.
    pub severity: Option<Severity>,
    /// In words.
    pub output: String,
    /// Since when every device was asked (seconds).
    pub read_at: Option<i64>,
    /// The state of each member.
    pub members: &'a [(redundancy::Thing, &'a str)],
}

/// Which servers of one site run at another ([`crate::moved`]).
#[derive(Debug)]
pub struct MovedResult<'a> {
    /// The host of the check.
    pub host_id: i64,
    /// Its name.
    pub service: &'a str,
    /// The site they belong to.
    pub home: i64,
    /// The site they run at.
    pub site: i64,
    /// What that is called.
    pub site_name: &'a str,
    /// In words.
    pub output: String,
    /// Those that are away; none when all are back.
    pub members: &'a [Away],
    /// Now (seconds).
    pub at: i64,
}

/// Why a result was not judged.
#[derive(Debug, PartialEq, Eq)]
pub enum Skipped {
    /// No such host.
    NoHost,
    /// The host is paused or disabled (#30).
    NotEnabled,
    /// A host verdict for a host that has no host check (any more).
    NoHostCheck,
    /// A host verdict for a service, or the other way round.
    Mismatch,
}

/// The check whose timing one has: a device is asked for all of its checks
/// at once.
fn timed_as<'a>(service: &'a str, kind: &'a str) -> Check<'a> {
    if kind == devices::ASKED.kind {
        devices::ASKED
    } else if kind == media::ASKED.kind {
        media::ASKED
    } else if kind == virt::ASKED.kind {
        virt::ASKED
    } else {
        Check {
            name: service,
            kind,
            port_role: None,
        }
    }
}

/// What a host is, and why, when its own check says this: not every host that
/// does not answer is down.
async fn host_verdict(
    tx: &mut PgConnection,
    host: i64,
    state: HostState,
    output: String,
) -> Result<(HostState, String), StoreError> {
    if state != HostState::Down {
        return Ok((state, output));
    }
    if let Some(why) = virt::off(&mut *tx, host).await? {
        return Ok((HostState::Unreachable, why));
    }
    let output = silence::because(&mut *tx, host, output).await?;
    parents::judged(tx, host, state, output).await
}

impl Judge {
    async fn evaluator(&mut self, conn: &mut PgConnection) -> Result<Arc<Evaluator>, StoreError> {
        let ttl = self.ttl.unwrap_or(Duration::from_secs(5));
        match &self.eval {
            Some((at, e)) if at.elapsed() < ttl => Ok(e.clone()),
            _ => {
                let e = Arc::new(Evaluator::load(conn).await?);
                self.eval = Some((Instant::now(), e.clone()));
                Ok(e)
            }
        }
    }

    /// The engine settings for a host or one of its checks, from its
    /// inherited settings. `kind`: the check's, when it is known already.
    async fn config(
        &mut self,
        conn: &mut PgConnection,
        host_id: i64,
        service: &str,
        kind: Option<&str>,
    ) -> Result<Config, StoreError> {
        let eval = self.evaluator(conn).await?;
        let kind = match kind {
            // Only then the kind matters.
            None if !service.is_empty() && eval.by_check() => services::kind(conn, host_id, service).await?,
            kind => kind.map(str::to_owned),
        };
        let check = kind.as_deref().map(|kind| timed_as(service, kind));
        let int = |key: &str, default: u32| {
            eval.value_of(host_id, check, key)
                .and_then(|v| v.as_u64())
                .and_then(|v| u32::try_from(v).ok())
                .unwrap_or(default)
        };
        Ok(Config {
            max_attempts: u8::try_from(int("check.max_attempts", 3)).unwrap_or(3),
            check_interval: int("check.interval_seconds", 60),
            retry_interval: int("check.retry_interval_seconds", 60),
            ..Config::default()
        })
    }

    /// Judges one result in its own transaction. Returns the engine's
    /// events as text (for logs and tests), or why it was skipped.
    pub async fn result(
        &mut self,
        store: &Store,
        r: &CheckResult,
    ) -> Result<Result<Vec<String>, Skipped>, StoreError> {
        let one = self.results(store, std::slice::from_ref(r)).await?;
        Ok(one.into_iter().next().unwrap_or(Err(Skipped::NoHost)))
    }

    /// Judges results of one host in one transaction, in their order. Who
    /// is told is settled once, after all of them.
    pub async fn results(
        &mut self,
        store: &Store,
        results: &[CheckResult],
    ) -> Result<Vec<Result<Vec<String>, Skipped>>, StoreError> {
        self.results_as(store, results, None).await
    }

    /// [`Judge::results`], where a WARNING is a problem of this severity.
    pub async fn results_as(
        &mut self,
        store: &Store,
        results: &[CheckResult],
        warning: Option<Severity>,
    ) -> Result<Vec<Result<Vec<String>, Skipped>>, StoreError> {
        let Some(first) = results.first() else {
            return Ok(Vec::new());
        };
        let mut tx = store.pool().begin().await?;
        let all = |why: fn() -> Skipped| Ok(results.iter().map(|_| Err(why())).collect());
        let Some(host) = hosts::get(&mut tx, first.host_id, true).await? else {
            return all(|| Skipped::NoHost);
        };
        if host.state != "enabled" {
            return all(|| Skipped::NotEnabled);
        }
        let mut out = Vec::with_capacity(results.len());
        let mut judged = Vec::new();
        for r in results {
            let one = if r.host_id == first.host_id {
                self.one(&mut tx, &host, r, warning).await?
            } else {
                Err(Skipped::Mismatch)
            };
            if one.is_ok() && r.verdict != Verdict::Values {
                judged.push(r.service.as_str());
            }
            out.push(one);
        }
        telling::settle_checks(&mut tx, first.host_id, &judged, first.at).await?;
        tx.commit().await?;
        Ok(out)
    }

    async fn one(
        &mut self,
        tx: &mut PgConnection,
        host: &hosts::Host,
        r: &CheckResult,
        warning: Option<Severity>,
    ) -> Result<Result<Vec<String>, Skipped>, StoreError> {
        if r.verdict == Verdict::Values {
            return Ok(if r.service == DEVICE {
                Ok(Vec::new())
            } else {
                Err(Skipped::Mismatch)
            });
        }
        // A check that was still running when the host check was taken away.
        if r.service.is_empty() && host.check_mode == "none" {
            return Ok(Err(Skipped::NoHostCheck));
        }
        let mut cfg = self.config(&mut *tx, r.host_id, &r.service, None).await?;
        if r.passive {
            cfg.max_attempts = 1;
        }
        if let Some(s) = warning {
            cfg.severity.warning = s;
        }
        let verdict = match r.verdict {
            Verdict::Notice => {
                cfg.severity.warning = Severity::Information;
                Verdict::Service(ServiceState::Warning)
            }
            v => v,
        };
        let events = match (verdict, r.service.is_empty()) {
            (Verdict::Host(s), true) => {
                let (s, output) = host_verdict(&mut *tx, r.host_id, s, r.output.clone()).await?;
                judge(&mut *tx, &cfg, r.host_id, "", Input::new(ts(r.at), s, output)).await?
            }
            (Verdict::Service(s), false) => {
                judge(
                    &mut *tx,
                    &cfg,
                    r.host_id,
                    &r.service,
                    Input::new(ts(r.at), s, r.output.clone()),
                )
                .await?
            }
            (Verdict::Gone, false) => {
                let new = problems::gone(&mut *tx, r.host_id, &r.service, r.at, &r.output).await?;
                new.then(|| "gone".to_owned()).into_iter().collect()
            }
            _ => return Ok(Err(Skipped::Mismatch)),
        };
        Ok(Ok(events))
    }

    /// An inherited setting of a host that is a word.
    pub(crate) async fn word(
        &mut self,
        conn: &mut PgConnection,
        host: i64,
        key: &str,
    ) -> Result<Option<String>, StoreError> {
        let value = self.evaluator(conn).await?.value(host, key);
        Ok(value.and_then(|v| v.as_str().map(str::to_owned)))
    }

    /// Judges which servers run at another site, and keeps them with the
    /// problem. They were looked at twice already, so it opens at once.
    pub async fn moved(&mut self, store: &Store, r: &MovedResult<'_>) -> Result<(), StoreError> {
        let mut tx = store.pool().begin().await?;
        let key = ProblemKey {
            host_id: r.host_id,
            service: r.service,
            trigger: "",
        };
        let before = problems::open_for(&mut tx, &key).await?;
        if let Some(p) = &before {
            let away: Vec<i64> = r.members.iter().map(|m| m.host_id).collect();
            for (id, name, back) in moved::leave(&mut tx, p.id, &away, r.at).await? {
                if back {
                    let detail = json!({"host_id": id, "host": name});
                    problems::add_event(&mut tx, p.id, "moved_back", None, "", &detail).await?;
                }
            }
        }
        if services::enabled(&mut tx, r.host_id, r.service).await? {
            let mut cfg = self
                .config(&mut tx, r.host_id, r.service, Some(crate::moved::KIND))
                .await?;
            cfg.max_attempts = 1;
            cfg.severity.critical = Severity::High;
            let state = if r.members.is_empty() {
                ServiceState::Ok
            } else {
                ServiceState::Critical
            };
            let input = Input::new(ts(r.at), state, r.output.clone());
            judge(&mut tx, &cfg, r.host_id, r.service, input).await?;
        }
        if let Some(p) = problems::open_for(&mut tx, &key).await? {
            if !r.members.is_empty() && p.output != r.output {
                problems::update(&mut tx, &key, &p.severity, &r.output, r.at, p.announced, p.held).await?;
            }
            let new = moved::begin(&mut tx, p.id, r.home, r.site).await?;
            for a in r.members {
                // Those of the first look are what the problem is about.
                if moved::join(&mut tx, p.id, a).await? && !new {
                    let detail = json!({"host_id": a.host_id, "host": a.name, "site": r.site_name});
                    problems::add_event(&mut tx, p.id, "moved", None, "", &detail).await?;
                }
            }
        }
        telling::settle(&mut tx, Some(r.host_id), r.at).await?;
        tx.commit().await?;
        Ok(())
    }

    /// Judges a redundancy group, and keeps its state with it.
    pub async fn group(&mut self, store: &Store, r: &GroupResult<'_>) -> Result<(), StoreError> {
        let mut tx = store.pool().begin().await?;
        let mut pending = false;
        if let Some((host_id, service)) = r.check {
            let on = hosts::get(&mut tx, host_id, true)
                .await?
                .is_some_and(|h| h.state == "enabled")
                && services::enabled(&mut tx, host_id, service).await?;
            if on && r.state.is_some() {
                let mut cfg = self.config(&mut tx, host_id, service, Some("group")).await?;
                if let Some(s) = r.severity {
                    cfg.severity.warning = s;
                    cfg.severity.critical = s;
                }
                let input = Input::new(ts(r.at), r.verdict, r.output.clone());
                judge(&mut tx, &cfg, host_id, service, input).await?;
                // The same state can have another reason: the other one is
                // down now.
                let key = ProblemKey {
                    host_id,
                    service,
                    trigger: "",
                };
                if let Some(p) = problems::open_for(&mut tx, &key)
                    .await?
                    .filter(|p| r.verdict != ServiceState::Ok && p.output != r.output)
                {
                    problems::update(&mut tx, &key, &p.severity, &r.output, r.at, p.announced, p.held)
                        .await?;
                }
            }
            pending = on && redundancy::is_soft(&mut tx, host_id, service).await?;
        }
        let found = redundancy::Found {
            state: r.state,
            pending,
            read_at: r.read_at,
            at: r.at,
        };
        redundancy::save_state(&mut tx, r.group, &found, r.members).await?;
        if let Some((host_id, _)) = r.check {
            telling::settle(&mut tx, Some(host_id), r.at).await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// Feeds stale verdicts for checks that have gone quiet: UNKNOWN for
    /// services, DOWN for an agent heartbeat host check, CRITICAL for a
    /// push check whose ping is late. Other host checks are run by the
    /// scheduler, whose own lag is watched instead (D10).
    ///
    /// The quiet time already is the confirmation (3 intervals, or a push
    /// check's period plus grace), so these verdicts are HARD at once. A
    /// kind with a longer floor (domain expiry: 12 h) is judged by that
    /// interval, as the scheduler runs it. Returns how many checks were
    /// judged stale.
    pub async fn sweep_stale(&mut self, store: &Store, now: i64) -> Result<usize, StoreError> {
        let mut conn = store.pool().acquire().await?;
        // The shortest time after which any check here can count as quiet.
        let eval = self.evaluator(&mut conn).await?;
        let limit =
            |interval: u32| i64::from(interval) * i64::from(Config::default().stale_after_intervals.max(1));
        let shortest = eval
            .shortest_interval()
            .and_then(|n| u32::try_from(n).ok())
            .unwrap_or(1);
        // Agents have a time of their own.
        let longest = limit(shortest).min(silence::AT_LEAST);
        let mut rows = services::quiet(&mut conn, now - longest).await?;
        if rows.is_empty() {
            return Ok(0);
        }
        let enabled: HashMap<(i64, String), services::SweepService> = services::sweep(&mut conn)
            .await?
            .into_iter()
            .map(|w| ((w.host_id, w.name.clone()), w))
            .collect();
        drop(conn);
        let is_reports = |q: &services::Quiet| {
            q.service.is_empty()
                || enabled
                    .get(&(q.host_id, q.service.clone()))
                    .is_some_and(|s| silence::is(&s.kind, &s.params))
        };
        // The agent itself first: it is what causes the others.
        rows.sort_by_key(|q| (q.host_id, !is_reports(q)));
        let gone: HashSet<i64> = rows
            .iter()
            .filter(|q| is_reports(q) && now - q.last_check >= silence::after(&eval, q.host_id))
            .map(|q| q.host_id)
            .collect();
        let mut n = 0;
        for q in rows {
            let reports = is_reports(&q);
            let (host_id, service) = (q.host_id, q.service);
            // Most have a longer interval than the shortest one: no need to
            // look closer.
            // What it finds is as old as its last report.
            let agent = service.is_empty() || q.kind.as_deref() == Some("agent");
            let silent = now - q.last_check;
            let after = silence::after(&eval, host_id);
            if agent {
                // What it finds was measured before the report came, and would be
                // quiet a little earlier: a problem of its own for each check.
                // Only what a reporting agent does not find any more counts alone.
                let known = reports || gone.contains(&host_id);
                if silent < if known { after } else { 2 * after } {
                    continue;
                }
            } else if q.kind.as_deref() != Some("push") {
                let check = q.kind.as_deref().map(|kind| timed_as(&service, kind));
                let every = eval
                    .value_of(host_id, check, "check.interval_seconds")
                    .and_then(|v| v.as_u64())
                    .and_then(|n| u32::try_from(n).ok())
                    .unwrap_or(1);
                if now - q.last_check < limit(every) {
                    continue;
                }
            }
            let svc = if service.is_empty() {
                None
            } else {
                // Gone, paused or disabled: nothing to watch.
                let Some(svc) = enabled.get(&(host_id, service.clone())) else {
                    continue;
                };
                Some(svc)
            };
            let mut tx = store.pool().begin().await?;
            let Some(host) = hosts::get(&mut tx, host_id, true).await? else {
                continue;
            };
            if host.state != "enabled" {
                continue;
            }
            let mut cfg = Config {
                max_attempts: 1,
                ..self
                    .config(&mut tx, host_id, &service, svc.map(|s| s.kind.as_str()))
                    .await?
            };
            let Some(stored) = problems::status(&mut tx, host_id, &service).await? else {
                continue;
            };
            let mut said = None;
            if agent {
                cfg.check_interval =
                    u32::try_from(after).unwrap_or(u32::MAX) / cfg.stale_after_intervals.max(1);
                said = Some(if reports {
                    silence::why(&mut tx, host_id, silent).await?
                } else {
                    "Not known: the agent does not report.".to_owned()
                });
            }
            let judged = match svc {
                None => {
                    if host.check_mode != "agent" {
                        continue;
                    }
                    let status: Status<HostState> = serde_json::from_value(stored).unwrap_or_default();
                    match stale(&cfg, &status, ts(now), HostState::Down) {
                        Some(mut input) => {
                            input.output = said.unwrap_or(input.output);
                            (input.state, input.output) = match virt::off(&mut tx, host_id).await? {
                                Some(why) => (HostState::Unreachable, why),
                                None => parents::judged(&mut tx, host_id, input.state, input.output).await?,
                            };
                            judge(&mut tx, &cfg, host_id, "", input).await?;
                            true
                        }
                        None => false,
                    }
                }
                Some(svc) => {
                    let status: Status<ServiceState> = serde_json::from_value(stored).unwrap_or_default();
                    let verdict = if svc.kind == "push" {
                        push_late(svc, &status, now)
                    } else if let Some(said) = said {
                        let state = if reports {
                            ServiceState::Critical
                        } else {
                            ServiceState::Unknown
                        };
                        stale(&cfg, &status, ts(now), state).map(|input| Input {
                            output: said,
                            ..input
                        })
                    } else {
                        stale(&floored(cfg, &svc.kind), &status, ts(now), ServiceState::Unknown)
                    };
                    match verdict {
                        Some(input) => {
                            judge(&mut tx, &cfg, host_id, &service, input).await?;
                            true
                        }
                        None => false,
                    }
                }
            };
            if judged {
                telling::settle_checks(&mut tx, host_id, &[&service], now).await?;
            }
            tx.commit().await?;
            n += usize::from(judged);
        }
        Ok(n)
    }
}

/// The settings with the times of the kind, as the scheduler uses them
/// (`ProbeKind::timing`).
fn floored(cfg: Config, kind: &str) -> Config {
    let (interval, retry) = (cfg.check_interval, cfg.retry_interval);
    let (check_interval, retry_interval) = if kind == "self" {
        // Sentinel's own parts are judged with every sample.
        let every = u32::try_from(crate::health::SAMPLE_EVERY.as_secs()).unwrap_or(60);
        (interval.max(every), retry.max(every))
    } else {
        ProbeKind::parse(kind).map_or((interval, retry), |k| k.timing(interval, retry))
    };
    Config {
        check_interval,
        retry_interval,
        ..cfg
    }
}

/// A push service whose ping is later than its period plus grace: a
/// CRITICAL verdict, valid only while no ping arrives first. After one,
/// the next comes a whole period plus grace later.
fn push_late(
    w: &services::SweepService,
    status: &Status<ServiceState>,
    now: i64,
) -> Option<Input<ServiceState>> {
    let p = crate::push::PushParams::parse(&w.params).ok()?;
    let pinged = w.push_last_at?;
    let last = status.last_check.map_or(pinged, |t| t.0.max(pinged));
    if now - last < p.deadline() {
        return None;
    }
    let mut input = Input::new(
        ts(now),
        ServiceState::Critical,
        crate::push::late_output(now - pinged, &p),
    );
    input.based_on = Some(status.last_check);
    Some(input)
}

fn ts(at: i64) -> sentinel_state::Timestamp {
    sentinel_state::Timestamp(at)
}

fn word<T: Serialize>(v: &T) -> String {
    match serde_json::to_value(v) {
        Ok(serde_json::Value::String(s)) => s,
        _ => String::new(),
    }
}

pub(crate) fn parse_severity(s: &str) -> Severity {
    serde_json::from_value(serde_json::Value::String(s.to_owned())).unwrap_or(Severity::High)
}

/// One step of the engine against the stored status and the problems
/// table, inside the caller's transaction.
async fn judge<S>(
    tx: &mut PgConnection,
    cfg: &Config,
    host_id: i64,
    service: &str,
    mut input: Input<S>,
) -> Result<Vec<String>, StoreError>
where
    S: StateKind + Serialize + DeserializeOwned,
{
    let key = ProblemKey {
        host_id,
        service,
        trigger: "",
    };
    let mut status: Status<S> = problems::status(tx, host_id, service)
        .await?
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default();
    // Open problems are the truth.
    status.problem = problems::open_for(tx, &key).await?.map(|p| EngineProblem {
        severity: parse_severity(&p.severity),
        opened_at: ts(p.opened_at),
        announced: p.announced,
        held: p.held,
    });
    let at = input.at.0;
    // Problems open quietly; the caller has telling::settle decide who hears
    // of them.
    input.suppressed = true;
    let outcome = step(cfg, &status, input);
    let after = outcome.status.problem;
    let mut told = Vec::with_capacity(outcome.events.len());
    for e in &outcome.events {
        match e {
            Event::ProblemOpened { severity, output, .. } => {
                let p = after.unwrap_or(EngineProblem {
                    severity: *severity,
                    opened_at: ts(at),
                    announced: false,
                    held: false,
                });
                problems::open(tx, &key, &word(severity), output, at, p.announced, p.held).await?;
            }
            Event::ProblemUpdated { severity, output, .. } => {
                if let Some(p) = after {
                    problems::update(tx, &key, &word(severity), output, at, p.announced, p.held).await?;
                    problems::state_changed(tx, &key).await?;
                }
            }
            Event::Notify { severity, output } => {
                problems::update(tx, &key, &word(severity), output, at, true, false).await?;
            }
            Event::ProblemClosed { output, .. } => {
                problems::close(tx, &key, at, output).await?;
            }
            _ => {}
        }
        told.push(event_text(e));
    }
    let s = &outcome.status;
    let state_type = if s.state_type == StateType::Soft {
        "soft"
    } else {
        "hard"
    };
    let json =
        serde_json::to_value(s).map_err(|e| StoreError::Query(sqlx::Error::Protocol(e.to_string())))?;
    problems::save_status(
        tx,
        host_id,
        service,
        &StatusRow {
            state: &word(&s.state),
            state_type,
            output: &s.output,
            last_check: s.last_check.map(|t| t.0),
            status: &json,
        },
    )
    .await?;
    Ok(told)
}

fn event_text<S: Serialize>(e: &Event<S>) -> String {
    match serde_json::to_value(e) {
        Ok(v) => v
            .get("event")
            .and_then(|x| x.as_str())
            .unwrap_or_default()
            .to_owned(),
        Err(_) => String::new(),
    }
}

struct Worker {
    store: Store,
    config: IngestConfig,
    shared: Arc<Shared>,
    judge: Judge,
    series: HashMap<(i64, String, String, String), i64>,
    buffer: Vec<metrics::Point>,
    first_buffered: Option<Instant>,
}

impl Worker {
    async fn run(mut self, mut rx: mpsc::Receiver<Msg>) {
        self.judge.ttl = Some(self.config.settings_ttl);
        loop {
            let wait = match self.first_buffered {
                Some(t) => self.config.batch_wait.saturating_sub(t.elapsed()),
                None => Duration::from_secs(3600),
            };
            match tokio::time::timeout(wait, rx.recv()).await {
                Ok(Some(Msg::Result(r))) => {
                    self.take(std::slice::from_ref(&*r)).await;
                    if self.buffer.len() >= self.config.batch_rows {
                        self.write().await;
                    }
                }
                Ok(Some(Msg::Together(all))) => {
                    // Mostly one host; an agent of another kind of system
                    // may report on many.
                    for of_host in all.chunk_by(|a, b| a.host_id == b.host_id) {
                        self.take(of_host).await;
                        if self.buffer.len() >= self.config.batch_rows {
                            self.write().await;
                        }
                    }
                }
                Ok(Some(Msg::Flush(done))) => {
                    self.write().await;
                    let _ = done.send(());
                }
                Ok(None) => {
                    self.write().await;
                    return;
                }
                Err(_) => self.write().await,
            }
        }
    }

    fn error(&self, what: &str, e: &dyn std::fmt::Display) {
        self.shared.counters.errors.fetch_add(1, Ordering::Relaxed);
        tracing::warn!(error = %e, "{what}");
    }

    async fn take(&mut self, results: &[CheckResult]) {
        let judged = match self.judge.results(&self.store, results).await {
            Ok(j) => j,
            Err(e) => {
                self.error("judging check results failed", &e);
                // What was measured is still true.
                for r in results {
                    self.keep(r).await;
                }
                return;
            }
        };
        for (r, judged) in results.iter().zip(judged) {
            match judged {
                Ok(_) => {
                    if r.verdict != Verdict::Values {
                        self.shared.counters.judged.fetch_add(1, Ordering::Relaxed);
                    }
                    self.keep(r).await;
                }
                Err(Skipped::NotEnabled) => {}
                Err(why) => tracing::debug!(host_id = r.host_id, ?why, "check result skipped"),
            }
        }
    }

    /// The series of a result's values, in their order.
    async fn series_ids(&mut self, r: &CheckResult) -> Vec<Option<i64>> {
        let key = |m: &Measured| (r.host_id, r.service.clone(), m.metric.clone(), m.instance.clone());
        let missing: Vec<&Measured> = r
            .values
            .iter()
            .filter(|m| !self.series.contains_key(&key(m)))
            .collect();
        if !missing.is_empty() {
            let keys: Vec<SeriesKey<'_>> = missing
                .iter()
                .map(|m| SeriesKey {
                    host_id: r.host_id,
                    service: &r.service,
                    metric: &m.metric,
                    instance: &m.instance,
                    kind: m.kind,
                    unit: &m.unit,
                })
                .collect();
            let found = async {
                let mut conn = self.store.pool().acquire().await?;
                metrics::series_many(&mut conn, r.host_id, &r.service, &keys).await
            }
            .await;
            match found {
                Ok(ids) => {
                    for (m, id) in missing.iter().zip(ids) {
                        if let Some(id) = id {
                            self.series.insert(key(m), id);
                        }
                    }
                }
                Err(e) => self.error("creating series failed", &e),
            }
        }
        r.values
            .iter()
            .map(|m| self.series.get(&key(m)).copied())
            .collect()
    }

    /// Buffers what a result measured.
    async fn keep(&mut self, r: &CheckResult) {
        let ids = self.series_ids(r).await;
        for (m, id) in r.values.iter().zip(ids) {
            let Some(id) = id else { continue };
            if let Ok(mut latest) = self.shared.latest.write()
                // What an agent sends late is not how it is now.
                && latest.get(&id).is_none_or(|l| l.at <= r.at)
            {
                latest.insert(
                    id,
                    Latest {
                        at: r.at,
                        value: m.value,
                        text: m.text.clone(),
                    },
                );
            }
            self.buffer.push(metrics::Point {
                series_id: id,
                at: r.at,
                value: m.value,
                text: m.text.clone(),
            });
            self.first_buffered.get_or_insert_with(Instant::now);
        }
    }

    async fn write(&mut self) {
        self.first_buffered = None;
        if self.buffer.is_empty() {
            return;
        }
        let points = std::mem::take(&mut self.buffer);
        let started = Instant::now();
        match copy(&self.store, &points).await {
            Ok(()) => {
                let c = &self.shared.counters;
                let rows = points.len() as u64;
                c.points.fetch_add(rows, Ordering::Relaxed);
                c.flushes.fetch_add(1, Ordering::Relaxed);
                c.last_rows.store(rows, Ordering::Relaxed);
                c.last_ms.store(
                    u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
                    Ordering::Relaxed,
                );
            }
            Err(e) => {
                // A series deleted with its host makes no row fail (no
                // foreign key); anything else is logged and the batch is
                // dropped rather than retried forever.
                self.error("writing measured values failed", &e);
                self.series.clear();
            }
        }
    }
}

/// Writes points with `COPY ... FROM STDIN (FORMAT csv)`.
async fn copy(store: &Store, points: &[metrics::Point]) -> Result<(), StoreError> {
    let mut csv = String::with_capacity(points.len() * 48);
    for p in points {
        let _ = write!(csv, "{},{},", p.series_id, utc(p.at));
        if let Some(v) = p.value.filter(|v| v.is_finite()) {
            let _ = write!(csv, "{v}");
        }
        csv.push(',');
        if let Some(t) = &p.text {
            csv.push('"');
            csv.push_str(&t.replace('"', "\"\""));
            csv.push('"');
        }
        csv.push('\n');
    }
    let mut conn = store.pool().acquire().await?;
    let mut copy = conn
        .copy_in_raw("COPY metrics (series_id, at, value, text) FROM STDIN WITH (FORMAT csv)")
        .await?;
    if let Err(e) = copy.send(csv.into_bytes()).await {
        let _ = copy.abort("send failed").await;
        return Err(e.into());
    }
    copy.finish().await?;
    Ok(())
}

/// `2026-12-23T03:00:00Z` from Unix seconds.
pub fn rfc3339(at: i64) -> String {
    let u = utc(at);
    match (u.get(..10), u.get(11..19)) {
        (Some(d), Some(t)) => format!("{d}T{t}Z"),
        _ => u,
    }
}

/// `YYYY-MM-DD HH:MM:SS+00` for seconds since the epoch (UTC).
pub fn utc(at: i64) -> String {
    let days = at.div_euclid(86_400);
    let secs = at.rem_euclid(86_400);
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02}+00",
        secs / 3600,
        secs % 3600 / 60,
        secs % 60
    )
}

/// Runs the stale sweep every minute. Not while results wait to be judged
/// in numbers: then Sentinel is late, not the checks, and thousands of "no
/// data" problems would make it later still. That has a warning of its own
/// (`docs/dev/self-monitoring.md`).
pub fn spawn_stale_sweep(store: Store, ingest: Ingest) {
    tokio::spawn(async move {
        let mut judge = Judge::default();
        let mut every = tokio::time::interval(Duration::from_secs(60));
        // Not in the first two minutes: after a restart every check looks
        // quiet until it has had a chance to run, and the scheduler takes
        // the first minute to run the overdue ones.
        every.tick().await;
        every.tick().await;
        loop {
            every.tick().await;
            let s = ingest.stats();
            if s.queued * 2 >= s.capacity {
                tracing::warn!(
                    queued = s.queued,
                    "results wait to be judged; not looking for quiet checks"
                );
                continue;
            }
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
                .unwrap_or_default();
            match judge.sweep_stale(&store, now).await {
                Ok(0) => {}
                Ok(n) => tracing::info!(checks = n, "checks gone quiet"),
                Err(e) => tracing::warn!(error = %e, "stale sweep failed"),
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utc_dates() {
        assert_eq!(utc(0), "1970-01-01 00:00:00+00");
        assert_eq!(utc(951_782_400), "2000-02-29 00:00:00+00");
        assert_eq!(utc(1_797_638_399), "2026-12-18 23:59:59+00");
        assert_eq!(utc(-1), "1969-12-31 23:59:59+00");
        assert_eq!(rfc3339(951_782_400), "2000-02-29T00:00:00Z");
    }

    #[test]
    fn words() {
        assert_eq!(word(&ServiceState::Critical), "CRITICAL");
        assert_eq!(word(&HostState::Down), "DOWN");
        assert_eq!(word(&Severity::High), "high");
        assert_eq!(parse_severity("disaster"), Severity::Disaster);
    }
}
