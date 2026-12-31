//! `/api/v2/maps`: the network map of a folder (phase 4, C5). Everyone gets
//! the folders they can see; what a link leads to outside the folder is a box
//! without a name. Tidying up needs `inventory.edit` everywhere, as the map is
//! the same for all. Developer notes: `v2/docs/dev/network-map.md`.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use axum::extract::rejection::QueryRejection;
use axum::extract::{Path, Query, State};
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use sentinel_map::keep::Refused;
use sentinel_map::network::Kind;
use sentinel_map::{Drawing, Ground, Network, Put};
use sentinel_store::audit::{self, AuditEvent, Outcome};
use sentinel_store::folders;
use sentinel_store::found_parents::Pair;
use sentinel_store::links_between::{End, Link as Cable};
use sentinel_store::map_changes::{self, Change, Followed};
use sentinel_store::maps::{self as store, Port};
use sentinel_store::overview::{self, Reach};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::PgConnection;
use utoipa::{IntoParams, ToSchema};

use super::auth::{Caller, field_error};
use super::site_map::tunnel;
use super::status::folders as scoped;
use super::{ApiError, ApiJson, AppState};
use crate::access::{Permission, Scope};
use crate::maps::fast::{Fast, Wanted};
use crate::maps::hand::{self, Drawn, Spot};
use crate::maps::reached;
use crate::maps::tunnels::Tunnel;
use crate::maps::{
    Do, FOLDS, Group, INTERNET, Map, MapError, Role, View, World, draw, neighbor, preview as try_out,
};

/// The routes.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/", get(list))
        .route("/places", get(super::site_map::places))
        .route(
            "/address-search",
            get(super::address_search::read).post(super::address_search::find),
        )
        .route("/{folder}", get(read))
        .route("/{folder}/sites", get(super::site_map::read))
        .route("/{folder}/tidy", post(tidy).delete(undo))
        .route("/{folder}/changes", post(save))
        .route("/{folder}/changes/preview", post(preview))
}

/// The route under a host.
pub fn host_routes() -> Router<AppState> {
    Router::new().route("/{id}/map", get(of_host))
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
    /// How many of them are down or cut off; not those in downtime.
    pub down: usize,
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
    /// What the frames are: `site`, `role` for none, or `vlan`.
    pub group: Group,
    /// Only the devices that route, linked where one has the other in its
    /// ARP table.
    pub routing: bool,
    /// Somebody looks at the map right now: read its ports every ten
    /// seconds, until a minute after the last request that says so.
    pub watching: bool,
}

