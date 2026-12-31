//! The network map (phase 4, C5): which devices and links belong on the map
//! of a folder, and keeping its drawing up to date. The drawing itself is
//! made in `sentinel_map`. Developer notes: `v2/docs/dev/network-map.md`.

pub mod fast;
pub mod hand;
pub mod reached;
pub mod routing;
pub mod search;
pub mod tiles;
pub mod tunnels;

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::time::Duration;

use sentinel_map::hand::Applied;
use sentinel_map::network::{Device, Kind, Link, Site, Tier};
use sentinel_map::sites::{SiteDrawing, SitePlaces, Sites};
use sentinel_map::{Drawing, Network, Options, Places, Put};
use sentinel_store::found_parents::{self, Pair};
use sentinel_store::links_between::{self, Link as Cable};
use sentinel_store::map_changes::{self, Change, Revision};
use sentinel_store::maps::{self as store, Candidate, Drawn, Redundant};
use sentinel_store::{Store, StoreError};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::PgConnection;

/// The box of the internet, and that of everything outside the map.
pub const INTERNET: i64 = -1;
/// All other sites together, without a name.
pub const ELSEWHERE: i64 = -2;
/// Below this, one box for each other site: that with the id 5 is -1005.
const OTHER_SITE: i64 = -1000;
/// With more other sites than this, they are one box together.
const MOST_NEIGHBORS: usize = 12;

/// The site that a box outside the map stands for.
pub fn neighbor(device: i64) -> Option<i64> {
    (device < OTHER_SITE).then(|| OTHER_SITE - device)
}

/// When the way things are drawn changes, this goes up, and every map is
/// drawn again from the places it remembers.
const DRAWING: u32 = 4;
/// A drawing takes a few milliseconds. This is for one that never ends.
const LIMIT: Duration = Duration::from_secs(10);
/// How often maps that people look at are brought up to date without them:
/// one change at a time keeps more in its place than a month of them.
const EVERY: Duration = Duration::from_secs(60);

/// What someone wants to see.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct View {
    /// Switches with only end devices below them.
    pub access: bool,
    /// Access points.
    pub aps: bool,
    /// Servers, hypervisors and storage.
    pub servers: bool,
    /// A row longer than this ends in "+ N more".
    pub fold: usize,
    /// What the frames are.
    pub group: Group,
    /// Only what routes, linked where one has the other in its ARP table.
    pub routing: bool,
}

/// What stands together in a frame.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Group {
    /// The devices of a site.
    #[default]
    Site,
    /// Nothing: only the rows by role are left.
    Role,
    /// Devices with their address in the same VLAN.
    Vlan,
}

/// The rows that can be chosen.
pub const FOLDS: [usize; 3] = [3, 6, 12];

impl View {
    /// As it is stored.
    pub fn variant(self) -> String {
        let on = |b: bool, c: &'static str| if b { c } else { "" };
        format!(
            "{}{}{}-{}{}{}",
            on(self.access, "a"),
            on(self.aps, "p"),
            on(self.servers, "s"),
            self.fold,
            match self.group {
                Group::Site => "",
                Group::Role => "-role",
                Group::Vlan => "-vlan",
            },
            on(self.routing, "-routing"),
        )
    }

    /// The reverse.
    pub fn from_variant(s: &str) -> Option<Self> {
        let mut parts = s.split('-');
        let (on, fold) = (parts.next()?, parts.next()?);
        let (mut group, mut routing) = (Group::Site, false);
        for p in parts {
            match p {
                "role" => group = Group::Role,
                "vlan" => group = Group::Vlan,
                "routing" => routing = true,
                _ => return None,
            }
        }
        Some(Self {
            group,
            routing,
            access: on.contains('a'),
            aps: on.contains('p'),
            servers: on.contains('s'),
            fold: fold.parse().ok().filter(|f| FOLDS.contains(f))?,
        })
    }

    /// As people change it by hand: what they put somewhere is a place in the
    /// frame of a site, among all devices.
    pub fn by_hand(self) -> bool {
        self.group == Group::Site && !self.routing
    }
}

/// What a host is on the map.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sort {
    Network(Kind, Option<Tier>),
    AccessPoint,
    Server,
}

