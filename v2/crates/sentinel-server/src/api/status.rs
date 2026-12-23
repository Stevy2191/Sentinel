//! `/api/v2/status`: hosts and services with their current state, one page
//! at a time, and the small graphs. Developer notes:
//! `v2/docs/dev/live-and-lists.md`.

use axum::extract::rejection::QueryRejection;
use axum::extract::{Path, Query, State};
use axum::routing::get;
use axum::{Json, Router};
use sentinel_store::metrics::{self, Resolution};
use sentinel_store::status::{
    self, HOST_STATES, HostSort, HostStatus, Page, SERVICE_STATES, ServiceSort, ServiceStatus,
};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use super::auth::Caller;
use super::{ApiError, AppState};
use crate::access::Scope;

const DEFAULT_LIMIT: i64 = 100;
const MAX_LIMIT: i64 = 500;
/// Series in one small graph.
const MAX_SERIES: i64 = 2;

/// The routes.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/hosts", get(hosts))
        .route("/services", get(services))
        .route("/hosts/{id}/graph", get(host_graph))
        .route("/services/{id}/graph", get(service_graph))
}

/// Ascending or descending.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum Direction {
    /// Ascending; for `state`, worst first.
    Asc,
    /// Descending.
    Desc,
}

/// Which rows.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct StatusParams {
    /// Text to find: names and addresses, and labels of hosts.
    pub q: Option<String>,
    /// States, comma-separated. Hosts: `down`, `unreachable`, `pending`,
    /// `up`, `none` (not checked), `paused`, `disabled`. Services:
    /// `critical`, `warning`, `unknown`, `pending`, `ok`, `paused`,
    /// `disabled`.
    pub state: Option<String>,
    /// Only this folder or site and everything below it.
    pub folder_id: Option<i64>,
    /// Services only: this kind, e.g. `http`.
    pub kind: Option<String>,
    /// Services only: this host's.
    pub host_id: Option<i64>,
    /// Column. Hosts: `state` (default), `name`, `address`, `site`,
    /// `since`. Services: `state` (default), `host`, `name`, `kind`,
    /// `since`, `last_check`.
    pub sort: Option<String>,
    /// `asc` (default; worst state first) or `desc`.
    #[param(inline)]
    pub dir: Option<Direction>,
    /// Rows to return, 1 to 500 (default 100).
    pub limit: Option<i64>,
    /// Rows to skip.
    pub offset: Option<i64>,
}

/// One page of hosts.
#[derive(Debug, Serialize, ToSchema)]
pub struct HostPage {
    /// The page's rows.
    pub items: Vec<HostStatusView>,
    /// How many match in all.
    pub total: i64,
}

/// One page of services.
#[derive(Debug, Serialize, ToSchema)]
pub struct ServicePage {
    /// The page's rows.
    pub items: Vec<ServiceStatusView>,
    /// How many match in all.
    pub total: i64,
}

/// Its site.
#[derive(Debug, Serialize, ToSchema)]
pub struct SiteRef {
    /// Folder id.
    pub id: i64,
    /// Name.
    pub name: String,
}

fn site(id: Option<i64>, name: Option<String>) -> Option<SiteRef> {
    Some(SiteRef { id: id?, name: name? })
}

/// A host and its state now.
#[derive(Debug, Serialize, ToSchema)]
pub struct HostStatusView {
    /// Id.
    pub id: i64,
    /// Name.
    pub name: String,
    /// Primary address.
    pub address: Option<String>,
    /// DNS name.
    pub dns_name: Option<String>,
    /// Folder.
    pub folder_id: i64,
    /// Nearest site at or above that folder.
    pub site: Option<SiteRef>,
    /// `down`, `unreachable`, `pending`, `up`, `none`, `paused` or
    /// `disabled`.
    pub state: String,
    /// The state still has to be confirmed by another check.
    pub soft: bool,
    /// In this state since.
    pub since: Option<String>,
    /// Last checked.
    pub last_check: Option<String>,
    /// What the last check said.
    pub output: String,
    /// Its services that are being checked.
    pub services: ServiceCounts,
    /// Labels as `key:value`.
    pub labels: Vec<String>,
}

/// Services by state.
#[derive(Debug, Serialize, ToSchema)]
pub struct ServiceCounts {
    /// All that are being checked.
    pub total: i64,
    /// Critical.
    pub critical: i64,
    /// Warning.
    pub warning: i64,
    /// Unknown.
    pub unknown: i64,
    /// Not checked yet.
    pub pending: i64,
}

impl From<HostStatus> for HostStatusView {
    fn from(h: HostStatus) -> Self {
        Self {
            id: h.id,
            name: h.name,
            address: h.address,
            dns_name: h.dns_name,
            folder_id: h.folder_id,
            site: site(h.site_id, h.site),
            state: h.state,
            soft: h.soft,
            since: h.since,
            last_check: h.last_check,
            output: h.output,
            services: ServiceCounts {
                total: h.services,
                critical: h.critical,
                warning: h.warning,
                unknown: h.unknown,
                pending: h.pending,
            },
            labels: h.labels,
        }
    }
}

