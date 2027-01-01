//! What each host is reached through, from the links and from where Sentinel
//! is plugged in (phase 4, B5). Developer notes: `v2/docs/dev/connections.md`;
//! user-facing: `v2/help/parents-found-for-you.md`.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::net::{IpAddr, UdpSocket};
use std::time::Duration;

use sentinel_probes::trace::{TraceOptions, TraceReport, trace};
use sentinel_store::audit::{self, Actor, Change, ChangeAction, Origin};
use sentinel_store::found_parents::{self as store, Pair};
use sentinel_store::links_between::{self, Basis, Link};
use sentinel_store::{Store, StoreError, host_parents, hosts, virt};
use serde_json::json;
use sqlx::PgConnection;

use crate::parents::names;

/// Most ways traced in one go.
const TRACES: i64 = 8;
/// The longest one may take.
const TRACE_AT_MOST: Duration = Duration::from_secs(20);

/// What a host is reached through as far as links tell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Above {
    /// Its neighbors that are one step closer to Sentinel.
    pub parents: BTreeSet<i64>,
    /// Nothing about it hangs on a link that only one device reports or that
    /// was worked out.
    pub sure: bool,
}

/// From where everything is worked out.
#[derive(Debug, Clone, Default)]
pub struct From {
    /// What Sentinel is plugged into.
    pub place: Option<i64>,
    /// The first device of each site that no link leads to.
    pub firsts: BTreeSet<i64>,
    /// Parents that no link tells of, by host and parent: whoever is behind
    /// such a host is reached that way too.
    pub ways: Vec<(i64, i64)>,
}

impl From {
    /// Reads what is known.
    pub async fn read(conn: &mut PgConnection, place: Option<i64>) -> Result<Self, StoreError> {
        let firsts = store::firsts(conn).await?;
        let mut ways = store::all(conn).await?;
        ways.retain(|p| p.source != "links");
        Ok(Self {
            place,
            firsts,
            ways: ways.into_iter().map(|p| (p.host_id, p.parent_id)).collect(),
        })
    }

    /// Nothing can be worked out without a place to begin.
    pub fn nowhere(&self) -> bool {
        self.place.is_none() && self.firsts.is_empty()
    }
}

/// How many steps each host is from where it begins, by these links.
struct Steps {
    far: HashMap<i64, usize>,
    next_to: HashMap<i64, BTreeSet<i64>>,
    begins: BTreeSet<i64>,
}

impl Steps {
    fn count(links: &[&Link], from: &From, passing: &BTreeSet<i64>) -> Self {
        let mut out = Self {
            far: HashMap::new(),
            next_to: HashMap::new(),
            begins: BTreeSet::new(),
        };
        for l in links {
            out.next_to.entry(l.a.host_id).or_default().insert(l.b.host_id);
            out.next_to.entry(l.b.host_id).or_default().insert(l.a.host_id);
        }
        let mut ways: HashMap<i64, Vec<i64>> = HashMap::new();
        for (host, parent) in &from.ways {
            ways.entry(*parent).or_default().push(*host);
        }
        out.walk(from.place.into_iter().collect(), &ways, passing);
        // A site that can be reached from Sentinel needs no beginning.
        let firsts = from.firsts.iter().filter(|f| !out.far.contains_key(f));
        out.walk(firsts.copied().collect(), &ways, passing);
        out
    }

    fn walk(&mut self, begins: Vec<i64>, ways: &HashMap<i64, Vec<i64>>, passing: &BTreeSet<i64>) {
        let mut queue = VecDeque::new();
        for b in begins {
            self.far.insert(b, 0);
            self.begins.insert(b);
            queue.push_back(b);
        }
        while let Some(h) = queue.pop_front() {
            let d = self.far.get(&h).copied().unwrap_or_default() + 1;
            // A server with two cables is not a way to anything.
            let through = self.begins.contains(&h) || passing.contains(&h);
            let linked = self.next_to.get(&h).filter(|_| through).into_iter().flatten();
            for n in linked.chain(ways.get(&h).into_iter().flatten()) {
                if !self.far.contains_key(n) {
                    self.far.insert(*n, d);
                    queue.push_back(*n);
                }
            }
        }
    }