impl Default for ViewRequest {
    fn default() -> Self {
        Self {
            access: true,
            access_points: false,
            servers: false,
            fold: 6,
            group: Group::Site,
            routing: false,
            watching: false,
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
            group: self.group,
            routing: self.routing,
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
    /// outside this map, and one below -1000 another site: -1005 is that
    /// with the id 5.
    pub drawing: Drawing,
    /// The sites on it.
    pub sites: Vec<MapSite>,
    /// The sites outside this map that something on it is linked to, as far
    /// as the caller sees them.
    pub neighbors: Vec<MapNeighbor>,
    /// The devices on it.
    pub devices: Vec<MapDevice>,
    /// The cables on it.
    pub links: Vec<MapLink>,
    /// Someone tidied up, and the places from before are kept.
    pub tidied: Option<Tidied>,
    /// What people changed by hand, in this order.
    pub changes: Vec<MapChange>,
    /// Goes up when somebody saves changes by hand.
    pub revision: i64,
    /// Who did last, and when.
    pub changed: Option<Tidied>,
    /// What the frames are.
    pub group: Group,
    /// Only the devices that route are on it.
    pub routing: bool,
    /// The caller may change the map.
    pub can_edit: bool,
    /// The time on the server (Unix seconds).
    pub now: i64,
}

/// A site outside a map.
#[derive(Debug, Serialize, ToSchema)]
pub struct MapNeighbor {
    /// Its id.
    pub id: i64,
    /// Its name.
    pub name: String,
}

/// Something that was changed by hand.
#[derive(Debug, Serialize, ToSchema)]
pub struct MapChange {
    /// Its id. That of a note or zone is the one in the drawing.
    pub id: i64,
    /// `move`, `name`, `center`, `hide`, `note`, `zone` or `link`.
    pub kind: String,
    /// What was moved, named or hidden, or one end of a link.
    pub host_id: Option<i64>,
    /// Its name; `null` when it is not in this folder.
    pub host: Option<String>,
    /// The other end of a link that was drawn or hidden.
    pub other_id: Option<i64>,
    /// Its name; `null` when it is not in this folder.
    pub other: Option<String>,
    /// The site that has another name here.
    pub site_id: Option<i64>,
    /// Its real name.
    pub site: Option<String>,
    /// A link that is hidden, or the cable that was drawn.
    pub link_id: Option<i64>,
    /// It is a cable, and other maps show it too.
    pub cable: bool,
    /// The name, the note, or what a link is.
    pub words: String,
    /// Where somebody put it.
    pub spot: Option<MapSpot>,
    /// The service that gives a link its color.
    pub service_id: Option<i64>,
    /// Who did it.
    pub by: String,
    /// When (Unix seconds).
    pub at: i64,
}

/// Where something is, as a slot of a grid of the drawing.
#[derive(Debug, Clone, Copy, Serialize, ToSchema)]
pub struct MapSpot {
    /// Which grid; `null` for a device, which stays in its own.
    pub ground: Option<Ground>,
    /// The row.
    pub row: i32,
    /// The half column.
    pub column: i32,
    /// How many rows a zone has.
    pub rows: i32,
    /// How many half columns a note or zone has.
    pub units: i32,
}

/// Something to change.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ChangeRequest {
    /// Puts a device somewhere in its frame, where it stays.
    Move {
        /// The device.
        host_id: i64,
        /// The row.
        row: i32,
        /// The half column.
        column: i32,
    },
    /// Another name on this map, for a device or a site.
    Name {
        /// The device.
        host_id: Option<i64>,
        /// Or the site.
        site_id: Option<i64>,
        /// The name.
        name: String,
    },
    /// Puts a site in the middle, with the others around it.
    Center {
        /// The site.
        site_id: i64,
    },
    /// Leaves a device or a link out.
    Hide {
        /// The device.
        host_id: Option<i64>,
        /// Or the link.
        link_id: Option<i64>,
    },
    /// Writes something on the map.
    Note {
        /// Which grid.
        ground: Ground,
        /// The row.
        row: i32,
        /// The half column.
        column: i32,
        /// What it says.
        text: String,
    },
    /// Names a part of a frame.
    Zone {
        /// Which grid.
        ground: Ground,
        /// The first row.
        row: i32,
        /// The first half column.
        column: i32,
        /// How many rows.
        rows: i32,
        /// How many half columns.
        units: i32,
        /// Its name.
        name: String,
    },
    /// Draws a link.
    Link {
        /// One end.
        from: i64,
        /// The other.
        to: i64,
        /// What it is.
        #[serde(default)]
        label: String,
        /// It is a cable: other maps show it too.
        #[serde(default)]
        cable: bool,
        /// The port of a cable.
        from_port: Option<i64>,
        /// The port at the other end.
        to_port: Option<i64>,
        /// The service that gives it its color.
        service_id: Option<i64>,
    },
}

/// Changes to a map.
#[derive(Debug, Clone, Default, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ChangesRequest {
    /// What the caller is looking at.
    #[serde(default)]
    pub view: ViewRequest,
    /// The `revision` of the map that they began with.
    #[serde(default)]
    pub revision: i64,
    /// Ids of changes to take back.
    #[serde(default)]
    pub remove: Vec<i64>,
    /// New ones. One takes the place of an earlier one about the same.
    #[serde(default)]
    pub add: Vec<ChangeRequest>,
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
    /// Another name that it has on this map.
    pub label: Option<String>,
}

/// A device on a map.
#[derive(Debug, Serialize, ToSchema)]
pub struct MapDevice {
    /// Host id.
    pub id: i64,
    /// Its name.
    pub name: String,
    /// Another name that it has on this map.
    pub label: Option<String>,
    /// `firewall`, `router`, `switch`, `access_point`, `server` or
    /// `hypervisor`.
    pub kind: String,
    /// Its site.
    pub site_id: Option<i64>,
    /// The site it runs at, when that is not its own.
    pub runs_at: Option<String>,
    /// The VLAN that its address is in, when the map is grouped by VLAN.
    pub vlan: Option<i64>,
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
    /// Hypervisors on it that the map does not show.
    pub hypervisors: usize,
}

/// One end of a link.
#[derive(Debug, Serialize, ToSchema)]
pub struct MapEnd {
    /// The host; `null` for the internet and what is outside this map.
    pub host_id: Option<i64>,
    /// The other site that it is in, when that has a box of its own.
    pub site_id: Option<i64>,
    /// Its port, when that is known.
    pub port_id: Option<i64>,
    /// The name of the port.
    pub port: Option<String>,
    /// What people wrote on the device about it.
    pub description: Option<String>,
    /// Whether the port is up; `null` when the device does not say.
    pub up: Option<bool>,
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
    /// How sure it is: `both_ends`, `one_end`, `person`, `worked_out`;
    /// `port` for one to the internet; or `reached` when nobody has seen a link,
    /// and `a` is a host that is reached through `b`.
    pub basis: String,
    /// Who says so: `lldp`, `cdp`, `person`, `mac_table`, `arp` between
    /// two devices that route, `vpn` for a
    /// tunnel between two sites, `ospf` and `bgp` for two that exchange routes.
    /// With the basis `reached`: `person`, `links` or `traceroute`.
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
    /// The change that drew it.
    pub change_id: Option<i64>,
    /// What it is, when somebody drew it.
    pub label: Option<String>,
    /// Somebody drew it, and it is no cable.
    pub line: bool,
    /// The service that gives it its color.
    pub service: Option<MapService>,
    /// What it is in a redundancy group: `pair` between the two devices of a
    /// pair, `standby` while it waits, or `in_use` when it is a backup that
    /// carries the traffic now.
    pub redundancy: Option<String>,
}

