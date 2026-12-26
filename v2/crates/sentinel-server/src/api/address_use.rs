//! `/api/v2/address-use`: subnets, and which of their addresses are in use
//! (phase 4, F7). Developer notes: `v2/docs/dev/address-use.md`.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::net::Ipv4Addr;

use axum::extract::rejection::QueryRejection;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Json, Router};
use ipnet::Ipv4Net;
use sentinel_store::address_use::{self as store, Elsewhere, Seen, Subnet};
use sentinel_store::audit::{self, Change, ChangeAction};
use sentinel_store::folders::{self, Folder};
use sentinel_store::{StoreError, device_configs, discovery};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::PgConnection;
use utoipa::{IntoParams, ToSchema};

use super::auth::Caller;
use super::find::{self, FoundDevice, FoundPlace};
use super::status::HostRef;
use super::{ApiError, ApiJson, AppState};
use crate::access::{Permission, Scope};
use crate::connections::address_use::{Index, size, twice, usable, vlan_most, vlan_of, vlan_of_bridge};
use crate::devices::profiles;
use crate::triggers::now;

/// The profile of UniFi gateways.
const UNIFI_GATEWAY: &str = "unifi-gateway";
const DAY: i64 = 86_400;
/// Addresses of a subnet that are shown together: those of a /24.
const PART: u8 = 24;
/// From here on a DHCP range is nearly full (percent).
const NEARLY_FULL: u32 = 90;
/// Most that need a look in one answer.
const MOST: usize = 500;

/// The routes.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/", get(list))
        .route("/look", get(look))
        .route("/subnet", get(read).put(write).delete(remove))
}

/// A router in a subnet.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct SubnetRouter {
    /// The router.
    pub host: HostRef,
    /// Its port or VLAN interface there.
    pub port: String,
    /// Its address there.
    pub address: String,
}

/// How full a DHCP range is.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct DhcpUse {
    /// First address that is handed out.
    pub first: String,
    /// And the last.
    pub last: String,
    /// How many there are.
    pub size: u32,
    /// How many of them somebody had in the last 24 hours.
    pub used: u32,
    /// 90 % or more.
    pub nearly_full: bool,
}

/// A subnet.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct SubnetView {
    /// `10.20.50.0/24`.
    pub network: String,
    /// What people call it, or else what the port of the router is called.
    pub name: String,
    /// A person gave it that name.
    pub named: bool,
    /// VLAN, when that is known.
    pub vlan: Option<i32>,
    /// Who says so: `person`, `port` (the name of the router's port) or
    /// `switches` (they have nearly all of its devices in that VLAN).
    pub vlan_from: Option<String>,
    /// Its site or folder, when the caller may see it.
    pub folder_id: Option<i64>,
    /// The name of that.
    pub folder: Option<String>,
    /// A person chose the site or folder.
    pub folder_set: bool,
    /// The routers in it that the caller may see.
    pub routers: Vec<SubnetRouter>,
    /// Addresses that devices can have.
    pub size: u32,
    /// Those that somebody had in the last 30 days.
    pub used: u32,
    /// And in the last 24 hours.
    pub today: u32,
    /// What DHCP hands out, when a person wrote that down.
    pub dhcp: Option<DhcpUse>,
    /// Addresses that two devices use.
    pub twice: u32,
    /// Addresses whose name in DNS leads elsewhere.
    pub dns: u32,
    /// Not in the list, because a person does not want it there.
    pub hidden: bool,
    /// A person wrote something down about it.
    pub written: bool,
}

/// Up to 256 addresses of a subnet.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct SubnetPart {
    /// Its first address.
    pub first: String,
    /// How many of them somebody had in the last 30 days.
    pub used: u32,
}

/// Where the name of an address leads.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct NameElsewhere {
    /// The name that DNS gives for the address.
    pub name: String,
    /// The addresses that DNS gives for the name.
    pub points_to: Vec<String>,
}

