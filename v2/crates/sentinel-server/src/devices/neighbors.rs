//! What is on the other end of each port: what a device hears over LLDP and
//! CDP, and which of our hosts, and which port of it, that is. All of it is
//! text from other devices, so nothing is taken for granted.
//! Developer notes: `v2/docs/dev/devices.md`.

use std::collections::{BTreeMap, BTreeSet};
use std::net::IpAddr;
use std::sync::LazyLock;

use regex::Regex;
use sentinel_snmp::{Device, Oid, SnmpError, Value};
use sentinel_store::StoreError;
use sentinel_store::interfaces::{self, Interface, Kind};
use sentinel_store::neighbors::{self as heard, Candidates, Heard};
use sqlx::PgConnection;

/// `lldpRemEntry`, by time, local port and a number.
const LLDP: [u32; 10] = [1, 0, 8802, 1, 1, 2, 1, 4, 1, 1];
/// `lldpRemManAddrEntry`: the same, and then the address itself.
const LLDP_ADDRESS: [u32; 10] = [1, 0, 8802, 1, 1, 2, 1, 4, 2, 1];
/// `lldpLocPortEntry`, by local port.
const LLDP_PORT: [u32; 10] = [1, 0, 8802, 1, 1, 2, 1, 3, 7, 1];
/// `lldpLocChassisIdSubtype` and `lldpLocChassisId`.
const LLDP_ITSELF: [[u32; 10]; 2] = [
    [1, 0, 8802, 1, 1, 2, 1, 3, 1, 0],
    [1, 0, 8802, 1, 1, 2, 1, 3, 2, 0],
];
/// `cdpCacheEntry`, by the number of the port and another.
const CDP: [u32; 13] = [1, 3, 6, 1, 4, 1, 9, 9, 23, 1, 2, 1, 1];
/// `dot1dBasePortIfIndex`.
const BRIDGE_PORT: [u32; 11] = [1, 3, 6, 1, 2, 1, 17, 1, 4, 1, 2];
/// More than any switch has ports; what is beyond is left out.
const MAX: usize = 2000;

/// What makes a device a server: the descriptions of its operating system.
/// Switches and access points run Linux too, but do not say "x86_64".
static SERVER: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(SERVERS).ok());
/// Words of servers and of NAS devices, which run the same systems.
const SERVERS: &str = r"(?i)x86_64|vmware esx|\b(?:windows|nutanix|proxmox|ubuntu|debian|centos|red hat|rocky linux|almalinux|synology|diskstation|qnap|truenas|terastation|linkstation|unraid)\b";
/// UniFi consoles say they are Debian, whatever they are for: gateways too.
const UNIFI_OS: &str = "-ui-";
/// Access points that say they are only a bridge, as all do over CDP.
static AP: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r"(?i)\bAIR-(?:L?AP|CAP|SAP)|\bC91\d\d(?:AX|I)|\baccess point\b|^UAP|^U[67][-\s]").ok()
});
static PHONE: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"(?i)^SEP[0-9A-F]{12}$").ok());
static MAC: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(
        r"(?i)^(?:[0-9a-f]{2}([:-])(?:[0-9a-f]{2}[:-]){4}[0-9a-f]{2}|(?:[0-9a-f]{4}\.){2}[0-9a-f]{4})$",
    )
    .ok()
});
static PORT_N: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"(?i)^port\s*(\d+)$").ok());
/// Names that many devices have before someone gives them one.
const NAMELESS: [&str; 6] = ["ubnt", "switch", "router", "localhost", "openwrt", "ubuntu"];

fn is(r: &LazyLock<Option<Regex>>, text: &str) -> bool {
    r.as_ref().is_some_and(|r| r.is_match(text))
}

fn cut(text: &str) -> String {
    text.trim().chars().take(255).collect()
}

fn colons(b: &[u8]) -> String {
    let hex: Vec<String> = b.iter().map(|x| format!("{x:02x}")).collect();
    hex.join(":")
}

