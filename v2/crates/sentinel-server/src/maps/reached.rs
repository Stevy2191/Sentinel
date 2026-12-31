//! What a host is reached through, where nobody has seen how: a line of its
//! own on the network map, until a link is seen or drawn. Developer notes:
//! `v2/docs/dev/network-map.md`.

use std::collections::{HashMap, HashSet};

use sentinel_store::found_parents::Pair;
use sha2::{Digest, Sha256};

use super::World;

/// Such lines have ids from here on: they are no cables, and nobody drew them.
const REACHED: i64 = 1 << 43;

/// The same as long as the host is reached through this one.
pub fn id(r: &Pair) -> i64 {
    let mut hash = Sha256::new();
    hash.update(r.host_id.to_be_bytes());
    hash.update(r.parent_id.to_be_bytes());
    let part = hash
        .finalize()
        .iter()
        .take(5)
        .fold(0_i64, |n, b| n << 8 | i64::from(*b));
    REACHED + part
}

impl World {
    /// The hosts on a map whose way to a parent on it is not known, as id,
    /// host and parent.
    pub fn unseen_ways(&self, on: impl Fn(i64) -> bool) -> Vec<(i64, i64, i64)> {
        // Links of layer 3 have no cables to miss.
        if self.routing.is_some() {
            return Vec::new();
        }
        // Hidden ones too: a line in place of what somebody hid is no help.
        let links = self.links.iter().map(|l| (l.a.host_id, l.b.host_id));
        let seen: Vec<(i64, i64)> = links.chain(self.concealed.iter().copied()).collect();
        missing(&self.reached, &seen)
            .filter(|r| on(r.host_id) && on(r.parent_id))
            .map(|r| (id(r), r.host_id, r.parent_id))
            .collect()
    }
}

/// Those without a way over links from the host to its parent. A way over
/// another parent of it does not count: with two uplinks, one that was seen
/// says nothing about the other.
fn missing<'a>(reached: &'a [Pair], links: &[(i64, i64)]) -> impl Iterator<Item = &'a Pair> {
    let mut near: HashMap<i64, Vec<i64>> = HashMap::new();
    for (a, b) in links {
        near.entry(*a).or_default().push(*b);
        near.entry(*b).or_default().push(*a);
    }
    let mut parents: HashMap<i64, HashSet<i64>> = HashMap::new();
    for r in reached {
        parents.entry(r.host_id).or_default().insert(r.parent_id);
    }
    reached.iter().filter(move |r| {
        let others = &parents[&r.host_id];
        let mut been = HashSet::from([r.host_id]);
        let mut next = vec![r.host_id];
        while let Some(at) = next.pop() {
            for to in near.get(&at).into_iter().flatten() {
                if *to == r.parent_id {
                    return false;
                }
                if !others.contains(to) && been.insert(*to) {
                    next.push(*to);
                }
            }
        }
        true
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ways(reached: &[(i64, i64)], links: &[(i64, i64)]) -> Vec<(i64, i64)> {
        let reached: Vec<Pair> = reached
            .iter()
            .map(|(host_id, parent_id)| Pair {
                host_id: *host_id,
                parent_id: *parent_id,
                source: "person".to_owned(),
            })
            .collect();
        missing(&reached, links)
            .map(|r| (r.host_id, r.parent_id))
            .collect()
    }

    #[test]
    fn only_what_no_link_explains_is_missing() {
        // 1 is the firewall, 2 the switch behind it, 3 one behind that.
        let chain = [(2, 1), (3, 2)];
        assert_eq!(ways(&chain, &[]), chain);
        assert_eq!(ways(&chain, &[(1, 2)]), [(3, 2)]);
        assert_eq!(ways(&chain, &[(1, 2), (2, 3)]), []);
        // Somebody left out the switch in between, which has its links.
        assert_eq!(ways(&[(3, 1)], &[(1, 2), (2, 3)]), []);
    }

    #[test]
    fn a_second_uplink_is_missing_on_its_own() {
        // 1 and 2 are linked, and 3 hangs from both.
        assert_eq!(ways(&[(3, 1), (3, 2)], &[(1, 2), (1, 3)]), [(3, 2)]);
    }
}
