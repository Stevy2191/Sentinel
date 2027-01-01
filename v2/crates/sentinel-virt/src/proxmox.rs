//! Proxmox VE, under `/api2/json`. Everything here can be read with a token
//! that has the role PVEAuditor on `/`. What one version does not have or
//! does not let that role read is "not reported".

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::net::IpAddr;
use std::time::{Duration, Instant};

use futures_util::{FutureExt, StreamExt};
use serde_json::Value;

use crate::{
    About, Address, Backup, Client, Cluster, Fingerprint, Identity, MAX_MACHINES, MAX_NODES, MAX_STORAGES,
    Machine, Memory, Node, NodeMore, Now, Pool, Slow, Status, Storage, Use, VirtError, clean,
};

/// What the token needs on `/`, all in the role PVEAuditor.
pub const NEEDS: [&str; 3] = ["Sys.Audit", "VM.Audit", "Datastore.Audit"];
/// That role.
pub const ROLE: &str = "PVEAuditor";

/// Questions about single machines at the same time.
const AT_ONCE: usize = 6;
/// So many machines are looked at in one round; the others in the next.
const IDENTITIES: usize = 200;
/// Who a machine is is asked again after this long.
const IDENTITY_LASTS: Duration = Duration::from_secs(3600);
/// Backups of so many days are looked at.
const BACKUP_DAYS: i64 = 8;
/// Lines of the log of a backup that are read at a time, and how often.
const LOG_LINES: usize = 5_000;
const LOG_PAGES: usize = 10;

/// A list, of which a hypervisor may say anything.
type Rows = Vec<Value>;

fn text<'a>(row: &'a Value, key: &str) -> Option<&'a str> {
    row.get(key)?.as_str().filter(|s| !s.is_empty())
}

/// A number. Perl writes some of them as text.
fn number(row: &Value, key: &str) -> Option<f64> {
    let n = match row.get(key)? {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        Value::Bool(b) => Some(f64::from(u8::from(*b))),
        _ => None,
    };
    n.filter(|n| n.is_finite())
}

fn yes(row: &Value, key: &str) -> Option<bool> {
    number(row, key).map(|n| n != 0.0)
}

fn machine_id(row: &Value) -> Option<u32> {
    id_of(number(row, "vmid")?)
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "checked to be a whole number that fits"
)]
fn id_of(n: f64) -> Option<u32> {
    (n.fract() == 0.0 && (1.0..=999_999_999.0).contains(&n)).then_some(n as u32)
}

pub(crate) async fn about(client: &Client, cluster: &Cluster) -> Result<About, VirtError> {
    let at = cluster.addresses.first().ok_or(VirtError::Missing)?;
    let other = || VirtError::Odd("Something answers there, but it is not Proxmox VE.".to_owned());
    let version: Value = client
        .get(at, &cluster.login, &["version"], &[])
        .await
        .map_err(|e| match e {
            VirtError::Missing | VirtError::Odd(_) => other(),
            e => e,
        })?;
    let version = text(&version, "version").map(clean).ok_or_else(other)?;
    let may: Value = client
        .get(at, &cluster.login, &["access", "permissions"], &[("path", "/")])
        .await?;
    let may: Vec<&str> = may
        .get("/")
        .and_then(Value::as_object)
        .map(|p| p.keys().map(String::as_str).collect())
        .unwrap_or_default();
    if NEEDS.iter().any(|n| !may.contains(n)) {
        return Err(VirtError::Forbidden);
    }
    Ok(About {
        version: Some(version),
        can_change: may.iter().any(|p| !p.ends_with(".Audit")),
    })
}

pub(crate) async fn now(client: &Client, cluster: &Cluster) -> Result<Now, VirtError> {
    let mut first = None;
    for from in &cluster.addresses {
        let start = Instant::now();
        let got: Result<Rows, _> = client
            .get(from, &cluster.login, &["cluster", "resources"], &[])
            .await;
        match got {
            Ok(rows) => return Ok(rest(client, cluster, from, &rows, start.elapsed()).await),
            Err(e) if e.elsewhere() => {
                // Why the one that people entered did not answer.
                first.get_or_insert(e);
            }
            Err(e) => return Err(first.unwrap_or(e)),
        }
    }
    Err(first.unwrap_or(VirtError::Missing))
}

