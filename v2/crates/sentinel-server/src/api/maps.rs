//! `/api/v2/maps`: the network map of a folder (phase 4, C5). Everyone gets
//! the folders they can see; what a link leads to outside the folder is a box
//! without a name. Tidying up needs `inventory.edit` everywhere, as the map is
//! the same for all. Developer notes: `v2/docs/dev/network-map.md`.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use axum::extract::rejection::QueryRejection;
use axum::extract::{Path, Query, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use sentinel_map::network::Kind;
use sentinel_map::{Drawing, Network};
use sentinel_store::audit::{self, AuditEvent, Outcome};
use sentinel_store::folders;
use sentinel_store::links_between::{End, Link as Cable};
use sentinel_store::maps::{self as store, Port};
use sentinel_store::overview::{self, Reach};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::PgConnection;
use utoipa::{IntoParams, ToSchema};

use super::auth::{Caller, field_error};
use super::status::folders as scoped;
use super::{ApiError, ApiJson, AppState};
use crate::access::Permission;
use crate::maps::{Do, FOLDS, INTERNET, Map, MapError, View, World, draw};

/// The routes.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/", get(list))
        .route("/{folder}", get(read))
        .route("/{folder}/tidy", post(tidy).delete(undo))
}

/// A folder that has a map.
#[derive(Debug, Serialize, ToSchema)]
pub struct MapChoice {
    /// Folder id.
    pub id: i64,
    /// Its name.
    pub name: String,
    /// It is a site.
    pub is_site: bool,
    /// The names of the folders above it that the caller can see, the
    /// highest first.
    pub above: Vec<String>,
    /// How many sites are in it.
    pub sites: usize,
    /// How many routers, firewalls and switches.
    pub devices: usize,
}

/// What to show.
#[derive(Debug, Clone, Copy, Deserialize, IntoParams, ToSchema)]
#[into_params(parameter_in = Query)]
#[serde(default, deny_unknown_fields)]
pub struct ViewRequest {
    /// Switches with only end devices below them.
    pub access: bool,
    /// Access points.
    pub access_points: bool,
    /// Servers, hypervisors and storage.
    pub servers: bool,
    /// How many switches below the same one before the rest are "+ N more":
    /// 3, 6 or 12.
    pub fold: usize,
}

impl Default for ViewRequest {
    fn default() -> Self {
        Self {
            access: true,
            access_points: false,
            servers: false,
            fold: 12,
        }
    }
}

impl ViewRequest {
    fn view(self) -> Result<View, ApiError> {
        if !FOLDS.contains(&self.fold) {
            return Err(field_error("fold", "Choose 3, 6 or 12."));
        }
        Ok(View {
            access: self.access,
            aps: self.access_points,
            servers: self.servers,
            fold: self.fold,
        })
    }
}

/// A map.
#[derive(Debug, Serialize, ToSchema)]
pub struct MapView {
    /// Folder id.
    pub id: i64,
    /// Its name.
    pub name: String,
    /// Goes up when the drawing is another one.
    pub version: i64,
    /// Where everything is. Device -1 is the internet, -2 everything
    /// outside this map.
    pub drawing: Drawing,
    /// The sites on it.
    pub sites: Vec<MapSite>,
    /// The devices on it.
    pub devices: Vec<MapDevice>,
    /// The cables on it.
    pub links: Vec<MapLink>,
    /// Someone tidied up, and the places from before are kept.
    pub tidied: Option<Tidied>,
    /// The caller may change the map.
    pub can_edit: bool,
    /// The time on the server (Unix seconds).
    pub now: i64,
}

/// Who tidied up a map, and when.
#[derive(Debug, Serialize, ToSchema)]
pub struct Tidied {
    /// When (Unix seconds).
    pub at: i64,
    /// Who.
    pub by: String,
}

/// A site on a map.
#[derive(Debug, Serialize, ToSchema)]
pub struct MapSite {
    /// Its folder.
    pub id: i64,
    /// Its name.
    pub name: String,
}