/// A device that has an address.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct AddressDevice {
    /// MAC address; null when only Sentinel's list of hosts has it.
    pub mac: Option<String>,
    /// What it is called: in Sentinel, by itself, in DNS or in Windows.
    pub name: Option<String>,
    /// Who made it, by its MAC address.
    pub maker: Option<String>,
    /// The host in Sentinel, when the caller may see it.
    pub host: Option<HostRef>,
    /// Where it is plugged in.
    pub place: Option<FoundPlace>,
}

/// An address that is in use.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct AddressView {
    /// The address.
    pub address: String,
    /// When somebody was seen with it last (Unix seconds); null for a host
    /// that does not answer.
    pub seen: Option<i64>,
    /// That was in the last 24 hours.
    pub today: bool,
    /// Who has it, or had it last; two when both use it.
    pub devices: Vec<AddressDevice>,
    /// Two devices use it.
    pub twice: bool,
    /// Its name in DNS leads to another address.
    pub dns: Option<NameElsewhere>,
}

/// A subnet with some of its addresses.
#[derive(Debug, Serialize, ToSchema)]
pub struct SubnetDetails {
    /// The subnet.
    pub subnet: SubnetView,
    /// Its parts of 256 addresses. Of a subnet with more than 64 of them, only
    /// those where something is in use.
    pub parts: Vec<SubnetPart>,
    /// The first address of the part that is shown.
    pub part: String,
    /// The addresses in it that are in use, in order.
    pub addresses: Vec<AddressView>,
}

/// Something that a person should look at.
#[derive(Debug, Serialize, ToSchema)]
pub struct NeedsLook {
    /// `twice`, `dhcp` or `dns`.
    pub kind: String,
    /// The subnet.
    pub network: String,
    /// Its name.
    pub name: String,
    /// The address, with `twice` and `dns`.
    pub address: Option<AddressView>,
    /// The range, with `dhcp`.
    pub dhcp: Option<DhcpUse>,
}

/// What a person writes down about a subnet. Everything is replaced.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SubnetRequest {
    /// `10.20.50.0/24`, from /8 to /30.
    pub network: String,
    /// Up to 100 characters; empty for the name that the router has.
    #[serde(default)]
    pub name: String,
    /// 1 to 4094; null for what is found.
    #[serde(default)]
    pub vlan: Option<i32>,
    /// Its site or folder; null for what is found.
    #[serde(default)]
    pub folder_id: Option<i64>,
    /// First address that DHCP hands out.
    #[serde(default)]
    pub dhcp_first: Option<String>,
    /// And the last.
    #[serde(default)]
    pub dhcp_last: Option<String>,
    /// Keep it out of the list.
    #[serde(default)]
    pub hidden: bool,
}

/// Which subnet.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct SubnetParams {
    /// `10.20.50.0/24`.
    pub network: String,
    /// The part of it that has this address; the first without it.
    pub part: Option<String>,
}

/// Which subnet.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct SubnetName {
    /// `10.20.50.0/24`.
    pub network: String,
}

fn not_found() -> ApiError {
    ApiError::NotFound("The subnet was not found.".to_owned())
}

/// Its site, or else the folder itself.
fn site_of(all: &HashMap<i64, Folder>, id: i64) -> i64 {
    let mut at = all.get(&id);
    while let Some(f) = at {
        if f.is_site {
            return f.id;
        }
        at = f.parent_id.and_then(|p| all.get(&p));
    }
    id
}

/// An IPv4 network of our own: the others belong to a provider, who knows
/// better who uses them.
fn ours(net: Ipv4Net) -> bool {
    net.prefix_len() <= 30 && net.network().is_private() && net.broadcast().is_private()
}

/// All subnets that the caller may see, and what is in use in them.
struct World {
    subnets: Vec<(Ipv4Net, SubnetView)>,
    /// When each address was seen last.
    seen: BTreeMap<Ipv4Addr, Option<i64>>,
    twice: BTreeMap<Ipv4Addr, BTreeSet<String>>,
    dns: HashMap<Ipv4Addr, Elsewhere>,
}

