//! Asks hypervisors about their nodes, machines, storage and backups (phase 5,
//! section G). Every kind becomes the same answer; what is a problem is for
//! the server to say. Proxmox is the first.
//!
//! This crate only sends requests that read (GET), over HTTPS, and the token
//! goes only to the cluster it was entered for. What comes back is not
//! trusted: its size, the time it takes, how many there are and the length of
//! names are limited. Developer notes: `v2/docs/dev/virtualization.md`.

pub mod http;
pub mod proxmox;
pub mod tls;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::net::IpAddr;
use std::time::{Duration, Instant};

use zeroize::Zeroizing;

pub use http::{Address, Client};
pub use tls::{Fingerprint, Unknown};

/// The longest name that is kept.
const MAX_NAME: usize = 200;
/// So many of each are kept.
pub const MAX_NODES: usize = 200;
/// Virtual machines and containers of a cluster.
pub const MAX_MACHINES: usize = 10_000;
/// Storages, each on each node counted once.
pub const MAX_STORAGES: usize = 2_000;

/// The hypervisors that Sentinel can ask.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum App {
    /// Proxmox VE.
    Proxmox,
}

impl App {
    /// All of them.
    pub const ALL: [Self; 1] = [Self::Proxmox];

    /// From the word in the settings of a check.
    pub fn parse(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|a| a.as_str() == word)
    }

    /// The word.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Proxmox => "proxmox",
        }
    }

    /// Its name for people.
    pub fn name(self) -> &'static str {
        match self {
            Self::Proxmox => "Proxmox",
        }
    }

    /// Where its API is when nobody says otherwise.
    pub fn port(self) -> u16 {
        match self {
            Self::Proxmox => 8006,
        }
    }
}

/// How to get in.
#[derive(Clone)]
pub struct Login {
    /// Which token, such as `sentinel@pve!monitoring`.
    pub id: String,
    /// Its secret.
    pub secret: Zeroizing<String>,
}

impl std::fmt::Debug for Login {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Login")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

/// Why a hypervisor did not say what was asked.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum VirtError {
    /// The address or the token cannot be used. Nothing was sent.
    #[error("{0}")]
    Address(String),
    /// Nothing came back.
    #[error("No answer: {0}.")]
    Quiet(String),
    /// Nobody vouches for its certificate. The token was not sent.
    #[error("Its certificate is not the one that was accepted.")]
    Certificate(Box<Unknown>),
    /// The token is wrong, or was deleted.
    #[error("It refused the token.")]
    Refused,
    /// The token may not read this.
    #[error("The token may not read this.")]
    Forbidden,
    /// It has no such thing: an older or a newer version.
    #[error("It does not know this question.")]
    Missing,
    /// It answered with an error.
    #[error("It answered with status {0}.")]
    Status(u16),
    /// It answered something else than expected.
    #[error("{0}")]
    Odd(String),
}

impl VirtError {
    /// Another node of the cluster may answer.
    fn elsewhere(&self) -> bool {
        matches!(self, Self::Quiet(_) | Self::Certificate(_) | Self::Status(_))
    }
}

/// How a machine is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Status {
    /// It runs.
    Running,
    /// It is off.
    Stopped,
    /// It stands still in memory.
    Paused,
    /// Its node does not say.
    Unknown,
}

impl Status {
    /// The word.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Stopped => "stopped",
            Self::Paused => "paused",
            Self::Unknown => "unknown",
        }
    }

    /// From the word.
    pub fn parse(word: &str) -> Self {
        match word {
            "running" => Self::Running,
            "stopped" => Self::Stopped,
            "paused" | "suspended" => Self::Paused,
            _ => Self::Unknown,
        }
    }
}

/// What is used, and of how much.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Use {
    /// Bytes.
    pub used: f64,
    /// Bytes.
    pub total: f64,
}

impl Use {
    /// `None` when there is nothing to use.
    fn of(used: Option<f64>, total: Option<f64>) -> Option<Self> {
        match (used, total) {
            (Some(used), Some(total)) if total > 0.0 && used >= 0.0 => Some(Self { used, total }),
            _ => None,
        }
    }

    /// How full it is.
    pub fn percent(self) -> f64 {
        100.0 * self.used / self.total
    }
}

/// A server that machines run on.
#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    /// Name.
    pub name: String,
    /// The rest of the cluster sees it.
    pub online: bool,
    /// Its address in the cluster.
    pub address: Option<IpAddr>,
    /// Percent of all its CPUs.
    pub cpu: Option<f64>,
    /// CPU threads.
    pub cpus: Option<f64>,
    /// Memory.
    pub memory: Option<Use>,
    /// The disk of its system.
    pub disk: Option<Use>,
    /// Seconds.
    pub uptime: Option<f64>,
}

/// A virtual machine or a container.
#[derive(Debug, Clone, PartialEq)]
pub struct Machine {
    /// Its number, the same wherever it runs in the cluster.
    pub id: u32,
    /// Name.
    pub name: String,
    /// It shares the kernel of its node.
    pub container: bool,
    /// Where it runs, or ran last.
    pub node: String,
    /// How it is.
    pub status: Status,
    /// Percent of its CPUs.
    pub cpu: Option<f64>,
    /// Its CPUs.
    pub cpus: Option<f64>,
    /// Memory.
    pub memory: Option<Use>,
    /// What is used of the disk; only known for a container.
    pub disk: Option<Use>,
    /// Size of the disk (bytes).
    pub disk_size: Option<f64>,
    /// Seconds.
    pub uptime: Option<f64>,
    /// Its tags.
    pub tags: Vec<String>,
    /// How high availability sees it; `None` when that does not look after it.
    pub ha: Option<String>,
    /// The hypervisor is busy with it, such as with a backup.
    pub busy: bool,
}