/// A device on a map.
#[derive(Debug, Serialize, ToSchema)]
pub struct MapDevice {
    /// Host id.
    pub id: i64,
    /// Its name.
    pub name: String,
    /// `firewall`, `router`, `switch`, `access_point` or `server`.
    pub kind: String,
    /// Its site.
    pub site_id: Option<i64>,
    /// Its address.
    pub address: Option<String>,
    /// `up`, `down`, `unreachable`, `pending`, `paused`, `disabled`, or
    /// `none` when it is not checked.
    pub state: String,
    /// Since when (Unix seconds).
    pub since: Option<i64>,
    /// The worst of it and its checks: `critical`, `warning`, `unknown`,
    /// `pending`, `ok` or `downtime`; `null` when it is paused or disabled.
    pub health: Option<String>,
    /// How many stations are on its ports, those of other network devices
    /// left out.
    pub stations: i64,
    /// Access points on it that the map does not show.
    pub access_points: usize,
    /// Servers on it that the map does not show.
    pub servers: usize,
}

/// One end of a link.
#[derive(Debug, Serialize, ToSchema)]
pub struct MapEnd {
    /// The host; `null` for the internet and what is outside this map.
    pub host_id: Option<i64>,
    /// Its port, when that is known.
    pub port_id: Option<i64>,
    /// The name of the port.
    pub port: Option<String>,
    /// What people wrote on the device about it.
    pub description: Option<String>,
}

/// A cable on a map.
#[derive(Debug, Serialize, ToSchema)]
pub struct MapLink {
    /// Its id, as in the lines of the drawing.
    pub id: i64,
    /// One end.
    pub a: MapEnd,
    /// The other.
    pub b: MapEnd,
    /// How sure it is: `both_ends`, `one_end`, `person`, `worked_out`; or
    /// `port` for one to the internet.
    pub basis: String,
    /// Who says so: `lldp`, `cdp`, `person`, `mac_table`.
    pub sources: Vec<String>,
    /// `up`, `down` (also when a device on it is), or `unknown`.
    pub state: String,
    /// Nobody has seen it for a day.
    pub faded: bool,
    /// Bits per second.
    pub speed_bps: Option<i64>,
    /// Bits per second from `a` to `b`.
    pub forward_bps: Option<f64>,
    /// Bits per second from `b` to `a`.
    pub back_bps: Option<f64>,
    /// The busier direction in percent of the speed.
    pub used: Option<f64>,
    /// Errors per second, at both ends together.
    pub errors: Option<f64>,
    /// When the traffic was read (Unix seconds).
    pub read_at: Option<i64>,
    /// When the link was seen last (Unix seconds); `null` for one that a
    /// person drew.
    pub last_seen: Option<i64>,
}

fn failed(e: MapError) -> ApiError {
    match e {
        MapError::Gone => not_found(),
        MapError::Nothing => {
            ApiError::Conflict("There is nothing to undo: nobody tidied up this map.".to_owned())
        }
        e => ApiError::internal(e),
    }
}

fn not_found() -> ApiError {
    ApiError::NotFound("The folder was not found.".to_owned())
}

/// The folders with a map: sites, folders with several sites, and the highest
/// the caller can see.
#[utoipa::path(get, path = "/api/v2/maps", tag = "maps",
    responses((status = 200, body = [MapChoice]), (status = 401, body = super::ErrorBody)))]