    /// The neighbors of a host that are one step closer.
    fn closer(&self, h: i64, passing: &BTreeSet<i64>) -> BTreeSet<i64> {
        let Some(d) = self.far.get(&h) else {
            return BTreeSet::new();
        };
        let near = self.next_to.get(&h).into_iter().flatten();
        near.filter(|n| self.begins.contains(n) || passing.contains(n))
            .filter(|n| self.far.get(n).is_some_and(|m| m + 1 == *d))
            .copied()
            .collect()
    }
}

fn there(links: &[Link]) -> Vec<&Link> {
    links.iter().filter(|l| !l.hidden && !l.faded).collect()
}

/// How many steps each host is from where it begins.
pub fn far(links: &[Link], from: &From, passing: &BTreeSet<i64>) -> HashMap<i64, usize> {
    Steps::count(&there(links), from, passing).far
}

/// What each host that the links lead to is reached through.
pub fn above(links: &[Link], from: &From, passing: &BTreeSet<i64>) -> BTreeMap<i64, Above> {
    let there = there(links);
    let firm: Vec<&Link> = there
        .iter()
        .copied()
        .filter(|l| matches!(l.basis, Basis::BothEnds | Basis::Person))
        .collect();
    let (all, sure) = (
        Steps::count(&there, from, passing),
        Steps::count(&firm, from, passing),
    );
    let mut out = BTreeMap::new();
    for h in all.far.keys().filter(|h| Some(**h) != from.place) {
        let parents = all.closer(*h, passing);
        let sure = parents == sure.closer(*h, passing);
        out.insert(*h, Above { parents, sure });
    }
    out
}

/// What is known of parents.
#[derive(Debug, Clone, Default)]
pub struct Now {
    /// Those there are.
    pub kept: Vec<Pair>,
    /// Those that wait for a person.
    pub proposed: Vec<Pair>,
    /// Those a person said no to.
    pub declined: Vec<Pair>,
}

/// What to do.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Plan {
    /// Parents to add.
    pub add: Vec<Pair>,
    /// Parents that Sentinel found and that are none any more.
    pub remove: Vec<(i64, i64)>,
    /// What has to wait for a person.
    pub propose: Vec<Pair>,
    /// What need not wait any more.
    pub unpropose: Vec<(i64, i64)>,
}

/// Whether the links say that `host` is reached through `other`.
fn through(above: &BTreeMap<i64, Above>, host: i64, other: i64) -> bool {
    let mut seen = BTreeSet::from([host]);
    let mut next = vec![host];
    while let Some(h) = next.pop() {
        for p in above.get(&h).into_iter().flat_map(|a| &a.parents) {
            if *p == other {
                return true;
            }
            if seen.insert(*p) {
                next.push(*p);
            }
        }
    }
    false
}

/// The parents of a host that were found by links which say something else
/// now: they make room for the one that a person takes.
fn outdated(above: &BTreeMap<i64, Above>, kept: &[Pair], host: i64) -> Vec<i64> {
    let Some(a) = above.get(&host) else {
        return Vec::new();
    };
    kept.iter()
        .filter(|p| p.host_id == host && p.source == "links" && !a.parents.contains(&p.parent_id))
        .map(|p| p.parent_id)
        .collect()
}

