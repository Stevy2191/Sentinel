//! From what devices say to one list of links. No database here.
//! Developer notes: `v2/docs/dev/connections.md`.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use sentinel_store::links_between::{Basis, End, Link, Said, Spotted};

const CDP: &str = "cdp";

/// A link nobody reports any more fades after this many seconds,
const FADES: i64 = 24 * 3600;
/// and is gone after this many.
const GONE: i64 = 7 * FADES;
/// With more stations than this on a port there is a switch behind it.
pub const FEW: i64 = 8;

/// Who has only one cable hears one device over CDP. With this many on a port
/// there is a switch in between that passes CDP on, and none of them has to be
/// the one at the other end.
pub const CROWD: usize = 3;

/// What devices say.
#[derive(Debug, Clone, Default)]
pub struct Known {
    /// What each hears from its neighbors.
    pub said: Vec<Said>,
    /// Where switches have our hosts in their MAC tables.
    pub spotted: Vec<Spotted>,
    /// The hosts that cannot be asked right now.
    pub unreadable: HashSet<i64>,
    /// The bundle of each port that is in one.
    pub bundles: HashMap<i64, i64>,
    /// The access points. What is on their cable is the rest of the network.
    pub access_points: HashSet<i64>,
}

impl Known {
    /// The ports on which a crowd is heard over CDP.
    fn crowded(&self) -> HashSet<i64> {
        let mut heard: HashMap<i64, usize> = HashMap::new();
        for p in self
            .said
            .iter()
            .filter(|s| s.protocol == CDP)
            .filter_map(|s| s.port_id)
        {
            *heard.entry(p).or_default() += 1;
        }
        heard
            .into_iter()
            .filter(|(_, n)| *n >= CROWD)
            .map(|(p, _)| p)
            .collect()
    }

    /// Takes out what CDP says through a switch in between: nobody knows from
    /// it which cable there is.
    fn split(&self) -> (Known, Vec<Said>) {
        let crowded = self.crowded();
        let through = |s: &Said| {
            s.protocol == CDP
                && [s.port_id, s.peer_port_id]
                    .into_iter()
                    .flatten()
                    .any(|p| crowded.contains(&p))
        };
        let (passed, said) = self.said.iter().cloned().partition(through);
        (Known { said, ..self.clone() }, passed)
    }
}

/// What to do to the links that are kept.
#[derive(Debug, Clone, Default)]
pub struct Change {
    /// New ones (without an id) and those that are different now.
    pub save: Vec<Link>,
    /// The ids of those that are gone.
    pub gone: Vec<i64>,
}

/// A cable as one device tells it, or as two do.
#[derive(Debug, Clone)]
struct Cable {
    /// The lower host first.
    hosts: (i64, i64),
    ports: (Option<i64>, Option<i64>),
    basis: Basis,
    sources: BTreeSet<String>,
    first_seen: i64,
    last_seen: i64,
    /// One of those who say so can be asked right now.
    current: bool,
}

impl Cable {
    fn port(&self, first: bool) -> Option<i64> {
        if first { self.ports.0 } else { self.ports.1 }
    }

    /// Takes in another account of the same cable.
    fn add(&mut self, o: &Cable, bundles: &HashMap<i64, i64>) {
        self.ports.0 = better(self.ports.0, o.ports.0, bundles);
        self.ports.1 = better(self.ports.1, o.ports.1, bundles);
        self.sources.extend(o.sources.iter().cloned());
        self.first_seen = self.first_seen.min(o.first_seen);
        self.last_seen = self.last_seen.max(o.last_seen);
        self.current |= o.current;
    }
}

/// Two names for one port: the same one, or a bundle and a port in it.
fn same(p: i64, q: i64, bundles: &HashMap<i64, i64>) -> bool {
    p == q || bundles.get(&p) == Some(&q) || bundles.get(&q) == Some(&p)
}

/// They can be one port, as far as is known.
fn agree(p: Option<i64>, q: Option<i64>, bundles: &HashMap<i64, i64>) -> bool {
    match (p, q) {
        (Some(p), Some(q)) => same(p, q, bundles),
        _ => true,
    }
}

/// The one that says more: a port in a bundle rather than the bundle.
fn better(p: Option<i64>, q: Option<i64>, bundles: &HashMap<i64, i64>) -> Option<i64> {
    match (p, q) {
        (Some(p), Some(q)) if bundles.get(&q) == Some(&p) => Some(q),
        (None, q) => q,
        _ => p,
    }
}

/// How well two accounts of a cable between the same hosts fit: `None` when
/// they cannot be the same one.
fn fit(
    a: (Option<i64>, Option<i64>),
    b: (Option<i64>, Option<i64>),
    bundles: &HashMap<i64, i64>,
) -> Option<u8> {
    if !agree(a.0, b.0, bundles) || !agree(a.1, b.1, bundles) {
        return None;
    }
    let known = |p: Option<i64>, q: Option<i64>| u8::from(p.is_some() && q.is_some());
    Some(known(a.0, b.0) + known(a.1, b.1))
}

