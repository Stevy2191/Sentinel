//! Self-monitoring (task D10). Sentinel is a host like any other: once a
//! minute [`spawn_sampler`] records its own numbers (poll lag, checks per
//! second, results per minute, queue use, database size, cache hit, and the
//! machine's processor, memory and disk from [`crate::machine`]) as
//! metrics on the host "sentinel", which ships with triggers, so a
//! struggling server raises a problem like anything else. With every sample
//! [`report`] also judges each part (a service on that host) and the host
//! itself, so its state shows in the lists. [`snapshot`]
//! gathers the same numbers, and each part's state, for the System health
//! page. Developer notes: `v2/docs/dev/self-monitoring.md`; user-facing:
//! `v2/help/system-health.md`.

use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use sentinel_state::{HostState, ServiceState};
use sentinel_store::audit::{Actor, Origin};
use sentinel_store::backups::Doing;
use sentinel_store::metrics::{self, Kind, Point, SeriesKey};
use sentinel_store::{Store, StoreError, hosts, services};
use serde::Serialize;
use serde_json::{Value, json};
use utoipa::ToSchema;

use crate::heartbeat::Heartbeat;
use crate::ingest::{CheckResult, Ingest, IngestStats, Judge, Verdict};
use crate::machine::{self, CpuTimes, Machine};
use crate::scheduler::{Scheduler, SchedulerStats};

/// How often the sampler records.
pub const SAMPLE_EVERY: Duration = Duration::from_secs(60);
/// The setting that remembers which host is Sentinel itself.
pub const HOST_SETTING: &str = "system.host_id";
/// Poll lag (95th percentile) above which the scheduler is behind (ms).
pub const LAG_SLOW_MS: u64 = 10_000;
/// Queue use above which ingest is busy (percent).
pub const QUEUE_BUSY_PCT: f64 = 80.0;
/// Cache hit below which the database is short of memory (percent).
pub const CACHE_LOW_PCT: f64 = 90.0;

/// How long after the last backup the nightly one is late: two nights, and
/// a while to make it.
pub const BACKUP_LATE: i64 = 50 * 3600;

/// The word for Sentinel's own check: `hosts.check_mode` of its host and
/// `services.kind` of its parts (migration 0027).
pub const SELF: &str = "self";

/// A part of Sentinel with a check of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    /// Starts the checks.
    Scheduler,
    /// Takes in the results.
    Intake,
    /// Evaluates triggers.
    Triggers,
    /// PostgreSQL.
    Database,
    /// Backs all of it up.
    Backup,
}

impl Part {
    /// Every part, in the order the System health page shows them.
    pub const ALL: [Self; 5] = [
        Self::Scheduler,
        Self::Intake,
        Self::Triggers,
        Self::Database,
        Self::Backup,
    ];

    /// What it is called: on the page, and its service at first.
    pub fn name(self) -> &'static str {
        match self {
            Self::Scheduler => "Scheduler",
            Self::Intake => "Result intake",
            Self::Triggers => "Trigger evaluator",
            Self::Database => "Database",
            Self::Backup => "Backup",
        }
    }

    /// Its word in the service's settings (`{"part": "scheduler"}`), which
    /// stays when the service is renamed.
    fn word(self) -> &'static str {
        match self {
            Self::Scheduler => "scheduler",
            Self::Intake => "intake",
            Self::Triggers => "triggers",
            Self::Database => "database",
            Self::Backup => "backup",
        }
    }

    /// The part a service with these settings watches.
    pub fn of(params: &Value) -> Option<Self> {
        let word = params.get("part")?.as_str()?;
        Self::ALL.into_iter().find(|p| p.word() == word)
    }
}

/// The triggers the "sentinel" host ships with: name, expression,
/// recovery, severity.
pub const DEFAULT_TRIGGERS: &[(&str, &str, &str, &str)] = &[
    (
        "Checks running late",
        "avg(poll_lag_p95_ms, 5m) > 30000",
        "avg(poll_lag_p95_ms, 5m) < 10000",
        "high",
    ),
    (
        "Result queue filling up",
        "avg(ingest_queue_pct, 5m) > 80",
        "avg(ingest_queue_pct, 5m) < 50",
        "high",
    ),
    (
        "Database short of memory",
        "avg(db_cache_hit_pct, 1h) < 90",
        "avg(db_cache_hit_pct, 1h) > 95",
        "warning",
    ),
    (
        "Server disk filling up",
        "avg(disk_used_pct, 5m) > 80",
        "avg(disk_used_pct, 5m) < 78",
        "warning",
    ),
    (
        "Server disk almost full",
        "avg(disk_used_pct, 5m) > 90",
        "avg(disk_used_pct, 5m) < 88",
        "high",
    ),
    // Two days of samples first: one big download is not a trend.
    (
        "Server disk full within a week",
        "count(disk_used_pct, 3d) > 2800 and trendline(disk_used_pct, 3d, 7d) > 100",
        "trendline(disk_used_pct, 3d, 7d) < 95",
        "high",
    ),
    (
        "Server memory almost full",
        "avg(memory_pct, 10m) > 90",
        "avg(memory_pct, 10m) < 85",
        "warning",
    ),
    (
        "Server CPU busy",
        "avg(cpu_pct, 10m) > 90",
        "avg(cpu_pct, 10m) < 80",
        "warning",
    ),
];

