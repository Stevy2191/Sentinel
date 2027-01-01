//! Asks a cluster, and keeps what it said.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::net::IpAddr;

use futures_util::{FutureExt, StreamExt};
use sentinel_store::virt::{self as store, Before, ClusterNow, MachineNow, NodeNow, StorageNow};
use sentinel_store::{StoreError, device_offers};
use sentinel_virt::{
    Address, App, Client, Cluster, Fingerprint, Identity, Login, Now, Slow, Status, VirtError,
};
use sqlx::PgConnection;

use super::said::Known;
use super::{POOL, Settings};
use crate::agents::machine;

/// Questions about who switched something off, at the same time and in one
/// round; the others wait for the next.
const AT_ONCE: usize = 6;
const MOST: usize = 100;
/// A task can have begun so long before Sentinel saw the machine run last
/// (seconds).
const BEFORE: i64 = 300;

/// The cluster as it can be asked: first at the address that was entered,
/// then at its other nodes. `ways`: their addresses, and the certificates
/// that they said they have while the connection was trusted.
pub fn reached(
    settings: &Settings,
    secret: zeroize::Zeroizing<String>,
    ways: &[(Option<IpAddr>, Vec<String>)],
) -> (Cluster, BTreeSet<Fingerprint>) {
    let mut addresses = vec![settings.address.clone()];
    for ip in ways.iter().filter_map(|(ip, _)| *ip) {
        let at: Address = settings.address.at(ip);
        if !addresses.contains(&at) {
            addresses.push(at);
        }
    }
    let learned = ways.iter().flat_map(|(_, certs)| certs);
    let certs = learned
        .filter_map(|c| Fingerprint::parse(c))
        .chain(settings.fingerprint)
        .collect();
    let login = Login {
        id: settings.token_id.clone(),
        secret,
    };
    let cluster = Cluster {
        app: settings.app,
        addresses,
        login,
    };
    (cluster, certs)
}

/// What was learned new, over what was known. A node that did not say
/// something keeps what it said before.
pub fn newer(old: Option<Slow>, mut new: Slow) -> Slow {
    let Some(mut old) = old else {
        return new;
    };
    for (name, n) in &mut new.nodes {
        if let Some(was) = old.nodes.remove(name) {
            n.version = n.version.take().or(was.version);
            n.updates = n.updates.or(was.updates);
            n.pools = n.pools.take().or(was.pools);
            if n.certificates.is_empty() {
                n.certificates = was.certificates;
            }
        }
    }
    new.uncovered = new.uncovered.or(old.uncovered);
    new
}

/// Machines as they are kept, with why those are off that are off.
pub async fn machines(
    client: &Client,
    cluster: &Cluster,
    now: &Now,
    slow: Option<&Slow>,
    before: &HashMap<i64, Before>,
    at: i64,
) -> Vec<MachineNow> {
    let mut out: Vec<MachineNow> = now.machines.iter().map(|m| one(m, slow, before, at)).collect();
    let ask: Vec<(usize, i64)> = out
        .iter()
        .enumerate()
        .filter(|(_, m)| m.status == "stopped" && m.off_why.is_none())
        .filter_map(|(n, m)| Some((n, m.ran_at?)))
        .take(MOST)
        .collect();
    let asking: Vec<_> = ask
        .into_iter()
        .map(|(n, ran)| {
            let who = client.stopped_by(cluster, &now.from, &now.machines[n], ran - BEFORE);
            async move { (n, who.await) }.boxed()
        })
        .collect();
    let asked: Vec<(usize, Result<Option<String>, VirtError>)> = futures_util::stream::iter(asking)
        .buffer_unordered(AT_ONCE)
        .collect()
        .await;
    for (n, who) in asked {
        match who {
            Ok(Some(by)) => (out[n].off_why, out[n].off_by) = (Some("person".to_owned()), Some(by)),
            Ok(None) => out[n].off_why = Some("itself".to_owned()),
            // Asked again in the next round.
            Err(_) => {}
        }
    }
    out
}