/// A service that gives a link its color.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct MapService {
    /// Its id.
    pub id: i64,
    /// Its name.
    pub name: String,
    /// The host it is on.
    pub host_id: i64,
    /// `ok`, `warning`, `critical`, `unknown`, `pending`, or `off`.
    pub state: String,
}

pub(super) fn failed(e: MapError) -> ApiError {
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
    let quiet: BTreeSet<i64> = overview::health(
        &mut conn,
        Reach {
            scope: scoped(&caller.access.scope).as_deref(),
            folder_id: None,
        },
    )
    .await
    .map_err(ApiError::internal)?
    .into_iter()
    .filter(|h| h.downtime_until.is_some())
    .map(|h| h.host_id)
    .collect();
    Ok(Json(choices(&world, &all, &caller.access.scope, &quiet)))
}

/// Where a host is on a map.
#[derive(Debug, Serialize, ToSchema)]
pub struct HostMap {
    /// The folder of the smallest map with it: that of its site, as a rule.
    /// Null when it is on none.
    pub folder: Option<i64>,
}

/// The map that shows a host.
#[utoipa::path(get, path = "/api/v2/hosts/{id}/map", tag = "maps",
    params(("id" = i64, Path, description = "Host id")),
    responses((status = 200, body = HostMap), (status = 404, body = super::ErrorBody)))]
pub async fn of_host(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<Json<HostMap>, ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    super::ports::seen(&mut conn, &caller, id).await?;
    let world = World::read(&mut conn, 1).await.map_err(ApiError::internal)?;
    let Some(mut at) = world.devices().find(|h| h.id == id).map(|h| h.folder_id) else {
        return Ok(Json(HostMap { folder: None }));
    };
    let all = folders::list(&mut conn).await.map_err(ApiError::internal)?;
    let maps: BTreeSet<i64> = choices(&world, &all, &caller.access.scope, &BTreeSet::new())
        .iter()
        .map(|m| m.id)
        .collect();
    loop {
        // Somebody may have hidden it on one map and not on the next.
        if maps.contains(&at) {
            let changes = map_changes::list(&mut conn, at)
                .await
                .map_err(ApiError::internal)?;
            if !hand::hidden_hosts(&changes).contains(&id) {
                return Ok(Json(HostMap { folder: Some(at) }));
            }
        }
        match all.iter().find(|f| f.id == at).and_then(|f| f.parent_id) {
            Some(up) => at = up,
            None => return Ok(Json(HostMap { folder: None })),
        }
    }
}