fn started() -> &'static Instant {
    static STARTED: OnceLock<Instant> = OnceLock::new();
    STARTED.get_or_init(Instant::now)
}

/// Marks the server's start (call early in `main`; otherwise the first use).
pub fn mark_start() {
    started();
}

/// Seconds since the start.
pub fn uptime() -> u64 {
    started().elapsed().as_secs()
}

static TRIGGERS_LAST_RUN: AtomicI64 = AtomicI64::new(0);

/// The trigger evaluator finished a run at `at` (Unix seconds).
pub fn triggers_ran(at: i64) {
    TRIGGERS_LAST_RUN.store(at, Ordering::Relaxed);
}

/// When that was.
pub(crate) fn triggers_last_run() -> i64 {
    TRIGGERS_LAST_RUN.load(Ordering::Relaxed)
}

/// The rates the sampler worked out last.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Rates {
    at: i64,
    checks_per_second: f64,
    results_per_minute: f64,
    refused_per_minute: f64,
    db_growth_per_day: Option<f64>,
}

fn rates() -> &'static Mutex<Rates> {
    static RATES: OnceLock<Mutex<Rates>> = OnceLock::new();
    RATES.get_or_init(|| Mutex::new(Rates::default()))
}

/// System health for the page.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct SystemHealth {
    /// Sentinel version.
    pub version: String,
    /// Seconds since the server started.
    pub uptime_seconds: u64,
    /// The host that is Sentinel itself (its metrics and triggers);
    /// `None` until the sampler first runs or when checks are off.
    pub host_id: Option<i64>,
    /// Checks started per second (last minute).
    pub checks_per_second: f64,
    /// Check results taken in per minute (last minute).
    pub results_per_minute: f64,
    /// How late checks start (recent runs); `None` when checks are off.
    pub poll_lag: Option<PollLag>,
    /// The result queue; `None` when it is not running.
    pub intake: Option<Intake>,
    /// Enabled hosts, services and triggers.
    pub monitored: Monitored,
    /// Each part and its state.
    pub components: Vec<Component>,
    /// Database sizes.
    pub storage: Storage,
    /// The machine Sentinel runs on.
    pub machine: Machine,
    /// The heartbeat to the outside.
    pub heartbeat: Heartbeat,
}

/// Poll lag percentiles of recent runs (ms).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
pub struct PollLag {
    /// Median.
    pub p50_ms: u64,
    /// 95th percentile.
    pub p95_ms: u64,
    /// 99th percentile.
    pub p99_ms: u64,
    /// Worst.
    pub max_ms: u64,
}

/// The result queue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
pub struct Intake {
    /// Results waiting.
    pub queued: u64,
    /// Queue size.
    pub capacity: u64,
    /// Results taken in since start.
    pub accepted: u64,
    /// Results refused (queue full) since start.
    pub refused: u64,
    /// Values written since start.
    pub points_written: u64,
    /// Write errors since start.
    pub errors: u64,
}

/// What is monitored.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
pub struct Monitored {
    /// Hosts (enabled).
    pub hosts: i64,
    /// Services (enabled, on enabled hosts).
    pub services: i64,
    /// Triggers (enabled, on enabled hosts).
    pub triggers: i64,
}

/// One part of Sentinel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct Component {
    /// `Scheduler`, `Result intake`, `Trigger evaluator`, `Database`,
    /// `Backup`, and `Network map` and `Active Directory` when there is
    /// something wrong with one.
    pub part: String,
    /// `ok`, `slow`, `down` or `off`; for the backups also `failing` and
    /// `late`.
    pub state: String,
    /// One line on how it is doing.
    pub detail: String,
}

/// Database sizes.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct Storage {
    /// The whole database (bytes).
    pub database_bytes: i64,
    /// Metrics (bytes).
    pub metrics_bytes: i64,
    /// Growth over the last day (bytes per day); `None` until a day of
    /// samples exists.
    pub growth_per_day: Option<f64>,
    /// Share of reads served from memory (percent).
    pub cache_hit_pct: Option<f64>,
}

fn component(part: Part, state: &str, detail: String) -> Component {
    Component {
        part: part.name().to_owned(),
        state: state.to_owned(),
        detail,
    }
}