async fn rest(client: &Client, cluster: &Cluster, from: &Address, resources: &Rows, time: Duration) -> Now {
    let ask = |path: &'static [&'static str]| client.get::<Value>(from, &cluster.login, path, &[]);
    let (status, ha, ceph) = tokio::join!(
        ask(&["cluster", "status"]),
        ask(&["cluster", "ha", "status", "current"]),
        ask(&["cluster", "ceph", "status"]),
    );
    let mut failed = Vec::new();
    let mut list = |name: &'static str, got: Result<Value, VirtError>| match got {
        Ok(v) => v.as_array().cloned().unwrap_or_default(),
        Err(e) => {
            failed.push((name, e));
            Vec::new()
        }
    };
    let status = list("the cluster", status);
    let ha = list("high availability", ha);
    let mut now = read(from, resources, &status, &ha);
    now.time = time;
    // Without Ceph this question is an error.
    now.ceph = ceph
        .ok()
        .and_then(|c| text(c.get("health")?, "status").map(clean));
    now.failed = failed;
    now
}

/// What the answers say.
fn read(from: &Address, resources: &Rows, status: &Rows, ha: &Rows) -> Now {
    let of = |kind: &str, rows: &Rows| -> Rows {
        let fits = rows.iter().filter(|r| text(r, "type") == Some(kind));
        fits.cloned().collect()
    };
    let cluster = of("cluster", status).into_iter().next();
    let addresses: HashMap<String, IpAddr> = of("node", status)
        .iter()
        .filter_map(|n| Some((clean(text(n, "name")?), text(n, "ip")?.parse().ok()?)))
        .collect();
    let cared: HashMap<&str, &str> = ha
        .iter()
        .filter(|r| text(r, "type") == Some("service"))
        .filter_map(|r| Some((text(r, "sid")?, text(r, "state").unwrap_or("unknown"))))
        .collect();

    let mut nodes: Vec<Node> = of("node", resources)
        .iter()
        .filter_map(|r| {
            let name = clean(text(r, "node")?);
            let online = text(r, "status") == Some("online");
            // Of one that is gone the last values stay, and mean nothing.
            let value = |key| number(r, key).filter(|_| online);
            Some(Node {
                online,
                address: addresses.get(&name).copied(),
                cpu: value("cpu").map(|c| c * 100.0),
                cpus: number(r, "maxcpu").filter(|c| *c > 0.0),
                memory: Use::of(value("mem"), value("maxmem")),
                disk: Use::of(value("disk"), value("maxdisk")),
                uptime: value("uptime"),
                name,
            })
        })
        .take(MAX_NODES)
        .collect();
    nodes.sort_by(|a, b| a.name.cmp(&b.name));
    let online: HashSet<&str> = nodes
        .iter()
        .filter(|n| n.online)
        .map(|n| n.name.as_str())
        .collect();

    let mut machines: Vec<Machine> = resources
        .iter()
        .filter(|r| yes(r, "template") != Some(true))
        .filter_map(|r| {
            let container = match text(r, "type")? {
                "qemu" => false,
                "lxc" => true,
                _ => return None,
            };
            let id = machine_id(r)?;
            let node = clean(text(r, "node")?);
            let status = if online.contains(node.as_str()) {
                Status::parse(text(r, "status").unwrap_or_default())
            } else {
                Status::Unknown
            };
            let value = |key| number(r, key).filter(|_| status == Status::Running);
            let size = number(r, "maxdisk").filter(|d| *d > 0.0);
            Some(Machine {
                id,
                name: text(r, "name").map_or_else(|| id.to_string(), clean),
                container,
                status,
                cpu: value("cpu").map(|c| c * 100.0),
                cpus: number(r, "maxcpu").filter(|c| *c > 0.0),
                memory: Use::of(value("mem"), value("maxmem")),
                // Proxmox cannot look into the disk of a virtual machine, and says 0.
                disk: if container {
                    Use::of(value("disk"), size)
                } else {
                    None
                },
                disk_size: size,
                uptime: value("uptime"),
                tags: text(r, "tags")
                    .unwrap_or_default()
                    .split([';', ',', ' '])
                    .map(clean)
                    .filter(|t| !t.is_empty())
                    .take(50)
                    .collect(),
                ha: cared
                    .get(format!("{}:{id}", if container { "ct" } else { "vm" }).as_str())
                    .map(|s| clean(s)),
                busy: text(r, "lock").is_some(),
                node,
            })
        })
        .take(MAX_MACHINES)
        .collect();
    machines.sort_by_key(|m| m.id);
    machines.dedup_by_key(|m| m.id);

    Now {
        time: Duration::ZERO,
        name: cluster
            .as_ref()
            .and_then(|c| text(c, "name").map(clean))
            .or_else(|| nodes.first().map(|n| n.name.clone()))
            .unwrap_or_else(|| "Proxmox".to_owned()),
        quorum: cluster.as_ref().and_then(|c| yes(c, "quorate")),
        ceph: None,
        storages: storages(&of("storage", resources), &online),
        nodes,
        machines,
        from: from.clone(),
        failed: Vec::new(),
    }
}

