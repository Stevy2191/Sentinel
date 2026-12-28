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
use sentinel_store::{Store, StoreError, host_parents, hosts};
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

/// How many steps each host is from the place, by these links.
fn steps(
    links: &[&Link],
    place: i64,
    passing: &BTreeSet<i64>,
) -> (HashMap<i64, usize>, HashMap<i64, BTreeSet<i64>>) {
    let mut next_to: HashMap<i64, BTreeSet<i64>> = HashMap::new();
    for l in links {
        next_to.entry(l.a.host_id).or_default().insert(l.b.host_id);
        next_to.entry(l.b.host_id).or_default().insert(l.a.host_id);
    }
    let mut far = HashMap::from([(place, 0)]);
    let mut queue = VecDeque::from([place]);
    while let Some(h) = queue.pop_front() {
        // A server with two cables is not a way to anything.
        if h != place && !passing.contains(&h) {
            continue;
        }
        let d = far.get(&h).copied().unwrap_or_default() + 1;
        for n in next_to.get(&h).into_iter().flatten() {
            if !far.contains_key(n) {
                far.insert(*n, d);
                queue.push_back(*n);
            }
        }
    }
    (far, next_to)
}

/// What each host that the links lead to is reached through.
pub fn above(links: &[Link], place: i64, passing: &BTreeSet<i64>) -> BTreeMap<i64, Above> {
    let there: Vec<&Link> = links.iter().filter(|l| !l.hidden && !l.faded).collect();
    let firm: Vec<&Link> = there
        .iter()
        .copied()
        .filter(|l| matches!(l.basis, Basis::BothEnds | Basis::Person))
        .collect();
    let closer =
        |(far, next_to): &(HashMap<i64, usize>, HashMap<i64, BTreeSet<i64>>), h: i64| -> BTreeSet<i64> {
            let Some(d) = far.get(&h) else {
                return BTreeSet::new();
            };
            next_to
                .get(&h)
                .into_iter()
                .flatten()
                .filter(|n| (**n == place || passing.contains(n)) && far.get(n).is_some_and(|m| m + 1 == *d))
                .copied()
                .collect()
        };
    let (all, sure) = (steps(&there, place, passing), steps(&firm, place, passing));
    let mut out = BTreeMap::new();
    for h in all.0.keys().filter(|h| **h != place) {
        let parents = closer(&all, *h);
        let sure = parents == closer(&sure, *h);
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

/// Decides what to do with the parents.
pub fn plan(above: &BTreeMap<i64, Above>, links: &[Link], now: &Now) -> Plan {
    let mut out = Plan::default();
    let linked: HashSet<(i64, i64)> = links
        .iter()
        .filter(|l| !l.hidden)
        .flat_map(|l| [(l.a.host_id, l.b.host_id), (l.b.host_id, l.a.host_id)])
        .collect();
    let mut kept: BTreeMap<i64, Vec<&Pair>> = BTreeMap::new();
    for p in &now.kept {
        kept.entry(p.host_id).or_default().push(p);
    }
    let mut declined: BTreeMap<i64, BTreeSet<i64>> = BTreeMap::new();
    for p in &now.declined {
        declined.entry(p.host_id).or_default().insert(p.parent_id);
    }
    let own = |h: i64| {
        kept.get(&h)
            .is_some_and(|k| k.iter().any(|p| p.source == "person"))
    };

    // What was found and is not so any more. Without any way to the host that
    // is known, its link has to be gone.
    for p in now.kept.iter().filter(|p| p.source == "links" && !own(p.host_id)) {
        let still = match above.get(&p.host_id) {
            Some(a) => a.parents.contains(&p.parent_id),
            None => linked.contains(&(p.host_id, p.parent_id)),
        };
        if !still {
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
        if sure {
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
    let Some(place) = find_place(&mut tx, own, &links).await? else {
        tx.commit().await?;
        return Ok(());
    };
    let passing = store::passing_on(&mut tx).await?;
    let now = Now {
        kept: store::all(&mut tx).await?,
        proposed: store::proposed(&mut tx).await?,
        declined: store::declined(&mut tx).await?,
    };
    let plan = plan(&above(&links, place, &passing), &links, &now);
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

/// Writes down whose parents changed.
async fn record(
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
        let a = above(&links, 1, &passing);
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
        let a = above(&links, 5, &passing);
        assert_eq!(of(&a, 1), (vec![3], false));
        let (mut links, passing) = net();
        links.push(link(4, 1, BothEnds));
        let a = above(&links, 3, &passing);
        assert_eq!(of(&a, 4), (vec![3], true));
        links.retain(|l| l.id != 304);
        links.push(link(2, 4, BothEnds));
        assert_eq!(of(&above(&links, 3, &passing), 4), (vec![1, 2], true));
    }

    #[test]
    fn a_server_with_two_cables_leads_nowhere() {
        let links = [link(1, 7, BothEnds), link(7, 2, BothEnds)];
        let a = above(&links, 1, &BTreeSet::from([1, 2]));
        assert_eq!(of(&a, 7), (vec![1], true));
        assert!(!a.contains_key(&2));
    }

    #[test]
    fn half_known_uplinks_are_not_sure() {
        // The second uplink of 4 is reported by one end only: with just the
        // first as a parent, an outage of that one would keep 4 quiet.
        let (mut links, passing) = net();
        links.push(link(2, 4, OneEnd));
        assert_eq!(of(&above(&links, 1, &passing), 4), (vec![2, 3], false));
        // Hidden and faded links do not count.
        if let Some(l) = links.last_mut() {
            l.hidden = true;
        }
        assert_eq!(of(&above(&links, 1, &passing), 4), (vec![3], true));
    }

    #[test]
    fn sure_ones_are_filled_in_and_others_wait() {
        let (links, passing) = net();
        let a = above(&links, 1, &passing);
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
    fn what_a_person_said_stays() {
        let (links, passing) = net();
        let a = above(&links, 1, &passing);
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
        let links = [link(1, 2, BothEnds), link(1, 3, BothEnds), link(3, 5, WorkedOut)];
        let passing = BTreeSet::from([1, 2, 3]);
        let mut now = Now {
            kept: vec![pair(2, 1, "links"), pair(3, 1, "links"), pair(5, 2, "links")],
            ..Now::default()
        };
        let p = plan(&above(&links, 1, &passing), &links, &now);
        assert_eq!(p.remove, [(5, 2)]);
        assert_eq!(p.propose, [pair(5, 3, "links")]);
        // Its link has faded, so no way to it is known: its parent stays for
        // as long as the link is remembered.
        let mut faded = link(2, 5, OneEnd);
        faded.faded = true;
        let links = [links[0].clone(), links[1].clone(), faded];
        assert_eq!(plan(&above(&links, 1, &passing), &links, &now), Plan::default());
        assert_eq!(
            plan(&above(&links[..2], 1, &passing), &links[..2], &now).remove,
            [(5, 2)]
        );
        // A traced way gives way to links that are certain.
        now.kept[1].source = "traceroute".to_owned();
        let p = plan(&above(&links, 1, &passing), &links, &now);
        assert_eq!((p.add, p.remove), (vec![pair(3, 1, "links")], vec![(3, 1)]));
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