/// The scheduler's line. Pure.
pub fn scheduler_component(s: Option<&SchedulerStats>) -> Component {
    match s {
        None => component(
            Part::Scheduler,
            "off",
            "Checks are turned off (SENTINEL_CHECKS=off).".to_owned(),
        ),
        Some(s) => {
            let lag = format!(
                "{} checks, {} running, poll lag p95 {}, reload {}",
                thousands(s.checks),
                s.running,
                ms(s.lag_p95_ms),
                ms(s.last_reload_ms)
            );
            let state = if s.lag_p95_ms > LAG_SLOW_MS { "slow" } else { "ok" };
            component(Part::Scheduler, state, lag)
        }
    }
}

/// The result intake's line. Pure.
pub fn ingest_component(s: Option<&IngestStats>, refused_per_minute: f64) -> Component {
    let Some(s) = s else {
        return component(Part::Intake, "off", "Not running.".to_owned());
    };
    let pct = queue_pct(s);
    let state = if refused_per_minute > 0.0 || pct >= QUEUE_BUSY_PCT {
        "slow"
    } else {
        "ok"
    };
    let mut detail = format!(
        "queue {} of {} ({pct:.0} %)",
        thousands(s.queued),
        thousands(s.capacity)
    );
    if refused_per_minute > 0.0 {
        detail.push_str(&format!(", {refused_per_minute:.0} refused a minute"));
    }
    if s.errors > 0 {
        detail.push_str(&format!(", {} write errors since start", thousands(s.errors)));
    }
    component(Part::Intake, state, detail)
}

/// The trigger evaluator's line. Pure.
pub fn triggers_component(checks_on: bool, last_run: i64, now: i64, count: i64) -> Component {
    if !checks_on {
        return component(Part::Triggers, "off", "Off with the checks.".to_owned());
    }
    if last_run == 0 {
        return component(
            Part::Triggers,
            "ok",
            format!("{count} triggers, first run pending"),
        );
    }
    let age = now - last_run;
    let state = if age > 3 * 30 { "slow" } else { "ok" };
    component(
        Part::Triggers,
        state,
        format!("{count} triggers, last run {age} s ago"),
    )
}

/// The database's line. Pure.
pub fn db_component(db: Option<&sentinel_store::health::DbStats>) -> Component {
    let Some(db) = db else {
        return component(
            Part::Database,
            "down",
            "Sentinel cannot read from the database.".to_owned(),
        );
    };
    let mut detail = format!("PostgreSQL {}", db.postgres);
    if !db.timescale.is_empty() {
        detail.push_str(&format!(", TimescaleDB {}", db.timescale));
    }
    let hit = db.cache_hit.map(|h| h * 100.0);
    if let Some(h) = hit {
        detail.push_str(&format!(", cache hit {h:.1} %"));
    }
    let state = if hit.is_some_and(|h| h < CACHE_LOW_PCT) {
        "slow"
    } else {
        "ok"
    };
    component(Part::Database, state, detail)
}

/// The backups' line. Pure.
pub fn backup_component(b: Option<&Doing>, now: i64) -> Component {
    let line = |state, detail| component(Part::Backup, state, detail);
    let Some(b) = b else {
        return line("down", "Sentinel cannot read from the database.".to_owned());
    };
    let last = match b.made_at {
        Some(at) => format!("last one {}", ago(now - at)),
        None => "none yet".to_owned(),
    };
    let copies = b
        .copies_failed
        .as_ref()
        .map(|e| line("failing", format!("Copying the backups elsewhere fails: {e}")));
    if !b.nightly {
        return copies.unwrap_or_else(|| line("off", format!("Nightly backups are off, {last}.")));
    }
    let Some(since) = b.since else {
        return line("ok", "Starts when Sentinel is set up.".to_owned());
    };
    let why = b.failed.as_ref().map(|e| format!(": {e}")).unwrap_or_default();
    if now - b.made_at.unwrap_or(0).max(since) > BACKUP_LATE {
        return line("late", format!("No backup for two days, {last}{why}"));
    }
    if b.failed.is_some() {
        return line("failing", format!("The last backup failed{why}"));
    }
    if let Some(e) = &b.trial_failed {
        return line("failing", format!("Trying a backup failed: {e}"));
    }
    copies.unwrap_or_else(|| line("ok", last))
}

fn ago(seconds: i64) -> String {
    match seconds {
        s if s < 2 * 3600 => format!("{} min ago", s.max(0) / 60),
        s if s < 48 * 3600 => format!("{} h ago", s / 3600),
        s => format!("{} days ago", s / 86_400),
    }
}

fn queue_pct(s: &IngestStats) -> f64 {
    if s.capacity == 0 {
        0.0
    } else {
        s.queued as f64 * 100.0 / s.capacity as f64
    }
}

