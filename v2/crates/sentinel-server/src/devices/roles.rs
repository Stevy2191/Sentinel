//! What each port is for, found out from what is on the other end, from
//! bundles and from the way to the internet, and always with the reason. A
//! role that a person chose never changes by itself.
//! Developer notes: `v2/docs/dev/devices.md`.

use std::collections::{BTreeMap, BTreeSet};
use std::net::Ipv4Addr;
use std::sync::LazyLock;

use ipnet::Ipv4Net;
use regex::Regex;
use sentinel_snmp::{Device, Oid, SnmpError, Value};
use sentinel_store::interfaces::{Interface, Kind, Place};
use sentinel_store::neighbors::Heard;

use crate::connections::links::{CROWD, FEW};

use super::look::clean;
use super::neighbors::short;

/// `dot3adAggPortAttachedAggID`: the bundle of each port.
const LACP: [u32; 11] = [1, 2, 840, 10006, 300, 43, 1, 2, 1, 1, 13];
/// `ifStackStatus`, by what is above and what is below.
const STACK: [u32; 11] = [1, 3, 6, 1, 2, 1, 31, 1, 2, 1, 3];
/// `ipForwarding.0`.
pub const FORWARDS: [u32; 9] = [1, 3, 6, 1, 2, 1, 4, 1, 0];
/// `ipAdEntIfIndex`, by address.
const ADDRESSES: [u32; 10] = [1, 3, 6, 1, 2, 1, 4, 20, 1, 2];
/// `ipAdEntNetMask`, the same way.
const MASKS: [u32; 10] = [1, 3, 6, 1, 2, 1, 4, 20, 1, 3];
/// Where the default routes go out, in three generations of the table. The
/// next hop is the end of the index, or beside it in the oldest.
const ROUTES: [&[u32]; 3] = [
    // inetCidrRouteIfIndex, IPv4, 0.0.0.0/0
    &[1, 3, 6, 1, 2, 1, 4, 24, 7, 1, 7, 1, 4, 0, 0, 0, 0, 0],
    // ipCidrRouteIfIndex, 0.0.0.0 mask 0.0.0.0
    &[1, 3, 6, 1, 2, 1, 4, 24, 4, 1, 5, 0, 0, 0, 0, 0, 0, 0, 0],
    // ipRouteIfIndex
    &[1, 3, 6, 1, 2, 1, 4, 21, 1, 2, 0, 0, 0, 0],
];
const OLD_NEXT_HOP: [u32; 14] = [1, 3, 6, 1, 2, 1, 4, 21, 1, 7, 0, 0, 0, 0];

/// `fgVWLHealthCheckLinkIfName`.
const SD_WAN: [u32; 13] = [1, 3, 6, 1, 4, 1, 12356, 101, 4, 9, 2, 1, 14];

/// `ifName`.
const NAME: [u32; 11] = [1, 3, 6, 1, 2, 1, 31, 1, 1, 1, 1];
/// Most default routes that are named.
const MAX_ROUTES: usize = 8;

/// A bundle that is down this long (seconds) has lost a port that is up: the
/// other end does not bundle, and the port works alone.
const ALONE_AFTER: i64 = 3_600;

/// A port that is down this long (seconds) is not used.
const UNUSED_AFTER: i64 = 7 * 86_400;

static WAN: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"(?i)^(?:wan\d*|ppp\d+|pppoe.*)$").ok());

/// Links of the network itself.
fn link(role: &str) -> bool {
    matches!(role, "uplink" | "network_link" | "wan")
}

/// Ports that are read at every poll for their role alone.
pub fn matters(role: &str) -> bool {
    link(role) || role == "server"
}

/// A default route: the number of its port, and to whom.
type Route = (u32, Option<Ipv4Addr>);

/// The way out of a device.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Ways {
    /// It passes on what is not for itself.
    pub forwards: bool,
    /// The numbers of the ports that default routes go out of.
    pub out: BTreeSet<u32>,
    /// To whom.
    pub next: BTreeSet<Ipv4Addr>,
    /// The numbers of ports with an address of the internet.
    pub public: BTreeSet<u32>,
    /// Its own addresses, by the number of the port.
    pub own: Vec<(u32, Ipv4Net)>,
    /// The names of the ports that share the way out, see [`lines`].
    pub lines: BTreeSet<String>,
}

/// An address that a provider could have given: also the shared ones of
/// 100.64.0.0/10.
fn public(a: Ipv4Addr) -> bool {
    let first = a.octets()[0];
    !(a.is_private() || a.is_loopback() || a.is_link_local() || first == 0 || first >= 224)
}