impl World {
    async fn load(conn: &mut PgConnection, scope: &Scope, at: i64) -> Result<Self, StoreError> {
        let folders: HashMap<i64, Folder> = folders::list(conn)
            .await?
            .into_iter()
            .map(|f| (f.id, f))
            .collect();
        let sites = discovery::site_networks(conn).await?;
        let mut all: BTreeMap<Ipv4Net, (Option<Subnet>, Vec<store::Own>)> = BTreeMap::new();
        for s in store::subnets(conn).await? {
            if let Ok(net) = s.network.parse() {
                all.entry(net).or_default().0 = Some(s);
            }
        }
        for o in store::own(conn).await? {
            let net = o.address.parse::<Ipv4Net>().map(|a| a.trunc());
            if let Ok(net) = net
                && (ours(net) || all.contains_key(&net))
            {
                all.entry(net).or_default().1.push(o);
            }
        }
        let unifi = unifi_gateways(conn).await?;
        let mut subnets = Vec::new();
        for (net, (written, mut own)) in all {
            // Where it is, as far as anyone can tell.
            let chosen = written.as_ref().and_then(|w| w.folder_id);
            let site = sites
                .iter()
                .filter(|(_, n)| n.contains(&ipnet::IpNet::V4(net)))
                .max_by_key(|(_, n)| n.prefix_len())
                .map(|(id, _)| *id);
            let folder = chosen
                .or(site)
                .or_else(|| own.first().map(|o| site_of(&folders, o.folder_id)));
            let folder = folder.filter(|f| scope.sees_folder(*f));
            own.retain(|o| scope.sees_folder(o.folder_id));
            if folder.is_none() && own.is_empty() && !scope.is_all() {
                continue;
            }
            subnets.push((net, view(net, written, &own, &unifi, folder, &folders)));
        }
        let limit = match scope {
            Scope::All => None,
            Scope::Folders { visible, .. } => Some(visible.iter().copied().collect::<Vec<_>>()),
        };
        let limit = limit.as_deref();
        let mut seen: BTreeMap<Ipv4Addr, Option<i64>> = BTreeMap::new();
        for s in store::seen(conn, None, limit).await? {
            let last = seen.entry(s.address).or_default();
            *last = (*last).max(s.at);
        }
        let dns = store::elsewhere(conn).await?.into_iter();
        let mut world = Self {
            subnets,
            seen,
            twice: twice(&store::turns(conn, limit, at).await?),
            dns: dns.map(|e| (e.address, e)).collect(),
        };
        world.count(at);
        world.find_vlans(&store::vlans(conn).await?);
        Ok(world)
    }

    fn count(&mut self, at: i64) {
        let index = Index::new(self.subnets.iter().map(|s| s.0));
        let ranges: Vec<Option<(Ipv4Addr, Ipv4Addr)>> = self
            .subnets
            .iter()
            .map(|(_, v)| {
                let d = v.dhcp.as_ref()?;
                Some((d.first.parse().ok()?, d.last.parse().ok()?))
            })
            .collect();
        for (a, last) in &self.seen {
            let today = last.is_some_and(|t| at - t <= DAY);
            for n in index.of(*a) {
                let v = &mut self.subnets[n].1;
                v.used += 1;
                v.today += u32::from(today);
                v.twice += u32::from(self.twice.contains_key(a));
                v.dns += u32::from(self.dns.contains_key(a));
                if let (Some((first, last)), Some(d)) = (ranges[n], &mut v.dhcp) {
                    d.used += u32::from(today && (first..=last).contains(a));
                }
            }
        }
        for d in self.subnets.iter_mut().filter_map(|(_, v)| v.dhcp.as_mut()) {
            d.nearly_full = u64::from(d.used) * 100 >= u64::from(d.size) * u64::from(NEARLY_FULL);
        }
    }

    /// Asks the switches about those whose VLAN nobody says.
    fn find_vlans(&mut self, switched: &[(Ipv4Addr, i32)]) {
        let index = Index::new(self.subnets.iter().map(|s| s.0));
        let mut said: HashMap<usize, BTreeMap<i32, usize>> = HashMap::new();
        for (a, vlan) in switched {
            // Only the smallest one is one VLAN.
            if let Some(n) = index.of(*a).pop() {
                *said.entry(n).or_default().entry(*vlan).or_default() += 1;
            }
        }
        for (n, all) in said {
            let v = &mut self.subnets[n].1;
            if v.vlan.is_none()
                && let Some(vlan) = vlan_most(&all)
            {
                v.vlan = Some(vlan);
                v.vlan_from = Some("switches".to_owned());
            }
        }
    }