fn ms(v: u64) -> String {
    if v < 1000 {
        format!("{v} ms")
    } else {
        format!("{:.1} s", v as f64 / 1000.0)
    }
}

fn thousands(v: u64) -> String {
    let s = v.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// Unix seconds.
pub fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or_default()
}

/// Every part's line, in the order of [`Part::ALL`].
fn components(
    sched: Option<&SchedulerStats>,
    intake: Option<&IngestStats>,
    refused_per_minute: f64,
    triggers: i64,
    db: Option<&sentinel_store::health::DbStats>,
    backups: Option<&Doing>,
    now: i64,
) -> Vec<Component> {
    vec![
        scheduler_component(sched),
        ingest_component(intake, refused_per_minute),
        triggers_component(
            sched.is_some(),
            TRIGGERS_LAST_RUN.load(Ordering::Relaxed),
            now,
            triggers,
        ),
        db_component(db),
        backup_component(backups, now),
    ]
}

/// The line of the network maps, only when one of them could not be laid out.
fn maps_component(faults: &[(String, String)]) -> Option<Component> {
    let (folder, why) = faults.first()?;
    let more = match faults.len() - 1 {
        0 => String::new(),
        n => format!(" {n} more."),
    };
    Some(Component {
        part: "Network map".to_owned(),
        state: "slow".to_owned(),
        detail: format!("{folder} is shown as a plain grid. {why}{more}"),
    })
}

/// The line of Active Directory, only when it could not be asked.
fn directory_component(s: &sentinel_store::directory::Sync) -> Option<Component> {
    let why = s.error.as_ref()?;
    let since = match s.failing_minutes.unwrap_or(0) {
        m if m < 120 => format!("{m} min"),
        m => format!("{} h", m / 60),
    };
    Some(Component {
        part: "Active Directory".to_owned(),
        state: "failing".to_owned(),
        detail: format!("Accounts are not kept up to date for {since}. {why}"),
    })
}

/// This Sentinel, with the build where its image says one.
pub fn version() -> String {
    with_build(std::env::var("SENTINEL_BUILD").ok().as_deref())
}

/// `build` is a commit and its time, as the image has it. Pure.
fn with_build(build: Option<&str>) -> String {
    let version = env!("CARGO_PKG_VERSION");
    let mut words = build.unwrap_or_default().split_whitespace();
    match (
        words.next().and_then(|c| c.get(..7)),
        words.next().and_then(|t| t.get(..10)),
    ) {
        (Some(commit), Some(day)) => format!("{version} ({commit} of {day})"),
        (Some(commit), None) => format!("{version} ({commit})"),
        _ => version.to_owned(),
    }
}

/// Gathers System health now.
pub async fn snapshot(
    store: &Store,
    checks: Option<&Scheduler>,
    ingest: Option<&Ingest>,
) -> Result<SystemHealth, StoreError> {
    let sched = checks.map(Scheduler::stats);
    let intake = ingest.map(Ingest::stats);
    let r = rates().lock().map(|r| *r).unwrap_or_default();
    let mut conn = store.pool().acquire().await?;
    let db = sentinel_store::health::db_stats(&mut conn).await.ok();
    let backups = sentinel_store::backups::doing(&mut conn).await.ok();
    let (hosts_n, services_n, triggers_n) = sentinel_store::health::counts(&mut conn).await?;
    let faults = sentinel_store::maps::faults(&mut conn).await?;
    let directory = sentinel_store::directory::sync(&mut conn).await?;
    drop(conn);
    let host_id = store.setting(HOST_SETTING).await?.and_then(|v| v.as_i64());
    let heartbeat_set = store
        .setting(crate::heartbeat::SETTING)
        .await?
        .is_some_and(|v| !v.is_null());
    let directory_on = store.setting("directory.enabled").await? == Some(Value::Bool(true));
    let now = now();
    Ok(SystemHealth {
        version: version(),
        uptime_seconds: uptime(),
        host_id,
        checks_per_second: r.checks_per_second,
        results_per_minute: r.results_per_minute,
        poll_lag: sched.as_ref().map(|s| PollLag {
            p50_ms: s.lag_p50_ms,
            p95_ms: s.lag_p95_ms,
            p99_ms: s.lag_p99_ms,
            max_ms: s.lag_max_ms,
        }),
        intake: intake.as_ref().map(|s| Intake {
            queued: s.queued,
            capacity: s.capacity,
            accepted: s.accepted,
            refused: s.refused,
            points_written: s.points_written,
            errors: s.errors,
        }),
        monitored: Monitored {
            hosts: hosts_n,
            services: services_n,
            triggers: triggers_n,
        },
        components: components(
            sched.as_ref(),
            intake.as_ref(),
            r.refused_per_minute,
            triggers_n,
            db.as_ref(),
            backups.as_ref(),
            now,
        )
        .into_iter()
        .chain(maps_component(&faults))
        .chain(directory_component(&directory).filter(|_| directory_on))
        .collect(),
        storage: Storage {
            database_bytes: db.as_ref().map_or(0, |d| d.size_bytes),
            metrics_bytes: db.as_ref().map_or(0, |d| d.metrics_bytes),
            growth_per_day: r.db_growth_per_day,
            cache_hit_pct: db.as_ref().and_then(|d| d.cache_hit).map(|h| h * 100.0),
        },
        machine: machine::current(),
        heartbeat: crate::heartbeat::status(heartbeat_set),
    })
}

