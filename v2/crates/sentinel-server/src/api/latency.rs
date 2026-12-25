//! `/api/v2/latency`: what the latency checks measured (phase 4, F5). They
//! are services of kind `latency`, added and changed through the services
//! API. Developer notes: `v2/docs/dev/latency.md`.

use std::collections::HashMap;

use axum::extract::rejection::QueryRejection;
use axum::extract::{Path, Query, State};
use axum::routing::get;
use axum::{Json, Router};
use sentinel_store::latency::{self, Minute, Target};
use sentinel_store::metrics::Resolution;
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use utoipa::{IntoParams, ToSchema};

use super::auth::Caller;
use super::{ApiError, AppState};
use crate::access::Scope;
use crate::probes::LatencyParams;

/// A little over a year.
const MAX_SPAN: i64 = 400 * 86_400;
/// Single minutes are kept for 30 days unless somebody changes that.
const MINUTES_KEPT: i64 = 29 * 86_400;

/// The routes.
pub fn routes() -> Router<AppState> {
    Router::new().route("/", get(list)).route("/{id}", get(read))
}

/// Which time the list shows.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct LatencyListParams {
    /// How far back, 1 to 9,600 hours (default 24).
    pub hours: Option<i64>,
}

/// Which time to draw.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct LatencyParamsAt {
    /// Start (Unix seconds).
    pub from: i64,
    /// End.
    pub to: i64,
}

/// The pings of a minute, or of a longer piece of time.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct LatencyPoint {
    /// Start (Unix seconds).
    pub at: i64,
    /// Fastest answer (ms); null when there was none.
    pub best: Option<f64>,
    /// Typical answer (ms): half are faster, half slower.
    pub typical: Option<f64>,
    /// Slowest answer (ms).
    pub worst: Option<f64>,
    /// How much the time changes from one ping to the next (ms).
    pub jitter: Option<f64>,
    /// Pings without an answer (%).
    pub lost: Option<f64>,
}

impl From<Minute> for LatencyPoint {
    fn from(m: Minute) -> Self {
        Self {
            at: m.at,
            best: m.best,
            typical: m.typical,
            worst: m.worst,
            jitter: m.jitter,
            lost: m.lost,
        }
    }
}

/// A latency target.
#[derive(Debug, Serialize, ToSchema)]
pub struct LatencyTarget {
    /// Id of the service.
    pub id: i64,
    /// Name.
    pub name: String,
    /// The host it is on.
    pub host_id: i64,
    /// Name of the host.
    pub host: String,
    /// Who is pinged: an address or a DNS name.
    pub address: Option<String>,
    /// The circuit it shows and its site, as in `Fiber A, HQ`; null when there
    /// is none or you may not see it.
    pub circuit: Option<String>,
    /// `enabled`, `disabled` or `paused`.
    pub state: String,
    /// `OK`, `WARNING`, `CRITICAL`, `UNKNOWN`; null before the first minute.
    pub status: Option<String>,
    /// `soft` while it is still being confirmed, then `hard`.
    pub status_type: Option<String>,
    /// What the check said (untrusted text).
    pub output: Option<String>,
    /// Its limits, as they count.
    pub limits: Option<LatencyLimits>,
    /// The latest minute; null when nothing was measured in the last five.
    pub now: Option<LatencyPoint>,
    /// What was measured, the oldest first.
    pub points: Vec<LatencyPoint>,
}

/// When a latency check warns.
#[derive(Debug, Serialize, ToSchema)]
pub struct LatencyLimits {
    /// Typical time for WARNING (ms).
    pub warn_rtt_ms: u64,
    /// Typical time for CRITICAL (ms).
    pub crit_rtt_ms: u64,
    /// Loss for WARNING (%).
    pub warn_loss_pct: u64,
    /// Loss for CRITICAL (%).
    pub crit_loss_pct: u64,
}

