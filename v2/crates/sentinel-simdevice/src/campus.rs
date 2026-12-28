//! A made-up network for load runs: sites of switches that know each other
//! and every device that is plugged in, as far as SNMP tells.
//!
//! The first switch of each site is where the others of the site are plugged
//! in, and the very first is the core: the other sites hang on it, and it
//! has the ARP table of them all. Everything follows from the numbers, so
//! the same network comes out each time.

use std::net::Ipv4Addr;

use async_snmp::{Oid, Value};
use bytes::Bytes;

use crate::device::{Cell, Tree};
use crate::made::{self, IF_ENTRY, LLDP_NEIGHBOR, text};
use crate::snmprec::Recording;
use crate::ssh::{Cli, configs};

/// `lldpLocChassisIdSubtype` and `lldpLocChassisId`.
const LLDP_ITSELF: [u32; 8] = [1, 0, 8802, 1, 1, 2, 1, 3];
/// `lldpRemManAddrIfId`.
const LLDP_ADDRESS: [u32; 11] = [1, 0, 8802, 1, 1, 2, 1, 4, 2, 1, 4];
/// `dot1dBasePortIfIndex`.
const BRIDGE_PORT: [u32; 11] = [1, 3, 6, 1, 2, 1, 17, 1, 4, 1, 2];
/// `dot1qTpFdbPort`.
const MACS: [u32; 13] = [1, 3, 6, 1, 2, 1, 17, 7, 1, 2, 2, 1, 2];
/// `dot1qVlanFdbId`, at time 0.
const VLANS: [u32; 14] = [1, 3, 6, 1, 2, 1, 17, 7, 1, 4, 2, 1, 3, 0];
/// `ipNetToMediaPhysAddress`.
const ARP: [u32; 10] = [1, 3, 6, 1, 2, 1, 4, 22, 1, 2];

/// VLANs in each site, from 10 on.
const VLANS_EACH: u32 = 10;
/// Every so many end devices is a phone, which says so over LLDP.
const PHONES: u32 = 4;
const BRIDGE: u8 = 0x20;
const PHONE: u8 = 0x04;

/// How large it is.
#[derive(Debug, Clone, Copy)]
pub struct Size {
    /// Switches in all sites.
    pub switches: u32,
    /// Ports of each switch, 24 at least. Those that others are plugged into
    /// get more when they need them.
    pub ports: u32,
    /// Sites.
    pub sites: u32,
    /// End devices in all sites.
    pub stations: u32,
    /// Address of the first switch; the others follow.
    pub first: Ipv4Addr,
    /// Address of the first end device; the others follow.
    pub stations_at: Ipv4Addr,
}

/// The network, and where each end device is plugged in right now.
#[derive(Debug, Clone)]
pub struct Campus {
    size: Size,
    /// The switch of each end device.
    on: Vec<u32>,
}

fn put(tree: &mut Tree, base: &[u32], tail: &[u32], v: Value) {
    tree.insert(Oid::from_slice(&[base, tail].concat()), Cell::Fixed(v));
}

fn whole(n: u32) -> Value {
    Value::Integer(i32::try_from(n).unwrap_or(i32::MAX))
}

fn bytes(b: &[u8]) -> Value {
    Value::OctetString(Bytes::copy_from_slice(b))
}

fn mac_of_switch(n: u32) -> [u8; 6] {
    let [a, b, c, d] = (n * 256).to_be_bytes();
    [2, 0, a, b, c, d]
}

fn mac_of_station(s: u32) -> [u8; 6] {
    let [a, b, c, d] = s.to_be_bytes();
    [2, 1, a, b, c, d]
}

fn after(first: Ipv4Addr, n: u32) -> Ipv4Addr {
    Ipv4Addr::from(u32::from(first).saturating_add(n))
}

impl Campus {
    /// A network of this size.
    pub fn new(size: Size) -> anyhow::Result<Self> {
        anyhow::ensure!(size.ports >= 24, "a switch needs 24 ports or more");
        anyhow::ensure!(
            size.sites > 0 && size.switches >= size.sites * 2,
            "a site needs two switches or more"
        );
        let mut all = Self { size, on: Vec::new() };
        let access: Vec<u32> = (0..size.switches).filter(|n| all.place(*n) > 0).collect();
        all.on = access
            .iter()
            .copied()
            .cycle()
            .take(usize::try_from(size.stations)?)
            .collect();
        Ok(all)
    }

    /// Switches in a site; the last site may have fewer.
    fn each(&self) -> u32 {
        self.size.switches.div_ceil(self.size.sites)
    }

    /// The site of a switch, from 0.
    pub fn site(&self, n: u32) -> u32 {
        n / self.each()
    }

