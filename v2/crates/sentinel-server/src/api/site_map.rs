//! The map with one box per site, and the links between sites (phase 4, B4,
//! C4, D2 and D5). A link is known from cables between network devices of two
//! sites, from a circuit that somebody wrote down with the site it leads to,
//! or from a VPN tunnel that a firewall tells of. Where none is known, two
//! routers that exchange routes say that there is one. Developer notes: `v2/docs/dev/network-map.md`.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use axum::Json;
use axum::extract::{Path, State};
use sentinel_map::sites::{Site, SiteDrawing, Sites};
use sentinel_store::circuits::{self, Circuit};
use sentinel_store::links_between::{Basis, End, Link as Cable};
use sentinel_store::maps::{self as store, Port};
use sentinel_store::{folders, overview, redundancy, tunnels};
use serde::Serialize;
use sqlx::PgConnection;
use utoipa::ToSchema;

use super::auth::Caller;
use super::maps::{MapEnd, MapLink, failed, link, named, seen};
use super::status::folders as scoped;
use super::{ApiError, AppState};
use crate::maps::routing::exchanges;
use crate::maps::tiles::Tiles;
use crate::maps::tunnels::{Tunnel, paired};
use crate::maps::{World, draw_sites, hand};

/// Where the sites are linked, and what the geographic map stands on.
#[derive(Debug, Serialize, ToSchema)]
pub struct Places {
    /// The pictures behind the sites; null when that is off.
    pub tiles: Option<Tiles>,
    /// Which sites are linked.
    pub links: Vec<SiteLink>,
    /// The time on the server (Unix seconds).
    pub now: i64,
}

/// Everything between two sites.
#[derive(Debug, Serialize, ToSchema)]
pub struct SiteLink {
    /// One site.
    pub a: i64,
    /// The other, with the higher id.
    pub b: i64,
    /// The cables between their network devices, and the VPN tunnels (`vpn`
    /// is the source of those).
    pub links: Vec<MapLink>,
    /// The circuits between them.
    pub circuits: Vec<SiteCircuit>,
}

/// A circuit that leads to another site.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct SiteCircuit {
    /// Its id.
    pub id: i64,
    /// Its name.
    pub name: String,
    /// Who it is bought from.
    pub provider: String,
    /// The site that it is written down for.
    pub site_id: i64,
    /// `primary` or `backup`.
    pub used_for: String,
    /// `up`, `down`, `off` or `unknown`.
    pub state: String,
    /// What was ordered, else the speed of the port.
    pub speed_bps: Option<i64>,
    /// The busier direction in percent.
    pub used: Option<f64>,
    /// Bits per second toward the site.
    pub in_bps: Option<f64>,
    /// Bits per second away from it.
    pub out_bps: Option<f64>,
    /// The device it is plugged in, when the caller sees that.
    pub host_id: Option<i64>,
    /// Its name.
    pub host: Option<String>,
    /// The port there.
    pub port: Option<String>,
    /// The cable that it is, when that is known too.
    pub link_id: Option<i64>,
}

/// The map of a folder with one box per site.
#[derive(Debug, Serialize, ToSchema)]
pub struct SitesMap {
    /// Folder id.
    pub id: i64,
    /// Its name.
    pub name: String,
    /// Where everything is.
    pub drawing: SiteDrawing,
    /// The sites on it.
    pub sites: Vec<SiteOnMap>,
    /// What is between them.
    pub links: Vec<SiteLink>,
    /// The devices that those links end at.
    pub hosts: Vec<LinkEnd>,
    /// The lines of the main site to the internet.
    pub internet: Vec<MapLink>,
    /// The time on the server (Unix seconds).
    pub now: i64,
}

/// A device with a link to another site.
#[derive(Debug, Serialize, ToSchema)]
pub struct LinkEnd {
    /// Its id.
    pub id: i64,
    /// Its name.
    pub name: String,
    /// Where it is.
    pub site_id: Option<i64>,
}

/// A site on the map.
#[derive(Debug, Serialize, ToSchema)]
pub struct SiteOnMap {
    /// Its folder.
    pub id: i64,
    /// Its name.
    pub name: String,
    /// Another name that it has on this map.
    pub label: Option<String>,
    /// Its main switch, or the router or firewall where there is none.
    pub head_id: Option<i64>,
    /// The name of that.
    pub head: Option<String>,
    /// How that is: `up`, `down`, `unreachable` and so on.
    pub state: Option<String>,
    /// Since when (Unix seconds).
    pub since: Option<i64>,
    /// Network devices.
    pub devices: usize,
    /// How many of them are down or cut off, not counting downtime.
    pub down: usize,
    /// All of it is in downtime.
    pub downtime: bool,
    /// How long a ping of its main switch takes, in milliseconds.
    pub latency_ms: Option<f64>,
    /// A redundancy group says that it runs on its backup.
    pub on_backup: bool,
}

