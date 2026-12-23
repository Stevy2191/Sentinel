//! Triggers (task D9b): a trigger expression on a host (optionally shown
//! under one of its services) that opens a problem while it is true and
//! closes it when its recovery expression (or, without one, the
//! expression) says so. Adding, editing and removing them with checks and
//! the audit log; and the evaluator that runs every
//! [`EVALUATE_EVERY`]. Developer notes: `v2/docs/dev/triggers.md`;
//! user-facing: `v2/help/triggers.md`.

use std::collections::{BTreeSet, HashMap};
use std::time::Duration;

use sentinel_state::Severity;
use sentinel_state::expr::{self, Expr, MetricRef, Sample, Source};
use sentinel_store::audit::{self, Actor, Change, ChangeAction, Origin};
use sentinel_store::problems::{self, ProblemKey};
use sentinel_store::triggers::{self as store, NAME_TAKEN, SeriesName, Trigger, TriggerFields, TriggerState};
use sentinel_store::{Store, StoreError, downtimes, hosts};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use utoipa::ToSchema;

use crate::access::Scope;
use crate::probes::ParamErrors;

/// How often every trigger is evaluated.
pub const EVALUATE_EVERY: Duration = Duration::from_secs(30);

/// A trigger as the API shows it.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct TriggerView {
    /// Id.
    pub id: i64,
    /// Host.
    pub host_id: i64,
    /// The service it is shown under; `""` = the host.
    pub service: String,
    /// Name, unique on the host.
    pub name: String,
    /// Opens a problem while true.
    pub expression: String,
    /// Closes the problem when true; `None` = when `expression` is false.
    pub recovery: Option<String>,
    /// `information`, `warning`, `average`, `high` or `disaster`.
    pub severity: String,
    /// Evaluated or not.
    pub enabled: bool,
    /// Its problem may be closed by hand.
    pub manual_close: bool,
    /// The last evaluation; `None` before the first.
    pub status: Option<TriggerStatus>,
}

/// What the evaluator found last.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct TriggerStatus {
    /// Its problem is open.
    pub firing: bool,
    /// The last evaluation could not tell (no data).
    pub unknown: bool,
    /// Firing or not since (RFC 3339, UTC).
    pub since: Option<String>,
    /// Last evaluated (RFC 3339, UTC).
    pub last_eval: String,
    /// What it said.
    pub output: String,
    /// Each function call's value: `[{"call": "avg(cpu_util, 15m)", "value": 93.2}]`.
    #[schema(value_type = Vec<Object>)]
    pub calls: Value,
}

/// A new trigger, or all of a trigger's fields.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct TriggerInput {
    /// The service to show it under (by name); `""` = the host.
    #[serde(default)]
    pub service: String,
    /// Name (1 to 128 characters, unique on the host in any case).
    pub name: String,
    /// The trigger expression (see Help, "Trigger expressions").
    pub expression: String,
    /// Recovery expression (optional).
    #[serde(default)]
    pub recovery: Option<String>,
    /// Severity (default `average`).
    #[serde(default = "average")]
    pub severity: String,
    /// Evaluated (default true).
    #[serde(default = "yes")]
    pub enabled: bool,
    /// Its problem may be closed by hand (default false).
    #[serde(default)]
    pub manual_close: bool,
}

fn average() -> String {
    "average".to_owned()
}

fn yes() -> bool {
    true
}

/// An expression to check while typing.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct CheckRequest {
    /// The service the trigger would be shown under (`""` = the host).
    #[serde(default)]
    pub service: String,
    /// The expression.
    pub expression: String,
}

/// The answer to a check.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct CheckAnswer {
    /// It can be read.
    pub ok: bool,
    /// Where the mistake is (character, 0-based) and what it is.
    pub error: Option<ExprProblem>,
    /// Each metric it reads, and where it was found.
    pub metrics: Vec<MetricFound>,
}

/// An expression mistake.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct ExprProblem {
    /// Character position, 0-based.
    pub at: usize,
    /// What is wrong.
    pub message: String,
}

/// A metric an expression reads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct MetricFound {
    /// As written (`/core-sw-01/if_in_bps[Gi1/0/1]`).
    pub metric: String,
    /// The service whose series it reads (`""` = the host check); `None`
    /// when no such metric has been measured yet.
    pub service: Option<String>,
}

/// Why a trigger change failed.
#[derive(Debug, thiserror::Error)]
pub enum TriggerError {
    /// No such trigger or host (or not in the caller's scope).
    #[error("The trigger was not found.")]
    NotFound,
    /// Fields are wrong.
    #[error("Some fields need attention.")]
    Invalid(ParamErrors),
    /// The host already has a trigger by this name.
    #[error("This host already has a trigger with this name.")]
    NameTaken,
    /// Database failure.
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl From<sqlx::Error> for TriggerError {
    fn from(e: sqlx::Error) -> Self {
        Self::Store(e.into())
    }
}

fn taken(e: StoreError) -> TriggerError {
    if e.unique_violation() == Some(NAME_TAKEN) {
        TriggerError::NameTaken
    } else {
        e.into()
    }
}

fn expr_message(e: &expr::ExprError) -> String {
    format!("{} (at character {}).", e.message.trim_end_matches('.'), e.at + 1)
}

/// The trigger operations.
#[derive(Debug, Clone)]
pub struct Triggers {
    store: Store,
}

impl Triggers {
    /// Over this database.
    pub fn new(store: Store) -> Self {
        Self { store }
    }