/// Something that machines are stored on.
#[derive(Debug, Clone, PartialEq)]
pub struct Storage {
    /// Name.
    pub name: String,
    /// `None`: all nodes have the same.
    pub node: Option<String>,
    /// For people, such as `NFS`.
    pub kind: String,
    /// It can be reached.
    pub active: bool,
    /// How much is on it.
    pub space: Option<Use>,
}

/// What a cluster says all the time.
#[derive(Debug, Clone, PartialEq)]
pub struct Now {
    /// How long the first answer took.
    pub time: Duration,
    /// The name of the cluster, or of the only node.
    pub name: String,
    /// More than half of the nodes are there; `None` for a node on its own.
    pub quorum: Option<bool>,
    /// Ceph, such as `HEALTH_OK`; `None` without it.
    pub ceph: Option<String>,
    /// Nodes, by name.
    pub nodes: Vec<Node>,
    /// Machines, by number. Templates are left out.
    pub machines: Vec<Machine>,
    /// Storage, by name.
    pub storages: Vec<Storage>,
    /// The address that answered.
    pub from: Address,
    /// Parts that should have been read and were not, and why.
    pub failed: Vec<(&'static str, VirtError)>,
}

impl Now {
    /// One node that is in no cluster.
    pub fn single(&self) -> bool {
        self.quorum.is_none() && self.nodes.len() <= 1
    }
}

/// How one is told from all others.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Identity {
    /// The UUID that its system finds too.
    pub uuid: Option<String>,
    /// Hardware addresses of its network cards, as `bc:24:11:00:00:01`.
    pub macs: Vec<String>,
    /// Addresses it has, if it says so.
    pub addresses: Vec<IpAddr>,
}

/// How the last backup of a machine went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Backup {
    /// When it ended (Unix seconds).
    pub at: i64,
    /// It is there.
    pub ok: bool,
}

/// A pool of disks that a node looks after itself.
#[derive(Debug, Clone, PartialEq)]
pub struct Pool {
    /// Name.
    pub name: String,
    /// Such as `ONLINE` or `DEGRADED`.
    pub health: String,
    /// How much is on it.
    pub space: Option<Use>,
}

/// What changes slowly about a node.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NodeMore {
    /// Version of the hypervisor.
    pub version: Option<String>,
    /// Updates that wait; `None` when the token may not see them.
    pub updates: Option<usize>,
    /// ZFS pools; `None` when it did not say.
    pub pools: Option<Vec<Pool>>,
    /// Certificates it may show when it is asked itself.
    pub certificates: BTreeSet<Fingerprint>,
}

/// What changes slowly.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Slow {
    /// By name, those that are online.
    pub nodes: BTreeMap<String, NodeMore>,
    /// Machines that no backup job covers; `None` when it did not say.
    pub uncovered: Option<BTreeSet<u32>>,
    /// The newest backup of each machine, as far back as its log goes.
    pub backups: BTreeMap<u32, Backup>,
    /// By the number of the machine; only those that could be read.
    pub identities: BTreeMap<u32, Identity>,
}

/// What was read before and does not change, so it is not asked again.
#[derive(Debug, Default)]
pub struct Memory {
    identities: HashMap<u32, (Instant, bool, Identity)>,
    logs: HashMap<String, Vec<(u32, bool)>>,
}

/// What is said of a cluster before it is added.
#[derive(Debug, Clone, PartialEq)]
pub struct About {
    /// Its version.
    pub version: Option<String>,
    /// The token can do more than read.
    pub can_change: bool,
}

/// Who is to be asked: the address that was entered, and then other nodes.
#[derive(Debug, Clone)]
pub struct Cluster {
    /// Which hypervisor.
    pub app: App,
    /// The first that answers is used.
    pub addresses: Vec<Address>,
    /// How to get in.
    pub login: Login,
}

impl Client {
    /// Asks what changes all the time.
    pub async fn now(&self, cluster: &Cluster) -> Result<Now, VirtError> {
        match cluster.app {
            App::Proxmox => proxmox::now(self, cluster).await,
        }
    }

    /// Asks what changes slowly, or is much work. `now` says what there is.
    pub async fn slow(&self, cluster: &Cluster, now: &Now, memory: &mut Memory, at: i64) -> Slow {
        match cluster.app {
            App::Proxmox => proxmox::slow(self, cluster, now, memory, at).await,
        }
    }

    /// Whether this is the hypervisor a person says it is, and the token may
    /// read what is needed.
    pub async fn about(&self, cluster: &Cluster) -> Result<About, VirtError> {
        match cluster.app {
            App::Proxmox => proxmox::about(self, cluster).await,
        }
    }

    /// Who switched a machine off in the hypervisor lately; `None` when it
    /// stopped by itself, or from within.
    pub async fn stopped_by(
        &self,
        cluster: &Cluster,
        from: &Address,
        machine: &Machine,
        since: i64,
    ) -> Result<Option<String>, VirtError> {
        match cluster.app {
            App::Proxmox => proxmox::stopped_by(self, cluster, from, machine, since).await,
        }
    }
}

/// A name from a hypervisor, on one line and not too long.
pub(crate) fn clean(name: &str) -> String {
    let line: String = name
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(MAX_NAME)
        .collect();
    line.trim().to_owned()
}
