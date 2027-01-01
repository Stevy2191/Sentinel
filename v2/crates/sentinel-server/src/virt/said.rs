//! What a hypervisor said, as values of hosts: of the one that stands for the
//! cluster, of its nodes and of its machines. What a word means is decided
//! here; from when on a number is a problem is in the profile.

use std::collections::{BTreeMap, HashSet};

use sentinel_profiles::format::State;
use sentinel_profiles::library::Library;
use sentinel_store::virt::{Cluster, Machine, Node, Storage};

use crate::devices::health::{self, Sample};
use crate::devices::values::Reading;
use crate::media::checks::up_for;

/// So many are named in one sentence.
const NAMED: usize = 5;
/// A machine should have a backup that is not older.
const BACKUP_DAYS: i64 = 8;
const DAY: i64 = 86_400;

/// Begins the metrics of machines; the others are of a cluster or a node.
pub const OF_MACHINES: &str = "virt_vm_";

/// A value, and what it means if it is a word.
#[derive(Debug, Clone)]
pub struct Said {
    /// As it is kept.
    pub reading: Reading,
    /// For a word.
    pub means: Option<(State, String)>,
}

/// What is known of a cluster after a round.
#[derive(Debug)]
pub struct Known {
    /// The cluster.
    pub cluster: Cluster,
    /// Its nodes.
    pub nodes: Vec<Node>,
    /// Its machines.
    pub machines: Vec<Machine>,
    /// Its storages.
    pub storages: Vec<Storage>,
}

/// What is watched on a host of its own, so that the cluster leaves it out:
/// one problem is enough.
#[derive(Debug, Default)]
pub struct Watched {
    /// Hosts of nodes whose state is watched.
    pub nodes: HashSet<i64>,
    /// Hosts of machines whose backup is watched.
    pub backups: HashSet<i64>,
}

#[derive(Default)]
struct Values(Vec<Said>);

impl Values {
    fn number(&mut self, metric: &str, instance: &str, unit: &str, value: Option<f64>) {
        if let Some(v) = value {
            let reading = Reading::gauge(metric, instance, unit, v).named(instance);
            self.0.push(Said { reading, means: None });
        }
    }

    /// `word` is what is kept, `text` what a check says.
    fn word(&mut self, metric: &str, instance: &str, word: &str, state: State, text: impl Into<String>) {
        let reading = Reading::text(metric, instance, word).named(instance);
        self.0.push(Said {
            reading,
            means: Some((state, text.into())),
        });
    }

    fn up(&mut self, metric: &str, seconds: Option<f64>) {
        if let Some(s) = seconds {
            let reading = Reading::gauge(metric, "", "s", s);
            let means = Some((State::Ok, up_for(s)));
            self.0.push(Said { reading, means });
        }
    }
}

fn percent(used: Option<f64>, total: Option<f64>) -> Option<f64> {
    Some(100.0 * used? / total.filter(|t| *t > 0.0)?)
}

/// The first few names.
fn names(all: &[&str]) -> String {
    let shown = all.iter().take(NAMED).copied().collect::<Vec<_>>().join(", ");
    match all.len().saturating_sub(NAMED) {
        0 => shown,
        more => format!("{shown} and {more} more"),
    }
}

/// Is it there and is it its time to run?
fn here(m: &Machine) -> bool {
    m.gone_at.is_none()
}

/// What was said, by host. Only hosts that are linked.
pub fn all(k: &Known, watched: &Watched, app: &str, at: i64) -> BTreeMap<i64, Vec<Said>> {
    let mut out: BTreeMap<i64, Values> = BTreeMap::new();
    of_cluster(out.entry(k.cluster.host_id).or_default(), k, watched);
    for s in &k.storages {
        let host = if s.node.is_empty() {
            Some(k.cluster.host_id)
        } else {
            k.nodes.iter().find(|n| n.name == s.node).and_then(|n| n.host_id)
        };
        if let Some(host) = host {
            let node = k.nodes.iter().find(|n| n.name == s.node);
            of_storage(out.entry(host).or_default(), s, node);
        }
    }
    for n in &k.nodes {
        if let Some(host) = n.host_id {
            of_node(out.entry(host).or_default(), n, k.cluster.single);
        }
    }
    for m in k.machines.iter().filter(|m| here(m)) {
        if let Some(host) = m.host_id {
            of_machine(out.entry(host).or_default(), m, app, at);
        }
    }
    out.into_iter().map(|(host, v)| (host, v.0)).collect()
}