pub async fn list(State(state): State<AppState>, caller: Caller) -> Result<Json<Vec<MapChoice>>, ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let world = World::read(&mut conn, 1).await.map_err(ApiError::internal)?;
    let all = folders::list(&mut conn).await.map_err(ApiError::internal)?;
    let scope = &caller.access.scope;
    let by_id: BTreeMap<i64, &folders::Folder> = all
        .iter()
        .filter(|f| scope.sees_folder(f.id))
        .map(|f| (f.id, f))
        .collect();
    // From a folder up to the highest that the caller can see.
    let chain = |id: i64| std::iter::successors(by_id.get(&id), |f| by_id.get(&f.parent_id?)).map(|f| f.id);
    let mut devices: HashMap<i64, usize> = HashMap::new();
    for h in world.devices() {
        for f in chain(h.folder_id) {
            *devices.entry(f).or_default() += 1;
        }
    }
    let mut sites: HashMap<i64, usize> = HashMap::new();
    for f in by_id
        .values()
        .filter(|f| f.is_site && devices.contains_key(&f.id))
    {
        for up in chain(f.id) {
            *sites.entry(up).or_default() += 1;
        }
    }
    let count = |id: i64| devices.get(&id).copied().unwrap_or(0);
    let mut out: Vec<MapChoice> = by_id
        .values()
        .filter(|f| count(f.id) > 0)
        .filter(|f| {
            let several = sites.get(&f.id).is_some_and(|n| *n > 1);
            let top = f.parent_id.is_none_or(|p| !by_id.contains_key(&p));
            // Not twice the same: all of it may be in one site.
            let same = by_id.values().any(|s| {
                s.is_site && s.id != f.id && count(s.id) == count(f.id) && chain(s.id).any(|x| x == f.id)
            });
            f.is_site || several || (top && !same)
        })
        .map(|f| {
            let mut above: Vec<String> = chain(f.id)
                .skip(1)
                .filter_map(|id| by_id.get(&id))
                .map(|f| f.name.clone())
                .collect();
            above.reverse();
            MapChoice {
                id: f.id,
                name: f.name.clone(),
                is_site: f.is_site,
                above,
                sites: sites.get(&f.id).copied().unwrap_or(0),
                devices: count(f.id),
            }
        })
        .collect();
    out.sort_by(|a, b| {
        let key = |m: &MapChoice| {
            let mut k: Vec<String> = m.above.iter().map(|s| s.to_lowercase()).collect();
            k.push(m.name.to_lowercase());
            k
        };
        key(a).cmp(&key(b))
    });
    Ok(Json(out))
}

/// The folder, when the caller may see it.
async fn seen(conn: &mut PgConnection, caller: &Caller, id: i64) -> Result<folders::Folder, ApiError> {
    folders::get(conn, id)
        .await
        .map_err(ApiError::internal)?
        .filter(|f| caller.access.scope.sees_folder(f.id))
        .ok_or_else(not_found)
}

/// The map of a folder, as it is now.
#[utoipa::path(get, path = "/api/v2/maps/{folder}", tag = "maps",
    params(("folder" = i64, Path, description = "Folder id"), ViewRequest),
    responses((status = 200, body = MapView), (status = 404, body = super::ErrorBody),
              (status = 422, body = super::ErrorBody)))]
pub async fn read(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
    params: Result<Query<ViewRequest>, QueryRejection>,
) -> Result<Json<MapView>, ApiError> {
    let Query(p) = params.map_err(|e| ApiError::BadRequest(e.body_text()))?;
    show(&state, &caller, id, p.view()?, Do::Keep).await
}

/// Lays a map out again, all but what is pinned. It can be taken back.
#[utoipa::path(post, path = "/api/v2/maps/{folder}/tidy", tag = "maps", request_body = ViewRequest,
    params(("folder" = i64, Path, description = "Folder id")),
    responses((status = 200, body = MapView), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody)))]
pub async fn tidy(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
    ApiJson(p): ApiJson<ViewRequest>,
) -> Result<Json<MapView>, ApiError> {
    let by = caller.user.username.clone();
    change(&state, &caller, id, p, Do::Tidy(by), "map.tidy").await
}

/// Goes back to the places from before someone tidied up.
#[utoipa::path(delete, path = "/api/v2/maps/{folder}/tidy", tag = "maps",
    params(("folder" = i64, Path, description = "Folder id"), ViewRequest),
    responses((status = 200, body = MapView), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody), (status = 409, body = super::ErrorBody)))]
pub async fn undo(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
    params: Result<Query<ViewRequest>, QueryRejection>,
) -> Result<Json<MapView>, ApiError> {
    let Query(p) = params.map_err(|e| ApiError::BadRequest(e.body_text()))?;
    change(&state, &caller, id, p, Do::Undo, "map.undo_tidy").await
}

fn may_edit(caller: &Caller) -> bool {
    caller.access.can_everywhere(Permission::InventoryEdit)
}

