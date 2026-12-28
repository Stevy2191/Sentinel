//! Which hosts an outage cuts off, for the first alert. Most of them were
//! not checked again by then, so this goes by how hosts are connected, not
//! by what their last check said.

use std::collections::{HashMap, HashSet};

use sentinel_store::host_parents::Link;

/// The hosts that can only be reached through `root` or others that are
/// down, as positions in `links` (one each). A host that answered since the
/// outage began (`since`, Unix seconds) is not one. Pure.
pub fn cut_off(links: &[Link], root: i64, since: i64) -> Vec<usize> {
    let mut parents: HashMap<i64, Vec<usize>> = HashMap::new();
    let mut children: HashMap<i64, Vec<i64>> = HashMap::new();
    for (i, l) in links.iter().enumerate() {
        parents.entry(l.host_id).or_default().push(i);
        children.entry(l.parent_id).or_default().push(l.host_id);
    }
    let mut gone = HashSet::from([root]);
    let mut out = Vec::new();
    let mut look = vec![root];
    while let Some(parent) = look.pop() {
        for child in children.get(&parent).into_iter().flatten() {
            if gone.contains(child) {
                continue;
            }
            let ways: Vec<(usize, &Link)> = parents
                .get(child)
                .into_iter()
                .flatten()
                .filter_map(|i| links.get(*i).map(|l| (*i, l)))
                .collect();
            let cut = ways
                .iter()
                .all(|(_, l)| l.parent_down || gone.contains(&l.parent_id));
            let Some((first, l)) = ways.first().filter(|_| cut) else {
                continue;
            };
            if l.up_at.is_some_and(|t| t >= since) {
                continue;
            }
            gone.insert(*child);
            out.push(*first);
            look.push(*child);
        }
    }
    out.sort_unstable();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(host_id: i64, parent_id: i64, parent_down: bool, up_at: Option<i64>) -> Link {
        Link {
            host_id,
            host: format!("h{host_id}"),
            folder_id: 1,
            up_at,
            parent_id,
            parent_down,
        }
    }

    fn hosts(links: &[Link], root: i64) -> Vec<i64> {
        cut_off(links, root, 100)
            .iter()
            .map(|i| links[*i].host_id)
            .collect()
    }

    #[test]
    fn follows_every_way_to_a_host() {
        let links = [
            link(2, 1, true, Some(90)),
            link(3, 2, false, Some(95)),
            // Has another way.
            link(4, 2, false, Some(90)),
            link(4, 9, false, Some(90)),
            // The other way is down as well.
            link(5, 3, false, None),
            link(5, 8, true, None),
            // Answers all the same, and what is behind it too.
            link(6, 1, true, Some(101)),
            link(7, 6, false, Some(90)),
        ];
        assert_eq!(hosts(&links, 1), [2, 3, 5]);
        assert_eq!(hosts(&links, 9), [0i64; 0]);
        assert_eq!(hosts(&links, 77), [0i64; 0]);
        // A ring ends.
        let ring = [link(2, 1, true, None), link(1, 2, false, None)];
        assert_eq!(hosts(&ring, 1), [2]);
    }
}