/// `quiet`: hosts that do not count as down.
fn choices(world: &World, all: &[folders::Folder], scope: &Scope, quiet: &BTreeSet<i64>) -> Vec<MapChoice> {
    let by_id: BTreeMap<i64, &folders::Folder> = all
        .iter()
        .filter(|f| scope.sees_folder(f.id))
        .map(|f| (f.id, f))
        .collect();
    // From a folder up to the highest that the caller can see.
    let chain = |id: i64| std::iter::successors(by_id.get(&id), |f| by_id.get(&f.parent_id?)).map(|f| f.id);
    let mut devices: HashMap<i64, usize> = HashMap::new();
    let mut down: HashMap<i64, usize> = HashMap::new();
    for h in world.devices() {
        let is_down = matches!(h.state.as_str(), "down" | "unreachable") && !quiet.contains(&h.id);
        for f in chain(h.folder_id) {
            *devices.entry(f).or_default() += 1;
            *down.entry(f).or_default() += usize::from(is_down);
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
                down: down.get(&f.id).copied().unwrap_or(0),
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
    out
}

/// The folder, when the caller may see it.
pub(super) async fn seen(
    conn: &mut PgConnection,
    caller: &Caller,
    id: i64,
) -> Result<folders::Folder, ApiError> {
    folders::get(conn, id)
        .await
        .map_err(ApiError::internal)?
        .filter(|f| caller.access.scope.sees_folder(f.id))
        .ok_or_else(not_found)
}

/// Most changes in one go.
const MOST: usize = 500;

/// What someone asks for, checked. New cables come with their ports.
async fn wanted(
    conn: &mut PgConnection,
    world: &World,
    by: &str,
    add: Vec<ChangeRequest>,
) -> Result<(Vec<Change>, Vec<Drawn>), ApiError> {
    if add.len() > MOST {
        return Err(field_error("add", &format!("At most {MOST} changes at a time.")));
    }
    let now = crate::triggers::now();
    let inside = |id: i64| match world.hosts.get(&id) {
        Some(h) if h.inside => Ok(id),
        _ => Err(field_error("add", "A device is not on this map any more.")),
    };
    let words = |s: &str, most: usize| {
        let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
        if s.is_empty() || s.chars().count() > most {
            return Err(field_error("add", &format!("Write 1 to {most} characters.")));
        }
        Ok(s)
    };
    let mut out = Vec::new();
    let mut cables = Vec::new();
    for (index, c) in add.into_iter().enumerate() {
        let new = |kind| hand::unsaved(kind, by, now);
        let put = |ground, row: i32, column: i32, rows: i32, units: i32| {
            hand::at(Spot {
                ground,
                row: row.clamp(0, 500),
                column: column.clamp(0, 500),
                rows: rows.clamp(0, 50),
                units: units.clamp(0, 500),
            })
        };
        let site = |s: i64| world.hosts.values().any(|h| h.inside && h.site_id == Some(s));
        out.push(match c {
            ChangeRequest::Move { host_id, row, column } => Change {
                host_id: Some(inside(host_id)?),
                spot: put(None, row, column, 0, 0),
                ..new("move")
            },
            ChangeRequest::Name {
                host_id,
                site_id,
                name,
            } => {
                let (host_id, site_id) = match (host_id, site_id) {
                    (Some(h), None) => (Some(inside(h)?), None),
                    (None, Some(s)) if site(s) => (None, Some(s)),
                    _ => return Err(field_error("add", "Name one device or one site of this map.")),
                };
                Change {
                    host_id,
                    site_id,
                    words: words(&name, hand::NAME)?,
                    ..new("name")
                }
            }
            ChangeRequest::Center { site_id } if site(site_id) => Change {
                site_id: Some(site_id),
                ..new("center")
            },
            ChangeRequest::Center { .. } => {
                return Err(field_error("add", "Choose a site of this map."));
            }
            ChangeRequest::Hide {
                host_id: Some(h),
                link_id: None,
            } => Change {
                host_id: Some(inside(h)?),
                ..new("hide")
            },
            ChangeRequest::Hide {
                host_id: None,
                link_id: Some(l),
            } => {
                let link = world.links.iter().find(|x| x.id == l && l < hand::LINE);
                let link = link.ok_or_else(|| field_error("add", "A link is not on this map any more."))?;
                let ends = [link.a.host_id, link.b.host_id];
                if ends.iter().all(|h| inside(*h).is_err()) {
                    return Err(field_error("add", "A link is not on this map any more."));
                }
                Change {
                    host_id: Some(ends[0]),
                    other_id: Some(ends[1]),
                    link_id: Some(l),
                    ..new("hide")
                }
            }
            ChangeRequest::Hide { .. } => {
                return Err(field_error("add", "Hide one device or one link."));
            }
            ChangeRequest::Note {
                ground,
                row,
                column,
                text,
            } => {
                let text = words(&text, hand::NOTE)?;
                Change {
                    spot: put(Some(ground), row, column, 0, hand::note_units(&text)),
                    words: text,
                    ..new("note")
                }
            }
            ChangeRequest::Zone {
                ground,
                row,
                column,
                rows,
                units,
                name,
            } => Change {
                spot: put(Some(ground), row, column, rows.max(1), units.max(2)),
                words: words(&name, hand::NAME)?,
                ..new("zone")
            },
            ChangeRequest::Link {
                from,
                to,
                label,
                cable,
                from_port,
                to_port,
                service_id,
            } => {
                if from == to {
                    return Err(field_error("add", "A link needs two devices."));
                }
                let (from, to) = (inside(from)?, inside(to)?);
                if let Some(s) = service_id {
                    let found = map_changes::followed(conn, &[s])
                        .await
                        .map_err(ApiError::internal)?;
                    if found.first().is_none_or(|f| inside(f.host_id).is_err()) {
                        return Err(field_error("add", "The service is not on this map any more."));
                    }
                }
                if cable {
                    let ends = [(from, from_port), (to, to_port)];
                    free_ports(conn, world, ends, &cables).await?;
                    cables.push(Drawn {
                        index,
                        from: ends[0],
                        to: ends[1],
                    });
                }
                Change {
                    host_id: Some(from),
                    other_id: Some(to),
                    words: if label.trim().is_empty() {
                        String::new()
                    } else {
                        words(&label, hand::NAME)?
                    },
                    service_id,
                    cable,
                    ..new("link")
                }
            }
        });
    }
    Ok((out, cables))
}

/// The ports are of these hosts, and in no other cable. One that is not
/// certain gives way.
async fn free_ports(
    conn: &mut PgConnection,
    world: &World,
    ends: [(i64, Option<i64>); 2],
    new: &[Drawn],
) -> Result<(), ApiError> {
    for (host, port) in ends {
        let Some(port) = port else { continue };
        if !store::has_port(conn, host, port)
            .await
            .map_err(ApiError::internal)?
        {
            return Err(field_error("add", "The port is not on that device any more."));
        }
        let certain = world.links.iter().filter(|l| !l.gives_way());
        let kept = certain.flat_map(|l| [l.a.port_id, l.b.port_id]);
        let drawn = new.iter().flat_map(|d| [d.from.1, d.to.1]);
        if kept.chain(drawn).any(|p| p == Some(port)) {
            return Err(field_error("add", "The port already has a cable."));
        }
    }
    Ok(())
}

fn refused(put: Put, why: Refused) -> ApiError {
    ApiError::Conflict(
        match (why, put) {
            (Refused::InTheWay, _) => "There is another zone. Zones can't overlap.",
            (Refused::Unknown, Put::Zone { .. }) => "The place of a zone is not on this map any more.",
            (Refused::Unknown, _) => "The place of a note is not on this map any more.",
        }
        .to_owned(),
    )
}

/// Somebody else saved since the caller began.
fn too_late(world: &World) -> ApiError {
    let by = world.revision.last.as_ref().map_or("Someone", |l| l.0.as_str());
    ApiError::Conflict(format!("{by} changed this map meanwhile."))
}

/// What a change by hand leads to, tried out.
struct Tried {
    folder: folders::Folder,
    world: World,
    before: Vec<Change>,
    cables: Vec<Drawn>,
    net: Network,
    map: Map,
}

async fn attempt(
    state: &AppState,
    caller: &Caller,
    id: i64,
    p: ChangesRequest,
    now: i64,
) -> Result<(View, Tried), ApiError> {
    let view = p.view.view()?;
    if !view.by_hand() {
        return Err(field_error(
            "view",
            "Group the map by site, with layers 2 and 3, to change it by hand.",
        ));
    }
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let folder = seen(&mut conn, caller, id).await?;
    if !may_edit(caller) {
        return Err(ApiError::Forbidden);
    }
    let mut world = World::read(&mut conn, id).await.map_err(ApiError::internal)?;
    if world.revision.n != p.revision {
        return Err(too_late(&world));
    }
    let before = world.hand.clone();
    // A port of a cable that is taken back is free again.
    world.apply(hand::merged(&before, &p.remove, Vec::new()));
    let (add, cables) = wanted(&mut conn, &world, &caller.user.username, p.add).await?;
    drop(conn);
    world.apply(hand::merged(&before, &p.remove, add));
    world.give_way(&cables);
    let net = world.network(view);
    let (map, applied) = try_out(&state.store, id, view, net.clone(), world.puts(), now)
        .await
        .map_err(failed)?;
    if let Some((put, why)) = applied.refused.first() {
        return Err(refused(*put, *why));
    }
    if map.drawing.plain {
        return Err(ApiError::Conflict(
            "The map can't be drawn that way. Undo the last change.".to_owned(),
        ));
    }
    Ok((
        view,
        Tried {
            folder,
            world,
            before,
            cables,
            net,
            map,
        },
    ))
}

/// How the map would look with these changes. Nothing is saved, and new ones
/// get ids for now.
#[utoipa::path(post, path = "/api/v2/maps/{folder}/changes/preview", tag = "maps",
    request_body = ChangesRequest, params(("folder" = i64, Path, description = "Folder id")),
    responses((status = 200, body = MapView), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody), (status = 409, body = super::ErrorBody),
              (status = 422, body = super::ErrorBody)))]
