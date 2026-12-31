//! `/api/v2/find`: where a device is plugged in (phase 4, F1). Developer
//! notes: `v2/docs/dev/find-a-device.md`.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use axum::extract::rejection::QueryRejection;
use axum::extract::{Path, Query, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use sentinel_store::find::{self as store, Addressed, Asks};
use sentinel_store::links_between::{self, Basis};
use sentinel_store::{StoreError, connected as known, jacks, maps};
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use utoipa::{IntoParams, ToSchema};

use super::auth::Caller;
use super::connected::StationAddress;
use super::jacks::{JackView, WallJack};
use super::ports::PortRef;
use super::status::HostRef;
use super::{ApiError, ApiJson, AppState};
use crate::access::Scope;
use crate::connections::been::{self, Been};
use crate::connections::place::{self, How, Port, Sighting};
use crate::connections::{asked, maker};

/// Most devices in one answer.
const MOST: i64 = 200;
/// Most wall jacks in one answer.
const MOST_JACKS: i64 = 50;
/// Most lines of a list.
const MOST_LINES: usize = 500;
/// Longest text to look for.
const LONGEST: usize = 200;
const DAY: i64 = 86_400;

/// Routes nested under `/api/v2/find`.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/", get(search))
        .route("/list", post(list))
        .route("/{mac}", get(details))
}

/// Where a device is plugged in.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct FoundPlace {
    /// The switch, or with `arp` the router; null when the caller may not
    /// see it.
    pub on: Option<HostRef>,
    /// Its port; null when it does not say, or the caller may not see it.
    pub port: Option<PortRef>,
    /// VLAN, when the switch says it.
    pub vlan: Option<i32>,
    /// `port`: on this port. `access_point`: through the access point on it.
    /// `switch`: somewhere behind the switch on it, which Sentinel cannot
    /// read. `arp`: only a router has its address, no switch has it.
    pub how: String,
    /// The access point or the switch on that port, as it calls itself.
    pub via: Option<String>,
    /// Since when it is there (Unix seconds).
    pub since: i64,
    /// When it was seen there last (Unix seconds).
    pub seen: i64,
    /// The wall jack that this port is patched to.
    pub jack: Option<WallJack>,
}

/// A device that was found. Names are text from the network.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct FoundDevice {
    /// MAC address; null for a host in Sentinel that no switch or router has
    /// seen in 30 days.
    pub mac: Option<String>,
    /// Who made it, by its MAC address.
    pub maker: Option<String>,
    /// The device made its MAC address up, as phones do on Wi-Fi.
    pub made_up: bool,
    /// The host in Sentinel that it is, when the caller may see it.
    pub host: Option<HostRef>,
    /// It is a host in Sentinel, also when the caller may not see which.
    pub in_sentinel: bool,
    /// Serial number, as that host says it.
    pub serial: Option<String>,
    /// What it calls itself over LLDP or CDP.
    pub says: Option<String>,
    /// Its addresses, or the last it had.
    pub addresses: Vec<StationAddress>,
    /// Where it is, or was last; null when nothing has seen it.
    pub place: Option<FoundPlace>,
}

/// What fits.
#[derive(Debug, Serialize, ToSchema)]
pub struct FoundDevices {
    /// The best first, at most 200.
    pub devices: Vec<FoundDevice>,
    /// There are more: type more of it.
    pub more: bool,
    /// The wall jacks and rooms that fit, at most 50. The devices on them are
    /// among the others.
    pub jacks: Vec<JackView>,
}

/// What to look for.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct FindParams {
    /// A name, an address or its start, a MAC address in any way of writing
    /// it or at least four characters from its start or end, a maker, or a
    /// serial number.
    pub q: String,
}

/// Lines to look for.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct FindList {
    /// A name, an address, a MAC address or a serial number each, at most
    /// 500. What follows a comma, a semicolon or a tab does not count.
    pub lines: Vec<String>,
}

/// What a line of a list is.
#[derive(Debug, Serialize, ToSchema)]
pub struct FoundLine {
    /// What was looked for.
    pub asked: String,
    /// The best that fits; null when nothing does.
    pub device: Option<FoundDevice>,
    /// How many others fit too.
    pub others: usize,
}