// ---------------------------------------------------------------------------
// The "sentinel" host

/// The host that is Sentinel itself: the one remembered in
/// [`HOST_SETTING`], or a new one named `sentinel` (or `sentinel-server`
/// when that name is taken) in the top folder with the default triggers and a service for each part.
/// `None` when it was removed: the sampler then records nothing, and
/// clearing the setting brings it back.
pub async fn system_host(store: &Store) -> Result<Option<i64>, StoreError> {
    if let Some(v) = store.setting(HOST_SETTING).await? {
        let Some(id) = v.as_i64() else {
            return Ok(None);
        };
        let mut conn = store.pool().acquire().await?;
        return Ok(hosts::get(&mut conn, id, false).await?.map(|h| h.id));
    }
    let mut tx = store.pool().begin().await?;
    let links = json!([]);
    let mut id = None;
    for name in ["sentinel", "sentinel-server"] {
        let fields = hosts::HostFields {
            name,
            kind: "device",
            dns_name: None,
            address: None,
            addresses: &[],
            check_mode: SELF,
            check_port: None,
            check_target: "address",
            notes: "Sentinel itself: its own health, recorded every minute (see Help, System health).",
            links: &links,
        };
        let mut sp = sqlx::Acquire::begin(&mut *tx).await?;
        match hosts::insert(&mut sp, 1, &fields).await {
            Ok(h) => {
                sp.commit().await?;
                id = Some(h);
                break;
            }
            Err(e) if e.unique_violation() == Some(hosts::NAME_TAKEN) => sp.rollback().await?,
            Err(e) => return Err(e),
        }
    }
    let Some(id) = id else {
        tracing::warn!("both host names for Sentinel itself are taken; self-monitoring is off");
        return Ok(None);
    };
    for (name, expression, recovery, severity) in DEFAULT_TRIGGERS {
        sentinel_store::triggers::insert(
            &mut tx,
            id,
            &sentinel_store::triggers::TriggerFields {
                service: "",
                name,
                expression,
                recovery: Some(recovery),
                severity,
                enabled: true,
                manual_close: false,
            },
        )
        .await?;
    }
    for part in Part::ALL {
        services::insert(&mut tx, id, part.name(), SELF, &json!({"part": part.word()})).await?;
    }
    sentinel_store::settings::upsert(&mut tx, HOST_SETTING, &Value::from(id), "system").await?;
    sentinel_store::audit::record_change(
        &mut tx,
        &Actor::system("self-monitoring"),
        &Origin::default(),
        &sentinel_store::audit::Change {
            object_type: "host",
            object_id: &id.to_string(),
            action: sentinel_store::audit::ChangeAction::Create,
            before: None,
            after: Some(json!({"name": "sentinel", "why": "self-monitoring"})),
        },
    )
    .await?;
    tx.commit().await?;
    tracing::info!(host = id, "added the host for Sentinel itself");
    Ok(Some(id))
}

/// The metrics recorded on the "sentinel" host (all gauges).
pub const METRICS: &[(&str, &str)] = &[
    ("checks_per_second", "/s"),
    ("poll_lag_p95_ms", "ms"),
    ("results_per_minute", "/min"),
    ("ingest_queue_pct", "%"),
    ("db_size_bytes", "B"),
    ("db_cache_hit_pct", "%"),
    ("cpu_pct", "%"),
    ("load_1m", ""),
    ("memory_pct", "%"),
    ("disk_used_pct", "%"),
    ("disk_free_bytes", "B"),
];

/// The ones System health draws.
pub const DRAWN: &[&str] = &["cpu_pct", "memory_pct", "disk_used_pct"];

/// Counters from the previous sample, for rates.
#[derive(Debug, Clone, Copy, Default)]
pub struct Previous {
    at: i64,
    started: u64,
    accepted: u64,
    refused: u64,
    cpu: Option<CpuTimes>,
}