/// The links between the sites that the caller sees.
#[utoipa::path(get, path = "/api/v2/maps/places", tag = "maps",
    responses((status = 200, body = Places), (status = 401, body = super::ErrorBody)))]
pub async fn places(State(state): State<AppState>, caller: Caller) -> Result<Json<Places>, ApiError> {
    let tiles = Tiles::load(&state.settings).await.map_err(ApiError::internal)?;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let world = World::read(&mut conn, 1).await.map_err(ApiError::internal)?;
    let sites = seen_sites(&mut conn, &caller, None).await?;
    let links = between(&mut conn, &caller, &world, &sites).await?;
    Ok(Json(Places {
        tiles,
        links,
        now: crate::triggers::now(),
    }))
}

/// The sites in a folder and the links between them.
#[utoipa::path(get, path = "/api/v2/maps/{folder}/sites", tag = "maps",
    params(("folder" = i64, Path, description = "Folder id")),
    responses((status = 200, body = SitesMap), (status = 404, body = super::ErrorBody)))]
pub async fn read(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<Json<SitesMap>, ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let folder = seen(&mut conn, &caller, id).await?;
    let world = World::read(&mut conn, id).await.map_err(ApiError::internal)?;
    let mut sites = seen_sites(&mut conn, &caller, Some(id)).await?;
    let links = between(&mut conn, &caller, &world, &sites).await?;
    // A site without network devices is on it when a circuit leads there.
    let mut devices: BTreeMap<i64, Vec<i64>> = BTreeMap::new();
    for h in world.devices().filter(|h| h.inside) {
        if let Some(site) = h.site_id {
            devices.entry(site).or_default().push(h.id);
        }
    }
    let linked: BTreeSet<i64> = links.iter().flat_map(|l| [l.a, l.b]).collect();
    sites.retain(|id, _| devices.contains_key(id) || linked.contains(id));

    let heads = world.heads();
    let wan = |site: i64| {
        let mine = |(host, _): &&(i64, i64)| devices.get(&site).is_some_and(|d| d.contains(host));
        world.internet.iter().filter(mine).copied().collect::<Vec<_>>()
    };
    let net = Sites {
        sites: sites
            .keys()
            .map(|id| Site {
                id: *id,
                devices: devices.get(id).map_or(0, Vec::len),
            })
            .collect(),
        links: links.iter().map(|l| (l.a, l.b)).collect(),
        internet: sites.keys().copied().filter(|s| !wan(*s).is_empty()).collect(),
        center: world.center(),
    };
    drop(conn);
    let drawing = draw_sites(&state.store, id, &net).await.map_err(failed)?;
    let internet = drawing.main.map(wan).unwrap_or_default();

    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let ports = ports(&mut conn, internet.iter().map(|(_, p)| *p).collect()).await?;
    let nowhere = End {
        host_id: 0,
        port_id: None,
        bundle_id: None,
    };
    let internet = internet
        .into_iter()
        .map(|(host_id, port)| {
            let end = End {
                host_id,
                port_id: Some(port),
                bundle_id: None,
            };
            link(-port, (nowhere, end), None, &world, &ports)
        })
        .collect();
    let ends = links.iter().flat_map(|l| &l.links);
    let ends: BTreeSet<i64> = ends.flat_map(|l| [l.a.host_id, l.b.host_id]).flatten().collect();
    let hosts = ends
        .into_iter()
        .filter_map(|id| world.hosts.get(&id))
        .map(|h| LinkEnd {
            id: h.id,
            name: h.name.clone(),
            site_id: h.site_id,
        })
        .collect();
    let sites = on_map(&mut conn, &caller, id, &world, (&sites, &devices, &heads)).await?;
    Ok(Json(SitesMap {
        id,
        name: folder.name,
        drawing,
        sites,
        links,
        hosts,
        internet,
        now: crate::triggers::now(),
    }))
}

type Known<'a> = (
    &'a BTreeMap<i64, String>,
    &'a BTreeMap<i64, Vec<i64>>,
    &'a BTreeMap<i64, i64>,
);