/// A place where a device was.
#[derive(Debug, Serialize, ToSchema)]
pub struct WasThere {
    /// The switch; null when the caller may not see it.
    pub on: Option<HostRef>,
    /// Its port.
    pub port: Option<PortRef>,
    /// The wall jack that this port is patched to now.
    pub jack: Option<WallJack>,
    /// Its VLANs there.
    pub vlans: Vec<i32>,
    /// `port`, `access_point` or `switch`, as in a place.
    pub how: String,
    /// The access point or the switch on that port.
    pub via: Option<String>,
    /// The addresses it had there.
    pub addresses: Vec<String>,
    /// From when (Unix seconds).
    pub from: i64,
    /// Until when; null while it is there.
    pub to: Option<i64>,
}

/// A device on the way.
#[derive(Debug, Serialize, ToSchema)]
pub struct WayStep {
    /// The device; null when the caller may not see it.
    pub host: Option<HostRef>,
    /// Its port toward the one that was found.
    pub port: Option<PortRef>,
    /// Speed of that port (bits per second).
    pub speed_bps: Option<i64>,
    /// How much of that is used in the busier direction (percent).
    pub used: Option<f64>,
    /// The link on this port was worked out from MAC tables only.
    pub worked_out: bool,
}

/// All about one device.
#[derive(Debug, Serialize, ToSchema)]
pub struct FoundDetails {
    /// The device.
    pub device: FoundDevice,
    /// Where it was in the last 30 days, the latest first.
    pub been: Vec<WasThere>,
    /// The way its packets take, from the farthest device that has it in its
    /// tables to the port it is on.
    pub way: Vec<WayStep>,
}

/// Which folders the caller is limited to.
fn folders(scope: &Scope) -> Option<Vec<i64>> {
    match scope {
        Scope::All => None,
        Scope::Folders { visible, .. } => Some(visible.iter().copied().collect()),
    }
}

/// Everything that is known of some stations.
struct About<'a> {
    scope: &'a Scope,
    stays: HashMap<String, Vec<store::Stay>>,
    addresses: HashMap<String, Vec<Addressed>>,
    owners: HashMap<String, known::Owner>,
    said: HashMap<String, String>,
    leads: HashMap<i64, Port>,
    /// Name and folder of each switch and router.
    hosts: HashMap<i64, (String, i64)>,
    ports: HashMap<i64, maps::Port>,
    serials: HashMap<i64, String>,
    jacks: HashMap<i64, WallJack>,
}

impl<'a> About<'a> {
    async fn load(
        conn: &mut PgConnection,
        scope: &'a Scope,
        macs: &[String],
        at: i64,
    ) -> Result<Self, StoreError> {
        let mut stays: HashMap<String, Vec<store::Stay>> = HashMap::new();
        for s in store::stays(conn, macs).await? {
            stays.entry(s.mac.clone()).or_default().push(s);
        }
        let mut addresses: HashMap<String, Vec<Addressed>> = HashMap::new();
        for a in store::addresses(conn, macs).await? {
            addresses.entry(a.mac.clone()).or_default().push(a);
        }
        let mut owners: HashMap<String, known::Owner> = HashMap::new();
        // Of several with one address, the first that the caller may see.
        for o in known::owners(conn, macs, at).await? {
            let better = owners
                .get(&o.mac)
                .is_none_or(|k| !scope.sees_folder(k.folder_id) && scope.sees_folder(o.folder_id));
            if better {
                owners.insert(o.mac.clone(), o);
            }
        }
        let by_address: HashMap<String, String> = known::said_at(conn, macs)
            .await?
            .into_iter()
            .map(|s| (s.address, s.name))
            .collect();
        let mut said: HashMap<String, String> = store::said(conn, macs).await?.into_iter().collect();
        for (mac, all) in &addresses {
            let name = all
                .iter()
                .filter(|a| a.until.is_none())
                .find_map(|a| by_address.get(&a.address));
            if let Some(name) = name {
                said.entry(mac.clone()).or_insert_with(|| name.clone());
            }
        }
        let switch_ports: BTreeSet<i64> = stays.values().flatten().map(|s| s.port_id).collect();
        let switch_ports: Vec<i64> = switch_ports.into_iter().collect();
        let sees = |f: i64| scope.sees_folder(f);
        let leads = crate::connections::leads::ports(conn, &switch_ports, at, &sees).await?;
        let mut all_ports = switch_ports;
        all_ports.extend(addresses.values().flatten().filter_map(|a| a.port_id));
        let mut about = Self {
            scope,
            stays,
            addresses,
            owners,
            said,
            leads,
            hosts: HashMap::new(),
            ports: HashMap::new(),
            serials: HashMap::new(),
            jacks: HashMap::new(),
        };
        about.jacks = jacks::of_ports(conn, &all_ports)
            .await?
            .into_iter()
            .map(|(port, room, jack)| (port, WallJack { room, jack }))
            .collect();
        about.name_ports(conn, &all_ports).await?;
        let hosts: BTreeSet<i64> = about
            .stays
            .values()
            .flatten()
            .map(|s| s.host_id)
            .chain(about.addresses.values().flatten().map(|a| a.host_id))
            .collect();
        about
            .name_hosts(conn, &hosts.into_iter().collect::<Vec<_>>())
            .await?;
        let owners: Vec<i64> = about.owners.values().map(|o| o.host_id).collect();
        about.serials = store::serials(conn, &owners).await?.into_iter().collect();
        Ok(about)
    }