/// Every node names every storage it has; a shared one is told once.
fn storages(rows: &Rows, online: &HashSet<&str>) -> Vec<Storage> {
    let mut all: BTreeMap<(String, Option<String>), Storage> = BTreeMap::new();
    for r in rows {
        let (Some(name), Some(node)) = (text(r, "storage").map(clean), text(r, "node").map(clean)) else {
            continue;
        };
        // Whether it can be reached is not known from a node that is gone.
        if !online.contains(node.as_str()) {
            continue;
        }
        let shared = yes(r, "shared") == Some(true);
        let active = text(r, "status") == Some("available");
        let one = Storage {
            node: (!shared).then_some(node),
            kind: kind(text(r, "plugintype").unwrap_or_default()),
            active,
            space: Use::of(number(r, "disk"), number(r, "maxdisk")).filter(|_| active),
            name,
        };
        let seen = all
            .entry((one.name.clone(), one.node.clone()))
            .or_insert_with(|| one.clone());
        // One node that does not reach it is enough to tell.
        seen.active &= one.active;
        if seen.space.is_none() {
            seen.space = one.space;
        }
    }
    all.into_values().take(MAX_STORAGES).collect()
}

/// The kinds of storage, as Proxmox names them on its pages.
fn kind(word: &str) -> String {
    match word {
        "dir" => "Directory",
        "zfspool" | "zfs" => "ZFS",
        "lvm" => "LVM",
        "lvmthin" => "LVM-thin",
        "nfs" => "NFS",
        "cifs" => "SMB",
        "pbs" => "Proxmox Backup Server",
        "rbd" => "Ceph RBD",
        "cephfs" => "CephFS",
        "iscsi" | "iscsidirect" => "iSCSI",
        "btrfs" => "Btrfs",
        "glusterfs" => "GlusterFS",
        other => return clean(other),
    }
    .to_owned()
}

pub(crate) async fn slow(
    client: &Client,
    cluster: &Cluster,
    now: &Now,
    memory: &mut Memory,
    at: i64,
) -> Slow {
    let ask = Ask {
        client,
        cluster,
        from: &now.from,
    };
    let online: Vec<&Node> = now.nodes.iter().filter(|n| n.online).collect();
    let uncovered = ask
        .get::<Rows>(&["cluster", "backup-info", "not-backed-up"], &[])
        .await
        .ok()
        .map(|rows| rows.iter().filter_map(machine_id).collect());
    // Boxed, here and below: the compiler cannot see otherwise that a task may
    // move to another thread meanwhile.
    let asking: Vec<_> = online
        .iter()
        .map(|n| async { (n.name.clone(), ask.node(&n.name).await) }.boxed())
        .collect();
    let nodes = futures_util::stream::iter(asking)
        .buffer_unordered(AT_ONCE)
        .collect::<Vec<_>>()
        .await;
    let backups = ask.backups(&online, memory, at).await;
    ask.identities(now, memory).await;
    Slow {
        nodes: nodes.into_iter().collect(),
        uncovered,
        backups,
        identities: memory
            .identities
            .iter()
            .map(|(id, (_, _, who))| (*id, who.clone()))
            .collect(),
    }
}

/// Questions to the node that answered before.
struct Ask<'a> {
    client: &'a Client,
    cluster: &'a Cluster,
    from: &'a Address,
}