    /// What a switch is, as the Role tag has it.
    pub fn role(&self, n: u32) -> &'static str {
        match (n, self.place(n)) {
            (0, _) => "core",
            (_, 0) => "distribution",
            _ => "access",
        }
    }

    /// The first switch of its site is 0.
    fn place(&self, n: u32) -> u32 {
        n % self.each()
    }

    /// The switch of a site that the others are plugged into.
    fn head(&self, site: u32) -> u32 {
        site * self.each()
    }

    /// The port with the cable to the switch above.
    fn uplink(&self, n: u32) -> u32 {
        if self.place(n) == 0 {
            // After those for the others of its site.
            self.each()
        } else {
            self.size.ports / 24 * 24
        }
    }

    fn ports(&self, n: u32) -> u32 {
        let needs = match (n, self.place(n)) {
            // The others of its site, and the other sites.
            (0, _) => self.each() + self.size.sites,
            (_, 0) => self.each(),
            _ => 0,
        };
        needs.max(self.size.ports)
    }

    /// The port an end device has on its own switch: one that is up.
    fn port_of(&self, s: u32) -> u32 {
        let free: Vec<u32> = (1..=self.size.ports)
            .filter(|p| p % 5 != 0 && p % 24 != 0)
            .collect();
        // Those on one switch are as many numbers apart as there are such switches.
        let turn = s / (self.size.switches - self.size.sites);
        free[turn as usize % free.len()]
    }

    fn vlan(s: u32) -> u32 {
        10 + s % VLANS_EACH
    }

    /// The port on which switch `n` has another switch; `None` when it is in
    /// another site and neither is the core.
    fn toward(&self, n: u32, to: u32) -> Option<u32> {
        if self.site(n) == self.site(to) {
            return Some(if self.place(n) == 0 {
                self.place(to)
            } else {
                self.uplink(n)
            });
        }
        match (n, to) {
            (0, _) => Some(self.each() + self.site(to)),
            // The core is seen from everywhere.
            (_, 0) => Some(self.uplink(n)),
            _ => None,
        }
    }

    /// The port on which switch `n` has an end device.
    fn seen_on(&self, n: u32, s: u32) -> Option<u32> {
        let on = *self.on.get(s as usize)?;
        if on == n {
            Some(self.port_of(s))
        } else {
            self.toward(n, on)
        }
    }

    fn row(s: u32) -> Vec<u32> {
        let mac = mac_of_station(s).map(u32::from);
        [&[Self::vlan(s)], &mac[..]].concat()
    }

    /// The cables of a switch: its port, and the switch and port at the other end.
    fn cables(&self, n: u32) -> Vec<(u32, u32, u32)> {
        if self.place(n) > 0 {
            return vec![(self.uplink(n), self.head(self.site(n)), self.place(n))];
        }
        let below = (n + 1..n + self.each()).filter(|m| *m < self.size.switches);
        let mut out: Vec<_> = below.map(|m| (self.place(m), m, self.uplink(m))).collect();
        if n == 0 {
            let others = 1..self.size.sites;
            out.extend(others.map(|s| (self.each() + s, self.head(s), self.uplink(self.head(s)))));
        } else {
            out.push((self.uplink(n), 0, self.each() + self.site(n)));
        }
        out
    }

    /// What a neighbor says of itself, on one port.
    fn hear(tree: &mut Tree, port: u32, turn: u32, mac: [u8; 6], (theirs, name, does): (String, String, u8)) {
        for (column, v) in [
            (4, Value::Integer(4)),
            (5, bytes(&mac)),
            (6, Value::Integer(5)),
            (7, text(theirs)),
            (9, text(name)),
            (12, bytes(&[does])),
        ] {
            put(tree, &LLDP_NEIGHBOR, &[column, 0, port, turn], v);
        }
    }

    /// A switch, with everything it knows.
    pub fn switch(&self, n: u32) -> Recording {
        let ports = self.ports(n);
        let mut out = made::switch(n, ports);
        let tree = &mut out.tree;
        // Its neighbors are others than those that a switch alone has.
        let alone = Oid::from_slice(&LLDP_NEIGHBOR);
        tree.retain(|oid, _| !oid.starts_with(&alone));
        put(tree, &LLDP_ITSELF, &[1, 0], Value::Integer(4));
        put(tree, &LLDP_ITSELF, &[2, 0], bytes(&mac_of_switch(n)));
        for p in 1..=ports {
            put(tree, &BRIDGE_PORT, &[p], whole(p));
        }
        for v in 10..10 + VLANS_EACH {
            put(tree, &VLANS, &[v], Value::Gauge32(v));
        }
        for (port, other, theirs) in self.cables(n) {
            // A cable that is in use is up.
            put(tree, &IF_ENTRY, &[8, port], Value::Integer(1));
            let name = format!("lt-sw-{other:04}");
            Self::hear(
                tree,
                port,
                1,
                mac_of_switch(other),
                (format!("0/{theirs}"), name, BRIDGE),
            );
            let at = after(self.size.first, other).octets().map(u32::from);
            let index = [&[0, port, 1, 1, 4], &at[..]].concat();
            put(tree, &LLDP_ADDRESS, &index, Value::Integer(1));
        }
        for m in (0..self.size.switches).filter(|m| *m != n) {
            if let Some(port) = self.toward(n, m) {
                let row = [&[10], &mac_of_switch(m).map(u32::from)[..]].concat();
                put(tree, &MACS, &row, whole(port));
            }
        }
        for s in 0..self.size.stations {
            let Some(port) = self.seen_on(n, s) else { continue };
            put(tree, &MACS, &Self::row(s), whole(port));
            if s % PHONES == 0 && self.on[s as usize] == n {
                let says = ("Port 1".to_owned(), format!("Phone {s}"), PHONE);
                Self::hear(tree, port, s + 2, mac_of_station(s), says);
            }
        }
        if n == 0 {
            let mut has = |port: u32, a: Ipv4Addr, mac: [u8; 6]| {
                let at = a.octets().map(u32::from);
                put(tree, &ARP, &[&[port], &at[..]].concat(), bytes(&mac));
            };
            for s in 0..self.size.stations {
                if let Some(port) = self.seen_on(0, s) {
                    has(port, after(self.size.stations_at, s), mac_of_station(s));
                }
            }
            for m in 1..self.size.switches {
                if let Some(port) = self.toward(0, m) {
                    has(port, after(self.size.first, m), mac_of_switch(m));
                }
            }
        }
        out
    }

    /// Someone carries an end device to the next switch of the site. Which
    /// switches have it on another port now: switch, name and port.
    pub fn carry(&mut self, s: u32) -> Vec<(u32, Oid, Value)> {
        let Some(&from) = self.on.get(s as usize) else {
            return Vec::new();
        };
        let site = self.site(from);
        let next = from + 1;
        let to = if next < self.size.switches && self.site(next) == site {
            next
        } else {
            self.head(site) + 1
        };
        self.on[s as usize] = to;
        let oid = Oid::from_slice(&[&MACS[..], &Self::row(s)].concat());
        [from, to, self.head(site)]
            .into_iter()
            .filter_map(|n| Some((n, oid.clone(), whole(self.seen_on(n, s)?))))
            .collect()
    }

    /// The command line of a switch, with a configuration of its own. In
    /// round after round, one in ten has another line in it.
    pub fn cli(&self, n: u32, round: u64) -> Cli {
        let name = format!("lt-sw-{n:04}");
        // Those that the example does not have.
        let ports: String = (9..=self.ports(n))
            .filter(|p| *p != 24)
            .map(|p| {
                format!(
                    "interface GigabitEthernet1/0/{p}\n description Port {p}\n switchport access vlan {}\n switchport mode access\n spanning-tree portfast\n!\n",
                    Self::vlan(p)
                )
            })
            .collect();
        let round = if n.is_multiple_of(10) { round } else { 0 };
        let config = configs::CISCO_IOS
            .replace("hostname acc-sw-01", &format!("hostname {name}"))
            .replacen(
                "\nline con 0",
                &format!("\n{ports}snmp-server location Round {round}\n!\nline con 0"),
                1,
            );
        Cli {
            name,
            config,
            ..Cli::cisco()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn small() -> Campus {
        Campus::new(Size {
            switches: 20,
            ports: 50,
            sites: 2,
            stations: 180,
            first: Ipv4Addr::new(10, 20, 240, 1),
            stations_at: Ipv4Addr::new(10, 20, 0, 1),
        })
        .expect("a network")
    }

    fn count(t: &Tree, base: &[u32]) -> usize {
        let base = Oid::from_slice(base);
        t.keys().filter(|o| o.starts_with(&base)).count()
    }

    #[test]
    fn who_knows_whom() {
        let c = small();
        let [core, access, head] = [0, 3, 10].map(|n| c.switch(n).tree);
        // 9 access switches in each site, with 10 end devices each.
        // Switches are in the tables of the others, too.
        assert_eq!((count(&core, &MACS), count(&core, &ARP)), (180 + 19, 180 + 19));
        assert_eq!((count(&access, &MACS), count(&access, &ARP)), (90 + 9, 0));
        assert_eq!(count(&head, &MACS), 90 + 10);
        // The core: nine below it, and the other site.
        let names = [&LLDP_NEIGHBOR[..], &[9]].concat();
        assert_eq!((count(&core, &names), count(&head, &names)), (10, 10));
    }

    #[test]
    fn both_ends_name_the_same_cable() {
        let c = small();
        for n in 0..20 {
            for (port, other, theirs) in c.cables(n) {
                assert!(c.cables(other).contains(&(theirs, n, port)), "{n} to {other}");
                assert!(port <= c.ports(n) && port != 0);
            }
        }
    }

    #[test]
    fn what_is_carried_is_somewhere_else() {
        let mut c = small();
        let before = c.on[7];
        let moved = c.carry(7);
        assert_ne!(c.on[7], before);
        assert_eq!(moved.len(), 3);
        for (n, oid, v) in moved {
            assert_eq!(c.switch(n).tree.get(&oid), Some(&Cell::Fixed(v)), "switch {n}");
        }
    }

    #[test]
    fn a_configuration_of_its_own() {
        let c = small();
        assert!(c.cli(3, 1).config.contains("hostname lt-sw-0003"));
        assert_eq!(c.cli(3, 1).config, c.cli(3, 2).config);
        assert_ne!(c.cli(10, 1).config, c.cli(10, 2).config);
        assert!(c.cli(3, 1).config.lines().count() > 300);
    }
}