    /// One subnet that the caller may see.
    fn subnet(&self, net: Ipv4Net) -> Option<&SubnetView> {
        self.subnets.iter().find(|s| s.0 == net).map(|s| &s.1)
    }
}

/// The hosts that are UniFi gateways.
async fn unifi_gateways(conn: &mut PgConnection) -> Result<BTreeSet<i64>, StoreError> {
    let library = profiles::current();
    let is = |p: &str| p == UNIFI_GATEWAY || library.ancestors(p).contains(&UNIFI_GATEWAY);
    let all = device_configs::profiles(conn).await?.into_iter();
    Ok(all.filter(|(_, p)| is(p)).map(|(host, _)| host).collect())
}

fn view(
    net: Ipv4Net,
    written: Option<Subnet>,
    own: &[store::Own],
    unifi: &BTreeSet<i64>,
    folder: Option<i64>,
    folders: &HashMap<i64, Folder>,
) -> SubnetView {
    let is_written = written.is_some();
    let w = written.unwrap_or_default();
    let found = own.iter().map(|o| o.description.trim()).find(|d| !d.is_empty());
    let found = found.or_else(|| own.first().map(|o| o.port.as_str()));
    let named = |o: &store::Own| {
        let bridge = || vlan_of_bridge(&o.port).filter(|_| unifi.contains(&o.host_id));
        vlan_of(&o.port).or_else(bridge)
    };
    let (vlan, from) = match (w.vlan, own.iter().find_map(named)) {
        (Some(v), _) => (Some(v), Some("person")),
        (None, Some(v)) => (Some(v), Some("port")),
        (None, None) => (None, None),
    };
    let dhcp = w.dhcp_first.zip(w.dhcp_last).and_then(|(first, last)| {
        let (a, b): (Ipv4Addr, Ipv4Addr) = (first.parse().ok()?, last.parse().ok()?);
        Some(DhcpUse {
            size: u32::from(b).checked_sub(u32::from(a))?.saturating_add(1),
            first,
            last,
            used: 0,
            nearly_full: false,
        })
    });
    SubnetView {
        network: net.to_string(),
        named: !w.name.is_empty(),
        name: if w.name.is_empty() {
            found.unwrap_or_default().to_owned()
        } else {
            w.name
        },
        vlan,
        vlan_from: from.map(str::to_owned),
        folder_id: folder,
        folder: folder.and_then(|f| folders.get(&f)).map(|f| f.name.clone()),
        folder_set: folder.is_some() && folder == w.folder_id,
        routers: own
            .iter()
            .map(|o| SubnetRouter {
                host: HostRef {
                    id: o.host_id,
                    name: o.host.clone(),
                },
                port: o.port.clone(),
                address: o.address.split('/').next().unwrap_or_default().to_owned(),
            })
            .collect(),
        size: size(net),
        used: 0,
        today: 0,
        dhcp,
        twice: 0,
        dns: 0,
        hidden: w.hidden,
        written: is_written,
    }
}

