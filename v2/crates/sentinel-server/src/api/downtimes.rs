//! `/api/v2/downtimes` (phase 2, C1): plan, change and end scheduled
//! downtime. Everyone who sees one of its hosts sees a downtime; planning
//! and changing one needs `problems.act` on everything it is for. Developer
//! notes: `v2/docs/dev/downtime.md`.

use axum::extract::rejection::QueryRejection;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use sentinel_store::downtimes::Filter;
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use super::auth::Caller;
use super::status::HostRef;
use super::{ApiError, ApiJson, AppState};
use crate::access::Permission;
use crate::downtime::{
    Calendar, DowntimeError, DowntimePatch, DowntimeRequest, DowntimeSummary, DowntimeView, Downtimes,
    SeriesRequest, SeriesView,
};
use crate::problems::parse_time;

/// The `/api/v2/downtimes` routes.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/", get(list).post(create))
        .route("/calendar", get(calendar))
        .route("/summary", get(summary))
        .route("/series", get(list_series).post(create_series))
        .route("/series/{id}", get(read_series).put(update_series))
        .route("/series/{id}/end", post(end_series))
        .route("/series/{id}/days/{day}", put(skip_day))
        .route("/{id}", get(read).patch(update))
        .route("/{id}/hosts", get(places))
        .route("/{id}/end", post(end))
}

fn failed(e: DowntimeError) -> ApiError {
    match e {
        DowntimeError::NotFound => ApiError::NotFound(e.to_string()),
        DowntimeError::Over => ApiError::Conflict(e.to_string()),
        DowntimeError::Forbidden => ApiError::Forbidden,
        DowntimeError::Invalid(fields) => ApiError::Validation(fields),
        DowntimeError::Store(e) => ApiError::internal(e),
    }
}

fn service<'a>(state: &'a AppState, caller: &'a Caller) -> Downtimes<'a> {
    Downtimes {
        store: &state.store,
        access: &caller.access,
        now: crate::health::now(),
    }
}

/// Which downtimes.
#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
#[serde(default)]
pub struct DowntimeParams {
    /// `active`, `upcoming` and/or `ended`, comma-separated; all when left
    /// out.
    pub state: Option<String>,
    /// Only those for this host.
    pub host_id: Option<i64>,
    /// Only those for something in this folder or site or below it.
    pub folder_id: Option<i64>,
    /// Text to find in the reason, the person and what it is for.
    pub q: Option<String>,
    /// `true`: leave out what recurring downtimes are yet to do, for a list
    /// that shows those themselves (`/downtimes/series`).
    pub single: Option<bool>,
    /// Column to sort by: `reason`, `for`, `when` or `by`. Without it what goes on comes first, then what comes next.
    pub sort: Option<String>,
    /// `asc` (default) or `desc`.
    pub dir: Option<String>,
    /// Rows to return, 1 to 500 (default 50).
    pub limit: Option<i64>,
    /// Rows to skip.
    pub offset: Option<i64>,
}

/// One page of downtimes.
#[derive(Debug, Serialize, ToSchema)]
pub struct DowntimePage {
    /// What goes on first, then what comes next, then what ended last, unless
    /// sorted otherwise.
    pub items: Vec<DowntimeView>,
    /// How many match in all.
    pub total: i64,
}

/// A host a downtime is or was for.
#[derive(Debug, Serialize, ToSchema)]
pub struct DowntimePlace {
    /// The host.
    pub host: HostRef,
    /// Only this service; empty for the host with all its services.
    pub service: String,
}

/// Downtimes, 50 at a time.
#[utoipa::path(
    get, path = "/api/v2/downtimes", tag = "downtimes",
    params(DowntimeParams),
    responses(
        (status = 200, description = "One page of downtimes", body = DowntimePage),
        (status = 400, description = "A parameter is wrong", body = super::ErrorBody),
    )
)]
pub async fn list(
    State(state): State<AppState>,
    caller: Caller,
    params: Result<Query<DowntimeParams>, QueryRejection>,
) -> Result<Json<DowntimePage>, ApiError> {
    let bad = |m: &str| ApiError::BadRequest(m.to_owned());
    let Query(p) = params.map_err(|e| bad(&e.body_text()))?;
    let states: Option<Vec<String>> = p
        .state
        .as_deref()
        .filter(|s| !s.is_empty())
        .map(|s| s.split(',').map(|x| x.trim().to_owned()).collect());
    if states
        .iter()
        .flatten()
        .any(|s| !matches!(s.as_str(), "active" | "upcoming" | "ended"))
    {
        return Err(bad("state must be some of active, upcoming, ended."));
    }
    let (limit, offset) = (p.limit.unwrap_or(50), p.offset.unwrap_or(0));
    if !(1..=500).contains(&limit) || offset < 0 {
        return Err(bad("limit must be 1 to 500, and offset 0 or more."));
    }
    let (sort, desc) = super::sorting(
        p.sort.as_deref(),
        p.dir.as_deref(),
        sentinel_store::downtimes::SORTS,
    )?;
    let f = Filter {
        sort,
        desc,
        states: states.as_deref(),
        host_id: p.host_id,
        search: p.q.as_deref(),
        single: p.single.unwrap_or(false),
        ..Filter::default()
    };
    let (items, total) = service(&state, &caller)
        .list(&f, p.folder_id, limit, offset)
        .await
        .map_err(failed)?;
    Ok(Json(DowntimePage { items, total }))
}

