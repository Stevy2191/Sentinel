//! Takes everything private out of a recording, and finds what is left.
//!
//! The rule is **nothing stays unless it is on a list**: subtrees that say who
//! may sign in or which addresses and stations are on the network are dropped,
//! and of the text only what names hardware and software stays
//! ([`KEEP_TEXT`]). Which station is on which port is what later tests need, so
//! the MAC and ARP tables stay with made-up addresses ([`TABLES`]). The same thing gets the same made-up name everywhere, so a
//! neighbor still points at the same port. [`findings`] then reads the result
//! with fresh eyes; a test runs it over every recording in the repo.

use std::collections::HashMap;
use std::sync::OnceLock;

use async_snmp::{Oid, Value};
use bytes::Bytes;
use regex::Regex;

use crate::device::{Cell, Tree};

/// Never recorded: sign-ins, addresses in the index, who is on the network,
/// running programs.
const DROP: &[&str] = &[
    "1.3.6.1.6.3",            // SNMP's own users, communities and targets
    "1.3.6.1.2.1.3",          // old ARP table
    "1.3.6.1.2.1.4",          // addresses, routes, ARP
    "1.3.6.1.2.1.6",          // TCP connections
    "1.3.6.1.2.1.7",          // UDP listeners
    "1.3.6.1.2.1.14",         // OSPF
    "1.3.6.1.2.1.15",         // BGP
    "1.3.6.1.2.1.16",         // RMON logs and owners
    "1.3.6.1.2.1.17.4",       // MAC table
    "1.3.6.1.2.1.17.7.1.2",   // MAC table by VLAN
    "1.3.6.1.2.1.25.4",       // running programs
    "1.3.6.1.2.1.25.5",       // and their use
    "1.3.6.1.2.1.25.6",       // installed software
    "1.0.8802.1.1.2.1.3.8",   // LLDP: own management addresses
    "1.0.8802.1.1.2.1.4.2",   // LLDP: neighbors' management addresses
    "1.3.6.1.4.1.9.9.23.1.3", // CDP: own device id
    "1.3.6.1.4.1.9.9.42",     // SLA probes with their targets
    "1.3.6.1.4.1.9.9.43",     // who changed the configuration
    "1.3.6.1.4.1.9.9.96",     // configuration copies with server and password
    "1.3.6.1.4.1.9.2.1",      // host name, domain, boot server
];