/// What one device says of one other: a cable for each port of its own.
fn one_side(all: &[(bool, Cable)], first: bool, bundles: &HashMap<i64, i64>) -> Vec<Cable> {
    let mut mine: Vec<Cable> = all
        .iter()
        .filter(|(f, _)| *f == first)
        .map(|(_, c)| c.clone())
        .collect();
    // Ports in bundles first, then others, then those without a port.
    mine.sort_by_key(|c| match c.port(first) {
        Some(p) if bundles.contains_key(&p) => 0,
        Some(_) => 1,
        None => 2,
    });
    let mut out: Vec<Cable> = Vec::new();
    for c in mine {
        let own = c.port(first);
        match out.iter_mut().find(|o| agree(o.port(first), own, bundles)) {
            Some(o) => o.add(&c, bundles),
            None => out.push(c),
        }
    }
    out
}

/// The cables between two hosts from what each says.
fn between(all: &[(bool, Cable)], bundles: &HashMap<i64, i64>) -> Vec<Cable> {
    let mut a = one_side(all, true, bundles);
    let mut b = one_side(all, false, bundles);
    let mut out = Vec::new();
    let both = |x: &Cable, y: &Cable| Cable {
        // Each knows its own port best.
        ports: (
            better(x.ports.0.or(y.ports.0), y.ports.0, bundles),
            better(y.ports.1.or(x.ports.1), x.ports.1, bundles),
        ),
        basis: Basis::BothEnds,
        ..{
            let mut c = x.clone();
            c.add(y, bundles);
            c
        }
    };
    // First those that name a port of the other on which it hears this one.
    for strict in [2, 1] {
        a.retain(|x| {
            let named = |y: &Cable| {
                let hits = u8::from(x.ports.1.zip(y.ports.1).is_some_and(|(p, q)| same(p, q, bundles)))
                    + u8::from(x.ports.0.zip(y.ports.0).is_some_and(|(p, q)| same(p, q, bundles)));
                hits >= strict
            };
            let Some(i) = b.iter().position(named) else {
                return true;
            };
            out.push(both(x, &b.remove(i)));
            false
        });
    }
    // Then what is left, when there is only one way to put it together.
    if let ([x], [y]) = (&a[..], &b[..])
        && fit(x.ports, y.ports, bundles).is_some()
    {
        out.push(both(x, y));
        return out;
    }
    // Several cables, and nobody can say which is which: as many as the one
    // that counts more, without a guess at the other end.
    let half = |c: &Cable| c.ports.0.is_none() || c.ports.1.is_none();
    if !a.is_empty() && !b.is_empty() && a.iter().chain(&b).all(half) {
        let (n, m) = (a.len(), b.len());
        let mut more = if n >= m { a } else { b };
        if n == m {
            more.iter_mut().for_each(|c| c.basis = Basis::BothEnds);
        }
        out.extend(more);
        return out;
    }
    out.extend(a);
    out.extend(b);
    out
}

/// The cables that neighbors tell of.
fn from_neighbors(k: &Known) -> Vec<Cable> {
    let mut pairs: BTreeMap<(i64, i64), Vec<(bool, Cable)>> = BTreeMap::new();
    for s in &k.said {
        let Some(peer) = s.peer_id.filter(|p| *p != s.host_id) else {
            continue;
        };
        let first = s.host_id < peer;
        let (hosts, ports) = if first {
            ((s.host_id, peer), (s.port_id, s.peer_port_id))
        } else {
            ((peer, s.host_id), (s.peer_port_id, s.port_id))
        };
        let c = Cable {
            hosts,
            ports,
            basis: Basis::OneEnd,
            sources: BTreeSet::from([s.protocol.clone()]),
            first_seen: s.first_seen,
            last_seen: s.last_seen,
            current: !k.unreadable.contains(&s.host_id),
        };
        pairs.entry(hosts).or_default().push((first, c));
    }
    let mut all: Vec<Cable> = pairs.values().flat_map(|p| between(p, &k.bundles)).collect();
    // What only a device says that is down now is over when its port, or the
    // other's, is in use for something else.
    let used: HashMap<i64, (i64, i64)> = all
        .iter()
        .filter(|c| c.current)
        .flat_map(|c| [(c.ports.0, c.hosts), (c.ports.1, c.hosts)])
        .filter_map(|(p, h)| Some((p?, h)))
        .collect();
    all.retain(|c| {
        c.current
            || ![c.ports.0, c.ports.1]
                .into_iter()
                .flatten()
                .any(|p| used.get(&p).is_some_and(|h| *h != c.hosts))
    });
    all
}

/// Which hosts are connected in some way.
#[derive(Default)]
struct Groups(HashMap<i64, i64>);

impl Groups {
    fn of(&self, mut h: i64) -> i64 {
        while let Some(next) = self.0.get(&h) {
            h = *next;
        }
        h
    }

    /// Joins two, and says whether they were apart.
    fn join(&mut self, a: i64, b: i64) -> bool {
        let (a, b) = (self.of(a), self.of(b));
        if a != b {
            self.0.insert(a, b);
        }
        a != b
    }
}