fn address(arcs: &[u32]) -> Option<Ipv4Addr> {
    let last = arcs.get(arcs.len().checked_sub(4)?..)?;
    let b: Vec<u8> = last.iter().filter_map(|a| u8::try_from(*a).ok()).collect();
    <[u8; 4]>::try_from(b).ok().map(Ipv4Addr::from)
}

fn number(v: &Value) -> Option<u32> {
    v.int().and_then(|n| u32::try_from(n).ok()).filter(|n| *n > 0)
}

/// Asks a device where its default routes go: whether it passes traffic on
/// at all, and the port and next hop of each route.
pub async fn routes(device: &mut Device) -> Result<(bool, BTreeSet<Route>), SnmpError> {
    let mut out = BTreeSet::new();
    let (forwards, hop) = (Oid::from_slice(&FORWARDS), Oid::from_slice(&OLD_NEXT_HOP));
    let said = device.get(&[forwards.clone(), hop.clone()]).await?;
    let forwards = said.get(&forwards).and_then(Value::int) == Some(1);
    for table in ROUTES {
        let walk = device.walk(&Oid::from_slice(&table[..table.len() - 1])).await?;
        for (oid, v) in &walk.values {
            let Some(n) = number(v).filter(|_| oid.arcs().starts_with(table)) else {
                continue;
            };
            let next = if oid.arcs().len() > table.len() {
                address(oid.arcs())
            } else if let Some(Value::Ip(a)) = said.get(&hop) {
                Some(*a)
            } else {
                None
            };
            // Some firewalls number their routes there (0.0.0.1) when a provider
            // gives the way: nobody has an address that begins with 0.
            out.insert((n, next.filter(|a| a.octets()[0] != 0)));
        }
        if !out.is_empty() {
            break;
        }
    }
    Ok((forwards, out))
}

/// Default routes in words: "wan1", or "Vlan10 via 10.20.0.2". The next hop
/// is left out when a provider gives it, as that one changes by itself. For
/// devices that pass traffic on; the way out of others is only for themselves.
pub async fn way_out(device: &mut Device) -> Result<Option<String>, SnmpError> {
    let (_, routes) = routes(device).await?;
    if routes.is_empty() {
        return Ok(None);
    }
    let name = |n: u32| Oid::from_slice(&NAME).child(n);
    let asked: Vec<Oid> = routes.iter().take(MAX_ROUTES).map(|r| name(r.0)).collect();
    let names = device.get(&asked).await?;
    let said: BTreeSet<String> = routes
        .iter()
        .take(MAX_ROUTES)
        .map(|(n, next)| {
            let port = names.get(&name(*n)).and_then(Value::text).and_then(|t| clean(&t));
            let port = port.unwrap_or_else(|| format!("port {n}")).replace(',', " ");
            match next.filter(|a| !public(*a)) {
                Some(a) => format!("{port} via {a}"),
                None => port,
            }
        })
        .collect();
    Ok(Some(said.into_iter().collect::<Vec<_>>().join(", ")))
}

/// Asks a device where its default routes go, and which of its ports have an
/// address of the internet.
pub async fn ways(device: &mut Device) -> Result<Ways, SnmpError> {
    let (forwards, routes) = routes(device).await?;
    let mut out = Ways {
        forwards,
        out: routes.iter().map(|r| r.0).collect(),
        next: routes.iter().filter_map(|r| r.1).collect(),
        ..Ways::default()
    };
    let mut ports = BTreeMap::new();
    if out.forwards {
        for (oid, v) in device.walk(&Oid::from_slice(&ADDRESSES)).await?.values {
            let (Some(n), Some(a)) = (number(&v), address(oid.arcs())) else {
                continue;
            };
            if public(a) {
                out.public.insert(n);
            }
            ports.insert(a, n);
        }
        for (oid, v) in device.walk(&Oid::from_slice(&MASKS)).await?.values {
            if let (Some(a), Value::Ip(mask)) = (address(oid.arcs()), v)
                && let Some(n) = ports.get(&a)
                && !(a.is_loopback() || a.is_unspecified() || a.is_link_local())
                && let Ok(net) = Ipv4Net::with_netmask(a, mask)
            {
                out.own.push((*n, net));
            }
        }
    }
    Ok(out)
}

/// The members of a FortiGate's SD-WAN that a health check goes through. Its
/// routes may name only one of them.
pub async fn lines(device: &mut Device) -> Result<BTreeSet<String>, SnmpError> {
    match device.walk(&Oid::from_slice(&SD_WAN)).await {
        Err(e) if e.answered() => Ok(BTreeSet::new()),
        Err(e) => Err(e),
        Ok(all) => Ok(all.values.iter().filter_map(|(_, v)| clean(&v.text()?)).collect()),
    }
}