    async fn name_ports(&mut self, conn: &mut PgConnection, ids: &[i64]) -> Result<(), StoreError> {
        self.ports
            .extend(maps::ports(conn, ids).await?.into_iter().map(|p| (p.id, p)));
        Ok(())
    }

    async fn name_hosts(&mut self, conn: &mut PgConnection, ids: &[i64]) -> Result<(), StoreError> {
        let all = store::host_names(conn, ids).await?;
        self.hosts.extend(all.into_iter().map(|(id, n, f)| (id, (n, f))));
        Ok(())
    }

    /// The host, when the caller may see it.
    fn host(&self, id: i64) -> Option<HostRef> {
        let (name, folder) = self.hosts.get(&id)?;
        self.scope.sees_folder(*folder).then(|| HostRef {
            id,
            name: name.clone(),
        })
    }

    /// The port, when the caller may see its host.
    fn port(&self, host: i64, id: Option<i64>) -> Option<PortRef> {
        self.host(host)?;
        let p = self.ports.get(&id?)?;
        Some(PortRef {
            id: p.id,
            name: p.name.clone(),
        })
    }

    /// The wall jack of a port, when the caller may see its host.
    fn jack(&self, host: i64, port: i64) -> Option<WallJack> {
        self.host(host)?;
        self.jacks.get(&port).cloned()
    }

    fn sighting(&self, s: &store::Stay) -> Sighting {
        Sighting {
            mac: s.mac.clone(),
            host_id: s.host_id,
            port_id: s.port_id,
            vlan: s.vlan,
            since: s.since,
            seen: s.seen,
            owner: self.owners.get(&s.mac).map(|o| o.host_id),
        }
    }

    /// How a station is on a port and through what. The access point or the
    /// switch on the port is not behind itself.
    fn through(&self, mac: &str, host: i64, port: i64, how: How) -> (How, Option<String>) {
        if how == How::Port || self.host(host).is_none() {
            return (how, None);
        }
        let via = self.leads.get(&port).and_then(|p| p.name.clone());
        if via.is_some() && via.as_ref() == self.said.get(mac) {
            return (How::Port, None);
        }
        (how, via)
    }

    fn place(&self, mac: &str) -> Option<FoundPlace> {
        let all: Vec<Sighting> = self
            .stays
            .get(mac)
            .into_iter()
            .flatten()
            .map(|s| self.sighting(s))
            .collect();
        let on_port = place::place(&all, &self.leads).remove(mac);
        let address = self.addresses.get(mac).and_then(|a| a.first());
        // A router that has it now knows better than a switch did days ago.
        let gone = |seen: i64| address.is_some_and(|a| a.seen - seen > DAY);
        if let Some((s, how)) = on_port.filter(|(s, _)| !gone(s.seen)) {
            let (how, via) = self.through(mac, s.host_id, s.port_id, how);
            return Some(FoundPlace {
                on: self.host(s.host_id),
                port: self.port(s.host_id, Some(s.port_id)),
                vlan: Some(s.vlan).filter(|v| *v > 0),
                how: how.as_str().to_owned(),
                via,
                since: s.since,
                seen: s.seen,
                jack: self.jack(s.host_id, s.port_id),
            });
        }
        address.map(|a| FoundPlace {
            on: self.host(a.host_id),
            port: self.port(a.host_id, a.port_id),
            vlan: None,
            how: "arp".to_owned(),
            via: None,
            since: a.since,
            seen: a.seen,
            jack: None,
        })
    }

