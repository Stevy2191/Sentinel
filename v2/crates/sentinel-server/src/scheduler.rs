//! The check scheduler (task D4; #25): runs every enabled host check and
//! service on its own interval, spread over the interval so they do not all
//! start at once, with a concurrency limit per protocol, and hands results
//! to the ingest pipeline.
//!
//! - **No pile-ups.** The next run is due one interval after the previous
//!   *due time*, not after the check finished, so slow checks do not drift.
//!   A check still running when it is due again is skipped (counted), and
//!   ticks missed while the server was busy are skipped, not caught up.
//! - **Retries.** After a failure the check runs again after the retry
//!   interval until it reaches `check.max_attempts` (then the normal
//!   interval), matching the state engine's soft states.
//! - **Live config.** What to check and every inherited `check.*` setting is
//!   reloaded every 5 seconds (or at once with [`Scheduler::reload`]).
//! - **Check now** puts a host's checks at the front of the queue.
//! - **Poll lag** (start time minus due time, waits for a free slot
//!   included) is kept for System health (D10).
//!
//! Probes (ICMP, TCP, HTTP, ...) arrive in D5 to D7 and register with
//! [`Probes`]; checks of a kind with no probe yet are skipped and counted.
//! Developer notes: `v2/docs/dev/scheduler.md`.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, VecDeque};
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use sentinel_state::{HostState, ServiceState};
use sentinel_store::services::{self, HostCheck, ServiceCheck};
use sentinel_store::{Store, StoreError};
use serde::Serialize;
use serde_json::Value;
use tokio::sync::{Semaphore, mpsc, oneshot};
use tokio::time::Instant;
use utoipa::ToSchema;

use crate::ingest::{CheckResult, Ingest, Measured, Verdict};
use crate::rules::Evaluator;
use crate::settings::{SettingDef, Settings};

/// Which check: a host's own check or a service.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum CheckId {
    /// The host check of this host.
    Host(i64),
    /// This service.
    Service(i64),
}

/// What runs a check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProbeKind {
    /// Ping.
    Icmp,
    /// TCP connect.
    Tcp,
    /// HTTP(S).
    Http,
    /// TLS certificate.
    Tls,
    /// DNS lookup.
    Dns,
    /// Domain expiry.
    Domain,
}

impl ProbeKind {
    /// From the `services.kind` / `hosts.check_mode` word; `None` for kinds
    /// that are never polled (`push`, `agent`, `none`).
    pub fn parse(word: &str) -> Option<Self> {
        Some(match word {
            "icmp" => Self::Icmp,
            "tcp" => Self::Tcp,
            "http" => Self::Http,
            "tls" => Self::Tls,
            "dns" => Self::Dns,
            "domain" => Self::Domain,
            _ => return None,
        })
    }

    /// The word.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Icmp => "icmp",
            Self::Tcp => "tcp",
            Self::Http => "http",
            Self::Tls => "tls",
            Self::Dns => "dns",
            Self::Domain => "domain",
        }
    }

    /// The concurrency pool it counts against.
    pub fn pool(self) -> Pool {
        match self {
            Self::Icmp => Pool::Icmp,
            Self::Tcp => Pool::Tcp,
            Self::Http | Self::Tls => Pool::Http,
            Self::Dns | Self::Domain => Pool::Dns,
        }
    }

    /// The shortest interval and retry interval (seconds) the kind may run
    /// at, whatever the settings say. Domain expiry is asked of public
    /// registries that rate-limit, and the date changes rarely: at most
    /// every 12 hours, retries at most hourly.
    pub fn min_timing(self) -> (u32, u32) {
        match self {
            Self::Domain => (43_200, 3_600),
            _ => (1, 1),
        }
    }
}

/// A concurrency limit shared by some probe kinds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Pool {
    /// Ping.
    Icmp,
    /// TCP.
    Tcp,
    /// HTTP and TLS.
    Http,
    /// DNS and domain expiry.
    Dns,
}

impl Pool {
    /// Every pool.
    pub const ALL: [Pool; 4] = [Pool::Icmp, Pool::Tcp, Pool::Http, Pool::Dns];

    /// The setting with its limit.
    pub fn setting(self) -> &'static str {
        match self {
            Self::Icmp => "scheduler.concurrency_icmp",
            Self::Tcp => "scheduler.concurrency_tcp",
            Self::Http => "scheduler.concurrency_http",
            Self::Dns => "scheduler.concurrency_dns",
        }
    }

    fn index(self) -> usize {
        match self {
            Self::Icmp => 0,
            Self::Tcp => 1,
            Self::Http => 2,
            Self::Dns => 3,
        }
    }
}