/// The addresses that a device has itself, without those that tell nothing.
pub(crate) async fn own_addresses(device: &mut Device) -> Result<Vec<Ipv4Addr>, SnmpError> {
    let all = device.walk(&Oid::from_slice(&ADDRESSES)).await?.values;
    Ok(all
        .iter()
        .filter_map(|(oid, _)| address(oid.arcs()))
        .filter(|a| !(a.is_loopback() || a.is_unspecified() || a.is_link_local()))
        .collect())
}

/// The bundle of each port that is in one, both by number.
pub async fn bundles(
    device: &mut Device,
    ports: &BTreeMap<u32, Interface>,
) -> Result<BTreeMap<u32, u32>, SnmpError> {
    let is = |n: u32| ports.get(&n).is_some_and(|p| p.seen.kind == Kind::Bundle);
    let mut out = BTreeMap::new();
    let count = ports.values().filter(|p| p.seen.kind == Kind::Bundle).count();
    if count == 0 {
        return Ok(out);
    }
    let below = Oid::from_slice(&LACP);
    for (oid, v) in device.walk(&below).await?.values {
        let index = oid.strip_prefix(&below);
        if let (Some([n]), Some(to)) = (index.as_ref().map(Oid::arcs), number(&v))
            && is(to)
            && !is(*n)
        {
            out.insert(*n, to);
        }
    }
    // Bundles without a protocol are not in that table.
    let known: BTreeSet<u32> = out.values().copied().collect();
    if known.len() < count {
        let below = Oid::from_slice(&STACK);
        for (oid, v) in device.walk(&below).await?.values {
            let index = oid.strip_prefix(&below);
            if let (Some([above, port]), Some(1)) = (index.as_ref().map(Oid::arcs), v.int())
                && is(*above)
                && !known.contains(above)
                && ports.contains_key(port)
                && !is(*port)
            {
                out.entry(*port).or_insert(*above);
            }
        }
    }
    Ok(out)
}

/// Everything a role is found from.
#[derive(Debug, Default)]
pub struct Around<'a> {
    /// The ports by number, as they are kept.
    pub ports: BTreeMap<u32, Interface>,
    /// See [`bundles`].
    pub bundles: BTreeMap<u32, u32>,
    /// Those that are there now.
    pub heard: &'a [Heard],
    /// See [`ways`].
    pub ways: Ways,
    /// Its profile says that it is a router or a firewall.
    pub gateway: bool,
    /// What its MAC table has behind a port, by the id of the port.
    pub behind: BTreeMap<i64, Behind>,
}

/// What is behind a port.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Behind {
    /// How many stations.
    pub stations: i64,
    /// The name of a switch or router of ours among them.
    pub switch: Option<String>,
    /// A server or an access point of ours is among them: it can have all the
    /// others itself.
    pub host: bool,
}

/// One that a port leads to.
struct End<'a> {
    heard: &'a Heard,
    /// The same for every port that leads there.
    who: String,
}

impl End<'_> {
    fn name(&self) -> &str {
        let h = self.heard;
        if h.name.is_empty() { &h.key } else { &h.name }
    }

    fn reason(&self) -> String {
        let h = self.heard;
        let port = [&h.port, &h.port_label].into_iter().find(|p| !p.is_empty());
        let port = port.map(|p| format!(", port {p}")).unwrap_or_default();
        format!(
            "Connected to {}{port} ({})",
            self.name(),
            h.protocol.to_uppercase()
        )
    }
}

/// Why a crowded port is part of the network.
const THROUGH: &str = "Several devices are heard through it (CDP), so there is a switch on it";

/// The same by the number of stations.
const MANY: &str = "Many devices are behind it (MAC table), so there is probably a switch on it";

/// More stations than one cable has without a switch. A port that is a link
/// stays one until most of them are gone, so that it does not go back and forth.
fn many(p: &Interface, b: &Behind) -> bool {
    let few = if link(&p.role) { FEW / 2 } else { FEW };
    !b.host && b.stations > few
}

/// The ports on which more is heard over CDP than a cable has ends: a switch
/// that passes CDP on is there, and says nothing of itself.
fn crowded(heard: &[Heard]) -> BTreeSet<i64> {
    let mut all: BTreeMap<i64, usize> = BTreeMap::new();
    for id in heard
        .iter()
        .filter(|h| h.protocol == "cdp")
        .filter_map(|h| h.interface_id)
    {
        *all.entry(id).or_default() += 1;
    }
    all.into_iter()
        .filter(|(_, n)| *n >= CROWD)
        .map(|(id, _)| id)
        .collect()
}