    fn device(&self, mac: &str) -> FoundDevice {
        let owner = self.owners.get(mac);
        let host = owner.filter(|o| self.scope.sees_folder(o.folder_id));
        let place = self.place(mac);
        let mut addresses: Vec<StationAddress> = Vec::new();
        let all = self.addresses.get(mac).map(Vec::as_slice).unwrap_or_default();
        // Those it has, or else those it had at last.
        let last = all.first().map_or(0, |a| a.seen);
        for a in all.iter().filter(|a| last - a.seen < DAY) {
            if !addresses.iter().any(|b| b.address == a.address) {
                addresses.push(StationAddress {
                    address: a.address.clone(),
                    dns: a.dns.clone(),
                    netbios: a.netbios.clone(),
                });
            }
        }
        FoundDevice {
            mac: Some(mac.to_owned()),
            maker: maker::maker(mac).map(str::to_owned),
            made_up: maker::is_made_up(mac),
            host: host.map(|o| HostRef {
                id: o.host_id,
                name: o.name.clone(),
            }),
            in_sentinel: owner.is_some(),
            serial: host.and_then(|o| self.serials.get(&o.host_id).cloned()),
            says: self.said.get(mac).cloned(),
            addresses,
            place,
        }
    }
}

/// One host or station that fits, before it is looked up.
enum Fits {
    Station(String),
    Host(store::HostHit),
}

/// What fits each question: at most `limit` hosts and stations, and how many
/// there are.
async fn fitting(
    conn: &mut PgConnection,
    asks: &Asks,
    makers: &[String],
    scope: &Scope,
    limit: i64,
) -> Result<BTreeMap<i32, (Vec<Fits>, usize)>, StoreError> {
    let folders = folders(scope);
    let folders = folders.as_deref();
    let hosts = store::hosts(conn, asks, folders, limit).await?;
    let ids: Vec<i64> = hosts.iter().map(|h| h.id).collect();
    let mut stations: HashMap<i64, Vec<String>> = HashMap::new();
    for (id, mac) in store::stations_of(conn, &ids).await? {
        stations.entry(id).or_default().push(mac);
    }
    let mut out: BTreeMap<i32, (Vec<Fits>, usize)> = BTreeMap::new();
    let mut had: HashSet<(i32, String)> = HashSet::new();
    for h in hosts {
        let entry = out.entry(h.n).or_default();
        let missing = usize::try_from(h.total).unwrap_or(0);
        entry.1 = entry.1.max(missing);
        match stations.get(&h.id) {
            Some(macs) => {
                for mac in macs {
                    if had.insert((h.n, mac.clone())) {
                        entry.0.push(Fits::Station(mac.clone()));
                    }
                }
            }
            None => entry.0.push(Fits::Host(h)),
        }
    }
    for s in store::stations(conn, asks, makers, folders, limit).await? {
        let entry = out.entry(s.n).or_default();
        entry.1 = entry.1.max(usize::try_from(s.total).unwrap_or(0));
        if had.insert((s.n, s.mac.clone())) {
            entry.0.push(Fits::Station(s.mac));
        }
    }
    for (all, total) in out.values_mut() {
        *total = (*total).max(all.len());
        all.truncate(usize::try_from(limit).unwrap_or(usize::MAX));
    }
    Ok(out)
}

/// A host that nothing has seen.
fn unseen(h: store::HostHit, serial: Option<String>) -> FoundDevice {
    FoundDevice {
        mac: None,
        maker: None,
        made_up: false,
        host: Some(HostRef {
            id: h.id,
            name: h.name,
        }),
        in_sentinel: true,
        serial,
        says: None,
        addresses: h
            .address
            .into_iter()
            .map(|address| StationAddress {
                address,
                dns: None,
                netbios: None,
            })
            .collect(),
        place: None,
    }
}

