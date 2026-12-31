//! `/api/v2/status`: hosts and services with their current state, one page
//! at a time, and the small graphs. Developer notes:
//! `v2/docs/dev/live-and-lists.md`.

use std::collections::{BTreeMap, HashMap};

use axum::extract::rejection::QueryRejection;
use axum::extract::{Path, Query, State};
use axum::response::Response;
use axum::routing::get;
use axum::{Json, Router};
use sentinel_store::metrics::{self, Resolution};
use sentinel_store::status::{
    self, Group, HOST_STATES, HostSort, HostStatus, Page, SERVICE_STATES, ServiceSort, ServiceStatus,
};
use sentinel_store::uptime;
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use utoipa::{IntoParams, ToSchema};

use super::auth::Caller;
use super::{ApiError, AppState};
use crate::access::Scope;
use crate::agents::silence;
use crate::csv::Csv;
use crate::tags::HostTagView;

const DEFAULT_LIMIT: i64 = 100;
const MAX_LIMIT: i64 = 500;
/// Series in one small graph.
const MAX_SERIES: i64 = 2;

/// The routes.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/hosts", get(hosts))
        .route("/hosts.csv", get(hosts_csv))
        .route("/host-kinds", get(host_kinds))
        .route("/services.csv", get(services_csv))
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
    /// Only hosts with these tags: ids of tag choices, comma-separated.
    /// Choices of the same group are alternatives; different groups must
    /// all match.
    pub tag: Option<String>,
    /// Keep rows together by `site` or `kind`, or services also by `host`.
    #[param(value_type = Option<String>)]
    pub group: Option<Group>,
    /// Only this kind. Services: such as `http`. Hosts: one of
    /// `/status/host-kinds`, such as `Server`.
    pub kind: Option<String>,
    /// Only this host; for services, only its services.
    pub host_id: Option<i64>,
    /// Services only: this one.
    pub service_id: Option<i64>,
    /// `false` leaves out outside services (for services, their checks);
    /// `true` leaves out everything else. Without it, both are there.
    pub outside: Option<bool>,
    /// Hosts only: `true` leaves out all but those that run at another site
    /// than their own, `false` those.
    pub away: Option<bool>,
    /// Hosts only: `true` adds each host's last 24 hours (`day`).
    pub day: Option<bool>,
    /// Column. Hosts: `state` (default), `name`, `address`, `site`,
    /// `kind`, `since`. Services: `state` (default), `host`, `name`, `kind`,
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
    /// What it is, in a word or two: its Role tag, or what it was added as.
    pub kind: String,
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
    /// The site it runs at, when that is not its own.
    pub runs_at: Option<SiteRef>,
    /// It is the Sentinel server itself.
    pub is_sentinel: bool,
    /// It is an outside service.
    pub outside: bool,
    /// In downtime now: checks go on, nobody is told.
    pub in_downtime: bool,
    /// People are told about its problems; `false`: it is only checked.
    pub alerts: bool,
    /// Tags people set on it or on a folder above it. Defaults and what
    /// Sentinel filled in are left out; `/hosts/{id}/tags` has everything.
    pub tags: Vec<HostTagView>,
    /// Labels as `key:value`.
    pub labels: Vec<String>,
    /// The device's own web page.
    pub web_link: Option<String>,
    /// With `day=true`: its last 24 hours. Null when nothing tells whether it
    /// is up, for a disabled host and for Sentinel itself.
    pub day: Option<DayView>,
    /// With `group`: how many match in this row's group.
    pub group_total: Option<i64>,
}

/// A host's last 24 hours. It was up whenever no stretch says otherwise.
#[derive(Debug, Serialize, ToSchema)]
pub struct DayView {
    /// Where they begin (Unix seconds).
    pub from: i64,
    /// Now (Unix seconds).
    pub to: i64,
    /// Percent of the time it was watched that it was not down, as on the
    /// Overview page. Null when it was not watched at all.
    pub up_pct: Option<f64>,
    /// When it was not simply up, the oldest first.
    pub stretches: Vec<StretchView>,
}