/// Part of the network, not at its edge.
fn network(h: &Heard) -> bool {
    matches!(h.kind.as_str(), "switch" | "router")
}

/// What each port is for, and its bundle: those that change.
pub fn decide(a: &Around<'_>, at: i64) -> Vec<Place> {
    let up = |p: &Interface| matches!(p.seen.oper_status.as_str(), "up" | "unknown");
    let bundle_of: BTreeMap<i64, i64> = a
        .ports
        .iter()
        .filter_map(|(n, p)| {
            let bundle = a.bundles.get(n).and_then(|b| a.ports.get(b));
            let dead = |b: &Interface| b.down_since.is_some_and(|d| at - d >= ALONE_AFTER);
            let now = bundle.filter(|b| !(up(p) && dead(b))).map(|b| b.id);
            // A port that is down leaves its bundle, but is meant for it.
            let was = p
                .bundle_id
                .filter(|b| !up(p) && a.ports.values().any(|o| o.id == *b));
            Some((p.id, now.or(was)?))
        })
        .collect();
    let mut ends: BTreeMap<i64, Vec<End<'_>>> = BTreeMap::new();
    let crowded = crowded(a.heard);
    for heard in a.heard {
        if let Some(id) = heard.interface_id {
            // Any of them can be anywhere behind that switch.
            if heard.protocol == "cdp" && crowded.contains(&id) {
                continue;
            }
            let who = match (heard.peer_id, short(&heard.name)) {
                (Some(id), _) => format!("#{id}"),
                (None, n) if !n.is_empty() => n,
                _ => heard.key.clone(),
            };
            ends.entry(id).or_default().push(End { heard, who });
        }
    }
    // LLDP says more than CDP.
    for all in ends.values_mut() {
        all.sort_by_key(|e| (e.heard.protocol != "lldp", e.heard.key.clone()));
    }
    let first = |id: i64, fits: &dyn Fn(&Heard) -> bool| {
        ends.get(&id).and_then(|all| all.iter().find(|e| fits(e.heard)))
    };
    let wan = wan(a, &|id| {
        let own = |h: &Heard| network(h) && h.peer_id.is_some();
        first(id, &own).is_some()
    });
    let links: Vec<&End<'_>> = ends
        .iter()
        .filter(|(id, _)| !wan.contains_key(id))
        .flat_map(|(_, all)| all.iter().filter(|e| network(e.heard)))
        .collect();
    let up_to = upward(a, &links, wan.is_empty());

    // Ports with a switch that does not speak for itself, and how that is known.
    let mut silent: BTreeMap<i64, String> = BTreeMap::new();
    for p in a.ports.values().filter(|p| p.seen.kind != Kind::Virtual) {
        let heard = |role: &str| first(p.id, &|h| h.kind == role).is_some();
        let why = if wan.contains_key(&p.id) || first(p.id, &network).is_some() {
            None
        } else if crowded.contains(&p.id) {
            Some(THROUGH.to_owned())
        } else if let Some(b) = a.behind.get(&p.id).filter(|_| up(p) && !heard("server")) {
            let ours = b.switch.as_ref();
            ours.map(|n| format!("{n} is behind it (MAC table)"))
                .or_else(|| (!heard("access_point") && many(p, b)).then(|| MANY.to_owned()))
        } else {
            None
        };
        if let Some(why) = why {
            silent.insert(p.id, why);
        }
    }
    let ways: BTreeSet<i64> = silent.keys().map(|p| *bundle_of.get(p).unwrap_or(p)).collect();
    let own = |p: &Interface| -> Option<(&'static str, String)> {
        if let Some(why) = wan.get(&p.id) {
            return Some(("wan", why.clone()));
        }
        if let Some(e) = first(p.id, &network) {
            let role = if up_to.contains(&e.who) {
                "uplink"
            } else {
                "network_link"
            };
            return Some((role, e.reason()));
        }
        if let Some(why) = silent.get(&p.id) {
            let only = wan.is_empty() && links.is_empty() && ways.len() == 1;
            let role = if only { "uplink" } else { "network_link" };
            return Some((role, why.clone()));
        }
        for role in ["access_point", "phone", "server"] {
            if let Some(e) = first(p.id, &|h| h.kind == role) {
                return Some((role, e.reason()));
            }
        }
        None
    };
    // A bundle and its ports lead to the same place.
    let shared = |p: &Interface| {
        let bundle = if p.seen.kind == Kind::Bundle {
            p.id
        } else {
            *bundle_of.get(&p.id)?
        };
        let all: Vec<_> = a
            .ports
            .values()
            .filter(|o| o.id != p.id && (o.id == bundle || bundle_of.get(&o.id) == Some(&bundle)))
            .filter_map(own)
            .collect();
        let best = all.iter().find(|(role, _)| link(role)).or_else(|| all.first());
        let (role, why) = best?.clone();
        let name = a.ports.values().find(|o| o.id == bundle).map(|o| &o.seen.name);
        let why = if p.id == bundle {
            why
        } else {
            format!("Part of {}. {why}", name.map_or("a bundle", String::as_str))
        };
        Some((role, why))
    };
    let role = |p: &Interface| -> (&'static str, String) {
        let long = p.down_since.is_some_and(|d| at - d >= UNUSED_AFTER);
        let kept = ["uplink", "network_link", "wan", "access_point", "phone", "server"]
            .into_iter()
            .find(|r| *r == p.role && !p.role_set);
        match kept {
            // It lost what told us, but not its cable.
            Some(r) if !up(p) && (link(r) || !long) => return (r, p.role_reason.clone()),
            _ => {}
        }
        // The way to the internet can be inside the device.
        // A phone can be heard on one port of a bundle that leads to a switch.
        let mine = own(p);
        let found = match &mine {
            Some((role, _)) if link(role) => mine,
            _ => shared(p)
                .filter(|(role, _)| mine.is_none() || link(role))
                .or(mine),
        };
        if let Some(found) = found {
            return found;
        }
        if p.seen.kind == Kind::Physical && !up(p) && long {
            return ("unused", "Nothing was connected for a week or longer".to_owned());
        }
        ("access", String::new())
    };
    a.ports
        .values()
        .filter_map(|p| {
            let (role, reason) = role(p);
            let place = Place {
                id: p.id,
                bundle_id: bundle_of.get(&p.id).copied(),
                role,
                reason: reason.chars().take(500).collect(),
            };
            let same = p.role_set || (p.role == place.role && p.role_reason == place.reason);
            (!same || p.bundle_id != place.bundle_id).then_some(place)
        })
        .collect()
}

