//! `GET /api/v2/surveillance`: how every site is, by category, for the TV
//! wall. Everyone gets the hosts they can see. Developer notes:
//! `v2/docs/dev/problems.md`.

use std::collections::BTreeMap;

use axum::Json;
use axum::extract::State;
use sentinel_store::overview::{self, Health, Reach};
use sentinel_store::tags::TagChoice;
use serde::Serialize;
use utoipa::ToSchema;

use super::auth::Caller;
use super::status::folders;
use super::{ApiError, AppState};

/// How every site is.
#[derive(Debug, Serialize, ToSchema)]
pub struct SurveillanceView {
    /// Sites by name, then the hosts outside every site.
    pub sites: Vec<SiteHealth>,
    /// The hosts of the categories "Servers" and "Hypervisors", by role.
    pub servers: Vec<HealthCell>,
}

/// One site.
#[derive(Debug, Serialize, ToSchema)]
pub struct SiteHealth {
    /// Its folder; null for hosts outside every site.
    pub id: Option<i64>,
    /// Its name.
    pub name: Option<String>,
    /// Its categories, in the order of the tag group; hosts without one come
    /// last.
    pub cells: Vec<HealthCell>,
    /// Every host is in downtime, at least until then (RFC 3339).
    pub downtime_until: Option<String>,
}

/// Some hosts, summed up.
#[derive(Debug, Serialize, ToSchema)]
pub struct HealthCell {
    /// The tag choice they have; null for hosts without one.
    pub tag: Option<i64>,
    /// Its name.
    pub name: Option<String>,
    /// Hosts in it.
    pub hosts: i64,
    /// Of those, the ones that are not well: they or a service of theirs are
    /// critical, warning or unknown.
    pub bad: i64,
    /// The worst of them: `critical`, `warning`, `unknown`, `pending`, `ok`,
    /// or `downtime` when all are in downtime.
    pub state: String,
}

const ORDER: [&str; 6] = ["downtime", "ok", "pending", "unknown", "warning", "critical"];

/// How bad a host is, as a place in [`ORDER`].
fn rank(h: &Health) -> usize {
    if h.downtime_until.is_some() {
        return 0;
    }
    ORDER.iter().position(|s| *s == h.state).unwrap_or(1)
}

/// A cell while it is summed up: name, hosts, bad ones, worst rank.
type Sum<'a> = (Option<&'a str>, i64, i64, usize);
/// Hosts without a site come last, the others by name.
type SiteKey<'a> = (bool, Option<&'a str>, Option<i64>);

/// Sums hosts by their tag choice, in the group's order.
fn cells<'a>(hosts: &[&Health], choice: impl Fn(i64) -> Option<&'a TagChoice>) -> Vec<HealthCell> {
    let mut sums: BTreeMap<(bool, i32, Option<i64>), Sum<'a>> = BTreeMap::new();
    for h in hosts {
        let c = choice(h.host_id);
        let key = (c.is_none(), c.map_or(0, |c| c.position), c.map(|c| c.id));
        let sum = sums.entry(key).or_insert((c.map(|c| c.name.as_str()), 0, 0, 0));
        let rank = rank(h);
        sum.1 += 1;
        sum.2 += i64::from(rank >= 3);
        sum.3 = sum.3.max(rank);
    }
    sums.into_iter()
        .map(|((_, _, tag), (name, hosts, bad, rank))| HealthCell {
            tag,
            name: name.map(str::to_owned),
            hosts,
            bad,
            state: ORDER.get(rank).copied().unwrap_or("ok").to_owned(),
        })
        .collect()
}

/// Every site with the worst state per category, and servers by role.
#[utoipa::path(
    get, path = "/api/v2/surveillance", tag = "status",
    responses((status = 200, description = "Every site", body = SurveillanceView))
)]
pub async fn read(State(state): State<AppState>, caller: Caller) -> Result<Json<SurveillanceView>, ApiError> {
    let scope = folders(&caller.access.scope);
    let reach = Reach {
        scope: scope.as_deref(),
        folder_id: None,
    };
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let mut hosts = overview::health(&mut conn, reach)
        .await
        .map_err(ApiError::internal)?;
    // Not equipment of any site.
    hosts.retain(|h| !h.outside);
    let categories = crate::tags::by_built_in(&mut conn, "category")
        .await
        .map_err(ApiError::internal)?;
    let roles = crate::tags::by_built_in(&mut conn, "role")
        .await
        .map_err(ApiError::internal)?;
    let mut sites: BTreeMap<SiteKey<'_>, Vec<&Health>> = BTreeMap::new();
    for h in &hosts {
        sites
            .entry((h.site_id.is_none(), h.site.as_deref(), h.site_id))
            .or_default()
            .push(h);
    }
    let servers: Vec<&Health> = hosts
        .iter()
        .filter(|h| {
            categories
                .get(&h.host_id)
                .is_some_and(|c| matches!(c.built_in.as_deref(), Some("servers" | "hypervisors")))
        })
        .collect();
    Ok(Json(SurveillanceView {
        sites: sites
            .into_iter()
            .map(|((_, name, id), hosts)| SiteHealth {
                id,
                name: name.map(str::to_owned),
                cells: cells(&hosts, |h| categories.get(&h)),
                // The first to end; none when a host is not in downtime.
                downtime_until: hosts
                    .iter()
                    .map(|h| h.downtime_until.clone())
                    .collect::<Option<Vec<_>>>()
                    .and_then(|all| all.into_iter().min()),
            })
            .collect(),
        servers: cells(&servers, |h| roles.get(&h)),
    }))
}
