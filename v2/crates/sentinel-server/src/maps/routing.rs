//! Other ways to look at a network map (phase 4, B4 and D1): with a frame per
//! VLAN or none, and with only the devices that route. Developer notes:
//! `v2/docs/dev/network-map.md`.

use std::collections::{BTreeMap, BTreeSet};

use sentinel_map::network::Kind;
use sentinel_store::StoreError;
use sentinel_store::links_between::{Basis, End, Link as Cable};
use sentinel_store::maps::{self as store, Routed, Session};
use sha2::{Digest, Sha256};
use sqlx::PgConnection;

use super::{Group, Sort, View, World};

/// Links between devices that route have ids from here on: they are no
/// cables, and nobody drew them.
pub const ROUTED: i64 = 1 << 41;

impl World {
    /// Changes the world to what this view shows.
    pub async fn arrange(&mut self, conn: &mut PgConnection, view: View) -> Result<(), StoreError> {
        self.group = view.group;
        if view.group == Group::Vlan {
            self.vlans = store::vlans(conn).await?.into_iter().collect();
        }
        if view.routing {
            let switches: BTreeSet<i64> = store::routing_switches(conn).await?.into_iter().collect();
            let on = self.hosts.keys().copied().filter(|h| match self.sort(*h) {
                Some(Sort::Network(Kind::Router | Kind::Firewall, _)) => true,
                Some(Sort::Network(..)) => switches.contains(h),
                _ => false,
            });
            let on: BTreeSet<i64> = on.collect();
            let rows = store::routed(conn).await?;
            for l in self.links.iter().filter(|l| super::hand::is_cable(l)) {
                let ends = (l.a.host_id, l.b.host_id);
                let ports = [l.a.port_id, l.b.port_id];
                self.under.entry(ends).or_default().push(ports);
            }
            // What somebody drew is no cable of layer 2.
            self.links.retain(|l| {
                !super::hand::is_cable(l) && on.contains(&l.a.host_id) && on.contains(&l.b.host_id)
            });
            self.links.extend(routed(&rows, &on));
            let sessions = store::sessions(conn).await?;
            for (cable, up) in exchanges(&sessions, |h| on.contains(&h)) {
                let ends = (cable.a.host_id, cable.b.host_id);
                let mut known = false;
                for l in self.links.iter_mut().filter(|l| l.id >= ROUTED) {
                    if (l.a.host_id, l.b.host_id) == ends {
                        l.sources.extend(cable.sources.iter().cloned());
                        known = true;
                    }
                }
                if !known {
                    self.sessions.insert(cable.id, up);
                    self.links.push(cable);
                }
            }
            self.routing = Some(on);
        } else {
            self.tunnels = super::tunnels::paired(sentinel_store::tunnels::between(conn).await?);
        }
        Ok(())
    }
}

/// The links between devices that have each other in their ARP tables: one for
/// each network that they share.
fn routed(rows: &[Routed], on: &BTreeSet<i64>) -> Vec<Cable> {
    // Per two devices, by the lower id: the ports that each has the other on,
    // with what the other's port could be.
    type Heard = BTreeMap<i64, BTreeSet<i64>>;
    let mut pairs: BTreeMap<(i64, i64), ([Heard; 2], i64)> = BTreeMap::new();
    for r in rows
        .iter()
        .filter(|r| on.contains(&r.host_id) && on.contains(&r.peer_id))
    {
        let (key, side) = if r.host_id < r.peer_id {
            ((r.host_id, r.peer_id), 0)
        } else {
            ((r.peer_id, r.host_id), 1)
        };
        let (heard, at) = pairs.entry(key).or_default();
        *at = (*at).max(r.at);
        let ports = heard[side].entry(r.port_id).or_default();
        ports.extend(r.peer_ports.iter().copied());
    }
    let mut out = Vec::new();
    for ((a, b), ([by_a, by_b], at)) in pairs {
        let mut free: BTreeSet<i64> = by_b.keys().copied().collect();
        let mut links: Vec<(Option<i64>, Option<i64>, bool)> = Vec::new();
        for (port, could) in &by_a {
            // The port of the other that has this one behind it.
            let answers: Vec<i64> = free
                .iter()
                .copied()
                .filter(|p| could.contains(p) && by_b[p].contains(port))
                .collect();
            let found = match (answers.as_slice(), by_a.len(), by_b.len()) {
                ([one], ..) => Some(*one),
                // Its ports share one MAC address, as those of many do.
                (_, 1, 1) => free.first().copied(),
                _ => None,
            };
            if let Some(p) = found {
                free.remove(&p);
            }
            let only = could.first().copied().filter(|_| could.len() == 1);
            links.push((Some(*port), found.or(only), found.is_some()));
        }
        if by_a.is_empty() {
            for (port, could) in &by_b {
                let only = could.first().copied().filter(|_| could.len() == 1);
                links.push((only, Some(*port), false));
            }
        }
        for (pa, pb, both) in links {
            let end = |host_id, port_id| End {
                host_id,
                port_id,
                bundle_id: None,
            };
            out.push(Cable {
                id: id(a, pa, b, pb),
                a: end(a, pa),
                b: end(b, pb),
                basis: if both { Basis::BothEnds } else { Basis::OneEnd },
                sources: vec!["arp".to_owned()],
                by_person: false,
                hidden: false,
                first_seen: at,
                last_seen: Some(at),
                unseen_since: None,
                faded: false,
            });
        }
    }
    out
}