fn one(
    m: &sentinel_virt::Machine,
    slow: Option<&Slow>,
    before: &HashMap<i64, Before>,
    at: i64,
) -> MachineNow {
    let who: Option<&Identity> = slow.and_then(|s| s.identities.get(&m.id));
    let backup = slow.and_then(|s| s.backups.get(&m.id));
    let was = before.get(&i64::from(m.id));
    let (ran_at, off_why, off_by) = standing(m, was, at);
    MachineNow {
        vmid: i64::from(m.id),
        name: m.name.clone(),
        container: m.container,
        node: m.node.clone(),
        status: m.status.as_str(),
        ran_at,
        off_why,
        off_by,
        cpu_pct: m.cpu,
        cpus: m.cpus,
        memory_used: m.memory.map(|u| u.used),
        memory_total: m.memory.map(|u| u.total),
        disk_used: m.disk.map(|u| u.used),
        disk_total: m.disk_size,
        uptime: m.uptime,
        tags: m.tags.clone(),
        ha: m.ha.clone(),
        uuid: who.and_then(|w| machine::uuid(w.uuid.as_deref()?)),
        macs: who.map(|w| w.macs.clone()),
        addresses: who.map(|w| w.addresses.clone()),
        backup_at: backup.map(|b| b.at),
        backup_ok: backup.map(|b| b.ok),
        covered: slow
            .and_then(|s| s.uncovered.as_ref())
            .map(|none| !none.contains(&m.id)),
    }
}

/// When it ran last, and why it is off; no reason yet means that somebody has
/// to be asked.
fn standing(
    m: &sentinel_virt::Machine,
    was: Option<&Before>,
    at: i64,
) -> (Option<i64>, Option<String>, Option<String>) {
    let ran = was.and_then(|w| w.ran_at);
    match (m.status, was) {
        (Status::Running, _) => (Some(at), None, None),
        (Status::Paused, _) => (ran, None, None),
        // Its node is gone. That says nothing new.
        (Status::Unknown, Some(w)) => (ran, w.off_why.clone(), w.off_by.clone()),
        (Status::Unknown, None) => (None, None, None),
        (Status::Stopped, was) => {
            let known = was.filter(|w| w.off_why.as_deref().is_some_and(|why| why != "backup"));
            let why = |w: &str| Some(w.to_owned());
            match known {
                Some(w) => (ran, w.off_why.clone(), w.off_by.clone()),
                None if m.busy => (ran, why("backup"), None),
                None if ran.is_none() => (None, why("before"), None),
                None => (ran, None, None),
            }
        }
    }
}

fn nodes(now: &Now, slow: Option<&Slow>) -> Vec<NodeNow> {
    let of = |n: &sentinel_virt::Node| {
        let more = slow.and_then(|s| s.nodes.get(&n.name));
        NodeNow {
            name: n.name.clone(),
            online: n.online,
            address: n.address,
            cpu_pct: n.cpu,
            cpus: n.cpus,
            memory_used: n.memory.map(|u| u.used),
            memory_total: n.memory.map(|u| u.total),
            disk_used: n.disk.map(|u| u.used),
            disk_total: n.disk.map(|u| u.total),
            uptime: n.uptime,
            version: more.and_then(|m| m.version.clone()),
            updates: more.and_then(|m| i32::try_from(m.updates?).ok()),
            certificates: more.map(|m| m.certificates.iter().map(ToString::to_string).collect()),
        }
    };
    now.nodes.iter().map(of).collect()
}

/// Storages, and the pools of disks below them.
fn storages(now: &Now, slow: Option<&Slow>) -> Vec<StorageNow> {
    let mut all: BTreeMap<(String, String), StorageNow> = BTreeMap::new();
    for s in &now.storages {
        let node = s.node.clone().unwrap_or_default();
        let one = StorageNow {
            name: s.name.clone(),
            node: node.clone(),
            kind: s.kind.clone(),
            active: s.active,
            used: s.space.map(|u| u.used),
            total: s.space.map(|u| u.total),
            health: None,
        };
        all.insert((s.name.clone(), node), one);
    }
    let online = |name: &str| now.nodes.iter().any(|n| n.online && n.name == name);
    for (node, more) in slow.iter().flat_map(|s| &s.nodes).filter(|(n, _)| online(n)) {
        for p in more.pools.iter().flatten() {
            let one = all
                .entry((p.name.clone(), node.clone()))
                .or_insert_with(|| StorageNow {
                    name: p.name.clone(),
                    node: node.clone(),
                    kind: POOL.to_owned(),
                    active: true,
                    used: p.space.map(|u| u.used),
                    total: p.space.map(|u| u.total),
                    health: None,
                });
            one.health = Some(p.health.clone());
        }
    }
    all.into_values().collect()
}

/// What a round brought.
#[derive(Debug)]
pub struct Brought<'a> {
    /// Which hypervisor.
    pub app: App,
    /// What changes all the time.
    pub now: &'a Now,
    /// What changes slowly, as far as it was ever asked.
    pub slow: Option<&'a Slow>,
    /// From [`machines`].
    pub machines: &'a [MachineNow],
    /// Numbers of machines that are not there any more, for sure.
    pub gone: &'a [i64],
    /// The host of the cluster is its only node too.
    pub itself: bool,
}

