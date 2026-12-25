//! Which station a switch has on which port, and which address a router has
//! for it: the MAC and ARP tables, read every five minutes after the ports.
//! They can be long, so they are read next to the polls and not in them, a few
//! seconds at a time: the checks of the device go in between.
//! Developer notes: `v2/docs/dev/connections.md`.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::{Duration, Instant};

use sentinel_snmp::{Device, Limits, Login, Oid, Snmp, SnmpError, Value, Walk};
use sentinel_store::stations::{self, HasAddress, OnPort, Whole};
use sentinel_store::{Store, StoreError, interfaces};

/// `dot1qTpFdbPort`, by the number of a table and the MAC address.
const BY_VLAN: [u32; 13] = [1, 3, 6, 1, 2, 1, 17, 7, 1, 2, 2, 1, 2];
/// `dot1qVlanFdbId`, by a time and the VLAN: which table is that VLAN's.
const TABLE_OF_VLAN: [u32; 13] = [1, 3, 6, 1, 2, 1, 17, 7, 1, 4, 2, 1, 3];
/// `dot1dTpFdbPort`, by the MAC address.
const PLAIN: [u32; 11] = [1, 3, 6, 1, 2, 1, 17, 4, 3, 1, 2];
/// `dot1dBasePortIfIndex`.
const BRIDGE_PORT: [u32; 11] = [1, 3, 6, 1, 2, 1, 17, 1, 4, 1, 2];
/// `vtpVlanState` and `vtpVlanType`, by domain and VLAN.
const CISCO_VLANS: [[u32; 14]; 2] = [
    [1, 3, 6, 1, 4, 1, 9, 9, 46, 1, 3, 1, 1, 2],
    [1, 3, 6, 1, 4, 1, 9, 9, 46, 1, 3, 1, 1, 3],
];
/// `ipNetToPhysicalPhysAddress`, by port, kind of address and address.
const ARP: [u32; 10] = [1, 3, 6, 1, 2, 1, 4, 35, 1, 4];
/// `ipNetToMediaPhysAddress`, by port and IPv4 address.
const OLD_ARP: [u32; 10] = [1, 3, 6, 1, 2, 1, 4, 22, 1, 2];

/// The device is asked for this long, and then others get their turn.
const PIECE: Duration = Duration::from_secs(3);
/// All tables of a device may take this long.
const DEADLINE: Duration = Duration::from_secs(150);
/// More than any switch keeps.
const MOST: usize = 200_000;
/// A switch that refuses to speak of single VLANs is silent for each: so
/// many without an answer, and none that gave one, are enough.
const SILENT_VLANS: usize = 2;