/// A stretch of a day.
#[derive(Debug, Serialize, ToSchema)]
pub struct StretchView {
    /// `down`, `unreachable` (behind something that was down), `planned`
    /// (downtime, however it was), `paused` or `unwatched` (not added yet).
    pub state: String,
    /// When it began (Unix seconds).
    pub from: i64,
    /// When it ended; now, if it has not.
    pub to: i64,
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
            kind: h.kind,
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
            runs_at: site(h.runs_at_id, h.runs_at),
            is_sentinel: h.is_sentinel,
            outside: h.outside,
            in_downtime: h.in_downtime,
            alerts: h.alerts,
            tags: Vec::new(),
            labels: h.labels,
            web_link: None,
            day: None,
            group_total: h.group_total,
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
    /// Sentinel adds and removes it: nobody edits or deletes it.
    pub automatic: bool,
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
    /// It or its host is in downtime now: checks go on, nobody is told.
    pub in_downtime: bool,
    /// With `group`: how many match in this row's group.
    pub group_total: Option<i64>,
}

/// A host, briefly.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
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
            automatic: match s.kind.as_str() {
                "date" | "group" | "moved" | "config" => true,
                "agent" => s.part.as_deref() == Some(silence::PART),
                _ => false,
            },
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
            in_downtime: s.in_downtime,
            group_total: s.group_total,
        }
    }
}

fn bad(message: String) -> ApiError {
    ApiError::BadRequest(message)
}

/// The scope as the store wants it: `None` is everything.
pub(super) fn folders(scope: &Scope) -> Option<Vec<i64>> {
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

    fn limits(&self) -> Result<(i64, i64), ApiError> {
        let limit = self.limit.unwrap_or(DEFAULT_LIMIT);
        let offset = self.offset.unwrap_or(0);
        if !(1..=MAX_LIMIT).contains(&limit) {
            return Err(bad(format!("limit must be 1 to {MAX_LIMIT}.")));
        }
        if offset < 0 {
            return Err(bad("offset cannot be negative.".to_owned()));
        }
        Ok((limit, offset))
    }

    fn page(&self, (limit, offset): (i64, i64)) -> Page<'_> {
        Page {
            folder_id: self.folder_id,
            search: self.q.as_deref(),
            kind: self.kind.as_deref().filter(|k| !k.is_empty()),
            host_id: self.host_id,
            service_id: self.service_id,
            outside: self.outside,
            away: self.away,
            group: self.group,
            desc: self.dir == Some(Direction::Desc),
            limit,
            offset,
            ..Page::default()
        }
    }
}

/// The ids in a `tag` parameter.
pub(super) fn ids(tag: Option<&str>) -> Result<Vec<i64>, ApiError> {
    let ids: Option<Vec<i64>> = tag
        .iter()
        .flat_map(|t| t.split(','))
        .filter(|t| !t.is_empty())
        .map(|t| t.trim().parse().ok())
        .collect();
    ids.filter(|v| v.len() <= 100)
        .ok_or_else(|| bad("tag must be ids of tag choices.".to_owned()))
}

/// The hosts `tag` comes down to.
async fn tagged(conn: &mut PgConnection, p: &StatusParams) -> Result<Option<Vec<i64>>, ApiError> {
    let choices = ids(p.tag.as_deref())?;
    if choices.is_empty() {
        return Ok(None);
    }
    crate::tags::hosts_with(conn, &choices)
        .await
        .map(Some)
        .map_err(ApiError::internal)
}

