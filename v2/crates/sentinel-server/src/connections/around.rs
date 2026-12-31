//! How a device is connected: which of its neighbors it is reached through
//! and which are behind it, proposed to a person who adds it or looks at it,
//! and what that person says. Developer notes: `v2/docs/dev/connections.md`;
//! user-facing: `v2/help/parents-found-for-you.md`.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use sentinel_store::audit::{self, Actor, AuditEvent, Origin, Outcome};
use sentinel_store::found_parents::{self as store, Pair};
use sentinel_store::links_between::{self, Basis, End, Link};
use sentinel_store::neighbors::{self as heard, Heard};
use sentinel_store::{Store, StoreError, host_parents, hosts, interfaces};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::PgConnection;
use utoipa::ToSchema;

use super::parents::{self, From};
use crate::access::Scope;
use crate::devices::neighbors::{self, short};
use crate::parents::{ParentError, names};

/// Most neighbors in one answer.
pub const MOST: usize = 1_000;

/// Where a neighbor is, seen from the device.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    /// The device is reached through it.
    Through,
    /// It is behind the device.
    Behind,
    /// Neither.
    Neither,
}

/// A neighbor of a device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct Near {
    /// The host in Sentinel that it is; null when it is none yet.
    pub host_id: Option<i64>,
    /// Its name.
    pub name: String,
    /// `switch`, `router`, `access_point`, `phone`, `server` or `other`.
    pub kind: String,
    /// Its address, when it is no host yet.
    pub address: Option<String>,
    /// The ports of the device it is on, by name.
    pub ports: Vec<String>,
    /// Where it is; null when Sentinel cannot tell.
    pub side: Option<Side>,
    /// That is how it is set. Otherwise it is a proposal.
    pub set: bool,
}

/// How a device is connected.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, ToSchema)]
pub struct Around {
    /// It is the first device at its site, says a person.
    pub first: bool,
    /// Its neighbors, those that are hosts in Sentinel first. One that the
    /// caller may not see is not there.
    pub near: Vec<Near>,
}

/// Where a person says a neighbor is.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct Placed {
    /// The neighbor.
    pub host_id: i64,
    /// Where it is.
    pub side: Side,
}

/// What a person says of a device. Neighbors that are left out stay as they
/// are.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct AroundRequest {
    /// It is the first device at its site. Left out, that stays as it is.
    #[serde(default)]
    pub first: Option<bool>,
    /// Its neighbors (at most 1,000).
    pub near: Vec<Placed>,
}

/// The device that is asked about.
#[derive(Debug, Clone, Copy)]
struct Itself {
    /// Its steps from where Sentinel begins, when that is known.
    far: Option<usize>,
    /// Others can be behind it: no access point, server or printer.
    leads: bool,
    first: bool,
}

/// Where each of these neighbors seems to be. For each: its steps, and
/// whether others can be behind it.
fn guess(it: Itself, near: &[(Option<usize>, bool)]) -> Vec<Option<Side>> {
    let closest = near
        .iter()
        .filter(|(_, leads)| *leads)
        .filter_map(|(d, _)| *d)
        .min();
    let one = |(far, leads): &(Option<usize>, bool)| {
        if it.first {
            return Some(Side::Behind);
        }
        if !*leads {
            return Some(if it.leads { Side::Behind } else { Side::Neither });
        }
        if !it.leads {
            return Some(Side::Through);
        }
        // Without its own steps: one more than the closest of them.
        let own = it.far.or(closest.map(|c| c + 1))?;
        Some(match far {
            Some(d) if d + 1 == own => Side::Through,
            Some(d) if *d <= own => Side::Neither,
            _ => Side::Behind,
        })
    };
    near.iter().map(one).collect()
}

/// Others can be behind one of this kind. `passing`: it is a host of ours, and
/// a network device or not.
fn leads(kind: &str, passing: Option<bool>) -> bool {
    !matches!(kind, "access_point" | "phone" | "server")
        && passing.unwrap_or(matches!(kind, "switch" | "router"))
}

/// What is known of how all hosts are reached.
struct World {
    from: From,
    links: Vec<Link>,
    passing: BTreeSet<i64>,
    kept: Vec<Pair>,
}