/// Who has these addresses, with where they are plugged in.
async fn addresses(
    conn: &mut PgConnection,
    world: &World,
    which: &BTreeSet<Ipv4Addr>,
    within: Ipv4Net,
    scope: &Scope,
    at: i64,
) -> Result<Vec<AddressView>, StoreError> {
    let limit = match scope {
        Scope::All => None,
        Scope::Folders { visible, .. } => Some(visible.iter().copied().collect::<Vec<_>>()),
    };
    // The latest comes first.
    let mut had: BTreeMap<Ipv4Addr, Vec<Seen>> = BTreeMap::new();
    for s in store::seen(conn, Some(within), limit.as_deref()).await? {
        if which.contains(&s.address) {
            had.entry(s.address).or_default().push(s);
        }
    }
    let macs_of = |a: &Ipv4Addr| -> Vec<String> {
        if let Some(both) = world.twice.get(a) {
            return both.iter().cloned().collect();
        }
        let last = had.get(a).into_iter().flatten().find_map(|s| s.mac.clone());
        last.into_iter().collect()
    };
    let all: BTreeSet<String> = which.iter().flat_map(macs_of).collect();
    let devices = find::stations(conn, &all.into_iter().collect::<Vec<_>>(), scope, at).await?;
    let mut hosts: HashMap<Ipv4Addr, HostRef> = HashMap::new();
    for (a, id, name, folder) in store::hosts_in(conn, within).await? {
        if scope.sees_folder(folder) {
            hosts.entry(a).or_insert(HostRef { id, name });
        }
    }
    Ok(which
        .iter()
        .map(|a| {
            let host = hosts.get(a);
            let mut of: Vec<AddressDevice> = macs_of(a)
                .iter()
                .filter_map(|mac| devices.get(mac))
                .map(|d| device(d, *a, host))
                .collect();
            if of.is_empty()
                && let Some(h) = host
            {
                of.push(AddressDevice {
                    mac: None,
                    name: Some(h.name.clone()),
                    maker: None,
                    host: Some(h.clone()),
                    place: None,
                });
            }
            let seen = world.seen.get(a).copied().flatten();
            AddressView {
                address: a.to_string(),
                seen,
                today: seen.is_some_and(|t| at - t <= DAY),
                devices: of,
                twice: world.twice.contains_key(a),
                dns: world.dns.get(a).map(|e| NameElsewhere {
                    name: e.name.clone(),
                    points_to: e.points_to.clone(),
                }),
            }
        })
        .collect())
}

fn device(d: &FoundDevice, a: Ipv4Addr, host: Option<&HostRef>) -> AddressDevice {
    let host = d.host.as_ref().or(host.filter(|_| !d.in_sentinel));
    let text = a.to_string();
    let here = d.addresses.iter().find(|x| x.address == text);
    let name = host
        .map(|h| &h.name)
        .or(d.says.as_ref())
        .or_else(|| here.and_then(|x| x.dns.as_ref()))
        .or_else(|| here.and_then(|x| x.netbios.as_ref()));
    AddressDevice {
        mac: d.mac.clone(),
        name: name.cloned(),
        maker: d.maker.clone(),
        host: host.cloned(),
        place: d.place.clone(),
    }
}

/// The subnets of the caller's sites, in order. Hidden ones are marked.
#[utoipa::path(get, path = "/api/v2/address-use", tag = "address use",
    responses((status = 200, body = [SubnetView])))]
pub async fn list(State(state): State<AppState>, caller: Caller) -> Result<Json<Vec<SubnetView>>, ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let world = World::load(&mut conn, &caller.access.scope, now())
        .await
        .map_err(ApiError::internal)?;
    Ok(Json(world.subnets.into_iter().map(|s| s.1).collect()))
}

/// What needs a look: addresses that two devices use, DHCP ranges that are
/// nearly full, and names in DNS that lead elsewhere; at most 500.
#[utoipa::path(get, path = "/api/v2/address-use/look", tag = "address use",
    responses((status = 200, body = [NeedsLook])))]
