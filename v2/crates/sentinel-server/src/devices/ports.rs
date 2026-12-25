//! Which port of a device is which. A restart, a new module or new firmware
//! can give every port another number, so graphs and checks hold on to an
//! id of ours ([`sentinel_store::interfaces`]). A port is recognized by its
//! name, and when that changed, by its MAC address.

use std::collections::{BTreeMap, HashMap, HashSet};

use sentinel_store::StoreError;
use sentinel_store::interfaces::{self, Interface, Seen};
use sqlx::PgConnection;

/// What to do to make what is kept what the device says.
#[derive(Debug, Default, PartialEq, Eq)]
struct Plan {
    /// Lose their number.
    release: Vec<i64>,
    /// Id, position in what the device says, and whether the number is new.
    change: Vec<(i64, usize, bool)>,
    /// Positions of new ports.
    add: Vec<usize>,
    /// Ids by position; new ones are missing.
    ids: BTreeMap<usize, i64>,
}

/// Gives every port something to recognize it by: its name, its long name
/// when names repeat, or else its number.
fn keys(now: &mut [Seen]) {
    fn count(all: &[Seen], of: fn(&Seen) -> &str) -> HashMap<String, usize> {
        let mut n = HashMap::new();
        for s in all {
            *n.entry(of(s).to_owned()).or_default() += 1;
        }
        n
    }
    let (names, long) = (count(now, |s| &s.name), count(now, |s| &s.long_name));
    let mut taken: HashSet<String> = HashSet::new();
    for s in now.iter_mut() {
        let once = |n: &HashMap<String, usize>, v: &str| !v.is_empty() && n.get(v) == Some(&1);
        let mut key: String = if once(&names, &s.name) {
            s.name.clone()
        } else if once(&long, &s.long_name) {
            s.long_name.clone()
        } else {
            format!("#{}", s.if_index)
        };
        key = key.chars().take(200).collect();
        if taken.contains(&key) {
            key = format!("#{}", s.if_index);
        }
        taken.insert(key.clone());
        s.key = key;
        if s.name.is_empty() {
            s.name = s.key.clone();
        }
    }
}

/// `complete`: the device was read to the end, so what is missing is gone.
fn plan(was: &[Interface], now: &[Seen], complete: bool) -> Plan {
    let mut out = Plan::default();
    let by_key: HashMap<&str, &Interface> = was.iter().map(|w| (w.seen.key.as_str(), w)).collect();
    let mut found: HashMap<i64, usize> = HashMap::new();
    for (n, s) in now.iter().enumerate() {
        if let Some(w) = by_key.get(s.key.as_str()) {
            found.insert(w.id, n);
            out.ids.insert(n, w.id);
        }
    }
    // By MAC address only when one port has it on both sides: VLANs and
    // bundles share one.
    let mut macs: HashMap<&str, usize> = HashMap::new();
    for m in now.iter().filter_map(|s| s.mac.as_deref()) {
        *macs.entry(m).or_default() += 1;
    }
    for (n, s) in now.iter().enumerate() {
        let Some(mac) = s.mac.as_deref().filter(|m| macs.get(m) == Some(&1)) else {
            continue;
        };
        if out.ids.contains_key(&n) {
            continue;
        }
        let mut same = was.iter().filter(|w| w.seen.mac.as_deref() == Some(mac));
        if let (Some(w), None) = (same.next(), same.next())
            && !found.contains_key(&w.id)
        {
            found.insert(w.id, n);
            out.ids.insert(n, w.id);
        }
    }
    let numbers: HashSet<i64> = now.iter().map(|s| s.if_index).collect();
    for w in was {
        match found.get(&w.id) {
            Some(n) => {
                let s = &now[*n];
                let moved = w.gone || w.seen.if_index != s.if_index;
                if moved && !w.gone {
                    out.release.push(w.id);
                }
                if moved || w.seen != *s {
                    out.change.push((w.id, *n, moved));
                }
            }
            None if !w.gone && (complete || numbers.contains(&w.seen.if_index)) => out.release.push(w.id),
            None => {}
        }
    }
    out.add = (0..now.len()).filter(|n| !out.ids.contains_key(n)).collect();
    out
}