    async fn host_in_scope(
        conn: &mut sqlx::PgConnection,
        scope: &Scope,
        host_id: i64,
        lock: bool,
    ) -> Result<(), TriggerError> {
        hosts::get(conn, host_id, lock)
            .await?
            .filter(|h| scope.sees_folder(h.folder_id))
            .map(|_| ())
            .ok_or(TriggerError::NotFound)
    }

    async fn in_scope(
        conn: &mut sqlx::PgConnection,
        scope: &Scope,
        id: i64,
        lock: bool,
    ) -> Result<Trigger, TriggerError> {
        let t = store::get(conn, id, lock).await?.ok_or(TriggerError::NotFound)?;
        Self::host_in_scope(conn, scope, t.host_id, false).await?;
        Ok(t)
    }

    async fn view(conn: &mut sqlx::PgConnection, t: Trigger) -> Result<TriggerView, TriggerError> {
        let status = store::state(conn, t.id).await?.map(|s| TriggerStatus {
            firing: s.firing,
            unknown: s.unknown,
            since: s.since.map(crate::ingest::rfc3339),
            last_eval: crate::ingest::rfc3339(s.last_eval),
            output: s.output,
            calls: s.calls,
        });
        Ok(TriggerView {
            id: t.id,
            host_id: t.host_id,
            service: t.service,
            name: t.name,
            expression: t.expression,
            recovery: t.recovery,
            severity: t.severity,
            enabled: t.enabled,
            manual_close: t.manual_close,
            status,
        })
    }

    /// The host that `id` belongs to (for permission checks).
    pub async fn host_of(&self, id: i64) -> Result<i64, TriggerError> {
        let mut conn = self.store.pool().acquire().await?;
        Ok(store::get(&mut conn, id, false)
            .await?
            .ok_or(TriggerError::NotFound)?
            .host_id)
    }

    /// A host's triggers, by name.
    pub async fn list(&self, scope: &Scope, host_id: i64) -> Result<Vec<TriggerView>, TriggerError> {
        let mut conn = self.store.pool().acquire().await?;
        Self::host_in_scope(&mut conn, scope, host_id, false).await?;
        let mut out = Vec::new();
        for t in store::for_host(&mut conn, host_id).await? {
            out.push(Self::view(&mut conn, t).await?);
        }
        Ok(out)
    }

    /// One trigger.
    pub async fn get(&self, scope: &Scope, id: i64) -> Result<TriggerView, TriggerError> {
        let mut conn = self.store.pool().acquire().await?;
        let t = Self::in_scope(&mut conn, scope, id, false).await?;
        Self::view(&mut conn, t).await
    }

    /// Checks the fields; returns the trimmed name and recovery.
    async fn checked(
        conn: &mut sqlx::PgConnection,
        host_id: i64,
        input: &TriggerInput,
    ) -> Result<(String, Option<String>), TriggerError> {
        let mut e = ParamErrors::new();
        let name = input.name.trim().to_owned();
        if name.is_empty() || name.chars().count() > 128 || name.chars().any(char::is_control) {
            e.insert(
                "name".to_owned(),
                "Enter a name of 1 to 128 characters.".to_owned(),
            );
        }
        if let Err(x) = expr::parse(&input.expression) {
            e.insert("expression".to_owned(), expr_message(&x));
        }
        let recovery = input
            .recovery
            .as_deref()
            .map(str::trim)
            .filter(|r| !r.is_empty())
            .map(str::to_owned);
        if let Some(r) = &recovery
            && let Err(x) = expr::parse(r)
        {
            e.insert("recovery".to_owned(), expr_message(&x));
        }
        if serde_json::from_value::<Severity>(Value::String(input.severity.clone())).is_err() {
            e.insert(
                "severity".to_owned(),
                "Use information, warning, average, high or disaster.".to_owned(),
            );
        }
        if !input.service.is_empty() {
            let known = sentinel_store::services::for_host(conn, host_id)
                .await?
                .iter()
                .any(|s| s.name == input.service);
            if !known {
                e.insert(
                    "service".to_owned(),
                    "This host has no service by that name.".to_owned(),
                );
            }
        }
        if e.is_empty() {
            Ok((name, recovery))
        } else {
            Err(TriggerError::Invalid(e))
        }
    }