/// One downtime.
#[utoipa::path(
    get, path = "/api/v2/downtimes/{id}", tag = "downtimes",
    params(("id" = i64, Path, description = "Downtime id")),
    responses(
        (status = 200, description = "The downtime", body = DowntimeView),
        (status = 404, description = "No such downtime", body = super::ErrorBody),
    )
)]
pub async fn read(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<Json<DowntimeView>, ApiError> {
    service(&state, &caller).get(id).await.map(Json).map_err(failed)
}

/// The hosts and services a downtime is or was for, by name (at most
/// 1,000).
#[utoipa::path(
    get, path = "/api/v2/downtimes/{id}/hosts", tag = "downtimes",
    params(("id" = i64, Path, description = "Downtime id")),
    responses(
        (status = 200, description = "Hosts and services", body = [DowntimePlace]),
        (status = 404, description = "No such downtime", body = super::ErrorBody),
    )
)]
pub async fn places(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<Json<Vec<DowntimePlace>>, ApiError> {
    let rows = service(&state, &caller).places(id).await.map_err(failed)?;
    Ok(Json(
        rows.into_iter()
            .map(|p| DowntimePlace {
                host: HostRef {
                    id: p.host_id,
                    name: p.host,
                },
                service: p.service,
            })
            .collect(),
    ))
}

/// Plans a downtime for hosts, services, folders, tags or host groups.
/// Checks go on meanwhile, but nobody is told of problems. Hosts that join a
/// folder, tag or group later count too.
#[utoipa::path(
    post, path = "/api/v2/downtimes", tag = "downtimes",
    request_body = DowntimeRequest,
    responses(
        (status = 201, description = "The downtime", body = DowntimeView),
        (status = 403, description = "Needs problems.act on everything it is for", body = super::ErrorBody),
        (status = 422, description = "Fields need attention", body = super::ErrorBody),
    )
)]
pub async fn create(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(body): ApiJson<DowntimeRequest>,
) -> Result<(StatusCode, Json<DowntimeView>), ApiError> {
    caller.require(Permission::ProblemsAct)?;
    let d = service(&state, &caller)
        .create(&body, &caller.actor(), &caller.origin())
        .await
        .map_err(failed)?;
    Ok((StatusCode::CREATED, Json(d)))
}

/// Changes a downtime that is not over: its end, reason and what it is for,
/// and its start while it has not begun.
#[utoipa::path(
    patch, path = "/api/v2/downtimes/{id}", tag = "downtimes",
    params(("id" = i64, Path, description = "Downtime id")),
    request_body = DowntimePatch,
    responses(
        (status = 200, description = "The downtime", body = DowntimeView),
        (status = 403, description = "Needs problems.act on everything it is for", body = super::ErrorBody),
        (status = 404, description = "No such downtime", body = super::ErrorBody),
        (status = 409, description = "It is over", body = super::ErrorBody),
        (status = 422, description = "Fields need attention", body = super::ErrorBody),
    )
)]
pub async fn update(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
    ApiJson(body): ApiJson<DowntimePatch>,
) -> Result<Json<DowntimeView>, ApiError> {
    caller.require(Permission::ProblemsAct)?;
    service(&state, &caller)
        .update(id, &body, &caller.actor(), &caller.origin())
        .await
        .map(Json)
        .map_err(failed)
}

