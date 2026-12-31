//! At which site a host runs, and which servers a problem says have moved.
//! Developer notes: `v2/docs/dev/where-a-host-runs.md`.

use std::collections::{BTreeSet, HashMap};

use axum::extract::{Path, State};
use axum::routing::get;
use axum::{Json, Router};
use sentinel_store::{StoreError, find, hosts, maps, moved, whereabouts as store};
use serde::Serialize;
use sqlx::PgConnection;
use utoipa::ToSchema;

use super::auth::Caller;
use super::ports::PortRef;
use super::status::{HostRef, SiteRef};
use super::{ApiError, AppState};
use crate::access::Scope;
use crate::connections::whereabouts::Map;

/// A host that is always elsewhere is worth a word after this long (seconds).
const ALWAYS: i64 = 86_400;

/// Routes of one host.
pub fn host_routes() -> Router<AppState> {
    Router::new().route("/{id}/whereabouts", get(whereabouts))
}

/// Routes of one problem.
pub fn problem_routes() -> Router<AppState> {
    Router::new().route("/{id}/moved", get(moved_hosts))
}

/// A time at a site.
#[derive(Debug, Serialize, ToSchema)]
pub struct AtSite {
    /// The site.
    pub site: SiteRef,
    /// The switch that saw it there last; null when it is gone, or the caller
    /// may not see it.
    pub switch: Option<HostRef>,
    /// The port of that switch.
    pub port: Option<PortRef>,
    /// Since when (Unix seconds).
    pub since: i64,
    /// When it was seen there last (Unix seconds).
    pub seen: i64,
    /// Until when; null while it is there.
    pub until: Option<i64>,
}

/// Why nobody can say where a host runs.
#[derive(Debug, Serialize, ToSchema)]
pub struct CannotTell {
    /// `unread`: it is behind a port that leads to `site`, and no switch there
    /// has it. `behind`: it is behind another switch at `site`, which Sentinel
    /// does not read. `both`: `site` and `other` have it at the same time, as
    /// with a copy for a test.
    pub why: String,
    /// The site.
    pub site: SiteRef,
    /// The other one.
    pub other: Option<SiteRef>,
}

/// Where a host runs, by the switches that have it.
#[derive(Debug, Serialize, ToSchema)]
pub struct Whereabouts {
    /// The site of its folder.
    pub home: Option<SiteRef>,
    /// Where it is now; null when no switch ever said.
    pub now: Option<AtSite>,
    /// It runs at another site than its own.
    pub away: bool,
    /// It was never seen at its own site, but at `now` for a day or more:
    /// most likely it is in the wrong folder.
    pub always_there: bool,
    /// Why it is not clear where it is.
    pub cannot_tell: Option<CannotTell>,
    /// Where it was before, the latest first, at most 100.
    pub before: Vec<AtSite>,
}

/// A server that a problem is about.
#[derive(Debug, Serialize, ToSchema)]
pub struct MovedHost {
    /// The server.
    pub host: HostRef,
    /// How it is now, such as `up` or `down`.
    pub state: String,
    /// The switch that sees it there; null when the caller may not see that.
    pub switch: Option<HostRef>,
    /// The port of that switch.
    pub port: Option<PortRef>,
    /// Since when it runs there (Unix seconds).
    pub since: i64,
    /// When it was back; null while it is away.
    pub until: Option<i64>,
}

/// Servers of one site that run at another.
#[derive(Debug, Serialize, ToSchema)]
pub struct Moved {
    /// The site they belong to; null when it was deleted.
    pub home: Option<SiteRef>,
    /// The site they run at.
    pub site: Option<SiteRef>,
    /// Those that are away first. Only what the caller may see.
    pub hosts: Vec<MovedHost>,
}

/// Names of switches and ports, those that the caller may see.
struct Names {
    hosts: HashMap<i64, HostRef>,
    ports: HashMap<i64, PortRef>,
}

impl Names {
    async fn read(
        conn: &mut PgConnection,
        scope: &Scope,
        of: &[(Option<i64>, Option<i64>)],
    ) -> Result<Self, StoreError> {
        let ids: BTreeSet<i64> = of.iter().filter_map(|(h, _)| *h).collect();
        let ports: BTreeSet<i64> = of.iter().filter_map(|(_, p)| *p).collect();
        let hosts: HashMap<i64, HostRef> = find::host_names(conn, &ids.into_iter().collect::<Vec<_>>())
            .await?
            .into_iter()
            .filter(|(_, _, folder)| scope.sees_folder(*folder))
            .map(|(id, name, _)| (id, HostRef { id, name }))
            .collect();
        let ports = maps::ports(conn, &ports.into_iter().collect::<Vec<_>>())
            .await?
            .into_iter()
            .filter(|p| hosts.contains_key(&p.host_id))
            .map(|p| {
                (
                    p.id,
                    PortRef {
                        id: p.id,
                        name: p.name,
                    },
                )
            })
            .collect();
        Ok(Self { hosts, ports })
    }

