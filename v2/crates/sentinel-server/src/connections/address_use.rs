//! Works out which subnet an address is in, which VLAN a subnet is, and which
//! addresses two devices fight over (phase 4, F7). No database here.
//! Developer notes: `v2/docs/dev/address-use.md`.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::net::Ipv4Addr;
use std::sync::LazyLock;

use ipnet::Ipv4Net;
use regex::Regex;
use sentinel_store::address_use::Turn;

/// So many devices must agree on a VLAN before a subnet has it.
const ENOUGH: usize = 3;

static VLAN: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"(?i)^(?:vlan|vl|vlan-|vlan |[a-z][a-z0-9/_-]*\.)0*(\d{1,4})$").ok());

/// Finds the subnets of an address quickly.
#[derive(Debug, Default)]
pub struct Index(BTreeMap<u8, HashMap<Ipv4Addr, usize>>);

impl Index {
    /// Of these subnets, each once.
    pub fn new(all: impl IntoIterator<Item = Ipv4Net>) -> Self {
        let mut index = Self::default();
        for (n, net) in all.into_iter().enumerate() {
            let same = index.0.entry(net.prefix_len()).or_default();
            same.insert(net.network(), n);
        }
        index
    }

    /// The numbers of all subnets that have this address, the smallest last.
    /// Their own address and the one for everybody are nobody's.
    pub fn of(&self, a: Ipv4Addr) -> Vec<usize> {
        self.0
            .iter()
            .filter_map(|(len, nets)| {
                let net = Ipv4Net::new(a, *len).ok()?;
                usable(net, a).then(|| nets.get(&net.network()).copied())?
            })
            .collect()
    }
}

/// A device can have this address of a subnet.
pub fn usable(net: Ipv4Net, a: Ipv4Addr) -> bool {
    net.contains(&a) && (net.prefix_len() > 30 || (a != net.network() && a != net.broadcast()))
}

/// How many addresses devices can have there.
pub fn size(net: Ipv4Net) -> u32 {
    let all = u32::from(net.broadcast()) - u32::from(net.network());
    if net.prefix_len() > 30 { all + 1 } else { all - 1 }
}

/// The VLAN that the name of a port says: `Vlan50`, `eth0.50`.
pub fn vlan_of(port: &str) -> Option<i32> {
    let n = VLAN.as_ref()?.captures(port.trim())?.get(1)?.as_str();
    n.parse().ok().filter(|n| (1..=4094).contains(n))
}

/// The VLAN that a UniFi gateway names a bridge after: `br50`. `br0` is the
/// default network, which has no number. Other devices number their bridges
/// as they like, so ask this only for a UniFi gateway.
pub fn vlan_of_bridge(port: &str) -> Option<i32> {
    let n = port.trim().strip_prefix("br")?;
    let digits = !n.starts_with('0') && n.bytes().all(|b| b.is_ascii_digit());
    let n = n.parse().ok().filter(|_| digits)?;
    (1..=4094).contains(&n).then_some(n)
}

/// The VLAN that switches have nearly all of these devices in: four of five,
/// and at least three.
pub fn vlan_most(all: &BTreeMap<i32, usize>) -> Option<i32> {
    let total: usize = all.values().sum();
    let (vlan, n) = all.iter().max_by_key(|(_, n)| **n)?;
    (*n >= ENOUGH && n * 5 >= total * 4).then_some(*vlan)
}

