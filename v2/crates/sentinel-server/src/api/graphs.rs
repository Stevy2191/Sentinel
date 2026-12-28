//! `/api/v2/graphs`: which values there are, any of them over time, and
//! graphs people saved (phase 3, H8). Developer notes:
//! `v2/docs/dev/graphs.md`.

use std::collections::BTreeMap;

use axum::extract::rejection::QueryRejection;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, put};
use axum::{Json, Router};
use sentinel_store::graphs::{self as store, Find, New, Saved, Span, Value};
use sentinel_store::metrics::{self, Bucket, Resolution};
use sentinel_store::{StoreError, device_values};
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use utoipa::{IntoParams, ToSchema};

use super::auth::{Caller, field_error};
use super::{ApiError, ApiJson, AppState};
use crate::access::{Permission, Scope};

/// Values in one graph: as many as there are colors people can tell apart.
const MAX_VALUES: usize = 8;
/// A little over a year.
const MAX_SPAN: i64 = 400 * 86_400;
/// Values found by a search.
const FOUND: i64 = 50;
/// Values listed for one host: a switch with 100 ports has 1,400.
const OF_HOST: i64 = 5000;
/// Problems and downtimes in one answer.
const MAX_SPANS: i64 = 200;
/// Saved graphs per person.
const MAX_SAVED: i64 = 200;

/// The routes.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/", get(list).post(create))
        .route("/{id}", put(update).delete(remove))
        .route("/values", get(values))
        .route("/data", get(data))
}

fn folders(scope: &Scope) -> Option<Vec<i64>> {
    match scope {
        Scope::All => None,
        Scope::Folders { visible, .. } => Some(visible.iter().copied().collect()),
    }
}

/// `1,2,3`.
fn ids(text: &str) -> Result<Vec<i64>, ApiError> {
    let ids: Vec<i64> = text
        .split(',')
        .map(|n| n.trim().parse())
        .collect::<Result<_, _>>()
        .map_err(|_| ApiError::BadRequest("ids must be numbers with commas between them.".to_owned()))?;
    if ids.len() > MAX_VALUES {
        return Err(ApiError::BadRequest(format!("ids can be at most {MAX_VALUES}.")));
    }
    Ok(ids)
}

/// Which values to list: `q`, `host` or `ids`.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ValueParams {
    /// Words that are all in the names of host, service, port or value; at
    /// least 2 characters.
    pub q: Option<String>,
    /// Only of this host.
    pub host: Option<i64>,
    /// Only of this port of the host.
    pub port: Option<i64>,
    /// Exactly these, as in `12,15`.
    pub ids: Option<String>,
}

/// A value that can be drawn.
#[derive(Debug, Serialize, ToSchema)]
pub struct GraphValue {
    /// Its id.
    pub id: i64,
    /// Its host.
    pub host_id: i64,
    /// The host's name.
    pub host: String,
    /// The service that measures it; empty for the host check and for what
    /// is read from a device.
    pub service: String,
    /// It is read from the device itself.
    pub device: bool,
    /// What it measures.
    pub metric: String,
    /// Which one: the name of a port or a sensor.
    pub instance: String,
    /// Unit.
    pub unit: String,
}

impl From<Value> for GraphValue {
    fn from(v: Value) -> Self {
        let device = v.service == device_values::DEVICE;
        Self {
            id: v.id,
            host_id: v.host_id,
            host: v.host,
            service: if device { String::new() } else { v.service },
            device,
            metric: v.metric,
            instance: v.instance,
            unit: v.unit,
        }
    }
}

/// Values that can be drawn: at most 50 of a search, all of a host.
#[utoipa::path(get, path = "/api/v2/graphs/values", tag = "graphs", params(ValueParams),
    responses((status = 200, body = [GraphValue]), (status = 400, body = super::ErrorBody),
              (status = 401, body = super::ErrorBody)))]