    fn of(&self, switch: Option<i64>, port: Option<i64>) -> (Option<HostRef>, Option<PortRef>) {
        let host = switch.and_then(|h| self.hosts.get(&h)).map(|h| HostRef {
            id: h.id,
            name: h.name.clone(),
        });
        let port = port.and_then(|p| self.ports.get(&p)).cloned();
        (host, port)
    }
}

/// At which site a host runs, by the MAC tables of switches at several sites.
#[utoipa::path(get, path = "/api/v2/hosts/{id}/whereabouts", tag = "devices",
    params(("id" = i64, Path, description = "Host id")),
    responses((status = 200, body = Whereabouts), (status = 404, body = super::ErrorBody)))]
pub async fn whereabouts(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<Json<Whereabouts>, ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    super::ports::seen(&mut conn, &caller, id).await?;
    let scope = &caller.access.scope;
    read(&mut conn, scope, id, crate::triggers::now())
        .await
        .map(Json)
        .map_err(ApiError::internal)
}

async fn read(conn: &mut PgConnection, scope: &Scope, id: i64, at: i64) -> Result<Whereabouts, StoreError> {
    let map = Map::read(conn).await?;
    let host = hosts::get(conn, id, false).await?;
    let home = host.and_then(|h| map.site_of(h.folder_id));
    let site = |id: i64| SiteRef {
        id,
        name: map.name(id).to_owned(),
    };
    let stays = store::stays(conn, Some(id)).await?;
    let of: Vec<_> = stays.iter().map(|s| (s.switch_id, s.port_id)).collect();
    let names = Names::read(conn, scope, &of).await?;
    let at_site = |s: &store::Stay| {
        let (switch, port) = names.of(s.switch_id, s.port_id);
        AtSite {
            site: site(s.site_id),
            switch,
            port,
            since: s.since,
            seen: s.seen,
            until: s.until,
        }
    };
    let now = stays.iter().find(|s| s.until.is_none());
    // Only when the switches of its own site would say so otherwise.
    let elsewhere = now
        .zip(home)
        .is_some_and(|(s, home)| !s.away && !map.sites.same(s.site_id, home) && at - s.since >= ALWAYS);
    let always_there = elsewhere && {
        let read = store::read_in(conn, at - ALWAYS).await?;
        let own = |f: &i64| {
            map.site_of(*f)
                .zip(home)
                .is_some_and(|(a, b)| map.sites.same(a, b))
        };
        read.iter().any(own)
    };
    let cannot_tell = store::unclear(conn, id).await?.map(|u| CannotTell {
        why: u.why,
        site: site(u.site_id),
        other: u.other_id.map(site),
    });
    Ok(Whereabouts {
        home: home.map(site),
        now: now.map(at_site),
        away: now.is_some_and(|s| s.away),
        always_there,
        cannot_tell,
        before: stays.iter().filter(|s| s.until.is_some()).map(at_site).collect(),
    })
}

/// The servers that a problem says run at another site. Empty for any other
/// problem.
#[utoipa::path(get, path = "/api/v2/problems/{id}/moved", tag = "problems",
    params(("id" = i64, Path, description = "Problem id")),
    responses((status = 200, body = Moved), (status = 404, body = super::ErrorBody)))]
pub async fn moved_hosts(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<Json<Moved>, ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    super::problems::one(&mut conn, &caller, id).await?;
    members(&mut conn, &caller.access.scope, id)
        .await
        .map(Json)
        .map_err(ApiError::internal)
}

async fn members(conn: &mut PgConnection, scope: &Scope, problem: i64) -> Result<Moved, StoreError> {
    let Some(about) = moved::about(conn, problem).await? else {
        return Ok(Moved {
            home: None,
            site: None,
            hosts: Vec::new(),
        });
    };
    let map = Map::read(conn).await?;
    let site = |id: i64| SiteRef {
        id,
        name: map.name(id).to_owned(),
    };
    let all = moved::members(conn, problem).await?;
    let all: Vec<_> = all
        .into_iter()
        .filter(|m| scope.sees_folder(m.folder_id))
        .collect();
    let of: Vec<_> = all.iter().map(|m| (m.switch_id, m.port_id)).collect();
    let names = Names::read(conn, scope, &of).await?;
    Ok(Moved {
        home: about.home_id.map(site),
        site: about.site_id.map(site),
        hosts: all
            .into_iter()
            .map(|m| {
                let (switch, port) = names.of(m.switch_id, m.port_id);
                MovedHost {
                    host: HostRef {
                        id: m.host_id,
                        name: m.name,
                    },
                    state: m.state.map_or_else(|| "none".to_owned(), |s| s.to_lowercase()),
                    switch,
                    port,
                    since: m.since,
                    until: m.until,
                }
            })
            .collect(),
    })
}