/// Decides what to do with the parents.
pub fn plan(above: &BTreeMap<i64, Above>, links: &[Link], now: &Now) -> Plan {
    let mut out = Plan::default();
    let between = |hidden: bool| -> HashSet<(i64, i64)> {
        let those = links.iter().filter(|l| l.hidden == hidden);
        those
            .flat_map(|l| [(l.a.host_id, l.b.host_id), (l.b.host_id, l.a.host_id)])
            .collect()
    };
    let (linked, hidden) = (between(false), between(true));
    let mut kept: BTreeMap<i64, Vec<&Pair>> = BTreeMap::new();
    for p in &now.kept {
        kept.entry(p.host_id).or_default().push(p);
    }
    let mut declined: BTreeMap<i64, BTreeSet<i64>> = BTreeMap::new();
    for p in &now.declined {
        declined.entry(p.host_id).or_default().insert(p.parent_id);
    }
    let own = |h: i64| {
        kept.get(&h).is_some_and(|k| {
            k.iter()
                .any(|p| matches!(p.source.as_str(), "person" | HYPERVISOR))
        })
    };

    // What was found and is not so any more. Without any way to the host that
    // is known, its link has to be gone. A guess that points elsewhere, maybe
    // for a minute, takes nothing away: the other one is proposed, and this
    // one goes when a person takes that (`outdated`).
    for p in now.kept.iter().filter(|p| p.source == "links" && !own(p.host_id)) {
        let still = match above.get(&p.host_id) {
            Some(a) => {
                let pair = (p.host_id, p.parent_id);
                let no = hidden.contains(&pair) && !linked.contains(&pair);
                a.parents.contains(&p.parent_id) || !(a.sure || no)
            }
            None => linked.contains(&(p.host_id, p.parent_id)),
        };
        if !still || through(above, p.parent_id, p.host_id) {
            out.remove.push((p.host_id, p.parent_id));
        }
    }

    let mut waits: BTreeSet<Pair> = BTreeSet::new();
    for (h, a) in above {
        if own(*h) {
            continue;
        }
        let no = declined.get(h);
        let sure = a.sure && no.is_none();
        let has = |p: i64| {
            kept.get(h)
                .is_some_and(|k| k.iter().any(|x| x.parent_id == p && x.source == "links"))
        };
        for parent in a.parents.iter().filter(|p| !has(**p)) {
            let pair = Pair {
                host_id: *h,
                parent_id: *parent,
                source: "links".to_owned(),
            };
            if sure {
                out.add.push(pair);
            } else if no.is_none_or(|n| !n.contains(parent)) {
                waits.insert(pair);
            }
        }
        if sure && !a.parents.is_empty() {
            // Links know better than a traced way.
            let traced = kept
                .get(h)
                .into_iter()
                .flatten()
                .filter(|p| p.source == "traceroute");
            out.remove.extend(traced.map(|p| (p.host_id, p.parent_id)));
        }
    }
    for p in &now.proposed {
        // A traced way counts until there are links or parents.
        let traced =
            p.source == "traceroute" && !above.contains_key(&p.host_id) && !kept.contains_key(&p.host_id);
        if !traced && !waits.contains(p) {
            out.unpropose.push((p.host_id, p.parent_id));
        }
    }
    let there: BTreeSet<&Pair> = now.proposed.iter().collect();
    out.propose = waits.into_iter().filter(|p| !there.contains(p)).collect();
    out
}

/// The address that Sentinel itself uses to reach this one.
fn own_address(to: &str) -> Option<IpAddr> {
    let to: IpAddr = to.parse().ok()?;
    let any: IpAddr = if to.is_ipv6() {
        [0_u16; 8].into()
    } else {
        [0_u8; 4].into()
    };
    // Sends nothing: it only asks for the way.
    let socket = UdpSocket::bind((any, 0)).ok()?;
    socket.connect((to, 9)).ok()?;
    let own = socket.local_addr().ok()?.ip();
    (!own.is_loopback() && !own.is_unspecified()).then_some(own)
}

/// Looks for the place of Sentinel by its own address, unless a person set
/// it. A container has an address that nobody else knows: then it stays
/// unknown.
pub async fn find_place(
    conn: &mut PgConnection,
    own: Option<IpAddr>,
    links: &[Link],
) -> Result<Option<i64>, StoreError> {
    let known = store::place(conn).await?;
    if let Some(p) = known.as_ref().filter(|p| p.found_by == "person") {
        return Ok(Some(p.host_id));
    }
    if let Some(own) = own.map(|a| a.to_string()) {
        let linked = |h: &i64| links.iter().any(|l| l.a.host_id == *h || l.b.host_id == *h);
        let found = match store::at_address(conn, &own).await?.filter(linked) {
            Some(h) => Some((h, "address")),
            None => store::plugged_into(conn, &own).await?.map(|h| (h, "mac_table")),
        };
        if let Some((h, by)) = found {
            if known.is_none_or(|p| p.host_id != h || p.found_by != by) {
                store::set_place(conn, h, by).await?;
                tracing::info!(host_id = h, found_by = by, "found where Sentinel is plugged in");
            }
            return Ok(Some(h));
        }
    }
    Ok(known.map(|p| p.host_id))
}