/// A service and its state now.
#[derive(Debug, Serialize, ToSchema)]
pub struct ServiceStatusView {
    /// Id.
    pub id: i64,
    /// Name.
    pub name: String,
    /// Kind, e.g. `http`.
    pub kind: String,
    /// Its host.
    pub host: HostRef,
    /// The host's site.
    pub site: Option<SiteRef>,
    /// `critical`, `warning`, `unknown`, `pending`, `ok`, `paused` or
    /// `disabled`.
    pub state: String,
    /// The state still has to be confirmed by another check.
    pub soft: bool,
    /// In this state since.
    pub since: Option<String>,
    /// Last checked.
    pub last_check: Option<String>,
    /// What the last check said.
    pub output: String,
}

/// A host, briefly.
#[derive(Debug, Serialize, ToSchema)]
pub struct HostRef {
    /// Id.
    pub id: i64,
    /// Name.
    pub name: String,
}

impl From<ServiceStatus> for ServiceStatusView {
    fn from(s: ServiceStatus) -> Self {
        Self {
            id: s.id,
            name: s.name,
            kind: s.kind,
            host: HostRef {
                id: s.host_id,
                name: s.host,
            },
            site: site(s.site_id, s.site),
            state: s.state,
            soft: s.soft,
            since: s.since,
            last_check: s.last_check,
            output: s.output,
        }
    }
}

fn bad(message: String) -> ApiError {
    ApiError::BadRequest(message)
}

/// The scope as the store wants it: `None` is everything.
fn folders(scope: &Scope) -> Option<Vec<i64>> {
    match scope {
        Scope::All => None,
        Scope::Folders { visible, .. } => Some(visible.iter().copied().collect()),
    }
}

impl StatusParams {
    fn states(&self, known: &[&str]) -> Result<Option<Vec<String>>, ApiError> {
        let Some(text) = self.state.as_deref().filter(|s| !s.is_empty()) else {
            return Ok(None);
        };
        let states: Vec<String> = text.split(',').map(|s| s.trim().to_owned()).collect();
        match states.iter().find(|s| !known.contains(&s.as_str())) {
            Some(_) => Err(bad(format!("state must be some of {}.", known.join(", ")))),
            None => Ok(Some(states)),
        }
    }

    fn sort<T: for<'de> Deserialize<'de>>(&self, default: T, known: &str) -> Result<T, ApiError> {
        match &self.sort {
            None => Ok(default),
            Some(s) => serde_json::from_value(serde_json::Value::String(s.clone()))
                .map_err(|_| bad(format!("sort must be one of {known}."))),
        }
    }

    fn page<'a>(
        &'a self,
        scope: Option<&'a [i64]>,
        states: Option<&'a [String]>,
    ) -> Result<Page<'a>, ApiError> {
        let limit = self.limit.unwrap_or(DEFAULT_LIMIT);
        let offset = self.offset.unwrap_or(0);
        if !(1..=MAX_LIMIT).contains(&limit) {
            return Err(bad(format!("limit must be 1 to {MAX_LIMIT}.")));
        }
        if offset < 0 {
            return Err(bad("offset cannot be negative.".to_owned()));
        }
        Ok(Page {
            scope,
            folder_id: self.folder_id,
            search: self.q.as_deref(),
            states,
            kind: self.kind.as_deref().filter(|k| !k.is_empty()),
            host_id: self.host_id,
            desc: self.dir == Some(Direction::Desc),
            limit,
            offset,
        })
    }
}

/// Hosts with their state and their services' states. Always says how many
/// match in all, so a page never looks like everything.
#[utoipa::path(
    get, path = "/api/v2/status/hosts", tag = "status",
    params(StatusParams),
    responses(
        (status = 200, description = "One page of hosts", body = HostPage),
        (status = 400, description = "A parameter is wrong", body = super::ErrorBody),
        (status = 401, description = "Not signed in", body = super::ErrorBody),
    )
)]
pub async fn hosts(
    State(state): State<AppState>,
    caller: Caller,
    params: Result<Query<StatusParams>, QueryRejection>,
) -> Result<Json<HostPage>, ApiError> {
    let Query(p) = params.map_err(|e| bad(e.body_text()))?;
    let scope = folders(&caller.access.scope);
    let states = p.states(HOST_STATES)?;
    let sort = p.sort(HostSort::State, "state, name, address, site, since")?;
    let page = p.page(scope.as_deref(), states.as_deref())?;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let (rows, mut total) = status::hosts(&mut conn, &page, sort)
        .await
        .map_err(ApiError::internal)?;
    if rows.is_empty() && page.offset > 0 {
        // Past the end, no row carries the total.
        let first = Page {
            offset: 0,
            limit: 1,
            ..page
        };
        total = status::hosts(&mut conn, &first, sort)
            .await
            .map_err(ApiError::internal)?
            .1;
    }
    Ok(Json(HostPage {
        items: rows.into_iter().map(Into::into).collect(),
        total,
    }))
}