/// Tables that stay although they are in [`DROP`], as their rows get made-up
/// addresses: how long the index is before the address, and whether that is a
/// MAC address (6 numbers) or an IPv4 address (4).
const TABLES: &[(&str, &[u32], usize, Station)] = &[
    ("1.3.6.1.2.1.17.4.3.1", &[1, 2, 3], 0, Station::Mac),
    ("1.3.6.1.2.1.17.7.1.2.2.1", &[2, 3], 1, Station::Mac),
    ("1.3.6.1.2.1.4.22.1", &[1, 2, 3, 4], 1, Station::Ip),
    ("1.3.6.1.2.1.4.35.1", &[4, 6, 7], 3, Station::Ip),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Station {
    Mac,
    Ip,
}

/// The arcs of an address in the index of one of [`TABLES`], and where they
/// begin. `None` for what is not there, IPv6 addresses among it.
fn station(oid: &Oid) -> Option<(usize, Station, Vec<u8>)> {
    TABLES.iter().find_map(|(entry, columns, before, what)| {
        let entry = Oid::parse(entry).ok()?;
        let index = oid.strip_prefix(&entry)?;
        let (column, index) = index.arcs().split_first()?;
        let long = if *what == Station::Mac { 6 } else { 4 };
        if !columns.contains(column) || index.len() != before + long {
            return None;
        }
        let address: Option<Vec<u8>> = index[*before..].iter().map(|a| u8::try_from(*a).ok()).collect();
        Some((oid.arcs().len() - long, *what, address?))
    })
}

/// Text columns that stay (cleaned): what hardware and software is called.
const KEEP_TEXT: &[&str] = &[
    "1.3.6.1.2.1.1.1",               // sysDescr
    "1.3.6.1.2.1.2.2.1.2",           // ifDescr
    "1.3.6.1.2.1.31.1.1.1.1",        // ifName
    "1.3.6.1.2.1.47.1.1.1.1.2",      // entPhysicalDescr
    "1.3.6.1.2.1.47.1.1.1.1.7",      // entPhysicalName
    "1.3.6.1.2.1.47.1.1.1.1.8",      // hardware, firmware and software revision
    "1.3.6.1.2.1.47.1.1.1.1.9",      //
    "1.3.6.1.2.1.47.1.1.1.1.10",     //
    "1.3.6.1.2.1.47.1.1.1.1.12",     // manufacturer
    "1.3.6.1.2.1.47.1.1.1.1.13",     // model
    "1.3.6.1.2.1.25.2.3.1.3",        // hrStorageDescr
    "1.3.6.1.2.1.25.3.2.1.3",        // hrDeviceDescr
    "1.3.6.1.2.1.33.1.1.1",          // UPS manufacturer, model, versions
    "1.3.6.1.2.1.33.1.1.2",          //
    "1.3.6.1.2.1.33.1.1.3",          //
    "1.3.6.1.2.1.33.1.1.4",          //
    "1.3.6.1.2.1.43.11.1.1.6",       // printer supplies
    "1.0.8802.1.1.2.1.3.7.1.3",      // LLDP: own port ids
    "1.0.8802.1.1.2.1.4.1.1.7",      // LLDP: the neighbor's port id
    "1.3.6.1.4.1.9.9.23.1.2.1.1.7",  // CDP: the neighbor's port
    "1.3.6.1.4.1.9.9.23.1.2.1.1.8",  // CDP: its platform
    "1.3.6.1.4.1.9.9.109.1.1.1.1",   // Cisco CPU
    "1.3.6.1.4.1.9.9.221.1.1.1.1.3", // Cisco memory pools
    "1.3.6.1.4.1.9.9.48.1.1.1.2",    //
    "1.3.6.1.4.1.9.9.13.1",          // Cisco temperature, fans, power
];

/// Columns whose text is a serial number, whatever it looks like.
const SERIAL: &[&str] = &["1.3.6.1.2.1.47.1.1.1.1.11", "1.3.6.1.2.1.43.5.1.1.17"];

fn parsed(list: &[&str]) -> Vec<Oid> {
    list.iter().filter_map(|s| Oid::parse(s).ok()).collect()
}

fn under(oid: &Oid, list: &[Oid]) -> bool {
    list.iter().any(|p| oid.starts_with(p))
}

fn re(cell: &'static OnceLock<Option<Regex>>, pattern: &str) -> Option<&'static Regex> {
    cell.get_or_init(|| Regex::new(pattern).ok()).as_ref()
}

fn ip_re() -> Option<&'static Regex> {
    static R: OnceLock<Option<Regex>> = OnceLock::new();
    re(&R, r"\b(?:\d{1,3}\.){3}\d{1,3}\b")
}

fn mac_re() -> Option<&'static Regex> {
    static R: OnceLock<Option<Regex>> = OnceLock::new();
    re(
        &R,
        r"(?i)\b(?:[0-9a-f]{2}[:-]){5}[0-9a-f]{2}\b|\b[0-9a-f]{4}\.[0-9a-f]{4}\.[0-9a-f]{4}\b",
    )
}

fn mail_re() -> Option<&'static Regex> {
    static R: OnceLock<Option<Regex>> = OnceLock::new();
    re(&R, r"(?i)\b[a-z0-9._%+-]+@[a-z0-9-]+(?:\.[a-z0-9-]+)+\b")
}

fn domain_re() -> Option<&'static Regex> {
    static R: OnceLock<Option<Regex>> = OnceLock::new();
    re(
        &R,
        r"(?i)\b(?:[a-z0-9-]+\.)+(?:com|net|org|gov|edu|us|local|lan|internal|corp|io|co)\b",
    )
}

/// Made-up values, the same for the same original.
#[derive(Debug, Default)]
struct Fakes {
    text: HashMap<String, String>,
    macs: HashMap<[u8; 6], [u8; 6]>,
    ips: HashMap<[u8; 4], [u8; 4]>,
    /// Serials and names found, to take them out of other text too.
    known: Vec<(String, String)>,
}

impl Fakes {
    fn text(&mut self, original: &str, prefix: &str) -> String {
        let n = self.text.len() + 1;
        self.text
            .entry(original.to_owned())
            .or_insert_with(|| format!("{prefix}-{n}"))
            .clone()
    }