/// Everything a probe needs to run one check.
#[derive(Debug, Clone, PartialEq)]
pub struct CheckSpec {
    /// Which check.
    pub id: CheckId,
    /// The host.
    pub host_id: i64,
    /// Service name; `""` for the host check.
    pub service: String,
    /// The probe.
    pub kind: ProbeKind,
    /// Address or DNS name to reach, if the host has one.
    pub target: Option<String>,
    /// Probe settings (the host check's TCP port is `{"port": n}`).
    pub params: Value,
    /// Sealed secrets (field -> base64, context `service:<id>:<field>`);
    /// `{}` for host checks. The probe opens what it needs.
    pub secrets: Value,
    /// Seconds between checks.
    pub interval: u32,
    /// Seconds between retries after a failure.
    pub retry_interval: u32,
    /// Failures before the state is hard.
    pub max_attempts: u8,
}

/// What a probe found. Host checks map OK and WARNING to UP, anything else
/// to DOWN.
#[derive(Debug, Clone, PartialEq)]
pub struct ProbeOutput {
    /// The verdict.
    pub state: ServiceState,
    /// What it says (one line first, details after).
    pub output: String,
    /// What it measured.
    pub values: Vec<Measured>,
}

impl ProbeOutput {
    /// A verdict with no values.
    pub fn new(state: ServiceState, output: impl Into<String>) -> Self {
        Self {
            state,
            output: output.into(),
            values: Vec::new(),
        }
    }
}

/// A boxed probe future.
pub type ProbeFuture = Pin<Box<dyn Future<Output = ProbeOutput> + Send>>;

/// Runs checks of one kind. `timeout` is how long the scheduler waits;
/// probes should give up a little earlier and say why.
pub trait Probe: Send + Sync {
    /// Runs one check.
    fn run(&self, spec: &CheckSpec, timeout: Duration) -> ProbeFuture;
}

/// The probes this server has.
#[derive(Clone, Default)]
pub struct Probes {
    map: HashMap<ProbeKind, Arc<dyn Probe>>,
}

impl std::fmt::Debug for Probes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut kinds: Vec<&str> = self.map.keys().map(|k| k.as_str()).collect();
        kinds.sort_unstable();
        f.debug_struct("Probes").field("kinds", &kinds).finish()
    }
}

impl Probes {
    /// Adds (or replaces) the probe for a kind.
    pub fn register(&mut self, kind: ProbeKind, probe: Arc<dyn Probe>) -> &mut Self {
        self.map.insert(kind, probe);
        self
    }

    fn get(&self, kind: ProbeKind) -> Option<Arc<dyn Probe>> {
        self.map.get(&kind).cloned()
    }
}

/// Longest the scheduler waits for one check.
pub const MAX_TIMEOUT: Duration = Duration::from_secs(60);

/// How long a check may run: its interval, at most [`MAX_TIMEOUT`].
pub fn timeout_for(interval: u32) -> Duration {
    Duration::from_secs(u64::from(interval.max(1))).min(MAX_TIMEOUT)
}

// ---------------------------------------------------------------------------
// The plan: pure timing, in milliseconds since the scheduler started.

#[derive(Debug, Clone)]
struct Entry {
    spec: CheckSpec,
    due: u64,
    last_start: Option<u64>,
    running: bool,
    failures: u8,
}

/// What [`Plan::due`] hands out: a check to start and when it was due.
#[derive(Debug, Clone, PartialEq)]
pub struct Start {
    /// The check.
    pub spec: CheckSpec,
    /// When it was due (ms).
    pub due: u64,
}

/// Counters kept by the plan.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PlanCounts {
    /// Due while the previous run was still going: skipped (#25).
    pub overlaps: u64,
    /// Ticks missed while the server was behind: skipped, not caught up.
    pub missed: u64,
}

/// When each check runs next. Pure, so the timing rules are unit-tested
/// without a clock: times are milliseconds since the scheduler started.
#[derive(Debug, Default)]
pub struct Plan {
    entries: HashMap<CheckId, Entry>,
    heap: BinaryHeap<Reverse<(u64, CheckId)>>,
    counts: PlanCounts,
}

/// A stable offset in `0..interval_ms` for a check, so checks with the same
/// interval are spread over it, the same way after every restart.
pub fn jitter(id: CheckId, interval_ms: u64) -> u64 {
    let raw = match id {
        CheckId::Host(n) => n.unsigned_abs().wrapping_mul(2),
        CheckId::Service(n) => n.unsigned_abs().wrapping_mul(2) | 1,
    };
    // splitmix64
    let mut z = raw.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^= z >> 31;
    z % interval_ms.max(1)
}