/// Services with their state, across all hosts or of one.
#[utoipa::path(
    get, path = "/api/v2/status/services", tag = "status",
    params(StatusParams),
    responses(
        (status = 200, description = "One page of services", body = ServicePage),
        (status = 400, description = "A parameter is wrong", body = super::ErrorBody),
        (status = 401, description = "Not signed in", body = super::ErrorBody),
    )
)]
pub async fn services(
    State(state): State<AppState>,
    caller: Caller,
    params: Result<Query<StatusParams>, QueryRejection>,
) -> Result<Json<ServicePage>, ApiError> {
    let Query(p) = params.map_err(|e| bad(e.body_text()))?;
    let scope = folders(&caller.access.scope);
    let states = p.states(SERVICE_STATES)?;
    let sort = p.sort(ServiceSort::State, "state, host, name, kind, since, last_check")?;
    let page = p.page(scope.as_deref(), states.as_deref())?;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let (rows, mut total) = status::services(&mut conn, &page, sort)
        .await
        .map_err(ApiError::internal)?;
    if rows.is_empty() && page.offset > 0 {
        // Past the end, no row carries the total.
        let first = Page {
            offset: 0,
            limit: 1,
            ..page
        };
        total = status::services(&mut conn, &first, sort)
            .await
            .map_err(ApiError::internal)?
            .1;
    }
    Ok(Json(ServicePage {
        items: rows.into_iter().map(Into::into).collect(),
        total,
    }))
}

/// How far back a small graph goes.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct GraphParams {
    /// Hours, 1 to 168 (default 24).
    pub hours: Option<i64>,
}

/// One line of a small graph.
#[derive(Debug, Serialize, ToSchema)]
pub struct GraphSeries {
    /// What it measures.
    pub metric: String,
    /// Which one, when the check measures several.
    pub instance: String,
    /// Unit.
    pub unit: String,
    /// `[seconds since 1970, average]`, oldest first.
    pub points: Vec<(i64, f64)>,
}

/// A check's recent measurements, enough for a small graph.
#[derive(Debug, Serialize, ToSchema)]
pub struct GraphView {
    /// Start, seconds since 1970.
    pub from: i64,
    /// End.
    pub to: i64,
    /// Up to two lines; none when the check measures nothing.
    pub series: Vec<GraphSeries>,
}

fn not_found() -> ApiError {
    ApiError::NotFound("The check was not found.".to_owned())
}

async fn graph(
    state: &AppState,
    caller: &Caller,
    host_id: i64,
    service: &str,
    params: Result<Query<GraphParams>, QueryRejection>,
) -> Result<Json<GraphView>, ApiError> {
    let Query(p) = params.map_err(|e| bad(e.body_text()))?;
    let hours = p.hours.unwrap_or(24);
    if !(1..=168).contains(&hours) {
        return Err(bad("hours must be 1 to 168.".to_owned()));
    }
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    sentinel_store::hosts::get(&mut conn, host_id, false)
        .await
        .map_err(ApiError::internal)?
        .filter(|h| caller.access.scope.sees_folder(h.folder_id))
        .ok_or_else(not_found)?;
    let to = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX));
    let from = to - hours * 3600;
    let resolution = Resolution::for_span(hours * 3600);
    let mut series = Vec::new();
    for s in status::check_series(&mut conn, host_id, service, MAX_SERIES)
        .await
        .map_err(ApiError::internal)?
    {
        let points = metrics::read(&mut conn, s.id, from, to + 1, resolution)
            .await
            .map_err(ApiError::internal)?;
        series.push(GraphSeries {
            metric: s.metric,
            instance: s.instance,
            unit: s.unit,
            points: points.into_iter().map(|b| (b.at, b.avg)).collect(),
        });
    }
    Ok(Json(GraphView { from, to, series }))
}

/// The host check's recent measurements (response time).
#[utoipa::path(
    get, path = "/api/v2/status/hosts/{id}/graph", tag = "status",
    params(("id" = i64, Path, description = "Host id"), GraphParams),
    responses(
        (status = 200, description = "Recent measurements", body = GraphView),
        (status = 401, description = "Not signed in", body = super::ErrorBody),
        (status = 404, description = "No such host", body = super::ErrorBody),
    )
)]
pub async fn host_graph(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
    params: Result<Query<GraphParams>, QueryRejection>,
) -> Result<Json<GraphView>, ApiError> {
    graph(&state, &caller, id, "", params).await
}

/// A service's recent measurements.
#[utoipa::path(
    get, path = "/api/v2/status/services/{id}/graph", tag = "status",
    params(("id" = i64, Path, description = "Service id"), GraphParams),
    responses(
        (status = 200, description = "Recent measurements", body = GraphView),
        (status = 401, description = "Not signed in", body = super::ErrorBody),
        (status = 404, description = "No such service", body = super::ErrorBody),
    )
)]
pub async fn service_graph(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
    params: Result<Query<GraphParams>, QueryRejection>,
) -> Result<Json<GraphView>, ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let service = sentinel_store::services::get(&mut conn, id, false)
        .await
        .map_err(ApiError::internal)?
        .ok_or_else(not_found)?;
    drop(conn);
    graph(&state, &caller, service.host_id, &service.name, params).await
}