/// `aa:bb:cc:dd:ee:ff` from any way to write it.
fn mac(text: &str) -> Option<String> {
    if !is(&MAC, text.trim()) {
        return None;
    }
    let digits: Vec<char> = text.chars().filter(char::is_ascii_hexdigit).collect();
    let pairs: Vec<String> = digits
        .chunks(2)
        .map(|p| p.iter().collect::<String>().to_lowercase())
        .collect();
    Some(pairs.join(":"))
}

fn ip(b: &[u8]) -> Option<IpAddr> {
    if let Ok(v4) = <[u8; 4]>::try_from(b) {
        return Some(IpAddr::from(v4));
    }
    <[u8; 16]>::try_from(b).ok().map(IpAddr::from)
}

/// Text when it is text, and otherwise a MAC address or plain numbers.
fn words(v: &Value) -> String {
    let Some(b) = v.bytes() else {
        return String::new();
    };
    let b = b.strip_suffix(b"\0").unwrap_or(b);
    match std::str::from_utf8(b) {
        Ok(s) if !s.chars().any(char::is_control) => {
            let s = cut(s);
            mac(&s).unwrap_or(s)
        }
        // More than one line is still text.
        Ok(_) if b.len() != 6 => cut(&v.text().unwrap_or_default()),
        _ if b.len() == 6 => colons(b),
        _ => b.iter().take(100).map(|x| format!("{x:02x}")).collect(),
    }
}

/// An id of a kind that LLDP names: a MAC address, an address, or text.
fn id(v: Option<&Value>, kind: Option<i64>, mac_kind: i64, address_kind: i64) -> String {
    let Some(v) = v else { return String::new() };
    match (kind, v.bytes()) {
        (Some(k), Some(b)) if k == mac_kind && b.len() == 6 => colons(b),
        // The first byte is the family.
        (Some(k), Some([1 | 2, rest @ ..])) if k == address_kind => {
            ip(rest).map_or_else(|| words(v), |a| a.to_string())
        }
        _ => words(v),
    }
}

/// What a neighbor is, from LLDP's list of what it does and its own words.
fn kind(does: u8, name: &str, description: &str) -> &'static str {
    let (bridge, wifi, router, phone) = (0x20, 0x10, 0x08, 0x04);
    let has = |bit: u8| does & bit != 0;
    if has(phone) || is(&PHONE, name) {
        "phone"
    } else if is(&SERVER, description) && !description.contains(UNIFI_OS) {
        "server"
    } else if has(wifi) && has(router) {
        // A gateway with Wi-Fi.
        "router"
    } else if has(wifi) || is(&AP, description) {
        "access_point"
    } else if has(bridge) {
        "switch"
    } else if has(router) {
        "router"
    } else {
        "other"
    }
}

/// What a neighbor is that is one of our hosts, by that host's Role and
/// type. For those that say too little of themselves: not every device tells
/// what it does, and not every one that hears it passes that on.
pub fn known_as(said: &str, role: Option<&str>, host_kind: &str) -> Option<&'static str> {
    if !unclear(said) {
        return None;
    }
    match role {
        Some("core" | "distribution" | "access") => Some("switch"),
        Some("router" | "firewall") => Some("router"),
        Some("wireless_ap") => Some("access_point"),
        Some("server" | "hypervisor" | "storage") => Some("server"),
        Some("phone") => Some("phone"),
        None if said == "other" && host_kind == "network" => Some("switch"),
        _ => None,
    }
}

/// What it said of itself could be wrong or is nothing.
pub fn unclear(said: &str) -> bool {
    matches!(said, "other" | "server")
}

/// CDP's list of what a device does, as LLDP says it.
fn cdp_does(v: Option<&Value>) -> u8 {
    let bytes = v.and_then(Value::bytes).unwrap_or_default();
    let bits = bytes.iter().fold(0_u32, |n, b| (n << 8) | u32::from(*b));
    let all = [
        (0x01, 0x08),
        (0x02, 0x20),
        (0x04, 0x20),
        (0x08, 0x20),
        (0x80, 0x04),
    ];
    all.iter()
        .filter(|(cdp, _)| bits & cdp != 0)
        .fold(0, |n, (_, lldp)| n | lldp)
}