pub async fn preview(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
    ApiJson(p): ApiJson<ChangesRequest>,
) -> Result<Json<MapView>, ApiError> {
    let now = crate::triggers::now();
    let (view, t) = attempt(&state, &caller, id, p, now).await?;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    answer(
        &mut conn,
        &caller,
        t.folder,
        view,
        (&t.world, &t.net, t.map),
        None,
        now,
    )
    .await
}

/// Changes a map by hand, for everyone: all of it, or, when somebody else
/// saved since `revision`, nothing (409).
#[utoipa::path(post, path = "/api/v2/maps/{folder}/changes", tag = "maps",
    request_body = ChangesRequest, params(("folder" = i64, Path, description = "Folder id")),
    responses((status = 200, body = MapView), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody), (status = 409, body = super::ErrorBody),
              (status = 422, body = super::ErrorBody)))]
pub async fn save(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
    ApiJson(p): ApiJson<ChangesRequest>,
) -> Result<Json<MapView>, ApiError> {
    let now = crate::triggers::now();
    let (view, t) = attempt(&state, &caller, id, p, now).await?;
    let mut tx = state.store.pool().begin().await.map_err(ApiError::internal)?;
    store::lock(&mut tx, id).await.map_err(ApiError::internal)?;
    if map_changes::revision(&mut tx, id)
        .await
        .map_err(ApiError::internal)?
        .n
        != t.world.revision.n
    {
        return Err(ApiError::Conflict(
            "Someone changed this map meanwhile.".to_owned(),
        ));
    }
    let after = &t.world.hand;
    let by = &caller.user.username;
    hand::save(&mut tx, id, &t.before, after, &t.cables, by)
        .await
        .map_err(ApiError::internal)?;
    let all = changes(&t.world);
    let done: Vec<_> = all.iter().filter(|c| c.id >= hand::UNSAVED).collect();
    let back: Vec<_> = t
        .before
        .iter()
        .filter(|b| after.iter().all(|a| a.id != b.id))
        .map(|b| json!({ "kind": b.kind, "host_id": b.host_id, "site_id": b.site_id, "words": b.words }))
        .collect();
    audit::audit(
        &mut tx,
        &caller.actor(),
        &caller.origin(),
        &AuditEvent {
            action: "map.edit",
            outcome: Outcome::Success,
            target: Some(("folder", &id.to_string())),
            detail: json!({ "folder": t.folder.name, "changed": done, "taken_back": back }),
        },
    )
    .await
    .map_err(ApiError::internal)?;
    tx.commit().await.map_err(ApiError::internal)?;
    show(&state, &caller, id, view, Do::Keep, None).await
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
    fast: Option<Extension<Fast>>,
    params: Result<Query<ViewRequest>, QueryRejection>,
) -> Result<Json<MapView>, ApiError> {
    let Query(p) = params.map_err(|e| ApiError::BadRequest(e.body_text()))?;
    let fast = fast.map(|Extension(f)| f).filter(|_| p.watching);
    show(&state, &caller, id, p.view()?, Do::Keep, fast.as_ref()).await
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
    let out = show(state, caller, id, view, what, None).await?;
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
    fast: Option<&Fast>,
) -> Result<Json<MapView>, ApiError> {
    let now = crate::triggers::now();
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let folder = seen(&mut conn, caller, id).await?;
    let mut world = World::read(&mut conn, id).await.map_err(ApiError::internal)?;
    world.arrange(&mut conn, view).await.map_err(ApiError::internal)?;
    drop(conn);
    let net = world.network(view);
    let map = draw(&state.store, id, view, net.clone(), world.puts(), what, now)
        .await
        .map_err(failed)?;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    answer(&mut conn, caller, folder, view, (&world, &net, map), fast, now).await
}