/// Fills parents in and brings the list of those that wait up to date.
pub async fn work_out(s: &Store, own: Option<IpAddr>, at: i64) -> Result<(), StoreError> {
    let mut tx = s.pool().begin().await?;
    host_parents::lock(&mut tx).await?;
    let links = links_between::list(&mut tx).await?;
    let place = find_place(&mut tx, own, &links).await?;
    let from = From::read(&mut tx, place).await?;
    if from.nowhere() {
        tx.commit().await?;
        return Ok(());
    }
    let passing = store::passing_on(&mut tx).await?;
    let now = Now {
        kept: store::all(&mut tx).await?,
        proposed: store::proposed(&mut tx).await?,
        declined: store::declined(&mut tx).await?,
    };
    let plan = plan(&above(&links, &from, &passing), &links, &now);
    for (h, p) in &plan.unpropose {
        store::unpropose(&mut tx, *h, *p).await?;
    }
    for p in &plan.propose {
        store::propose(&mut tx, p, at).await?;
    }
    let changed: BTreeSet<i64> = plan
        .add
        .iter()
        .map(|p| p.host_id)
        .chain(plan.remove.iter().map(|(h, _)| *h))
        .collect();
    let mut before = Vec::new();
    for h in changed {
        before.push((h, names(&mut tx, h).await?));
    }
    for (h, p) in &plan.remove {
        host_parents::remove(&mut tx, *h, *p).await?;
    }
    for p in &plan.add {
        // One that a person set can lead the other way.
        if !host_parents::is_behind(&mut tx, p.parent_id, p.host_id).await? {
            store::add(&mut tx, p).await?;
        }
    }
    record(&mut tx, before, &Actor::system("parents"), &Origin::default()).await?;
    tx.commit().await?;
    Ok(())
}

/// The source of a parent that is the node that a machine runs on.
const HYPERVISOR: &str = "hypervisor";

/// Makes the node that a machine runs on its parent, and the next one when it
/// moved: no cable says where it is. Nothing where a person set the parents.
pub async fn by_hypervisor(s: &Store) -> Result<(), StoreError> {
    let mut conn = s.pool().acquire().await?;
    if virt::misplaced(&mut conn).await?.is_empty() {
        return Ok(());
    }
    drop(conn);
    let mut tx = s.pool().begin().await?;
    host_parents::lock(&mut tx).await?;
    let mut before = Vec::new();
    for p in virt::misplaced(&mut tx).await? {
        // What its parents are behind it cannot be its parent.
        let node = match p.node_id {
            Some(n) if host_parents::is_behind(&mut tx, n, p.host_id).await? => None,
            node => node,
        };
        let have = host_parents::parents(&mut tx, p.host_id).await?;
        if node.is_none() && !have.iter().any(|h| h.source == HYPERVISOR) {
            continue;
        }
        before.push((p.host_id, names(&mut tx, p.host_id).await?));
        for h in have.iter().filter(|h| node.is_some() || h.source == HYPERVISOR) {
            host_parents::remove(&mut tx, p.host_id, h.id).await?;
        }
        if let Some(parent_id) = node {
            let pair = Pair {
                host_id: p.host_id,
                parent_id,
                source: HYPERVISOR.to_owned(),
            };
            store::add(&mut tx, &pair).await?;
            for w in store::proposed(&mut tx)
                .await?
                .iter()
                .filter(|w| w.host_id == p.host_id)
            {
                store::unpropose(&mut tx, w.host_id, w.parent_id).await?;
            }
        }
    }
    record(&mut tx, before, &Actor::system("parents"), &Origin::default()).await?;
    tx.commit().await?;
    Ok(())
}

/// Writes down whose parents changed.
pub(super) async fn record(
    conn: &mut PgConnection,
    before: Vec<(i64, Vec<String>)>,
    actor: &Actor,
    origin: &Origin,
) -> Result<(), StoreError> {
    for (h, was) in before {
        let is = names(conn, h).await?;
        let Some(row) = hosts::get(conn, h, false).await?.filter(|_| is != was) else {
            continue;
        };
        audit::record_change(
            conn,
            actor,
            origin,
            &Change {
                object_type: "host",
                object_id: &h.to_string(),
                action: ChangeAction::Update,
                before: Some(json!({"name": row.name, "parents": was})),
                after: Some(json!({"name": row.name, "parents": is})),
            },
        )
        .await?;
    }
    Ok(())
}