/// Records one sample at `at` and updates the rates; returns the values
/// recorded by metric name.
pub async fn sample(
    store: &Store,
    host_id: i64,
    checks: Option<&Scheduler>,
    ingest: Option<&Ingest>,
    prev: &mut Previous,
    at: i64,
) -> Result<Vec<(&'static str, f64)>, StoreError> {
    let sched = checks.map(Scheduler::stats);
    let intake = ingest.map(Ingest::stats);
    let span = (at - prev.at).max(1) as f64;
    let first = prev.at == 0;
    let started_n = sched.as_ref().map_or(0, |s| s.started);
    let accepted = intake.as_ref().map_or(0, |s| s.accepted);
    let refused = intake.as_ref().map_or(0, |s| s.refused);
    let per = |now: u64, then: u64, unit: f64| -> f64 {
        if first {
            0.0
        } else {
            now.saturating_sub(then) as f64 * unit / span
        }
    };
    let cps = per(started_n, prev.started, 1.0);
    let rpm = per(accepted, prev.accepted, 60.0);
    let refused_pm = per(refused, prev.refused, 60.0);
    *prev = Previous {
        at,
        started: started_n,
        accepted,
        refused,
        cpu: prev.cpu,
    };
    let server = machine::sample(&mut prev.cpu);
    let mut conn = store.pool().acquire().await?;
    let db = sentinel_store::health::db_stats(&mut conn).await?;
    let mut values: Vec<(&'static str, f64)> = vec![
        ("results_per_minute", rpm),
        ("db_size_bytes", db.size_bytes as f64),
    ];
    if !first && sched.is_some() {
        values.push(("checks_per_second", cps));
    }
    if let Some(s) = &sched {
        values.push(("poll_lag_p95_ms", s.lag_p95_ms as f64));
    }
    if let Some(s) = &intake {
        values.push(("ingest_queue_pct", queue_pct(s)));
    }
    if let Some(h) = db.cache_hit {
        values.push(("db_cache_hit_pct", h * 100.0));
    }
    values.extend(server.cpu_pct.map(|v| ("cpu_pct", v)));
    values.extend(server.load_1m.map(|v| ("load_1m", v)));
    values.extend(server.memory.map(|m| ("memory_pct", m.used_pct())));
    if let Some(d) = server.disk {
        values.push(("disk_used_pct", d.used_pct()));
        values.push(("disk_free_bytes", d.free_bytes as f64));
    }
    let mut points = Vec::with_capacity(values.len());
    let mut size_series = None;
    for (name, value) in &values {
        let unit = METRICS.iter().find(|(n, _)| n == name).map_or("", |(_, u)| *u);
        let id = metrics::series(
            &mut conn,
            &SeriesKey {
                host_id,
                service: "",
                metric: name,
                instance: "",
                kind: Kind::Gauge,
                unit,
            },
        )
        .await?;
        if *name == "db_size_bytes" {
            size_series = Some(id);
        }
        points.push(Point {
            series_id: id,
            at,
            value: Some(*value),
            text: None,
        });
    }
    metrics::insert(&mut conn, &points).await?;
    let growth = match size_series {
        Some(id) => sentinel_store::health::value_at(&mut conn, id, at - 86_400)
            .await?
            .filter(|(then, _)| at - then >= 20 * 3600)
            .map(|(then, v)| (db.size_bytes as f64 - v) * 86_400.0 / (at - then) as f64),
        None => None,
    };
    if let Ok(mut r) = rates().lock() {
        *r = Rates {
            at,
            checks_per_second: cps,
            results_per_minute: rpm,
            refused_per_minute: refused_pm,
            db_growth_per_day: growth,
        };
    }
    Ok(values)
}

fn verdict(state: &str) -> ServiceState {
    match state {
        "ok" => ServiceState::Ok,
        "slow" | "failing" => ServiceState::Warning,
        "down" | "late" => ServiceState::Critical,
        _ => ServiceState::Unknown,
    }
}

/// Backups that somebody turned off are what they want, not a fault.
fn turned_off(c: &Component) -> bool {
    c.part == Part::Backup.name() && c.state == "off"
}

/// What the host check says. Pure.
fn summary(parts: &[Component]) -> String {
    let bad: Vec<String> = parts
        .iter()
        .filter(|c| c.state != "ok" && !turned_off(c))
        .map(|c| format!("{} is {}", c.part, c.state))
        .collect();
    let version = version();
    if bad.is_empty() {
        format!("Sentinel {version} is running and all its parts are OK.")
    } else {
        format!("Sentinel {version} is running, but: {}.", bad.join(", "))
    }
}