impl World {
    async fn read(conn: &mut PgConnection) -> Result<Self, StoreError> {
        let place = store::place(conn).await?.map(|p| p.host_id);
        Ok(Self {
            from: From::read(conn, place).await?,
            links: links_between::list(conn).await?,
            passing: store::passing_on(conn).await?,
            kept: store::all(conn).await?,
        })
    }

    fn far(&self) -> HashMap<i64, usize> {
        parents::far(&self.links, &self.from, &self.passing)
    }

    /// The same, also from the hosts that others are behind while nobody
    /// said what those are behind. Good enough to propose, not to fill in.
    fn far_by_guess(&self) -> HashMap<i64, usize> {
        let children: BTreeSet<i64> = self.kept.iter().map(|p| p.host_id).collect();
        let tops = self.kept.iter().map(|p| p.parent_id);
        let mut from = self.from.clone();
        from.firsts.extend(tops.filter(|p| !children.contains(p)));
        parents::far(&self.links, &from, &self.passing)
    }

    fn parents(&self, host: i64) -> BTreeSet<i64> {
        let of = self.kept.iter().filter(|p| p.host_id == host);
        of.map(|p| p.parent_id).collect()
    }
}

/// Puts what is said twice, over LLDP and CDP or on two ports, together.
fn put(out: &mut Vec<Near>, n: Near, port: Option<String>) {
    let same = |o: &&mut Near| match (o.host_id, n.host_id) {
        (Some(a), Some(b)) => a == b,
        (None, None) => {
            let bare = short(&n.name);
            !bare.is_empty()
                && short(&o.name) == bare
                && (o.address == n.address || n.address.is_none() || o.address.is_none())
        }
        _ => false,
    };
    let at = match out.iter_mut().find(same) {
        Some(o) => {
            o.address = o.address.take().or(n.address);
            o
        }
        None => {
            out.push(n);
            let Some(last) = out.last_mut() else { return };
            last
        }
    };
    if let Some(p) = port.filter(|p| !p.is_empty() && !at.ports.contains(p)) {
        at.ports.push(p);
    }
}

/// Fills in where they seem to be.
fn place(near: &mut [Near], it: Itself, far: &HashMap<i64, usize>, passing: &BTreeSet<i64>) {
    let facts: Vec<(Option<usize>, bool)> = near
        .iter()
        .map(|n| {
            let id = n.host_id;
            let d = id.and_then(|id| far.get(&id).copied());
            (d, leads(&n.kind, id.map(|id| passing.contains(&id))))
        })
        .collect();
    for ((n, side), (_, leads)) in near.iter_mut().zip(guess(it, &facts)).zip(facts) {
        // What it is behind is asked once it is a host.
        let unknown = n.host_id.is_none() && leads && !it.first;
        n.side = side.filter(|_| !unknown);
    }
}