/// Writes down what a cluster said, and finds the hosts that its nodes and
/// machines are. `false` when the cluster was removed meanwhile.
pub async fn keep(conn: &mut PgConnection, host: i64, b: &Brought<'_>, at: i64) -> Result<bool, StoreError> {
    let now = b.now;
    let version = now
        .nodes
        .iter()
        .find_map(|n| b.slow?.nodes.get(&n.name)?.version.as_deref());
    let cluster = ClusterNow {
        app: b.app.as_str(),
        name: &now.name,
        single: now.single(),
        version,
        quorum: now.quorum,
        ceph: now.ceph.as_deref(),
    };
    if !store::set_cluster(conn, host, &cluster, at).await? {
        return Ok(false);
    }
    store::set_nodes(conn, host, &nodes(now, b.slow)).await?;
    if b.itself
        && let Some(n) = store::nodes(conn).await?.iter().find(|n| n.cluster_id == host)
    {
        store::is_host(conn, store::Thing::Node(n.id), host).await?;
    }
    store::set_machines(conn, host, b.machines, b.gone, at).await?;
    store::set_storages(conn, host, &storages(now, b.slow)).await?;
    store::link(conn, host).await?;
    Ok(true)
}

/// What is kept of a cluster, all of it.
pub async fn known(conn: &mut PgConnection, host: i64) -> Result<Option<Known>, StoreError> {
    let Some(cluster) = store::clusters(conn)
        .await?
        .into_iter()
        .find(|c| c.host_id == host)
    else {
        return Ok(None);
    };
    let which = store::Which {
        clusters: Some(&[host]),
        ..store::Which::default()
    };
    let mut nodes = store::nodes(conn).await?;
    nodes.retain(|n| n.cluster_id == host);
    let mut storages = store::storages(conn).await?;
    storages.retain(|s| s.cluster_id == host);
    Ok(Some(Known {
        cluster,
        nodes,
        machines: store::machines(conn, &which).await?,
        storages,
    }))
}

/// Notes that nobody has to decide about what is offered of a machine: there
/// are many, and the cluster tells of the worst itself.
pub async fn no_news(
    conn: &mut PgConnection,
    host: i64,
    offers: &[device_offers::Offered],
) -> Result<(), StoreError> {
    let keys: BTreeSet<device_offers::Key> = offers
        .iter()
        .filter(|o| o.metric.starts_with(super::said::OF_MACHINES))
        .map(|o| (o.metric.clone(), o.instance.clone()))
        .collect();
    device_offers::not_new(conn, host, device_offers::VIRT, &keys).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn machine(status: Status, busy: bool) -> sentinel_virt::Machine {
        sentinel_virt::Machine {
            id: 101,
            name: "dc01".to_owned(),
            container: false,
            node: "pve-01".to_owned(),
            status,
            cpu: None,
            cpus: None,
            memory: None,
            disk: None,
            disk_size: None,
            uptime: None,
            tags: Vec::new(),
            ha: None,
            busy,
        }
    }

    fn was(status: &str, ran_at: Option<i64>, why: Option<&str>) -> Before {
        Before {
            status: status.to_owned(),
            ran_at,
            off_why: why.map(str::to_owned),
            off_by: None,
        }
    }

    #[test]
    fn why_a_machine_is_off() {
        let why = |m: &sentinel_virt::Machine, was: Option<Before>| {
            let (ran, why, _) = standing(m, was.as_ref(), 1000);
            (ran, why)
        };
        let off = machine(Status::Stopped, false);
        let some = |w: &str| Some(w.to_owned());
        assert_eq!(why(&machine(Status::Running, false), None), (Some(1000), None));
        assert_eq!(why(&off, None), (None, some("before")));
        // It ran a minute ago: somebody has to say who it was.
        assert_eq!(
            why(&off, Some(was("running", Some(940), None))),
            (Some(940), None)
        );
        assert_eq!(
            why(&off, Some(was("stopped", Some(940), None))),
            (Some(940), None)
        );
        let known = was("stopped", Some(940), Some("person"));
        assert_eq!(why(&off, Some(known.clone())), (Some(940), some("person")));
        // A backup stops some, and starts them again.
        let busy = machine(Status::Stopped, true);
        assert_eq!(
            why(&busy, Some(was("running", Some(940), None))),
            (Some(940), some("backup"))
        );
        assert_eq!(why(&busy, Some(known)), (Some(940), some("person")));
        // It did not come back after that.
        assert_eq!(
            why(&off, Some(was("stopped", Some(940), Some("backup")))),
            (Some(940), None)
        );
        // Its node went away, and came back without it.
        let gone = machine(Status::Unknown, false);
        assert_eq!(
            why(&gone, Some(was("running", Some(940), None))),
            (Some(940), None)
        );
        assert_eq!(
            why(&off, Some(was("unknown", Some(940), None))),
            (Some(940), None)
        );
    }
}