/// What a device says of itself and of those around it.
#[derive(Debug, Default)]
pub struct Said {
    /// Its LLDP chassis id.
    pub chassis: Option<String>,
    /// Its neighbors, not matched with our hosts yet.
    pub heard: Vec<Heard>,
    /// Everything was read.
    pub complete: bool,
}

/// Finds the port that LLDP means: by the name it gives it, as a bridge
/// numbers it, or by its number.
fn local(
    n: u32,
    own: &BTreeMap<Vec<u32>, BTreeMap<u32, Value>>,
    bridge: &BTreeMap<u32, u32>,
    ports: &BTreeMap<u32, Interface>,
) -> Option<i64> {
    if let Some(row) = own.get(&vec![n]) {
        for said in [3, 4].iter().filter_map(|c| row.get(c)).map(words) {
            let mut named = ports
                .values()
                .filter(|p| !said.is_empty() && (p.seen.name == said || p.seen.long_name == said));
            if let (Some(p), None) = (named.next(), named.next()) {
                return Some(p.id);
            }
        }
    }
    let by_bridge = bridge.get(&n).and_then(|n| ports.get(n));
    by_bridge.or_else(|| ports.get(&n)).map(|p| p.id)
}

/// Asks a device for its neighbors. `ports` are its own, by number.
pub async fn read(device: &mut Device, ports: &BTreeMap<u32, Interface>) -> Result<Said, SnmpError> {
    let mut out = Said {
        complete: true,
        ..Said::default()
    };
    lldp(device, ports, &mut out).await?;
    cdp(device, ports, &mut out).await?;
    out.heard.truncate(MAX);
    Ok(out)
}

/// What a device calls itself over LLDP.
pub(crate) async fn chassis(device: &mut Device) -> Result<Option<String>, SnmpError> {
    let itself = LLDP_ITSELF.map(|o| Oid::from_slice(&o));
    let said = device.get(&itself).await?;
    let kind = said.get(&itself[0]).and_then(Value::int);
    Ok(Some(id(said.get(&itself[1]), kind, 4, 5)).filter(|c| !c.is_empty()))
}

async fn lldp(
    device: &mut Device,
    ports: &BTreeMap<u32, Interface>,
    out: &mut Said,
) -> Result<(), SnmpError> {
    out.chassis = chassis(device).await?;

    let entry = Oid::from_slice(&LLDP);
    // Most of those without neighbors are done after one question.
    let mut all = device.table(&entry, &[5]).await?;
    out.complete &= all.complete;
    if all.rows.is_empty() {
        return Ok(());
    }
    let more = device.table(&entry, &[4, 6, 7, 8, 9, 10, 12]).await?;
    out.complete &= more.complete;
    for (index, row) in more.rows {
        all.rows.entry(index).or_default().extend(row);
    }
    let own = device.table(&Oid::from_slice(&LLDP_PORT), &[3, 4]).await?;
    let mut bridge = BTreeMap::new();
    let below = Oid::from_slice(&BRIDGE_PORT);
    for (oid, v) in device.walk(&below).await?.values {
        let index = oid.strip_prefix(&below);
        if let (Some([n]), Some(to)) = (index.as_ref().map(Oid::arcs), v.int()) {
            bridge.extend(u32::try_from(to).ok().map(|to| (*n, to)));
        }
    }
    // The address is in the index: after the row, its family and length.
    let mut addresses: BTreeMap<Vec<u32>, IpAddr> = BTreeMap::new();
    let said = device.table(&Oid::from_slice(&LLDP_ADDRESS), &[3]).await?;
    for index in said.rows.keys() {
        let Some((row, [1 | 2, _, address @ ..])) = index.split_at_checked(3) else {
            continue;
        };
        let bytes: Vec<u8> = address.iter().filter_map(|a| u8::try_from(*a).ok()).collect();
        if let Some(a) = ip(&bytes).filter(|a| !a.is_unspecified()) {
            let known = addresses.entry(row.to_vec()).or_insert(a);
            if known.is_ipv6() && a.is_ipv4() {
                *known = a;
            }
        }
    }
    let mut seen = BTreeSet::new();
    for (index, row) in &all.rows {
        let [_, port, _] = index[..] else { continue };
        let int = |c: u32| row.get(&c).and_then(Value::int);
        let text = |c: u32| row.get(&c).map(words).unwrap_or_default();
        let key = id(row.get(&5), int(4), 4, 5);
        if key.is_empty() {
            continue;
        }
        let interface_id = local(port, &own.rows, &bridge, ports);
        // Two rows of the same one: it restarted, or has two ports there.
        if !seen.insert((interface_id, key.clone())) {
            continue;
        }
        let does = row
            .get(&12)
            .and_then(Value::bytes)
            .and_then(|b| b.first().copied());
        let (name, description) = (text(9), text(10));
        out.heard.push(Heard {
            interface_id,
            protocol: "lldp".to_owned(),
            kind: kind(does.unwrap_or_default(), &name, &description).to_owned(),
            key,
            name,
            port: id(row.get(&7), int(6), 3, 4),
            port_label: text(8),
            description,
            address: addresses.get(index).map(ToString::to_string),
            peer_id: None,
            peer_port_id: None,
        });
    }
    Ok(())
}