fn sort(role: Option<&str>, kind: &str) -> Option<Sort> {
    Some(match role {
        Some("core") => Sort::Network(Kind::Switch, Some(Tier::Core)),
        Some("distribution") => Sort::Network(Kind::Switch, Some(Tier::Distribution)),
        Some("access") => Sort::Network(Kind::Switch, Some(Tier::Access)),
        Some("router") => Sort::Network(Kind::Router, None),
        Some("firewall") => Sort::Network(Kind::Firewall, None),
        Some("wireless_ap") => Sort::AccessPoint,
        Some("server" | "hypervisor" | "storage") => Sort::Server,
        // A person chose "Network device" when adding it.
        None if kind == "network" => Sort::Network(Kind::Switch, None),
        _ => return None,
    })
}

/// How much is on a device that the map does not show.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Behind {
    /// Access points.
    pub access_points: usize,
    /// Servers and storage.
    pub servers: usize,
    /// Hypervisors.
    pub hypervisors: usize,
}

/// What a link is for in a redundancy group.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// It keeps the two devices of a pair in step.
    Pair,
    /// It carries traffic only when another one fails.
    Standby {
        /// That is now.
        in_use: bool,
    },
}

/// Everything a map is made from, read once.
#[derive(Debug, Clone)]
pub struct World {
    /// Every host, with what is in the folder marked.
    pub hosts: BTreeMap<i64, Candidate>,
    /// The built-in Role of those that have one.
    pub roles: HashMap<i64, String>,
    /// All links that nobody hid.
    pub links: Vec<Cable>,
    /// The links that somebody hid everywhere: the two hosts of each.
    pub concealed: Vec<(i64, i64)>,
    /// What hosts are reached through, seen or not.
    pub reached: Vec<Pair>,
    /// Ports to the internet: host and port.
    pub internet: Vec<(i64, i64)>,
    /// What backs what up, as people say in redundancy groups.
    pub redundant: Vec<Redundant>,
    /// What people changed on this map by hand, already applied.
    pub hand: Vec<Change>,
    /// How often they saved.
    pub revision: Revision,
    /// What the frames are.
    pub group: Group,
    /// The VLAN of each device, when those are the frames.
    pub vlans: HashMap<i64, i64>,
    /// The devices that route, when only those are wanted.
    pub routing: Option<BTreeSet<i64>>,
    /// Links that are only known because the devices exchange routes, and
    /// whether they do now.
    pub sessions: HashMap<i64, Option<bool>>,
    /// The ports of the cables between two devices, the lower id first, while
    /// the links are not these cables but what goes over them.
    pub under: HashMap<(i64, i64), Vec<[Option<i64>; 2]>>,
    /// VPN tunnels between two devices. Not on a map of layer 3.
    pub tunnels: Vec<tunnels::Tunnel>,
}

impl World {
    /// Reads it for a folder.
    pub async fn read(conn: &mut PgConnection, folder: i64) -> Result<Self, StoreError> {
        let roles = crate::tags::by_built_in(conn, "role")
            .await
            .map_err(crate::tags::as_store)?;
        // First, so that a change in between is noticed when saving.
        let revision = map_changes::revision(conn, folder).await?;
        let hand = map_changes::list(conn, folder).await?;
        let (concealed, links): (Vec<Cable>, Vec<Cable>) = links_between::list(conn)
            .await?
            .into_iter()
            .partition(|l| l.hidden);
        let mut world = Self {
            hosts: store::candidates(conn, folder)
                .await?
                .into_iter()
                .map(|c| (c.id, c))
                .collect(),
            roles: roles
                .into_iter()
                .filter_map(|(h, c)| Some((h, c.built_in?)))
                .collect(),
            links,
            concealed: concealed.iter().map(|l| (l.a.host_id, l.b.host_id)).collect(),
            reached: found_parents::all(conn).await?,
            internet: store::internet_ports(conn).await?,
            redundant: store::redundant(conn).await?,
            hand: Vec::new(),
            revision,
            group: Group::Site,
            vlans: HashMap::new(),
            routing: None,
            sessions: HashMap::new(),
            under: HashMap::new(),
            tunnels: Vec::new(),
        };
        world.find_servers(&store::heard_as_servers(conn).await?);
        world.apply(hand);
        Ok(world)
    }