fn ms(seconds: u32) -> u64 {
    u64::from(seconds.max(1)) * 1000
}

impl Plan {
    /// How many checks are planned.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Nothing planned.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// How many are running.
    pub fn running(&self) -> usize {
        self.entries.values().filter(|e| e.running).count()
    }

    /// The counters.
    pub fn counts(&self) -> PlanCounts {
        self.counts
    }

    /// When a check is due next (ms), if planned.
    pub fn due_at(&self, id: CheckId) -> Option<u64> {
        self.entries.get(&id).map(|e| e.due)
    }

    fn push(&mut self, id: CheckId, due: u64) {
        self.heap.push(Reverse((due, id)));
    }

    /// Makes the plan match `specs`: new checks start at their spread
    /// offset, removed ones are dropped, and a changed interval applies
    /// from the last start (so a shorter interval takes effect at once).
    pub fn sync(&mut self, specs: Vec<CheckSpec>, now: u64) {
        let mut keep: HashMap<CheckId, ()> = HashMap::with_capacity(specs.len());
        for spec in specs {
            let id = spec.id;
            keep.insert(id, ());
            match self.entries.get_mut(&id) {
                Some(e) => {
                    let changed = e.spec.interval != spec.interval;
                    e.spec = spec;
                    if changed {
                        let from = e.last_start.unwrap_or(now);
                        let due = e.due.min(from + ms(e.spec.interval)).max(now);
                        if due != e.due {
                            e.due = due;
                            self.heap.push(Reverse((due, id)));
                        }
                    }
                }
                None => {
                    let due = now + jitter(id, ms(spec.interval));
                    self.entries.insert(
                        id,
                        Entry {
                            spec,
                            due,
                            last_start: None,
                            running: false,
                            failures: 0,
                        },
                    );
                    self.push(id, due);
                }
            }
        }
        self.entries.retain(|id, _| keep.contains_key(id));
        // Drop heap entries of removed checks now and then.
        if self.heap.len() > self.entries.len() * 2 + 64 {
            let live: Vec<_> = self.entries.iter().map(|(id, e)| Reverse((e.due, *id))).collect();
            self.heap = live.into();
        }
    }

    /// When the earliest check is due (ms).
    pub fn next_due(&mut self) -> Option<u64> {
        while let Some(Reverse((due, id))) = self.heap.peek().copied() {
            if self.entries.get(&id).is_some_and(|e| e.due == due) {
                return Some(due);
            }
            self.heap.pop();
        }
        None
    }

    /// The checks due at `now`, marked running. Each one's next run is
    /// planned from its due time; a check still running is skipped.
    pub fn due(&mut self, now: u64) -> Vec<Start> {
        let mut out = Vec::new();
        while let Some(Reverse((due, id))) = self.heap.peek().copied() {
            if due > now {
                break;
            }
            self.heap.pop();
            let Some(e) = self.entries.get_mut(&id) else {
                continue;
            };
            if e.due != due {
                continue;
            }
            let interval = ms(e.spec.interval);
            // The next slot strictly after now, on this check's grid.
            let behind = (now - due) / interval;
            self.counts.missed += behind;
            let next = due + (behind + 1) * interval;
            e.due = next;
            self.heap.push(Reverse((next, id)));
            if e.running {
                self.counts.overlaps += 1;
                continue;
            }
            e.running = true;
            e.last_start = Some(now);
            out.push(Start {
                spec: e.spec.clone(),
                due,
            });
        }
        out
    }

    /// A run ended. After a failure, retry sooner until max attempts.
    pub fn finished(&mut self, id: CheckId, ok: bool, now: u64) {
        let Some(e) = self.entries.get_mut(&id) else {
            return;
        };
        e.running = false;
        if ok {
            e.failures = 0;
            return;
        }
        e.failures = e.failures.saturating_add(1);
        if e.failures < e.spec.max_attempts {
            let retry = now + ms(e.spec.retry_interval);
            if retry < e.due {
                e.due = retry;
                self.heap.push(Reverse((retry, id)));
            }
        }
    }

    /// Runs a check as soon as possible. False if it is not planned or is
    /// running already.
    pub fn check_now(&mut self, id: CheckId, now: u64) -> bool {
        let Some(e) = self.entries.get_mut(&id) else {
            return false;
        };
        if e.running {
            return false;
        }
        e.due = now;
        self.heap.push(Reverse((now, id)));
        true
    }