async fn cdp(device: &mut Device, ports: &BTreeMap<u32, Interface>, out: &mut Said) -> Result<(), SnmpError> {
    let entry = Oid::from_slice(&CDP);
    let mut all = device.table(&entry, &[6]).await?;
    out.complete &= all.complete;
    if all.rows.is_empty() {
        return Ok(());
    }
    let more = device.table(&entry, &[3, 4, 7, 8, 9]).await?;
    out.complete &= more.complete;
    for (index, row) in more.rows {
        all.rows.entry(index).or_default().extend(row);
    }
    let mut seen = BTreeSet::new();
    for (index, row) in &all.rows {
        let [port, _] = index[..] else { continue };
        let text = |c: u32| row.get(&c).map(words).unwrap_or_default();
        let device_id = text(6);
        if device_id.is_empty() {
            continue;
        }
        let address = row
            .get(&4)
            .filter(|_| row.get(&3).and_then(Value::int) == Some(1))
            .and_then(Value::bytes)
            .and_then(ip)
            .filter(|a| !a.is_unspecified())
            .map(|a| a.to_string());
        let interface_id = ports.get(&port).map(|p| p.id);
        let mut key = device_id.clone();
        if !seen.insert((interface_id, key.clone())) {
            // Devices without a name all have the same one.
            let Some(a) = &address else { continue };
            key = format!("{device_id}@{a}");
            if !seen.insert((interface_id, key.clone())) {
                continue;
            }
        }
        // Nexus switches add their serial number: "core-sw-01(ABC123)".
        let name = device_id.split('(').next().unwrap_or_default().trim().to_owned();
        let platform = text(8);
        out.heard.push(Heard {
            interface_id,
            protocol: "cdp".to_owned(),
            kind: kind(cdp_does(row.get(&9)), &name, &platform).to_owned(),
            key,
            name,
            port: text(7),
            port_label: String::new(),
            description: platform,
            address,
            peer_id: None,
            peer_port_id: None,
        });
    }
    Ok(())
}

/// A name without its domain, in small letters.
pub fn short(name: &str) -> String {
    let name = name.trim().to_lowercase();
    if name.parse::<IpAddr>().is_ok() {
        return name;
    }
    name.split('.').next().unwrap_or_default().to_owned()
}