    /// Hosts without a Role that say they are servers to the switch they are
    /// on count as servers, also when they were added as network devices. Not
    /// if they lead anywhere else: that is a router on a server.
    fn find_servers(&mut self, heard: &[i64]) {
        for id in heard {
            let peers: BTreeSet<i64> = self
                .links
                .iter()
                .filter_map(|l| match (l.a.host_id, l.b.host_id) {
                    (a, b) if a == *id => Some(b),
                    (a, b) if b == *id => Some(a),
                    _ => None,
                })
                .collect();
            if peers.len() <= 1 && self.internet.iter().all(|(h, _)| h != id) {
                self.roles.entry(*id).or_insert_with(|| "server".to_owned());
            }
        }
    }

    fn sort(&self, host: i64) -> Option<Sort> {
        if self.routing.as_ref().is_some_and(|r| !r.contains(&host)) {
            return None;
        }
        let h = self.hosts.get(&host)?;
        sort(self.roles.get(&host).map(String::as_str), &h.kind)
    }

    /// Every router, firewall and switch.
    pub fn devices(&self) -> impl Iterator<Item = &Candidate> {
        self.hosts
            .values()
            .filter(|h| matches!(self.sort(h.id), Some(Sort::Network(..))))
    }

    /// The device that stands for each site: the highest switch with cables to
    /// the most other network devices, or a router or firewall where there is no
    /// such switch. Access points and servers do not count: they are on the
    /// switches at the edge.
    pub fn heads(&self) -> BTreeMap<i64, i64> {
        let network: HashSet<i64> = self.devices().map(|h| h.id).collect();
        let mut near: HashMap<i64, HashSet<i64>> = HashMap::new();
        for l in &self.links {
            let (a, b) = (l.a.host_id, l.b.host_id);
            if network.contains(&a) && network.contains(&b) {
                near.entry(a).or_default().insert(b);
                near.entry(b).or_default().insert(a);
            }
        }
        let rank = |h: &Candidate| {
            let place = match self.sort(h.id) {
                Some(Sort::Network(_, Some(Tier::Core))) => 0,
                Some(Sort::Network(_, Some(Tier::Distribution))) => 1,
                Some(Sort::Network(Kind::Switch, None)) => 2,
                Some(Sort::Network(Kind::Router, _)) => 3,
                Some(Sort::Network(Kind::Firewall, _)) => 4,
                _ => 5,
            };
            (place, Reverse(near.get(&h.id).map_or(0, HashSet::len)), h.id)
        };
        let mut out: BTreeMap<i64, &Candidate> = BTreeMap::new();
        for h in self.devices() {
            let Some(site) = h.site_id else { continue };
            let best = out.entry(site).or_insert(h);
            if rank(h) < rank(best) {
                *best = h;
            }
        }
        out.into_iter().map(|(site, h)| (site, h.id)).collect()
    }

    /// The links that redundancy groups say something about, with the ids that
    /// they have on a map.
    pub fn redundant_links(&self) -> BTreeMap<i64, Role> {
        let mut out = BTreeMap::new();
        if self.redundant.is_empty() {
            return out;
        }
        let ends = self
            .links
            .iter()
            .map(|l| (l.id, (l.a.host_id, l.a.port_id), (l.b.host_id, l.b.port_id)));
        let internet = self
            .internet
            .iter()
            .map(|(h, p)| (-p, (INTERNET, None), (*h, Some(*p))));
        let ends: Vec<_> = ends.chain(internet).collect();
        let linked: BTreeSet<(i64, i64)> = ends
            .iter()
            .flat_map(|(_, a, b)| [(a.0, b.0), (b.0, a.0)])
            .collect();
        let hosts = |m: &&Redundant, id: i64| m.host_id == Some(id);
        for (id, a, b) in ends {
            let pair = self.redundant.iter().filter(|m| hosts(m, a.0)).any(|m| {
                self.redundant
                    .iter()
                    .any(|n| n.group_id == m.group_id && hosts(&n, b.0))
            });
            if pair {
                out.insert(id, Role::Pair);
                continue;
            }
            let mut backups: Vec<&Redundant> = Vec::new();
            for (own, other) in [(a, b), (b, a)] {
                let port = |m: &&Redundant| own.1.is_some() && m.port_id == own.1;
                let (backup, primary): (Vec<&Redundant>, Vec<&Redundant>) =
                    self.redundant.iter().filter(port).partition(|m| m.backup);
                if primary.is_empty() {
                    backups.extend(backup);
                }
                // Those of a backup host, where the primary one is linked to
                // the same device. What hangs only from the backup always
                // needs its link.
                backups.extend(
                    self.redundant
                        .iter()
                        .filter(|m| m.backup && hosts(m, own.0))
                        .filter(|m| {
                            self.redundant
                                .iter()
                                .filter(|n| n.group_id == m.group_id && !n.backup)
                                .any(|n| n.host_id.is_some_and(|h| linked.contains(&(h, other.0))))
                        }),
                );
            }
            if !backups.is_empty() {
                let in_use = backups.iter().any(|m| m.on_backup);
                out.insert(id, Role::Standby { in_use });
            }
        }
        out
    }