/// A person's answer to some that wait: `true` takes them, `false` does not
/// want them. Returns how many it was; one that does not wait any more is
/// left out.
pub async fn answer(
    s: &Store,
    pairs: &[(i64, i64)],
    yes: bool,
    actor: &Actor,
    origin: &Origin,
) -> Result<usize, StoreError> {
    let mut tx = s.pool().begin().await?;
    host_parents::lock(&mut tx).await?;
    let waiting = store::proposed(&mut tx).await?;
    let kept = store::all(&mut tx).await?;
    let place = store::place(&mut tx).await?.map(|p| p.host_id);
    let from = From::read(&mut tx, place).await?;
    let passing = store::passing_on(&mut tx).await?;
    let above = above(&links_between::list(&mut tx).await?, &from, &passing);
    let mut before: BTreeMap<i64, Vec<String>> = BTreeMap::new();
    let mut n = 0;
    for p in waiting
        .iter()
        .filter(|p| pairs.contains(&(p.host_id, p.parent_id)))
    {
        n += 1;
        store::unpropose(&mut tx, p.host_id, p.parent_id).await?;
        if !yes {
            store::decline(&mut tx, p.host_id, p.parent_id).await?;
            continue;
        }
        if let std::collections::btree_map::Entry::Vacant(e) = before.entry(p.host_id) {
            e.insert(names(&mut tx, p.host_id).await?);
        }
        if !host_parents::is_behind(&mut tx, p.parent_id, p.host_id).await? {
            store::add(&mut tx, p).await?;
            // Only for one that the links tell of: a traced way knows less.
            if p.source == "links" {
                for old in outdated(&above, &kept, p.host_id) {
                    host_parents::remove(&mut tx, p.host_id, old).await?;
                }
            }
        }
    }
    record(&mut tx, before.into_iter().collect(), actor, origin).await?;
    tx.commit().await?;
    Ok(n)
}

/// The routers on the way, the last one first.
fn routers(r: &TraceReport, to: IpAddr) -> Vec<IpAddr> {
    if !r.reached {
        return Vec::new();
    }
    let hops = r.hops.iter().rev().filter_map(|h| h.address);
    hops.filter(|a| *a != to).collect()
}

/// Traces the way to a few hosts that no link leads to, and proposes the last
/// router on it that is one of our hosts.
async fn trace_some(s: &Store, at: i64) -> Result<(), StoreError> {
    let mut conn = s.pool().acquire().await?;
    if store::place(&mut conn).await?.is_none() {
        return Ok(());
    }
    let hosts = store::to_trace(&mut conn, at, TRACES).await?;
    drop(conn);
    let mut tasks = tokio::task::JoinSet::new();
    for (id, address) in hosts {
        tasks.spawn(async move {
            let to: IpAddr = address.parse().ok()?;
            let options = TraceOptions {
                tries: 1,
                ..TraceOptions::default()
            };
            let way = tokio::time::timeout(TRACE_AT_MOST, trace(to, options)).await;
            Some((id, way.ok()?.map(|r| routers(&r, to)).unwrap_or_default()))
        });
    }
    let mut ways = Vec::new();
    while let Some(done) = tasks.join_next().await {
        ways.extend(done.ok().flatten());
    }
    for (host, way) in ways {
        propose_traced(s, host, &way, at).await?;
    }
    Ok(())
}

/// Proposes the first of these routers that is one of our hosts.
pub async fn propose_traced(s: &Store, host: i64, way: &[IpAddr], at: i64) -> Result<(), StoreError> {
    let mut tx = s.pool().begin().await?;
    host_parents::lock(&mut tx).await?;
    store::traced(&mut tx, host, at).await?;
    let declined = store::declined(&mut tx).await?;
    for a in way {
        let Some(parent) = store::at_address(&mut tx, &a.to_string()).await? else {
            continue;
        };
        let no = declined
            .iter()
            .any(|d| (d.host_id, d.parent_id) == (host, parent));
        if !no && !host_parents::is_behind(&mut tx, parent, host).await? {
            let source = "traceroute".to_owned();
            store::propose(
                &mut tx,
                &Pair {
                    host_id: host,
                    parent_id: parent,
                    source,
                },
                at,
            )
            .await?;
        }
        break;
    }
    tx.commit().await?;
    Ok(())
}