    /// Adds a trigger to a host.
    pub async fn create(
        &self,
        scope: &Scope,
        host_id: i64,
        input: &TriggerInput,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<TriggerView, TriggerError> {
        let mut tx = self.store.pool().begin().await?;
        Self::host_in_scope(&mut tx, scope, host_id, true).await?;
        let (name, recovery) = Self::checked(&mut tx, host_id, input).await?;
        let id = store::insert(&mut tx, host_id, &fields(input, &name, recovery.as_deref()))
            .await
            .map_err(taken)?;
        let t = store::get(&mut tx, id, false)
            .await?
            .ok_or(TriggerError::NotFound)?;
        let after = Self::view(&mut tx, t).await?;
        record(
            &mut tx,
            actor,
            origin,
            id,
            ChangeAction::Create,
            None,
            Some(&after),
        )
        .await?;
        tx.commit().await?;
        Ok(after)
    }

    /// Copies a host's triggers to a new host (Clone host), after its
    /// services (`services`: their names). Expressions that name the old
    /// host read the new one.
    pub(crate) async fn copy_in(
        tx: &mut sqlx::PgConnection,
        from: (i64, &str),
        to: i64,
        services: &[&str],
        actor: &Actor,
        origin: &Origin,
    ) -> Result<(), TriggerError> {
        for t in store::for_host(&mut *tx, from.0).await? {
            // Shown under a service that was not copied (Sentinel's parts).
            if !t.service.is_empty() && !services.contains(&t.service.as_str()) {
                continue;
            }
            let own = |e: &str| expr::without_host(e, from.1).unwrap_or_else(|_| e.to_owned());
            let recovery = t.recovery.as_deref().map(own);
            let f = TriggerFields {
                service: &t.service,
                name: &t.name,
                expression: &own(&t.expression),
                recovery: recovery.as_deref(),
                severity: &t.severity,
                enabled: t.enabled,
                manual_close: t.manual_close,
            };
            let id = store::insert(&mut *tx, to, &f).await.map_err(taken)?;
            let copy = store::get(&mut *tx, id, false)
                .await?
                .ok_or(TriggerError::NotFound)?;
            let after = Self::view(&mut *tx, copy).await?;
            record(
                &mut *tx,
                actor,
                origin,
                id,
                ChangeAction::Create,
                None,
                Some(&after),
            )
            .await?;
        }
        Ok(())
    }

    /// Changes a trigger. A rename keeps its problem history. Any other
    /// change (expression, service, turning it off) closes its open
    /// problem ("Trigger changed") and evaluates it afresh.
    pub async fn update(
        &self,
        scope: &Scope,
        id: i64,
        input: &TriggerInput,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<TriggerView, TriggerError> {
        let mut tx = self.store.pool().begin().await?;
        let old = Self::in_scope(&mut tx, scope, id, true).await?;
        let (name, recovery) = Self::checked(&mut tx, old.host_id, input).await?;
        let f = fields(input, &name, recovery.as_deref());
        let before = Self::view(&mut tx, old.clone()).await?;
        store::update(&mut tx, id, &f).await.map_err(taken)?;
        if name != old.name {
            store::rename_problems(&mut tx, old.host_id, &old.service, &old.name, &name).await?;
        }
        let reset = old.service != f.service
            || old.expression != f.expression
            || old.recovery.as_deref() != f.recovery
            || old.enabled != f.enabled;
        if reset {
            let note = if f.enabled {
                "Trigger changed"
            } else {
                "Trigger turned off"
            };
            close(&mut tx, old.host_id, &old.service, &name, note).await?;
            store::clear_state(&mut tx, id).await?;
        }
        let t = store::get(&mut tx, id, false)
            .await?
            .ok_or(TriggerError::NotFound)?;
        let after = Self::view(&mut tx, t).await?;
        record(
            &mut tx,
            actor,
            origin,
            id,
            ChangeAction::Update,
            Some(&before),
            Some(&after),
        )
        .await?;
        tx.commit().await?;
        Ok(after)
    }

    /// Removes a trigger; its open problem closes ("Trigger removed").
    pub async fn delete(
        &self,
        scope: &Scope,
        id: i64,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<(), TriggerError> {
        let mut tx = self.store.pool().begin().await?;
        let t = Self::in_scope(&mut tx, scope, id, true).await?;
        close(&mut tx, t.host_id, &t.service, &t.name, "Trigger removed").await?;
        let before = Self::view(&mut tx, t).await?;
        store::delete(&mut tx, id).await?;
        record(
            &mut tx,
            actor,
            origin,
            id,
            ChangeAction::Delete,
            Some(&before),
            None,
        )
        .await?;
        tx.commit().await?;
        Ok(())
    }

    /// Checks an expression as it is typed: where a mistake is, and where
    /// each metric would be read from.
    pub async fn check(
        &self,
        scope: &Scope,
        host_id: i64,
        req: &CheckRequest,
    ) -> Result<CheckAnswer, TriggerError> {
        let mut conn = self.store.pool().acquire().await?;
        Self::host_in_scope(&mut conn, scope, host_id, false).await?;
        let e = match expr::parse(&req.expression) {
            Ok(e) => e,
            Err(x) => {
                return Ok(CheckAnswer {
                    ok: false,
                    error: Some(ExprProblem {
                        at: x.at,
                        message: x.message,
                    }),
                    metrics: Vec::new(),
                });
            }
        };
        let resolver = Resolver::load(&mut conn, host_id, std::slice::from_ref(&e)).await?;
        let metrics = e
            .metrics()
            .iter()
            .map(|m| MetricFound {
                metric: m.to_string(),
                service: resolver.find(host_id, &req.service, m).map(|s| s.service.clone()),
            })
            .collect();
        Ok(CheckAnswer {
            ok: true,
            error: None,
            metrics,
        })
    }
}

fn fields<'a>(input: &'a TriggerInput, name: &'a str, recovery: Option<&'a str>) -> TriggerFields<'a> {
    TriggerFields {
        service: &input.service,
        name,
        expression: &input.expression,
        recovery,
        severity: &input.severity,
        enabled: input.enabled,
        manual_close: input.manual_close,
    }
}

async fn close(
    conn: &mut sqlx::PgConnection,
    host_id: i64,
    service: &str,
    name: &str,
    note: &str,
) -> Result<(), StoreError> {
    let key = ProblemKey {
        host_id,
        service,
        trigger: name,
    };
    problems::close(conn, &key, now(), note).await?;
    Ok(())
}

async fn record(
    conn: &mut sqlx::PgConnection,
    actor: &Actor,
    origin: &Origin,
    id: i64,
    action: ChangeAction,
    before: Option<&TriggerView>,
    after: Option<&TriggerView>,
) -> Result<(), TriggerError> {
    // The last evaluation is not configuration.
    let clean = |v: &TriggerView| {
        let mut j = json!(v);
        if let Some(o) = j.as_object_mut() {
            o.remove("status");
        }
        j
    };
    audit::record_change(
        conn,
        actor,
        origin,
        &Change {
            object_type: "trigger",
            object_id: &id.to_string(),
            action,
            before: before.map(clean),
            after: after.map(clean),
        },
    )
    .await?;
    Ok(())
}

pub(crate) fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or_default()
}

// ---------------------------------------------------------------------------
// Finding metrics

/// Finds the series behind the metrics of some expressions.
#[derive(Debug, Default)]
pub struct Resolver {
    hosts: HashMap<String, i64>,
    series: HashMap<(i64, String, String), Vec<SeriesName>>,
}

impl Resolver {
    /// Loads the series of `host_id` and of every other host the
    /// expressions name.
    pub async fn load(
        conn: &mut sqlx::PgConnection,
        host_id: i64,
        exprs: &[Expr],
    ) -> Result<Self, StoreError> {
        let names: BTreeSet<String> = exprs
            .iter()
            .flat_map(|e| e.metrics().iter().filter_map(|m| m.host.clone()))
            .collect();
        let names: Vec<String> = names.into_iter().collect();
        let hosts: HashMap<String, i64> = store::host_ids(conn, &names).await?.into_iter().collect();
        let mut ids: Vec<i64> = hosts.values().copied().collect();
        ids.push(host_id);
        Self::with(conn, hosts, &ids).await
    }