    /// Whether a host is an access point.
    pub fn is_access_point(&self, host: i64) -> bool {
        self.sort(host) == Some(Sort::AccessPoint)
    }

    /// Whether a host is a hypervisor. It is shown with the servers, and
    /// looks different.
    pub fn is_hypervisor(&self, host: i64) -> bool {
        self.sort(host) == Some(Sort::Server) && self.roles.get(&host).is_some_and(|r| r == "hypervisor")
    }

    /// The devices and links of a map. The id of a link to the internet is
    /// that of its port, below zero.
    pub fn network(&self, view: View) -> Network {
        let mut out = Network {
            whole: self.group == Group::Role,
            // The frames of the others are not those of sites.
            center: self.center().filter(|_| self.group == Group::Site),
            ..Network::default()
        };
        let (hidden, unseen) = (self.hidden_hosts(), self.hidden_links());
        for h in self
            .hosts
            .values()
            .filter(|h| h.inside && !hidden.contains(&h.id))
        {
            let (kind, tier) = match self.sort(h.id) {
                Some(Sort::Network(kind, tier)) => (kind, tier),
                Some(Sort::AccessPoint) if view.aps => (Kind::Other, None),
                Some(Sort::Server) if view.servers => (Kind::Other, None),
                _ => continue,
            };
            out.devices.push(Device {
                id: h.id,
                site: match self.group {
                    Group::Site => h.site_id,
                    Group::Role => None,
                    Group::Vlan => self.vlans.get(&h.id).copied(),
                },
                kind,
                tier,
            });
        }
        let on: BTreeMap<i64, Option<i64>> = out.devices.iter().map(|d| (d.id, d.site)).collect();
        let named = self.named_links();
        let roles = self.redundant_links();
        let link = |id, a, b| Link {
            id,
            a,
            b,
            standby: matches!(roles.get(&id), Some(Role::Standby { .. })),
            pair: roles.get(&id) == Some(&Role::Pair),
            named: named.contains(&id),
        };
        // The box for a device that is not on the map.
        let away = |h: i64| {
            let host = self.hosts.get(&h).filter(|h| !h.inside)?;
            matches!(self.sort(h), Some(Sort::Network(..)))
                .then(|| host.site_id.map_or(ELSEWHERE, |s| OTHER_SITE - s))
        };
        let leads = |a: i64, b: i64| match (on.contains_key(&a), on.contains_key(&b)) {
            (true, false) => Some((away(b)?, a)),
            (false, true) => Some((away(a)?, b)),
            _ => None,
        };
        let mut others: BTreeSet<i64> = BTreeSet::new();
        for l in self.links.iter().filter(|l| !unseen.contains(&l.id)) {
            let (a, b) = (l.a.host_id, l.b.host_id);
            if on.contains_key(&a) && on.contains_key(&b) {
                out.links.push(link(l.id, a, b));
            } else if let Some((there, here)) = leads(a, b) {
                others.insert(there);
                out.links.push(link(l.id, there, here));
            }
        }
        // A tunnel runs over some line: it says something only where no other
        // way to that site is known.
        let mut over: BTreeSet<i64> = BTreeSet::new();
        for t in &self.tunnels {
            if let Some((there, here)) = leads(t.a, t.b).filter(|(there, _)| !others.contains(there)) {
                over.insert(there);
                out.links.push(link(t.id, there, here));
            }
        }
        others.extend(over);
        if others.len() > MOST_NEIGHBORS {
            for l in out.links.iter_mut().filter(|l| l.a < OTHER_SITE) {
                l.a = ELSEWHERE;
            }
            others = BTreeSet::from([ELSEWHERE]);
        }
        for (id, host, parent) in self.unseen_ways(|h| on.contains_key(&h)) {
            out.links.push(link(id, host, parent));
        }
        for (host, port) in self.internet.iter().filter(|(h, _)| on.contains_key(h)) {
            out.links.push(link(-port, INTERNET, *host));
        }
        if !view.access && !view.routing {
            hide_access(&mut out);
        }
        for cloud in others.into_iter().chain([INTERNET]) {
            if out.links.iter().any(|l| l.a == cloud) {
                out.devices.push(Device {
                    id: cloud,
                    site: None,
                    kind: Kind::Internet,
                    tier: None,
                });
            }
        }
        out.sites = sites(&out);
        out
    }