/// The ports to the internet and why: those that [`way_to_internet`] finds,
/// and the other lines of the same SD-WAN. A tunnel in it is not a cable.
fn wan(a: &Around<'_>, ours: &dyn Fn(i64) -> bool) -> BTreeMap<i64, String> {
    let mut found = way_to_internet(a, ours);
    if a.ways.forwards {
        for p in a.ports.values() {
            if a.ways.lines.contains(&p.seen.name) && p.seen.kind != Kind::Virtual && !ours(p.id) {
                let why = "One of the lines of its SD-WAN".to_owned();
                found.entry(p.id).or_insert(why);
            }
        }
    }
    found
}

/// The ports to the internet and why, by the first rule that finds any.
fn way_to_internet(a: &Around<'_>, ours: &dyn Fn(i64) -> bool) -> BTreeMap<i64, String> {
    let named = |p: &Interface| WAN.as_ref().is_some_and(|r| r.is_match(&p.seen.name));
    if !a.ways.forwards {
        return BTreeMap::new();
    }
    // A VLAN on a port, as in "eth4.100", goes out of that port.
    let cable = |n: &u32| {
        let p = a.ports.get(n)?;
        if p.seen.kind != Kind::Virtual || named(p) {
            return Some(p);
        }
        let (below, _) = p.seen.name.rsplit_once('.')?;
        a.ports
            .values()
            .find(|o| o.seen.name == below && o.seen.kind != Kind::Virtual)
    };
    let known = a.ways.next.iter().any(|n| public(*n));
    let route =
        |n: &u32, p: &Interface| !ours(p.id) && (a.gateway || known || named(p) || a.ways.public.contains(n));
    let found: BTreeMap<i64, String> = a
        .ways
        .out
        .iter()
        .filter_map(|n| {
            let p = cable(n).filter(|p| route(n, p))?;
            Some((p.id, "The default route goes out here".to_owned()))
        })
        .collect();
    if !found.is_empty() {
        return found;
    }
    let up = |p: &&Interface| p.seen.oper_status == "up" && !ours(p.id);
    let found: BTreeMap<i64, String> = a
        .ways
        .public
        .iter()
        .filter_map(|n| cable(n).filter(up))
        .map(|p| (p.id, "It has a public address".to_owned()))
        .collect();
    if !found.is_empty() {
        return found;
    }
    a.ports
        .values()
        .filter(|p| named(p) && up(p))
        .map(|p| (p.id, format!("It is named {}", p.seen.name)))
        .collect()
}