    async fn with(
        conn: &mut sqlx::PgConnection,
        hosts: HashMap<String, i64>,
        ids: &[i64],
    ) -> Result<Self, StoreError> {
        let mut series: HashMap<(i64, String, String), Vec<SeriesName>> = HashMap::new();
        for s in store::series_of(conn, ids).await? {
            series
                .entry((s.host_id, s.metric.clone(), s.instance.clone()))
                .or_default()
                .push(s);
        }
        Ok(Self { hosts, series })
    }

    /// The series a metric reads, for a trigger on `host_id` shown under
    /// `service`: that service's own, else the host check's, else the only
    /// service on the host that has it. `None` when there is none, or
    /// several services have it and none is preferred.
    pub fn find(&self, host_id: i64, service: &str, m: &MetricRef) -> Option<&SeriesName> {
        let host = match &m.host {
            Some(name) => *self.hosts.get(&name.to_lowercase())?,
            None => host_id,
        };
        let list = self.series.get(&(host, m.metric.clone(), m.instance.clone()))?;
        let own = m.host.is_none().then_some(service).filter(|s| !s.is_empty());
        own.and_then(|s| list.iter().find(|x| x.service == s))
            .or_else(|| list.iter().find(|x| x.service.is_empty()))
            .or_else(|| (list.len() == 1).then(|| &list[0]))
    }
}

/// A host's open problems that only its host check can close: the check's
/// own, and those of triggers that read its values. As (service, trigger).
pub async fn problems_of_host_check(
    conn: &mut sqlx::PgConnection,
    host_id: i64,
) -> Result<Vec<(String, String)>, StoreError> {
    let mut out = vec![(String::new(), String::new())];
    for t in store::for_host(conn, host_id).await? {
        let key = ProblemKey {
            host_id,
            service: &t.service,
            trigger: &t.name,
        };
        if problems::open_for(conn, &key).await?.is_none() {
            continue;
        }
        let exprs: Vec<Expr> = [Some(t.expression.as_str()), t.recovery.as_deref()]
            .into_iter()
            .flatten()
            .filter_map(|e| expr::parse(e).ok())
            .collect();
        let resolver = Resolver::load(conn, host_id, &exprs).await?;
        let reads_it = exprs.iter().flat_map(|e| e.metrics()).any(|m| {
            resolver
                .find(host_id, &t.service, m)
                .is_some_and(|s| s.host_id == host_id && s.service.is_empty())
        });
        if reads_it {
            out.push((t.service, t.name));
        }
    }
    Ok(out)
}

/// Samples by metric, for evaluating.
#[derive(Debug, Default)]
pub struct Samples(pub HashMap<MetricRef, Vec<Sample>>);

impl Source for Samples {
    fn samples(&self, metric: &MetricRef) -> &[Sample] {
        self.0.get(metric).map_or(&[], Vec::as_slice)
    }
}

/// Loads what `exprs` need to be evaluated at any time from `from` to `to`
/// (Unix seconds; the same for the live evaluator, a period for the
/// tester): each metric's samples in `(from - window, to]`, plus at least
/// the last `#count` up to `from`.
pub async fn load_samples(
    conn: &mut sqlx::PgConnection,
    resolver: &Resolver,
    host_id: i64,
    service: &str,
    exprs: &[&Expr],
    from: i64,
    to: i64,
) -> Result<Samples, StoreError> {
    let mut need: HashMap<MetricRef, (i64, u32)> = HashMap::new();
    for e in exprs {
        for (i, secs, count) in e.needs() {
            let entry = need.entry(e.metrics()[i].clone()).or_default();
            entry.0 = entry.0.max(secs);
            entry.1 = entry.1.max(count);
        }
    }
    let mut out = Samples::default();
    for (m, (secs, count)) in need {
        let Some(s) = resolver.find(host_id, service, &m) else {
            continue;
        };
        let mut rows = store::samples(conn, s.id, from - secs, from, i64::from(count)).await?;
        if to > from {
            rows.extend(store::samples(conn, s.id, from, to, 0).await?);
        }
        out.0.insert(
            m,
            rows.into_iter().map(|(at, value)| Sample { at, value }).collect(),
        );
    }
    Ok(out)
}

/// `avg(cpu_util, 15m) = 93.2; last(load5) = no data`.
pub fn calls_text(calls: &[expr::CallValue]) -> String {
    calls
        .iter()
        .map(|c| match c.value {
            Some(v) => format!("{} = {}", c.call, short(v)),
            None => format!("{} = no data", c.call),
        })
        .collect::<Vec<_>>()
        .join("; ")
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_owned();
    }
    let mut out: String = s.chars().take(max.saturating_sub(3)).collect();
    out.push_str("...");
    out
}