/// Puts names, states and traffic to a drawing.
async fn answer(
    conn: &mut PgConnection,
    caller: &Caller,
    folder: folders::Folder,
    view: View,
    (world, net, map): (&World, &Network, Map),
    fast: Option<&Fast>,
    now: i64,
) -> Result<Json<MapView>, ApiError> {
    let id = folder.id;
    store::looked(conn, id, &view.variant())
        .await
        .map_err(ApiError::internal)?;
    let scope = scoped(&caller.access.scope);
    let health = overview::health(
        conn,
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
    let stations = store::stations(conn, &ids).await.map_err(ApiError::internal)?;
    let neighbors = neighbors(world, net, caller);
    let links = links(conn, world, net, &neighbors, fast).await?;
    Ok(Json(MapView {
        id,
        name: folder.name,
        sites: sites(world, net),
        neighbors,
        devices: devices(world, net, &health, &stations.into_iter().collect()),
        links,
        group: view.group,
        routing: view.routing,
        can_edit: may_edit(caller),
        now,
        version: map.version,
        tidied: tidied(&map),
        changes: changes(world),
        revision: world.revision.n,
        changed: world.revision.last.clone().map(|(by, at)| Tidied { at, by }),
        drawing: map.drawing,
    }))
}

fn tidied(map: &Map) -> Option<Tidied> {
    let (at, by) = map.tidied.clone()?;
    Some(Tidied { at, by })
}

/// The name that something has on this map, when it is another.
pub(super) fn named(world: &World, about: impl Fn(&Change) -> bool) -> Option<String> {
    let mut names = world.hand.iter().filter(|c| c.kind == "name");
    names.find(|c| about(c)).map(|c| c.words.clone())
}

fn changes(world: &World) -> Vec<MapChange> {
    let host = |id: Option<i64>| {
        let h = world.hosts.get(&id?).filter(|h| h.inside)?;
        Some(h.name.clone())
    };
    let site = |id: Option<i64>| {
        let mut own = world.hosts.values().filter(|h| h.inside && h.site_id == id);
        own.next().and_then(|h| h.site.clone())
    };
    let seen = |c: &Change| c.host_id.filter(|_| host(c.host_id).is_some());
    world
        .hand
        .iter()
        .map(|c| MapChange {
            id: c.id,
            kind: c.kind.clone(),
            host_id: seen(c),
            host: host(c.host_id),
            other_id: c.other_id.filter(|_| host(c.other_id).is_some()),
            other: host(c.other_id),
            site_id: c.site_id,
            site: c.site_id.and_then(|s| site(Some(s))),
            link_id: c.link_id,
            cable: c.cable,
            words: c.words.clone(),
            spot: hand::spot(c).map(|s| MapSpot {
                ground: s.ground,
                row: s.row,
                column: s.column,
                rows: s.rows,
                units: s.units,
            }),
            service_id: c.service_id,
            by: c.by.clone(),
            at: c.at,
        })
        .collect()
}

fn sites(world: &World, net: &Network) -> Vec<MapSite> {
    let names: BTreeMap<i64, &str> = world
        .hosts
        .values()
        .filter_map(|h| Some((h.site_id?, h.site.as_deref()?)))
        .collect();
    let on = net.devices.iter().filter_map(|d| world.hosts.get(&d.id)?.site_id);
    on.collect::<BTreeSet<i64>>()
        .into_iter()
        .filter_map(|id| {
            Some(MapSite {
                id,
                name: (*names.get(&id)?).to_owned(),
                label: named(world, |c| c.site_id == Some(id)),
            })
        })
        .collect()
}

fn neighbors(world: &World, net: &Network, caller: &Caller) -> Vec<MapNeighbor> {
    let of = |id: i64| world.hosts.values().find(|h| h.site_id == Some(id))?.site.clone();
    net.devices
        .iter()
        .filter_map(|d| neighbor(d.id))
        .filter(|s| caller.access.scope.sees_folder(*s))
        .filter_map(|id| Some(MapNeighbor { id, name: of(id)? }))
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
            let on_it = behind.get(&d.id).copied().unwrap_or_default();
            MapDevice {
                id: d.id,
                name: h.name.clone(),
                label: named(world, |c| c.host_id == Some(d.id)),
                kind: match d.kind {
                    Kind::Firewall => "firewall",
                    Kind::Router => "router",
                    Kind::Switch | Kind::Internet => "switch",
                    Kind::Other if world.is_access_point(d.id) => "access_point",
                    Kind::Other if world.is_hypervisor(d.id) => "hypervisor",
                    Kind::Other => "server",
                }
                .to_owned(),
                site_id: h.site_id,
                runs_at: h.runs_at.clone(),
                vlan: world.vlans.get(&d.id).copied(),
                address: h.address.clone(),
                state: h.state.clone(),
                since: h.since,
                health: health.get(&d.id).cloned(),
                stations: stations.get(&d.id).copied().unwrap_or(0),
                access_points: on_it.access_points,
                servers: on_it.servers,
                hypervisors: on_it.hypervisors,
            }
        })
        .collect()
}