/// Which neighbors lead toward the core: the one that the default route
/// goes to, or the only one there is, or the only router.
fn upward(a: &Around<'_>, links: &[&End<'_>], inside: bool) -> BTreeSet<String> {
    if !inside {
        // This is the core itself.
        return BTreeSet::new();
    }
    let who = |fits: &dyn Fn(&Heard) -> bool| -> BTreeSet<String> {
        links
            .iter()
            .filter(|e| fits(e.heard))
            .map(|e| e.who.clone())
            .collect()
    };
    let out: BTreeSet<i64> = a
        .ways
        .out
        .iter()
        .filter_map(|n| a.ports.get(n))
        .map(|p| p.id)
        .collect();
    let next: BTreeSet<String> = a.ways.next.iter().map(ToString::to_string).collect();
    let route = who(&|h| {
        h.interface_id.is_some_and(|i| out.contains(&i))
            || h.address.as_ref().is_some_and(|x| next.contains(x))
    });
    if !route.is_empty() {
        return route;
    }
    let (all, routers) = (who(&|_| true), who(&|h| h.kind == "router"));
    match (all.len(), routers.len()) {
        (1, _) => all,
        (_, 1) => routers,
        _ => BTreeSet::new(),
    }
}

#[cfg(test)]
mod tests {
    use sentinel_store::interfaces::Seen;

    use super::*;

    const NOW: i64 = 1_800_000_000;

    fn port(n: u32, name: &str, kind: Kind) -> (u32, Interface) {
        let p = Interface {
            id: 100 + i64::from(n),
            seen: Seen {
                name: name.to_owned(),
                if_index: n.into(),
                oper_status: "up".to_owned(),
                kind,
                ..Seen::default()
            },
            role: "access".to_owned(),
            ..Interface::default()
        };
        (n, p)
    }

    fn switch() -> BTreeMap<u32, Interface> {
        let names = ["Gi1", "Gi2", "Gi3", "Gi4", "Gi5", "Gi6"];
        let ports = (1..).zip(names).map(|(n, name)| port(n, name, Kind::Physical));
        ports
            .chain([port(20, "Po1", Kind::Bundle), port(30, "Vl10", Kind::Virtual)])
            .collect()
    }

    fn heard(n: i64, name: &str, kind: &str) -> Heard {
        Heard {
            interface_id: Some(100 + n),
            protocol: "lldp".to_owned(),
            key: name.to_owned(),
            name: name.to_owned(),
            port: "Gi9".to_owned(),
            kind: kind.to_owned(),
            ..Heard::default()
        }
    }

    /// The roles that change, by the number of the port.
    fn roles(a: &Around<'_>) -> Vec<(i64, &'static str, String)> {
        decide(a, NOW)
            .into_iter()
            .map(|p| (p.id - 100, p.role, p.reason))
            .collect()
    }

    fn short_roles(a: &Around<'_>) -> Vec<(i64, &'static str)> {
        roles(a).into_iter().map(|(n, r, _)| (n, r)).collect()
    }

    #[test]
    fn a_crowd_over_cdp_is_behind_a_switch() {
        let cdp = |n, name: &str, kind: &str| Heard {
            protocol: "cdp".to_owned(),
            ..heard(n, name, kind)
        };
        let mut all = vec![
            cdp(1, "SEP1", "phone"),
            cdp(1, "SEP2", "phone"),
            cdp(1, "far-switch", "switch"),
            cdp(2, "SEP3", "phone"),
        ];
        let of = |all: &[Heard]| {
            roles(&Around {
                ports: switch(),
                heard: all,
                ..Around::default()
            })
        };
        let got = of(&all);
        assert_eq!(got[0], (1, "uplink", THROUGH.to_owned()));
        assert_eq!((got[1].0, got[1].1), (2, "phone"));
        // With another way up it is one link of several.
        all.push(heard(3, "core", "switch"));
        let got: Vec<_> = of(&all).into_iter().map(|(n, r, _)| (n, r)).collect();
        assert_eq!(got, [(1, "network_link"), (2, "phone"), (3, "uplink")]);
        // LLDP is not passed on, so that is the switch.
        all.push(heard(1, "near-switch", "switch"));
        assert!(of(&all)[0].2.contains("near-switch"));
    }