/// One round, after the links.
pub(super) async fn round(s: &Store, at: i64) -> Result<(), StoreError> {
    let mut conn = s.pool().acquire().await?;
    let own = store::an_address(&mut conn).await?.and_then(|a| own_address(&a));
    drop(conn);
    work_out(s, own, at).await?;
    trace_some(s, at).await
}

#[cfg(test)]
mod tests {
    use sentinel_store::links_between::End;

    use super::*;

    fn link(a: i64, b: i64, basis: Basis) -> Link {
        let end = |host_id| End {
            host_id,
            port_id: None,
            bundle_id: None,
        };
        Link {
            id: a * 100 + b,
            a: end(a.min(b)),
            b: end(a.max(b)),
            basis,
            sources: vec![],
            by_person: false,
            hidden: false,
            first_seen: 0,
            last_seen: None,
            unseen_since: None,
            faded: false,
        }
    }

    fn pair(host_id: i64, parent_id: i64, source: &str) -> Pair {
        Pair {
            host_id,
            parent_id,
            source: source.to_owned(),
        }
    }

    fn at(place: i64) -> From {
        From {
            place: Some(place),
            ..From::default()
        }
    }

    use Basis::{BothEnds, OneEnd, WorkedOut};

    /// Two cores, an access switch on both, a server on that and on a core.
    fn net() -> (Vec<Link>, BTreeSet<i64>) {
        let links = vec![
            link(1, 2, BothEnds),
            link(1, 3, BothEnds),
            link(2, 3, BothEnds),
            link(3, 4, BothEnds),
            link(4, 5, OneEnd),
        ];
        (links, BTreeSet::from([1, 2, 3, 4]))
    }

    fn of(a: &BTreeMap<i64, Above>, h: i64) -> (Vec<i64>, bool) {
        a.get(&h)
            .map(|a| (a.parents.iter().copied().collect(), a.sure))
            .unwrap_or_default()
    }

    #[test]
    fn a_parent_is_one_step_closer() {
        let (links, passing) = net();
        let a = above(&links, &at(1), &passing);
        assert_eq!(
            of(&a, 1),
            (vec![], false),
            "nothing is above Sentinel's own place"
        );
        assert_eq!(of(&a, 2), (vec![1], true));
        assert_eq!(of(&a, 3), (vec![1], true));
        assert_eq!(of(&a, 4), (vec![3], true));
        assert_eq!(of(&a, 5), (vec![4], false), "only one of them says so");
        // From the other end everything turns around, and 3 has two.
        let a = above(&links, &at(5), &passing);
        assert_eq!(of(&a, 1), (vec![3], false));
        let (mut links, passing) = net();
        links.push(link(4, 1, BothEnds));
        let a = above(&links, &at(3), &passing);
        assert_eq!(of(&a, 4), (vec![3], true));
        links.retain(|l| l.id != 304);
        links.push(link(2, 4, BothEnds));
        assert_eq!(of(&above(&links, &at(3), &passing), 4), (vec![1, 2], true));
    }

    #[test]
    fn a_server_with_two_cables_leads_nowhere() {
        let links = [link(1, 7, BothEnds), link(7, 2, BothEnds)];
        let a = above(&links, &at(1), &BTreeSet::from([1, 2]));
        assert_eq!(of(&a, 7), (vec![1], true));
        assert!(!a.contains_key(&2));
    }

    #[test]
    fn half_known_uplinks_are_not_sure() {
        // The second uplink of 4 is reported by one end only: with just the
        // first as a parent, an outage of that one would keep 4 quiet.
        let (mut links, passing) = net();
        links.push(link(2, 4, OneEnd));
        assert_eq!(of(&above(&links, &at(1), &passing), 4), (vec![2, 3], false));
        // Hidden and faded links do not count.
        if let Some(l) = links.last_mut() {
            l.hidden = true;
        }
        assert_eq!(of(&above(&links, &at(1), &passing), 4), (vec![3], true));
    }