/// What to look our hosts up by: chassis ids, MAC addresses, addresses and
/// short names.
pub fn clues(heard: &[Heard]) -> [Vec<String>; 4] {
    let lldp = || heard.iter().filter(|h| h.protocol == "lldp");
    let list = |s: BTreeSet<String>| s.into_iter().collect::<Vec<_>>();
    [
        list(lldp().map(|h| h.key.clone()).collect()),
        list(
            lldp()
                .flat_map(|h| [mac(&h.key), mac(&h.port)])
                .flatten()
                .collect(),
        ),
        list(heard.iter().filter_map(|h| h.address.clone()).collect()),
        list(
            heard
                .iter()
                .map(|h| short(&h.name))
                .filter(|n| !n.is_empty() && !NAMELESS.contains(&n.as_str()))
                .collect(),
        ),
    ]
}

/// It names a port, a name or an address of its own, and none of them is this
/// host's: another device that only has the same MAC address somewhere. Access
/// points of one model can share that of a radio and call it their chassis.
fn another(h: &Heard, id: i64, all: &Candidates) -> bool {
    let its = |ids: Option<&Vec<i64>>| ids.is_some_and(|ids| ids.contains(&id));
    let Some(port) = mac(&h.port).filter(|m| *m != h.key) else {
        return false;
    };
    let name = short(&h.name);
    let named = !name.is_empty() && !NAMELESS.contains(&name.as_str());
    (named || h.address.is_some())
        && !its(all.macs.get(&port))
        && !all.names.iter().any(|(i, n)| *i == id && short(n) == name)
        && !its(h.address.as_ref().and_then(|a| all.addresses.get(a)))
}

/// Which of our hosts a neighbor is: only when one alone fits.
pub fn host_of(h: &Heard, all: &Candidates) -> Option<i64> {
    let one = |ids: Option<&Vec<i64>>| match ids.map(Vec::as_slice) {
        Some([id]) => Some(*id),
        _ => None,
    };
    let lldp = h.protocol == "lldp";
    let same = |id: &i64| !another(h, *id, all);
    if lldp && let Some(id) = one(all.chassis.get(&h.key)).filter(same) {
        return Some(id);
    }
    // A host that says it is another chassis is not this one.
    let fits = |id: &i64| !lldp || all.known.get(id).is_none_or(|c| *c == h.key);
    // Its port first: that address is on a cable, so no other device has it.
    let port = mac(&h.port).filter(|_| lldp);
    if let Some(id) = one(port.and_then(|m| all.macs.get(&m))).filter(fits) {
        return Some(id);
    }
    if lldp && let Some(id) = one(all.macs.get(&h.key)).filter(fits).filter(same) {
        return Some(id);
    }
    let (name, bare) = (h.name.trim().to_lowercase(), short(&h.name));
    if !bare.is_empty() && !NAMELESS.contains(&bare.as_str()) {
        let named = |same: &dyn Fn(&str) -> bool| {
            let ids: BTreeSet<i64> = all
                .names
                .iter()
                .filter(|(id, n)| same(n) && fits(id))
                .map(|(id, _)| *id)
                .collect();
            one(Some(&ids.into_iter().collect()))
        };
        if let Some(id) = named(&|n| n == name).or_else(|| named(&|n| short(n) == bare)) {
            return Some(id);
        }
    }
    if let Some(id) = one(h.address.as_ref().and_then(|a| all.addresses.get(a))).filter(fits) {
        return Some(id);
    }
    // Many say no more than their MAC address, and one that cannot be read
    // has no ports to know it by. Routers have its address.
    one(all.held.get(&h.key)).filter(|id| lldp && fits(id) && same(id))
}

/// Looks at neighbors that no host fitted, now that this host is new or says
/// something else of itself. Otherwise the next look at the devices that
/// heard them would, minutes later.
pub async fn recognize(conn: &mut PgConnection, host: i64) -> Result<(), StoreError> {
    let unknown = heard::maybe(&mut *conn, host).await?;
    if unknown.is_empty() {
        return Ok(());
    }
    let ports = interfaces::list(&mut *conn, host).await?;
    for n in unknown {
        let [chassis, macs, addresses, names] = clues(std::slice::from_ref(&n.heard));
        let ours = heard::candidates(
            &mut *conn,
            n.host_id,
            &chassis,
            &macs,
            &addresses,
            &names,
            crate::triggers::now(),
        )
        .await?;
        if host_of(&n.heard, &ours) == Some(host) {
            heard::set_peer(&mut *conn, n.id, host, port_of(&n.heard, &ports)).await?;
        }
    }
    Ok(())
}