async fn change(
    state: &AppState,
    caller: &Caller,
    id: i64,
    p: ViewRequest,
    what: Do,
    action: &str,
) -> Result<Json<MapView>, ApiError> {
    let view = p.view()?;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let folder = seen(&mut conn, caller, id).await?;
    drop(conn);
    if !may_edit(caller) {
        return Err(ApiError::Forbidden);
    }
    let out = show(state, caller, id, view, what).await?;
    let mut tx = state.store.pool().begin().await.map_err(ApiError::internal)?;
    audit::audit(
        &mut tx,
        &caller.actor(),
        &caller.origin(),
        &AuditEvent {
            action,
            outcome: Outcome::Success,
            target: Some(("folder", &id.to_string())),
            detail: json!({ "folder": folder.name, "view": view.variant() }),
        },
    )
    .await
    .map_err(ApiError::internal)?;
    tx.commit().await.map_err(ApiError::internal)?;
    Ok(out)
}

async fn show(
    state: &AppState,
    caller: &Caller,
    id: i64,
    view: View,
    what: Do,
) -> Result<Json<MapView>, ApiError> {
    let now = crate::triggers::now();
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let folder = seen(&mut conn, caller, id).await?;
    let world = World::read(&mut conn, id).await.map_err(ApiError::internal)?;
    drop(conn);
    let net = world.network(view);
    let map = draw(&state.store, id, view, net.clone(), what, now)
        .await
        .map_err(failed)?;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    store::looked(&mut conn, id, &view.variant())
        .await
        .map_err(ApiError::internal)?;
    let scope = scoped(&caller.access.scope);
    let health = overview::health(
        &mut conn,
        Reach {
            scope: scope.as_deref(),
            folder_id: Some(id),
        },
    )
    .await
    .map_err(ApiError::internal)?;
    let health: HashMap<i64, String> = health
        .into_iter()
        .map(|h| {
            let state = if h.downtime_until.is_some() {
                "downtime".to_owned()
            } else {
                h.state
            };
            (h.host_id, state)
        })
        .collect();
    let ids: Vec<i64> = net.devices.iter().map(|d| d.id).filter(|d| *d > 0).collect();
    let stations = store::stations(&mut conn, &ids)
        .await
        .map_err(ApiError::internal)?;
    let links = links(&mut conn, &world, &net).await?;
    Ok(Json(MapView {
        id,
        name: folder.name,
        sites: sites(&world, &net),
        devices: devices(&world, &net, &health, &stations.into_iter().collect()),
        links,
        can_edit: may_edit(caller),
        now,
        version: map.version,
        tidied: tidied(&map),
        drawing: map.drawing,
    }))
}

fn tidied(map: &Map) -> Option<Tidied> {
    let (at, by) = map.tidied.clone()?;
    Some(Tidied { at, by })
}

fn sites(world: &World, net: &Network) -> Vec<MapSite> {
    let names: BTreeMap<i64, &str> = world
        .hosts
        .values()
        .filter_map(|h| Some((h.site_id?, h.site.as_deref()?)))
        .collect();
    net.sites
        .iter()
        .filter_map(|s| {
            Some(MapSite {
                id: s.id,
                name: (*names.get(&s.id)?).to_owned(),
            })
        })
        .collect()
}

fn devices(
    world: &World,
    net: &Network,
    health: &HashMap<i64, String>,
    stations: &HashMap<i64, i64>,
) -> Vec<MapDevice> {
    let behind = world.behind(net);
    net.devices
        .iter()
        .filter_map(|d| Some((d, world.hosts.get(&d.id)?)))
        .map(|(d, h)| {
            let (access_points, servers) = behind.get(&d.id).copied().unwrap_or_default();
            MapDevice {
                id: d.id,
                name: h.name.clone(),
                kind: match d.kind {
                    Kind::Firewall => "firewall",
                    Kind::Router => "router",
                    Kind::Switch | Kind::Internet => "switch",
                    Kind::Other if world.is_access_point(d.id) => "access_point",
                    Kind::Other => "server",
                }
                .to_owned(),
                site_id: h.site_id,
                address: h.address.clone(),
                state: h.state.clone(),
                since: h.since,
                health: health.get(&d.id).cloned(),
                stations: stations.get(&d.id).copied().unwrap_or(0),
                access_points,
                servers,
            }
        })
        .collect()
}