/// Where hosts must be that nobody hears: on the port with the fewest others,
/// among those that lead to nothing we know.
fn guesses(k: &Known, passed: &[Said], taken: &HashSet<i64>, groups: &mut Groups) -> Vec<Cable> {
    // A server or a phone does not lead on: others can be on its port, such as
    // the virtual servers that run on it.
    let end = |s: &&Said| matches!(s.kind.as_str(), "server" | "phone" | "other");
    let ends: HashSet<i64> = k.said.iter().filter(end).filter_map(|s| s.port_id).collect();
    // Anything else that is there has the station behind it, also when it is
    // not one of our hosts.
    let more = k.said.iter().filter(|s| !end(s)).filter_map(|s| s.port_id);
    let leads_on: HashSet<i64> = taken.difference(&ends).copied().chain(more).collect();
    let on = |p: i64| leads_on.contains(&p) || k.bundles.get(&p).is_some_and(|b| leads_on.contains(b));
    let mut places: BTreeMap<i64, Vec<&Spotted>> = BTreeMap::new();
    for s in k
        .spotted
        .iter()
        .filter(|s| !k.access_points.contains(&s.on_host_id))
    {
        places.entry(s.host_id).or_default().push(s);
    }
    let sees = |who: i64, whom: i64| -> Option<i64> {
        let mut ports = places.get(&whom)?.iter().filter(|s| s.on_host_id == who);
        let one = ports.next()?;
        ports.next().is_none().then_some(one.on_port_id)
    };
    // The port of a switch behind which it hears others through this one: they
    // are on this one too.
    let hears_through = |who: i64, whom: i64| -> Option<i64> {
        let there = |peer: i64| {
            let on = places.get(&peer).into_iter().flatten();
            on.clone().any(|s| s.on_host_id == whom)
        };
        let ports: BTreeSet<i64> = passed
            .iter()
            .filter(|s| s.host_id == who && s.peer_id.is_some_and(there))
            .filter_map(|s| s.port_id)
            .collect();
        ports.first().copied().filter(|_| ports.len() == 1)
    };
    let mut found: Vec<(&Spotted, Option<i64>)> = Vec::new();
    for (host, all) in &places {
        let mut free: Vec<&&Spotted> = all.iter().filter(|s| !on(s.on_port_id)).collect();
        free.sort_by_key(|s| s.stations);
        let Some(best) = free.first() else { continue };
        if free.get(1).is_some_and(|next| next.stations == best.stations) {
            continue;
        }
        let back = sees(*host, best.on_host_id).or_else(|| hears_through(*host, best.on_host_id));
        // A port with many stations leads to a switch, and this is one only
        // when it has the other in its own table.
        if best.stations > FEW && back.is_none() {
            continue;
        }
        found.push((best, back));
    }
    found.sort_by_key(|(s, _)| (s.stations, s.host_id));
    found
        .into_iter()
        .filter(|(s, _)| groups.join(s.host_id, s.on_host_id))
        .map(|(s, back)| {
            let first = s.host_id < s.on_host_id;
            Cable {
                hosts: (s.host_id.min(s.on_host_id), s.host_id.max(s.on_host_id)),
                ports: if first {
                    (back, Some(s.on_port_id))
                } else {
                    (Some(s.on_port_id), back)
                },
                basis: Basis::WorkedOut,
                sources: BTreeSet::from(["mac_table".to_owned()]),
                first_seen: s.last_seen,
                last_seen: s.last_seen,
                current: true,
            }
        })
        .collect()
}

fn hosts(l: &Link) -> (i64, i64) {
    (l.a.host_id, l.b.host_id)
}

fn ports(l: &Link) -> (Option<i64>, Option<i64>) {
    (l.a.port_id, l.b.port_id)
}

/// Finds the kept link that each cable is: the best fit first.
fn pair_up(kept: &[Link], cables: &[Cable], bundles: &HashMap<i64, i64>) -> HashMap<usize, usize> {
    let mut fits: Vec<(u8, usize, usize)> = Vec::new();
    let mut by_hosts: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for (i, l) in kept.iter().enumerate() {
        by_hosts.entry(hosts(l)).or_default().push(i);
    }
    for (c, cable) in cables.iter().enumerate() {
        for i in by_hosts.get(&cable.hosts).into_iter().flatten() {
            if let Some(n) = fit(ports(&kept[*i]), cable.ports, bundles) {
                fits.push((n, *i, c));
            }
        }
    }
    fits.sort_by_key(|(n, i, c)| (std::cmp::Reverse(*n), *i, *c));
    let mut out = HashMap::new();
    let mut taken = HashSet::new();
    for (_, i, c) in fits {
        if !out.contains_key(&i) && taken.insert(c) {
            out.insert(i, c);
        }
    }
    out
}