    #[test]
    fn sure_ones_are_filled_in_and_others_wait() {
        let (links, passing) = net();
        let a = above(&links, &at(1), &passing);
        let p = plan(&a, &links, &Now::default());
        assert_eq!(
            p.add,
            [pair(2, 1, "links"), pair(3, 1, "links"), pair(4, 3, "links")]
        );
        assert_eq!(p.propose, [pair(5, 4, "links")]);
        // Once more: nothing to do.
        let now = Now {
            kept: p.add,
            proposed: p.propose,
            declined: vec![],
        };
        assert_eq!(plan(&a, &links, &now), Plan::default());
        // 5 was accepted.
        let mut now = now;
        now.kept.push(pair(5, 4, "links"));
        now.proposed.clear();
        assert_eq!(plan(&a, &links, &now), Plan::default());
    }

    #[test]
    fn a_site_that_no_link_leads_to_begins_at_its_first_device() {
        // 1 to 3 are where Sentinel is, 11 to 14 at another site.
        let links = [
            link(1, 2, BothEnds),
            link(11, 12, BothEnds),
            link(12, 13, BothEnds),
            link(13, 14, OneEnd),
        ];
        let passing = BTreeSet::from([1, 2, 11, 12, 13]);
        let mut from = at(1);
        assert!(!above(&links, &from, &passing).contains_key(&12));
        from.firsts.insert(11);
        let a = above(&links, &from, &passing);
        assert_eq!(of(&a, 2), (vec![1], true));
        assert_eq!(of(&a, 11), (vec![], true), "it is the first");
        assert_eq!(of(&a, 12), (vec![11], true));
        assert_eq!(of(&a, 13), (vec![12], true));
        assert_eq!(of(&a, 14), (vec![13], false));
        // The same without knowing where Sentinel is.
        from.place = None;
        assert!(!from.nowhere());
        assert_eq!(of(&above(&links, &from, &passing), 13), (vec![12], true));
        // Where a link leads to the site, that counts.
        let mut joined = links.to_vec();
        joined.push(link(2, 12, BothEnds));
        from.place = Some(1);
        let a = above(&joined, &from, &passing);
        assert_eq!(of(&a, 12), (vec![2], true));
        assert_eq!(of(&a, 11), (vec![12], true));
    }

    #[test]
    fn two_first_devices_share_what_is_between_them() {
        let links = [
            link(11, 12, BothEnds),
            link(12, 13, BothEnds),
            link(13, 14, BothEnds),
        ];
        let from = From {
            firsts: BTreeSet::from([11, 14]),
            ..From::default()
        };
        let a = above(&links, &from, &BTreeSet::from([11, 12, 13, 14]));
        assert_eq!((of(&a, 12), of(&a, 13)), ((vec![11], true), (vec![14], true)));
    }

    #[test]
    fn it_goes_on_from_a_parent_that_a_person_set() {
        let links = [link(1, 2, BothEnds), link(11, 12, BothEnds)];
        let passing = BTreeSet::from([1, 2, 11, 12]);
        let mut from = at(1);
        from.ways.push((11, 2));
        let a = above(&links, &from, &passing);
        assert_eq!(of(&a, 12), (vec![11], true));
        // A traced way to 11 stays: no link knows better.
        let now = Now {
            kept: vec![pair(2, 1, "links"), pair(11, 2, "traceroute")],
            ..Now::default()
        };
        let p = plan(&a, &links, &now);
        assert_eq!((p.add, p.remove), (vec![pair(12, 11, "links")], vec![]));
    }

    #[test]
    fn what_a_person_said_stays() {
        let (links, passing) = net();
        let a = above(&links, &at(1), &passing);
        let now = Now {
            // 4 is behind 9, says a person; 3 is not behind 1, nor is 5
            // behind 4.
            kept: vec![pair(2, 1, "links"), pair(4, 9, "person"), pair(4, 3, "links")],
            proposed: vec![pair(4, 3, "links")],
            declined: vec![pair(3, 1, ""), pair(5, 4, "")],
        };
        let p = plan(&a, &links, &now);
        assert_eq!((p.add, p.remove, p.propose), (vec![], vec![], vec![]));
        assert_eq!(p.unpropose, [(4, 3)]);
    }