/// The links of the drawing, with what goes through them.
async fn links(conn: &mut PgConnection, world: &World, net: &Network) -> Result<Vec<MapLink>, ApiError> {
    let cables: HashMap<i64, &Cable> = world.links.iter().map(|l| (l.id, l)).collect();
    let on: BTreeSet<i64> = net.devices.iter().map(|d| d.id).collect();
    let internet: HashMap<i64, i64> = world.internet.iter().map(|(h, p)| (*p, *h)).collect();
    let mut ids: BTreeSet<i64> = BTreeSet::new();
    for l in &net.links {
        if l.a == INTERNET {
            ids.insert(-l.id);
        } else if let Some(c) = cables.get(&l.id) {
            // Nothing of a device that is not on the map.
            let own = [c.a, c.b].into_iter().filter(|e| on.contains(&e.host_id));
            ids.extend(own.filter_map(|e| e.port_id));
        }
    }
    let ids: Vec<i64> = ids.into_iter().collect();
    let ports: HashMap<i64, Port> = store::ports(conn, &ids)
        .await
        .map_err(ApiError::internal)?
        .into_iter()
        .map(|p| (p.id, p))
        .collect();
    let nowhere = End {
        host_id: 0,
        port_id: None,
        bundle_id: None,
    };
    Ok(net
        .links
        .iter()
        .filter_map(|l| {
            let hide = |e: End| if on.contains(&e.host_id) { e } else { nowhere };
            if l.a == INTERNET {
                let end = End {
                    host_id: *internet.get(&-l.id)?,
                    port_id: Some(-l.id),
                    bundle_id: None,
                };
                return Some(link(l.id, (nowhere, end), None, world, &ports));
            }
            let c = cables.get(&l.id)?;
            Some(link(l.id, (hide(c.a), hide(c.b)), Some(c), world, &ports))
        })
        .collect())
}

fn link(
    id: i64,
    (a, b): (End, End),
    cable: Option<&Cable>,
    world: &World,
    ports: &HashMap<i64, Port>,
) -> MapLink {
    let port = |e: End| e.port_id.and_then(|p| ports.get(&p));
    let end = |e: End| MapEnd {
        host_id: (e.host_id > 0).then_some(e.host_id),
        port_id: e.port_id.filter(|p| ports.contains_key(p)),
        port: port(e).map(|p| p.name.clone()),
        description: port(e).map(|p| p.description.clone()).filter(|d| !d.is_empty()),
    };
    let (pa, pb) = (port(a), port(b));
    let gone = |e: End| {
        world
            .hosts
            .get(&e.host_id)
            .is_some_and(|h| matches!(h.state.as_str(), "down" | "unreachable"))
    };
    let shut = |p: &Port| !matches!(p.oper_status.as_str(), "up" | "unknown" | "testing" | "dormant");
    let both = [pa, pb];
    let mut known = both.iter().flatten();
    let state = if gone(a) || gone(b) || known.clone().any(|p| shut(p)) {
        "down"
    } else if known.any(|p| p.oper_status == "up") {
        "up"
    } else {
        "unknown"
    };
    // What both ends counted is the same; the later one counts.
    let read = |p: Option<&Port>| p.and_then(|p| p.read_at);
    let (forward_bps, back_bps) = if read(pa) >= read(pb) {
        (pa.and_then(|p| p.going), pa.and_then(|p| p.coming))
    } else {
        (pb.and_then(|p| p.coming), pb.and_then(|p| p.going))
    };
    let speed_bps = both
        .iter()
        .flatten()
        .filter_map(|p| p.speed_bps)
        .filter(|s| *s > 0)
        .min();
    let most = forward_bps.into_iter().chain(back_bps).reduce(f64::max);
    let errors = both
        .iter()
        .flatten()
        .filter_map(|p| p.errors)
        .reduce(|x, y| x + y);
    MapLink {
        id,
        a: end(a),
        b: end(b),
        basis: cable.map_or("port", |c| c.basis.as_str()).to_owned(),
        sources: cable.map(|c| c.sources.clone()).unwrap_or_default(),
        state: state.to_owned(),
        faded: cable.is_some_and(|c| c.faded),
        speed_bps,
        forward_bps,
        back_bps,
        used: most
            .zip(speed_bps)
            .map(|(m, s)| (m / s as f64 * 100.0).min(100.0)),
        errors,
        read_at: read(pa).max(read(pb)),
        last_seen: cable.and_then(|c| c.last_seen),
    }
}