pub async fn look(State(state): State<AppState>, caller: Caller) -> Result<Json<Vec<NeedsLook>>, ApiError> {
    let scope = &caller.access.scope;
    let at = now();
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let world = World::load(&mut conn, scope, at)
        .await
        .map_err(ApiError::internal)?;
    let index = Index::new(world.subnets.iter().map(|s| s.0));
    let shown = |a: &Ipv4Addr| -> Option<&SubnetView> {
        let of = index.of(*a).into_iter().rev().map(|n| &world.subnets[n].1);
        of.into_iter().find(|v| !v.hidden)
    };
    let both = world.twice.keys().filter(|a| world.seen.contains_key(a));
    let elsewhere: BTreeSet<&Ipv4Addr> = world.dns.keys().filter(|a| world.seen.contains_key(a)).collect();
    let which: Vec<(&str, Ipv4Addr)> = both
        .map(|a| ("twice", *a))
        .chain(elsewhere.into_iter().map(|a| ("dns", *a)))
        .filter(|(_, a)| shown(a).is_some())
        .take(MOST)
        .collect();
    let set: BTreeSet<Ipv4Addr> = which.iter().map(|w| w.1).collect();
    let everything = Ipv4Net::default();
    let found: HashMap<String, AddressView> = if set.is_empty() {
        HashMap::new()
    } else {
        addresses(&mut conn, &world, &set, everything, scope, at)
            .await
            .map_err(ApiError::internal)?
            .into_iter()
            .map(|a| (a.address.clone(), a))
            .collect()
    };
    let mut out: Vec<NeedsLook> = Vec::new();
    for (kind, a) in which {
        if let Some(v) = shown(&a) {
            out.push(NeedsLook {
                kind: kind.to_owned(),
                network: v.network.clone(),
                name: v.name.clone(),
                address: found.get(&a.to_string()).cloned(),
                dhcp: None,
            });
        }
    }
    let full = world.subnets.iter().map(|s| &s.1).filter(|v| !v.hidden);
    out.extend(full.filter_map(|v| {
        let dhcp = v.dhcp.clone().filter(|d| d.nearly_full)?;
        Some(NeedsLook {
            kind: "dhcp".to_owned(),
            network: v.network.clone(),
            name: v.name.clone(),
            address: None,
            dhcp: Some(dhcp),
        })
    }));
    // The worst first.
    out.sort_by_key(|n| ["twice", "dhcp", "dns"].iter().position(|k| *k == n.kind));
    Ok(Json(out))
}

fn parsed(network: &str) -> Result<Ipv4Net, ApiError> {
    let net = network.parse::<Ipv4Net>().map_err(|_| not_found())?;
    Ok(net.trunc())
}

/// The parts of a subnet, with how many addresses are used in each.
fn parts(net: Ipv4Net, seen: &BTreeMap<Ipv4Addr, Option<i64>>) -> Vec<(Ipv4Net, u32)> {
    if net.prefix_len() >= PART {
        let used = seen
            .range(net.network()..=net.broadcast())
            .filter(|(a, _)| usable(net, **a));
        return vec![(net, u32::try_from(used.count()).unwrap_or(u32::MAX))];
    }
    let mut used: BTreeMap<Ipv4Addr, u32> = BTreeMap::new();
    for (a, _) in seen.range(net.network()..=net.broadcast()) {
        if usable(net, *a)
            && let Ok(p) = Ipv4Net::new(*a, PART)
        {
            *used.entry(p.network()).or_default() += 1;
        }
    }
    let few = net.prefix_len() >= PART - 6;
    let firsts: BTreeSet<Ipv4Addr> = if few {
        net.subnets(PART)
            .into_iter()
            .flatten()
            .map(|p| p.network())
            .collect()
    } else {
        used.keys().copied().chain([net.network()]).collect()
    };
    firsts
        .into_iter()
        .filter_map(|f| Some((Ipv4Net::new(f, PART).ok()?, used.get(&f).copied().unwrap_or(0))))
        .collect()
}

/// A subnet, and the addresses in use in one part of it.
#[utoipa::path(get, path = "/api/v2/address-use/subnet", tag = "address use", params(SubnetParams),
    responses((status = 200, body = SubnetDetails), (status = 404, body = super::ErrorBody)))]