/// Devices that fit a text, by the MAC and ARP tables of the last 30 days
/// and by the hosts in Sentinel.
///
/// # Errors
/// When the database fails.
pub async fn devices(
    conn: &mut PgConnection,
    text: &str,
    scope: &Scope,
    at: i64,
) -> Result<FoundDevices, StoreError> {
    let mut asks = Asks::default();
    asked::read(0, text, false, &mut asks);
    // Only what can be a name can be a maker.
    let makers = if asks.kind.iter().any(|k| k == "name") {
        maker::prefixes(text)
    } else {
        Vec::new()
    };
    let (mut fits, total) = fitting(conn, &asks, &makers, scope, MOST)
        .await?
        .remove(&0)
        .unwrap_or_default();
    let more = total > fits.len();
    let jacks = jacks_of(conn, text, scope).await?;
    if !jacks.is_empty() {
        let had: HashSet<String> = fits
            .iter()
            .filter_map(|f| match f {
                Fits::Station(mac) => Some(mac.clone()),
                Fits::Host(_) => None,
            })
            .collect();
        let ports: Vec<i64> = jacks.iter().map(|j| j.port.id).collect();
        let on = jacks::stations_on(conn, &ports).await?;
        let new = on
            .into_iter()
            .map(|(_, mac)| mac)
            .filter(|mac| !had.contains(mac));
        let new: BTreeSet<String> = new.collect();
        let room = usize::try_from(MOST).unwrap_or(0).saturating_sub(fits.len());
        fits.extend(new.into_iter().take(room).map(Fits::Station));
    }
    let devices = look_up(conn, fits, scope, at).await?;
    Ok(FoundDevices { devices, more, jacks })
}

/// The wall jacks and rooms that fit a text.
async fn jacks_of(conn: &mut PgConnection, text: &str, scope: &Scope) -> Result<Vec<JackView>, StoreError> {
    let text = text.trim().to_lowercase();
    if text.chars().count() < 2 || text.parse::<std::net::IpAddr>().is_ok() {
        return Ok(Vec::new());
    }
    let all = jacks::find(
        conn,
        &asked::escaped(&text),
        folders(scope).as_deref(),
        MOST_JACKS,
    )
    .await?;
    Ok(all.into_iter().map(JackView::from).collect())
}

async fn look_up(
    conn: &mut PgConnection,
    fits: Vec<Fits>,
    scope: &Scope,
    at: i64,
) -> Result<Vec<FoundDevice>, StoreError> {
    let mut macs: BTreeSet<String> = BTreeSet::new();
    let mut ids = Vec::new();
    for f in &fits {
        match f {
            Fits::Station(mac) => drop(macs.insert(mac.clone())),
            Fits::Host(h) => ids.push(h.id),
        }
    }
    let about = About::load(conn, scope, &macs.into_iter().collect::<Vec<_>>(), at).await?;
    let mut serials: HashMap<i64, String> = store::serials(conn, &ids).await?.into_iter().collect();
    Ok(fits
        .into_iter()
        .map(|f| match f {
            Fits::Station(mac) => about.device(&mac),
            Fits::Host(h) => {
                let serial = serials.remove(&h.id);
                unseen(h, serial)
            }
        })
        .collect())
}

/// These stations, by MAC address.
pub(super) async fn stations(
    conn: &mut PgConnection,
    macs: &[String],
    scope: &Scope,
    at: i64,
) -> Result<HashMap<String, FoundDevice>, StoreError> {
    let about = About::load(conn, scope, macs, at).await?;
    Ok(macs.iter().map(|m| (m.clone(), about.device(m))).collect())
}

/// What each line of a list is.
///
/// # Errors
/// When the database fails.
pub async fn lines(
    conn: &mut PgConnection,
    lines: &[&str],
    scope: &Scope,
    at: i64,
) -> Result<Vec<FoundLine>, StoreError> {
    let mut asks = Asks::default();
    for (n, line) in (0..).zip(lines) {
        asked::read(n, line, true, &mut asks);
    }
    let mut fits = fitting(conn, &asks, &[], scope, 1).await?;
    let mut best = Vec::new();
    let mut found: Vec<FoundLine> = Vec::new();
    let mut has = Vec::new();
    for (n, line) in (0..).zip(lines) {
        let (first, total) = fits.remove(&n).unwrap_or_default();
        has.push(!first.is_empty());
        best.extend(first);
        found.push(FoundLine {
            asked: (*line).to_owned(),
            device: None,
            others: total.saturating_sub(1),
        });
    }
    let mut devices = look_up(conn, best, scope, at).await?.into_iter();
    for (line, _) in found.iter_mut().zip(has).filter(|(_, has)| *has) {
        line.device = devices.next();
    }
    Ok(found)
}