pub async fn values(
    State(state): State<AppState>,
    caller: Caller,
    params: Result<Query<ValueParams>, QueryRejection>,
) -> Result<Json<Vec<GraphValue>>, ApiError> {
    let Query(p) = params.map_err(|e| ApiError::BadRequest(e.body_text()))?;
    let q = p.q.as_deref().unwrap_or_default().trim();
    let asked = p.ids.as_deref().map(ids).transpose()?;
    if asked.is_none() && p.host.is_none() && q.chars().count() < 2 {
        return Err(ApiError::BadRequest(
            "Give at least 2 characters to search for.".to_owned(),
        ));
    }
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let found = store::values(
        &mut conn,
        &Find {
            folders: folders(&caller.access.scope).as_deref(),
            host: p.host,
            port: p.port,
            ids: asked.as_deref(),
            words: &store::words(q),
            limit: if p.host.is_some() { OF_HOST } else { FOUND },
        },
    )
    .await
    .map_err(ApiError::internal)?;
    Ok(Json(found.into_iter().map(GraphValue::from).collect()))
}

/// Which values, and when.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct DataParams {
    /// Up to 8 ids, as in `12,15`.
    pub ids: String,
    /// Start (Unix seconds).
    pub from: i64,
    /// End.
    pub to: i64,
}

/// One value over time.
#[derive(Debug, Serialize, ToSchema)]
pub struct GraphLine {
    /// The value.
    #[serde(flatten)]
    pub value: GraphValue,
    /// `[seconds since 1970, average]`, oldest first.
    pub points: Vec<(i64, f64)>,
    /// The lowest measured in this time.
    pub low: Option<f64>,
    /// The average.
    pub average: Option<f64>,
    /// The highest measured.
    pub high: Option<f64>,
    /// 95 percent of the 5-minute averages are at or below this.
    pub p95: Option<f64>,
}

/// A problem or a planned downtime of a host in the graph.
#[derive(Debug, Serialize, ToSchema)]
pub struct GraphSpan {
    /// Id of the problem or the downtime.
    pub id: i64,
    /// `problem` or `downtime`.
    pub kind: String,
    /// The host's name.
    pub host: String,
    /// The service of a problem (empty for the host itself), the reason of
    /// a downtime.
    pub what: String,
    /// Start (Unix seconds).
    pub from: i64,
    /// End; `null` while it goes on.
    pub to: Option<i64>,
}

/// Values over time. Those that are gone, or that you may not see, are not
/// in it.
#[derive(Debug, Serialize, ToSchema)]
pub struct GraphLines {
    /// Start (Unix seconds).
    pub from: i64,
    /// End.
    pub to: i64,
    /// Seconds from one point to the next; 0 when every reading is there.
    pub step: i64,
    /// The values, in the order asked.
    pub lines: Vec<GraphLine>,
    /// When something was wrong or planned on their hosts.
    pub spans: Vec<GraphSpan>,
}

/// Values of any hosts over time.
#[utoipa::path(get, path = "/api/v2/graphs/data", tag = "graphs", params(DataParams),
    responses((status = 200, body = GraphLines), (status = 400, body = super::ErrorBody),
              (status = 401, body = super::ErrorBody)))]
