//! `/api/v2/downtimes` (phase 2, C1): plan, change and end scheduled
//! downtime. Everyone who sees one of its hosts sees a downtime; planning
//! and changing one needs `problems.act` on everything it is for. Developer
//! notes: `v2/docs/dev/downtime.md`.

use axum::extract::rejection::QueryRejection;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use sentinel_store::downtimes::Filter;
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use super::auth::Caller;
use super::status::HostRef;
use super::{ApiError, ApiJson, AppState};
use crate::access::Permission;
use crate::downtime::{DowntimeError, DowntimePatch, DowntimeRequest, DowntimeView, Downtimes};

/// The `/api/v2/downtimes` routes.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/", get(list).post(create))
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
    /// Text to find in the reason, the person and what it is for.
    pub q: Option<String>,
    /// Rows to return, 1 to 500 (default 50).
    pub limit: Option<i64>,
    /// Rows to skip.
    pub offset: Option<i64>,
}

/// One page of downtimes.
#[derive(Debug, Serialize, ToSchema)]
pub struct DowntimePage {
    /// What goes on first, then what comes next, then what ended last.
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
    let f = Filter {
        states: states.as_deref(),
        host_id: p.host_id,
        search: p.q.as_deref(),
        ..Filter::default()
    };
    let (items, total) = service(&state, &caller)
        .list(&f, limit, offset)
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