/// A kept link with what is said of it now.
fn renewed(l: &Link, c: &Cable, k: &Known, used: &HashMap<i64, usize>, me: usize) -> Link {
    let mut n = l.clone();
    // A port that was known stays known, unless it is in another cable now.
    let port = |old: Option<i64>, new: Option<i64>| {
        let free = old.filter(|p| used.get(p).is_none_or(|c| *c == me));
        if new.is_some() {
            better(new, free, &k.bundles)
        } else {
            free
        }
    };
    n.a.port_id = port(l.a.port_id, c.ports.0);
    n.b.port_id = port(l.b.port_id, c.ports.1);
    // One that is down does not say so any more: that takes nothing away.
    let quiet = k.unreadable.contains(&l.a.host_id) || k.unreadable.contains(&l.b.host_id);
    n.basis = if l.by_person {
        if c.basis == Basis::BothEnds {
            c.basis
        } else {
            Basis::Person
        }
    } else if quiet {
        c.basis.min(l.basis)
    } else {
        c.basis
    };
    n.sources = c.sources.iter().cloned().collect();
    if l.by_person {
        n.sources.push("person".to_owned());
        n.sources.sort();
    }
    n.last_seen = Some(l.last_seen.unwrap_or(c.last_seen).max(c.last_seen));
    n.unseen_since = None;
    n.faded = false;
    n
}

/// A kept link that nobody speaks of; `None` when it is gone.
fn unseen(l: &Link, k: &Known, at: i64) -> Option<Link> {
    let mut n = l.clone();
    if l.by_person {
        n.basis = Basis::Person;
        n.sources = vec!["person".to_owned()];
        n.unseen_since = None;
        n.faded = false;
        return Some(n);
    }
    if k.unreadable.contains(&l.a.host_id) || k.unreadable.contains(&l.b.host_id) {
        n.unseen_since = None;
        return Some(n);
    }
    let since = l.unseen_since.unwrap_or(at);
    n.unseen_since = Some(since);
    n.faded = l.faded || at - since >= FADES;
    (at - since < GONE).then_some(n)
}

/// One device said so of its neighbor, and says now that the neighbor on that
/// port is none of our hosts: it was taken for the wrong one, or another
/// device is there.
fn mistaken(l: &Link, k: &Known) -> bool {
    let of = |p: Option<i64>| {
        let on = k.said.iter().filter(move |s| p.is_some() && s.port_id == p);
        let mut on = on.filter(|s| !k.unreadable.contains(&s.host_id)).peekable();
        on.peek().is_some() && on.all(|s| s.peer_id.is_none())
    };
    !l.by_person
        && l.basis == Basis::OneEnd
        && !only_cdp(l.sources.iter())
        && (of(l.a.port_id) || of(l.b.port_id))
}

/// A kept link that was a mistake: nothing goes by it any more, but it is
/// remembered for as long as others that are not seen.
fn doubted(l: &Link, at: i64) -> Option<Link> {
    let since = l.unseen_since.unwrap_or(at);
    (at - since < GONE).then(|| Link {
        unseen_since: Some(since),
        faded: true,
        ..l.clone()
    })
}

/// In which of these each port is.
fn in_use(cables: &[Cable]) -> HashMap<i64, usize> {
    let of = |(i, c): (usize, &Cable)| [c.ports.0, c.ports.1].into_iter().flatten().map(move |p| (p, i));
    cables.iter().enumerate().flat_map(of).collect()
}

/// The cables that are in no kept link yet, as new ones.
fn fresh(cables: &[Cable], known: &HashMap<usize, usize>, bundles: &HashMap<i64, i64>) -> Vec<Link> {
    let known: HashSet<usize> = known.values().copied().collect();
    let end = |host_id, port_id: Option<i64>| End {
        host_id,
        port_id,
        bundle_id: port_id.and_then(|p| bundles.get(&p).copied()),
    };
    cables
        .iter()
        .enumerate()
        .filter(|(i, _)| !known.contains(i))
        .map(|(_, c)| Link {
            id: 0,
            a: end(c.hosts.0, c.ports.0),
            b: end(c.hosts.1, c.ports.1),
            basis: c.basis,
            sources: c.sources.iter().cloned().collect(),
            by_person: false,
            hidden: false,
            first_seen: c.first_seen,
            last_seen: Some(c.last_seen),
            unseen_since: None,
            faded: false,
        })
        .collect()
}

fn only_cdp<'a>(mut sources: impl Iterator<Item = &'a String>) -> bool {
    sources.all(|s| s == CDP)
}