/// Judges Sentinel's own host and the services for its parts at `at`, like
/// any other check result. Not through the ingest queue, so a full queue
/// cannot hide that it is full. Parts whose service was removed, paused or
/// disabled are left out. A host given another host check keeps that one.
pub async fn report(
    store: &Store,
    host_id: i64,
    checks: Option<&Scheduler>,
    ingest: Option<&Ingest>,
    judge: &mut Judge,
    at: i64,
) -> Result<(), StoreError> {
    let r = rates().lock().map(|r| *r).unwrap_or_default();
    let mut conn = store.pool().acquire().await?;
    let db = sentinel_store::health::db_stats(&mut conn).await.ok();
    let backups = sentinel_store::backups::doing(&mut conn).await.ok();
    let (_, _, triggers) = sentinel_store::health::counts(&mut conn).await?;
    let host = hosts::get(&mut conn, host_id, false).await?;
    let own = services::for_host(&mut conn, host_id).await?;
    drop(conn);
    let parts = components(
        checks.map(Scheduler::stats).as_ref(),
        ingest.map(Ingest::stats).as_ref(),
        r.refused_per_minute,
        triggers,
        db.as_ref(),
        backups.as_ref(),
        at,
    );
    let result = |service: &str, verdict: Verdict, output: String| CheckResult {
        host_id,
        service: service.to_owned(),
        at,
        verdict,
        output,
        values: Vec::new(),
        passive: false,
    };
    if host.is_some_and(|h| h.check_mode == SELF) {
        let up = result("", Verdict::Host(HostState::Up), summary(&parts));
        let _ = judge.result(store, &up).await?;
    }
    for s in own.iter().filter(|s| s.kind == SELF && s.state == "enabled") {
        let found = Part::of(&s.params).and_then(|p| parts.iter().find(|c| c.part == p.name()));
        let Some(c) = found else { continue };
        let state = if turned_off(c) {
            ServiceState::Ok
        } else {
            verdict(&c.state)
        };
        let r = result(&s.name, Verdict::Service(state), c.detail.clone());
        let _ = judge.result(store, &r).await?;
    }
    Ok(())
}