impl Ask<'_> {
    async fn get<T: serde::de::DeserializeOwned>(
        &self,
        path: &[&str],
        query: &[(&str, &str)],
    ) -> Result<T, VirtError> {
        self.client.get(self.from, &self.cluster.login, path, query).await
    }

    async fn node(&self, name: &str) -> NodeMore {
        let [version, updates, pools, certs] = [
            ["nodes", name, "version", ""],
            ["nodes", name, "apt", "update"],
            ["nodes", name, "disks", "zfs"],
            ["nodes", name, "certificates", "info"],
        ]
        .map(|path| async move {
            let path: Vec<&str> = path.into_iter().filter(|p| !p.is_empty()).collect();
            self.get::<Value>(&path, &[]).await
        });
        let (version, updates, pools, certs) = tokio::join!(version, updates, pools, certs);
        let rows = |got: Result<Value, VirtError>| -> Option<Rows> { got.ok()?.as_array().cloned() };
        NodeMore {
            version: version.ok().and_then(|v| text(&v, "version").map(clean)),
            // May take more than PVEAuditor.
            updates: rows(updates).map(|u| u.len()),
            pools: rows(pools).map(|all| {
                let pool = |p| {
                    Some(Pool {
                        name: clean(text(p, "name")?),
                        health: clean(text(p, "health")?),
                        space: Use::of(number(p, "alloc"), number(p, "size")),
                    })
                };
                all.iter().filter_map(pool).take(100).collect()
            }),
            certificates: rows(certs)
                .unwrap_or_default()
                .iter()
                // Not that of the authority, which is not shown by a server.
                .filter(|c| text(c, "filename").is_some_and(|f| f != "pve-root-ca.pem"))
                .filter_map(|c| Fingerprint::parse(text(c, "fingerprint")?))
                .collect(),
        }
    }

    /// How the last backup of each machine went. The logs of the jobs say it:
    /// the files themselves are not shown to PVEAuditor.
    async fn backups(&self, nodes: &[&Node], memory: &mut Memory, at: i64) -> BTreeMap<u32, Backup> {
        let since = (at - BACKUP_DAYS * 86_400).to_string();
        let mut all: BTreeMap<u32, Backup> = BTreeMap::new();
        let mut seen = HashSet::new();
        for node in nodes {
            let query = [
                ("typefilter", "vzdump"),
                ("since", since.as_str()),
                ("limit", "200"),
            ];
            let Ok(tasks) = self.get::<Rows>(&["nodes", &node.name, "tasks"], &query).await else {
                continue;
            };
            for task in &tasks {
                let (Some(upid), Some(end)) = (text(task, "upid"), number(task, "endtime")) else {
                    continue;
                };
                if !memory.logs.contains_key(upid) {
                    let Some(said) = self.log(&node.name, upid).await else {
                        continue;
                    };
                    memory.logs.insert(upid.to_owned(), said);
                }
                seen.insert(upid.to_owned());
                let end = seconds(end);
                for (id, ok) in memory.logs.get(upid).into_iter().flatten() {
                    let newest = all.entry(*id).or_insert(Backup { at: end, ok: *ok });
                    if newest.at < end {
                        *newest = Backup { at: end, ok: *ok };
                    }
                }
            }
        }
        if !seen.is_empty() {
            memory.logs.retain(|upid, _| seen.contains(upid));
        }
        all
    }

    async fn log(&self, node: &str, upid: &str) -> Option<Vec<(u32, bool)>> {
        let mut said = Vec::new();
        let limit = LOG_LINES.to_string();
        for page in 0..LOG_PAGES {
            let start = (page * LOG_LINES).to_string();
            let query = [("start", start.as_str()), ("limit", limit.as_str())];
            let lines: Rows = self
                .get(&["nodes", node, "tasks", upid, "log"], &query)
                .await
                .ok()?;
            said.extend(lines.iter().filter_map(|l| backup_line(text(l, "t")?)));
            if lines.len() < LOG_LINES {
                break;
            }
        }
        Some(said)
    }

    /// Asks who machines are that nobody knows yet, or that started since.
    async fn identities(&self, now: &Now, memory: &mut Memory) {
        let there: HashSet<u32> = now.machines.iter().map(|m| m.id).collect();
        memory.identities.retain(|id, _| there.contains(id));
        let due = now
            .machines
            .iter()
            .filter(|m| m.status != Status::Unknown)
            .filter(|m| {
                memory.identities.get(&m.id).is_none_or(|(when, ran, who)| {
                    when.elapsed() >= IDENTITY_LASTS
                    || *ran != (m.status == Status::Running)
                    // Its system was still starting.
                    || (who.addresses.is_empty() && *ran && m.uptime.is_some_and(|u| u < 900.0))
                })
            });
        let due: Vec<&Machine> = due.take(IDENTITIES).collect();
        let asking: Vec<_> = due
            .into_iter()
            .map(|m| async move { (m, self.identity(m).await) }.boxed())
            .collect();
        let asked = futures_util::stream::iter(asking)
            .buffer_unordered(AT_ONCE)
            .collect::<Vec<_>>()
            .await;
        for (m, got) in asked {
            if let Some(mut who) = got {
                // It is off: what it had last is still the best answer.
                if who.addresses.is_empty()
                    && let Some((_, _, before)) = memory.identities.get(&m.id)
                {
                    who.addresses.clone_from(&before.addresses);
                }
                let ran = m.status == Status::Running;
                memory.identities.insert(m.id, (Instant::now(), ran, who));
            }
        }
    }

    async fn identity(&self, m: &Machine) -> Option<Identity> {
        let id = m.id.to_string();
        let kind = if m.container { "lxc" } else { "qemu" };
        let config: Value = self
            .get(&["nodes", &m.node, kind, &id, "config"], &[])
            .await
            .ok()?;
        let mut who = identity(&config);
        if m.status == Status::Running {
            let said = if m.container {
                self.get::<Value>(&["nodes", &m.node, kind, &id, "interfaces"], &[])
                    .await
            } else if has_agent(&config) {
                let path = ["nodes", &m.node, kind, &id, "agent", "network-get-interfaces"];
                self.get::<Value>(&path, &[]).await
            } else {
                Err(VirtError::Missing)
            };
            who.addresses = said.map(|s| addresses(&s, &who.macs)).unwrap_or_default();
        }
        // What a container was given, when it does not say more.
        if who.addresses.is_empty() {
            who.addresses = given(&config);
        }
        Some(who)
    }
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "seconds; far too many become the most"
)]
fn seconds(n: f64) -> i64 {
    n as i64
}