/// The ports to read often: those of devices that are up.
fn watched(world: &World, ports: &HashMap<i64, Port>) -> Vec<Wanted> {
    let on = |p: &&Port| {
        let host = world.hosts.get(&p.host_id);
        host.is_some_and(|h| matches!(h.state.as_str(), "up" | "none"))
    };
    let mut all: Vec<Wanted> = ports
        .values()
        .filter(on)
        .filter_map(|p| {
            Some(Wanted {
                host: p.host_id,
                port: p.id,
                number: u32::try_from(p.if_index?).ok()?,
                name: p.name.clone(),
                speed: p.speed_bps,
            })
        })
        .collect();
    // The same ones every time, when a device has too many.
    all.sort_by_key(|w| w.port);
    all
}

/// The links of the drawing, with what goes through them.
async fn links(
    conn: &mut PgConnection,
    world: &World,
    net: &Network,
    neighbors: &[MapNeighbor],
    fast: Option<&Fast>,
) -> Result<Vec<MapLink>, ApiError> {
    let cables: HashMap<i64, &Cable> = world.links.iter().map(|l| (l.id, l)).collect();
    let reached: HashMap<i64, &Pair> = world.reached.iter().map(|r| (reached::id(r), r)).collect();
    let tunnels: HashMap<i64, &Tunnel> = world.tunnels.iter().map(|t| (t.id, t)).collect();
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
            if world.routing.is_some() {
                let under = world.under.get(&(c.a.host_id, c.b.host_id));
                ids.extend(under.into_iter().flatten().flatten().flatten());
            }
        }
    }
    let ids: Vec<i64> = ids.into_iter().collect();
    let mut ports: HashMap<i64, Port> = store::ports(conn, &ids)
        .await
        .map_err(ApiError::internal)?
        .into_iter()
        .map(|p| (p.id, p))
        .collect();
    if let Some(fast) = fast {
        fast.look(watched(world, &ports));
        for p in ports.values_mut() {
            let Some(n) = fast.numbers(p.host_id, p.id) else {
                continue;
            };
            if p.read_at.is_none_or(|at| at <= n.at) {
                (p.coming, p.going, p.errors, p.read_at) = (n.coming, n.going, n.errors, Some(n.at));
            }
        }
    }
    let follow: Vec<i64> = world.hand.iter().filter_map(|c| c.service_id).collect();
    let mut services: HashMap<i64, Followed> = HashMap::new();
    if !follow.is_empty() {
        let found = map_changes::followed(conn, &follow)
            .await
            .map_err(ApiError::internal)?;
        // Its host may have moved to another folder meanwhile.
        let inside = |f: &Followed| world.hosts.get(&f.host_id).is_some_and(|h| h.inside);
        services.extend(found.into_iter().filter(inside).map(|f| (f.id, f)));
    }
    let nowhere = End {
        host_id: 0,
        port_id: None,
        bundle_id: None,
    };
    let roles = world.redundant_links();
    let redundancy = |id: i64| {
        roles.get(&id).map(|r| {
            match r {
                Role::Pair => "pair",
                Role::Standby { in_use: false } => "standby",
                Role::Standby { in_use: true } => "in_use",
            }
            .to_owned()
        })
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
                let mut out = link(l.id, (nowhere, end), None, world, &ports);
                out.redundancy = redundancy(l.id);
                return Some(out);
            }
            if let Some(r) = reached.get(&l.id) {
                return Some(unseen(l.id, r, world));
            }
            let other = neighbor(l.a);
            if let Some(t) = tunnels.get(&l.id) {
                let mut out = tunnel((*t).clone(), world);
                for e in [&mut out.a, &mut out.b] {
                    if e.host_id != Some(l.b) {
                        (e.host_id, e.port, e.site_id) = (None, None, other);
                    }
                }
                return Some(out);
            }
            let c = cables.get(&l.id)?;
            let mut out = link(l.id, (hide(c.a), hide(c.b)), Some(c), world, &ports);
            for e in [&mut out.a, &mut out.b] {
                if e.host_id.is_none() {
                    e.site_id = other;
                }
            }
            // Of a site that the caller doesn't see, not even this is told.
            let seen = neighbors.iter().any(|n| Some(n.id) == other);
            if seen && [c.a, c.b].iter().any(|e| gone(world, e.host_id)) {
                out.state = "down".to_owned();
            }
            if world.routing.is_some() && out.speed_bps.is_none() {
                over_cable(&mut out, (c.a.host_id, c.b.host_id), world, &ports);
            }
            out.redundancy = redundancy(l.id);
            if let Some(change) = world.drew(l.id) {
                out.change_id = Some(change.id);
                out.label = Some(change.words.clone()).filter(|w| !w.is_empty());
                out.line = !change.cable;
                out.service = change
                    .service_id
                    .and_then(|s| services.get(&s))
                    .map(|f| MapService {
                        id: f.id,
                        name: f.name.clone(),
                        host_id: f.host_id,
                        state: f.state.clone(),
                    });
            }
            Some(out)
        })
        .collect())
}