fn short(v: f64) -> String {
    let s = format!("{:.3}", v);
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".to_owned() } else { s.to_owned() }
}

// ---------------------------------------------------------------------------
// The expression tester (D9c)

/// The most days the tester replays.
pub const TEST_MAX_DAYS: u32 = 7;
/// The most evaluations in one replay (one a minute for a week).
pub const TEST_MAX_STEPS: usize = 10_080;
/// The most firing periods listed.
pub const TEST_MAX_PERIODS: usize = 200;

/// A trigger to try against recorded data.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct TestRequest {
    /// The service it would be shown under (`""` = the host).
    #[serde(default)]
    pub service: String,
    /// The expression.
    pub expression: String,
    /// Recovery expression (optional).
    #[serde(default)]
    pub recovery: Option<String>,
    /// How many days back, 1 to 7 (default 7).
    #[serde(default = "seven")]
    pub days: u32,
}

fn seven() -> u32 {
    TEST_MAX_DAYS
}

/// When the trigger would have fired.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct TestAnswer {
    /// Start of the replay (RFC 3339, UTC).
    pub from: String,
    /// End of the replay (now).
    pub to: String,
    /// How many times it was evaluated (at each new sample, at most once
    /// a minute).
    pub evaluations: usize,
    /// How many times a problem would have opened.
    pub times_fired: usize,
    /// Seconds it would have been firing.
    pub firing_seconds: i64,
    /// Seconds it could not tell (no data).
    pub unknown_seconds: i64,
    /// Each firing, oldest first (at most 200; `more` says there were more).
    pub periods: Vec<FiredPeriod>,
    /// More firings than listed.
    pub more: bool,
    /// Each metric, and where it was read from.
    pub metrics: Vec<MetricFound>,
}

/// One time the trigger would have fired.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct FiredPeriod {
    /// Opened (RFC 3339, UTC).
    pub opened: String,
    /// What it saw then.
    pub opened_with: String,
    /// Cleared; `None` = still firing at the end.
    pub cleared: Option<String>,
    /// What cleared it.
    pub cleared_with: Option<String>,
}

/// The evaluation times for a replay: `from`, each sample time in
/// `(from, to]` at most one a minute, and `to`; at most
/// [`TEST_MAX_STEPS`] in all (then evenly thinned, keeping `to`).
pub fn replay_times(data: &Samples, from: i64, to: i64) -> Vec<i64> {
    let mut times: Vec<i64> = data
        .0
        .values()
        .flat_map(|v| v.iter().map(|s| s.at))
        .filter(|t| *t > from && *t <= to)
        .collect();
    times.push(from);
    times.push(to);
    times.sort_unstable();
    let mut out: Vec<i64> = Vec::with_capacity(times.len());
    for t in times {
        if out.last().is_none_or(|l| t - l >= 60) {
            out.push(t);
        }
    }
    if out.last() != Some(&to) {
        out.push(to);
    }
    if out.len() > TEST_MAX_STEPS {
        let step = out.len().div_ceil(TEST_MAX_STEPS);
        let last = to;
        out = out.into_iter().step_by(step).collect();
        if out.last() != Some(&last) {
            out.push(last);
        }
    }
    out
}

