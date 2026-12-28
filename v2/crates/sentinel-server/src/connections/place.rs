//! Where each station is, from all switches that have it in their MAC tables.
//! No database here. Developer notes: `v2/docs/dev/connections.md`.

use std::collections::HashMap;

/// With more stations than this on a port there is a switch behind it.
const FEW: i64 = 8;
/// Only what was seen about as late as the last time counts (seconds).
pub(super) const TOGETHER: i64 = 900;

/// What a port leads to, as far as devices and people say.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Port {
    /// Another switch or a router.
    pub switch: bool,
    /// An access point.
    pub access_point: bool,
    /// Something that is itself the station: a phone, a server.
    pub end: bool,
    /// Which of our hosts that is.
    pub host_id: Option<i64>,
    /// What it calls itself.
    pub name: Option<String>,
    /// How many stations were on it in the last day.
    pub stations: i64,
}

/// How a station is connected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum How {
    /// On this port.
    Port,
    /// Through the access point on this port.
    AccessPoint,
    /// Somewhere behind this port, which leads to another switch.
    Switch,
}

impl How {
    /// As the API says it.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Port => "port",
            Self::AccessPoint => "access_point",
            Self::Switch => "switch",
        }
    }
}

/// A station on a port of a switch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sighting {
    /// The station.
    pub mac: String,
    /// The switch.
    pub host_id: i64,
    /// The port.
    pub port_id: i64,
    /// VLAN; 0 when the switch does not say.
    pub vlan: i32,
    /// Since when (Unix seconds).
    pub since: i64,
    /// Until when it was seen there (Unix seconds).
    pub seen: i64,
    /// Which of our hosts has this MAC address.
    pub owner: Option<i64>,
}

/// How a station is connected on this port.
pub fn how(s: &Sighting, port: Option<&Port>) -> How {
    let Some(p) = port else { return How::Port };
    // The device on the other end itself.
    if s.owner.is_some() && s.owner == p.host_id {
        How::Port
    } else if p.access_point {
        How::AccessPoint
    } else if p.switch || (!p.end && p.stations > FEW) {
        How::Switch
    } else {
        How::Port
    }
}

/// The closest port to each station: one it is on, or else that of its
/// access point, or else one that leads to a switch we cannot read. Of
/// several, the one with the fewest others.
pub fn place(all: &[Sighting], ports: &HashMap<i64, Port>) -> HashMap<String, (Sighting, How)> {
    let mut newest: HashMap<&str, i64> = HashMap::new();
    for s in all {
        let n = newest.entry(&s.mac).or_insert(s.seen);
        *n = (*n).max(s.seen);
    }
    let mut out: HashMap<String, (Sighting, How)> = HashMap::new();
    let rank = |s: &Sighting, h: How| {
        let stations = ports.get(&s.port_id).map_or(0, |p| p.stations);
        (h, stations, -s.seen, s.port_id, s.vlan)
    };
    for s in all {
        if newest.get(s.mac.as_str()).is_some_and(|n| n - s.seen > TOGETHER) {
            continue;
        }
        let h = how(s, ports.get(&s.port_id));
        match out.get_mut(&s.mac) {
            Some((best, b)) if rank(s, h) < rank(best, *b) => {
                *best = s.clone();
                *b = h;
            }
            Some(_) => {}
            None => {
                out.insert(s.mac.clone(), (s.clone(), h));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: i64 = 1_800_000_000;

    /// Port 3 of host 2 is 203.
    fn on(mac: &str, port_id: i64, seen: i64) -> Sighting {
        Sighting {
            mac: mac.to_owned(),
            host_id: port_id / 100,
            port_id,
            vlan: 1,
            since: T - 1000,
            seen,
            owner: None,
        }
    }

    fn port(stations: i64) -> Port {
        Port {
            stations,
            ..Port::default()
        }
    }

    fn found(all: &[Sighting], ports: &HashMap<i64, Port>) -> Vec<(String, i64, How)> {
        let mut out: Vec<_> = place(all, ports)
            .into_iter()
            .map(|(m, (s, h))| (m, s.port_id, h))
            .collect();
        out.sort();
        out
    }

    #[test]
    fn the_closest_port_wins() {
        let mut ports = HashMap::from([(101, port(40)), (201, port(1)), (202, port(3))]);
        // Nobody says what is on 101: with so many it is a switch.
        let all = [on("a", 101, T), on("a", 201, T), on("b", 101, T)];
        assert_eq!(
            found(&all, &ports),
            [("a".into(), 201, How::Port), ("b".into(), 101, How::Switch)]
        );
        // An uplink nobody told us of has more on it than the port itself.
        let all = [on("a", 202, T), on("a", 201, T)];
        assert_eq!(found(&all, &ports), [("a".into(), 201, How::Port)]);
        // A link with few stations is a link all the same.
        ports.insert(
            203,
            Port {
                switch: true,
                ..port(1)
            },
        );
        assert_eq!(
            found(&[on("a", 203, T), on("a", 202, T)], &ports),
            [("a".into(), 202, How::Port)]
        );
        // A server with many machines on it is one all the same.
        ports.insert(
            204,
            Port {
                end: true,
                ..port(30)
            },
        );
        assert_eq!(found(&[on("a", 204, T)], &ports), [("a".into(), 204, How::Port)]);
    }

    #[test]
    fn behind_an_access_point() {
        let ap = Port {
            access_point: true,
            host_id: Some(9),
            ..port(12)
        };
        let ports = HashMap::from([(101, ap), (201, port(40))]);
        let mut itself = on("ap", 101, T);
        itself.owner = Some(9);
        let all = [on("a", 201, T), on("a", 101, T), itself];
        assert_eq!(
            found(&all, &ports),
            [("a".into(), 101, How::AccessPoint), ("ap".into(), 101, How::Port)]
        );
    }

    #[test]
    fn where_it_was_before_does_not_count() {
        let ports = HashMap::from([(101, port(1)), (201, port(5))]);
        let all = [on("a", 101, T - 3600), on("a", 201, T)];
        assert_eq!(found(&all, &ports), [("a".into(), 201, How::Port)]);
    }
}