pub async fn data(
    State(state): State<AppState>,
    caller: Caller,
    params: Result<Query<DataParams>, QueryRejection>,
) -> Result<Json<GraphLines>, ApiError> {
    let Query(p) = params.map_err(|e| ApiError::BadRequest(e.body_text()))?;
    let asked = ids(&p.ids)?;
    // Dates PostgreSQL knows; the difference cannot overflow then.
    if !(0..=32_503_680_000).contains(&p.from) || p.to <= p.from || p.to - p.from > MAX_SPAN {
        return Err(ApiError::BadRequest(
            "from must be before to, at most 400 days apart.".to_owned(),
        ));
    }
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let mut found: BTreeMap<i64, Value> = store::values(
        &mut conn,
        &Find {
            folders: folders(&caller.access.scope).as_deref(),
            ids: Some(&asked),
            limit: FOUND,
            ..Find::default()
        },
    )
    .await
    .map_err(ApiError::internal)?
    .into_iter()
    .map(|v| (v.id, v))
    .collect();
    let resolution = resolution(&p, now());
    let mut lines = Vec::with_capacity(found.len());
    let mut hosts = Vec::new();
    for id in asked {
        if let Some(v) = found.remove(&id) {
            hosts.push(v.host_id);
            lines.push(
                line(&mut conn, v, &p, resolution)
                    .await
                    .map_err(ApiError::internal)?,
            );
        }
    }
    let spans = store::spans(&mut conn, &hosts, p.from, p.to, MAX_SPANS)
        .await
        .map_err(ApiError::internal)?;
    let span = |s: Span| GraphSpan {
        id: s.id,
        kind: s.kind,
        host: s.host,
        what: s.what,
        from: s.from,
        to: s.to,
    };
    Ok(Json(GraphLines {
        from: p.from,
        to: p.to,
        step: match resolution {
            Resolution::Raw => 0,
            Resolution::FiveMinutes => 300,
            Resolution::Hour => 3600,
            Resolution::Day => 86_400,
        },
        lines,
        spans: spans.into_iter().map(span).collect(),
    }))
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

/// As fine as the length allows; a short piece of long ago has no single
/// readings any more.
fn resolution(p: &DataParams, now: i64) -> Resolution {
    match Resolution::for_span(p.to - p.from) {
        Resolution::Raw if p.from < now - 29 * 86_400 => Resolution::FiveMinutes,
        r => r,
    }
}

async fn line(
    conn: &mut PgConnection,
    v: Value,
    p: &DataParams,
    resolution: Resolution,
) -> Result<GraphLine, StoreError> {
    let buckets = metrics::read(&mut *conn, v.id, p.from, p.to + 1, resolution).await?;
    let p95 = store::percentile_95(&mut *conn, v.id, p.from, p.to + 1).await?;
    Ok(GraphLine {
        value: v.into(),
        low: buckets.iter().map(|b| b.min).reduce(f64::min),
        average: average(&buckets, resolution),
        high: buckets.iter().map(|b| b.max).reduce(f64::max),
        p95,
        points: buckets.into_iter().map(|b| (b.at, b.avg)).collect(),
    })
}

/// The average over time. A value can be read every minute for one part and
/// every 5 minutes for another: up to 5-minute averages, each 5 minutes count
/// the same.
fn average(buckets: &[Bucket], resolution: Resolution) -> Option<f64> {
    #[expect(clippy::cast_precision_loss, reason = "numbers of readings")]
    let mean = |all: &mut dyn Iterator<Item = (f64, i64)>| {
        let (sum, count) = all.fold((0.0, 0.0), |(sum, count), (avg, n)| {
            (sum + avg * n as f64, count + n as f64)
        });
        (count > 0.0).then_some(sum / count)
    };
    if matches!(resolution, Resolution::Hour | Resolution::Day) {
        return mean(&mut buckets.iter().map(|b| (b.avg, b.samples)));
    }
    let parts = buckets.chunk_by(|a, b| a.at.div_euclid(300) == b.at.div_euclid(300));
    mean(&mut parts.filter_map(|p| Some((mean(&mut p.iter().map(|b| (b.avg, b.samples)))?, 1))))
}

/// The values of a saved graph and how to draw them.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct GraphContent {
    /// Ids of values, up to 8.
    pub series: Vec<i64>,
    /// How far back it starts out, in hours.
    pub hours: i64,
    /// `line` or `area`.
    pub draw: String,
    /// The axis goes from the lowest to the highest value, not from 0.
    #[serde(default)]
    pub fit: bool,
    /// Values on top of each other.
    #[serde(default)]
    pub stack: bool,
    /// A line for all of them together.
    #[serde(default)]
    pub total: bool,
}