    /// Links from a device on the map to access points, servers and
    /// hypervisors that are not on it: how many of each.
    pub fn behind(&self, network: &Network) -> HashMap<i64, Behind> {
        let on: std::collections::BTreeSet<i64> = network.devices.iter().map(|d| d.id).collect();
        let mut out: HashMap<i64, [BTreeSet<i64>; 3]> = HashMap::new();
        for l in &self.links {
            for (a, b) in [(l.a.host_id, l.b.host_id), (l.b.host_id, l.a.host_id)] {
                if !on.contains(&a) || on.contains(&b) {
                    continue;
                }
                match self.sort(b) {
                    Some(Sort::AccessPoint) => out.entry(a).or_default()[0].insert(b),
                    Some(Sort::Server) if self.is_hypervisor(b) => out.entry(a).or_default()[2].insert(b),
                    Some(Sort::Server) => out.entry(a).or_default()[1].insert(b),
                    _ => false,
                };
            }
        }
        out.into_iter()
            .map(|(host, [access_points, servers, hypervisors])| {
                let n = Behind {
                    access_points: access_points.len(),
                    servers: servers.len(),
                    hypervisors: hypervisors.len(),
                };
                (host, n)
            })
            .collect()
    }
}

/// Leaves out switches at the end, and what hangs from them.
fn hide_access(net: &mut Network) {
    let tiers = sentinel_map::tiers(net);
    net.devices
        .retain(|d| tiers.get(&d.id).is_some_and(|t| *t < Tier::Access));
    let on: std::collections::BTreeSet<i64> = net.devices.iter().map(|d| d.id).collect();
    net.links
        .retain(|l| (l.a < 0 || on.contains(&l.a)) && on.contains(&l.b));
}

/// The sites on a map. The main one is that with the most links to others,
/// then the one with the most devices.
fn sites(net: &Network) -> Vec<Site> {
    let of: BTreeMap<i64, Option<i64>> = net.devices.iter().map(|d| (d.id, d.site)).collect();
    let mut count: BTreeMap<i64, (usize, usize)> = BTreeMap::new();
    for d in &net.devices {
        if let Some(s) = d.site {
            count.entry(s).or_default().1 += 1;
        }
    }
    for l in net.links.iter().filter(|l| l.a > 0) {
        let (a, b) = (of.get(&l.a).copied().flatten(), of.get(&l.b).copied().flatten());
        if a != b {
            for s in [a, b].into_iter().flatten() {
                count.entry(s).or_default().0 += 1;
            }
        }
    }
    let main = count
        .iter()
        .max_by_key(|(id, n)| (**n, std::cmp::Reverse(**id)))
        .map(|(id, _)| *id);
    count
        .keys()
        .map(|id| Site {
            id: *id,
            main: Some(*id) == main,
        })
        .collect()
}

/// A map that is ready to be shown.
#[derive(Debug, Clone)]
pub struct Map {
    /// The drawing.
    pub drawing: Drawing,
    /// Goes up with every new drawing.
    pub version: i64,
    /// Since when places can be taken back, and who tidied up.
    pub tidied: Option<(i64, String)>,
}

