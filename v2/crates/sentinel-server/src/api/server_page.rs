//! What the page of a server shows of its agent and its disks (phase 5, I3).
//! Developer notes: `v2/docs/dev/agent.md`.

use axum::extract::{Path, State};
use axum::routing::get;
use axum::{Json, Router};
use sentinel_store::StoreError;
use sentinel_store::device_values::{self, DeviceValue};
use serde::Serialize;
use sqlx::PgConnection;
use utoipa::ToSchema;

use super::auth::Caller;
use super::ports::seen;
use super::{ApiError, AppState};
use crate::agents::silence;
use crate::devices::trend::{self, Filling};
use crate::rules::Evaluator;

/// Routes of one host.
pub fn host_routes() -> Router<AppState> {
    Router::new().route("/{id}/server", get(server))
}

/// A value that is this much older than the newest one of its kind is of a
/// disk that is gone (seconds).
const STALE: i64 = 1800;

/// The agent of a host, and what only a server has.
#[derive(Debug, Serialize, ToSchema)]
pub struct ServerView {
    /// Its agent.
    pub agent_id: i64,
    /// `linux`, `windows` or `unknown`.
    pub os: String,
    /// Such as `Debian GNU/Linux 13 (trixie)`.
    pub os_name: String,
    /// Version of the agent.
    pub version: String,
    /// When it was heard from last (RFC 3339, UTC).
    pub last_seen_at: String,
    /// It was not heard from for longer than it may be quiet.
    pub silent: bool,
    /// By disk or folder.
    pub disks: Vec<DiskView>,
}

/// A file system of a server.
#[derive(Debug, Serialize, ToSchema)]
pub struct DiskView {
    /// `/var` or `C:`.
    pub name: String,
    /// How full it is.
    pub percent: f64,
    pub used_bytes: Option<f64>,
    pub total_bytes: Option<f64>,
    /// Days until it is full at the pace of the last week.
    pub full_in_days: Option<f64>,
    /// Whether its pace is known, which takes two days. When it is and
    /// `full_in_days` is `null`, the disk does not get fuller.
    pub pace_known: bool,
}

/// The agent of a host and its disks; `null` for a host without an agent.
#[utoipa::path(get, path = "/api/v2/hosts/{id}/server", tag = "agents",
    params(("id" = i64, Path, description = "Host id")),
    responses((status = 200, body = Option<ServerView>), (status = 404, body = super::ErrorBody)))]
pub async fn server(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<Json<Option<ServerView>>, ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    seen(&mut conn, &caller, id).await?;
    let trusted = sentinel_store::agents::trusted(&mut conn)
        .await
        .map_err(ApiError::internal)?;
    let Some((agent, _)) = trusted.into_iter().find(|(_, host)| *host == id) else {
        return Ok(Json(None));
    };
    let agent = sentinel_store::agents::list(&mut conn, Some(agent))
        .await
        .map_err(ApiError::internal)?
        .pop();
    let Some(agent) = agent else {
        return Ok(Json(None));
    };
    let eval = Evaluator::load(&mut conn).await.map_err(ApiError::internal)?;
    let now = jiff::Timestamp::now().as_second();
    let heard = agent.last_seen_at.parse().map(jiff::Timestamp::as_second);
    let silent = heard.is_ok_and(|heard| now - heard >= silence::after(&eval, id));

    let values = device_values::list(&mut conn, id)
        .await
        .map_err(ApiError::internal)?;
    let disks = disks(&mut conn, id, &values, STORAGE, now)
        .await
        .map_err(ApiError::internal)?;
    Ok(Json(Some(ServerView {
        agent_id: agent.id,
        os: agent.os,
        os_name: agent.os_name,
        version: agent.version,
        last_seen_at: agent.last_seen_at,
        silent,
        disks,
    })))
}

/// How full, used and size: what the agent calls them.
const STORAGE: [&str; 3] = ["storage_pct", "storage_used", "storage_total"];

/// The disks of a host, by the metrics that say how full they are.
pub(super) async fn disks(
    conn: &mut PgConnection,
    host: i64,
    values: &[DeviceValue],
    [pct, used, total]: [&str; 3],
    now: i64,
) -> Result<Vec<DiskView>, StoreError> {
    let mut disks = Vec::new();
    for (name, percent) in there(values, pct) {
        let of = |metric: &str| {
            let one = values.iter().find(|v| v.metric == metric && v.instance == name);
            one.and_then(|v| v.value)
        };
        let filling = trend::filling(conn, host, (pct, name), percent, now).await?;
        disks.push(DiskView {
            name: name.to_owned(),
            percent,
            used_bytes: of(used),
            total_bytes: of(total),
            full_in_days: match filling {
                Filling::Days(days) => Some(days),
                Filling::No | Filling::NotKnown => None,
            },
            pace_known: filling != Filling::NotKnown,
        });
    }
    Ok(disks)
}

/// The disks that are still there, with how full each one is.
fn there<'a>(values: &'a [DeviceValue], pct: &str) -> Vec<(&'a str, f64)> {
    let all = || values.iter().filter(|v| v.metric == pct);
    let newest = all().map(|v| v.at).max().unwrap_or_default();
    all()
        .filter(|v| newest - v.at < STALE)
        .filter_map(|v| Some((v.instance.as_str(), v.value?)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_disk_that_is_gone_is_left_out() {
        let disk = |name: &str, at: i64| DeviceValue {
            metric: "storage_pct".to_owned(),
            instance: name.to_owned(),
            label: String::new(),
            kind: "gauge".to_owned(),
            unit: "%".to_owned(),
            value: Some(40.0),
            text: None,
            low: None,
            high: None,
            at,
        };
        let values = [disk("/", 10_000), disk("/mnt/old", 5_000), disk("/var", 9_400)];
        assert_eq!(there(&values, STORAGE[0]), [("/", 40.0), ("/var", 40.0)]);
    }
}