async fn on_map(
    conn: &mut PgConnection,
    caller: &Caller,
    folder: i64,
    world: &World,
    (sites, devices, heads): Known<'_>,
) -> Result<Vec<SiteOnMap>, ApiError> {
    let scope = scoped(&caller.access.scope);
    let reach = overview::Reach {
        scope: scope.as_deref(),
        folder_id: Some(folder),
    };
    let quiet: BTreeSet<i64> = overview::health(conn, reach)
        .await
        .map_err(ApiError::internal)?
        .into_iter()
        .filter(|h| h.downtime_until.is_some())
        .map(|h| h.host_id)
        .collect();
    let ids: Vec<i64> = sites.keys().filter_map(|s| heads.get(s)).copied().collect();
    let latency: HashMap<i64, f64> = store::latencies(conn, &ids)
        .await
        .map_err(ApiError::internal)?
        .into_iter()
        .collect();
    let on_backup: BTreeSet<i64> = redundancy::list(conn, None, None)
        .await
        .map_err(ApiError::internal)?
        .into_iter()
        .filter(|g| g.known && g.state == "on_backup")
        .map(|g| g.fields.cuts_off.unwrap_or(g.folder_id))
        .collect();
    Ok(sites
        .iter()
        .map(|(id, name)| {
            let own = devices.get(id).map(Vec::as_slice).unwrap_or_default();
            let head = heads.get(id).and_then(|h| world.hosts.get(h));
            let is_down = |h: &&i64| {
                let state = world.hosts.get(*h).map(|h| h.state.as_str());
                matches!(state, Some("down" | "unreachable")) && !quiet.contains(*h)
            };
            SiteOnMap {
                id: *id,
                name: name.clone(),
                label: named(world, |c| c.site_id == Some(*id)),
                head_id: head.map(|h| h.id),
                head: head.map(|h| h.name.clone()),
                state: head.map(|h| h.state.clone()),
                since: head.and_then(|h| h.since),
                devices: own.len(),
                down: own.iter().filter(is_down).count(),
                downtime: !own.is_empty() && own.iter().all(|h| quiet.contains(h)),
                latency_ms: head
                    .filter(|h| h.state == "up")
                    .and_then(|h| latency.get(&h.id).copied()),
                on_backup: on_backup.contains(id),
            }
        })
        .collect())
}

/// The names of the sites that the caller sees, in a folder or anywhere.
async fn seen_sites(
    conn: &mut PgConnection,
    caller: &Caller,
    inside: Option<i64>,
) -> Result<BTreeMap<i64, String>, ApiError> {
    let all = folders::list(conn).await.map_err(ApiError::internal)?;
    let up: HashMap<i64, Option<i64>> = all.iter().map(|f| (f.id, f.parent_id)).collect();
    let below = |id: i64| {
        let mut chain = std::iter::successors(Some(id), |f| up.get(f).copied().flatten());
        inside.is_none_or(|top| chain.any(|f| f == top))
    };
    Ok(all
        .iter()
        .filter(|f| f.is_site && caller.access.scope.sees_folder(f.id) && below(f.id))
        .map(|f| (f.id, f.name.clone()))
        .collect())
}

async fn ports(conn: &mut PgConnection, ids: Vec<i64>) -> Result<HashMap<i64, Port>, ApiError> {
    let all = store::ports(conn, &ids).await.map_err(ApiError::internal)?;
    Ok(all.into_iter().map(|p| (p.id, p)).collect())
}

/// The cables, the circuits and the tunnels between two sites.
#[derive(Default)]
struct Found<'a> {
    cables: Vec<&'a Cable>,
    circuits: Vec<SiteCircuit>,
    tunnels: Vec<Tunnel>,
    /// Devices that exchange routes, and whether they do now.
    sessions: Vec<(Cable, Option<bool>)>,
}

