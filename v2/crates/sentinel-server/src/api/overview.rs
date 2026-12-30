//! `GET /api/v2/overview`: the figures of the Overview page in one answer.
//! Everyone gets those of the hosts they can see. Developer notes:
//! `v2/docs/dev/problems.md`.

use std::collections::BTreeMap;

use axum::Json;
use axum::extract::rejection::QueryRejection;
use axum::extract::{Query, State};
use sentinel_store::overview::{self, Reach, Troubled, Uptime};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use super::auth::Caller;
use super::status::{HostRef, folders};
use super::{ApiError, AppState};

const NOISIEST: i64 = 10;
/// Names under each total; the rest is a number.
const NAMED: usize = 3;

/// What the figures are about.
#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
#[serde(default)]
pub struct OverviewParams {
    /// Only this folder or site and everything below it.
    pub folder_id: Option<i64>,
    /// How far back `trend` goes: 24 (default, in steps of an hour), 168
    /// (6 hours) or 720 (a day).
    pub hours: Option<i32>,
}

/// The figures of the Overview page.
#[derive(Debug, Serialize, ToSchema)]
pub struct OverviewView {
    /// Hosts per state, each counted once: `up`, `down`, `unreachable`,
    /// `pending`, `paused`, `disabled`, `downtime` (in downtime now, however
    /// it is) or `affected` (unreachable only because of something in
    /// downtime). Hosts without a check of their own are `ok` or `trouble`,
    /// as their services are, or `none`. Outside services are in `outside`.
    pub hosts: BTreeMap<String, i64>,
    /// Outside services per state, as for `hosts`.
    pub outside: BTreeMap<String, i64>,
    /// Services per state, each counted once: `ok`, `warning`, `critical`,
    /// `unknown`, `pending`, `paused`, `disabled`, `downtime` or `affected`.
    /// The checks of outside services are left out.
    pub services: BTreeMap<String, i64>,
    /// What is in trouble, by name.
    pub trouble: Trouble,
    /// Open problems over time, oldest first; the last step ends now.
    pub trend: Vec<TrendStep>,
    /// What was raised most in the last 7 days, the most first.
    pub noisiest: Vec<NoisyCheck>,
    /// How much of the time hosts were up.
    pub availability: Availability,
}

/// What is in trouble, the worst first.
#[derive(Debug, Serialize, ToSchema)]
pub struct Trouble {
    /// Hosts that are down, unreachable or, without a check of their own, in
    /// trouble.
    pub hosts: TroubleList,
    /// Hosts with services that are not well.
    pub services: TroubleList,
    /// Outside services.
    pub outside: TroubleList,
}

/// The first few, and how many there are.
#[derive(Debug, Serialize, ToSchema)]
pub struct TroubleList {
    /// The worst.
    pub items: Vec<TroubledHost>,
    /// How many there are in all.
    pub total: usize,
}

/// A host in trouble.
#[derive(Debug, Serialize, ToSchema)]
pub struct TroubledHost {
    /// The host.
    pub host: HostRef,
    /// `down` or `unreachable`, or else the worst of its services:
    /// `critical`, `warning` or `unknown`.
    pub state: String,
    /// Its critical services.
    pub critical: i64,
    /// Warning.
    pub warning: i64,
    /// Unknown.
    pub unknown: i64,
    /// Since when (RFC 3339).
    pub since: Option<String>,
    /// How many of its checks this is about: 1 for the host itself, or else
    /// its services that are not well.
    pub checks: i64,
    /// Of those, how many someone acknowledged, or what causes them.
    pub acknowledged: i64,
}