/// A graph to save.
#[derive(Debug, Deserialize, ToSchema)]
pub struct GraphRequest {
    /// Name, up to 100 characters; each of a person's graphs has its own.
    pub name: String,
    /// Everyone sees it. Needs `inventory.edit`.
    #[serde(default)]
    pub shared: bool,
    /// What is in it.
    pub content: GraphContent,
}

/// A saved graph.
#[derive(Debug, Serialize, ToSchema)]
pub struct SavedGraph {
    /// Id.
    pub id: i64,
    /// Name.
    pub name: String,
    /// Who saved it.
    pub owner: String,
    /// It is yours.
    pub mine: bool,
    /// You may change and delete it.
    pub may_edit: bool,
    /// Everyone sees it.
    pub shared: bool,
    /// What is in it.
    pub content: GraphContent,
}

const NAME_TAKEN: &str = "saved_graphs_name";

fn may_edit(caller: &Caller, g: &Saved) -> bool {
    g.owner_id == Some(caller.user.id) || (g.shared && caller.access.can(Permission::SettingsManage))
}

fn view(caller: &Caller, g: Saved) -> Result<SavedGraph, ApiError> {
    Ok(SavedGraph {
        id: g.id,
        mine: g.owner_id == Some(caller.user.id),
        may_edit: may_edit(caller, &g),
        name: g.name,
        owner: g.owner,
        shared: g.shared,
        content: serde_json::from_value(g.content.0).map_err(ApiError::internal)?,
    })
}

/// The name and the content to store.
fn checked(caller: &Caller, body: &GraphRequest) -> Result<(String, serde_json::Value), ApiError> {
    let name = body.name.trim().to_owned();
    if name.is_empty() || name.chars().count() > 100 || name.chars().any(char::is_control) {
        return Err(field_error(
            "name",
            "Give the graph a name of 1 to 100 characters.",
        ));
    }
    let c = &body.content;
    if c.series.is_empty() || c.series.len() > MAX_VALUES {
        return Err(field_error("content", "A graph has 1 to 8 values."));
    }
    if !(1..=MAX_SPAN / 3600).contains(&c.hours) || !["line", "area"].contains(&c.draw.as_str()) {
        return Err(field_error("content", "hours or draw is not one Sentinel knows."));
    }
    if body.shared && !caller.access.can(Permission::InventoryEdit) {
        return Err(ApiError::Forbidden);
    }
    Ok((name, serde_json::to_value(c).map_err(ApiError::internal)?))
}

fn failed(e: StoreError) -> ApiError {
    if e.unique_violation() == Some(NAME_TAKEN) {
        field_error("name", "There is a graph with this name already.")
    } else {
        ApiError::internal(e)
    }
}

/// Your graphs and the shared ones, by name.
#[utoipa::path(get, path = "/api/v2/graphs", tag = "graphs",
    responses((status = 200, body = [SavedGraph]), (status = 401, body = super::ErrorBody)))]
pub async fn list(State(state): State<AppState>, caller: Caller) -> Result<Json<Vec<SavedGraph>>, ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let all = store::list(&mut conn, caller.user.id)
        .await
        .map_err(ApiError::internal)?;
    all.into_iter()
        .map(|g| view(&caller, g))
        .collect::<Result<_, _>>()
        .map(Json)
}

/// One the caller sees.
async fn seen(conn: &mut PgConnection, caller: &Caller, id: i64) -> Result<Saved, ApiError> {
    store::list(conn, caller.user.id)
        .await
        .map_err(ApiError::internal)?
        .into_iter()
        .find(|g| g.id == id)
        .ok_or_else(|| ApiError::NotFound("The graph was not found.".to_owned()))
}