    #[test]
    fn a_host_that_moves_takes_its_parent_along() {
        let links = [link(1, 2, BothEnds), link(1, 3, BothEnds), link(3, 5, BothEnds)];
        let passing = BTreeSet::from([1, 2, 3]);
        let mut now = Now {
            kept: vec![pair(2, 1, "links"), pair(3, 1, "links"), pair(5, 2, "links")],
            ..Now::default()
        };
        let p = plan(&above(&links, &at(1), &passing), &links, &now);
        assert_eq!(p.remove, [(5, 2)]);
        assert_eq!(p.add, [pair(5, 3, "links")]);
        // Its link has faded, so no way to it is known: its parent stays for
        // as long as the link is remembered.
        let mut faded = link(2, 5, OneEnd);
        faded.faded = true;
        let links = [links[0].clone(), links[1].clone(), faded];
        assert_eq!(
            plan(&above(&links, &at(1), &passing), &links, &now),
            Plan::default()
        );
        assert_eq!(
            plan(&above(&links[..2], &at(1), &passing), &links[..2], &now).remove,
            [(5, 2)]
        );
        // A traced way gives way to links that are certain.
        now.kept[1].source = "traceroute".to_owned();
        let p = plan(&above(&links, &at(1), &passing), &links, &now);
        assert_eq!((p.add, p.remove), (vec![pair(3, 1, "links")], vec![(3, 1)]));
    }

    #[test]
    fn a_guess_takes_no_parent_away() {
        // 5 was accepted behind 2. A MAC table points to 3 for a moment.
        let mut links = vec![link(1, 2, BothEnds), link(1, 3, BothEnds), link(3, 5, WorkedOut)];
        let passing = BTreeSet::from([1, 2, 3, 5]);
        let mut now = Now {
            kept: vec![pair(2, 1, "links"), pair(3, 1, "links"), pair(5, 2, "links")],
            ..Now::default()
        };
        let a = above(&links, &at(1), &passing);
        let p = plan(&a, &links, &now);
        assert_eq!((&p.add, &p.remove), (&vec![], &vec![]));
        assert_eq!(p.propose, [pair(5, 3, "links")]);
        // Whoever takes that one means it instead of the old one.
        assert_eq!(outdated(&a, &now.kept, 5), [2]);
        assert!(outdated(&a, &now.kept, 3).is_empty());
        // It points back: nothing is left of it.
        now.proposed = p.propose;
        links[2] = link(2, 5, WorkedOut);
        let p = plan(&above(&links, &at(1), &passing), &links, &now);
        assert_eq!((p.add, p.remove, p.propose), (vec![], vec![], vec![]));
        assert_eq!(p.unpropose, [(5, 3)]);
        now.proposed.clear();
        // A person hid the link to 2.
        links[2].hidden = true;
        links.push(link(3, 5, WorkedOut));
        let p = plan(&above(&links, &at(1), &passing), &links, &now);
        assert_eq!(p.remove, [(5, 2)]);
        // Seen from the other end, 2 is behind 5: it cannot be its parent too.
        let turned = [link(2, 5, WorkedOut)];
        let p = plan(&above(&turned, &at(5), &passing), &turned, &now);
        assert!(p.remove.contains(&(5, 2)));
        let turned = [link(1, 5, WorkedOut), link(2, 5, WorkedOut)];
        let p = plan(&above(&turned, &at(1), &passing), &turned, &now);
        assert!(p.remove.contains(&(5, 2)));
    }

    #[test]
    fn the_way_back_from_a_trace() {
        let hop = |number, a: Option<[u8; 4]>| sentinel_probes::trace::Hop {
            number,
            address: a.map(IpAddr::from),
            times_ms: vec![],
        };
        let to = IpAddr::from([10, 20, 9, 9]);
        let mut r = TraceReport {
            hops: vec![
                hop(1, Some([10, 20, 0, 1])),
                hop(2, None),
                hop(3, Some([10, 20, 9, 1])),
                hop(4, Some([10, 20, 9, 9])),
            ],
            reached: true,
        };
        assert_eq!(
            routers(&r, to),
            [IpAddr::from([10, 20, 9, 1]), IpAddr::from([10, 20, 0, 1])]
        );
        r.reached = false;
        assert!(routers(&r, to).is_empty());
    }
}