pub async fn read(
    State(state): State<AppState>,
    caller: Caller,
    params: Result<Query<SubnetParams>, QueryRejection>,
) -> Result<Json<SubnetDetails>, ApiError> {
    let Query(p) = params.map_err(|e| ApiError::BadRequest(e.body_text()))?;
    let net = parsed(&p.network)?;
    let scope = &caller.access.scope;
    let at = now();
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let world = World::load(&mut conn, scope, at)
        .await
        .map_err(ApiError::internal)?;
    let subnet = world.subnet(net).ok_or_else(not_found)?.clone();
    let mut parts = parts(net, &world.seen);
    let asked: Option<Ipv4Addr> = p.part.as_deref().and_then(|a| a.parse().ok());
    let asked = asked.filter(|a| net.contains(a));
    let part = match asked {
        Some(a) if net.prefix_len() < PART => {
            let this = Ipv4Net::new(a, PART).map_err(ApiError::internal)?.trunc();
            if !parts.iter().any(|p| p.0 == this) {
                parts.push((this, 0));
                parts.sort_unstable();
            }
            this
        }
        // The first one where something is.
        _ => {
            let first = parts.iter().find(|p| p.1 > 0).or(parts.first());
            first.ok_or_else(not_found)?.0
        }
    };
    let which: BTreeSet<Ipv4Addr> = world
        .seen
        .range(part.network()..=part.broadcast())
        .map(|(a, _)| *a)
        .filter(|a| usable(net, *a))
        .collect();
    let addresses = addresses(&mut conn, &world, &which, part, scope, at)
        .await
        .map_err(ApiError::internal)?;
    Ok(Json(SubnetDetails {
        subnet,
        parts: parts
            .into_iter()
            .map(|(p, used)| SubnetPart {
                first: p.network().to_string(),
                used,
            })
            .collect(),
        part: part.network().to_string(),
        addresses,
    }))
}

/// What a person wrote, checked.
fn fields(b: SubnetRequest) -> Result<(Ipv4Net, Subnet), ApiError> {
    let mut wrong: BTreeMap<String, String> = BTreeMap::new();
    let mut say = |field: &str, why: &str| drop(wrong.insert(field.to_owned(), why.to_owned()));
    let net = b.network.trim().parse::<Ipv4Net>().ok();
    if net.is_none() {
        say("network", "Write it like 10.20.50.0/24.");
    }
    let net = net.unwrap_or_default().trunc();
    if !(8..=30).contains(&net.prefix_len()) && b.network.contains('/') {
        say("network", "From /8 to /30.");
    }
    let name = b.name.trim().to_owned();
    if name.chars().count() > 100 || name.chars().any(char::is_control) {
        say("name", "At most 100 characters, on one line.");
    }
    if b.vlan.is_some_and(|v| !(1..=4094).contains(&v)) {
        say("vlan", "1 to 4094.");
    }
    let given = |a: Option<String>| a.map(|a| a.trim().to_owned()).filter(|a| !a.is_empty());
    let (first, last) = (given(b.dhcp_first), given(b.dhcp_last));
    let mut inside = |field: &str, a: Option<&String>| -> Option<Ipv4Addr> {
        let found = a?.parse().ok().filter(|a| usable(net, *a));
        if found.is_none() {
            say(field, "An address of this subnet.");
        }
        found
    };
    let (a, z) = (
        inside("dhcp_first", first.as_ref()),
        inside("dhcp_last", last.as_ref()),
    );
    if first.is_some() != last.is_some() {
        let missing = if first.is_none() {
            "dhcp_first"
        } else {
            "dhcp_last"
        };
        say(missing, "Give the first and the last address, or neither.");
    }
    if a.zip(z).is_some_and(|(a, z)| a > z) {
        say("dhcp_last", "Not before the first one.");
    }
    if !wrong.is_empty() {
        return Err(ApiError::Validation(wrong));
    }
    let subnet = Subnet {
        id: 0,
        network: net.to_string(),
        name,
        vlan: b.vlan,
        folder_id: b.folder_id,
        dhcp_first: a.map(|a| a.to_string()),
        dhcp_last: z.map(|a| a.to_string()),
        hidden: b.hidden,
    };
    Ok((net, subnet))
}

fn logged(s: &Subnet) -> Value {
    json!({ "name": s.network, "called": s.name, "vlan": s.vlan, "folder_id": s.folder_id,
            "dhcp_first": s.dhcp_first, "dhcp_last": s.dhcp_last, "hidden": s.hidden })
}

async fn record(
    conn: &mut PgConnection,
    caller: &Caller,
    id: i64,
    action: ChangeAction,
    (before, after): (Option<Value>, Option<Value>),
) -> Result<(), ApiError> {
    let change = Change {
        object_type: "subnet",
        object_id: &id.to_string(),
        action,
        before,
        after,
    };
    audit::record_change(conn, &caller.actor(), &caller.origin(), &change)
        .await
        .map_err(ApiError::internal)?;
    Ok(())
}