/// Replays `e` (and `r`) over `data` at `times`, starting not firing.
pub fn replay(e: &Expr, r: Option<&Expr>, data: &Samples, from: i64, times: &[i64]) -> TestAnswer {
    let mut firing = false;
    let mut out = TestAnswer {
        from: crate::ingest::rfc3339(from),
        to: crate::ingest::rfc3339(times.last().copied().unwrap_or(from)),
        evaluations: times.len(),
        times_fired: 0,
        firing_seconds: 0,
        unknown_seconds: 0,
        periods: Vec::new(),
        more: false,
        metrics: Vec::new(),
    };
    let mut prev = from;
    let mut prev_unknown = false;
    for &at in times {
        let span = at - prev;
        if firing {
            out.firing_seconds += span;
        }
        if prev_unknown {
            out.unknown_seconds += span;
        }
        prev = at;
        let fired = e.eval(data, at);
        let rec = if firing { r.map(|r| r.eval(data, at)) } else { None };
        let d = decide(
            firing,
            fired.truth(),
            r.map(|_| rec.as_ref().and_then(expr::Evaluation::truth)),
        );
        prev_unknown = d == Decision::Unknown;
        match d {
            Decision::Opened => {
                firing = true;
                out.times_fired += 1;
                if out.periods.len() < TEST_MAX_PERIODS {
                    out.periods.push(FiredPeriod {
                        opened: crate::ingest::rfc3339(at),
                        opened_with: calls_text(&fired.calls),
                        cleared: None,
                        cleared_with: None,
                    });
                } else {
                    out.more = true;
                }
            }
            Decision::Closed => {
                firing = false;
                let why = rec.as_ref().map_or(&fired.calls, |x| &x.calls);
                if !out.more
                    && let Some(p) = out.periods.last_mut()
                {
                    p.cleared = Some(crate::ingest::rfc3339(at));
                    p.cleared_with = Some(calls_text(why));
                }
            }
            Decision::Same | Decision::Unknown => {}
        }
    }
    out
}

impl Triggers {
    /// Replays an expression (and recovery expression) over the last
    /// `days` of recorded data on a host.
    pub async fn test(
        &self,
        scope: &Scope,
        host_id: i64,
        req: &TestRequest,
        now: i64,
    ) -> Result<TestAnswer, TriggerError> {
        let mut e = ParamErrors::new();
        let parsed =
            expr::parse(&req.expression).map_err(|x| e.insert("expression".to_owned(), expr_message(&x)));
        let recovery = req
            .recovery
            .as_deref()
            .map(str::trim)
            .filter(|r| !r.is_empty())
            .map(|r| expr::parse(r).map_err(|x| e.insert("recovery".to_owned(), expr_message(&x))))
            .transpose();
        if !(1..=TEST_MAX_DAYS).contains(&req.days) {
            e.insert("days".to_owned(), format!("Use 1 to {TEST_MAX_DAYS} days."));
        }
        let (Ok(ex), Ok(rx)) = (parsed, recovery) else {
            return Err(TriggerError::Invalid(e));
        };
        if !e.is_empty() {
            return Err(TriggerError::Invalid(e));
        }
        let mut conn = self.store.pool().acquire().await?;
        Self::host_in_scope(&mut conn, scope, host_id, false).await?;
        let mut exprs = vec![ex.clone()];
        if let Some(r) = &rx {
            exprs.push(r.clone());
        }
        let resolver = Resolver::load(&mut conn, host_id, &exprs).await?;
        let refs: Vec<&Expr> = exprs.iter().collect();
        let from = now - i64::from(req.days) * 86_400;
        let data = load_samples(&mut conn, &resolver, host_id, &req.service, &refs, from, now).await?;
        let times = replay_times(&data, from, now);
        let mut out = replay(&ex, rx.as_ref(), &data, from, &times);
        let mut seen = BTreeSet::new();
        for x in &exprs {
            for m in x.metrics() {
                if seen.insert(m.to_string()) {
                    out.metrics.push(MetricFound {
                        metric: m.to_string(),
                        service: resolver.find(host_id, &req.service, m).map(|s| s.service.clone()),
                    });
                }
            }
        }
        Ok(out)
    }
}

// ---------------------------------------------------------------------------
// The evaluator

/// What one evaluation decided.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    /// Opened its problem.
    Opened,
    /// Closed its problem.
    Closed,
    /// No change.
    Same,
    /// Could not tell (no data); nothing changed.
    Unknown,
}

/// Opens or closes for one trigger, given the evaluation results. Pure.
/// `firing`: its problem is open now. `fires`: the expression's truth.
/// `recovers`: the recovery expression's truth (when it has one).
pub fn decide(firing: bool, fires: Option<bool>, recovers: Option<Option<bool>>) -> Decision {
    if firing {
        let clear = match recovers {
            Some(r) => r,
            None => fires.map(|f| !f),
        };
        match clear {
            Some(true) => Decision::Closed,
            Some(false) => Decision::Same,
            None => Decision::Unknown,
        }
    } else {
        match fires {
            Some(true) => Decision::Opened,
            Some(false) => Decision::Same,
            None => Decision::Unknown,
        }
    }
}