/// What a line in the log of a backup says of a machine.
fn backup_line(line: &str) -> Option<(u32, bool)> {
    let (rest, ok) = match line.trim_start() {
        l if l.starts_with("INFO: Finished Backup of VM ") => {
            (&l["INFO: Finished Backup of VM ".len()..], true)
        }
        l if l.starts_with("ERROR: Backup of VM ") => (&l["ERROR: Backup of VM ".len()..], false),
        _ => return None,
    };
    let id = rest.split_whitespace().next()?.parse().ok()?;
    Some((id, ok))
}

/// The settings `net0`, `net1` and so on.
fn cards(config: &Value) -> impl Iterator<Item = &str> {
    let all = config.as_object().into_iter().flatten();
    all.filter(|(key, _)| {
        key.strip_prefix("net")
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
    })
    .filter_map(|(_, v)| v.as_str())
}

/// Who it is, from its settings.
fn identity(config: &Value) -> Identity {
    let part = |line: &str, key: &str| -> Option<String> {
        let of = line.split(',').filter_map(|p| p.split_once('='));
        of.into_iter().find(|(k, _)| *k == key).map(|(_, v)| v.to_owned())
    };
    let mut macs: Vec<String> = cards(config)
        .flat_map(|line| line.split(',').filter_map(|p| p.split_once('=')))
        // `virtio=BC:24:...` of a virtual machine, `hwaddr=` of a container.
        .filter_map(|(_, v)| mac(v))
        .take(32)
        .collect();
    macs.sort();
    macs.dedup();
    Identity {
        uuid: text(config, "smbios1")
            .and_then(|s| part(s, "uuid"))
            .map(|u| clean(&u)),
        macs,
        addresses: Vec::new(),
    }
}

