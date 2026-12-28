//! Where a station has been, from its stays on all switches that saw it, and
//! the way to it. No database here. Developer notes:
//! `v2/docs/dev/find-a-device.md`.

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};

use sentinel_store::links_between::{End, Link};

use super::place::{How, TOGETHER};

/// A stay on a port, and what that port led to at the time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stay {
    /// The switch.
    pub host_id: i64,
    /// The port.
    pub port_id: i64,
    /// VLAN; 0 when the switch does not say.
    pub vlan: i32,
    /// Since when (Unix seconds).
    pub since: i64,
    /// Until when; `None` while it is there.
    pub until: Option<i64>,
    /// When it was seen there last.
    pub seen: i64,
    /// How it was connected there.
    pub how: How,
    /// How many others the port had.
    pub stations: i64,
}

/// A place where it was for some time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Been {
    /// The switch.
    pub host_id: i64,
    /// The port.
    pub port_id: i64,
    /// Its VLANs there.
    pub vlans: BTreeSet<i32>,
    /// How it was connected there.
    pub how: How,
    /// From when (Unix seconds).
    pub from: i64,
    /// Until when; `None` while it is there.
    pub to: Option<i64>,
}

const NOW: i64 = i64::MAX;

/// Where it was, the latest first. All switches on the way to a station have
/// it in their tables; at each moment the closest port counts.
pub fn been(stays: &[Stay]) -> Vec<Been> {
    let newest = stays.iter().map(|s| s.seen).max().unwrap_or(0);
    // A switch that was not read since says nothing of now.
    let end = |s: &Stay| match s.until {
        None if newest - s.seen <= TOGETHER => NOW,
        _ => s.seen.max(s.since + 1),
    };
    let mut times: Vec<i64> = stays.iter().flat_map(|s| [s.since, end(s)]).collect();
    times.sort_unstable();
    times.dedup();
    let mut out: Vec<Been> = Vec::new();
    for t in times.windows(2) {
        let (from, to) = (t[0], t[1]);
        let there = || stays.iter().filter(|s| s.since <= from && end(s) >= to);
        let Some(best) = there().min_by_key(|s| (s.how, s.stations, s.port_id)) else {
            continue;
        };
        out.push(Been {
            host_id: best.host_id,
            port_id: best.port_id,
            vlans: there()
                .filter(|s| s.port_id == best.port_id && s.vlan > 0)
                .map(|s| s.vlan)
                .collect(),
            how: best.how,
            from,
            to: (to != NOW).then_some(to),
        });
    }
    let out = joined(out);
    // Switches are not read at the same moment. While one of them already
    // knows of a move and another does not, an uplink is all there is.
    let ends = |b: &Been| b.to.unwrap_or(NOW);
    let kept = out
        .iter()
        .enumerate()
        .filter(|(i, b)| {
            let short = b.how == How::Switch && ends(b).saturating_sub(b.from) <= TOGETHER;
            let before = i.checked_sub(1).and_then(|i| out.get(i));
            let beside = before.is_some_and(|p| b.from - ends(p) <= TOGETHER)
                || out.get(i + 1).is_some_and(|n| n.from - ends(b) <= TOGETHER);
            !(short && beside)
        })
        .map(|(_, b)| b.clone())
        .collect();
    let mut out = joined(kept);
    out.reverse();
    out
}

/// One entry for what follows on the same port.
fn joined(all: Vec<Been>) -> Vec<Been> {
    let mut out: Vec<Been> = Vec::new();
    for b in all {
        match out.last_mut() {
            Some(l) if l.port_id == b.port_id && l.to.is_none_or(|to| b.from - to <= TOGETHER) => {
                l.to = b.to;
                l.how = b.how;
                l.vlans.extend(b.vlans);
            }
            _ => out.push(b),
        }
    }
    out
}

/// A device on the way to a station.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Step {
    /// The device.
    pub host_id: i64,
    /// Its port toward the station.
    pub port_id: Option<i64>,
    /// The link on that port, by its place in the list; `None` for the last.
    pub link: Option<usize>,
}

fn ends(l: &Link, host: i64) -> Option<(End, End)> {
    if l.a.host_id == host {
        Some((l.a, l.b))
    } else if l.b.host_id == host {
        Some((l.b, l.a))
    } else {
        None
    }
}