/// Keeps the ports a device has now (their `key` is filled in here).
/// Returns their ids by number. In a transaction: numbers are taken away
/// before they are given out again.
pub async fn sync(
    conn: &mut PgConnection,
    host: i64,
    mut now: Vec<Seen>,
    complete: bool,
    at: i64,
) -> Result<BTreeMap<i64, i64>, StoreError> {
    let mut numbers = HashSet::new();
    now.retain(|s| s.if_index > 0 && numbers.insert(s.if_index));
    keys(&mut now);
    let was = interfaces::list(&mut *conn, host).await?;
    if !complete {
        // What was not read is not known to have changed.
        for s in &mut now {
            if let Some(w) = was.iter().find(|w| w.seen.key == s.key) {
                s.duplex = s.duplex.take().or_else(|| w.seen.duplex.clone());
                if s.vlan.is_none() && s.tagged_vlans.is_empty() {
                    s.vlan = w.seen.vlan;
                    s.tagged_vlans.clone_from(&w.seen.tagged_vlans);
                }
            }
        }
    }
    let p = plan(&was, &now, complete);
    if !p.release.is_empty() {
        interfaces::release(&mut *conn, &p.release, at).await?;
    }
    for (id, n, moved) in &p.change {
        interfaces::change(&mut *conn, *id, &now[*n], *moved, at).await?;
    }
    let mut ids: BTreeMap<i64, i64> = p.ids.iter().map(|(n, id)| (now[*n].if_index, *id)).collect();
    for n in p.add {
        let id = interfaces::add(&mut *conn, host, &now[n], at).await?;
        ids.insert(now[n].if_index, id);
    }
    Ok(ids)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn port(if_index: i64, name: &str, mac: u8) -> Seen {
        Seen {
            name: name.to_owned(),
            long_name: format!("Port {if_index}"),
            mac: (mac > 0).then(|| format!("02:00:00:00:00:{mac:02x}")),
            if_index,
            admin_status: "up".to_owned(),
            oper_status: "up".to_owned(),
            ..Seen::default()
        }
    }

    fn kept(ports: &[(i64, Seen)]) -> Vec<Interface> {
        let mut seen: Vec<Seen> = ports.iter().map(|(_, s)| s.clone()).collect();
        keys(&mut seen);
        let with = ports.iter().zip(seen);
        with.map(|((id, _), seen)| Interface {
            id: *id,
            seen,
            ..Interface::default()
        })
        .collect()
    }

    fn planned(was: &[Interface], mut now: Vec<Seen>, complete: bool) -> Plan {
        keys(&mut now);
        plan(was, &now, complete)
    }

    #[test]
    fn numbers_move_and_ids_stay() {
        let was = kept(&[(10, port(1, "0/1", 1)), (11, port(2, "0/2", 2))]);
        assert_eq!(
            planned(&was, vec![port(1, "0/1", 1), port(2, "0/2", 2)], true).change,
            []
        );
        // Swapped by a restart.
        let p = planned(&was, vec![port(1, "0/2", 2), port(2, "0/1", 1)], true);
        assert_eq!(p.release, [10, 11]);
        assert_eq!(p.change, [(10, 1, true), (11, 0, true)]);
        assert_eq!(p.add, [0_usize; 0]);
    }

    #[test]
    fn a_new_name_is_the_same_port() {
        let was = kept(&[
            (10, port(1, "0/1", 1)),
            (11, port(2, "0/2", 2)),
            (12, port(3, "vlan1", 2)),
        ]);
        let now = vec![port(1, "Gi0/1", 1), port(2, "Gi0/2", 2), port(3, "vlan1", 2)];
        let p = planned(&was, now, true);
        assert_eq!(p.change, [(10, 0, false)]);
        assert_eq!(
            (p.release, p.add),
            (vec![11], vec![1]),
            "a shared MAC says nothing"
        );
    }

    #[test]
    fn half_a_list_makes_nothing_gone() {
        let was = kept(&[
            (10, port(1, "0/1", 1)),
            (11, port(2, "0/2", 2)),
            (12, port(3, "0/3", 3)),
        ]);
        assert_eq!(planned(&was, vec![port(1, "0/1", 1)], false).release, [0_i64; 0]);
        assert_eq!(planned(&was, vec![port(1, "0/1", 1)], true).release, [11, 12]);
        // Its number belongs to another now.
        assert_eq!(planned(&was, vec![port(3, "0/9", 9)], false).release, [12]);
        // Back again.
        let mut gone = was;
        gone[2].gone = true;
        let p = planned(&gone, vec![port(3, "0/3", 3)], false);
        assert_eq!((p.release, p.change), (vec![], vec![(12, 0, true)]));
    }

    #[test]
    fn repeated_names_are_told_apart() {
        let mut now = vec![
            port(1, "eth", 0),
            port(2, "eth", 0),
            port(3, "", 0),
            port(4, "#5", 0),
            port(5, "x", 0),
        ];
        now[1].long_name = String::new();
        now[2].long_name = String::new();
        keys(&mut now);
        let all: Vec<&str> = now.iter().map(|s| s.key.as_str()).collect();
        assert_eq!(all, ["Port 1", "#2", "#3", "#5", "x"]);
        assert_eq!(now[2].name, "#3");
    }
}