impl TroubledHost {
    /// `services`: about its services, not about the host itself.
    fn new(t: &Troubled, services: bool) -> Self {
        let own = t.own_state.is_some() && !services;
        let worst = if t.critical > 0 {
            "critical"
        } else if t.warning > 0 {
            "warning"
        } else {
            "unknown"
        };
        Self {
            host: HostRef {
                id: t.host_id,
                name: t.host.clone(),
            },
            state: t.own_state.clone().unwrap_or_else(|| worst.to_owned()),
            critical: t.critical,
            warning: t.warning,
            unknown: t.unknown,
            since: t.own_since.clone().or_else(|| t.since.clone()),
            checks: if own {
                1
            } else {
                t.critical + t.warning + t.unknown
            },
            acknowledged: if own { i64::from(t.own_acked) } else { t.acked },
        }
    }

    /// The worst first; of the same kind, what nobody has taken yet.
    fn rank(&self) -> (usize, bool) {
        let states = ["down", "critical", "warning", "unreachable", "unknown"];
        let state = states
            .iter()
            .position(|s| *s == self.state)
            .unwrap_or(states.len());
        (state, self.acknowledged >= self.checks)
    }
}

fn named<'a>(hosts: impl Iterator<Item = &'a Troubled>, services: bool) -> TroubleList {
    let mut items: Vec<_> = hosts.map(|t| TroubledHost::new(t, services)).collect();
    items.sort_by_key(TroubledHost::rank);
    let total = items.len();
    items.truncate(NAMED);
    TroubleList { items, total }
}

impl Trouble {
    fn new(all: &[Troubled]) -> Self {
        let ours = || all.iter().filter(|t| !t.outside);
        Self {
            hosts: named(ours().filter(|t| t.own_state.is_some() || t.by_services), false),
            services: named(ours().filter(|t| t.critical + t.warning + t.unknown > 0), true),
            outside: named(
                all.iter()
                    .filter(|t| t.outside && (t.own_state.is_some() || t.by_services)),
                false,
            ),
        }
    }
}

/// One step of the trend.
#[derive(Debug, Serialize, ToSchema)]
pub struct TrendStep {
    /// Its start (RFC 3339).
    pub at: String,
    /// Problems open at some time in it, per severity, outside downtime.
    pub problems: BTreeMap<String, i64>,
    /// Alerts sent in it.
    pub alerts: i64,
}

/// A check that raised problems.
#[derive(Debug, Serialize, ToSchema)]
pub struct NoisyCheck {
    /// Its host.
    pub host: HostRef,
    /// Service name; empty for the host itself.
    pub service: String,
    /// Trigger name; empty for the check's own state.
    pub trigger: String,
    /// The newest of its problems.
    pub problem_id: i64,
    /// Times raised.
    pub times: i64,
}

/// Availability in groups, by name. Counted are enabled hosts with a host
/// check, from when they were added; outside services are not.
#[derive(Debug, Serialize, ToSchema)]
pub struct Availability {
    /// Per site.
    pub sites: Vec<AvailabilityOf>,
    /// Per choice of the tag group "Category".
    pub categories: Vec<AvailabilityOf>,
}

/// One group's availability.
#[derive(Debug, Serialize, ToSchema)]
pub struct AvailabilityOf {
    /// Its name; null for hosts without a site or category.
    pub name: Option<String>,
    /// Hosts in it.
    pub hosts: i64,
    /// Percent of the last 24 hours its hosts were up.
    pub day_pct: f64,
    /// Percent of the last 30 days its hosts were up.
    pub month_pct: f64,
}

#[derive(Default)]
struct Sum {
    hosts: i64,
    day: (f64, f64),
    month: (f64, f64),
}

fn pct((watched, down): (f64, f64)) -> f64 {
    if watched <= 0.0 {
        return 100.0;
    }
    (100.0 * (1.0 - down / watched)).clamp(0.0, 100.0)
}

