//! `/api/v2/outside/{host}/route`: the way to an outside service, over time
//! (phase 4, F10). Developer notes: `v2/docs/dev/outside-services.md`.

use axum::Json;
use axum::extract::{Path, Query, State};
use sentinel_store::outside_routes::{self as store, Route};
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use utoipa::{IntoParams, ToSchema};

use super::auth::{Caller, field_error};
use super::hosts::host_error;
use super::status::HostRef;
use super::{ApiError, AppState};
use crate::hosts::Hosts;
use crate::outside::route::{EVERY, RouteChange, RouteStep, changes, real_loss};
use crate::triggers::now;

/// Longest time back (hours): as long as they are kept.
const MOST_HOURS: i64 = 720;
/// Points of a graph.
const POINTS: i64 = 300;
/// Changes in an answer, the latest ones.
const MOST_CHANGES: usize = 100;
/// Routes from so long before teach which routers are usual (seconds).
const BEFORE: i64 = 86_400;

/// How far back.
#[derive(Debug, Deserialize, IntoParams)]
pub struct Span {
    /// Hours, 1 to 720 (24).
    pub hours: Option<i64>,
}

/// The service's end at one moment.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct RoutePoint {
    /// When (Unix seconds).
    pub at: i64,
    /// Id of its route, for `/outside/{host}/route/{id}`.
    pub route: i64,
    /// Fastest answer (ms).
    pub best: Option<f64>,
    /// Typical answer (ms).
    pub typical: Option<f64>,
    /// Slowest answer (ms).
    pub worst: Option<f64>,
    /// Packets without an answer (%); null when nobody can tell.
    pub lost: Option<f64>,
}

/// The way over time.
#[derive(Debug, Serialize, ToSchema)]
pub struct RouteHistory {
    /// The service's host.
    pub host: HostRef,
    /// Sentinel follows the way.
    pub followed: bool,
    /// Why the last try found nothing; empty when it did.
    pub error: String,
    /// The end answered at least once. If not, the points are those of the
    /// last router that answers.
    pub end_answers: bool,
    /// Seconds from one point to the next.
    pub step: i64,
    /// The points, the oldest first. Where one stands for several routes, it
    /// is the worst of them.
    pub points: Vec<RoutePoint>,
    /// Where the way changed, the latest first.
    pub changes: Vec<RouteChange>,
}

/// A step, and what its loss means.
#[derive(Debug, Serialize, ToSchema)]
pub struct ShownStep {
    /// The step.
    #[serde(flatten)]
    pub step: RouteStep,
    /// Its loss goes on to the end, so it is real.
    pub real_loss: bool,
}

/// One way that was found.
#[derive(Debug, Serialize, ToSchema)]
pub struct RouteFound {
    /// Id.
    pub id: i64,
    /// When (Unix seconds).
    pub at: i64,
    /// Where it leads.
    pub address: String,
    /// The end itself answered.
    pub reached: bool,
    /// The steps.
    pub steps: Vec<ShownStep>,
}

/// How bad a point is: the one that stands for several is the worst.
fn badness(p: &RoutePoint) -> (f64, f64) {
    (p.lost.unwrap_or(0.0), p.typical.unwrap_or(0.0))
}

/// The host, when the caller may see it.
async fn seen(state: &AppState, caller: &Caller, host: i64) -> Result<HostRef, ApiError> {
    let host = Hosts::new(state.store.clone())
        .get(&caller.access.scope, host)
        .await
        .map_err(host_error)?;
    Ok(HostRef {
        id: host.id,
        name: host.name,
    })
}

async fn on_the_page(conn: &mut PgConnection, host: i64) -> Result<(bool, String), ApiError> {
    store::state(conn, host)
        .await
        .map_err(ApiError::internal)?
        .ok_or_else(|| ApiError::NotFound("The outside service was not found.".to_owned()))
}

fn steps(route: Route) -> Result<Vec<RouteStep>, ApiError> {
    serde_json::from_value(route.steps).map_err(ApiError::internal)
}