/// All about one device; `None` when nothing that the caller may see has
/// seen it.
///
/// # Errors
/// When the database fails.
pub async fn about(
    conn: &mut PgConnection,
    mac: &str,
    scope: &Scope,
    at: i64,
) -> Result<Option<FoundDetails>, StoreError> {
    let macs = [mac.to_owned()];
    let mut about = About::load(conn, scope, &macs, at).await?;
    if !about.hosts.values().any(|(_, f)| scope.sees_folder(*f)) {
        return Ok(None);
    }
    let device = about.device(mac);
    let stays = about.stays.remove(mac).unwrap_or_default();

    // What a port led to back then: how many others it had tells an uplink.
    let day = |t: i64| t - t.rem_euclid(DAY) + DAY;
    let then: BTreeSet<(i64, i64)> = stays.iter().map(|s| (s.port_id, day(s.seen))).collect();
    let (ports, times): (Vec<i64>, Vec<i64>) = then.into_iter().unzip();
    let counts: HashMap<(i64, i64), i64> = store::stations_then(conn, &ports, &times)
        .await?
        .into_iter()
        .map(|(p, t, n)| ((p, t), n))
        .collect();
    let all: Vec<been::Stay> = stays
        .iter()
        .map(|s| {
            let stations = counts.get(&(s.port_id, day(s.seen))).copied().unwrap_or(0);
            let port = Port {
                stations,
                ..about.leads.get(&s.port_id).cloned().unwrap_or_default()
            };
            been::Stay {
                host_id: s.host_id,
                port_id: s.port_id,
                vlan: s.vlan,
                since: s.since,
                until: s.until,
                seen: s.seen,
                how: place::how(&about.sighting(s), Some(&port)),
                stations,
            }
        })
        .collect();
    let had = about.addresses.get(mac).map(Vec::as_slice).unwrap_or_default();
    let been = been::been(&all)
        .into_iter()
        .map(|b| was_there(&about, mac, b, had))
        .collect();
    let way = way(conn, &mut about, &stays, mac).await?;
    Ok(Some(FoundDetails { device, been, way }))
}

fn was_there(about: &About<'_>, mac: &str, b: Been, had: &[Addressed]) -> WasThere {
    let (how, via) = about.through(mac, b.host_id, b.port_id, b.how);
    let to = b.to.unwrap_or(i64::MAX);
    let addresses: BTreeSet<&str> = had
        .iter()
        .filter(|a| a.since < to && a.until.unwrap_or(i64::MAX) > b.from)
        .map(|a| a.address.as_str())
        .collect();
    WasThere {
        on: about.host(b.host_id),
        port: about.port(b.host_id, Some(b.port_id)),
        jack: about.jack(b.host_id, b.port_id),
        vlans: b.vlans.into_iter().collect(),
        how: how.as_str().to_owned(),
        via,
        addresses: addresses.into_iter().map(str::to_owned).collect(),
        from: b.from,
        to: b.to,
    }
}

/// The way to where it is now.
async fn way(
    conn: &mut PgConnection,
    about: &mut About<'_>,
    stays: &[store::Stay],
    mac: &str,
) -> Result<Vec<WayStep>, StoreError> {
    let sightings: Vec<Sighting> = stays.iter().map(|s| about.sighting(s)).collect();
    let Some((last, _)) = place::place(&sightings, &about.leads).remove(mac) else {
        return Ok(Vec::new());
    };
    // The port on which each switch has it now.
    let mut newest: HashMap<i64, &store::Stay> = HashMap::new();
    for s in stays.iter().filter(|s| last.seen - s.seen <= DAY) {
        let n = newest.entry(s.host_id).or_insert(s);
        if s.seen > n.seen {
            *n = s;
        }
    }
    let mut ports: HashMap<i64, i64> = newest.iter().map(|(h, s)| (*h, s.port_id)).collect();
    ports.insert(last.host_id, last.port_id);
    let routers: HashSet<i64> = about
        .addresses
        .get(mac)
        .into_iter()
        .flatten()
        .filter(|a| a.until.is_none())
        .map(|a| a.host_id)
        .collect();
    let links = links_between::list(conn).await?;
    let steps = been::way(last.host_id, &ports, &routers, &links);
    let ids: Vec<i64> = steps.iter().filter_map(|s| s.port_id).collect();
    about.name_ports(conn, &ids).await?;
    Ok(steps
        .iter()
        .map(|s| {
            let port = about.port(s.host_id, s.port_id);
            let numbers = port.as_ref().and_then(|p| about.ports.get(&p.id));
            let speed_bps = numbers.and_then(|p| p.speed_bps).filter(|s| *s > 0);
            let busier = numbers.and_then(|p| p.coming.into_iter().chain(p.going).reduce(f64::max));
            WayStep {
                host: about.host(s.host_id),
                port,
                speed_bps,
                used: busier
                    .zip(speed_bps)
                    .map(|(b, s)| (b / s as f64 * 100.0).min(100.0)),
                worked_out: s
                    .link
                    .and_then(|i| links.get(i))
                    .is_some_and(|l| l.basis == Basis::WorkedOut),
            }
        })
        .collect())
}