    /// A host's planned checks (its own and its services').
    pub fn of_host(&self, host_id: i64) -> Vec<CheckId> {
        let mut ids: Vec<CheckId> = self
            .entries
            .iter()
            .filter(|(_, e)| e.spec.host_id == host_id)
            .map(|(id, _)| *id)
            .collect();
        ids.sort_unstable();
        ids
    }
}

// ---------------------------------------------------------------------------
// Loading what to check.

/// Builds the specs from the database rows and the resolved settings.
pub fn specs(hosts: Vec<HostCheck>, services: Vec<ServiceCheck>, eval: &Evaluator) -> Vec<CheckSpec> {
    let int = |host: i64, key: &str, default: u32| {
        eval.value(host, key)
            .and_then(|v| v.as_u64())
            .and_then(|v| u32::try_from(v).ok())
            .unwrap_or(default)
    };
    let timing = |host: i64, kind: ProbeKind| {
        let (min_interval, min_retry) = kind.min_timing();
        (
            int(host, "check.interval_seconds", 60).max(min_interval),
            int(host, "check.retry_interval_seconds", 60).max(min_retry),
            u8::try_from(int(host, "check.max_attempts", 3))
                .unwrap_or(3)
                .max(1),
        )
    };
    let mut out = Vec::with_capacity(hosts.len() + services.len());
    for h in hosts {
        let Some(kind) = ProbeKind::parse(&h.check_mode) else {
            continue; // agent heartbeat (stale sweep) or none
        };
        let (interval, retry_interval, max_attempts) = timing(h.host_id, kind);
        let params = match h.check_port {
            Some(port) => serde_json::json!({ "port": port }),
            None => serde_json::json!({}),
        };
        out.push(CheckSpec {
            id: CheckId::Host(h.host_id),
            host_id: h.host_id,
            service: String::new(),
            kind,
            target: h.target,
            params,
            secrets: Value::Object(serde_json::Map::new()),
            interval,
            retry_interval,
            max_attempts,
        });
    }
    for s in services {
        let Some(kind) = ProbeKind::parse(&s.kind) else {
            continue; // push: reports in (D8)
        };
        let (interval, retry_interval, max_attempts) = timing(s.host_id, kind);
        out.push(CheckSpec {
            id: CheckId::Service(s.id),
            host_id: s.host_id,
            service: s.name,
            kind,
            target: s.target,
            params: s.params,
            secrets: s.secrets,
            interval,
            retry_interval,
            max_attempts,
        });
    }
    out
}

async fn load(store: &Store) -> Result<Vec<CheckSpec>, StoreError> {
    let mut conn = store.pool().acquire().await?;
    let (hosts, services) = services::schedule(&mut conn).await?;
    let eval = Evaluator::load(&mut conn).await?;
    Ok(specs(hosts, services, &eval))
}

// ---------------------------------------------------------------------------
// The running scheduler.

/// Scheduler sizes.
#[derive(Debug, Clone, Copy)]
pub struct SchedulerConfig {
    /// Reload what to check and its settings this often.
    pub reload_every: Duration,
    /// Poll-lag samples kept for the percentiles.
    pub lag_samples: usize,
}

impl Default for SchedulerConfig {
    fn default() -> Self {
        Self {
            reload_every: Duration::from_secs(5),
            lag_samples: 4096,
        }
    }
}

/// Scheduler counters, for System health (D10).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, ToSchema)]
pub struct SchedulerStats {
    /// Checks planned.
    pub checks: u64,
    /// Checks running now.
    pub running: u64,
    /// Runs started.
    pub started: u64,
    /// Runs that timed out.
    pub timed_out: u64,
    /// Runs skipped because the previous one was still going.
    pub overlaps: u64,
    /// Ticks skipped because the server was behind.
    pub missed: u64,
    /// Runs skipped because this server has no probe for the kind yet.
    pub no_probe: u64,
    /// Poll lag, median of recent runs (ms).
    pub lag_p50_ms: u64,
    /// Poll lag, 95th percentile (ms).
    pub lag_p95_ms: u64,
    /// Poll lag, 99th percentile (ms).
    pub lag_p99_ms: u64,
    /// Poll lag, worst recent run (ms).
    pub lag_max_ms: u64,
    /// Reloads that failed (database errors).
    pub reload_errors: u64,
    /// Reloads done (changes and the periodic one).
    pub reloads: u64,
    /// How long the last reload took (ms).
    pub last_reload_ms: u64,
}