/// Works out the links again.
pub fn work_out(kept: &[Link], k: &Known, at: i64) -> Change {
    let mut gone: Vec<i64> = Vec::new();
    let crowded = k.crowded();
    let (k, passed) = k.split();
    let k = &k;

    // First what devices and people say.
    let mut said = from_neighbors(k);
    // CDP alone can come through a switch in between; a person knows better.
    let drawn: HashMap<i64, (i64, i64)> = kept
        .iter()
        .filter(|l| l.by_person)
        .flat_map(|l| [(l.a.port_id, hosts(l)), (l.b.port_id, hosts(l))])
        .filter_map(|(p, h)| Some((p?, h)))
        .collect();
    let overruled = |ends: (Option<i64>, Option<i64>), of: (i64, i64)| {
        let mut ends = [ends.0, ends.1].into_iter().flatten();
        ends.any(|p| drawn.get(&p).is_some_and(|h| *h != of))
    };
    said.retain(|c| c.basis != Basis::OneEnd || !only_cdp(c.sources.iter()) || !overruled(c.ports, c.hosts));
    let (pairs, used) = (pair_up(kept, &said, &k.bundles), in_use(&said));
    let mut now = fresh(&said, &pairs, &k.bundles);
    let mut open: Vec<Link> = Vec::new();
    let mut heard_through: Vec<Link> = Vec::new();
    let mut doubts: Vec<Link> = Vec::new();
    for (i, l) in kept.iter().enumerate() {
        let quiet = k.unreadable.contains(&l.a.host_id) || k.unreadable.contains(&l.b.host_id);
        let elsewhere = [l.a.port_id, l.b.port_id]
            .into_iter()
            .flatten()
            .any(|p| used.contains_key(&p));
        // It was only heard through a switch in between.
        let mut ends = [l.a.port_id, l.b.port_id].into_iter().flatten();
        let passed_on = only_cdp(l.sources.iter())
            && (ends.any(|p| crowded.contains(&p))
                || (l.basis == Basis::OneEnd && overruled(ports(l), hosts(l))));
        if let Some(c) = pairs.get(&i) {
            now.push(renewed(l, &said[*c], k, &used, *c));
        } else if passed_on && !l.by_person {
            heard_through.push(l.clone());
        } else if elsewhere && !l.by_person {
            // Its port is in use for something else: that cable was moved.
            gone.push(l.id);
        } else if mistaken(l, k) {
            match doubted(l, at) {
                Some(n) => doubts.push(n),
                None => gone.push(l.id),
            }
        } else if l.by_person || (quiet && l.basis != Basis::WorkedOut) {
            now.extend(unseen(l, k, at));
        } else {
            open.push(l.clone());
        }
    }

    // Then, for what is not connected yet, what MAC tables tell.
    let mut groups = Groups::default();
    let mut taken: HashSet<i64> = HashSet::new();
    for l in &now {
        groups.join(l.a.host_id, l.b.host_id);
        taken.extend([l.a.port_id, l.b.port_id].into_iter().flatten());
    }
    let mut new = guesses(k, &passed, &taken, &mut groups);
    // What came through a switch that nobody knows is better than nothing.
    let mut late = from_neighbors(&Known {
        said: passed,
        ..k.clone()
    });
    late.retain(|c| !overruled(c.ports, c.hosts) && groups.join(c.hosts.0, c.hosts.1));
    new.extend(late);
    open.extend(heard_through.iter().cloned());
    let (pairs, used) = (pair_up(&open, &new, &k.bundles), in_use(&new));
    now.extend(fresh(&new, &pairs, &k.bundles));
    for (i, l) in open.iter().enumerate() {
        let connected = groups.of(l.a.host_id) == groups.of(l.b.host_id);
        if let Some(c) = pairs.get(&i) {
            now.push(renewed(l, &new[*c], k, &used, *c));
        } else if (l.basis == Basis::WorkedOut || heard_through.iter().any(|h| h.id == l.id)) && connected {
            // Something better is known of these two.
            gone.push(l.id);
        } else {
            match unseen(l, k, at) {
                Some(n) => now.push(n),
                None => gone.push(l.id),
            }
        }
    }

    now.extend(doubts);
    let before: HashMap<i64, &Link> = kept.iter().map(|l| (l.id, l)).collect();
    now.retain(|l| before.get(&l.id).is_none_or(|b| *b != l));
    Change { save: now, gone }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: i64 = 1_800_000_000;
    const HOUR: i64 = 3600;

    /// Port 3 of host 2 is 203.
    fn said(port: i64, peer: i64, peer_port: Option<i64>) -> Said {
        Said {
            host_id: port / 100,
            port_id: Some(port),
            protocol: "lldp".to_owned(),
            kind: "switch".to_owned(),
            peer_id: Some(peer),
            peer_port_id: peer_port,
            first_seen: T,
            last_seen: T,
        }
    }

    fn on(host: i64, port: i64, stations: i64) -> Spotted {
        Spotted {
            host_id: host,
            on_host_id: port / 100,
            on_port_id: port,
            stations,
            last_seen: T,
        }
    }

    fn heard(said: Vec<Said>) -> Known {
        Known {
            said,
            ..Known::default()
        }
    }

    /// What is kept after that, with ids for the new ones.
    fn after(kept: &[Link], k: &Known, at: i64) -> Vec<Link> {
        let change = work_out(kept, k, at);
        let mut all: BTreeMap<i64, Link> = kept.iter().map(|l| (l.id, l.clone())).collect();
        all.retain(|id, _| !change.gone.contains(id));
        let mut next = kept.iter().map(|l| l.id).max().unwrap_or(0);
        for mut l in change.save {
            if l.id == 0 {
                next += 1;
                l.id = next;
            }
            all.insert(l.id, l);
        }
        all.into_values().collect()
    }

    fn show(all: &[Link]) -> Vec<String> {
        let end = |e: &End| e.port_id.map_or(format!("{}??", e.host_id), |p| p.to_string());
        let mut out: Vec<String> = all
            .iter()
            .map(|l| {
                let faded = if l.faded { " faded" } else { "" };
                format!("{}-{} {}{faded}", end(&l.a), end(&l.b), l.basis.as_str())
            })
            .collect();
        out.sort();
        out
    }

    fn found(k: &Known) -> Vec<String> {
        show(&after(&[], k, T))
    }

    #[test]
    fn one_end_and_both_ends() {
        assert_eq!(found(&heard(vec![said(201, 1, Some(105))])), ["105-201 one_end"]);
        let both = heard(vec![said(105, 2, Some(201)), said(201, 1, Some(105))]);
        assert_eq!(found(&both), ["105-201 both_ends"]);
        // Neither knows the other's port, or only one does.
        assert_eq!(
            found(&heard(vec![said(105, 2, None), said(201, 1, None)])),
            ["105-201 both_ends"]
        );
        assert_eq!(
            found(&heard(vec![said(105, 2, None), said(201, 1, Some(105))])),
            ["105-201 both_ends"]
        );
        // LLDP and CDP are two accounts of one cable.
        let cdp = Said {
            protocol: "cdp".to_owned(),
            peer_port_id: None,
            ..said(105, 2, None)
        };
        let all = after(&[], &heard(vec![cdp, said(105, 2, Some(201))]), T);
        assert_eq!(show(&all), ["105-201 one_end"]);
        assert_eq!(all[0].sources, ["cdp", "lldp"]);
    }

    #[test]
    fn neighbors_that_are_no_host_are_no_link() {
        let mut other = said(105, 2, None);
        other.peer_id = None;
        assert!(found(&heard(vec![other, said(106, 1, None)])).is_empty());
    }

    #[test]
    fn several_cables() {
        let k = heard(vec![
            said(101, 2, Some(201)),
            said(102, 2, Some(202)),
            said(201, 1, Some(101)),
            said(202, 1, Some(102)),
        ]);
        assert_eq!(found(&k), ["101-201 both_ends", "102-202 both_ends"]);
        // Nobody can say which is which: no guess.
        let k = heard(vec![
            said(101, 2, None),
            said(102, 2, None),
            said(201, 1, None),
            said(202, 1, None),
        ]);
        assert_eq!(found(&k), ["101-2?? both_ends", "102-2?? both_ends"]);
        // Each tells of another one.
        let k = heard(vec![said(101, 2, Some(201)), said(202, 1, Some(102))]);
        assert_eq!(found(&k), ["101-201 one_end", "102-202 one_end"]);
    }

    #[test]
    fn a_bundle_is_its_ports() {
        let mut k = heard(vec![
            said(101, 2, Some(290)),
            said(102, 2, Some(290)),
            said(190, 2, Some(290)),
            said(201, 1, Some(101)),
            said(202, 1, Some(102)),
        ]);
        k.bundles = HashMap::from([(101, 190), (102, 190), (201, 290), (202, 290)]);
        let all = after(&[], &k, T);
        assert_eq!(show(&all), ["101-201 both_ends", "102-202 both_ends"]);
        assert_eq!((all[0].a.bundle_id, all[0].b.bundle_id), (Some(190), Some(290)));
        assert!(
            work_out(&all, &k, T).save.is_empty(),
            "nothing new, nothing to write"
        );
    }

    #[test]
    fn a_link_keeps_its_id_and_its_ports() {
        let mut kept = after(&[], &heard(vec![said(105, 2, None)]), T);
        kept[0].hidden = true;
        let both = heard(vec![said(105, 2, Some(201)), said(201, 1, None)]);
        let kept = after(&kept, &both, T + 60);
        assert_eq!(show(&kept), ["105-201 both_ends"]);
        assert!(kept[0].hidden && kept[0].id == 1);
        // Less is said again: the port stays known.
        let kept = after(&kept, &heard(vec![said(105, 2, None)]), T + 120);
        assert_eq!(show(&kept), ["105-201 one_end"]);
        // Moved to another port of the same switch: the old one is gone.
        let kept = after(&kept, &heard(vec![said(105, 2, Some(207))]), T + 180);
        assert_eq!(show(&kept), ["105-207 one_end"]);
        assert_eq!(kept[0].id, 2);
    }

    #[test]
    fn unseen_links_fade_and_go() {
        let kept = after(&[], &heard(vec![said(105, 2, Some(201))]), T);
        let none = Known::default();
        let kept = after(&kept, &none, T + HOUR);
        assert_eq!(show(&after(&kept, &none, T + 24 * HOUR)), ["105-201 one_end"]);
        let faded = after(&kept, &none, T + 25 * HOUR);
        assert_eq!(show(&faded), ["105-201 one_end faded"]);
        assert!(after(&faded, &none, T + (7 * 24 + 1) * HOUR).is_empty());
        // Seen again.
        let again = after(&faded, &heard(vec![said(105, 2, Some(201))]), T + 26 * HOUR);
        assert_eq!(show(&again), ["105-201 one_end"]);

        // With one of them down nothing can be said: it stays, for weeks, and
        // has its whole week when that one is back.
        let down = Known {
            unreadable: HashSet::from([2]),
            ..Known::default()
        };
        let kept = after(&kept, &down, T + 2 * HOUR);
        let kept = after(&kept, &down, T + 1000 * HOUR);
        assert_eq!(show(&kept), ["105-201 one_end"]);
        let kept = after(&kept, &none, T + 1001 * HOUR);
        assert_eq!(show(&after(&kept, &none, T + 1002 * HOUR)), ["105-201 one_end"]);
    }

    #[test]
    fn a_link_to_the_wrong_host_fades_at_once() {
        let kept = after(&[], &heard(vec![said(105, 2, Some(201))]), T);
        // The one on that port is none of ours. Nor does it matter that 2 is
        // down.
        let stranger = Said {
            peer_id: None,
            ..said(105, 2, None)
        };
        let mut k = heard(vec![stranger]);
        k.unreadable = HashSet::from([2]);
        let faded = after(&kept, &k, T + HOUR);
        assert_eq!(show(&faded), ["105-201 one_end faded"]);
        assert!(after(&faded, &k, T + (7 * 24 + 1) * HOUR).is_empty());
        // It is that one after all.
        let again = after(&faded, &heard(vec![said(105, 2, Some(201))]), T + 2 * HOUR);
        assert_eq!(show(&again), ["105-201 one_end"]);
        // What a device said that cannot be asked now takes nothing away, and
        // nor does it from what a person drew.
        k.unreadable = HashSet::from([1]);
        assert_eq!(show(&after(&kept, &k, T + HOUR)), ["105-201 one_end"]);
        let mut drawn = kept;
        drawn[0].by_person = true;
        k.unreadable.clear();
        assert_eq!(show(&after(&drawn, &k, T + HOUR)), ["105-201 person"]);
    }

    #[test]
    fn a_device_that_is_down_keeps_what_it_said() {
        let both = heard(vec![said(105, 2, Some(201)), said(201, 1, Some(105))]);
        let kept = after(&[], &both, T);
        // 2 is down, and 1 does not hear it any more.
        let mut k = heard(vec![said(201, 1, Some(105))]);
        k.unreadable = HashSet::from([2]);
        let kept = after(&kept, &k, T + HOUR);
        assert_eq!(show(&kept), ["105-201 both_ends"]);
        // Its cable is in another switch now.
        k.said.push(said(105, 3, Some(301)));
        assert_eq!(show(&after(&kept, &k, T + 2 * HOUR)), ["105-301 one_end"]);
    }

    #[test]
    fn a_persons_link_stays() {
        let end = |host_id, port_id| End {
            host_id,
            port_id,
            bundle_id: None,
        };
        let drawn = Link {
            id: 1,
            a: end(1, Some(105)),
            b: end(2, None),
            basis: Basis::Person,
            sources: vec!["person".to_owned()],
            by_person: true,
            hidden: false,
            first_seen: T,
            last_seen: None,
            unseen_since: None,
            faded: false,
        };
        let kept = [drawn];
        assert!(
            work_out(&kept, &Known::default(), T + 1000 * HOUR)
                .save
                .is_empty()
        );
        let seen = after(&kept, &heard(vec![said(105, 2, Some(201))]), T);
        assert_eq!(show(&seen), ["105-201 person"]);
        assert_eq!(seen[0].sources, ["lldp", "person"]);
        let alone = after(&seen, &Known::default(), T + 1000 * HOUR);
        assert_eq!(alone[0].sources, ["person"]);
        assert!(!alone[0].faded);
    }

    fn spots(spotted: Vec<Spotted>) -> Known {
        Known {
            spotted,
            ..Known::default()
        }
    }

    #[test]
    fn what_nobody_hears_is_where_the_fewest_are() {
        // Three switches in a row that do not say a word, and a server.
        let k = spots(vec![
            on(1, 201, 5),
            on(1, 301, 9),
            on(2, 103, 12),
            on(2, 301, 9),
            on(3, 203, 6),
            on(3, 103, 12),
            on(9, 305, 1),
            on(9, 203, 6),
            on(9, 103, 12),
        ]);
        assert_eq!(
            found(&k),
            ["103-201 worked_out", "203-301 worked_out", "305-9?? worked_out"]
        );
        // As many on both: nobody knows.
        assert!(found(&spots(vec![on(9, 101, 2), on(9, 201, 2)])).is_empty());
        // Many on the port, and the host is no switch: there is one between.
        assert!(found(&spots(vec![on(9, 101, 20)])).is_empty());
    }

    #[test]
    fn guesses_leave_out_what_is_known() {
        // Port 105 leads to switch 2, which does not have host 9.
        let mut k = heard(vec![said(105, 2, Some(201))]);
        k.spotted = vec![on(9, 105, 1), on(2, 105, 1)];
        assert_eq!(found(&k), ["105-201 one_end"]);
        // Switch 2 has it.
        k.spotted.push(on(9, 207, 1));
        assert_eq!(found(&k), ["105-201 one_end", "207-9?? worked_out"]);
        // There is a switch on that port that is not one of ours.
        let mut other = said(207, 0, None);
        other.peer_id = None;
        k.said.push(other.clone());
        assert_eq!(found(&k), ["105-201 one_end"]);
        // A phone lets a computer through.
        k.said.pop();
        other.kind = "phone".to_owned();
        k.said.push(other);
        assert_eq!(found(&k).len(), 2);
    }

    fn cdp(port: i64, peer: Option<i64>, peer_port: Option<i64>, kind: &str) -> Said {
        Said {
            protocol: "cdp".to_owned(),
            kind: kind.to_owned(),
            peer_id: peer,
            ..said(port, 0, peer_port)
        }
    }

    /// Switches 1 and 2 are both on switch 3, on 345 and 346. It passes CDP
    /// on and hears nobody itself.
    fn a_switch_in_between() -> Known {
        let mut k = heard(vec![cdp(224, Some(1), Some(109), "switch")]);
        for port in [109, 224] {
            k.said.extend((0..12).map(|_| cdp(port, None, None, "phone")));
        }
        k.spotted = vec![on(3, 109, 1), on(1, 345, 4), on(2, 346, 20)];
        k
    }

    #[test]
    fn cdp_through_a_switch_is_no_cable() {
        let k = a_switch_in_between();
        assert_eq!(found(&k), ["109-345 worked_out", "224-346 worked_out"]);
        // What was taken for a cable before is gone at once.
        let alone = heard(vec![cdp(224, Some(1), Some(109), "switch")]);
        let before = after(&[], &alone, T);
        assert_eq!(show(&before), ["109-224 one_end"]);
        let now = after(&before, &k, T + 60);
        assert_eq!(show(&now), ["109-345 worked_out", "224-346 worked_out"]);
        assert!(work_out(&now, &k, T + 120).save.is_empty());
        // Nobody knows the switch in between: they are connected somehow.
        let unknown = Known {
            spotted: Vec::new(),
            ..k.clone()
        };
        let kept = after(&[], &unknown, T);
        assert_eq!(show(&kept), ["109-224 one_end"]);
        assert!(work_out(&kept, &unknown, T + 60).save.is_empty());
        // LLDP is never passed on, so that one is there.
        let mut both = k;
        both.said.push(said(224, 1, Some(109)));
        assert!(found(&both).contains(&"109-224 one_end".to_owned()));
    }

    #[test]
    fn a_drawn_cable_ends_what_only_cdp_says() {
        let k = heard(vec![cdp(224, Some(1), Some(109), "switch")]);
        let mut kept = after(&[], &k, T);
        let mut drawn = kept[0].clone();
        (drawn.id, drawn.by_person, drawn.basis) = (9, true, Basis::Person);
        drawn.a = End {
            host_id: 2,
            port_id: Some(224),
            bundle_id: None,
        };
        drawn.b = End {
            host_id: 3,
            port_id: Some(346),
            bundle_id: None,
        };
        drawn.sources = vec!["person".to_owned()];
        kept.push(drawn);
        // Switch 1 is only connected to the others by what CDP says.
        let now = after(&kept, &k, T + 60);
        assert!(show(&now).contains(&"224-346 person".to_owned()));
        assert!(
            !work_out(&kept[1..], &k, T)
                .save
                .iter()
                .any(|l| l.basis == Basis::OneEnd)
        );
    }

    #[test]
    fn nothing_hangs_on_the_cable_of_an_access_point() {
        let mut k = spots(vec![on(1, 501, 2), on(1, 305, 9)]);
        k.access_points = HashSet::from([5]);
        k.spotted.push(on(3, 101, 4));
        assert_eq!(found(&k), ["101-305 worked_out"]);
    }

    #[test]
    fn virtual_servers_are_on_the_port_of_their_server() {
        // The server says what it is; its virtual ones do not.
        let mut server = said(103, 4, None);
        server.kind = "server".to_owned();
        let mut k = heard(vec![server]);
        k.spotted = vec![on(4, 103, 3), on(5, 103, 3), on(6, 103, 3)];
        let all = ["103-4?? one_end", "103-5?? worked_out", "103-6?? worked_out"];
        assert_eq!(found(&k), all);
        // The same when the server is not in Sentinel.
        k.said[0].peer_id = None;
        assert_eq!(found(&k)[1..], all[1..]);
        // Next to a switch they can be anywhere behind it.
        k.said.push(said(103, 7, None));
        assert_eq!(found(&k), ["103-7?? one_end"]);
    }

    #[test]
    fn a_guess_gives_way() {
        let guess = after(&[], &spots(vec![on(9, 105, 1)]), T);
        assert_eq!(show(&guess), ["105-9?? worked_out"]);
        // The device says it itself: the same link, for certain.
        let sure = after(&guess, &heard(vec![said(901, 1, Some(105))]), T);
        assert_eq!(show(&sure), ["105-901 one_end"]);
        assert_eq!(sure[0].id, guess[0].id);
        // It is quiet again, and still on that port.
        let still = after(&sure, &spots(vec![on(9, 105, 1)]), T);
        assert_eq!(show(&still), ["105-901 worked_out"]);
        // It moved to another switch, which is connected to the first.
        let mut k = heard(vec![said(101, 2, Some(201))]);
        k.spotted = vec![on(9, 101, 1), on(9, 207, 1)];
        assert_eq!(
            show(&after(&guess, &k, T)),
            ["101-201 one_end", "207-9?? worked_out"]
        );
    }
}