/// Ends a downtime now, or cancels one that has not begun. People are told
/// of problems that are still open.
#[utoipa::path(
    post, path = "/api/v2/downtimes/{id}/end", tag = "downtimes",
    params(("id" = i64, Path, description = "Downtime id")),
    responses(
        (status = 200, description = "The downtime", body = DowntimeView),
        (status = 403, description = "Needs problems.act on everything it is for", body = super::ErrorBody),
        (status = 404, description = "No such downtime", body = super::ErrorBody),
        (status = 409, description = "It is over", body = super::ErrorBody),
    )
)]
pub async fn end(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<Json<DowntimeView>, ApiError> {
    caller.require(Permission::ProblemsAct)?;
    service(&state, &caller)
        .end(id, &caller.actor(), &caller.origin())
        .await
        .map(Json)
        .map_err(failed)
}

/// Which recurring downtimes.
#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
#[serde(default)]
pub struct SeriesParams {
    /// `true`: those that do not come back any more, instead of those that
    /// do.
    pub ended: bool,
    /// Only those for something in this folder or site or below it.
    pub folder_id: Option<i64>,
}

/// Recurring downtimes, soonest first. What they made and are about to
/// make are ordinary downtimes (`series_id`).
#[utoipa::path(
    get, path = "/api/v2/downtimes/series", tag = "downtimes",
    params(SeriesParams),
    responses((status = 200, description = "Recurring downtimes", body = [SeriesView]))
)]
pub async fn list_series(
    State(state): State<AppState>,
    caller: Caller,
    params: Result<Query<SeriesParams>, QueryRejection>,
) -> Result<Json<Vec<SeriesView>>, ApiError> {
    let Query(p) = params.map_err(|e| ApiError::BadRequest(e.body_text()))?;
    service(&state, &caller)
        .series(p.ended, p.folder_id)
        .await
        .map(Json)
        .map_err(failed)
}

/// One recurring downtime.
#[utoipa::path(
    get, path = "/api/v2/downtimes/series/{id}", tag = "downtimes",
    params(("id" = i64, Path, description = "Recurring downtime id")),
    responses(
        (status = 200, description = "The recurring downtime", body = SeriesView),
        (status = 404, description = "No such recurring downtime", body = super::ErrorBody),
    )
)]
pub async fn read_series(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<Json<SeriesView>, ApiError> {
    service(&state, &caller)
        .one_series(id)
        .await
        .map(Json)
        .map_err(failed)
}

/// Plans a downtime that comes back every day, every week, or every month
/// on a day of the week, at local times in a time zone.
#[utoipa::path(
    post, path = "/api/v2/downtimes/series", tag = "downtimes",
    request_body = SeriesRequest,
    responses(
        (status = 201, description = "The recurring downtime", body = SeriesView),
        (status = 403, description = "Needs problems.act on everything it is for", body = super::ErrorBody),
        (status = 422, description = "Fields need attention", body = super::ErrorBody),
    )
)]
pub async fn create_series(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(body): ApiJson<SeriesRequest>,
) -> Result<(StatusCode, Json<SeriesView>), ApiError> {
    caller.require(Permission::ProblemsAct)?;
    let s = service(&state, &caller)
        .create_series(&body, &caller.actor(), &caller.origin())
        .await
        .map_err(failed)?;
    Ok((StatusCode::CREATED, Json(s)))
}

/// Changes a recurring downtime from its next time on. One that goes on now
/// stays as it is (change that one itself), skipped days stay skipped, and
/// changes made to single ones that have not begun are lost.
#[utoipa::path(
    put, path = "/api/v2/downtimes/series/{id}", tag = "downtimes",
    params(("id" = i64, Path, description = "Recurring downtime id")),
    request_body = SeriesRequest,
    responses(
        (status = 200, description = "The recurring downtime", body = SeriesView),
        (status = 403, description = "Needs problems.act on everything it is for", body = super::ErrorBody),
        (status = 404, description = "No such recurring downtime", body = super::ErrorBody),
        (status = 409, description = "It has ended", body = super::ErrorBody),
        (status = 422, description = "Fields need attention", body = super::ErrorBody),
    )
)]
pub async fn update_series(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
    ApiJson(body): ApiJson<SeriesRequest>,
) -> Result<Json<SeriesView>, ApiError> {
    caller.require(Permission::ProblemsAct)?;
    service(&state, &caller)
        .update_series(id, &body, &caller.actor(), &caller.origin())
        .await
        .map(Json)
        .map_err(failed)
}