/// One link for two devices that exchange routes, and whether they do now;
/// `None` when they don't, and nobody wants to know.
pub fn exchanges(rows: &[Session], on: impl Fn(i64) -> bool) -> Vec<(Cable, Option<bool>)> {
    let mut pairs: BTreeMap<(i64, i64), Vec<&Session>> = BTreeMap::new();
    for r in rows.iter().filter(|r| on(r.host_id) && on(r.peer_id)) {
        let key = (r.host_id.min(r.peer_id), r.host_id.max(r.peer_id));
        pairs.entry(key).or_default().push(r);
    }
    let end = |host_id| End {
        host_id,
        port_id: None,
        bundle_id: None,
    };
    let one = |((a, b), told): ((i64, i64), Vec<&Session>)| {
        let up = if told.iter().any(|s| s.up) {
            Some(true)
        } else {
            told.iter().any(|s| s.watched).then_some(false)
        };
        let both = told.iter().any(|s| s.host_id == a) && told.iter().any(|s| s.host_id == b);
        let sources: BTreeSet<&String> = told.iter().map(|s| &s.protocol).collect();
        let at = told.iter().map(|s| s.at).max().unwrap_or(0);
        let cable = Cable {
            id: id(a, None, b, None),
            a: end(a),
            b: end(b),
            basis: if both { Basis::BothEnds } else { Basis::OneEnd },
            sources: sources.into_iter().cloned().collect(),
            by_person: false,
            hidden: false,
            first_seen: at,
            last_seen: Some(at),
            unseen_since: None,
            faded: false,
        };
        (cable, up)
    };
    pairs.into_iter().map(one).collect()
}

/// The same every time, so that a map that did not change is not drawn again.
fn id(a: i64, pa: Option<i64>, b: i64, pb: Option<i64>) -> i64 {
    let mut hash = Sha256::new();
    for n in [a, pa.unwrap_or(0), b, pb.unwrap_or(0)] {
        hash.update(n.to_be_bytes());
    }
    let part = hash
        .finalize()
        .iter()
        .take(5)
        .fold(0_i64, |n, b| n << 8 | i64::from(*b));
    ROUTED + part
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(host_id: i64, port_id: i64, peer_id: i64, peer_ports: &[i64]) -> Routed {
        Routed {
            host_id,
            port_id,
            peer_id,
            peer_ports: peer_ports.to_vec(),
            at: 100,
        }
    }

    fn ends(rows: &[Routed]) -> Vec<(Option<i64>, Option<i64>, Basis)> {
        let links = routed(rows, &BTreeSet::from([1, 2, 3]));
        let ids: BTreeSet<i64> = links.iter().map(|l| l.id).collect();
        assert_eq!(ids.len(), links.len());
        links
            .iter()
            .map(|l| (l.a.port_id, l.b.port_id, l.basis))
            .collect()
    }

    #[test]
    fn two_that_know_each_other_have_one_link() {
        let rows = [row(1, 10, 2, &[20]), row(2, 20, 1, &[10])];
        assert_eq!(ends(&rows), [(Some(10), Some(20), Basis::BothEnds)]);
    }

    #[test]
    fn a_shared_mac_address_does_not_hide_the_port() {
        let rows = [row(1, 10, 2, &[20, 21, 22]), row(2, 21, 1, &[10, 11])];
        assert_eq!(ends(&rows), [(Some(10), Some(21), Basis::BothEnds)]);
    }

    #[test]
    fn one_that_does_not_answer_still_has_a_link() {
        assert_eq!(ends(&[row(2, 20, 1, &[])]), [(None, Some(20), Basis::OneEnd)]);
        assert_eq!(
            ends(&[row(1, 10, 2, &[20, 21])]),
            [(Some(10), None, Basis::OneEnd)]
        );
    }

    #[test]
    fn two_networks_are_two_links() {
        let rows = [
            row(1, 10, 2, &[20]),
            row(1, 11, 2, &[21]),
            row(2, 20, 1, &[10]),
            row(2, 21, 1, &[11]),
        ];
        let both = Basis::BothEnds;
        assert_eq!(
            ends(&rows),
            [(Some(10), Some(20), both), (Some(11), Some(21), both)]
        );
    }

    #[test]
    fn two_that_exchange_routes_have_one_link() {
        let row = |host_id, peer_id, protocol: &str, up, watched| Session {
            host_id,
            peer_id,
            protocol: protocol.to_owned(),
            up,
            watched,
            at: 100,
        };
        let ends = |rows: &[Session]| -> Vec<_> {
            exchanges(rows, |h| h < 9)
                .into_iter()
                .map(|(c, up)| (c.a.host_id, c.b.host_id, c.basis, c.sources.join(" "), up))
                .collect()
        };
        let rows = [
            row(2, 1, "ospf", true, false),
            row(1, 2, "ospf", true, false),
            row(1, 2, "bgp", false, true),
            row(3, 1, "bgp", false, true),
            row(3, 2, "bgp", false, false),
            row(3, 9, "bgp", true, true),
        ];
        let one = Basis::OneEnd;
        assert_eq!(
            ends(&rows),
            [
                (1, 2, Basis::BothEnds, "bgp ospf".to_owned(), Some(true)),
                (1, 3, one, "bgp".to_owned(), Some(false)),
                (2, 3, one, "bgp".to_owned(), None),
            ]
        );
    }

    #[test]
    fn devices_that_do_not_route_are_left_out() {
        assert_eq!(ends(&[row(1, 10, 9, &[90])]), []);
    }
}