/// Records Sentinel's own health every [`SAMPLE_EVERY`] (started with the
/// checks).
pub fn spawn_sampler(store: Store, checks: Scheduler, ingest: Option<Ingest>) {
    tokio::spawn(async move {
        let mut every = tokio::time::interval(SAMPLE_EVERY);
        let mut prev = Previous::default();
        let mut judge = Judge::default();
        let mut host = None;
        loop {
            every.tick().await;
            if host.is_none() {
                match system_host(&store).await {
                    Ok(Some(id)) => host = Some(id),
                    Ok(None) => continue,
                    Err(e) => {
                        tracing::warn!(error = %e, "adding the host for Sentinel itself failed");
                        continue;
                    }
                }
            }
            let Some(id) = host else { continue };
            if let Err(e) = sample(&store, id, Some(&checks), ingest.as_ref(), &mut prev, now()).await {
                tracing::warn!(error = %e, "recording Sentinel's own health failed");
                // The host may have been removed; look again next time.
                host = None;
            }
            if let Err(e) = report(&store, id, Some(&checks), ingest.as_ref(), &mut judge, now()).await {
                tracing::warn!(error = %e, "judging Sentinel's own health failed");
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sched(lag: u64) -> SchedulerStats {
        SchedulerStats {
            checks: 31_200,
            running: 4,
            started: 0,
            timed_out: 0,
            overlaps: 0,
            missed: 0,
            no_probe: 0,
            lag_p50_ms: 10,
            lag_p95_ms: lag,
            lag_p99_ms: lag,
            lag_max_ms: lag,
            reload_errors: 0,
            reloads: 0,
            last_reload_ms: 0,
        }
    }

    #[test]
    fn components() {
        let ok = scheduler_component(Some(&sched(400)));
        assert_eq!(ok.state, "ok");
        assert_eq!(
            ok.detail,
            "31,200 checks, 4 running, poll lag p95 400 ms, reload 0 ms"
        );
        assert_eq!(scheduler_component(Some(&sched(12_500))).state, "slow");
        assert!(
            scheduler_component(Some(&sched(12_500)))
                .detail
                .contains("poll lag p95 12.5 s")
        );
        assert_eq!(scheduler_component(None).state, "off");
        assert_eq!(
            triggers_component(true, 1000, 1030, 3).detail,
            "3 triggers, last run 30 s ago"
        );
        assert_eq!(triggers_component(true, 1000, 1200, 3).state, "slow");
        assert_eq!(triggers_component(false, 0, 0, 0).state, "off");
        assert_eq!(db_component(None).state, "down");
        let db = sentinel_store::health::DbStats {
            postgres: "16.6".to_owned(),
            timescale: "2.17.2".to_owned(),
            cache_hit: Some(0.85),
            ..Default::default()
        };
        let c = db_component(Some(&db));
        assert_eq!(c.state, "slow");
        assert_eq!(c.detail, "PostgreSQL 16.6, TimescaleDB 2.17.2, cache hit 85.0 %");
        assert_eq!(thousands(1_234_567), "1,234,567");
        assert_eq!(thousands(999), "999");
    }

    #[test]
    fn how_the_backups_are_doing() {
        let (now, day) = (100 * 86_400, 86_400);
        let state = |b: &Doing| backup_component(Some(b), now).state;
        let good = Doing {
            nightly: true,
            made_at: Some(now - 5 * 3600),
            since: Some(0),
            ..Default::default()
        };
        let c = backup_component(Some(&good), now);
        assert_eq!((c.state.as_str(), c.detail.as_str()), ("ok", "last one 5 h ago"));
        let failed = Doing {
            failed: Some("No space left on device".to_owned()),
            ..good.clone()
        };
        let c = backup_component(Some(&failed), now);
        assert_eq!(c.state, "failing");
        assert_eq!(c.detail, "The last backup failed: No space left on device");
        let late = Doing {
            made_at: Some(now - 3 * day),
            ..failed.clone()
        };
        let c = backup_component(Some(&late), now);
        assert_eq!(c.state, "late");
        assert_eq!(
            c.detail,
            "No backup for two days, last one 3 days ago: No space left on device"
        );
        let bad = Doing {
            trial_failed: Some("the backup is cut off".to_owned()),
            ..good.clone()
        };
        assert_eq!(state(&bad), "failing");
        let alone = Doing {
            copies_failed: Some("the share is full".to_owned()),
            ..good.clone()
        };
        assert_eq!(state(&alone), "failing");
        // Also when none is made at night.
        assert_eq!(
            state(&Doing {
                nightly: false,
                ..alone
            }),
            "failing"
        );
        // New here, restored, or not set up yet: not late.
        let new = |since| Doing {
            made_at: None,
            since,
            ..good.clone()
        };
        assert_eq!(state(&new(Some(now - 60))), "ok");
        assert_eq!(state(&new(Some(now - 3 * day))), "late");
        assert_eq!(state(&new(None)), "ok");
        let off = Doing {
            nightly: false,
            ..late
        };
        let c = backup_component(Some(&off), now);
        assert_eq!((c.state.as_str(), turned_off(&c)), ("off", true));
        assert_eq!(c.detail, "Nightly backups are off, last one 3 days ago.");
        assert!(summary(&[c]).ends_with("all its parts are OK."));
    }

    #[test]
    fn a_map_that_is_only_a_grid_is_said() {
        assert_eq!(maps_component(&[]), None);
        let fault = |f: &str| (f.to_owned(), "Drawing it failed.".to_owned());
        let c = maps_component(&[fault("Annex"), fault("Main")]).expect("a line");
        assert_eq!(c.state, "slow");
        assert_eq!(
            c.detail,
            "Annex is shown as a plain grid. Drawing it failed. 1 more."
        );
    }

    #[test]
    fn the_version_says_which_build_it_is() {
        let plain = env!("CARGO_PKG_VERSION");
        let commit = "0123456789abcdef0123456789abcdef01234567";
        assert_eq!(with_build(None), plain);
        assert_eq!(with_build(Some("")), plain);
        assert_eq!(with_build(Some(commit)), format!("{plain} (0123456)"));
        assert_eq!(
            with_build(Some(&format!("{commit} 2026-12-27T16:33:00-06:00"))),
            format!("{plain} (0123456 of 2026-12-27)")
        );
    }

    #[test]
    fn parts_become_verdicts() {
        for p in Part::ALL {
            assert_eq!(Part::of(&json!({"part": p.word()})), Some(p));
        }
        assert_eq!(Part::of(&json!({})), None);
        assert_eq!(verdict("slow"), ServiceState::Warning);
        assert_eq!(verdict("down"), ServiceState::Critical);
        assert_eq!(verdict("off"), ServiceState::Unknown);
        let mut parts = vec![
            component(Part::Scheduler, "ok", String::new()),
            component(Part::Database, "ok", String::new()),
        ];
        assert!(summary(&parts).ends_with("is running and all its parts are OK."));
        parts[1].state = "slow".to_owned();
        assert!(summary(&parts).ends_with("is running, but: Database is slow."));
    }

    #[test]
    fn default_triggers_parse_and_read_recorded_metrics() {
        for (name, e, r, sev) in DEFAULT_TRIGGERS {
            for text in [e, r] {
                let x = sentinel_state::expr::parse(text).unwrap_or_else(|err| panic!("{name}: {err:?}"));
                for m in x.metrics() {
                    assert!(
                        METRICS.iter().any(|(n, _)| *n == m.metric),
                        "{name}: {}",
                        m.metric
                    );
                }
            }
            assert!(["warning", "high"].contains(sev));
        }
    }
}