/// Ends a recurring downtime: it does not come back. One that goes on now
/// stays until its end, or until it is ended by itself.
#[utoipa::path(
    post, path = "/api/v2/downtimes/series/{id}/end", tag = "downtimes",
    params(("id" = i64, Path, description = "Recurring downtime id")),
    responses(
        (status = 200, description = "The recurring downtime", body = SeriesView),
        (status = 403, description = "Needs problems.act on everything it is for", body = super::ErrorBody),
        (status = 404, description = "No such recurring downtime", body = super::ErrorBody),
        (status = 409, description = "It has ended", body = super::ErrorBody),
    )
)]
pub async fn end_series(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<Json<SeriesView>, ApiError> {
    caller.require(Permission::ProblemsAct)?;
    service(&state, &caller)
        .end_series(id, &caller.actor(), &caller.origin())
        .await
        .map(Json)
        .map_err(failed)
}

/// Whether a day of a recurring downtime is skipped.
#[derive(Debug, Deserialize, ToSchema)]
pub struct SkipRequest {
    /// `true`: not on this day; `false`: on this day after all.
    pub skipped: bool,
}

/// Skips one day of a recurring downtime, or takes that back.
#[utoipa::path(
    put, path = "/api/v2/downtimes/series/{id}/days/{day}", tag = "downtimes",
    params(("id" = i64, Path, description = "Recurring downtime id"),
           ("day" = String, Path, description = "The day it begins, `YYYY-MM-DD`, in its time zone")),
    request_body = SkipRequest,
    responses(
        (status = 200, description = "The recurring downtime", body = SeriesView),
        (status = 403, description = "Needs problems.act on everything it is for", body = super::ErrorBody),
        (status = 404, description = "No such recurring downtime", body = super::ErrorBody),
        (status = 409, description = "It has ended", body = super::ErrorBody),
        (status = 422, description = "Not a day it comes back on, or it has begun", body = super::ErrorBody),
    )
)]
pub async fn skip_day(
    State(state): State<AppState>,
    caller: Caller,
    Path((id, day)): Path<(i64, String)>,
    ApiJson(body): ApiJson<SkipRequest>,
) -> Result<Json<SeriesView>, ApiError> {
    caller.require(Permission::ProblemsAct)?;
    service(&state, &caller)
        .skip_day(id, &day, body.skipped, &caller.actor(), &caller.origin())
        .await
        .map(Json)
        .map_err(failed)
}

/// Which part of the calendar.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct CalendarParams {
    /// From (RFC 3339).
    pub from: String,
    /// To, at most 100 days later.
    pub to: String,
}

/// Downtimes between two moments, past and to come, with every time that
/// recurring ones come back.
#[utoipa::path(
    get, path = "/api/v2/downtimes/calendar", tag = "downtimes",
    params(CalendarParams),
    responses(
        (status = 200, description = "Downtimes by when they begin", body = Calendar),
        (status = 400, description = "A parameter is wrong", body = super::ErrorBody),
        (status = 422, description = "Too long, or the wrong way round", body = super::ErrorBody),
    )
)]
pub async fn calendar(
    State(state): State<AppState>,
    caller: Caller,
    params: Result<Query<CalendarParams>, QueryRejection>,
) -> Result<Json<Calendar>, ApiError> {
    let Query(p) = params.map_err(|e| ApiError::BadRequest(e.body_text()))?;
    let (Some(from), Some(to)) = (parse_time(&p.from), parse_time(&p.to)) else {
        return Err(ApiError::BadRequest(
            "from and to must be times such as 2027-01-01T00:00:00Z.".to_owned(),
        ));
    };
    service(&state, &caller)
        .calendar(from, to)
        .await
        .map(Json)
        .map_err(failed)
}

/// How far back to sum up.
#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
#[serde(default)]
pub struct SummaryParams {
    /// Days, 1 to 366 (default 30).
    pub days: Option<i64>,
}

/// How many downtimes there were lately, and what they held back.
#[utoipa::path(
    get, path = "/api/v2/downtimes/summary", tag = "downtimes",
    params(SummaryParams),
    responses(
        (status = 200, description = "Counts", body = DowntimeSummary),
        (status = 400, description = "A parameter is wrong", body = super::ErrorBody),
    )
)]
pub async fn summary(
    State(state): State<AppState>,
    caller: Caller,
    params: Result<Query<SummaryParams>, QueryRejection>,
) -> Result<Json<DowntimeSummary>, ApiError> {
    let Query(p) = params.map_err(|e| ApiError::BadRequest(e.body_text()))?;
    let days = p.days.unwrap_or(30);
    if !(1..=366).contains(&days) {
        return Err(ApiError::BadRequest("days must be 1 to 366.".to_owned()));
    }
    service(&state, &caller)
        .summary(days)
        .await
        .map(Json)
        .map_err(failed)
}