/// The way to the switch `last`, from the farthest device that has the
/// station in its tables. `ports`: the port on which each switch has it.
/// `routers`: those that have its address. Only a link that is on the very
/// port where a switch has the station counts, so this is the way that its
/// packets take, and not only a way there is.
pub fn way(last: i64, ports: &HashMap<i64, i64>, routers: &HashSet<i64>, links: &[Link]) -> Vec<Step> {
    let mut next: HashMap<i64, Step> = HashMap::new();
    let mut done = HashSet::from([last]);
    let mut todo = VecDeque::from([last]);
    let mut farthest = last;
    while let Some(host) = todo.pop_front() {
        farthest = host;
        for (i, l) in links.iter().enumerate() {
            let Some((_, other)) = ends(l, host).filter(|_| !l.hidden && !l.faded) else {
                continue;
            };
            let there = match ports.get(&other.host_id) {
                Some(p) => (other.port_id == Some(*p) || other.bundle_id == Some(*p)).then_some(Some(*p)),
                None => routers.contains(&other.host_id).then_some(other.port_id),
            };
            if let Some(port_id) = there
                && done.insert(other.host_id)
            {
                let step = Step {
                    host_id: other.host_id,
                    port_id,
                    link: Some(i),
                };
                next.insert(other.host_id, step);
                todo.push_back(other.host_id);
            }
        }
    }
    let mut out = Vec::new();
    let mut at = farthest;
    while let Some(step) = next.get(&at) {
        out.push(*step);
        let Some((_, other)) = step.link.and_then(|i| ends(&links[i], at)) else {
            break;
        };
        at = other.host_id;
    }
    out.push(Step {
        host_id: last,
        port_id: ports.get(&last).copied(),
        link: None,
    });
    out
}

#[cfg(test)]
mod tests {
    use sentinel_store::links_between::Basis;

    use super::*;

    const T: i64 = 1_800_000_000;
    const H: i64 = 3600;

    /// Port 3 of host 2 is 203.
    fn stay(port_id: i64, from: i64, to: Option<i64>, how: How) -> Stay {
        Stay {
            host_id: port_id / 100,
            port_id,
            vlan: 20,
            since: T + from,
            until: to.map(|t| T + t),
            seen: T + to.unwrap_or(100 * H),
            how,
            stations: 1,
        }
    }

    fn places(stays: &[Stay]) -> Vec<(i64, i64, Option<i64>)> {
        been(stays)
            .iter()
            .map(|b| (b.port_id, b.from - T, b.to.map(|t| t - T)))
            .collect()
    }

    #[test]
    fn the_closest_port_at_each_moment() {
        // The core has it all the time, on one uplink and then on another.
        let all = [
            stay(101, 0, Some(10 * H), How::Switch),
            stay(102, 10 * H, None, How::Switch),
            stay(203, 60, Some(10 * H - 200), How::Port),
            stay(304, 10 * H + 200, None, How::Port),
        ];
        assert_eq!(
            places(&all),
            [(304, 10 * H + 200, None), (203, 60, Some(10 * H - 200))]
        );
        // For days on an uplink only: that is what there is to say.
        let all = [
            stay(203, 0, Some(H), How::Port),
            stay(101, 0, Some(9 * H), How::Switch),
        ];
        assert_eq!(places(&all), [(101, H, Some(9 * H)), (203, 0, Some(H))]);
    }

    #[test]
    fn one_place_in_two_vlans() {
        let mut voice = stay(203, 2 * H, None, How::Port);
        voice.vlan = 30;
        let all = been(&[stay(203, 0, None, How::Port), voice]);
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].vlans, BTreeSet::from([20, 30]));
        assert_eq!((all[0].from, all[0].to), (T, None));
    }

    #[test]
    fn a_switch_that_is_not_read_any_more() {
        let mut old = stay(203, 0, None, How::Port);
        old.seen = T + 5 * H;
        let all = [old, stay(304, 8 * H, None, How::Port)];
        assert_eq!(places(&all), [(304, 8 * H, None), (203, 0, Some(5 * H))]);
        assert_eq!(places(&[]), []);
    }

    fn link(a: i64, b: i64) -> Link {
        let end = |port: i64| End {
            host_id: port / 100,
            port_id: Some(port),
            bundle_id: None,
        };
        Link {
            id: 1,
            a: end(a),
            b: end(b),
            basis: Basis::BothEnds,
            sources: vec![],
            by_person: false,
            hidden: false,
            first_seen: T,
            last_seen: None,
            unseen_since: None,
            faded: false,
        }
    }

    #[test]
    fn the_way_its_packets_take() {
        // Firewall 1, core 2, two switches 3 and 4 in a ring with the core.
        // The station is on 409; the core has it on its bundle 250.
        let mut up = link(202, 401);
        up.a.bundle_id = Some(250);
        let links = [link(101, 201), link(203, 301), link(302, 402), up];
        let ports = HashMap::from([(2, 250), (3, 302), (4, 409)]);
        let hops = |routers: &[i64], links: &[Link]| -> Vec<(i64, Option<i64>)> {
            way(4, &ports, &routers.iter().copied().collect(), links)
                .iter()
                .map(|s| (s.host_id, s.port_id))
                .collect()
        };
        assert_eq!(
            hops(&[1], &links),
            [(1, Some(101)), (2, Some(250)), (4, Some(409))]
        );
        // The firewall does not have its address.
        assert_ne!(hops(&[], &links)[0].0, 1);
        // Nothing is known to be linked.
        assert_eq!(hops(&[1], &[]), [(4, Some(409))]);
        let hidden = links.clone().map(|l| Link { hidden: true, ..l });
        assert_eq!(hops(&[1], &hidden), [(4, Some(409))]);
    }
}