    #[allow(clippy::cast_possible_truncation)] // the low octets, on purpose
    fn mac(&mut self, original: [u8; 6]) -> [u8; 6] {
        if original == [0; 6] || original == [0xff; 6] {
            return original;
        }
        let n = self.macs.len() + 1;
        *self
            .macs
            .entry(original)
            .or_insert([2, 0, 0, (n >> 16) as u8, (n >> 8) as u8, n as u8])
    }

    #[allow(clippy::cast_possible_truncation)]
    fn ip(&mut self, original: [u8; 4]) -> [u8; 4] {
        if original == [0; 4] || original[0] == 127 || original[0] == 255 {
            return original;
        }
        let n = self.ips.len() + 1;
        *self
            .ips
            .entry(original)
            .or_insert([10, 20, (n >> 8) as u8, n as u8])
    }

    /// Text that may stay, with what is private in it replaced.
    fn clean(&mut self, text: &str) -> String {
        let mut out = text.to_owned();
        for (from, to) in &self.known {
            out = out.replace(from.as_str(), to);
        }
        if let Some(r) = mac_re() {
            out = r.replace_all(&out, "02:00:00:00:00:01").into_owned();
        }
        if let Some(r) = mail_re() {
            out = r.replace_all(&out, "someone@example.org").into_owned();
        }
        if let Some(r) = ip_re() {
            // A version such as 15.2.7.8 looks the same: better a wrong version.
            out = r
                .replace_all(&out, |c: &regex::Captures<'_>| {
                    c[0].parse::<std::net::Ipv4Addr>().map_or_else(
                        |_| c[0].to_owned(),
                        |a| std::net::Ipv4Addr::from(self.ip(a.octets())).to_string(),
                    )
                })
                .into_owned();
        }
        if let Some(r) = domain_re() {
            out = r.replace_all(&out, "example.org").into_owned();
        }
        out
    }
}

fn mac_of(b: &[u8]) -> Option<[u8; 6]> {
    let raw = <[u8; 6]>::try_from(b).ok()?;
    // Six letters are a word, not a MAC address.
    (!raw.iter().all(|c| c.is_ascii_graphic() || *c == b' ')).then_some(raw)
}

/// Whether text is safe by itself: empty, or a plain number.
fn harmless(s: &str) -> bool {
    s.chars()
        .all(|c| c.is_ascii_digit() || c.is_whitespace() || matches!(c, '.' | '-' | '%'))
        && s.len() <= 6
}

/// The recording without anything private. `keep` lists more text columns
/// that may stay, for a vendor's own tables; look at them first.
pub fn scrub(tree: &Tree, keep: &[Oid]) -> Tree {
    let (drop, mut texts, serials) = (parsed(DROP), parsed(KEEP_TEXT), parsed(SERIAL));
    texts.extend_from_slice(keep);
    let mut fakes = Fakes::default();
    let mut out = Tree::new();
    let fixed =
        |oid: &str, text: &str| -> Option<(Oid, String)> { Some((Oid::parse(oid).ok()?, text.to_owned())) };
    let named: Vec<(Oid, String)> = [
        fixed("1.3.6.1.2.1.1.4.0", "noc@example.org"),
        fixed("1.3.6.1.2.1.1.5.0", "device-01"),
        fixed("1.3.6.1.2.1.1.6.0", "HQ"),
    ]
    .into_iter()
    .flatten()
    .collect();
    // First what may turn up inside other text: names and serials.
    for (oid, cell) in tree {
        let Cell::Fixed(Value::OctetString(b)) = cell else {
            continue;
        };
        let text = String::from_utf8_lossy(b).trim().to_owned();
        if text.len() < 4 {
            continue;
        }
        if under(oid, &serials) {
            let fake = fakes.text(&text, "SERIAL");
            fakes.known.push((text, fake));
        } else if let Some((_, fake)) = named.iter().find(|(o, _)| o == oid) {
            fakes.known.push((text, fake.clone()));
        }
    }
    // The longest first, so a name that is part of another does not break it.
    fakes.known.sort_by_key(|(k, _)| std::cmp::Reverse(k.len()));
    for (oid, cell) in tree {
        let mut oid = oid.clone();
        if let Some((at, what, address)) = station(&oid) {
            let fake = match what {
                Station::Mac => <[u8; 6]>::try_from(address).map(|a| fakes.mac(a).to_vec()),
                Station::Ip => <[u8; 4]>::try_from(address).map(|a| fakes.ip(a).to_vec()),
            };
            let Ok(fake) = fake else { continue };
            let mut arcs = oid.arcs()[..at].to_vec();
            arcs.extend(fake.into_iter().map(u32::from));
            oid = Oid::from_slice(&arcs);
        } else if under(&oid, &drop) {
            continue;
        }
        let in_table = station(&oid).is_some();
        let cell = match cell {
            // Whatever it looks like: here it is a MAC address.
            Cell::Fixed(Value::OctetString(b)) if in_table => {
                let Ok(mac) = <[u8; 6]>::try_from(b.as_ref()) else {
                    continue;
                };
                Cell::Fixed(Value::OctetString(Bytes::copy_from_slice(&fakes.mac(mac))))
            }
            Cell::Fixed(Value::OctetString(b)) => {
                Cell::Fixed(Value::OctetString(octets(&oid, b, &named, &texts, &mut fakes)))
            }
            // Nobody has looked at what is inside.
            Cell::Fixed(Value::Opaque(_)) => continue,
            Cell::Fixed(Value::IpAddress(ip)) => Cell::Fixed(Value::IpAddress(fakes.ip(*ip))),
            other => other.clone(),
        };
        out.insert(oid, cell);
    }
    out
}