/// Evaluates every enabled trigger at `at` (Unix seconds). Returns how
/// many opened or closed a problem.
pub async fn evaluate_all(store_: &Store, at: i64) -> Result<usize, StoreError> {
    let mut conn = store_.pool().acquire().await?;
    let due = store::due(&mut conn).await?;
    drop(conn);
    let mut changed = 0;
    for d in due {
        match evaluate_one(store_, &d.trigger, at).await {
            Ok(Decision::Opened | Decision::Closed) => changed += 1,
            Ok(_) => {}
            Err(e) => tracing::warn!(trigger = d.trigger.id, error = %e, "evaluating a trigger failed"),
        }
    }
    Ok(changed)
}

/// Evaluates one trigger at `at` and opens or closes its problem.
pub async fn evaluate_one(store_: &Store, t: &Trigger, at: i64) -> Result<Decision, StoreError> {
    let mut tx = store_.pool().begin().await?;
    let key = ProblemKey {
        host_id: t.host_id,
        service: &t.service,
        trigger: &t.name,
    };
    // Open problems are the truth (a pause may have closed it).
    let problem = problems::open_for(&mut tx, &key).await?;
    let firing = problem.is_some();
    let quiet = downtimes::covered(&mut tx, t.host_id, &t.service, at).await?;
    let old = store::state(&mut tx, t.id).await?;
    let parsed = expr::parse(&t.expression);
    let recovery = t.recovery.as_deref().map(expr::parse).transpose();
    let (e, r) = match (parsed, recovery) {
        (Ok(e), Ok(r)) => (e, r),
        (Err(x), _) | (_, Err(x)) => {
            let s = TriggerState {
                firing,
                unknown: true,
                since: old.as_ref().and_then(|o| o.since),
                last_eval: at,
                output: format!("The expression cannot be read: {}", expr_message(&x)),
                calls: json!([]),
                dismissed: old.as_ref().is_some_and(|o| o.dismissed),
            };
            store::save_state(&mut tx, t.id, &s).await?;
            tx.commit().await?;
            return Ok(Decision::Unknown);
        }
    };
    let mut exprs = vec![e.clone()];
    if let Some(r) = &r {
        exprs.push(r.clone());
    }
    let resolver = Resolver::load(&mut tx, t.host_id, &exprs).await?;
    let refs: Vec<&Expr> = exprs.iter().collect();
    let data = load_samples(&mut tx, &resolver, t.host_id, &t.service, &refs, at, at).await?;
    let fired = e.eval(&data, at);
    let recovered = r.as_ref().map(|r| r.eval(&data, at));
    let was_dismissed = !firing && old.as_ref().is_some_and(|o| o.dismissed);
    let mut decision = decide(
        firing,
        fired.truth(),
        recovered.as_ref().map(expr::Evaluation::truth),
    );
    // Closed by hand and still true: that problem is dealt with.
    if was_dismissed && decision == Decision::Opened {
        decision = Decision::Same;
    }
    let dismissed = was_dismissed && fired.truth() != Some(false);
    let mut calls = fired.calls.clone();
    if let Some(rv) = &recovered {
        calls.extend(rv.calls.iter().cloned());
    }
    let said = format!("{}: {}", t.name, calls_text(&fired.calls));
    let output = truncate(&said, 1_000);
    match decision {
        Decision::Opened => {
            problems::open(&mut tx, &key, &t.severity, &output, at, !quiet, quiet).await?;
        }
        Decision::Closed => {
            let why = match &recovered {
                Some(rv) => format!("Recovered: {}", calls_text(&rv.calls)),
                None => format!("Recovered: {}", calls_text(&fired.calls)),
            };
            problems::close(&mut tx, &key, at, &truncate(&why, 1_000)).await?;
        }
        Decision::Same if firing => {
            // In downtime nobody is told; once it is over they are (#23).
            let told = problem.as_ref().is_some_and(|p| p.announced) || !quiet;
            let held = quiet
                && problem
                    .as_ref()
                    .is_some_and(|p| p.held || p.severity != t.severity);
            problems::update(&mut tx, &key, &t.severity, &output, at, told, held).await?;
        }
        Decision::Same | Decision::Unknown => {}
    }
    let now_firing = match decision {
        Decision::Opened => true,
        Decision::Closed => false,
        _ => firing,
    };
    let since = match (&old, decision) {
        (_, Decision::Opened | Decision::Closed) | (None, _) => Some(at),
        (Some(o), _) if o.firing != now_firing => Some(at),
        (Some(o), _) => o.since,
    };
    let s = TriggerState {
        firing: now_firing,
        unknown: decision == Decision::Unknown,
        since,
        last_eval: at,
        output,
        calls: Value::Array(
            calls
                .iter()
                .map(|c| json!({"call": c.call, "value": c.value}))
                .collect(),
        ),
        dismissed,
    };
    store::save_state(&mut tx, t.id, &s).await?;
    tx.commit().await?;
    Ok(decision)
}