fn of_cluster(out: &mut Values, k: &Known, watched: &Watched) {
    let c = &k.cluster;
    match c.quorum {
        Some(true) => out.word("virt_quorum", "", "yes", State::Ok, "The cluster has a quorum"),
        Some(false) => out.word(
            "virt_quorum",
            "",
            "no",
            State::Critical,
            "No quorum: too few nodes are there, so no machine can be started or changed",
        ),
        None => {}
    }
    if !c.single {
        let own = |n: &&Node| !n.host_id.is_some_and(|h| watched.nodes.contains(&h));
        let off: Vec<&str> = k
            .nodes
            .iter()
            .filter(|n| !n.online)
            .filter(own)
            .map(|n| n.name.as_str())
            .collect();
        let (state, text) = match off[..] {
            [] => {
                let (on, all) = (k.nodes.iter().filter(|n| n.online).count(), k.nodes.len());
                (State::Ok, format!("{on} of {all} nodes are online"))
            }
            [one] => (State::Critical, format!("{one} is offline")),
            _ => (State::Critical, format!("{} are offline", names(&off))),
        };
        let word = if off.is_empty() {
            "none offline"
        } else {
            "some offline"
        };
        out.word("virt_nodes", "", word, state, text);
    }
    if let Some(ceph) = &c.ceph {
        let (state, text) = match ceph.as_str() {
            "HEALTH_OK" => (State::Ok, "Ceph is healthy"),
            "HEALTH_WARN" => (State::Warning, "Ceph has warnings"),
            "HEALTH_ERR" => (State::Critical, "Ceph has errors"),
            _ => (State::Unknown, "Ceph says something that Sentinel does not know"),
        };
        out.word("virt_ceph", "", ceph, state, text);
    }
    let cared: Vec<&Machine> = k.machines.iter().filter(|m| here(m) && m.ha.is_some()).collect();
    if !cared.is_empty() {
        let bad = |m: &&&Machine| matches!(m.ha.as_deref(), Some("error" | "fence" | "recovery"));
        let bad: Vec<&str> = cared.iter().filter(bad).map(|m| m.name.as_str()).collect();
        if bad.is_empty() {
            let text = format!("It looks after {} machines", cared.len());
            out.word(
                "virt_ha",
                "",
                "ok",
                State::Ok,
                text.replace(" 1 machines", " 1 machine"),
            );
        } else {
            let text = format!("It could not keep these running: {}", names(&bad));
            out.word("virt_ha", "", "error", State::Critical, text);
        }
    }
    let wanted = || k.machines.iter().filter(|m| here(m) && !m.ignored);
    if wanted().any(|m| m.backup_at.is_some() || m.covered == Some(true)) {
        let own = |m: &&Machine| !m.host_id.is_some_and(|h| watched.backups.contains(&h));
        let failed: Vec<&str> = wanted()
            .filter(|m| m.backup_ok == Some(false))
            .filter(own)
            .map(|m| m.name.as_str())
            .collect();
        if failed.is_empty() {
            out.word("virt_backups", "", "ok", State::Ok, "No backup failed");
        } else {
            let text = format!("The last backup failed: {}", names(&failed));
            out.word("virt_backups", "", "failed", State::Warning, text);
        }
    }
    if wanted().any(|m| m.covered.is_some()) {
        let none: Vec<&str> = wanted()
            .filter(|m| m.covered == Some(false))
            .map(|m| m.name.as_str())
            .collect();
        if none.is_empty() {
            out.word(
                "virt_no_backup_job",
                "",
                "none",
                State::Ok,
                "A backup job covers every machine",
            );
        } else {
            let text = format!("No backup job covers {}", names(&none));
            out.word("virt_no_backup_job", "", "some", State::Warning, text);
        }
    }
}

fn of_storage(out: &mut Values, s: &Storage, node: Option<&Node>) {
    if node.is_some_and(|n| !n.online) {
        return;
    }
    if let Some(health) = &s.health {
        let (state, text) = match health.as_str() {
            "ONLINE" => (State::Ok, "All its disks are fine".to_owned()),
            "DEGRADED" => (
                State::Warning,
                "DEGRADED: a disk is missing or broken, and it still works".to_owned(),
            ),
            bad => (State::Critical, bad.to_owned()),
        };
        out.word("virt_pool_state", &s.name, health, state, text);
    }
    // A pool is asked about its disks; how full it is is told by the storage on it.
    if s.kind == super::POOL {
        return;
    }
    let (word, state, text) = if s.active {
        ("yes", State::Ok, "It can be reached")
    } else {
        ("no", State::Critical, "It cannot be reached")
    };
    out.word("virt_storage_state", &s.name, word, state, text);
    // The folder that Proxmox makes on the disk of its system is as full as that.
    let same_disk =
        node.is_some_and(|n| s.kind == "Directory" && n.disk_total.is_some() && n.disk_total == s.total);
    if same_disk {
        return;
    }
    if s.active {
        out.number("virt_storage_pct", &s.name, "%", percent(s.used, s.total));
    } else {
        out.word(
            "virt_storage_pct",
            &s.name,
            "not known",
            State::Unknown,
            "It cannot be reached",
        );
    }
}