async fn find_hosts(
    conn: &mut PgConnection,
    caller: &Caller,
    p: &StatusParams,
    limits: (i64, i64),
) -> Result<(Vec<HostStatus>, i64), ApiError> {
    let scope = folders(&caller.access.scope);
    let states = p.states(HOST_STATES)?;
    let sort = p.sort(HostSort::State, "state, name, address, site, kind, since")?;
    let tagged = tagged(conn, p).await?;
    let kinds = crate::tags::kinds(conn).await.map_err(ApiError::internal)?;
    let page = Page {
        scope: scope.as_deref(),
        states: states.as_deref(),
        hosts: tagged.as_deref(),
        kinds: Some(&kinds),
        ..p.page(limits)
    };
    let (rows, total) = status::hosts(conn, &page, sort)
        .await
        .map_err(ApiError::internal)?;
    if rows.is_empty() && page.offset > 0 {
        // Past the end, no row carries the total.
        let first = Page {
            offset: 0,
            limit: 1,
            ..page
        };
        let (_, total) = status::hosts(conn, &first, sort)
            .await
            .map_err(ApiError::internal)?;
        return Ok((rows, total));
    }
    Ok((rows, total))
}

/// The tags of each of these hosts.
async fn tags_of(
    conn: &mut PgConnection,
    rows: &[HostStatus],
) -> Result<HashMap<i64, Vec<HostTagView>>, ApiError> {
    if rows.is_empty() {
        return Ok(HashMap::new());
    }
    let hosts: Vec<_> = rows.iter().map(|h| (h.id, h.folder_id)).collect();
    crate::tags::listed(conn, &hosts)
        .await
        .map_err(ApiError::internal)
}

async fn find_services(
    conn: &mut PgConnection,
    caller: &Caller,
    p: &StatusParams,
    limits: (i64, i64),
) -> Result<(Vec<ServiceStatus>, i64), ApiError> {
    let scope = folders(&caller.access.scope);
    let states = p.states(SERVICE_STATES)?;
    let sort = p.sort(ServiceSort::State, "state, host, name, kind, since, last_check")?;
    let tagged = tagged(conn, p).await?;
    let page = Page {
        scope: scope.as_deref(),
        states: states.as_deref(),
        hosts: tagged.as_deref(),
        ..p.page(limits)
    };
    let (rows, total) = status::services(conn, &page, sort)
        .await
        .map_err(ApiError::internal)?;
    if rows.is_empty() && page.offset > 0 {
        let first = Page {
            offset: 0,
            limit: 1,
            ..page
        };
        let (_, total) = status::services(conn, &first, sort)
            .await
            .map_err(ApiError::internal)?;
        return Ok((rows, total));
    }
    Ok((rows, total))
}

/// The last 24 hours of each of these hosts.
async fn days(conn: &mut PgConnection, hosts: &[i64]) -> Result<HashMap<i64, DayView>, ApiError> {
    let mut out: HashMap<i64, DayView> = HashMap::new();
    for s in uptime::last_day(conn, hosts).await.map_err(ApiError::internal)? {
        let day = out.entry(s.host_id).or_insert_with(|| DayView {
            from: s.now - 86_400,
            to: s.now,
            up_pct: (s.watched > 0.0).then(|| (100.0 * (1.0 - s.down / s.watched)).clamp(0.0, 100.0)),
            stretches: Vec::new(),
        });
        if let (Some(state), Some(starts), Some(ends)) = (s.state, s.starts, s.ends) {
            #[expect(clippy::cast_possible_truncation, reason = "Unix seconds of the last day")]
            day.stretches.push(StretchView {
                state,
                from: starts.round() as i64,
                to: ends.round() as i64,
            });
        }
    }
    Ok(out)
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
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let (rows, total) = find_hosts(&mut conn, &caller, &p, p.limits()?).await?;
    let hosts: Vec<_> = rows
        .iter()
        .map(|h| (h.id, h.address.clone(), h.dns_name.clone()))
        .collect();
    let mut links = if hosts.is_empty() {
        BTreeMap::default()
    } else {
        let eval = crate::rules::Evaluator::load(&mut conn)
            .await
            .map_err(ApiError::internal)?;
        crate::rules::web_links(&eval, &hosts)
    };
    let mut tags = tags_of(&mut conn, &rows).await?;
    let mut days = if p.day == Some(true) {
        days(&mut conn, &rows.iter().map(|h| h.id).collect::<Vec<_>>()).await?
    } else {
        HashMap::new()
    };
    let mut items: Vec<HostStatusView> = rows.into_iter().map(Into::into).collect();
    for h in &mut items {
        h.day = days.remove(&h.id);
        h.web_link = links.remove(&h.id);
        h.tags = tags.remove(&h.id).unwrap_or_default();
    }
    Ok(Json(HostPage { items, total }))
}