/// Which port of a host a neighbor means: by its name, by its number as
/// printed on it ("Port 5"), or by its MAC address.
pub fn port_of(h: &Heard, theirs: &[Interface]) -> Option<i64> {
    let there = || theirs.iter().filter(|p| !p.gone);
    let one = |fits: &dyn Fn(&Interface) -> bool| {
        // One with a connector first, so that "eth1" is never a bridge.
        for physical in [true, false] {
            let mut found = there().filter(|p| (p.seen.kind == Kind::Physical) == physical && fits(p));
            if let Some(p) = found.next() {
                return found.next().is_none().then_some(p.id);
            }
        }
        None
    };
    let said: Vec<&str> = [h.port.trim(), h.port_label.trim()]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect();
    for s in &said {
        let same = |v: &str| v.eq_ignore_ascii_case(s);
        let found = one(&|p| same(&p.seen.name) || same(&p.seen.long_name))
            .or_else(|| one(&|p| same(p.seen.description.trim())));
        if found.is_some() {
            return found;
        }
    }
    for s in &said {
        let number = PORT_N.as_ref().and_then(|r| r.captures(s));
        if let Some(n) = number.and_then(|c| c.get(1)?.as_str().parse::<u32>().ok()) {
            // Not "eth4": Linux counts from 0.
            let last = |name: &str| {
                let digits = name.rsplit(|c: char| !c.is_ascii_digit()).next();
                digits.and_then(|d| d.parse::<u32>().ok())
            };
            return one(&|p| {
                p.seen.kind == Kind::Physical
                    && !p.seen.name.starts_with("eth")
                    && last(&p.seen.name) == Some(n)
            });
        }
    }
    let m = mac(&h.port)?;
    one(&|p| p.seen.kind == Kind::Physical && p.seen.mac.as_deref() == Some(m.as_str()))
}

#[cfg(test)]
mod tests {
    use sentinel_store::interfaces::Seen;

    use super::*;

    fn bytes(b: &[u8]) -> Value {
        Value::Bytes(b.to_vec())
    }

    #[test]
    fn ids_are_said_in_many_ways() {
        let m = [0x84, 0x78, 0x48, 0xfe, 0xd0, 0xe8];
        let text = "84:78:48:fe:d0:e8";
        assert_eq!(id(Some(&bytes(&m)), Some(4), 4, 5), text);
        // UniFi says it is something else, or writes it out.
        assert_eq!(id(Some(&bytes(&m)), Some(7), 4, 5), text);
        assert_eq!(id(Some(&bytes(b"84:78:48:FE:D0:E8")), Some(4), 4, 5), text);
        assert_eq!(id(Some(&bytes(b"8478.48fe.d0e8")), None, 4, 5), text);
        assert_eq!(id(Some(&bytes(&[1, 10, 20, 0, 1])), Some(5), 4, 5), "10.20.0.1");
        assert_eq!(id(Some(&bytes(b"Gi1/0/1")), Some(5), 3, 4), "Gi1/0/1");
        assert_eq!(words(&bytes(&[0x84, 0xff, 0x01])), "84ff01");
        assert_eq!(words(&bytes(b"Port 5\0")), "Port 5");
        assert_eq!(words(&bytes(b"two\r\nlines")), "two  lines");
        // Six letters are a name.
        assert_eq!(words(&bytes(b"core01")), "core01");
        assert_eq!(id(None, None, 4, 5), "");
    }