/// Everything between these sites.
async fn between(
    conn: &mut PgConnection,
    caller: &Caller,
    world: &World,
    sites: &BTreeMap<i64, String>,
) -> Result<Vec<SiteLink>, ApiError> {
    let at: HashMap<i64, i64> = world
        .devices()
        .filter(|h| caller.access.scope.sees_folder(h.folder_id))
        .filter_map(|h| Some((h.id, h.site_id.filter(|s| sites.contains_key(s))?)))
        .collect();
    let mut found: BTreeMap<(i64, i64), Found<'_>> = BTreeMap::new();
    let mut by_port: HashMap<i64, i64> = HashMap::new();
    let hidden = world.hidden_links();
    for l in world
        .links
        .iter()
        .filter(|l| hand::is_cable(l) && !hidden.contains(&l.id))
    {
        if let (Some(a), Some(b)) = (at.get(&l.a.host_id), at.get(&l.b.host_id))
            && a != b
        {
            found.entry((*a.min(b), *a.max(b))).or_default().cables.push(l);
            by_port.extend(
                [l.a.port_id, l.b.port_id]
                    .into_iter()
                    .flatten()
                    .map(|p| (p, l.id)),
            );
        }
    }
    let all = circuits::list(conn, None, None)
        .await
        .map_err(ApiError::internal)?;
    for c in all {
        let from = c.folder_id;
        let Some(to) = c.fields.leads_to.filter(|t| *t != from) else {
            continue;
        };
        if sites.contains_key(&from) && sites.contains_key(&to) {
            let link = c.port.as_ref().and_then(|p| by_port.get(&p.id)).copied();
            let one = circuit(caller, c, link);
            found
                .entry((from.min(to), from.max(to)))
                .or_default()
                .circuits
                .push(one);
        }
    }
    let told = tunnels::between(conn).await.map_err(ApiError::internal)?;
    for t in paired(told) {
        if let (Some(a), Some(b)) = (at.get(&t.a), at.get(&t.b))
            && a != b
        {
            found.entry((*a.min(b), *a.max(b))).or_default().tunnels.push(t);
        }
    }
    // Two that exchange routes do so over a link: this says something only
    // where that is not known.
    let sessions = store::sessions(conn).await.map_err(ApiError::internal)?;
    for (cable, up) in exchanges(&sessions, |h| at.contains_key(&h)) {
        if let (Some(a), Some(b)) = (at.get(&cable.a.host_id), at.get(&cable.b.host_id))
            && a != b
        {
            let f = found.entry((*a.min(b), *a.max(b))).or_default();
            if f.cables.is_empty() && f.circuits.is_empty() && f.tunnels.is_empty() {
                f.sessions.push((cable, up));
            }
        }
    }
    let mut ids: Vec<i64> = Vec::new();
    for f in found.values() {
        for l in &f.cables {
            ids.extend([l.a.port_id, l.b.port_id].into_iter().flatten());
        }
    }
    let ports = ports(conn, ids).await?;
    Ok(found
        .into_iter()
        .map(|((a, b), f)| SiteLink {
            a,
            b,
            links: f
                .cables
                .into_iter()
                .map(|l| link(l.id, (l.a, l.b), Some(l), world, &ports))
                .chain(f.tunnels.into_iter().map(|t| tunnel(t, world)))
                .chain(f.sessions.into_iter().map(|(c, up)| session(&c, up, world)))
                .collect(),
            circuits: f.circuits,
        })
        .collect())
}

/// Two devices that exchange routes, as a link.
fn session(c: &Cable, up: Option<bool>, world: &World) -> MapLink {
    let mut out = link(c.id, (c.a, c.b), Some(c), world, &HashMap::new());
    if out.state != "down" {
        match up {
            Some(true) => "up",
            Some(false) => "down",
            None => "unknown",
        }
        .clone_into(&mut out.state);
    }
    out
}

/// A tunnel as a link. Its ends have its names in place of ports.
pub(super) fn tunnel(t: Tunnel, world: &World) -> MapLink {
    let off = |h: i64| {
        let state = world.hosts.get(&h).map(|h| h.state.as_str());
        matches!(state, Some("down" | "unreachable"))
    };
    let end = |host: i64, port: Option<String>| MapEnd {
        host_id: Some(host),
        site_id: None,
        port_id: None,
        port,
        description: None,
        up: None,
    };
    MapLink {
        id: t.id,
        a: end(t.a, t.name_a),
        b: end(t.b, t.name_b),
        basis: if t.both { Basis::BothEnds } else { Basis::OneEnd }
            .as_str()
            .to_owned(),
        sources: vec!["vpn".to_owned()],
        state: match t.up {
            _ if off(t.a) || off(t.b) => "down",
            Some(true) => "up",
            Some(false) => "down",
            None => "unknown",
        }
        .to_owned(),
        faded: false,
        speed_bps: None,
        forward_bps: t.forward_bps,
        back_bps: t.back_bps,
        used: None,
        errors: None,
        read_at: Some(t.at),
        last_seen: Some(t.at),
        change_id: None,
        label: None,
        line: false,
        service: None,
        redundancy: None,
    }
}

fn circuit(caller: &Caller, c: Circuit, link_id: Option<i64>) -> SiteCircuit {
    let state = super::circuits::state(c.port.as_ref());
    let live = c.port.as_ref().filter(|_| state == "up");
    let shown = c
        .port
        .as_ref()
        .filter(|p| caller.access.scope.sees_folder(p.folder_id));
    SiteCircuit {
        id: c.id,
        site_id: c.folder_id,
        used_for: c.fields.used_for.clone(),
        state: if c.port.as_ref().is_some_and(|p| p.host_down) {
            "down".to_owned()
        } else {
            state.to_owned()
        },
        speed_bps: c.fields.down_bps.or(c.port.as_ref().and_then(|p| p.speed_bps)),
        used: live.and_then(|p| super::circuits::load(&c.fields, p)),
        in_bps: live.and_then(|p| p.in_bps),
        out_bps: live.and_then(|p| p.out_bps),
        host_id: shown.map(|p| p.host_id),
        host: shown.map(|p| p.host_name.clone()),
        port: shown.map(|p| p.name.clone()),
        link_id,
        name: c.fields.name,
        provider: c.fields.provider,
    }
}