/// A host and what it is reached through. Nothing is known of what is in
/// between, so nothing is said of it, also when one of the two is down.
fn unseen(id: i64, r: &Pair, world: &World) -> MapLink {
    let end = |host_id| End {
        host_id,
        port_id: None,
        bundle_id: None,
    };
    MapLink {
        basis: "reached".to_owned(),
        sources: vec![r.source.clone()],
        state: "unknown".to_owned(),
        ..link(
            id,
            (end(r.host_id), end(r.parent_id)),
            None,
            world,
            &HashMap::new(),
        )
    }
}

/// The share of the cable that a link of layer 3 uses, as a VLAN has no speed
/// of its own. The fastest cable between the two counts.
fn over_cable(l: &mut MapLink, ends: (i64, i64), world: &World, ports: &HashMap<i64, Port>) {
    let speed = |cable: &[Option<i64>; 2]| {
        let ends = cable.iter().flatten().filter_map(|p| ports.get(p));
        ends.filter_map(|p| p.speed_bps).filter(|s| *s > 0).min()
    };
    let cables = world.under.get(&ends).into_iter().flatten();
    l.speed_bps = cables.filter_map(speed).max();
    let most = l.forward_bps.into_iter().chain(l.back_bps).reduce(f64::max);
    l.used = share(most, l.speed_bps);
}

fn share(bps: Option<f64>, speed: Option<i64>) -> Option<f64> {
    let (bps, speed) = bps.zip(speed)?;
    Some((bps / speed as f64 * 100.0).min(100.0))
}

fn gone(world: &World, host: i64) -> bool {
    let host = world.hosts.get(&host);
    host.is_some_and(|h| matches!(h.state.as_str(), "down" | "unreachable"))
}

pub(super) fn link(
    id: i64,
    (a, b): (End, End),
    cable: Option<&Cable>,
    world: &World,
    ports: &HashMap<i64, Port>,
) -> MapLink {
    let port = |e: End| e.port_id.and_then(|p| ports.get(&p));
    let shut = |p: &Port| !matches!(p.oper_status.as_str(), "up" | "unknown" | "testing" | "dormant");
    let end = |e: End| MapEnd {
        host_id: (e.host_id > 0).then_some(e.host_id),
        site_id: None,
        port_id: e.port_id.filter(|p| ports.contains_key(p)),
        port: port(e).map(|p| p.name.clone()),
        description: port(e).map(|p| p.description.clone()).filter(|d| !d.is_empty()),
        up: port(e).and_then(|p| (p.oper_status == "up" || shut(p)).then(|| !shut(p))),
    };
    let (pa, pb) = (port(a), port(b));
    let both = [pa, pb];
    let mut known = both.iter().flatten();
    let session = world.sessions.get(&id);
    let state = if gone(world, a.host_id)
        || gone(world, b.host_id)
        || session == Some(&Some(false))
        || known.clone().any(|p| shut(p))
    {
        "down"
    } else if session == Some(&Some(true)) || known.any(|p| p.oper_status == "up") {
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
        used: share(most, speed_bps),
        errors,
        read_at: read(pa).max(read(pb)),
        last_seen: cable.and_then(|c| c.last_seen),
        change_id: None,
        label: None,
        line: false,
        service: None,
        redundancy: None,
    }
}