/// How a service was reached over time, and where the way changed.
#[utoipa::path(get, path = "/api/v2/outside/{host}/route", tag = "outside services",
    params(("host" = i64, Path, description = "Id of its host"), Span),
    responses((status = 200, body = RouteHistory), (status = 401, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody), (status = 422, body = super::ErrorBody)))]
pub async fn history(
    State(state): State<AppState>,
    caller: Caller,
    Path(host): Path<i64>,
    Query(span): Query<Span>,
) -> Result<Json<RouteHistory>, ApiError> {
    let hours = span.hours.unwrap_or(24);
    if !(1..=MOST_HOURS).contains(&hours) {
        return Err(field_error("hours", "Use 1 to 720 hours."));
    }
    let shown = seen(&state, &caller, host).await?;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let (followed, error) = on_the_page(&mut conn, host).await?;
    let from = now() - hours * 3600;
    let mut routes = Vec::new();
    let mut reached = Vec::new();
    for r in store::since(&mut conn, host, from - BEFORE)
        .await
        .map_err(ApiError::internal)?
    {
        reached.push(r.reached);
        routes.push((r.id, r.at, steps(r)?));
    }
    drop(conn);
    let mut found = changes(&routes);
    found.retain(|c| c.at >= from);
    found.reverse();
    found.truncate(MOST_CHANGES);

    let first = routes.partition_point(|(_, at, _)| *at < from);
    let end_answers = reached.iter().skip(first).any(|r| *r);
    let step = EVERY.max(hours * 3600 / POINTS);
    let mut points: Vec<RoutePoint> = Vec::new();
    let mut last: Option<(i64, (f64, f64))> = None;
    for ((id, at, steps), reached) in routes.iter().zip(&reached).skip(first) {
        let end = steps.last().filter(|_| *reached || !end_answers);
        let point = RoutePoint {
            at: *at,
            route: *id,
            best: end.and_then(|s| s.best),
            typical: end.and_then(|s| s.typical),
            worst: end.and_then(|s| s.worst),
            lost: end_answers.then(|| end.map_or(100.0, |s| s.lost)),
        };
        let bad = badness(&point);
        let piece = (at - from) / step;
        if let (Some((p, b)), Some(kept)) = (last, points.last_mut())
            && p == piece
        {
            if bad > b {
                *kept = point;
                last = Some((piece, bad));
            }
            continue;
        }
        points.push(point);
        last = Some((piece, bad));
    }
    Ok(Json(RouteHistory {
        host: shown,
        followed,
        error,
        end_answers,
        step,
        points,
        changes: found,
    }))
}

/// One way, step by step.
#[utoipa::path(get, path = "/api/v2/outside/{host}/route/{id}", tag = "outside services",
    params(("host" = i64, Path, description = "Id of its host"), ("id" = i64, Path, description = "Id of the route")),
    responses((status = 200, body = RouteFound), (status = 401, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody)))]
pub async fn one(
    State(state): State<AppState>,
    caller: Caller,
    Path((host, id)): Path<(i64, i64)>,
) -> Result<Json<RouteFound>, ApiError> {
    seen(&state, &caller, host).await?;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    on_the_page(&mut conn, host).await?;
    let route = store::get(&mut conn, host, id)
        .await
        .map_err(ApiError::internal)?
        .ok_or_else(|| ApiError::NotFound("This route is no longer kept.".to_owned()))?;
    let (at, address, reached) = (route.at, route.address.clone(), route.reached);
    let steps = steps(route)?;
    let real: Vec<bool> = (0..steps.len()).map(|i| real_loss(&steps, i, reached)).collect();
    Ok(Json(RouteFound {
        id,
        at,
        address,
        reached,
        steps: steps
            .into_iter()
            .zip(real)
            .map(|(step, real_loss)| ShownStep { step, real_loss })
            .collect(),
    }))
}