/// Latency targets over time.
#[derive(Debug, Serialize, ToSchema)]
pub struct LatencyList {
    /// Start (Unix seconds).
    pub from: i64,
    /// End.
    pub to: i64,
    /// Seconds that a point stands for.
    pub step: i64,
    /// The targets, by name.
    pub targets: Vec<LatencyTarget>,
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

fn step(r: Resolution) -> i64 {
    match r {
        Resolution::Raw => 60,
        Resolution::FiveMinutes => 300,
        Resolution::Hour => 3600,
        Resolution::Day => 86_400,
    }
}

/// For a strip a few hundred pixels wide.
fn coarse(span: i64) -> Resolution {
    match span {
        ..=21_600 => Resolution::Raw,
        21_601..=172_800 => Resolution::FiveMinutes,
        172_801..=2_678_400 => Resolution::Hour,
        _ => Resolution::Day,
    }
}

/// As fine as a whole page can show.
fn fine(from: i64, to: i64, now: i64) -> Resolution {
    match Resolution::for_span(to - from) {
        Resolution::Raw if from < now - MINUTES_KEPT => Resolution::FiveMinutes,
        r => r,
    }
}

async fn views(
    conn: &mut PgConnection,
    caller: &Caller,
    targets: Vec<Target>,
    (from, to): (i64, i64),
    resolution: Resolution,
) -> Result<LatencyList, ApiError> {
    let ids: Vec<i64> = targets.iter().map(|t| t.id).collect();
    let mut points: HashMap<i64, Vec<LatencyPoint>> = HashMap::new();
    for m in latency::read(&mut *conn, &ids, from, to + 1, resolution)
        .await
        .map_err(ApiError::internal)?
    {
        points.entry(m.service_id).or_default().push(m.into());
    }
    let at = now();
    // By time, so the latest minute of each stays.
    let mut latest: HashMap<i64, Minute> =
        latency::read(&mut *conn, &ids, at - 300, at + 60, Resolution::Raw)
            .await
            .map_err(ApiError::internal)?
            .into_iter()
            .map(|m| (m.service_id, m))
            .collect();
    let targets = targets
        .into_iter()
        .map(|t| {
            let params = LatencyParams::parse(&t.params).ok();
            let sees = t
                .circuit_folder
                .is_some_and(|f| caller.access.scope.sees_folder(f));
            LatencyTarget {
                points: points.remove(&t.id).unwrap_or_default(),
                now: latest.remove(&t.id).map(LatencyPoint::from),
                circuit: t
                    .circuit
                    .zip(t.circuit_site)
                    .filter(|_| sees)
                    .map(|(name, site)| format!("{name}, {site}")),
                address: params.as_ref().and_then(|p| p.target.clone()).or(t.host_address),
                limits: params.map(|p| LatencyLimits {
                    warn_rtt_ms: p.warn_rtt_ms,
                    crit_rtt_ms: p.crit_rtt_ms,
                    warn_loss_pct: p.warn_loss_pct,
                    crit_loss_pct: p.crit_loss_pct,
                }),
                id: t.id,
                name: t.name,
                host_id: t.host_id,
                host: t.host,
                state: t.state,
                status: t.status,
                status_type: t.status_type,
                output: t.output,
            }
        })
        .collect();
    Ok(LatencyList {
        from,
        to,
        step: step(resolution),
        targets,
    })
}

fn folders(scope: &Scope) -> Option<Vec<i64>> {
    match scope {
        Scope::All => None,
        Scope::Folders { visible, .. } => Some(visible.iter().copied().collect()),
    }
}

/// Every latency target you may see, with its time and loss.
#[utoipa::path(get, path = "/api/v2/latency", tag = "latency", params(LatencyListParams),
    responses((status = 200, body = LatencyList), (status = 400, body = super::ErrorBody),
              (status = 401, body = super::ErrorBody)))]
pub async fn list(
    State(state): State<AppState>,
    caller: Caller,
    params: Result<Query<LatencyListParams>, QueryRejection>,
) -> Result<Json<LatencyList>, ApiError> {
    let Query(p) = params.map_err(|e| ApiError::BadRequest(e.body_text()))?;
    let hours = p.hours.unwrap_or(24);
    if !(1..=MAX_SPAN / 3600).contains(&hours) {
        return Err(ApiError::BadRequest("hours can be 1 to 9,600.".to_owned()));
    }
    let to = now();
    let from = to - hours * 3600;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let targets = latency::targets(&mut conn, folders(&caller.access.scope).as_deref(), None)
        .await
        .map_err(ApiError::internal)?;
    let list = views(&mut conn, &caller, targets, (from, to), coarse(to - from)).await?;
    Ok(Json(list))
}

/// One latency target over any time.
#[utoipa::path(get, path = "/api/v2/latency/{id}", tag = "latency",
    params(("id" = i64, Path, description = "Id of the service"), LatencyParamsAt),
    responses((status = 200, body = LatencyList, description = "With this one target"),
              (status = 400, body = super::ErrorBody), (status = 401, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody)))]
pub async fn read(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
    params: Result<Query<LatencyParamsAt>, QueryRejection>,
) -> Result<Json<LatencyList>, ApiError> {
    let Query(p) = params.map_err(|e| ApiError::BadRequest(e.body_text()))?;
    // Dates PostgreSQL knows; the difference cannot overflow then.
    if !(0..=32_503_680_000).contains(&p.from) || p.to <= p.from || p.to - p.from > MAX_SPAN {
        return Err(ApiError::BadRequest(
            "from must be before to, at most 400 days apart.".to_owned(),
        ));
    }
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let targets = latency::targets(&mut conn, folders(&caller.access.scope).as_deref(), Some(id))
        .await
        .map_err(ApiError::internal)?;
    if targets.is_empty() {
        return Err(ApiError::NotFound("The latency target was not found.".to_owned()));
    }
    let resolution = fine(p.from, p.to, now());
    let list = views(&mut conn, &caller, targets, (p.from, p.to), resolution).await?;
    Ok(Json(list))
}