/// Hosts first: what the device is reached through, then what nobody can tell.
fn sort(near: &mut [Near]) {
    let order = |n: &Near| match n.side {
        Some(Side::Through) => 0,
        None => 1,
        _ => 2,
    };
    near.sort_by(|a, b| {
        (a.host_id.is_none(), order(a))
            .cmp(&(b.host_id.is_none(), order(b)))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
}

/// It could be added: it has an address, and it is no phone.
fn addable(n: &Near) -> bool {
    n.host_id.is_some() || (n.address.is_some() && n.kind != "phone")
}

/// What a device that is no host yet hears, with the names of its ports, and
/// where that seems to be.
pub async fn of_new(
    conn: &mut PgConnection,
    scope: &Scope,
    all: Vec<Heard>,
    ports: &BTreeMap<i64, String>,
    leads_on: bool,
) -> Result<Vec<Near>, StoreError> {
    let [chassis, macs, addresses, called] = neighbors::clues(&all);
    // No host has the number 0.
    let ours = heard::candidates(
        &mut *conn,
        0,
        &chassis,
        &macs,
        &addresses,
        &called,
        crate::triggers::now(),
    )
    .await?;
    let mut out = Vec::new();
    for h in all {
        let host_id = neighbors::host_of(&h, &ours);
        let mut name = if h.name.is_empty() { h.key } else { h.name };
        if let Some(id) = host_id {
            match hosts::get(&mut *conn, id, false).await? {
                Some(host) if scope.sees_folder(host.folder_id) => name = host.name,
                _ => continue,
            }
        }
        let port = h.interface_id.and_then(|p| ports.get(&p).cloned());
        let n = Near {
            host_id,
            name,
            kind: h.kind,
            address: h.address.filter(|_| host_id.is_none()),
            ports: Vec::new(),
            side: None,
            set: false,
        };
        put(&mut out, n, port);
    }
    out.retain(addable);
    out.truncate(MOST);
    let world = World::read(conn).await?;
    let it = Itself {
        far: None,
        leads: leads_on,
        first: false,
    };
    place(&mut out, it, &world.far_by_guess(), &world.passing);
    sort(&mut out);
    Ok(out)
}

/// How a host is connected, and what is proposed where nobody said it yet.
pub async fn of_host(conn: &mut PgConnection, scope: &Scope, host: i64) -> Result<Around, ParentError> {
    hosts::get(&mut *conn, host, false)
        .await?
        .filter(|h| scope.sees_folder(h.folder_id))
        .ok_or(ParentError::NotFound)?;
    let world = World::read(conn).await?;
    let first = world.from.firsts.contains(&host);
    let ports: BTreeMap<i64, String> = interfaces::list(&mut *conn, host)
        .await?
        .into_iter()
        .map(|p| (p.id, p.seen.name))
        .collect();
    let said = heard::list(&mut *conn, host).await?;
    let kinds: BTreeMap<i64, String> = said
        .iter()
        .filter(|n| !n.gone)
        .filter_map(|n| Some((n.peer_id?, n.kind.clone())))
        .collect();
    let mut near = Vec::new();
    for l in world.links.iter().filter(|l| !l.hidden && !l.faded) {
        let (own, other) = if l.a.host_id == host {
            (l.a, l.b)
        } else if l.b.host_id == host {
            (l.b, l.a)
        } else {
            continue;
        };
        let Some(h) = hosts::get(&mut *conn, other.host_id, false).await? else {
            continue;
        };
        if !scope.sees_folder(h.folder_id) {
            continue;
        }
        let kind = match kinds.get(&h.id) {
            Some(k) => k.clone(),
            None => kind_of(&mut *conn, h.id).await?.unwrap_or_default(),
        };
        let n = Near {
            host_id: Some(h.id),
            name: h.name,
            kind: if kind.is_empty() { "other".to_owned() } else { kind },
            address: None,
            ports: Vec::new(),
            side: None,
            set: false,
        };
        put(&mut near, n, own.port_id.and_then(|p| ports.get(&p).cloned()));
    }
    for n in said.into_iter().filter(|n| !n.gone && n.peer_id.is_none()) {
        let new = Near {
            host_id: None,
            name: if n.name.is_empty() { n.key } else { n.name },
            kind: n.kind,
            address: n.address.map(|a| a.addr().to_string()),
            ports: Vec::new(),
            side: None,
            set: false,
        };
        put(
            &mut near,
            new,
            n.interface_id.and_then(|p| ports.get(&p).cloned()),
        );
    }
    near.retain(addable);
    near.truncate(MOST);
    let far = world.far();
    let own = kind_of(&mut *conn, host).await?.unwrap_or_default();
    let it = Itself {
        far: far.get(&host).copied(),
        leads: leads(&own, Some(world.passing.contains(&host))),
        first,
    };
    place(&mut near, it, &far, &world.passing);
    // What is set wins, and so does a no.
    let declined = store::declined(&mut *conn).await?;
    for n in &mut near {
        let Some(id) = n.host_id else { continue };
        let pair = |child: i64, parent: i64| move |p: &&Pair| p.host_id == child && p.parent_id == parent;
        let side = if world.kept.iter().any(|p| pair(host, id)(&p)) {
            Some(Side::Through)
        } else if world.kept.iter().any(|p| pair(id, host)(&p)) {
            Some(Side::Behind)
        } else if declined.iter().any(|p| pair(host, id)(&p) || pair(id, host)(&p)) {
            Some(Side::Neither)
        } else {
            None
        };
        if side.is_some() {
            (n.side, n.set) = (side, true);
        }
    }
    sort(&mut near);
    Ok(Around { first, near })
}

/// What a host is by its Role tag and its type.
async fn kind_of(conn: &mut PgConnection, host: i64) -> Result<Option<String>, StoreError> {
    let role = crate::tags::role_of(conn, host)
        .await
        .map_err(crate::tags::as_store)?;
    Ok(role.and_then(|(role, kind)| neighbors::known_as("other", role.as_deref(), &kind).map(str::to_owned)))
}

/// The hosts whose parents a request can change.
pub async fn edited(conn: &mut PgConnection, host: i64, r: &AroundRequest) -> Result<Vec<i64>, StoreError> {
    let kept = store::all(conn).await?;
    let behind = r.near.iter().filter(|n| {
        n.side == Side::Behind || kept.iter().any(|p| p.host_id == n.host_id && p.parent_id == host)
    });
    let mut out = vec![host];
    out.extend(behind.map(|n| n.host_id));
    Ok(out)
}

/// Keeps what a person says. The caller checks that the person may see all of
/// them, and edit the hosts that [`edited`] names.
pub async fn set(
    s: &Store,
    host: i64,
    r: &AroundRequest,
    actor: &Actor,
    origin: &Origin,
    at: i64,
) -> Result<(), ParentError> {
    let wrong = |field, what: &str| Err(ParentError::Invalid(field, what.to_owned()));
    let mut sides: BTreeMap<i64, Side> = BTreeMap::new();
    for n in &r.near {
        if n.host_id == host || sides.insert(n.host_id, n.side).is_some() {
            return wrong("near", "Each neighbor can be there once.");
        }
    }
    if sides.len() > MOST {
        return wrong("near", "Choose 1,000 hosts at most.");
    }
    if r.first == Some(true) && sides.values().any(|s| *s == Side::Through) {
        return wrong(
            "first",
            "The first device at a site is not reached through another one there.",
        );
    }
    let mut tx = s.pool().begin().await?;
    // In this order, as the round every minute: links, then parents.
    links_between::lock(&mut tx).await?;
    host_parents::lock(&mut tx).await?;
    let hosts_changed = edited(&mut tx, host, r).await?;
    let mut before = Vec::new();
    for h in &hosts_changed {
        before.push((*h, names(&mut tx, *h).await?));
    }
    let there = links_between::list(&mut tx).await?;
    for n in sides.keys() {
        // One that was only just added has no links yet; its next reading
        // finds this one again, with its ports, or else it fades. Those to
        // neither side count too: they could say something else later.
        let (a, b) = (host.min(*n), host.max(*n));
        if !there.iter().any(|l| (l.a.host_id, l.b.host_id) == (a, b)) {
            links_between::save(&mut tx, &just_heard(a, b, at)).await?;
        }
    }
    if let Some(first) = r.first
        && store::set_first(&mut tx, host, first).await?
    {
        let action = if first { "site.first" } else { "site.not_first" };
        let event = AuditEvent {
            action,
            outcome: Outcome::Success,
            target: Some(("host", &host.to_string())),
            detail: json!({}),
        };
        audit::audit(&mut tx, actor, origin, &event).await?;
    }
    let kept = store::all(&mut tx).await?;
    let people: BTreeSet<i64> = kept
        .iter()
        .filter(|p| p.source == "person")
        .map(|p| p.host_id)
        .collect();
    // What goes first, so that turning two around is no loop.
    for (n, side) in &sides {
        if *side != Side::Through {
            host_parents::remove(&mut tx, host, *n).await?;
        }
        if *side != Side::Behind {
            host_parents::remove(&mut tx, *n, host).await?;
        }
        store::unpropose(&mut tx, host, *n).await?;
        store::unpropose(&mut tx, *n, host).await?;
    }
    for (n, side) in &sides {
        let (child, parent) = match side {
            Side::Through => (host, *n),
            Side::Behind => (*n, host),
            Side::Neither => continue,
        };
        if host_parents::is_behind(&mut tx, parent, child).await? {
            let name = hosts::get(&mut tx, *n, false)
                .await?
                .map_or_else(String::new, |h| h.name);
            return Err(ParentError::Invalid(
                "near",
                format!("{name} is on the other side already. Change that on its own page first."),
            ));
        }
        store::undecline(&mut tx, child, parent).await?;
        let source = if people.contains(&child) {
            "person"
        } else {
            "links"
        };
        store::add(
            &mut tx,
            &Pair {
                host_id: child,
                parent_id: parent,
                source: source.to_owned(),
            },
        )
        .await?;
    }
    // Where the links say something else, the person knows better, and it
    // must not be undone a minute later.
    let world = World::read(&mut tx).await?;
    let above = parents::above(&world.links, &world.from, &world.passing);
    let says = |child: i64, parent: i64| above.get(&child).map(|a| a.parents.contains(&parent));
    for h in &hosts_changed {
        if world.parents(*h).iter().any(|p| says(*h, *p) == Some(false)) {
            store::by_person(&mut tx, *h).await?;
        }
    }
    for (n, _) in sides.iter().filter(|(_, s)| **s == Side::Neither) {
        // Only what Sentinel would propose has to be said no to.
        let (up, down) = (says(host, *n), says(*n, host));
        let unknown = up.is_none() && down.is_none();
        if unknown || up == Some(true) {
            store::decline(&mut tx, host, *n).await?;
        }
        if unknown || down == Some(true) {
            store::decline(&mut tx, *n, host).await?;
        }
    }
    parents::record(&mut tx, before, actor, origin).await?;
    tx.commit().await?;
    // What follows from it shows at once, not a minute later.
    parents::work_out(s, None, at).await?;
    Ok(())
}

fn just_heard(a: i64, b: i64, at: i64) -> Link {
    let end = |host_id| End {
        host_id,
        port_id: None,
        bundle_id: None,
    };
    Link {
        id: 0,
        a: end(a),
        b: end(b),
        basis: Basis::OneEnd,
        sources: vec!["lldp".to_owned()],
        by_person: false,
        hidden: false,
        first_seen: at,
        last_seen: Some(at),
        unseen_since: None,
        faded: false,
    }
}

#[cfg(test)]
mod tests {
    use super::Side::{Behind, Neither, Through};
    use super::*;

    fn it(far: Option<usize>) -> Itself {
        Itself {
            far,
            leads: true,
            first: false,
        }
    }

    #[test]
    fn a_new_switch_is_behind_the_closest() {
        // The core, another access switch, one further away, one nobody
        // knows, and an access point.
        let near = [
            (Some(1), true),
            (Some(2), true),
            (Some(3), true),
            (None, true),
            (None, false),
        ];
        let sides = [Through, Neither, Behind, Behind, Behind];
        assert_eq!(guess(it(None), &near), sides.map(Some));
        assert_eq!(guess(it(Some(2)), &near), sides.map(Some));
        // Two uplinks.
        assert_eq!(
            guess(it(None), &[(Some(0), true), (Some(0), true)]),
            [Some(Through); 2]
        );
    }

    #[test]
    fn a_person_is_asked_when_nothing_is_known() {
        let near = [(None, true), (None, true), (None, false)];
        assert_eq!(guess(it(None), &near), [None, None, Some(Behind)]);
        let first = Itself {
            first: true,
            ..it(None)
        };
        assert_eq!(guess(first, &near), [Some(Behind); 3]);
    }

    #[test]
    fn an_access_point_is_at_the_end() {
        let ap = Itself {
            leads: false,
            ..it(None)
        };
        assert_eq!(
            guess(ap, &[(None, true), (None, false)]),
            [Some(Through), Some(Neither)]
        );
    }

    #[test]
    fn one_neighbor_is_one_line() {
        let near = |host_id, name: &str, address: Option<&str>| Near {
            host_id,
            name: name.to_owned(),
            kind: "switch".to_owned(),
            address: address.map(str::to_owned),
            ports: Vec::new(),
            side: None,
            set: false,
        };
        let mut out = Vec::new();
        let port = |p: &str| Some(p.to_owned());
        put(&mut out, near(Some(1), "core", None), port("0/47"));
        put(&mut out, near(Some(1), "core", None), port("0/48"));
        put(&mut out, near(Some(1), "core", None), port("0/48"));
        put(&mut out, near(None, "sw-9.example.org", None), port("0/1"));
        put(&mut out, near(None, "SW-9", Some("10.20.0.9")), port("0/1"));
        put(&mut out, near(None, "", Some("10.20.0.8")), None);
        assert_eq!(out.len(), 3);
        assert_eq!(out[0].ports, ["0/47", "0/48"]);
        assert_eq!(out[1].address.as_deref(), Some("10.20.0.9"));
    }
}