enum Cmd {
    Reload(oneshot::Sender<()>),
    CheckNow(i64, oneshot::Sender<usize>),
    Done(CheckId, bool),
}

#[derive(Default)]
struct Counters {
    started: AtomicU64,
    timed_out: AtomicU64,
    no_probe: AtomicU64,
    reload_errors: AtomicU64,
    reloads: AtomicU64,
    last_reload_ms: AtomicU64,
    checks: AtomicU64,
    running: AtomicU64,
    overlaps: AtomicU64,
    missed: AtomicU64,
}

struct Shared {
    counters: Counters,
    lags: Mutex<VecDeque<u64>>,
    lag_samples: usize,
}

impl Shared {
    fn lag(&self, ms: u64) {
        if let Ok(mut l) = self.lags.lock() {
            if l.len() >= self.lag_samples {
                l.pop_front();
            }
            l.push_back(ms);
        }
    }
}

/// A handle to the running scheduler; cheap to clone.
#[derive(Clone)]
pub struct Scheduler {
    tx: mpsc::UnboundedSender<Cmd>,
    shared: Arc<Shared>,
}

impl std::fmt::Debug for Scheduler {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Scheduler").field("stats", &self.stats()).finish()
    }
}

struct Limits {
    pools: [Arc<Semaphore>; 4],
    limits: [usize; 4],
}

impl Limits {
    fn new() -> Self {
        let start = [64, 128, 128, 32];
        Self {
            pools: start.map(|n| Arc::new(Semaphore::new(n))),
            limits: start,
        }
    }

    /// Moves each pool toward its setting. Lowering takes effect as
    /// running checks finish.
    async fn apply(&mut self, settings: &Settings) {
        for pool in Pool::ALL {
            let Some(def) = SettingDef::find(pool.setting()) else {
                continue;
            };
            let Ok(value) = settings.get(def).await else {
                continue;
            };
            let Some(want) = value.as_u64().and_then(|v| usize::try_from(v).ok()) else {
                continue;
            };
            let i = pool.index();
            let have = self.limits[i];
            if want > have {
                self.pools[i].add_permits(want - have);
                self.limits[i] = want;
            } else if want < have {
                let gone = self.pools[i].forget_permits(have - want);
                self.limits[i] = have - gone;
            }
        }
    }
}

impl Scheduler {
    /// Starts the scheduler. It loads what to check at once, then every
    /// `reload_every`.
    pub fn start(
        store: Store,
        settings: Settings,
        ingest: Ingest,
        probes: Probes,
        config: SchedulerConfig,
    ) -> Self {
        let (tx, rx) = mpsc::unbounded_channel();
        let shared = Arc::new(Shared {
            counters: Counters::default(),
            lags: Mutex::new(VecDeque::new()),
            lag_samples: config.lag_samples.max(1),
        });
        let run = Runner {
            store,
            settings,
            ingest,
            probes,
            config,
            shared: shared.clone(),
            tx: tx.clone(),
            plan: Plan::default(),
            origin: Instant::now(),
            limits: Limits::new(),
        };
        tokio::spawn(run.run(rx));
        Self { tx, shared }
    }

    /// Reloads what to check now (after a change); returns once done.
    pub async fn reload(&self) {
        let (done, wait) = oneshot::channel();
        if self.tx.send(Cmd::Reload(done)).is_ok() {
            let _ = wait.await;
        }
    }

    /// Runs a host's checks (its own and its services') now. Returns how
    /// many were queued; checks already running are left to finish.
    pub async fn check_now(&self, host_id: i64) -> usize {
        let (done, wait) = oneshot::channel();
        if self.tx.send(Cmd::CheckNow(host_id, done)).is_err() {
            return 0;
        }
        wait.await.unwrap_or(0)
    }

    /// The counters.
    pub fn stats(&self) -> SchedulerStats {
        let c = &self.shared.counters;
        let mut lags: Vec<u64> = self
            .shared
            .lags
            .lock()
            .map(|l| l.iter().copied().collect())
            .unwrap_or_default();
        lags.sort_unstable();
        let pick = |q: usize| -> u64 {
            if lags.is_empty() {
                0
            } else {
                lags[((lags.len() - 1) * q) / 100]
            }
        };
        SchedulerStats {
            checks: c.checks.load(Ordering::Relaxed),
            running: c.running.load(Ordering::Relaxed),
            started: c.started.load(Ordering::Relaxed),
            timed_out: c.timed_out.load(Ordering::Relaxed),
            overlaps: c.overlaps.load(Ordering::Relaxed),
            missed: c.missed.load(Ordering::Relaxed),
            no_probe: c.no_probe.load(Ordering::Relaxed),
            lag_p50_ms: pick(50),
            lag_p95_ms: pick(95),
            lag_p99_ms: pick(99),
            lag_max_ms: lags.last().copied().unwrap_or(0),
            reload_errors: c.reload_errors.load(Ordering::Relaxed),
            reloads: c.reloads.load(Ordering::Relaxed),
            last_reload_ms: c.last_reload_ms.load(Ordering::Relaxed),
        }
    }
}