/// Sums hosts by group name; the ones without a group come last.
fn grouped<'a>(hosts: &'a [Uptime], name: impl Fn(&'a Uptime) -> Option<&'a str>) -> Vec<AvailabilityOf> {
    let mut sums: BTreeMap<(bool, Option<&str>), Sum> = BTreeMap::new();
    for h in hosts {
        let name = name(h);
        let s = sums.entry((name.is_none(), name)).or_default();
        s.hosts += 1;
        s.day.0 += h.watched_day;
        s.day.1 += h.down_day;
        s.month.0 += h.watched_month;
        s.month.1 += h.down_month;
    }
    sums.into_iter()
        .map(|((_, name), s)| AvailabilityOf {
            name: name.map(str::to_owned),
            hosts: s.hosts,
            day_pct: pct(s.day),
            month_pct: pct(s.month),
        })
        .collect()
}

/// Totals per state, open problems over time, the noisiest checks and
/// availability, for the hosts the caller can see.
#[utoipa::path(
    get, path = "/api/v2/overview", tag = "status",
    params(OverviewParams),
    responses(
        (status = 200, description = "The figures", body = OverviewView),
        (status = 400, description = "A parameter is wrong", body = super::ErrorBody),
    )
)]
pub async fn read(
    State(state): State<AppState>,
    caller: Caller,
    params: Result<Query<OverviewParams>, QueryRejection>,
) -> Result<Json<OverviewView>, ApiError> {
    let Query(p) = params.map_err(|e| ApiError::BadRequest(e.body_text()))?;
    let hours = p.hours.unwrap_or(24);
    let step = match hours {
        24 => 1,
        168 => 6,
        720 => 24,
        _ => return Err(ApiError::BadRequest("hours must be 24, 168 or 720.".to_owned())),
    };
    let scope = folders(&caller.access.scope);
    let reach = Reach {
        scope: scope.as_deref(),
        folder_id: p.folder_id,
    };
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let hosts = overview::hosts(&mut conn, reach, false)
        .await
        .map_err(ApiError::internal)?;
    let outside = overview::hosts(&mut conn, reach, true)
        .await
        .map_err(ApiError::internal)?;
    let services = overview::services(&mut conn, reach)
        .await
        .map_err(ApiError::internal)?;
    let troubled = overview::troubled(&mut conn, reach)
        .await
        .map_err(ApiError::internal)?;
    let mut trend: Vec<TrendStep> = Vec::new();
    for bar in overview::trend(&mut conn, reach, hours, step)
        .await
        .map_err(ApiError::internal)?
    {
        if trend.last().is_none_or(|t| t.at != bar.at) {
            trend.push(TrendStep {
                at: bar.at,
                problems: BTreeMap::new(),
                alerts: 0,
            });
        }
        if let (Some(t), Some(severity)) = (trend.last_mut(), bar.severity) {
            t.problems.insert(severity, bar.problems);
        }
    }
    let alerts = overview::alerts(&mut conn, reach, hours, step)
        .await
        .map_err(ApiError::internal)?;
    for (t, n) in trend.iter_mut().zip(alerts) {
        t.alerts = n;
    }
    let noisiest = overview::noisiest(&mut conn, reach, NOISIEST)
        .await
        .map_err(ApiError::internal)?;
    let uptimes = overview::uptimes(&mut conn, reach)
        .await
        .map_err(ApiError::internal)?;
    let categories = crate::tags::by_built_in(&mut conn, "category")
        .await
        .map_err(ApiError::internal)?;
    Ok(Json(OverviewView {
        hosts: hosts.into_iter().collect(),
        outside: outside.into_iter().collect(),
        services: services.into_iter().collect(),
        trouble: Trouble::new(&troubled),
        trend,
        noisiest: noisiest
            .into_iter()
            .map(|n| NoisyCheck {
                host: HostRef {
                    id: n.host_id,
                    name: n.host,
                },
                service: n.service,
                trigger: n.trigger,
                problem_id: n.problem_id,
                times: n.times,
            })
            .collect(),
        availability: Availability {
            sites: grouped(&uptimes, |h| h.site.as_deref()),
            categories: grouped(&uptimes, |h| categories.get(&h.host_id).map(|c| c.name.as_str())),
        },
    }))
}