    #[test]
    fn what_a_neighbor_is() {
        for (does, name, description, want) in [
            (0x28, "core-sw-01", "Cisco IOS Software", "switch"),
            (0x20, "sw", "EdgeSwitch 48-Port, Linux 3.6.5", "switch"),
            (0x30, "ap-hq-12", "U6-Pro, 6.6.77", "access_point"),
            (0x38, "gw", "UniFi Dream Machine", "router"),
            (0x08, "fw", "FortiGate-40F", "router"),
            (0x24, "desk phone", "", "phone"),
            (0x20, "SEP001122334455", "Cisco IP Phone 8845", "phone"),
            (
                0x28,
                "pve-01",
                "Debian GNU/Linux 12 Linux 6.8.12-4-pve x86_64",
                "server",
            ),
            (0x20, "ap", "cisco AIR-AP2802I-B-K9", "access_point"),
            // A switch that does not pass on what its neighbors do.
            (
                0,
                "nas-hq",
                "Ubuntu 14.04.3 LTS Linux 3.10.20 SMP armv7l",
                "server",
            ),
            (
                0,
                "gw",
                "Debian GNU/Linux 13 (trixie) Linux 4.19.152-ui-alpine aarch64",
                "other",
            ),
            (0x01, "nas", "", "other"),
        ] {
            assert_eq!(kind(does, name, description), want, "{name}");
        }
        assert_eq!(cdp_does(Some(&bytes(&[0, 0, 0, 0x29]))), 0x28);
        assert_eq!(cdp_does(Some(&bytes(&[0, 0, 4, 0x90]))), 0x04);
    }

    #[test]
    fn what_we_know_of_a_host_fills_in_for_its_words() {
        for (said, role, host_kind, want) in [
            ("other", Some("firewall"), "network", Some("router")),
            ("server", Some("router"), "device", Some("router")),
            ("other", Some("core"), "network", Some("switch")),
            ("other", None, "network", Some("switch")),
            ("other", Some("storage"), "network", Some("server")),
            ("server", None, "network", None),
            ("other", None, "device", None),
            ("other", Some("camera"), "network", None),
            ("switch", Some("server"), "device", None),
        ] {
            assert_eq!(
                known_as(said, role, host_kind),
                want,
                "{said} {role:?} {host_kind}"
            );
        }
    }

    fn heard(key: &str, name: &str, address: Option<&str>) -> Heard {
        Heard {
            protocol: "lldp".to_owned(),
            key: key.to_owned(),
            name: name.to_owned(),
            address: address.map(ToOwned::to_owned),
            ..Heard::default()
        }
    }