struct Runner {
    store: Store,
    settings: Settings,
    ingest: Ingest,
    probes: Probes,
    config: SchedulerConfig,
    shared: Arc<Shared>,
    tx: mpsc::UnboundedSender<Cmd>,
    plan: Plan,
    origin: Instant,
    limits: Limits,
}

impl Runner {
    fn now(&self) -> u64 {
        u64::try_from(self.origin.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    fn at(&self, ms: u64) -> Instant {
        self.origin + Duration::from_millis(ms)
    }

    async fn reload(&mut self) {
        let began = Instant::now();
        self.shared.counters.reloads.fetch_add(1, Ordering::Relaxed);
        match load(&self.store).await {
            Ok(specs) => {
                let now = self.now();
                self.plan.sync(specs, now);
            }
            Err(e) => {
                self.shared.counters.reload_errors.fetch_add(1, Ordering::Relaxed);
                tracing::warn!(error = %e, "loading checks failed; keeping the last plan");
            }
        }
        self.limits.apply(&self.settings).await;
        let took = u64::try_from(began.elapsed().as_millis()).unwrap_or(u64::MAX);
        self.shared.counters.last_reload_ms.store(took, Ordering::Relaxed);
    }

    async fn run(mut self, mut rx: mpsc::UnboundedReceiver<Cmd>) {
        self.reload().await;
        let mut next_reload = self.origin + self.config.reload_every;
        loop {
            let wake = match self.plan.next_due() {
                Some(due) => self.at(due).min(next_reload),
                None => next_reload,
            };
            tokio::select! {
                cmd = rx.recv() => match cmd {
                    Some(Cmd::Reload(done)) => {
                        // Many changes at once (a bulk add, a script) ask
                        // for many reloads: answer all that are waiting
                        // with one, or a 20,000-check plan reloads for
                        // every service added.
                        let mut waiting = vec![done];
                        let mut rest = Vec::new();
                        while let Ok(more) = rx.try_recv() {
                            match more {
                                Cmd::Reload(d) => waiting.push(d),
                                other => rest.push(other),
                            }
                        }
                        self.reload().await;
                        for d in waiting {
                            let _ = d.send(());
                        }
                        for other in rest {
                            self.handle(other);
                        }
                    }
                    Some(other) => self.handle(other),
                    None => return,
                },
                () = tokio::time::sleep_until(wake) => {}
            }
            if Instant::now() >= next_reload {
                self.reload().await;
                next_reload = Instant::now() + self.config.reload_every;
            }
            let now = self.now();
            for start in self.plan.due(now) {
                self.spawn(start);
            }
            let c = &self.shared.counters;
            let counts = self.plan.counts();
            c.checks.store(self.plan.len() as u64, Ordering::Relaxed);
            c.running.store(self.plan.running() as u64, Ordering::Relaxed);
            c.overlaps.store(counts.overlaps, Ordering::Relaxed);
            c.missed.store(counts.missed, Ordering::Relaxed);
        }
    }

    /// Check now and finished runs (reloads are handled in `run`).
    fn handle(&mut self, cmd: Cmd) {
        match cmd {
            Cmd::Reload(done) => {
                let _ = done.send(());
            }
            Cmd::CheckNow(host, done) => {
                let now = self.now();
                let ids = self.plan.of_host(host);
                let n = ids.into_iter().filter(|id| self.plan.check_now(*id, now)).count();
                let _ = done.send(n);
            }
            Cmd::Done(id, ok) => {
                let now = self.now();
                self.plan.finished(id, ok, now);
            }
        }
    }

    fn spawn(&self, start: Start) {
        let id = start.spec.id;
        let tx = self.tx.clone();
        let Some(probe) = self.probes.get(start.spec.kind) else {
            self.shared.counters.no_probe.fetch_add(1, Ordering::Relaxed);
            let _ = tx.send(Cmd::Done(id, true));
            return;
        };
        let pool = self.limits.pools[start.spec.kind.pool().index()].clone();
        let shared = self.shared.clone();
        let ingest = self.ingest.clone();
        let due_at = self.at(start.due);
        tokio::spawn(async move {
            let ok = run_one(probe, pool, shared, ingest, start.spec, due_at).await;
            let _ = tx.send(Cmd::Done(id, ok));
        });
    }
}

/// Runs one check and hands the result to ingest. Returns whether it
/// passed (OK, or UP for a host check).
async fn run_one(
    probe: Arc<dyn Probe>,
    pool: Arc<Semaphore>,
    shared: Arc<Shared>,
    ingest: Ingest,
    spec: CheckSpec,
    due_at: Instant,
) -> bool {
    let Ok(_permit) = pool.acquire_owned().await else {
        return true;
    };
    let started = Instant::now();
    shared.lag(u64::try_from(started.saturating_duration_since(due_at).as_millis()).unwrap_or(u64::MAX));
    shared.counters.started.fetch_add(1, Ordering::Relaxed);
    let at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or_default();
    let limit = timeout_for(spec.interval);
    let out = match tokio::time::timeout(limit, probe.run(&spec, limit)).await {
        Ok(out) => out,
        Err(_) => {
            shared.counters.timed_out.fetch_add(1, Ordering::Relaxed);
            ProbeOutput::new(
                ServiceState::Critical,
                format!("The check did not finish within {} seconds.", limit.as_secs()),
            )
        }
    };
    let ok = out.state == ServiceState::Ok || (spec.service.is_empty() && out.state == ServiceState::Warning);
    let verdict = if spec.service.is_empty() {
        Verdict::Host(if ok { HostState::Up } else { HostState::Down })
    } else {
        Verdict::Service(out.state)
    };
    let result = CheckResult {
        host_id: spec.host_id,
        service: spec.service,
        at,
        verdict,
        output: out.output,
        values: out.values,
        passive: false,
    };
    if ingest.submit_wait(result).await.is_err() {
        tracing::warn!("the ingest pipeline has stopped; a check result was lost");
    }
    ok
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(id: CheckId, interval: u32) -> CheckSpec {
        CheckSpec {
            id,
            host_id: 1,
            service: String::new(),
            kind: ProbeKind::Icmp,
            target: None,
            params: Value::Null,
            secrets: Value::Null,
            interval,
            retry_interval: 10,
            max_attempts: 3,
        }
    }

    #[test]
    fn new_checks_are_spread_over_their_interval() {
        let mut plan = Plan::default();
        let specs: Vec<_> = (1..=1000).map(|n| spec(CheckId::Service(n), 60)).collect();
        plan.sync(specs, 0);
        let mut per_ten_seconds = [0u32; 6];
        for n in 1..=1000 {
            let due = plan.due_at(CheckId::Service(n)).unwrap_or(u64::MAX);
            assert!(due < 60_000);
            per_ten_seconds[usize::try_from(due / 10_000).unwrap_or(0)] += 1;
        }
        // Roughly even: no ten-second slice has more than a quarter.
        assert!(
            per_ten_seconds.iter().all(|&n| (100..250).contains(&n)),
            "{per_ten_seconds:?}"
        );
        // The same after a restart.
        let mut again = Plan::default();
        again.sync(vec![spec(CheckId::Service(7), 60)], 0);
        assert_eq!(
            again.due_at(CheckId::Service(7)),
            plan.due_at(CheckId::Service(7))
        );
    }

    #[test]
    fn each_check_keeps_its_own_interval_without_drift() {
        let mut plan = Plan::default();
        plan.sync(vec![spec(CheckId::Host(1), 30), spec(CheckId::Host(2), 90)], 0);
        let first = plan.due_at(CheckId::Host(1)).unwrap_or_default();
        let mut starts = Vec::new();
        let mut now = 0;
        while now < 300_000 {
            now += 250;
            for s in plan.due(now) {
                if s.spec.id == CheckId::Host(1) {
                    starts.push(s.due);
                }
                // Each run takes 5 seconds; finishing late does not move
                // the next due time.
                plan.finished(s.spec.id, true, now + 5_000);
            }
        }
        assert!(starts.len() >= 9);
        for (i, due) in starts.iter().enumerate() {
            assert_eq!(*due, first + 30_000 * i as u64);
        }
    }

    #[test]
    fn a_running_check_is_not_started_twice() {
        // #25: no pile-up.
        let mut plan = Plan::default();
        let id = CheckId::Service(1);
        plan.sync(vec![spec(id, 10)], 0);
        let due = plan.due_at(id).unwrap_or_default();
        assert_eq!(plan.due(due).len(), 1);
        assert_eq!(plan.due(due + 10_000).len(), 0, "still running");
        assert_eq!(plan.counts().overlaps, 1);
        plan.finished(id, true, due + 12_000);
        assert_eq!(plan.due(due + 20_000).len(), 1);
    }

    #[test]
    fn missed_ticks_are_skipped_not_caught_up() {
        let mut plan = Plan::default();
        let id = CheckId::Service(1);
        plan.sync(vec![spec(id, 10)], 0);
        let due = plan.due_at(id).unwrap_or_default();
        // The server stalls for 55 seconds.
        let started = plan.due(due + 55_000);
        assert_eq!(started.len(), 1, "one run, not six");
        assert_eq!(plan.counts().missed, 5);
        assert_eq!(plan.due_at(id), Some(due + 60_000), "back on its grid");
    }

    #[test]
    fn failures_retry_sooner_until_max_attempts() {
        let mut plan = Plan::default();
        let id = CheckId::Service(1);
        plan.sync(
            vec![CheckSpec {
                retry_interval: 10,
                max_attempts: 3,
                ..spec(id, 60)
            }],
            0,
        );
        let due = plan.due_at(id).unwrap_or_default();
        plan.due(due);
        plan.finished(id, false, due + 1_000);
        assert_eq!(
            plan.due_at(id),
            Some(due + 11_000),
            "attempt 2 after the retry interval"
        );
        plan.due(due + 11_000);
        plan.finished(id, false, due + 12_000);
        assert_eq!(plan.due_at(id), Some(due + 22_000), "attempt 3");
        plan.due(due + 22_000);
        plan.finished(id, false, due + 23_000);
        assert_eq!(plan.due_at(id), Some(due + 82_000), "hard: back to the interval");
        plan.due(due + 82_000);
        plan.finished(id, true, due + 83_000);
        plan.due(due + 142_000);
        plan.finished(id, false, due + 143_000);
        assert_eq!(
            plan.due_at(id),
            Some(due + 153_000),
            "recovered, so retries again"
        );
    }

    #[test]
    fn config_changes_apply_from_the_last_run() {
        let mut plan = Plan::default();
        let id = CheckId::Service(1);
        plan.sync(vec![spec(id, 3600)], 0);
        let due = plan.due_at(id).unwrap_or_default();
        plan.due(due);
        plan.finished(id, true, due + 100);
        assert_eq!(plan.due_at(id), Some(due + 3_600_000));
        // An hour -> a minute: runs a minute after the last start.
        plan.sync(vec![spec(id, 60)], due + 5_000);
        assert_eq!(plan.due_at(id), Some(due + 60_000));
        // Already overdue under the new interval: now.
        plan.sync(vec![spec(id, 10)], due + 30_000);
        assert_eq!(plan.due_at(id), Some(due + 30_000));
        // Removed: gone.
        plan.sync(vec![], due + 31_000);
        assert!(plan.is_empty());
        assert_eq!(plan.next_due(), None);
    }

    #[test]
    fn check_now_moves_a_check_to_the_front() {
        let mut plan = Plan::default();
        plan.sync(
            vec![spec(CheckId::Host(1), 300), spec(CheckId::Service(9), 300)],
            0,
        );
        assert!(plan.check_now(CheckId::Service(9), 1_000));
        assert_eq!(plan.next_due(), Some(1_000));
        let started = plan.due(1_000);
        assert_eq!(started.len(), 1);
        assert!(!plan.check_now(CheckId::Service(9), 1_500), "running");
        assert!(!plan.check_now(CheckId::Service(5), 1_500), "unknown");
        assert_eq!(plan.of_host(1), vec![CheckId::Host(1), CheckId::Service(9)]);
    }

    #[test]
    fn kinds_and_pools() {
        assert_eq!(ProbeKind::parse("push"), None);
        assert_eq!(ProbeKind::parse("agent"), None);
        assert_eq!(ProbeKind::parse("tls").map(ProbeKind::pool), Some(Pool::Http));
        for k in ["icmp", "tcp", "http", "tls", "dns", "domain"] {
            assert_eq!(ProbeKind::parse(k).map(ProbeKind::as_str), Some(k));
        }
        for p in Pool::ALL {
            assert!(SettingDef::find(p.setting()).is_some(), "{p:?}");
        }
        assert_eq!(timeout_for(10), Duration::from_secs(10));
        assert_eq!(timeout_for(3600), MAX_TIMEOUT);
        assert_eq!(ProbeKind::Domain.min_timing(), (43_200, 3_600));
        assert_eq!(ProbeKind::Http.min_timing(), (1, 1));
    }
}