    #[test]
    fn a_switch_that_is_only_in_the_mac_table_is_a_link() {
        let of = |stations, switch: Option<&str>| Behind {
            stations,
            switch: switch.map(str::to_owned),
            host: false,
        };
        let all = [
            heard(1, "adapter", "phone"),
            heard(2, "SEP", "phone"),
            heard(3, "ap", "access_point"),
            heard(4, "vm-host", "server"),
            heard(5, "adapter-2", "phone"),
        ];
        let mut a = Around {
            ports: switch(),
            bundles: BTreeMap::from([(5, 20), (6, 20)]),
            heard: &all,
            behind: BTreeMap::from([
                (101, of(3, Some("annex"))),
                (102, of(2, None)),
                (103, of(40, None)),
                (104, of(40, Some("virtual-router"))),
                (120, of(30, None)),
                // An address of the switch itself is no cable.
                (130, of(90, Some("annex"))),
            ]),
            ..Around::default()
        };
        let got = roles(&a);
        assert_eq!(
            got[0],
            (1, "network_link", "annex is behind it (MAC table)".to_owned())
        );
        assert_eq!(
            short_roles(&a),
            [
                (1, "network_link"),
                (2, "phone"),
                (3, "access_point"),
                (4, "server"),
                (5, "network_link"),
                (6, "network_link"),
                (20, "network_link"),
            ]
        );
        // The bundle alone is the way up.
        a.behind.remove(&101);
        assert_eq!(
            short_roles(&a)[4..],
            [(5, "uplink"), (6, "uplink"), (20, "uplink")]
        );
        // A few less do not change it back; a server of ours explains them all.
        let bundle = |a: &mut Around<'_>, role: &str, b: Behind| {
            a.ports
                .values_mut()
                .filter(|p| p.id == 120)
                .for_each(|p| role.clone_into(&mut p.role));
            a.behind.insert(120, b);
            short_roles(a).into_iter().find(|(n, _)| *n == 20).map(|(_, r)| r)
        };
        assert_eq!(bundle(&mut a, "access", of(8, None)), Some("phone"));
        assert_eq!(bundle(&mut a, "network_link", of(8, None)), Some("uplink"));
        assert_eq!(bundle(&mut a, "network_link", of(4, None)), Some("phone"));
        let vms = Behind {
            host: true,
            ..of(40, None)
        };
        assert_eq!(bundle(&mut a, "access", vms), Some("phone"));
    }

    #[test]
    fn the_only_switch_around_is_the_way_up() {
        let mut all = vec![
            heard(1, "core.example.org", "switch"),
            heard(2, "ap", "access_point"),
            heard(3, "SEP", "phone"),
            heard(4, "nas", "other"),
        ];
        let mut cdp = heard(1, "core", "switch");
        cdp.protocol = "cdp".to_owned();
        all.insert(0, cdp);
        let mut a = Around {
            ports: switch(),
            heard: &all,
            ..Around::default()
        };
        let got = roles(&a);
        assert_eq!(
            got[0],
            (
                1,
                "uplink",
                "Connected to core.example.org, port Gi9 (LLDP)".to_owned()
            )
        );
        assert_eq!(short_roles(&a)[1..], [(2, "access_point"), (3, "phone")]);

        // With a second switch nobody knows which way is up, until the
        // default route says so.
        let mut two = all.clone();
        two.push(heard(5, "annex", "switch"));
        two[1].address = Some("10.20.0.1".to_owned());
        a.heard = &two;
        let links =
            |r: Vec<(i64, &'static str)>| -> Vec<_> { r.into_iter().filter(|(_, r)| link(r)).collect() };
        assert_eq!(links(short_roles(&a)), [(1, "network_link"), (5, "network_link")]);
        a.ways.next.insert(Ipv4Addr::new(10, 20, 0, 1));
        assert_eq!(links(short_roles(&a)), [(1, "uplink"), (5, "network_link")]);
        a.ways.next.clear();
        a.ways.out.insert(5);
        a.ways.forwards = true;
        assert_eq!(links(short_roles(&a)), [(1, "network_link"), (5, "uplink")]);
    }

    /// The other end does not bundle: the bundle is down and its port is up.
    #[test]
    fn a_port_whose_bundle_is_dead_works_alone() {
        let all = [heard(1, "core", "switch")];
        let mut a = Around {
            ports: switch(),
            bundles: BTreeMap::from([(1, 20)]),
            heard: &all,
            ..Around::default()
        };
        let mut bundle_of = |since: i64| {
            if let Some(b) = a.ports.get_mut(&20) {
                b.seen.oper_status = "down".to_owned();
                b.down_since = Some(NOW - since);
            }
            let got = decide(&a, NOW);
            got.iter().find(|p| p.id == 101).map(|p| (p.role, p.bundle_id))
        };
        // It may only be starting.
        assert_eq!(bundle_of(60), Some(("uplink", Some(120))));
        assert_eq!(bundle_of(86_400), Some(("uplink", None)));
    }

    #[test]
    fn a_bundle_and_its_ports_go_together() {
        let all = [heard(1, "core", "switch")];
        let mut a = Around {
            ports: switch(),
            bundles: BTreeMap::from([(1, 20), (2, 20)]),
            heard: &all,
            ..Around::default()
        };
        let got = decide(&a, NOW);
        let of = |n: i64| got.iter().find(|p| p.id == 100 + n);
        assert_eq!(
            of(2).map(|p| (p.role, p.bundle_id, p.reason.as_str())),
            Some((
                "uplink",
                Some(120),
                "Part of Po1. Connected to core, port Gi9 (LLDP)"
            ))
        );
        assert_eq!(of(20).map(|p| (p.role, p.bundle_id)), Some(("uplink", None)));
        // One goes down and leaves: it is meant to be there.
        for p in &got {
            for q in a.ports.values_mut().filter(|q| q.id == p.id) {
                q.bundle_id = p.bundle_id;
                q.role = p.role.to_owned();
                q.role_reason.clone_from(&p.reason);
            }
        }
        assert_eq!(decide(&a, NOW), [], "nothing new");
        a.bundles.remove(&2);
        if let Some(p) = a.ports.get_mut(&2) {
            p.seen.oper_status = "down".to_owned();
            p.down_since = Some(NOW - 60 * 86_400);
        }
        assert_eq!(decide(&a, NOW), []);
        // Up again and not in it: something else is there.
        if let Some(p) = a.ports.get_mut(&2) {
            p.seen.oper_status = "up".to_owned();
        }
        let got = decide(&a, NOW);
        assert_eq!((got[0].role, got[0].bundle_id), ("access", None));
    }

    #[test]
    fn the_way_to_the_internet() {
        let ports = || -> BTreeMap<u32, Interface> {
            [
                port(1, "eth0", Kind::Physical),
                port(2, "eth4", Kind::Physical),
                port(3, "eth4.100", Kind::Virtual),
                port(4, "wan2", Kind::Physical),
            ]
            .into()
        };
        let modem = [heard(2, "provider", "switch"), heard(1, "core", "switch")];
        let mut a = Around {
            ports: ports(),
            heard: &modem,
            gateway: true,
            ways: Ways {
                forwards: true,
                out: BTreeSet::from([3]),
                ..Ways::default()
            },
            ..Around::default()
        };
        // The cable below the VLAN; the switches behind it are below.
        assert_eq!(short_roles(&a), [(1, "network_link"), (2, "wan")]);
        // A switch with routes has none, though a default route goes out.
        a.gateway = false;
        a.ways.out = BTreeSet::from([2]);
        a.ports.remove(&4);
        assert_eq!(short_roles(&a), [(1, "network_link"), (2, "uplink")]);
        // Unless the next stop is the provider.
        a.ways.next.insert(Ipv4Addr::new(203, 0, 113, 1));
        assert_eq!(short_roles(&a)[1], (2, "wan"));
        a.ports = ports();
        // No route is known, but an address or a name.
        a.ways = Ways {
            forwards: true,
            public: BTreeSet::from([2]),
            ..Ways::default()
        };
        assert_eq!(roles(&a)[1].2, "It has a public address");
        a.ways.public.clear();
        assert_eq!(short_roles(&a)[2], (4, "wan"));
        // The other lines of an SD-WAN, though one route is told. Not a
        // tunnel in it, nor the way to a switch of ours.
        a.gateway = true;
        a.ways.out = BTreeSet::from([4]);
        a.ways.lines = ["eth4", "eth4.100", "wan2"].map(str::to_owned).into();
        assert_eq!(short_roles(&a), [(1, "network_link"), (2, "wan"), (4, "wan")]);
        a.ways.forwards = false;
        assert!(!short_roles(&a).iter().any(|(_, r)| *r == "wan"));
        assert!(public(Ipv4Addr::new(100, 64, 0, 1)) && !public(Ipv4Addr::new(192, 168, 1, 1)));
    }

    #[test]
    fn what_people_chose_stays_and_empty_ports_are_unused() {
        let all = [heard(1, "core", "switch")];
        let mut a = Around {
            ports: switch(),
            heard: &all,
            ..Around::default()
        };
        for (n, since, role) in [
            (2, 8, "access"),
            (3, 6, "access"),
            (4, 8, "phone"),
            (5, 6, "phone"),
        ] {
            if let Some(p) = a.ports.get_mut(&n) {
                p.seen.oper_status = "down".to_owned();
                p.down_since = Some(NOW - since * 86_400);
                p.role = role.to_owned();
            }
        }
        if let Some(p) = a.ports.get_mut(&1) {
            p.role_set = true;
            p.role = "server".to_owned();
        }
        assert_eq!(short_roles(&a), [(2, "unused"), (4, "unused")]);
    }
}