/// Why there is no map.
#[derive(Debug, thiserror::Error)]
pub enum MapError {
    /// The database.
    #[error(transparent)]
    Store(#[from] StoreError),
    /// What was stored cannot be read, or not be written.
    #[error("a stored map is not readable: {0}")]
    Json(#[from] serde_json::Error),
    /// Its folder is gone.
    #[error("the folder is gone")]
    Gone,
    /// Nobody tidied up.
    #[error("there is nothing to go back to")]
    Nothing,
}

impl From<sqlx::Error> for MapError {
    fn from(e: sqlx::Error) -> Self {
        Self::Store(StoreError::Query(e))
    }
}

/// What to do with the places.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Do {
    /// Keep them, and find some for what is new.
    Keep,
    /// Lay out all but what is pinned again; by whom.
    Tidy(String),
    /// Go back to those from before.
    Undo,
}

fn signature(net: &Network, puts: &[Put]) -> Result<String, serde_json::Error> {
    let mut hash = Sha256::new();
    hash.update(DRAWING.to_be_bytes());
    hash.update(serde_json::to_vec(&(net, puts))?);
    Ok(hash.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Brings a map up to date. When the network is as it was, that is one read.
pub async fn draw(
    s: &Store,
    folder: i64,
    view: View,
    net: Network,
    puts: Vec<Put>,
    what: Do,
    now: i64,
) -> Result<Map, MapError> {
    let variant = view.variant();
    let signature = signature(&net, &puts)?;
    // One that failed is tried again now and then: the server may have been
    // too busy.
    let fresh =
        |m: &store::Stored| m.signature == signature && what == Do::Keep && (m.fault.is_none() || m.recent);
    let ready = |m: store::Stored| -> Result<Map, MapError> {
        Ok(Map {
            drawing: serde_json::from_value(m.drawing.0)?,
            version: m.version,
            tidied: m.tidied_at.zip(m.tidied_by),
        })
    };
    let mut conn = s.pool().acquire().await?;
    if let Some(m) = store::get(&mut conn, folder, &variant).await?.filter(fresh) {
        return ready(m);
    }
    drop(conn);

    let mut tx = s.pool().begin().await?;
    store::lock(&mut tx, folder).await?;
    let stored = store::get(&mut tx, folder, &variant).await?;
    // Someone else may have drawn it while this waited.
    if let Some(m) = stored.clone().filter(fresh) {
        return ready(m);
    }
    let mut places: Option<Places> = match &stored {
        Some(m) => Some(serde_json::from_value(m.places.0.clone())?),
        None => None,
    };
    match &what {
        Do::Keep => {}
        Do::Tidy(by) => {
            store::keep_places(&mut tx, folder, &variant, by).await?;
        }
        Do::Undo => {
            let before = store::take_places_before(&mut tx, folder, &variant)
                .await?
                .ok_or(MapError::Nothing)?;
            places = Some(serde_json::from_value(before)?);
        }
    }
    let tidy = matches!(what, Do::Tidy(_));
    let ((drawing, places), _, fault) = in_time(net, places, puts, view.fold, tidy, now).await;
    if let Some(fault) = &fault {
        tracing::error!(folder, variant, fault, "the network map is only a grid of boxes");
    }
    let version = store::save(
        &mut tx,
        folder,
        &variant,
        Drawn {
            signature: &signature,
            places: &serde_json::to_value(places)?,
            drawing: &serde_json::to_value(&drawing)?,
            fault: fault.as_deref(),
        },
    )
    .await?
    .ok_or(MapError::Gone)?;
    let tidied = store::get(&mut tx, folder, &variant)
        .await?
        .and_then(|m| m.tidied_at.zip(m.tidied_by));
    tx.commit().await?;
    Ok(Map {
        drawing,
        version,
        tidied,
    })
}

/// The variant of the map with one box per site.
const SITES: &str = "sites";

/// Brings the map with one box per site up to date.
pub async fn draw_sites(s: &Store, folder: i64, net: &Sites) -> Result<SiteDrawing, MapError> {
    let mut hash = Sha256::new();
    hash.update(DRAWING.to_be_bytes());
    hash.update(serde_json::to_vec(net)?);
    let signature: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    let mut conn = s.pool().acquire().await?;
    let same = |m: &store::Stored| m.signature == signature;
    if let Some(m) = store::get(&mut conn, folder, SITES).await?.filter(same) {
        return Ok(serde_json::from_value(m.drawing.0)?);
    }
    drop(conn);
    let mut tx = s.pool().begin().await?;
    store::lock(&mut tx, folder).await?;
    let old: Option<SitePlaces> = match store::get(&mut tx, folder, SITES).await? {
        Some(m) if same(&m) => return Ok(serde_json::from_value(m.drawing.0)?),
        Some(m) => serde_json::from_value(m.places.0)?,
        None => None,
    };
    let (drawing, places) = sentinel_map::sites::sites(net, old.as_ref());
    let fault = drawing.plain.then_some("no drawing without a fault");
    if fault.is_some() {
        tracing::error!(folder, "the map of the sites is only a grid of boxes");
    }
    let kept = Drawn {
        signature: &signature,
        places: &serde_json::to_value(places)?,
        drawing: &serde_json::to_value(&drawing)?,
        fault,
    };
    store::save(&mut tx, folder, SITES, kept)
        .await?
        .ok_or(MapError::Gone)?;
    tx.commit().await?;
    Ok(drawing)
}

/// How a map would look with these changes. Nothing is kept.
pub async fn preview(
    s: &Store,
    folder: i64,
    view: View,
    net: Network,
    puts: Vec<Put>,
    now: i64,
) -> Result<(Map, Applied), MapError> {
    let mut conn = s.pool().acquire().await?;
    let stored = store::get(&mut conn, folder, &view.variant()).await?;
    drop(conn);
    let (version, tidied) = stored
        .as_ref()
        .map(|m| (m.version, m.tidied_at.zip(m.tidied_by.clone())))
        .unwrap_or_default();
    let places = match stored {
        Some(m) => Some(serde_json::from_value(m.places.0)?),
        None => None,
    };
    let ((drawing, _), applied, _) = in_time(net, places, puts, view.fold, false, now).await;
    let map = Map {
        drawing,
        version,
        tidied,
    };
    Ok((map, applied))
}

/// Draws on a thread of its own, and gives up after a while. Also returns
/// what could not be put where someone wants it, and why it is only a grid,
/// if it is.
async fn in_time(
    net: Network,
    old: Option<Places>,
    puts: Vec<Put>,
    fold: usize,
    tidy: bool,
    now: i64,
) -> ((Drawing, Places), Applied, Option<String>) {
    let options = Options { fold };
    let (n, o) = (net.clone(), old.clone());
    let work = tokio::task::spawn_blocking(move || {
        let again = tidy
            .then(|| {
                let mut o = o.clone();
                let applied = o.as_mut().map(|o| o.apply(&puts)).unwrap_or_default();
                Some((sentinel_map::tidy(&n, o.as_ref(), options)?, applied))
            })
            .flatten()
            .filter(|(l, _)| sentinel_map::check(&n, &l.0).is_empty());
        again.unwrap_or_else(|| sentinel_map::layout_by_hand(&n, o.as_ref(), &puts, options, now))
    });
    match tokio::time::timeout(LIMIT, work).await {
        Ok(Ok((done, applied))) => {
            let fault = done
                .0
                .plain
                .then(|| "No drawing without a fault was found.".to_owned());
            (done, applied, fault)
        }
        late => {
            let why = match late {
                Err(_) => format!("Drawing it took more than {} seconds.", LIMIT.as_secs()),
                Ok(_) => "Drawing it failed.".to_owned(),
            };
            let plain = (sentinel_map::plain(&net), old.unwrap_or_default());
            (plain, Applied::default(), Some(why))
        }
    }
}

/// Keeps the maps that people look at up to date.
pub fn spawn(s: Store) {
    tokio::spawn(async move {
        let mut every = tokio::time::interval(EVERY);
        every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            every.tick().await;
            if let Err(e) = keep_up(&s, crate::triggers::now()).await {
                tracing::warn!(error = %e, "bringing the network maps up to date failed");
            }
        }
    });
}

/// Brings every map in use up to date.
pub async fn keep_up(s: &Store, now: i64) -> Result<(), MapError> {
    let mut conn = s.pool().acquire().await?;
    let maps = store::in_use(&mut conn).await?;
    let mut world: Option<(i64, World)> = None;
    for (folder, variant) in maps {
        let Some(view) = View::from_variant(&variant) else {
            continue;
        };
        if world.as_ref().is_none_or(|w| w.0 != folder) {
            world = Some((folder, World::read(&mut conn, folder).await?));
        }
        if let Some((_, w)) = &world {
            let mut w = w.clone();
            w.arrange(&mut conn, view).await?;
            match draw(s, folder, view, w.network(view), w.puts(), Do::Keep, now).await {
                Ok(_) | Err(MapError::Gone) => {}
                Err(e) => return Err(e),
            }
        }
    }
    Ok(())
}