/// Saves a new graph.
#[utoipa::path(post, path = "/api/v2/graphs", tag = "graphs", request_body = GraphRequest,
    responses((status = 201, body = SavedGraph), (status = 403, body = super::ErrorBody),
              (status = 409, body = super::ErrorBody), (status = 422, body = super::ErrorBody)))]
pub async fn create(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(body): ApiJson<GraphRequest>,
) -> Result<(StatusCode, Json<SavedGraph>), ApiError> {
    let (name, content) = checked(&caller, &body)?;
    let owner = [&caller.user.display_name, &caller.user.username]
        .into_iter()
        .find(|n| !n.is_empty())
        .cloned()
        .unwrap_or_default();
    let new = New {
        name: &name,
        shared: body.shared,
        content: &content,
    };
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let id = store::add(&mut conn, (caller.user.id, &owner), &new, MAX_SAVED)
        .await
        .map_err(failed)?
        .ok_or_else(|| {
            ApiError::Conflict(format!("You already have {MAX_SAVED} graphs. Delete one first."))
        })?;
    let saved = seen(&mut conn, &caller, id).await?;
    Ok((StatusCode::CREATED, Json(view(&caller, saved)?)))
}

/// Changes a graph: your own, or with `settings.manage` a shared one.
#[utoipa::path(put, path = "/api/v2/graphs/{id}", tag = "graphs", request_body = GraphRequest,
    params(("id" = i64, Path, description = "Graph id")),
    responses((status = 200, body = SavedGraph), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody), (status = 422, body = super::ErrorBody)))]
pub async fn update(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
    ApiJson(body): ApiJson<GraphRequest>,
) -> Result<Json<SavedGraph>, ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let g = seen(&mut conn, &caller, id).await?;
    if !may_edit(&caller, &g) {
        return Err(ApiError::Forbidden);
    }
    let (name, content) = checked(&caller, &body)?;
    // Without an owner nobody would see it.
    if g.owner_id != Some(caller.user.id) && !body.shared {
        return Err(field_error(
            "shared",
            "Only the person who saved it can stop sharing it.",
        ));
    }
    let new = New {
        name: &name,
        shared: body.shared,
        content: &content,
    };
    store::update(&mut conn, id, &new).await.map_err(failed)?;
    let saved = seen(&mut conn, &caller, id).await?;
    Ok(Json(view(&caller, saved)?))
}

/// Deletes a graph: your own, or with `settings.manage` a shared one.
#[utoipa::path(delete, path = "/api/v2/graphs/{id}", tag = "graphs",
    params(("id" = i64, Path, description = "Graph id")),
    responses((status = 204), (status = 403, body = super::ErrorBody), (status = 404, body = super::ErrorBody)))]
pub async fn remove(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let g = seen(&mut conn, &caller, id).await?;
    if !may_edit(&caller, &g) {
        return Err(ApiError::Forbidden);
    }
    store::delete(&mut conn, id).await.map_err(ApiError::internal)?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_average_is_over_time_not_over_readings() {
        let one = |at: i64, avg: f64, samples: i64| Bucket {
            at,
            avg,
            min: avg,
            max: avg,
            samples,
        };
        // Ten minutes read every 5 minutes, then ten read every minute.
        let raw: Vec<Bucket> = [0, 300]
            .into_iter()
            .map(|t| one(t, 10.0, 1))
            .chain((10..20).map(|m| one(m * 60, 20.0, 1)))
            .collect();
        assert_eq!(average(&raw, Resolution::Raw), Some(15.0));
        let of_5 = [one(0, 10.0, 1), one(300, 20.0, 5)];
        assert_eq!(average(&of_5, Resolution::FiveMinutes), Some(15.0));
        // A day that has only begun counts for less.
        let days = [one(0, 10.0, 300), one(86_400, 20.0, 100)];
        assert_eq!(average(&days, Resolution::Day), Some(12.5));
        assert_eq!(average(&[], Resolution::Raw), None);
    }
}