/// A hardware address as Sentinel writes it. One for a group is none.
fn mac(text: &str) -> Option<String> {
    let parts: Vec<&str> = text.split(':').collect();
    let hex = |p: &&str| p.len() == 2 && p.bytes().all(|b| b.is_ascii_hexdigit());
    let first = u8::from_str_radix(parts.first().filter(|p| p.len() == 2)?, 16).ok()?;
    (parts.len() == 6 && parts.iter().all(hex) && first & 1 == 0).then(|| text.to_ascii_lowercase())
}

/// The guest agent is turned on for it: `1`, or `enabled=1,...`.
fn has_agent(config: &Value) -> bool {
    match config.get("agent") {
        Some(Value::Number(n)) => n.as_u64() == Some(1),
        Some(Value::String(s)) => s.split(',').any(|p| matches!(p.trim(), "1" | "enabled=1")),
        _ => false,
    }
}

/// Worth a ping: not its own, and not only good on one cable.
fn usable(ip: &IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => !a.is_loopback() && !a.is_link_local() && !a.is_unspecified(),
        IpAddr::V6(a) => !a.is_loopback() && !a.is_unicast_link_local() && !a.is_unspecified(),
    }
}

/// The addresses that a machine says it has, on the cards that Proxmox gave it:
/// bridges for Docker and tunnels are its own business.
fn addresses(said: &Value, macs: &[String]) -> Vec<IpAddr> {
    let rows = said.get("result").unwrap_or(said).as_array();
    let mut all: Vec<IpAddr> = rows
        .into_iter()
        .flatten()
        .filter(|r| {
            let at = text(r, "hardware-address").or_else(|| text(r, "hwaddr"));
            at.and_then(mac).is_some_and(|m| macs.contains(&m))
        })
        .flat_map(|r| {
            let listed = r.get("ip-addresses").and_then(Value::as_array);
            let listed = listed.into_iter().flatten().filter_map(|a| text(a, "ip-address"));
            let plain = ["inet", "inet6"].into_iter().filter_map(|k| text(r, k));
            listed.chain(plain).collect::<Vec<_>>()
        })
        .filter_map(|a| a.split('/').next()?.parse().ok())
        .filter(usable)
        .collect();
    tidy(&mut all);
    all
}

/// Addresses that a container was given in its settings.
fn given(config: &Value) -> Vec<IpAddr> {
    let mut all: Vec<IpAddr> = cards(config)
        .flat_map(|line| line.split(',').filter_map(|p| p.split_once('=')))
        .filter(|(k, _)| matches!(*k, "ip" | "ip6"))
        .filter_map(|(_, v)| v.split('/').next()?.parse().ok())
        .filter(usable)
        .collect();
    tidy(&mut all);
    all
}

/// IPv4 first: that is what people know a machine by.
fn tidy(all: &mut Vec<IpAddr>) {
    let mut seen = BTreeSet::new();
    all.retain(|a| seen.insert(*a));
    all.sort_by_key(IpAddr::is_ipv6);
    all.truncate(20);
}

pub(crate) async fn stopped_by(
    client: &Client,
    cluster: &Cluster,
    from: &Address,
    machine: &Machine,
    since: i64,
) -> Result<Option<String>, VirtError> {
    let (id, since) = (machine.id.to_string(), since.to_string());
    let query = [
        ("vmid", id.as_str()),
        ("since", since.as_str()),
        ("source", "all"),
        ("limit", "50"),
    ];
    let path = ["nodes", machine.node.as_str(), "tasks"];
    let tasks: Rows = client.get(from, &cluster.login, &path, &query).await?;
    Ok(tasks.iter().find_map(who_stopped))
}

/// Who it was, if this task switches a machine off.
fn who_stopped(task: &Value) -> Option<String> {
    let off = [
        "qmstop",
        "qmshutdown",
        "vzstop",
        "vzshutdown",
        "qmpause",
        "qmsuspend",
        "vzsuspend",
        "hastop",
    ];
    let fine = text(task, "status").is_none_or(|s| s == "OK" || s == "RUNNING" || s.starts_with("WARNINGS"));
    (fine && off.contains(&text(task, "type")?)).then(|| text(task, "user").map_or_else(String::new, clean))
}

#[cfg(test)]
mod tests;