/// Which hosts to count.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct HostKindParams {
    /// `false` leaves out outside services, `true` everything else.
    pub outside: Option<bool>,
}

/// A kind of host.
#[derive(Debug, Serialize, ToSchema)]
pub struct HostKindCount {
    /// Its name, such as `Server`.
    pub name: String,
    /// How many hosts are of this kind.
    pub hosts: i64,
}

/// The kinds of hosts there are, by name.
#[utoipa::path(
    get, path = "/api/v2/status/host-kinds", tag = "status",
    params(HostKindParams),
    responses(
        (status = 200, description = "Every kind that a host has", body = Vec<HostKindCount>),
        (status = 400, description = "A parameter is wrong", body = super::ErrorBody),
        (status = 401, description = "Not signed in", body = super::ErrorBody),
    )
)]
pub async fn host_kinds(
    State(state): State<AppState>,
    caller: Caller,
    params: Result<Query<HostKindParams>, QueryRejection>,
) -> Result<Json<Vec<HostKindCount>>, ApiError> {
    let Query(p) = params.map_err(|e| bad(e.body_text()))?;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let scope = folders(&caller.access.scope);
    let kinds = crate::tags::kinds(&mut conn).await.map_err(ApiError::internal)?;
    let page = Page {
        scope: scope.as_deref(),
        outside: p.outside,
        kinds: Some(&kinds),
        ..Page::default()
    };
    let rows = status::host_kinds(&mut conn, &page)
        .await
        .map_err(ApiError::internal)?;
    Ok(Json(
        rows.into_iter()
            .map(|(name, hosts)| HostKindCount { name, hosts })
            .collect(),
    ))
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
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let (rows, total) = find_services(&mut conn, &caller, &p, p.limits()?).await?;
    Ok(Json(ServicePage {
        items: rows.into_iter().map(Into::into).collect(),
        total,
    }))
}

/// The most rows in one download.
const MAX_EXPORT: i64 = 100_000;

/// All matching hosts as a CSV file, not only one page.
#[utoipa::path(
    get, path = "/api/v2/status/hosts.csv", tag = "status",
    params(StatusParams),
    responses(
        (status = 200, description = "A CSV file (UTF-8, with a header line)", body = String, content_type = "text/csv"),
        (status = 400, description = "A parameter is wrong", body = super::ErrorBody),
        (status = 401, description = "Not signed in", body = super::ErrorBody),
    )
)]
pub async fn hosts_csv(
    State(state): State<AppState>,
    caller: Caller,
    params: Result<Query<StatusParams>, QueryRejection>,
) -> Result<Response, ApiError> {
    let Query(p) = params.map_err(|e| bad(e.body_text()))?;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let (rows, _) = find_hosts(&mut conn, &caller, &p, (MAX_EXPORT, 0)).await?;
    let mut csv = Csv::new(&[
        "Host",
        "State",
        "Kind",
        "Address",
        "DNS name",
        "Site",
        "Services",
        "Critical",
        "Warning",
        "Unknown",
        "Pending",
        "Since",
        "Last check",
        "Output",
        "Labels",
        "Tags",
        "Custom fields",
    ]);
    let tags = tags_of(&mut conn, &rows).await?;
    let ids: Vec<i64> = rows.iter().map(|h| h.id).collect();
    let mut fields: HashMap<i64, Vec<String>> = HashMap::new();
    for (host, field, value) in sentinel_store::custom_fields::shown_values(&mut conn, &ids)
        .await
        .map_err(ApiError::internal)?
    {
        fields.entry(host).or_default().push(format!("{field}: {value}"));
    }
    for h in &rows {
        let tags: Vec<String> = tags
            .get(&h.id)
            .into_iter()
            .flatten()
            .map(|t| format!("{}: {}", t.group, t.choice.as_deref().unwrap_or_default()))
            .collect();
        csv.row(&[
            &h.name,
            &h.state,
            &h.kind,
            h.address.as_deref().unwrap_or_default(),
            h.dns_name.as_deref().unwrap_or_default(),
            h.site.as_deref().unwrap_or_default(),
            &h.services.to_string(),
            &h.critical.to_string(),
            &h.warning.to_string(),
            &h.unknown.to_string(),
            &h.pending.to_string(),
            h.since.as_deref().unwrap_or_default(),
            h.last_check.as_deref().unwrap_or_default(),
            &h.output,
            &h.labels.join(" "),
            &tags.join("; "),
            &fields.remove(&h.id).unwrap_or_default().join("; "),
        ]);
    }
    Ok(csv.download("hosts.csv"))
}