fn octets(oid: &Oid, b: &Bytes, named: &[(Oid, String)], texts: &[Oid], fakes: &mut Fakes) -> Bytes {
    if let Some((_, fake)) = named.iter().find(|(o, _)| o == oid) {
        return Bytes::from(fake.clone());
    }
    if b.is_empty() {
        return b.clone();
    }
    if let Some(mac) = mac_of(b) {
        return Bytes::copy_from_slice(&fakes.mac(mac));
    }
    match std::str::from_utf8(b) {
        Ok(s) if s.chars().all(|c| !c.is_control() || c.is_whitespace()) => {
            let s = s.trim_end_matches('\0');
            if harmless(s) {
                b.clone()
            } else if under(oid, texts) {
                Bytes::from(fakes.clean(s))
            } else {
                Bytes::from(fakes.text(s, "text"))
            }
        }
        // Bits and dates are short; longer raw bytes could be anything.
        _ if b.len() <= 4 || b.len() == 8 || b.len() == 11 => b.clone(),
        _ => Bytes::from(vec![0; b.len()]),
    }
}

/// What still looks private in a recording: a line for each.
pub fn findings(tree: &Tree) -> Vec<String> {
    let (drop, mut out) = (parsed(DROP), Vec::new());
    for (oid, cell) in tree {
        // The hand-made devices of v1 have a few made-up stations.
        let fine = station(oid).is_some_and(|(_, _, a)| match (<[u8; 6]>::try_from(&a[..]), &a[..]) {
            (Ok(mac), _) => fine_mac(mac),
            (_, [a, b, c, d]) => fine_ip([*a, *b, *c, *d]),
            _ => false,
        });
        if under(oid, &drop) && !fine && !made_up_station(oid) {
            out.push(format!("{oid}: not to be recorded"));
        }
        let Cell::Fixed(v) = cell else { continue };
        match v {
            Value::IpAddress(ip) if !fine_ip(*ip) => {
                out.push(format!("{oid}: address {}", std::net::Ipv4Addr::from(*ip)));
            }
            Value::OctetString(b) => {
                if let Some(m) = mac_of(b)
                    && !fine_mac(m)
                {
                    out.push(format!("{oid}: MAC address {m:02x?}"));
                }
                let Ok(s) = std::str::from_utf8(b) else { continue };
                let version = oid.starts_with(&Oid::from_slice(&[1, 3, 6, 1, 2, 1, 1, 1]));
                for (what, r) in [
                    ("address", ip_re()),
                    ("MAC address", mac_re()),
                    ("mail address", mail_re()),
                    ("domain", domain_re()),
                ] {
                    for m in r.into_iter().flat_map(|r| r.find_iter(s)) {
                        let ip = m.as_str().parse::<std::net::Ipv4Addr>();
                        let ok = m.as_str().ends_with("example.org")
                            || m.as_str().ends_with("example.test")
                            || m.as_str().starts_with("02:00:00")
                            || what == "address" && (version || ip.is_ok_and(|a| fine_ip(a.octets())));
                        if !ok {
                            out.push(format!("{oid}: {what} {}", m.as_str()));
                        }
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// Only made-up networks: 10.20.0.0/16 and those set aside for documents.
fn fine_ip(ip: [u8; 4]) -> bool {
    matches!(
        ip,
        [0, 0, 0, 0] | [127 | 255, ..] | [10, 20, ..] | [192, 0, 2, _] | [198, 51, 100, _] | [203, 0, 113, _]
    )
}

/// Locally administered `02:00:00`, or one of those v1's generator made up.
fn fine_mac(mac: [u8; 6]) -> bool {
    matches!(
        mac,
        [2, 0, 0, ..]
            | [0, 0, 0, 0, 0, 0]
            | [0xff, 0xff, 0xff, 0xff, 0xff, 0xff]
            | [0x78, 0x8a, 0x20, 0, 0, _]
            | [0, 0xaa, 0xbb, 0, 0, _]
            | [0, 4, 0x56, 0, 0, _]
            | [0, 0x11, 0x22, 0x33, 0x44, _]
            | [0x24, 0x5a, 0x4c, 0x0a, 0x0b, 0x0c]
    )
}

/// Rows of v1's made-up MAC and ARP tables: `00:11:22:33:44:xx`,
/// `02:00:00:00:30:xx` and `10.0.0.10` to `.11`.
fn made_up_station(oid: &Oid) -> bool {
    let a = oid.arcs();
    let tail = |t: &[u32]| a.len() > t.len() && a[a.len() - 1 - t.len()..a.len() - 1] == *t;
    tail(&[0, 17, 34, 51, 68]) || tail(&[2, 0, 0, 0, 48]) || tail(&[4, 10, 0, 0])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::snmprec::parse;

    fn text(tree: &Tree, oid: &str) -> String {
        match tree.get(&Oid::parse(oid).expect("oid")) {
            Some(Cell::Fixed(Value::OctetString(b))) => String::from_utf8_lossy(b).into_owned(),
            other => format!("{other:?}"),
        }
    }

    const REAL: &str =
        "1.3.6.1.2.1.1.1.0|4|Switch OS 7.1 (built on build7.vendor.com) for sw-secret-9 S/N ABC1234567
1.3.6.1.2.1.1.4.0|4|jane.doe@agency.gov
1.3.6.1.2.1.1.5.0|4|sw-secret-9
1.3.6.1.2.1.1.6.0|4|12 Main Street, closet B
1.3.6.1.2.1.2.2.1.2.1|4|GigabitEthernet1/0/1
1.3.6.1.2.1.2.2.1.6.1|4x|a4b1c2d3e4f5
1.3.6.1.2.1.2.2.1.10.1|65|77
1.3.6.1.2.1.4.20.1.1.172.16.5.1|64|172.16.5.1
1.3.6.1.2.1.4.22.1.2.7.172.16.5.9|4x|a4b1c2d3e4f6
1.3.6.1.2.1.4.35.1.4.7.1.4.172.16.5.9|4x|a4b1c2d3e4f6
1.3.6.1.2.1.4.35.1.4.7.2.16.32.1.13.184.0.0.0.0.0.0.0.0.0.0.0.9|4x|a4b1c2d3e4f6
1.3.6.1.2.1.17.4.3.1.1.164.177.194.211.228.246|4x|a4b1c2d3e4f6
1.3.6.1.2.1.17.4.3.1.2.164.177.194.211.228.246|2|5
1.3.6.1.2.1.17.7.1.2.2.1.2.30.164.177.194.211.228.246|2|5
1.3.6.1.2.1.31.1.1.1.18.1|4|Circuit 77/XYZ/001 to courthouse
1.3.6.1.2.1.47.1.1.1.1.11.1|4|ABC1234567
1.3.6.1.4.1.9999.1.0|4|admin contact Jane
1.3.6.1.4.1.9999.2.0|64|172.16.5.1
1.3.6.1.4.1.9999.3.0|4|42
1.3.6.1.4.1.9999.4.0|4x|a4b1c2d3e4f5
1.3.6.1.4.1.9999.5.0|4x|0011223344556677889900aabbccddeeff
1.3.6.1.6.3.18.1.1.1.2.1|4|secretcommunity
1.0.8802.1.1.2.1.4.1.1.9.0.1.1|4|core-secret
";

    #[test]
    fn nothing_private_is_left() {
        let clean = scrub(&parse(REAL).expect("reads").tree, &[]);
        assert_eq!(findings(&clean), Vec::<String>::new());
        let all: String = clean
            .iter()
            .filter_map(|(o, c)| match c {
                Cell::Fixed(v) => crate::snmprec::line(o, v),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n");
        for secret in [
            "jane",
            "Jane",
            "agency",
            "sw-secret",
            "Main Street",
            "Circuit",
            "courthouse",
            "ABC123",
            "172.16",
            "a4b1c2",
            "secretcommunity",
            "core-secret",
            "vendor.com",
            "aabbcc",
            "164.177",
        ] {
            assert!(!all.contains(secret), "{secret} in\n{all}");
        }
        // What tests need is still there, and the same thing has one name.
        assert_eq!(text(&clean, "1.3.6.1.2.1.2.2.1.2.1"), "GigabitEthernet1/0/1");
        assert_eq!(text(&clean, "1.3.6.1.4.1.9999.3.0"), "42");
        assert!(text(&clean, "1.3.6.1.2.1.1.1.0").starts_with("Switch OS 7.1"));
        assert!(text(&clean, "1.3.6.1.2.1.1.1.0").contains("S/N SERIAL-1"));
        assert_eq!(
            clean.get(&Oid::parse("1.3.6.1.2.1.2.2.1.6.1").expect("oid")),
            clean.get(&Oid::parse("1.3.6.1.4.1.9999.4.0").expect("oid")),
        );
        // A station has one made-up address, wherever it is seen.
        let (mac, ip) = ("2.0.0.0.0.2", "10.20.0.1");
        for row in [
            format!("1.3.6.1.2.1.17.4.3.1.2.{mac}"),
            format!("1.3.6.1.2.1.17.7.1.2.2.1.2.30.{mac}"),
            format!("1.3.6.1.2.1.4.22.1.2.7.{ip}"),
            format!("1.3.6.1.2.1.4.35.1.4.7.1.4.{ip}"),
        ] {
            assert!(
                clean.contains_key(&Oid::parse(&row).expect("oid")),
                "{row} in\n{all}"
            );
        }
        assert_eq!(all.matches("|4x|020000000002").count(), 3, "{all}");
        // More text stays only when it is asked for.
        let more = scrub(
            &parse(REAL).expect("reads").tree,
            &[Oid::parse("1.3.6.1.4.1.9999.1").expect("oid")],
        );
        assert_eq!(text(&more, "1.3.6.1.4.1.9999.1.0"), "admin contact Jane");
    }

    #[test]
    fn a_recording_that_was_not_scrubbed_is_found_out() {
        let found = findings(&parse(REAL).expect("reads").tree);
        for what in [
            "mail address",
            "MAC address",
            "address 172.16.5.1",
            "not to be recorded",
            "domain",
        ] {
            assert!(found.iter().any(|f| f.contains(what)), "{what}: {found:?}");
        }
    }

    /// Every recording in the repo, wherever it is.
    #[test]
    fn recordings_in_the_repo_hold_nothing_private() {
        fn files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                let (path, name) = (e.path(), e.file_name());
                if path.is_dir() {
                    if !["target", "node_modules", ".git"].iter().any(|s| name == *s) {
                        files(&path, out);
                    }
                } else if path.extension().is_some_and(|x| x == "snmprec") {
                    out.push(path);
                }
            }
        }
        let mut all = Vec::new();
        files(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.."),
            &mut all,
        );
        assert!(all.len() >= 4, "{all:?}");
        for path in all {
            let text = std::fs::read_to_string(&path).expect("reads");
            let rec = parse(&text).unwrap_or_else(|e| panic!("{}: {e:#}", path.display()));
            assert_eq!(findings(&rec.tree), Vec::<String>::new(), "{}", path.display());
        }
    }
}