/// Runs the evaluator every [`EVALUATE_EVERY`].
pub fn spawn_evaluator(store_: Store) {
    tokio::spawn(async move {
        let mut every = tokio::time::interval(EVALUATE_EVERY);
        loop {
            every.tick().await;
            let at = now();
            let result = evaluate_all(&store_, at).await;
            crate::health::triggers_ran(at);
            match result {
                Ok(0) => {}
                Ok(n) => tracing::info!(triggers = n, "triggers opened or closed problems"),
                Err(e) => tracing::warn!(error = %e, "evaluating triggers failed"),
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decisions() {
        assert_eq!(decide(false, Some(true), None), Decision::Opened);
        assert_eq!(decide(false, Some(false), None), Decision::Same);
        assert_eq!(decide(false, None, None), Decision::Unknown);
        assert_eq!(decide(true, Some(false), None), Decision::Closed);
        assert_eq!(decide(true, Some(true), None), Decision::Same);
        assert_eq!(decide(true, None, None), Decision::Unknown);
        // With a recovery expression only it closes (hysteresis).
        assert_eq!(decide(true, Some(false), Some(Some(false))), Decision::Same);
        assert_eq!(decide(true, Some(true), Some(Some(true))), Decision::Closed);
        assert_eq!(decide(true, Some(false), Some(None)), Decision::Unknown);
        assert_eq!(decide(false, Some(true), Some(Some(true))), Decision::Opened);
    }

    fn series(points: &[(i64, f64)]) -> Samples {
        let mut s = Samples::default();
        let m = expr::parse("last(cpu) > 0")
            .unwrap_or_else(|e| panic!("{e:?}"))
            .metrics()[0]
            .clone();
        s.0.insert(
            m,
            points.iter().map(|&(at, value)| Sample { at, value }).collect(),
        );
        s
    }

    #[test]
    fn replays() {
        // One sample a minute: 50, 95 x3, 80, 60, 95.
        let vals = [50.0, 95.0, 95.0, 95.0, 80.0, 60.0, 95.0];
        let pts: Vec<(i64, f64)> = vals
            .iter()
            .enumerate()
            .map(|(i, v)| (1000 + 60 * i as i64, *v))
            .collect();
        let data = series(&pts);
        let e = expr::parse("last(cpu) > 90").unwrap_or_else(|e| panic!("{e:?}"));
        let r = expr::parse("last(cpu) < 70").unwrap_or_else(|e| panic!("{e:?}"));
        let times = replay_times(&data, 900, 1360);
        assert_eq!(times, vec![900, 1000, 1060, 1120, 1180, 1240, 1300, 1360]);
        // Without recovery: fires at 1060, clears at 1240 (80), fires again at 1360.
        let a = replay(&e, None, &data, 900, &times);
        assert_eq!(a.times_fired, 2);
        assert_eq!(a.periods[0].cleared, Some(crate::ingest::rfc3339(1240)));
        assert_eq!(a.periods[0].cleared_with.as_deref(), Some("last(cpu) = 80"));
        assert_eq!(a.periods[1].cleared, None);
        assert_eq!(a.firing_seconds, 180);
        assert_eq!(a.unknown_seconds, 100);
        // With recovery below 70: 80 keeps it open, 60 clears it.
        let b = replay(&e, Some(&r), &data, 900, &times);
        assert_eq!(b.times_fired, 2);
        assert_eq!(b.periods[0].cleared, Some(crate::ingest::rfc3339(1300)));
        assert_eq!(b.periods[0].cleared_with.as_deref(), Some("last(cpu) = 60"));
        // Before the first sample it cannot tell.
        let c = replay(&e, None, &data, 0, &[500, 1000]);
        assert_eq!(c.times_fired, 0);
        assert_eq!(c.unknown_seconds, 500);
    }

    #[test]
    fn replay_times_are_thinned() {
        let pts: Vec<(i64, f64)> = (0..30_000).map(|i| (i * 30, 1.0)).collect();
        let data = series(&pts);
        let t = replay_times(&data, -1, 900_000);
        assert!(t.len() <= TEST_MAX_STEPS + 1, "{}", t.len());
        assert_eq!(t.last(), Some(&900_000));
        assert!(t.windows(2).all(|w| w[1] > w[0]));
    }

    #[test]
    fn texts() {
        let calls = vec![
            expr::CallValue {
                call: "avg(cpu_util, 15m)".to_owned(),
                value: Some(93.2_f64),
            },
            expr::CallValue {
                call: "last(load5)".to_owned(),
                value: None,
            },
        ];
        assert_eq!(
            calls_text(&calls),
            "avg(cpu_util, 15m) = 93.2; last(load5) = no data"
        );
        assert_eq!(short(1.0 / 3.0), "0.333");
        assert_eq!(short(100.0), "100");
        assert_eq!(short(-0.0001), "0");
        let e = expr::parse("avg(cpu, 5) > 1")
            .err()
            .unwrap_or_else(|| panic!("parsed"));
        assert!(
            expr_message(&e).ends_with("(at character 11)."),
            "{}",
            expr_message(&e)
        );
    }
}