    #[test]
    fn a_neighbor_is_one_of_ours_only_when_sure() {
        let (a, b) = ("02:00:00:00:00:01", "02:00:00:00:00:02");
        let all = Candidates {
            chassis: BTreeMap::from([(a.to_owned(), vec![1])]),
            macs: BTreeMap::from([
                (b.to_owned(), vec![2]),
                ("02:00:00:00:00:03".to_owned(), vec![2, 3]),
            ]),
            held: BTreeMap::from([
                ("02:00:00:00:00:04".to_owned(), vec![9]),
                ("02:00:00:00:00:05".to_owned(), vec![9, 10]),
                ("02:00:00:00:00:06".to_owned(), vec![1]),
            ]),
            addresses: BTreeMap::from([("10.20.0.4".to_owned(), vec![4])]),
            names: vec![
                (5, "core-sw-01.example.org".to_owned()),
                (6, "annex-sw".to_owned()),
                (7, "annex-sw.example.org".to_owned()),
                (8, "ubnt".to_owned()),
                (1, "other".to_owned()),
            ],
            known: BTreeMap::from([(1, a.to_owned())]),
        };
        let of = |key: &str, name: &str, address| host_of(&heard(key, name, address), &all);
        assert_eq!(of(a, "whatever", None), Some(1));
        assert_eq!(of(b, "", None), Some(2));
        assert_eq!(of("02:00:00:00:00:03", "", None), None, "two have it");
        assert_eq!(of("x", "CORE-SW-01", None), Some(5));
        assert_eq!(of("x", "annex-sw", None), Some(6), "the whole name first");
        assert_eq!(of("x", "annex-sw.example.com", None), None, "either of two");
        assert_eq!(of("x", "UBNT", None), None, "everyone's name");
        assert_eq!(of("x", "UBNT", Some("10.20.0.4")), Some(4));
        assert_eq!(of("x", "other", None), None, "that one is another chassis");
        assert_eq!(of("02:00:00:00:00:04", "", None), Some(9), "a router has it");
        assert_eq!(
            of("02:00:00:00:00:04", "core-sw-01", None),
            Some(5),
            "the name first"
        );
        assert_eq!(of("02:00:00:00:00:05", "", None), None, "two with one address");
        assert_eq!(of("02:00:00:00:00:06", "", None), None, "it is another chassis");

        // One with a port, a name and an address of its own is not the host
        // that has the MAC address of its chassis.
        let with = |key: &str, port: &str, name: &str, address| {
            let h = Heard {
                port: port.to_owned(),
                ..heard(key, name, address)
            };
            host_of(&h, &all)
        };
        let own = "02:00:00:00:00:0a";
        let there = Some("10.30.0.9");
        assert_eq!(with(a, own, "annex-ap", there), None, "nothing else fits");
        assert_eq!(with(b, own, "annex-ap", there), None);
        assert_eq!(with("02:00:00:00:00:04", own, "annex-ap", there), None);
        assert_eq!(with(a, own, "OTHER.example.org", there), Some(1), "its name");
        assert_eq!(with(a, own, "", None), Some(1), "nothing speaks against it");
        assert_eq!(with(a, "eth0", "annex-ap", there), Some(1));
        assert_eq!(with(a, a, "annex-ap", there), Some(1), "one port is all it has");
        assert_eq!(with("x", b, "annex-ap", there), Some(2), "that port is on 2");

        let mut cdp = heard("other", "other", None);
        cdp.protocol = "cdp".to_owned();
        assert_eq!(host_of(&cdp, &all), Some(1));
        let [chassis, macs, addresses, names] = clues(&[heard(a, "UBNT", None), heard("x", "SW.a.b", None)]);
        assert_eq!((chassis.len(), macs.len(), addresses.len()), (2, 1, 0));
        assert_eq!(names, ["sw"]);
    }

    fn port(id: i64, name: &str, long: &str, kind: Kind, mac: &str) -> Interface {
        Interface {
            id,
            seen: Seen {
                name: name.to_owned(),
                long_name: long.to_owned(),
                description: format!("to {id}"),
                mac: Some(mac.to_owned()),
                if_index: id,
                kind,
                ..Seen::default()
            },
            ..Interface::default()
        }
    }

    #[test]
    fn a_port_goes_by_several_names() {
        let (one, two) = ("02:00:00:00:00:01", "02:00:00:00:00:02");
        let theirs = [
            port(1, "Gi1/0/1", "GigabitEthernet1/0/1", Kind::Physical, one),
            port(2, "0/5", "Slot: 0 Port: 5", Kind::Physical, two),
            port(3, "eth5", "eth5", Kind::Physical, two),
            port(4, "br5", "0/5", Kind::Virtual, two),
        ];
        let of = |port: &str, label: &str| {
            let h = Heard {
                port: port.to_owned(),
                port_label: label.to_owned(),
                ..Heard::default()
            };
            port_of(&h, &theirs)
        };
        assert_eq!(of("GigabitEthernet1/0/1", ""), Some(1));
        assert_eq!(of("gi1/0/1", ""), Some(1));
        assert_eq!(of("0/5", ""), Some(2), "a port before a bridge");
        assert_eq!(of("7", "Port 5"), Some(2));
        assert_eq!(of("7", "to 3"), Some(3));
        assert_eq!(of(one, ""), Some(1));
        assert_eq!(of(two, ""), None, "two have it");
        assert_eq!(of("Port 9", ""), None);
    }
}