/// Devices by name, address, MAC address, maker or serial number, and where
/// they are plugged in. Also those that were last seen up to 30 days ago.
#[utoipa::path(get, path = "/api/v2/find", tag = "devices", params(FindParams),
    responses((status = 200, body = FoundDevices), (status = 400, body = super::ErrorBody)))]
pub async fn search(
    State(state): State<AppState>,
    caller: Caller,
    params: Result<Query<FindParams>, QueryRejection>,
) -> Result<Json<FoundDevices>, ApiError> {
    let Query(p) = params.map_err(|e| ApiError::BadRequest(e.body_text()))?;
    if p.q.trim().is_empty() || p.q.chars().count() > LONGEST {
        return Err(ApiError::BadRequest(format!(
            "q must be 1 to {LONGEST} characters."
        )));
    }
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let found = devices(&mut conn, &p.q, &caller.access.scope, crate::triggers::now()).await;
    Ok(Json(found.map_err(ApiError::internal)?))
}

/// The same for a list, a line each. A part of a name does not count here.
#[utoipa::path(post, path = "/api/v2/find/list", tag = "devices", request_body = FindList,
    responses((status = 200, body = [FoundLine]), (status = 400, body = super::ErrorBody)))]
pub async fn list(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(body): ApiJson<FindList>,
) -> Result<Json<Vec<FoundLine>>, ApiError> {
    let all: Vec<&str> = body
        .lines
        .iter()
        .map(|l| asked::of_line(l))
        .filter(|l| !l.is_empty())
        .collect();
    if all.is_empty() || all.len() > MOST_LINES {
        return Err(ApiError::BadRequest(format!("lines must be 1 to {MOST_LINES}.")));
    }
    if all.iter().any(|l| l.chars().count() > LONGEST) {
        return Err(ApiError::BadRequest(format!(
            "A line can be at most {LONGEST} characters."
        )));
    }
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let found = lines(&mut conn, &all, &caller.access.scope, crate::triggers::now()).await;
    Ok(Json(found.map_err(ApiError::internal)?))
}

/// One device: where it is, the way to it, and where it was in the last 30
/// days.
#[utoipa::path(get, path = "/api/v2/find/{mac}", tag = "devices",
    params(("mac" = String, Path, description = "MAC address, in any way of writing it")),
    responses((status = 200, body = FoundDetails), (status = 404, body = super::ErrorBody)))]
pub async fn details(
    State(state): State<AppState>,
    caller: Caller,
    Path(mac): Path<String>,
) -> Result<Json<FoundDetails>, ApiError> {
    let not_found = || ApiError::NotFound("No device with this MAC address was seen in 30 days.".to_owned());
    let digits: String = mac.chars().filter(char::is_ascii_hexdigit).collect();
    if digits.len() != 12 || mac.len() > 20 {
        return Err(not_found());
    }
    let pairs: Vec<&str> = (0..6).filter_map(|i| digits.get(i * 2..i * 2 + 2)).collect();
    let mac = pairs.join(":").to_lowercase();
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    about(&mut conn, &mac, &caller.access.scope, crate::triggers::now())
        .await
        .map_err(ApiError::internal)?
        .map(Json)
        .ok_or_else(not_found)
}