/// What went wrong.
#[derive(Debug, thiserror::Error)]
pub enum TableError {
    /// The device did not say.
    #[error("{0}")]
    Snmp(#[from] SnmpError),
    /// It could not be kept.
    #[error("{0}")]
    Store(#[from] StoreError),
}

/// How to ask a device.
pub struct Ask {
    /// SNMP.
    pub snmp: Snmp,
    /// Where it is.
    pub to: SocketAddr,
    /// The sign-in it took a moment ago.
    pub login: Login,
}

impl Ask {
    /// Everything below a name, in pieces; about one VLAN, or the device.
    async fn all(&self, below: &[u32], vlan: Option<u16>, until: Instant) -> Result<Walk, SnmpError> {
        let below = Oid::from_slice(below);
        let mut out = Walk::default();
        let mut after = None;
        loop {
            if Instant::now() >= until || out.values.len() > MOST {
                return Ok(out);
            }
            let limits = Limits {
                deadline: Duration::from_secs(10),
                ..Limits::default()
            };
            let mut device = self.snmp.device(self.to, &self.login, limits).await?;
            if vlan.is_some() {
                device.in_vlan(vlan).await?;
            }
            let piece = Instant::now() + PIECE;
            let (part, next) = device.walk_on(&below, after.as_ref(), piece).await?;
            out.values.extend(part.values);
            out.complete = part.complete;
            let Some(next) = next else { return Ok(out) };
            after = Some(next);
        }
    }

    /// The same, by what comes after the name.
    async fn column(
        &self,
        below: &[u32],
        vlan: Option<u16>,
        until: Instant,
    ) -> Result<(Vec<(Vec<u32>, Value)>, bool), SnmpError> {
        let walk = self.all(below, vlan, until).await?;
        let base = Oid::from_slice(below);
        let rows = walk
            .values
            .into_iter()
            .filter_map(|(oid, v)| Some((oid.strip_prefix(&base)?.arcs().to_vec(), v)))
            .collect();
        Ok((rows, walk.complete))
    }

    /// The number of the port for each number that the bridge gives one.
    async fn bridge(&self, vlan: Option<u16>, until: Instant) -> Result<BTreeMap<u32, u32>, SnmpError> {
        let (rows, _) = self.column(&BRIDGE_PORT, vlan, until).await?;
        Ok(rows
            .iter()
            .filter_map(|(index, v)| match index[..] {
                [n] => Some((n, number(v)?)),
                _ => None,
            })
            .collect())
    }
}

fn number(v: &Value) -> Option<u32> {
    v.int().and_then(|n| u32::try_from(n).ok()).filter(|n| *n > 0)
}

fn vlan_of(n: u32) -> Option<u16> {
    u16::try_from(n).ok().filter(|v| (1..=4094).contains(v))
}

/// The MAC address of one station: not all zeros, and not one for many.
fn station(bytes: &[u8]) -> Option<String> {
    let six = <[u8; 6]>::try_from(bytes).ok()?;
    if six == [0; 6] || six[0] & 1 == 1 {
        return None;
    }
    let hex: Vec<String> = six.iter().map(|b| format!("{b:02x}")).collect();
    Some(hex.join(":"))
}

fn station_in(index: &[u32]) -> Option<String> {
    let bytes: Option<Vec<u8>> = index.iter().map(|a| u8::try_from(*a).ok()).collect();
    station(&bytes?)
}

/// An address that says something: of one station, and not only good on its
/// own cable, as IPv6 has one for every port.
fn address(bytes: &[u8]) -> Option<String> {
    let ip = if let Ok(b) = <[u8; 4]>::try_from(bytes) {
        let a = Ipv4Addr::from(b);
        if a.is_unspecified() || a.is_loopback() || a.is_multicast() || a.is_broadcast() {
            return None;
        }
        IpAddr::from(a)
    } else {
        let a = Ipv6Addr::from(<[u8; 16]>::try_from(bytes).ok()?);
        if a.is_unspecified() || a.is_loopback() || a.is_multicast() || a.is_unicast_link_local() {
            return None;
        }
        IpAddr::from(a)
    };
    Some(ip.to_string())
}

/// A MAC table by the numbers of the device.
#[derive(Debug, PartialEq, Eq)]
struct Macs {
    /// VLAN, station and number of the port.
    rows: Vec<(i32, String, u32)>,
    whole: Whole,
}

/// Reads the MAC table, wherever this device keeps it: by VLAN, by VLAN each
/// for itself (Cisco), or without VLANs.
async fn macs(ask: &Ask, until: Instant) -> Result<Macs, SnmpError> {
    let bridge = ask.bridge(None, until).await?;
    // Without that table the numbers are those of the ports.
    let port =
        |n: u32, own: &BTreeMap<u32, u32>| own.get(&n).or_else(|| bridge.get(&n)).copied().unwrap_or(n);
    let none = BTreeMap::new();

    let (rows, whole) = ask.column(&BY_VLAN, None, until).await?;
    if !rows.is_empty() {
        // Most devices number the tables as the VLANs, but need not.
        let mut vlans: BTreeMap<u32, BTreeSet<u16>> = BTreeMap::new();
        for (index, v) in ask.column(&TABLE_OF_VLAN, None, until).await?.0 {
            if let ([_, vlan], Some(table)) = (&index[..], number(&v)) {
                vlans.entry(table).or_default().extend(vlan_of(*vlan));
            }
        }
        let vlan = |table: u32| {
            if vlans.is_empty() {
                return vlan_of(table);
            }
            // One table for several VLANs does not say which it was.
            let of = vlans.get(&table).filter(|v| v.len() == 1)?;
            of.first().copied()
        };
        let rows = rows.iter().filter_map(|(index, v)| {
            let (table, mac) = index.split_first()?;
            let n = port(number(v)?, &none);
            Some((vlan(*table).map_or(0, i32::from), station_in(mac)?, n))
        });
        return Ok(Macs {
            rows: rows.collect(),
            whole: if whole {
                Whole::All
            } else {
                Whole::Vlans(BTreeSet::new())
            },
        });
    }

    let plain = |rows: &[(Vec<u32>, Value)], vlan: i32, own: &BTreeMap<u32, u32>| -> Vec<_> {
        rows.iter()
            .filter_map(|(index, v)| Some((vlan, station_in(index)?, port(number(v)?, own))))
            .collect()
    };
    let (vlans, known) = cisco_vlans(ask, until).await?;
    let (mut out, mut read, mut empty, mut silent) = (Vec::new(), BTreeSet::new(), BTreeSet::new(), 0);
    for vlan in vlans {
        let number = i32::from(vlan);
        match ask.column(&PLAIN, Some(vlan), until).await {
            Ok((rows, true)) if rows.is_empty() => {
                empty.insert(number);
            }
            Ok((rows, whole)) => {
                let own = ask.bridge(Some(vlan), until).await.unwrap_or_default();
                out.extend(plain(&rows, number, &own));
                if whole {
                    read.insert(number);
                }
            }
            Err(_) => {
                silent += 1;
                if silent >= SILENT_VLANS && out.is_empty() {
                    break;
                }
            }
        }
    }
    if !out.is_empty() {
        // It does speak of single VLANs, so an empty one is empty. Those it
        // does not have any more are empty too.
        read.extend(empty);
        let whole = if known && silent == 0 && Instant::now() < until {
            Whole::All
        } else {
            Whole::Vlans(read)
        };
        return Ok(Macs { rows: out, whole });
    }

    let (rows, whole) = ask.column(&PLAIN, None, until).await?;
    Ok(Macs {
        rows: plain(&rows, 0, &none),
        // Silence about VLANs that it has told of before says nothing.
        whole: if whole && silent == 0 {
            Whole::All
        } else {
            Whole::Vlans(BTreeSet::from([0]))
        },
    })
}

/// The VLANs in use on a Cisco switch, without those for Token Ring, and
/// whether these are all.
async fn cisco_vlans(ask: &Ask, until: Instant) -> Result<(Vec<u16>, bool), SnmpError> {
    let [state, kind] = CISCO_VLANS;
    let (states, whole) = ask.column(&state, None, until).await?;
    if states.is_empty() {
        return Ok((Vec::new(), whole));
    }
    let kinds: HashMap<Vec<u32>, Value> = ask.column(&kind, None, until).await?.0.into_iter().collect();
    let vlans: BTreeSet<u16> = states
        .iter()
        .filter(|(index, v)| v.int() == Some(1) && kinds.get(index).is_none_or(|k| k.int() == Some(1)))
        .filter_map(|(index, _)| vlan_of(*index.last()?))
        .filter(|v| !(1002..=1005).contains(v))
        .collect();
    Ok((vlans.into_iter().collect(), whole))
}

/// The IPv4 addresses in the ARP table of a device that is no host yet.
pub(crate) async fn known_addresses(device: &mut Device) -> Result<BTreeSet<Ipv4Addr>, SnmpError> {
    let mut out = BTreeSet::new();
    for table in [ARP, OLD_ARP] {
        let below = Oid::from_slice(&table);
        for (oid, _) in device.walk(&below).await?.values {
            let index = oid.strip_prefix(&below);
            // The number of the port, and in the newer one the kind and
            // length of the address before it.
            if let Some([_, a, b, c, d] | [_, 1, 4, a, b, c, d]) = index.as_ref().map(Oid::arcs) {
                let bytes = [a, b, c, d].map(|n| u8::try_from(*n));
                if let [Ok(a), Ok(b), Ok(c), Ok(d)] = bytes {
                    out.insert(Ipv4Addr::new(a, b, c, d));
                }
            }
        }
        if !out.is_empty() {
            break;
        }
    }
    Ok(out)
}

/// Reads the ARP table: number of the port, address and station.
async fn arp(ask: &Ask, until: Instant) -> Result<(Vec<(u32, String, String)>, bool), SnmpError> {
    let (rows, whole) = ask.column(&ARP, None, until).await?;
    let mut out: Vec<_> = rows
        .iter()
        .filter_map(|(index, v)| {
            let [port, 1..=4, _, rest @ ..] = &index[..] else {
                return None;
            };
            // With a zone there are four numbers more at the end.
            let long = if rest.len() < 16 { 4 } else { 16 };
            let bytes: Option<Vec<u8>> = rest.get(..long)?.iter().map(|a| u8::try_from(*a).ok()).collect();
            Some((*port, address(&bytes?)?, station(v.bytes()?)?))
        })
        .collect();
    if rows.is_empty() {
        let (rows, whole) = ask.column(&OLD_ARP, None, until).await?;
        out.extend(rows.iter().filter_map(|(index, v)| {
            let (port, rest) = index.split_first()?;
            let bytes: Option<Vec<u8>> = rest.iter().map(|a| u8::try_from(*a).ok()).collect();
            Some((*port, address(&bytes?)?, station(v.bytes()?)?))
        }));
        return Ok((out, whole));
    }
    Ok((out, whole))
}

/// Reads both tables of a device and keeps them. Whether it has any.
pub async fn read(store: &Store, host: i64, ask: &Ask, at: i64) -> Result<bool, TableError> {
    let until = Instant::now() + DEADLINE;
    let mut conn = store.pool().acquire().await.map_err(StoreError::from)?;
    let ports = interfaces::list(&mut conn, host).await?;
    drop(conn);
    // Its own addresses are no stations.
    let own: BTreeSet<&str> = ports.iter().filter_map(|p| p.seen.mac.as_deref()).collect();
    let ids: HashMap<u32, i64> = ports
        .iter()
        .filter(|p| !p.gone)
        .filter_map(|p| Some((u32::try_from(p.seen.if_index).ok()?, p.id)))
        .collect();

    // One that fails leaves the other alone.
    let macs = macs(ask, until).await;
    let arp = arp(ask, until).await;
    let mut any = false;
    if let Ok(m) = &macs {
        any |= !m.rows.is_empty();
        let mut now: Vec<OnPort> = m
            .rows
            .iter()
            .filter(|(_, mac, _)| !own.contains(mac.as_str()))
            .filter_map(|(vlan, mac, n)| {
                Some(OnPort {
                    vlan: *vlan,
                    mac: mac.clone(),
                    interface_id: *ids.get(n)?,
                })
            })
            .collect();
        now.sort();
        let mut tx = store.pool().begin().await.map_err(StoreError::from)?;
        stations::sync_macs(&mut tx, host, &now, &m.whole, at).await?;
        tx.commit().await.map_err(StoreError::from)?;
    }
    if let Ok((rows, whole)) = &arp {
        any |= !rows.is_empty();
        let now: Vec<HasAddress> = rows
            .iter()
            .filter(|(_, _, mac)| !own.contains(mac.as_str()))
            .map(|(n, address, mac)| HasAddress {
                interface_id: ids.get(n).copied(),
                address: address.clone(),
                mac: mac.clone(),
            })
            .collect();
        let mut tx = store.pool().begin().await.map_err(StoreError::from)?;
        stations::sync_arp(&mut tx, host, &now, *whole, at).await?;
        tx.commit().await.map_err(StoreError::from)?;
    }
    macs?;
    arp?;
    Ok(any)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_addresses_of_one_station_count() {
        assert_eq!(station(&[2, 0, 0, 0, 0, 1]).as_deref(), Some("02:00:00:00:00:01"));
        for no in [&[0; 6][..], &[0xff; 6], &[1, 0, 0x5e, 0, 0, 1], &[2, 0, 0], &[]] {
            assert_eq!(station(no), None, "{no:?}");
        }
        assert_eq!(station_in(&[2, 0, 0, 0, 0, 300]), None);
        assert_eq!(address(&[10, 20, 0, 5]).as_deref(), Some("10.20.0.5"));
        for no in [[0, 0, 0, 0], [127, 0, 0, 1], [224, 0, 0, 5], [255, 255, 255, 255]] {
            assert_eq!(address(&no), None, "{no:?}");
        }
        let v6 = |s: &str| address(&s.parse::<Ipv6Addr>().expect("an address").octets());
        assert_eq!(v6("2001:db8::5").as_deref(), Some("2001:db8::5"));
        assert_eq!((v6("fe80::1"), v6("ff02::1")), (None, None));
    }
}
