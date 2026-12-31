//! VPN tunnels as links between sites (phase 4, B4). What the firewalls tell
//! is read in `devices::tunnels`. Developer notes: `v2/docs/dev/network-map.md`.

use sentinel_store::tunnels::Between;
use sha2::{Digest, Sha256};

/// Tunnels have ids from here on: they are no cables.
const TUNNEL: i64 = 1 << 42;

/// A tunnel between two hosts, `a` with the lower id.
#[derive(Debug, Clone, PartialEq)]
pub struct Tunnel {
    /// The same as long as it has its name.
    pub id: i64,
    /// One end.
    pub a: i64,
    /// Its name there, when that end tells of it.
    pub name_a: Option<String>,
    /// The other end.
    pub b: i64,
    /// Its name there.
    pub name_b: Option<String>,
    /// Both ends tell of it.
    pub both: bool,
    /// `None` when it is down and nobody wants to know: a tunnel can be meant
    /// to be down.
    pub up: Option<bool>,
    /// Bits per second from `a` to `b`.
    pub forward_bps: Option<f64>,
    /// Bits per second from `b` to `a`.
    pub back_bps: Option<f64>,
    /// When it was read (Unix seconds).
    pub at: i64,
}

/// One for each tunnel, also when both ends tell of it.
pub fn paired(mut told: Vec<Between>) -> Vec<Tunnel> {
    told.sort_by(|x, y| (x.host_id, &x.tunnel).cmp(&(y.host_id, &y.tunnel)));
    let mut out = Vec::new();
    while !told.is_empty() {
        let one = told.remove(0);
        // Two tunnels between the same devices differ in an address.
        let mirror = |t: &Between| {
            t.host_id == one.peer_id
                && t.peer_id == one.host_id
                && t.local.as_ref().is_none_or(|l| *l == one.gateway)
                && one.local.as_ref().is_none_or(|l| *l == t.gateway)
        };
        let other = told.iter().position(mirror).map(|i| told.remove(i));
        out.push(tunnel(one, other));
    }
    out
}

fn tunnel(one: Between, other: Option<Between>) -> Tunnel {
    let both = other.is_some();
    let word = |t: &Between| match t.word.as_str() {
        "Down" => t.watched.then_some(false),
        _ => Some(true),
    };
    let state = other.as_ref().map(word);
    let up = match (word(&one), state) {
        (Some(false), _) | (_, Some(Some(false))) => Some(false),
        (None, _) | (_, Some(None)) => None,
        _ => Some(true),
    };
    let mut hash = Sha256::new();
    hash.update(one.host_id.to_be_bytes());
    hash.update(one.peer_id.to_be_bytes());
    hash.update(one.tunnel.as_bytes());
    let part = hash
        .finalize()
        .iter()
        .take(5)
        .fold(0_i64, |n, b| n << 8 | i64::from(*b));
    let far = other.as_ref();
    let mut out = Tunnel {
        id: TUNNEL + part,
        a: one.host_id,
        b: one.peer_id,
        both,
        up,
        // What one end sends is what the other gets.
        forward_bps: one.bps_out.or(far.and_then(|t| t.bps_in)),
        back_bps: one.bps_in.or(far.and_then(|t| t.bps_out)),
        at: far.map_or(one.at, |t| t.at.max(one.at)),
        name_a: Some(one.tunnel),
        name_b: other.map(|t| t.tunnel),
    };
    if out.a > out.b {
        std::mem::swap(&mut out.a, &mut out.b);
        std::mem::swap(&mut out.name_a, &mut out.name_b);
        std::mem::swap(&mut out.forward_bps, &mut out.back_bps);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn told(host_id: i64, peer_id: i64, tunnel: &str, (local, gateway): (&str, &str), word: &str) -> Between {
        Between {
            host_id,
            tunnel: tunnel.to_owned(),
            peer_id,
            gateway: gateway.to_owned(),
            local: Some(local.to_owned()),
            word: word.to_owned(),
            at: 100 + host_id,
            bps_in: Some(host_id as f64),
            bps_out: None,
            watched: false,
        }
    }

    #[test]
    fn both_ends_are_one_tunnel() {
        let (here, there) = (("198.51.100.1", "203.0.113.1"), ("203.0.113.1", "198.51.100.1"));
        let all = paired(vec![
            told(2, 1, "to-main", there, "Up"),
            told(1, 2, "to-annex", here, "Up"),
        ]);
        assert_eq!(all.len(), 1);
        let t = &all[0];
        assert_eq!((t.a, t.b, t.both, t.up, t.at), (1, 2, true, Some(true), 102));
        assert_eq!(
            (t.name_a.as_deref(), t.name_b.as_deref()),
            (Some("to-annex"), Some("to-main"))
        );
        assert_eq!((t.forward_bps, t.back_bps), (Some(2.0), Some(1.0)));
    }

    #[test]
    fn two_lines_are_two_tunnels() {
        let all = paired(vec![
            told(1, 2, "one", ("198.51.100.1", "203.0.113.1"), "Up"),
            told(1, 2, "two", ("198.51.100.9", "203.0.113.1"), "Up"),
            told(2, 1, "back-two", ("203.0.113.1", "198.51.100.9"), "Up"),
        ]);
        let names: Vec<_> = all
            .iter()
            .map(|t| (t.name_a.as_deref(), t.name_b.as_deref()))
            .collect();
        assert_eq!(names, [(Some("one"), None), (Some("two"), Some("back-two"))]);
    }

    #[test]
    fn a_tunnel_that_nobody_watches_is_not_down() {
        let one = told(9, 1, "spare", ("203.0.113.1", "198.51.100.1"), "Down");
        let t = &paired(vec![one.clone()])[0];
        assert_eq!((t.up, t.both, t.a, t.name_a.as_deref()), (None, false, 1, None));
        assert_eq!((t.forward_bps, t.back_bps), (Some(9.0), None));
        let watched = Between { watched: true, ..one };
        assert_eq!(paired(vec![watched])[0].up, Some(false));
        let partly = told(
            9,
            1,
            "x",
            ("203.0.113.1", "198.51.100.1"),
            "Up, but not for phones (10.20.44.0/24)",
        );
        assert_eq!(paired(vec![partly])[0].up, Some(true));
    }
}