fn of_node(out: &mut Values, n: &Node, single: bool) {
    if !single {
        if n.online {
            out.word("virt_node_state", "", "online", State::Ok, "The cluster sees it");
        } else {
            out.word(
                "virt_node_state",
                "",
                "offline",
                State::Critical,
                "The other nodes do not see it",
            );
        }
    }
    if !n.online {
        return;
    }
    out.number("virt_node_cpu_pct", "", "%", n.cpu_pct);
    out.number(
        "virt_node_memory_pct",
        "",
        "%",
        percent(n.memory_used, n.memory_total),
    );
    out.number("virt_node_disk_pct", "", "%", percent(n.disk_used, n.disk_total));
    out.up("virt_node_uptime", n.uptime);
    match n.updates {
        Some(0) => out.word("virt_node_updates", "", "0", State::Ok, "No updates wait"),
        Some(1) => out.word("virt_node_updates", "", "1", State::Warning, "1 update waits"),
        Some(u) => out.word(
            "virt_node_updates",
            "",
            &u.to_string(),
            State::Warning,
            format!("{u} updates wait"),
        ),
        None => {}
    }
}

fn of_machine(out: &mut Values, m: &Machine, app: &str, at: i64) {
    let (word, state, text) = match m.status.as_str() {
        "running" => ("running", State::Ok, format!("It runs on {}", m.node)),
        "paused" => ("paused", State::Warning, format!("It is paused on {}", m.node)),
        "stopped" => match m.off_why.as_deref() {
            Some("itself") => (
                "off",
                State::Critical,
                format!("It stopped, and nobody switched it off in {app}"),
            ),
            Some(why) => ("off", State::Ok, off_words(why, m.off_by.as_deref(), app)),
            None => (
                "off",
                State::Unknown,
                "It is off, and it is not known yet why".to_owned(),
            ),
        },
        _ => (
            "unknown",
            State::Unknown,
            format!("Its node {} is offline", m.node),
        ),
    };
    out.word("virt_vm_state", "", word, state, text);
    if m.status == "running" {
        out.number("virt_vm_cpu_pct", "", "%", m.cpu_pct);
        out.number(
            "virt_vm_memory_pct",
            "",
            "%",
            percent(m.memory_used, m.memory_total),
        );
        if m.container {
            out.number("virt_vm_disk_pct", "", "%", percent(m.disk_used, m.disk_total));
        }
    } else {
        // Nothing to measure is not the same as gone.
        let mut still = |metric: &str| out.word(metric, "", "off", State::Ok, "It does not run");
        still("virt_vm_cpu_pct");
        still("virt_vm_memory_pct");
        if m.container {
            still("virt_vm_disk_pct");
        }
    }
    let old = |since: i64| at - since > BACKUP_DAYS * DAY;
    let days = |since: i64| (at - since) / DAY;
    let (word, state, text) = match (m.backup_at, m.backup_ok) {
        (Some(_), Some(false)) => ("failed", State::Warning, "The last backup failed".to_owned()),
        (Some(t), _) if old(t) => (
            "old",
            State::Warning,
            format!("The last backup was {} days ago", days(t)),
        ),
        (Some(t), _) => {
            let text = match days(t) {
                0 => "The last backup was in the last 24 hours".to_owned(),
                1 => "The last backup was yesterday".to_owned(),
                d => format!("The last backup was {d} days ago"),
            };
            ("ok", State::Ok, text)
        }
        (None, _) if m.covered == Some(true) => (
            "waiting",
            State::Ok,
            "A backup job covers it, and has not run yet as far as the log goes back".to_owned(),
        ),
        // Nothing to watch: nobody makes backups of it.
        _ => return,
    };
    out.word("virt_vm_backup", "", word, state, text);
}

/// Why a machine is off, when that is all right.
pub fn off_words(why: &str, by: Option<&str>, app: &str) -> String {
    match (why, by) {
        ("person", Some(by)) if !by.is_empty() => format!("{by} switched it off in {app}"),
        ("person", _) => format!("It was switched off in {app}"),
        ("backup", _) => format!("{app} keeps it off for a moment, such as for a backup"),
        _ => "It was off already when Sentinel saw it first".to_owned(),
    }
}

/// What can be watched on a host, with how it is now.
pub fn samples(library: &Library, app: &str, said: &[Said]) -> Vec<Sample> {
    let Some(profile) = library.pick_virt(app) else {
        return Vec::new();
    };
    let checks = profile.checks.iter().filter(|(_, c)| c.virt);
    checks
        .flat_map(|(id, c)| {
            let of = said.iter().filter(|s| s.reading.measured.metric == c.metric);
            of.map(move |s| Sample {
                value: s.reading.measured.value,
                word: s.means.clone(),
                ..health::sample(id, c, &s.reading.measured.instance)
            })
        })
        .collect()
}