/// All matching services as a CSV file, not only one page.
#[utoipa::path(
    get, path = "/api/v2/status/services.csv", tag = "status",
    params(StatusParams),
    responses(
        (status = 200, description = "A CSV file (UTF-8, with a header line)", body = String, content_type = "text/csv"),
        (status = 400, description = "A parameter is wrong", body = super::ErrorBody),
        (status = 401, description = "Not signed in", body = super::ErrorBody),
    )
)]
pub async fn services_csv(
    State(state): State<AppState>,
    caller: Caller,
    params: Result<Query<StatusParams>, QueryRejection>,
) -> Result<Response, ApiError> {
    let Query(p) = params.map_err(|e| bad(e.body_text()))?;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let (rows, _) = find_services(&mut conn, &caller, &p, (MAX_EXPORT, 0)).await?;
    let mut csv = Csv::new(&[
        "Host",
        "Service",
        "State",
        "Kind",
        "Site",
        "Since",
        "Last check",
        "Output",
    ]);
    for s in &rows {
        csv.row(&[
            &s.host,
            &s.name,
            &s.state,
            &s.kind,
            s.site.as_deref().unwrap_or_default(),
            s.since.as_deref().unwrap_or_default(),
            s.last_check.as_deref().unwrap_or_default(),
            &s.output,
        ]);
    }
    Ok(csv.download("services.csv"))
}

/// How far back a graph goes.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct GraphParams {
    /// Hours, 1 to 720 (default 24).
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
    /// Up to two lines for a check, all for a port; none when nothing is measured.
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
    let hours = hours(params)?;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    sentinel_store::hosts::get(&mut conn, host_id, false)
        .await
        .map_err(ApiError::internal)?
        .filter(|h| caller.access.scope.sees_folder(h.folder_id))
        .ok_or_else(not_found)?;
    let of = status::check_series(&mut conn, host_id, service, MAX_SERIES)
        .await
        .map_err(ApiError::internal)?;
    Ok(Json(lines(&mut conn, of, hours).await?))
}

/// How far back, checked.
pub(super) fn hours(params: Result<Query<GraphParams>, QueryRejection>) -> Result<i64, ApiError> {
    let Query(p) = params.map_err(|e| bad(e.body_text()))?;
    let hours = p.hours.unwrap_or(24);
    if !(1..=720).contains(&hours) {
        return Err(bad("hours must be 1 to 720.".to_owned()));
    }
    Ok(hours)
}

/// These series, as far back as asked.
pub(super) async fn lines(
    conn: &mut PgConnection,
    of: Vec<status::CheckSeries>,
    hours: i64,
) -> Result<GraphView, ApiError> {
    let to = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX));
    let from = to - hours * 3600;
    let resolution = Resolution::for_span(hours * 3600);
    let mut series = Vec::with_capacity(of.len());
    for s in of {
        let points = metrics::read(&mut *conn, s.id, from, to + 1, resolution)
            .await
            .map_err(ApiError::internal)?;
        series.push(GraphSeries {
            metric: s.metric,
            instance: s.instance,
            unit: s.unit,
            points: points.into_iter().map(|b| (b.at, b.avg)).collect(),
        });
    }
    Ok(GraphView { from, to, series })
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