/// Addresses that two devices use at the same time, with their MAC
/// addresses. One device after another is a new owner. The first one again
/// after the second means that both have it.
pub fn twice(turns: &[Turn]) -> BTreeMap<Ipv4Addr, BTreeSet<String>> {
    let mut out: BTreeMap<Ipv4Addr, BTreeSet<String>> = BTreeMap::new();
    let place = |t: &Turn| (t.host_id, t.port_id, t.address);
    for same in turns.chunk_by(|a, b| place(a) == place(b)) {
        for (i, t) in same.iter().enumerate() {
            let before = same[..i].iter().rposition(|b| b.mac == t.mac);
            let between = before.map(|b| &same[b + 1..i]).unwrap_or_default();
            let others: Vec<&Turn> = between.iter().filter(|b| b.mac != t.mac).collect();
            if !others.is_empty() {
                let both = out.entry(t.address).or_default();
                both.insert(t.mac.clone());
                both.extend(others.into_iter().map(|o| o.mac.clone()));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(n: u8) -> Ipv4Addr {
        Ipv4Addr::new(10, 20, 50, n)
    }

    #[test]
    fn an_address_is_in_every_subnet_around_it() -> Result<(), Box<dyn std::error::Error>> {
        let nets: Vec<Ipv4Net> = ["10.20.50.0/24", "10.20.0.0/16", "10.20.51.0/24"]
            .iter()
            .map(|n| n.parse())
            .collect::<Result<_, _>>()?;
        let index = Index::new(nets.iter().copied());
        assert_eq!(index.of(ip(7)), [1, 0]);
        // Nobody can have .0 of the /24, but it is one of the /16.
        assert_eq!(index.of(ip(0)), [1]);
        assert_eq!(index.of(Ipv4Addr::new(192, 0, 2, 1)), Vec::<usize>::new());
        assert_eq!((size(nets[0]), size(nets[1])), (254, 65_534));
        assert_eq!(size("10.0.0.0/31".parse()?), 2);
        Ok(())
    }

    #[test]
    fn the_vlan_from_a_name() {
        for (name, vlan) in [
            ("Vlan50", Some(50)),
            ("VLAN 7", Some(7)),
            ("vlan-0052", Some(52)),
            ("eth0.50", Some(50)),
            ("ge-0/0/1.120", Some(120)),
            ("vlan5000", None),
            ("GigabitEthernet1/0/24", None),
            ("br50", None),
            ("internal", None),
        ] {
            assert_eq!(vlan_of(name), vlan, "{name}");
        }
    }

    #[test]
    fn the_vlan_from_a_bridge() {
        for (name, vlan) in [
            ("br50", Some(50)),
            ("br4040", Some(4040)),
            ("br0", None),
            ("br4095", None),
            ("br", None),
            ("br+5", None),
            ("br-lan", None),
            ("br50.1", None),
            ("eth5", None),
            ("One-Click VPN", None),
        ] {
            assert_eq!(vlan_of_bridge(name), vlan, "{name}");
        }
    }

    #[test]
    fn the_vlan_from_switches() {
        let of = |all: &[(i32, usize)]| vlan_most(&all.iter().copied().collect());
        assert_eq!(of(&[(50, 40), (1, 3)]), Some(50));
        assert_eq!(of(&[(50, 5), (60, 4)]), None);
        assert_eq!(of(&[(50, 2)]), None);
        assert_eq!(of(&[]), None);
    }

    #[test]
    fn two_devices_with_one_address() {
        let turns = |all: &[(i64, u8, &str)]| -> Vec<Turn> {
            all.iter()
                .map(|(host_id, a, mac)| Turn {
                    host_id: *host_id,
                    port_id: None,
                    address: ip(*a),
                    mac: (*mac).to_owned(),
                })
                .collect()
        };
        // A new owner, on two routers.
        assert!(twice(&turns(&[(1, 7, "a"), (1, 7, "b"), (2, 7, "a"), (2, 7, "b")])).is_empty());
        // Gone and back, with nobody in between.
        assert!(twice(&turns(&[(1, 7, "a"), (1, 7, "a")])).is_empty());
        let both = twice(&turns(&[
            (1, 7, "a"),
            (1, 7, "b"),
            (1, 7, "a"),
            (1, 9, "b"),
            (1, 9, "c"),
        ]));
        assert_eq!(both.len(), 1);
        assert_eq!(both[&ip(7)], BTreeSet::from(["a".to_owned(), "b".to_owned()]));
    }
}