/// What is written down about a subnet now. 404 when the caller may not see
/// a subnet that is there.
async fn written(
    conn: &mut PgConnection,
    caller: &Caller,
    net: Ipv4Net,
    must: bool,
) -> Result<Option<Subnet>, ApiError> {
    let text = net.to_string();
    let was = store::subnets(conn).await.map_err(ApiError::internal)?;
    let was = was.into_iter().find(|s| s.network == text);
    let scope = &caller.access.scope;
    if (must || was.is_some()) && !scope.is_all() {
        let world = World::load(conn, scope, now())
            .await
            .map_err(ApiError::internal)?;
        world.subnet(net).ok_or_else(not_found)?;
    }
    Ok(was)
}

/// Adds a subnet that no router tells of, or writes down more about one.
#[utoipa::path(put, path = "/api/v2/address-use/subnet", tag = "address use", request_body = SubnetRequest,
    responses((status = 204), (status = 403, body = super::ErrorBody), (status = 404, body = super::ErrorBody),
              (status = 422, body = super::ErrorBody)))]
pub async fn write(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(body): ApiJson<SubnetRequest>,
) -> Result<StatusCode, ApiError> {
    caller.require_everywhere(Permission::InventoryEdit)?;
    let (net, mut subnet) = fields(body)?;
    let mut tx = state.store.pool().begin().await.map_err(ApiError::internal)?;
    let was = written(&mut tx, &caller, net, false).await?;
    let scope = &caller.access.scope;
    if let Some(id) = subnet.folder_id {
        let known = folders::get(&mut tx, id).await.map_err(ApiError::internal)?;
        if known.is_none() || !scope.sees_folder(id) {
            return Err(super::auth::field_error("folder_id", "Choose one of the list."));
        }
    } else if let Some(hidden) = was.as_ref().and_then(|w| w.folder_id)
        && !scope.sees_folder(hidden)
    {
        // It stays, as the caller cannot know of it.
        subnet.folder_id = Some(hidden);
    } else if !scope.is_all() && was.is_none() {
        let world = World::load(&mut tx, scope, now())
            .await
            .map_err(ApiError::internal)?;
        if world.subnet(net).is_none() {
            return Err(super::auth::field_error("folder_id", "Choose one of your sites."));
        }
    }
    let id = store::save(&mut tx, &subnet).await.map_err(ApiError::internal)?;
    let action = if was.is_some() {
        ChangeAction::Update
    } else {
        ChangeAction::Create
    };
    let change = (was.as_ref().map(logged), Some(logged(&subnet)));
    record(&mut tx, &caller, id, action, change).await?;
    tx.commit().await.map_err(ApiError::internal)?;
    Ok(StatusCode::NO_CONTENT)
}

/// Forgets what people wrote down about a subnet. One that a router tells of
/// stays in the list.
#[utoipa::path(delete, path = "/api/v2/address-use/subnet", tag = "address use", params(SubnetName),
    responses((status = 204), (status = 403, body = super::ErrorBody), (status = 404, body = super::ErrorBody)))]
pub async fn remove(
    State(state): State<AppState>,
    caller: Caller,
    params: Result<Query<SubnetName>, QueryRejection>,
) -> Result<StatusCode, ApiError> {
    caller.require_everywhere(Permission::InventoryEdit)?;
    let Query(p) = params.map_err(|e| ApiError::BadRequest(e.body_text()))?;
    let net = parsed(&p.network)?;
    let mut tx = state.store.pool().begin().await.map_err(ApiError::internal)?;
    let was = written(&mut tx, &caller, net, true)
        .await?
        .ok_or_else(not_found)?;
    store::delete(&mut tx, was.id).await.map_err(ApiError::internal)?;
    record(
        &mut tx,
        &caller,
        was.id,
        ChangeAction::Delete,
        (Some(logged(&was)), None),
    )
    .await?;
    tx.commit().await.map_err(ApiError::internal)?;
    Ok(StatusCode::NO_CONTENT)
}
