//! Hypervisors (phase 5, G1 to G5, I6): looking at one that is not in
//! Sentinel yet, adding it, and its machines as hosts; the page
//! Virtualization, and where a host runs. Developer notes:
//! `v2/docs/dev/virtualization.md`.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::Duration;

use axum::extract::{Path, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use sentinel_store::audit::{Actor, AuditEvent, Origin, Outcome};
use sentinel_store::virt::{self as store, Machine, Node, Thing, Which};
use sentinel_virt::{App, Client, Memory, Now, Slow, VirtError};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::PgConnection;
use tokio::sync::Semaphore;
use utoipa::ToSchema;
use zeroize::Zeroizing;

use super::auth::{Caller, field_error};
use super::devices::offer;
use super::found::{ChangedReply, NotAdded, in_words, refused};
use super::hosts::host_error;
use super::ports::seen;
use super::services::service_error;
use super::{ApiError, ApiJson, AppState};
use crate::access::{Permission, Scope};
use crate::connections::parents::by_hypervisor;
use crate::credentials::Named;
use crate::devices::profiles;
use crate::hosts::{CheckMode, HostError, HostInput, HostKind, Hosts, MAX_ADDRESSES};
use crate::services::{SecretChanges, ServiceError, ServiceInput, ServiceKind, Services};
use crate::virt::round::{self, Brought};
use crate::virt::said::{self, Known, Watched};
use crate::virt::{self, KEY, Settings};

/// Looks at once, for everyone together.
static LOOKS: Semaphore = Semaphore::const_new(4);
/// Who its machines are is worth waiting for, up to this.
const SLOW_TAKES: Duration = Duration::from_secs(30);
/// No secret is longer.
const LONGEST: usize = 4096;
/// Most machines added or ignored in one request.
const AT_ONCE: usize = 100;
/// The newest moves of a machine.
const MOVES: i64 = 20;

/// Routes merged into `/api/v2`.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/virtualization", get(list).post(add))
        .route("/virtualization/test", post(test))
        .route("/virtualization/machines", get(machines))
        .route("/virtualization/machines/add", post(add_machines))
        .route("/virtualization/machines/ignore", post(ignore))
        .route("/virtualization/machines/restore", post(restore))
        .route("/virtualization/machines/{id}/same", post(same_machine))
        .route("/virtualization/nodes/{id}/same", post(same_node))
        .route("/virtualization/nodes/{id}/add", post(add_node))
}

/// Routes of one host.
pub fn host_routes() -> Router<AppState> {
    Router::new().route("/{id}/virtualization", get(of_host))
}

// ---------------------------------------------------------------------------
// What there is

/// A host beside what it is in the hypervisor.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = VirtHost)]
pub struct HostRef {
    /// Id.
    pub id: i64,
    /// Name.
    pub name: String,
    /// How it is, such as `up`.
    pub state: String,
}

/// The hosts that someone may see, of those that are asked about.
struct Hosted(HashMap<i64, HostRef>);

impl Hosted {
    async fn load(conn: &mut PgConnection, scope: &Scope, ids: Vec<i64>) -> Result<Self, ApiError> {
        let ids: Vec<i64> = ids.into_iter().collect::<HashSet<_>>().into_iter().collect();
        let all = store::hosts(conn, &ids).await.map_err(ApiError::internal)?;
        let mine = all.into_values().filter(|h| scope.sees_folder(h.folder_id));
        let view = |h: store::HostRef| HostRef {
            id: h.id,
            name: h.name,
            state: h.state,
        };
        Ok(Self(mine.map(|h| (h.id, view(h))).collect()))
    }

    fn of(&self, id: Option<i64>) -> Option<HostRef> {
        self.0.get(&id?).cloned()
    }

    /// There is one, and this person may not see it.
    fn hides(&self, id: Option<i64>) -> bool {
        id.is_some_and(|id| !self.0.contains_key(&id))
    }
}

/// A node of a cluster.
#[derive(Debug, Serialize, ToSchema)]
pub struct VirtNode {
    /// Id.
    pub id: i64,
    /// Name.
    pub name: String,
    /// The host that it is.
    pub host: Option<HostRef>,
    /// It is a host that you may not see.
    pub hidden: bool,
    /// The host that it may be: only the name or the address is the same.
    pub same: Option<HostRef>,
    /// The cluster sees it.
    pub online: bool,
    /// Percent of its CPUs.
    pub cpu_pct: Option<f64>,
    /// Its CPUs.
    pub cpus: Option<f64>,
    /// Bytes.
    pub memory_used: Option<f64>,
    /// Bytes.
    pub memory_total: Option<f64>,
    /// Bytes, on the disk of its system.
    pub disk_used: Option<f64>,
    /// Bytes.
    pub disk_total: Option<f64>,
    /// Seconds.
    pub uptime: Option<f64>,
    /// Version.
    pub version: Option<String>,
    /// Updates that wait; `null` when the token may not see them.
    pub updates: Option<i32>,
    /// Machines that run on it.
    pub running: usize,
    /// All machines on it.
    pub machines: usize,
}

/// What nodes store on.
#[derive(Debug, Serialize, ToSchema)]
pub struct VirtStorage {
    /// Id.
    pub id: i64,
    /// Name.
    pub name: String,
    /// On which node; `null` when all have the same.
    pub node: Option<String>,
    /// For people, such as `NFS`.
    pub kind: String,
    /// It can be reached.
    pub active: bool,
    /// Bytes.
    pub used: Option<f64>,
    /// Bytes.
    pub total: Option<f64>,
    /// What a pool of disks says of itself, such as `ONLINE`.
    pub health: Option<String>,
    /// The check that watches it, the worst if there are more.
    pub service_id: Option<i64>,
    /// How that is.
    pub state: Option<String>,
}

/// A cluster, or a node that is in none.
#[derive(Debug, Serialize, ToSchema)]
pub struct VirtCluster {
    /// The host that stands for it.
    pub id: i64,
    /// Name.
    pub name: String,
    /// One node that is in no cluster.
    pub single: bool,
    /// Which hypervisor: `proxmox`.
    pub app: String,
    /// Its name: `Proxmox`.
    pub app_name: String,
    /// Version.
    pub version: Option<String>,
    /// Its address.
    pub url: String,
    /// The check of whether it answers.
    pub service_id: i64,
    /// How that is.
    pub state: String,
    /// What it said last.
    pub output: String,
    /// When it was read last (Unix seconds).
    pub read_at: Option<i64>,
    /// More than half of its nodes are there; `null` without a cluster.
    pub quorum: Option<bool>,
    /// Such as `HEALTH_OK`; `null` without Ceph.
    pub ceph: Option<String>,
    /// Its nodes.
    pub nodes: Vec<VirtNode>,
    /// What they store on.
    pub storages: Vec<VirtStorage>,
    /// Machines that no backup job covers; `null` when it did not say.
    pub not_backed_up: Option<usize>,
}

/// The clusters of this person, by the id of their host.
async fn clusters(
    conn: &mut PgConnection,
    scope: &Scope,
) -> Result<Vec<(store::Cluster, Settings)>, ApiError> {
    let all = store::clusters(conn).await.map_err(ApiError::internal)?;
    let mine = all.into_iter().filter(|c| scope.sees_folder(c.folder_id));
    Ok(mine
        .filter_map(|c| Settings::parse(&c.params).ok().map(|s| (c, s)))
        .collect())
}

fn name_of(c: &store::Cluster) -> String {
    c.name.clone().unwrap_or_else(|| c.host.clone())
}

/// Clusters and single nodes, with what they store on.
#[utoipa::path(get, path = "/api/v2/virtualization", tag = "devices",
    responses((status = 200, body = [VirtCluster])))]
pub async fn list(State(state): State<AppState>, caller: Caller) -> Result<Json<Vec<VirtCluster>>, ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let clusters = clusters(&mut conn, &caller.access.scope).await?;
    let ids: Vec<i64> = clusters.iter().map(|(c, _)| c.host_id).collect();
    let nodes = store::nodes(&mut conn).await.map_err(ApiError::internal)?;
    let storages = store::storages(&mut conn).await.map_err(ApiError::internal)?;
    let which = Which {
        clusters: Some(&ids),
        ..Which::default()
    };
    let mut machines = store::machines(&mut conn, &which)
        .await
        .map_err(ApiError::internal)?;
    machines.retain(|m| m.gone_at.is_none());
    let hosts: Vec<i64> = nodes
        .iter()
        .flat_map(|n| [n.host_id, n.same_id])
        .flatten()
        .collect();
    let hosts = Hosted::load(&mut conn, &caller.access.scope, hosts).await?;
    let node = |n: &Node| {
        let n = n.clone();
        VirtNode {
            running: machines
                .iter()
                .filter(on_node(&n))
                .filter(|m| m.status == "running")
                .count(),
            machines: machines.iter().filter(on_node(&n)).count(),
            host: hosts.of(n.host_id),
            hidden: hosts.hides(n.host_id),
            same: hosts.of(n.same_id),
            id: n.id,
            name: n.name,
            online: n.online,
            cpu_pct: n.cpu_pct,
            cpus: n.cpus,
            memory_used: n.memory_used,
            memory_total: n.memory_total,
            disk_used: n.disk_used,
            disk_total: n.disk_total,
            uptime: n.uptime,
            version: n.version,
            updates: n.updates,
        }
    };
    let storage = |s: &store::Storage| VirtStorage {
        id: s.id,
        name: s.name.clone(),
        node: Some(s.node.clone()).filter(|n| !n.is_empty()),
        kind: s.kind.clone(),
        active: s.active,
        used: s.used,
        total: s.total,
        health: s.health.clone(),
        service_id: s.service_id,
        state: s.state.clone(),
    };
    let view = |(c, settings): (store::Cluster, Settings)| {
        let wanted = || {
            machines
                .iter()
                .filter(|m| m.cluster_id == c.host_id && !m.ignored)
        };
        let said = wanted().any(|m| m.covered.is_some());
        VirtCluster {
            id: c.host_id,
            name: name_of(&c),
            single: c.single,
            app: settings.app.as_str().to_owned(),
            app_name: settings.app.name().to_owned(),
            url: settings.address.to_string(),
            nodes: nodes
                .iter()
                .filter(|n| n.cluster_id == c.host_id)
                .map(node)
                .collect(),
            storages: storages
                .iter()
                .filter(|s| s.cluster_id == c.host_id)
                .map(storage)
                .collect(),
            not_backed_up: said.then(|| wanted().filter(|m| m.covered == Some(false)).count()),
            version: c.version,
            service_id: c.service_id,
            state: c.state,
            output: c.output,
            read_at: c.read_at,
            quorum: c.quorum,
            ceph: c.ceph,
        }
    };
    Ok(Json(clusters.into_iter().map(view).collect()))
}

fn on_node(n: &Node) -> impl Fn(&&Machine) -> bool {
    |m| m.cluster_id == n.cluster_id && m.node == n.name
}

/// The last backup of a machine.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct VirtBackup {
    /// When (Unix seconds).
    pub at: i64,
    /// It worked.
    pub ok: bool,
}

/// The host that a machine may be.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct VirtSame {
    /// The host.
    #[serde(flatten)]
    pub host: HostRef,
    /// What is the same: `name` or `address`.
    pub by: String,
}

/// A virtual machine or a container.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct VirtMachine {
    /// Id.
    pub id: i64,
    /// Its cluster.
    pub cluster: Named,
    /// Its number there.
    pub vmid: i64,
    /// Name.
    pub name: String,
    /// `vm` or `container`.
    pub kind: &'static str,
    /// Where it is.
    pub node: String,
    /// `running`, `stopped`, `paused` or `unknown` (its node is offline).
    pub status: String,
    /// Percent of its CPUs.
    pub cpu_pct: Option<f64>,
    /// Its CPUs.
    pub cpus: Option<f64>,
    /// Bytes.
    pub memory_used: Option<f64>,
    /// Bytes.
    pub memory_total: Option<f64>,
    /// Bytes.
    pub disk_total: Option<f64>,
    /// Seconds.
    pub uptime: Option<f64>,
    /// Its addresses, as far as they are known.
    pub addresses: Vec<String>,
    /// Its tags in the hypervisor.
    pub tags: Vec<String>,
    /// High availability starts it on another node.
    pub ha: bool,
    /// The last backup, as far back as the log goes.
    pub backup: Option<VirtBackup>,
    /// A backup job covers it; `null` when it did not say.
    pub covered: Option<bool>,
    /// The host that it is.
    pub host: Option<HostRef>,
    /// It is a host that you may not see.
    pub hidden: bool,
    /// The host that it may be, which a person has to say.
    pub same: Option<VirtSame>,
    /// Nobody wants it in Sentinel.
    pub ignored: bool,
    /// Since when it is deleted (Unix seconds).
    pub gone_at: Option<i64>,
}

fn machine(m: &Machine, cluster: &str, hosts: &Hosted) -> VirtMachine {
    let same = hosts.of(m.same_id).filter(|_| m.host_id.is_none());
    VirtMachine {
        id: m.id,
        cluster: Named {
            id: m.cluster_id,
            name: cluster.to_owned(),
        },
        vmid: m.vmid,
        name: m.name.clone(),
        kind: if m.container { "container" } else { "vm" },
        node: m.node.clone(),
        status: m.status.clone(),
        cpu_pct: m.cpu_pct,
        cpus: m.cpus,
        memory_used: m.memory_used,
        memory_total: m.memory_total,
        disk_total: m.disk_total,
        uptime: m.uptime,
        addresses: m.addresses.clone(),
        tags: m.tags.clone(),
        ha: m.ha.is_some(),
        backup: m.backup_at.map(|at| VirtBackup {
            at,
            ok: m.backup_ok != Some(false),
        }),
        covered: m.covered,
        host: hosts.of(m.host_id),
        hidden: hosts.hides(m.host_id),
        same: same.map(|host| VirtSame {
            host,
            by: m.same_by.clone().unwrap_or_default(),
        }),
        ignored: m.ignored,
        gone_at: m.gone_at,
    }
}

/// Every machine of every cluster. A deleted one stays as long as it is a
/// host.
#[utoipa::path(get, path = "/api/v2/virtualization/machines", tag = "devices",
    responses((status = 200, body = [VirtMachine])))]
pub async fn machines(
    State(state): State<AppState>,
    caller: Caller,
) -> Result<Json<Vec<VirtMachine>>, ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let clusters = clusters(&mut conn, &caller.access.scope).await?;
    let names: HashMap<i64, String> = clusters.iter().map(|(c, _)| (c.host_id, name_of(c))).collect();
    let ids: Vec<i64> = names.keys().copied().collect();
    let which = Which {
        clusters: Some(&ids),
        ..Which::default()
    };
    let mut all = store::machines(&mut conn, &which)
        .await
        .map_err(ApiError::internal)?;
    all.retain(|m| m.gone_at.is_none() || m.host_id.is_some());
    let hosts: Vec<i64> = all
        .iter()
        .flat_map(|m| [m.host_id, m.same_id])
        .flatten()
        .collect();
    let hosts = Hosted::load(&mut conn, &caller.access.scope, hosts).await?;
    Ok(Json(
        all.iter()
            .map(|m| machine(m, &names[&m.cluster_id], &hosts))
            .collect(),
    ))
}

/// From one node to another.
#[derive(Debug, Serialize, ToSchema)]
pub struct VirtMove {
    /// When (Unix seconds).
    pub at: i64,
    /// From this node.
    pub from: String,
    /// To this one.
    pub to: String,
}

/// A host that is a machine.
#[derive(Debug, Serialize, ToSchema)]
pub struct HostMachine {
    /// The machine.
    #[serde(flatten)]
    pub machine: VirtMachine,
    /// The host that its node is.
    pub node_host: Option<HostRef>,
    /// On this node since (Unix seconds); `null` since before it was seen
    /// first.
    pub since: Option<i64>,
    /// The newest first.
    pub moves: Vec<VirtMove>,
}

/// What runs on a node.
#[derive(Debug, Serialize, ToSchema)]
pub struct OnNode {
    /// Id.
    pub id: i64,
    /// Name.
    pub name: String,
    /// As in a machine.
    pub status: String,
    /// It starts on another node when this one fails.
    pub ha: bool,
    /// The host that it is.
    pub host: Option<HostRef>,
}

/// A host that is a node.
#[derive(Debug, Serialize, ToSchema)]
pub struct HostNode {
    /// Its name in the cluster.
    pub name: String,
    /// The cluster.
    pub cluster: Named,
    /// What is on it.
    pub machines: Vec<OnNode>,
}

/// What a hypervisor knows of a host.
#[derive(Debug, Default, Serialize, ToSchema)]
pub struct HostVirt {
    /// It is a machine.
    pub machine: Option<HostMachine>,
    /// It is a node.
    pub node: Option<HostNode>,
}

/// Where a host runs, and what runs on it.
#[utoipa::path(get, path = "/api/v2/hosts/{id}/virtualization", tag = "devices",
    params(("id" = i64, Path, description = "Host id")),
    responses((status = 200, body = HostVirt), (status = 404, body = super::ErrorBody)))]
pub async fn of_host(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<Json<HostVirt>, ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    seen(&mut conn, &caller, id).await?;
    let names: HashMap<i64, String> = store::clusters(&mut conn)
        .await
        .map_err(ApiError::internal)?
        .iter()
        .map(|c| (c.host_id, name_of(c)))
        .collect();
    let name = |cluster: i64| names.get(&cluster).cloned().unwrap_or_default();
    let nodes = store::nodes(&mut conn).await.map_err(ApiError::internal)?;
    let of = Which {
        host: Some(id),
        ..Which::default()
    };
    let this = store::machines(&mut conn, &of)
        .await
        .map_err(ApiError::internal)?;
    let scope = &caller.access.scope;
    let mut out = HostVirt::default();
    if let Some(m) = this.first() {
        let on = nodes
            .iter()
            .find(|n| n.cluster_id == m.cluster_id && n.name == m.node)
            .and_then(|n| n.host_id);
        let hosts = Hosted::load(&mut conn, scope, [Some(id), on].into_iter().flatten().collect()).await?;
        let moves = store::moves(&mut conn, m.id, MOVES)
            .await
            .map_err(ApiError::internal)?;
        out.machine = Some(HostMachine {
            machine: machine(m, &name(m.cluster_id), &hosts),
            node_host: hosts.of(on),
            since: m.since,
            moves: moves
                .into_iter()
                .map(|v| VirtMove {
                    at: v.at,
                    from: v.from,
                    to: v.to,
                })
                .collect(),
        });
    }
    if let Some(n) = nodes.iter().find(|n| n.host_id == Some(id)) {
        let clusters = [n.cluster_id];
        let which = Which {
            clusters: Some(&clusters),
            ..Which::default()
        };
        let mut all = store::machines(&mut conn, &which)
            .await
            .map_err(ApiError::internal)?;
        all.retain(|m| m.node == n.name && m.gone_at.is_none());
        let hosts = Hosted::load(&mut conn, scope, all.iter().filter_map(|m| m.host_id).collect()).await?;
        out.node = Some(HostNode {
            name: n.name.clone(),
            cluster: Named {
                id: n.cluster_id,
                name: name(n.cluster_id),
            },
            machines: all
                .into_iter()
                .map(|m| OnNode {
                    id: m.id,
                    host: hosts.of(m.host_id),
                    ha: m.ha.is_some(),
                    name: m.name,
                    status: m.status,
                })
                .collect(),
        });
    }
    Ok(Json(out))
}

// ---------------------------------------------------------------------------
// Adding one

/// Which hypervisor to look at.
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct VirtTest {
    /// Which one it is: `proxmox`.
    pub app: String,
    /// Its address, `https://…`; of any node of a cluster.
    pub url: String,
    /// The whole ID of the token, such as `sentinel@pve!monitoring`.
    pub token_id: String,
    /// The certificate that a person compared and accepted (SHA-256).
    #[serde(default)]
    pub fingerprint: Option<String>,
    /// The secret of the token. Looking uses it once and does not keep it.
    pub token: String,
}

/// A certificate that nobody vouches for.
#[derive(Debug, Serialize, ToSchema)]
pub struct VirtCertificate {
    /// SHA-256, as hypervisors show it.
    pub fingerprint: String,
    /// The name in it.
    pub subject: String,
    /// When it ends (Unix seconds).
    pub ends_at: i64,
}

/// What it said.
#[derive(Debug, Default, Serialize, ToSchema)]
pub struct VirtFound {
    /// It answered, and the token may read what is needed.
    pub ok: bool,
    /// What happened, in words.
    pub message: String,
    /// Compare this one, and try again with its fingerprint. The token was
    /// not sent.
    pub certificate: Option<VirtCertificate>,
    /// The name of the cluster, or of the node.
    pub name: String,
    /// One node that is in no cluster.
    pub single: bool,
    /// Version.
    pub version: Option<String>,
    /// The token can change things too.
    pub can_change: bool,
    /// How many nodes.
    pub nodes: usize,
    /// How many machines.
    pub machines: usize,
    /// Nodes and machines that are hosts already.
    pub here: usize,
    /// Those of which only the name or the address is the same.
    pub same: usize,
    /// The others.
    pub fresh: usize,
    /// Only the name or the address of the single node is the same: ask
    /// whether it is this host, and add it with its `host_id`.
    pub node_same: Option<HostRef>,
}

/// A hypervisor to add.
#[derive(Deserialize, ToSchema)]
pub struct AddVirt {
    /// How to reach it.
    #[serde(flatten)]
    pub at: VirtTest,
    /// Where the cluster goes, and nodes that are no hosts yet.
    pub folder_id: i64,
    /// For a single node: the host that it is, when a person said so.
    #[serde(default)]
    pub host_id: Option<i64>,
}

/// What was added.
#[derive(Debug, Serialize, ToSchema)]
pub struct AddedVirt {
    /// The host that stands for the cluster, or is the single node.
    pub host: Named,
    /// Nodes that became hosts.
    pub nodes: Vec<Named>,
}

/// All that one look brought.
struct Look {
    settings: Settings,
    now: Now,
    slow: Option<Slow>,
    machines: Vec<store::MachineNow>,
    version: Option<String>,
    can_change: bool,
}

/// Checks what was entered.
fn entered(body: &VirtTest) -> Result<(Settings, Zeroizing<String>), ApiError> {
    let mut params = json!({
        "part": virt::ANSWERS, "app": body.app, "url": body.url, "token_id": body.token_id,
    });
    if let Some(f) = body.fingerprint.as_deref().filter(|f| !f.is_empty()) {
        params["fingerprint"] = json!(f);
    }
    let settings = Settings::parse(&params);
    let mut errors = settings.as_ref().err().cloned().unwrap_or_default();
    let secret = Zeroizing::new(body.token.trim().to_owned());
    if secret.is_empty() || secret.len() > LONGEST || !secret.chars().all(|c| c.is_ascii_graphic()) {
        errors.insert(KEY.to_owned(), "Enter the secret of the token.".to_owned());
    }
    match settings {
        Ok(settings) if errors.is_empty() => Ok((settings, secret)),
        _ => Err(service_error(ServiceError::Invalid(errors))),
    }
}

async fn look(settings: Settings, secret: Zeroizing<String>) -> Result<Look, VirtError> {
    let (cluster, certs) = round::reached(&settings, secret, &[]);
    let client = Client::new(certs)?;
    let about = client.about(&cluster).await?;
    let now = client.now(&cluster).await?;
    let (mut memory, at) = (Memory::default(), virt::now_seconds());
    let slow = client.slow(&cluster, &now, &mut memory, at);
    let slow = tokio::time::timeout(SLOW_TAKES, slow).await.ok();
    let machines = round::machines(&client, &cluster, &now, slow.as_ref(), &HashMap::new(), at).await;
    Ok(Look {
        settings,
        now,
        slow,
        machines,
        version: about.version,
        can_change: about.can_change,
    })
}

fn slot() -> Result<tokio::sync::SemaphorePermit<'static>, ApiError> {
    LOOKS.try_acquire().map_err(|_| {
        ApiError::Unavailable("Other hypervisors are being looked at. Try again in a few seconds.".to_owned())
    })
}

/// For whoever makes hosts and services.
struct Maker<'a> {
    hosts: Hosts,
    services: Services,
    caller: &'a Caller,
    actor: Actor,
    origin: Origin,
}

impl<'a> Maker<'a> {
    fn new(state: &AppState, caller: &'a Caller) -> Self {
        Self {
            hosts: Hosts::new(state.store.clone()),
            services: Services::new(state.store.clone(), state.settings.key_ring()),
            caller,
            actor: caller.actor(),
            origin: caller.origin(),
        }
    }

    async fn host(
        &self,
        tx: &mut PgConnection,
        folder: i64,
        host: &HostInput,
        services: &[ServiceInput],
    ) -> Result<Named, HostError> {
        let (made, _) = self
            .hosts
            .create_with_services_in(
                tx,
                &self.caller.access,
                folder,
                host,
                ((&self.services, services), None),
                (&self.actor, &self.origin),
            )
            .await?;
        Ok(Named {
            id: made.id,
            name: made.name,
        })
    }

    /// Checks of a host, out of what the cluster says of it.
    async fn checks(
        &self,
        tx: &mut PgConnection,
        host: i64,
        app: App,
        said: &[said::Said],
        wanted: impl Fn(&str, &str) -> bool,
    ) -> Result<(), ServiceError> {
        for sample in said::samples(&profiles::current(), app.as_str(), said) {
            let o = offer(&sample);
            if !wanted(&sample.metric, &o.recommend) {
                continue;
            }
            let input = ServiceInput {
                name: o.name,
                kind: ServiceKind::Virt,
                params: o.params,
                secrets: SecretChanges::new(),
            };
            match self
                .services
                .create_in(tx, host, &input, &self.actor, &self.origin)
                .await
            {
                // Watched already, in another way.
                Ok(_) | Err(ServiceError::NameTaken) => {}
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }
}

fn answers(settings: &Settings, secret: &str) -> ServiceInput {
    ServiceInput {
        name: format!("{} answers", settings.app.name()),
        kind: ServiceKind::Virt,
        params: settings.params(),
        secrets: SecretChanges::from([(KEY.to_owned(), Some(secret.to_owned()))]),
    }
}

/// Writes down what a look brought, as the collector does.
async fn keep(tx: &mut PgConnection, host: i64, look: &Look, itself: bool) -> Result<Known, ApiError> {
    let brought = Brought {
        app: look.settings.app,
        now: &look.now,
        slow: look.slow.as_ref(),
        machines: &look.machines,
        gone: &[],
        itself,
    };
    let at = virt::now_seconds();
    round::keep(tx, host, &brought, at)
        .await
        .map_err(ApiError::internal)?;
    let known = round::known(tx, host).await.map_err(ApiError::internal)?;
    known.ok_or_else(|| ApiError::internal("the cluster was not kept"))
}

/// What would be known with this hypervisor, without keeping any of it.
async fn tried(
    state: &AppState,
    caller: &Caller,
    folder: i64,
    look: &Look,
    secret: &str,
) -> Result<Known, ApiError> {
    let maker = Maker::new(state, caller);
    let mut tx = state.store.pool().begin().await.map_err(ApiError::internal)?;
    let host = HostInput {
        name: uuid::Uuid::new_v4().to_string(),
        kind: Some(HostKind::Device),
        check_mode: CheckMode::None,
        ..HostInput::default()
    };
    let host = maker
        .host(&mut tx, folder, &host, &[answers(&look.settings, secret)])
        .await
        .map_err(host_error)?;
    let known = keep(&mut tx, host.id, look, false).await?;
    tx.rollback().await.map_err(ApiError::internal)?;
    Ok(known)
}

/// Any folder that this person may add a host to, to try something in.
async fn some_folder(state: &AppState, caller: &Caller) -> Result<i64, ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let all = sentinel_store::folders::list(&mut conn)
        .await
        .map_err(ApiError::internal)?;
    let mine = all
        .iter()
        .map(|f| f.id)
        .find(|id| caller.access.scope.sees_folder(*id));
    mine.ok_or(ApiError::Forbidden)
}

/// Looks at a hypervisor that is not in Sentinel yet, and which of its nodes
/// and machines are. It only reads.
#[utoipa::path(post, path = "/api/v2/virtualization/test", tag = "devices", request_body = VirtTest,
    responses((status = 200, description = "What it said; `ok` says whether it can be read", body = VirtFound),
              (status = 403, body = super::ErrorBody), (status = 422, body = super::ErrorBody),
              (status = 503, description = "Too many at once", body = super::ErrorBody)))]
pub async fn test(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(body): ApiJson<VirtTest>,
) -> Result<Json<VirtFound>, ApiError> {
    caller.require(Permission::InventoryEdit)?;
    let (settings, secret) = entered(&body)?;
    let _slot = slot()?;
    let app = settings.app;
    let look = match look(settings, secret.clone()).await {
        Ok(look) => look,
        Err(e) => {
            return Ok(Json(VirtFound {
                message: virt::refusal(app, &e),
                certificate: match e {
                    VirtError::Certificate(c) => Some(VirtCertificate {
                        fingerprint: c.fingerprint.to_string(),
                        subject: c.subject,
                        ends_at: c.ends_at,
                    }),
                    _ => None,
                },
                ..VirtFound::default()
            }));
        }
    };
    let folder = some_folder(&state, &caller).await?;
    let known = tried(&state, &caller, folder, &look, &secret).await?;
    let linked = || {
        let nodes = known.nodes.iter().map(|n| (n.host_id, n.same_id));
        nodes.chain(known.machines.iter().map(|m| (m.host_id, m.same_id)))
    };
    let here = linked().filter(|(host, _)| host.is_some()).count();
    let same = linked()
        .filter(|(host, same)| host.is_none() && same.is_some())
        .count();
    let node_same = match &known.nodes[..] {
        [n] if look.now.single() && n.host_id.is_none() => {
            let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
            let hosts =
                Hosted::load(&mut conn, &caller.access.scope, n.same_id.into_iter().collect()).await?;
            hosts.of(n.same_id)
        }
        _ => None,
    };
    Ok(Json(VirtFound {
        ok: true,
        message: virt::answers(app, &look.settings.address, look.version.as_deref(), &look.now),
        certificate: None,
        name: look.now.name.clone(),
        single: look.now.single(),
        version: look.version.clone(),
        can_change: look.can_change,
        nodes: known.nodes.len(),
        machines: known.machines.len(),
        here,
        same,
        fresh: linked().count() - here - same,
        node_same,
    }))
}

/// A name that no host has: this one, or with the name of the hypervisor.
async fn free_name(conn: &mut PgConnection, name: &str, app: App) -> Result<String, ApiError> {
    let taken = sentinel_store::hosts::name_taken(conn, name)
        .await
        .map_err(ApiError::internal)?;
    Ok(if taken {
        format!("{name} ({})", app.name())
    } else {
        name.to_owned()
    })
}

/// Checks that a node had before in another way, by the agent for example.
fn on_known_node(metric: &str) -> bool {
    !matches!(
        metric,
        "virt_node_cpu_pct" | "virt_node_memory_pct" | "virt_node_disk_pct"
    )
}

/// A new host with a ping, if there is something to ping.
fn pinged(name: &str, address: Option<String>) -> HostInput {
    HostInput {
        name: name.to_owned(),
        kind: Some(HostKind::Device),
        check_mode: if address.is_some() {
            CheckMode::Icmp
        } else {
            CheckMode::None
        },
        address,
        ..HostInput::default()
    }
}

/// Adds a hypervisor: a host for the cluster with its checks, and one for
/// every node that is no host yet. Machines are only listed. A single node
/// is its own host: one that Sentinel has already, or a new one.
#[utoipa::path(post, path = "/api/v2/virtualization", tag = "devices", request_body = AddVirt,
    responses((status = 200, body = AddedVirt), (status = 403, body = super::ErrorBody),
              (status = 409, description = "It is in Sentinel already, or cannot be read", body = super::ErrorBody),
              (status = 422, body = super::ErrorBody),
              (status = 503, description = "Too many at once", body = super::ErrorBody)))]
pub async fn add(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(body): ApiJson<AddVirt>,
) -> Result<Json<AddedVirt>, ApiError> {
    caller.require(Permission::InventoryEdit)?;
    if !caller.access.scope.sees_folder(body.folder_id) {
        return Err(field_error("folder_id", "Choose a folder."));
    }
    let (settings, secret) = entered(&body.at)?;
    let _slot = slot()?;
    let app = settings.app;
    let look = look(settings, secret.clone())
        .await
        .map_err(|e| ApiError::Conflict(virt::refusal(app, &e)))?;
    let single = look.now.single();
    let found = tried(&state, &caller, body.folder_id, &look, &secret).await?;
    not_twice(&state, &found).await?;
    let maker = Maker::new(&state, &caller);
    let ours = match &found.nodes[..] {
        [n] if single => n.host_id.or(body.host_id),
        _ => None,
    };
    if let Some(host) = ours {
        caller
            .require_on_host(&state.store, Permission::InventoryEdit, host)
            .await?;
    }
    let mut tx = state.store.pool().begin().await.map_err(ApiError::internal)?;
    let asks = answers(&look.settings, &secret);
    let host = match ours {
        Some(id) => {
            let have = sentinel_store::hosts::get(&mut tx, id, true)
                .await
                .map_err(ApiError::internal)?
                .ok_or_else(|| ApiError::NotFound("The host was not found.".to_owned()))?;
            maker
                .services
                .create_in(&mut tx, id, &asks, &maker.actor, &maker.origin)
                .await
                .map_err(service_error)?;
            Named { id, name: have.name }
        }
        None => {
            let name = free_name(&mut tx, &look.now.name, app).await?;
            let host = if single {
                let entered = look.settings.address.host();
                let ip = entered.trim_matches(['[', ']']).parse::<std::net::IpAddr>().ok();
                let node = look.now.nodes.first().and_then(|n| n.address);
                let mut host = pinged(&name, node.or(ip).map(|a| a.to_string()));
                if ip.is_none() {
                    host.dns_name = Some(entered.to_owned());
                    host.check_mode = CheckMode::Icmp;
                }
                host
            } else {
                pinged(&name, None)
            };
            maker
                .host(&mut tx, body.folder_id, &host, &[asks])
                .await
                .map_err(host_error)?
        }
    };
    let mut known = keep(&mut tx, host.id, &look, single).await?;
    let mut nodes = Vec::new();
    for n in known
        .nodes
        .iter()
        .filter(|n| n.host_id.is_none() && n.same_id.is_none())
    {
        nodes.push(make_node(&maker, &mut tx, n, body.folder_id, app).await?);
    }
    known = round::known(&mut tx, host.id)
        .await
        .map_err(ApiError::internal)?
        .unwrap_or(known);
    let hosts = known.nodes.iter().filter_map(|n| n.host_id);
    let mine = Hosted::load(&mut tx, &caller.access.scope, hosts.chain([host.id]).collect()).await?;
    let new: HashSet<i64> = nodes
        .iter()
        .map(|n| n.id)
        .chain(ours.is_none().then_some(host.id))
        .collect();
    for (id, said) in all_said(&known, app) {
        if !mine.0.contains_key(&id)
            || known
                .machines
                .iter()
                .any(|m| m.host_id == Some(id) && id != host.id)
        {
            continue;
        }
        let wanted = |metric: &str, recommend: &str| {
            recommend == "watch"
                && !metric.starts_with(said::OF_MACHINES)
                && (new.contains(&id) || on_known_node(metric))
        };
        maker
            .checks(&mut tx, id, app, &said, wanted)
            .await
            .map_err(service_error)?;
    }
    tx.commit().await.map_err(ApiError::internal)?;
    settle(&state).await;
    Ok(Json(AddedVirt { host, nodes }))
}

/// What the cluster says, by host; as if all of it was watched on the hosts
/// of its nodes.
fn all_said(known: &Known, app: App) -> BTreeMap<i64, Vec<said::Said>> {
    said::all(known, &Watched::default(), app.name(), virt::now_seconds())
}

/// After hosts were added or matched: their parents, and the next round.
async fn settle(state: &AppState) {
    if let Err(e) = by_hypervisor(&state.store).await {
        tracing::warn!(error = %e, "setting the nodes that machines run on failed");
    }
    super::services::nudge(state).await;
}

/// The same cluster again would only tell everything twice.
async fn not_twice(state: &AppState, found: &Known) -> Result<(), ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let nodes = store::nodes(&mut conn).await.map_err(ApiError::internal)?;
    let twin = nodes.iter().find(|n| {
        let same = |f: &&Node| f.name == n.name && f.address.is_some() && f.address == n.address;
        found.nodes.iter().any(|f| same(&f))
    });
    let Some(twin) = twin else { return Ok(()) };
    let clusters = store::clusters(&mut conn).await.map_err(ApiError::internal)?;
    let name = clusters
        .iter()
        .find(|c| c.host_id == twin.cluster_id)
        .map(name_of);
    Err(ApiError::Conflict(format!(
        "This one is in Sentinel already, as {}.",
        name.unwrap_or_default()
    )))
}

async fn make_node(
    maker: &Maker<'_>,
    tx: &mut PgConnection,
    n: &Node,
    folder: i64,
    app: App,
) -> Result<Named, ApiError> {
    let name = free_name(tx, &n.name, app).await?;
    let host = maker
        .host(tx, folder, &pinged(&name, n.address.clone()), &[])
        .await
        .map_err(host_error)?;
    store::is_host(tx, Thing::Node(n.id), host.id)
        .await
        .map_err(ApiError::internal)?;
    Ok(host)
}

// ---------------------------------------------------------------------------
// Machines and nodes as hosts

/// Machines to add.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct AddMachines {
    /// 100 at most.
    pub ids: Vec<i64>,
    /// Where they go.
    pub folder_id: i64,
    /// What to watch: `running`, `ping`, `load` (CPU, memory and, of a
    /// container, disk) and `backup` (if a job covers it).
    pub checks: Vec<String>,
}

/// What became of them.
#[derive(Debug, Default, Serialize, ToSchema)]
pub struct AddMachinesReply {
    /// Hosts now.
    pub added: Vec<Named>,
    /// Not added.
    pub failed: Vec<NotAdded>,
}

fn few(n: usize) -> Result<(), ApiError> {
    if n == 0 || n > AT_ONCE {
        return Err(ApiError::BadRequest(format!("1 to {AT_ONCE} machines at once.")));
    }
    Ok(())
}

/// The machines with these ids whose cluster this person may see.
async fn mine(conn: &mut PgConnection, caller: &Caller, ids: &[i64]) -> Result<Vec<Machine>, ApiError> {
    let clusters = clusters(conn, &caller.access.scope).await?;
    let which = Which {
        ids: Some(ids),
        ..Which::default()
    };
    let mut all = store::machines(conn, &which).await.map_err(ApiError::internal)?;
    all.retain(|m| m.gone_at.is_none() && clusters.iter().any(|(c, _)| c.host_id == m.cluster_id));
    Ok(all)
}

/// Adds machines as hosts. One that cannot be added does not hold up the
/// others.
#[utoipa::path(post, path = "/api/v2/virtualization/machines/add", tag = "devices", request_body = AddMachines,
    responses((status = 200, body = AddMachinesReply), (status = 400, body = super::ErrorBody),
              (status = 403, body = super::ErrorBody), (status = 422, body = super::ErrorBody)))]
pub async fn add_machines(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(body): ApiJson<AddMachines>,
) -> Result<Json<AddMachinesReply>, ApiError> {
    caller.require(Permission::InventoryEdit)?;
    few(body.ids.len())?;
    if !caller.access.scope.sees_folder(body.folder_id) {
        return Err(field_error("folder_id", "Choose a folder."));
    }
    let known = ["running", "ping", "load", "backup"];
    if let Some(odd) = body.checks.iter().find(|c| !known.contains(&c.as_str())) {
        return Err(field_error("checks", &format!("There is no check {odd}.")));
    }
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let mut rows: HashMap<i64, Machine> = mine(&mut conn, &caller, &body.ids)
        .await?
        .into_iter()
        .map(|m| (m.id, m))
        .collect();
    drop(conn);
    let maker = Maker::new(&state, &caller);
    let mut out = AddMachinesReply::default();
    for id in &body.ids {
        let mut failed = |error: String| out.failed.push(NotAdded { id: *id, error });
        match rows.remove(id) {
            None => failed("It is not there any more.".to_owned()),
            Some(m) if m.host_id.is_some() => failed("It is a host already.".to_owned()),
            Some(m) => match make_machine(&state, &maker, &m, &body).await {
                Ok(host) => out.added.push(host),
                Err(why) => failed(why?),
            },
        }
    }
    if !out.added.is_empty() {
        settle(&state).await;
    }
    Ok(Json(out))
}

/// All of it or nothing. Says why it cannot, or what broke.
async fn make_machine(
    state: &AppState,
    maker: &Maker<'_>,
    m: &Machine,
    wish: &AddMachines,
) -> Result<Named, Result<String, ApiError>> {
    let broken = |e: sentinel_store::StoreError| Err(ApiError::internal(e));
    let wants = |check: &str| wish.checks.iter().any(|c| c == check);
    let mut host = pinged(&m.name, m.addresses.first().cloned());
    host.addresses = m.addresses.iter().skip(1).take(MAX_ADDRESSES).cloned().collect();
    if !wants("ping") {
        host.check_mode = CheckMode::None;
    }
    let mut tx = state.store.pool().begin().await.map_err(|e| broken(e.into()))?;
    let made = maker
        .host(&mut tx, wish.folder_id, &host, &[])
        .await
        .map_err(refused)?;
    if !store::is_host(&mut tx, Thing::Machine(m.id), made.id)
        .await
        .map_err(broken)?
    {
        return Err(Ok("It is a host already.".to_owned()));
    }
    let known = round::known(&mut tx, m.cluster_id).await.map_err(broken)?;
    let Some(known) = known else {
        return Err(Ok("Its cluster is not in Sentinel any more.".to_owned()));
    };
    let Some(app) = App::parse(&app_of(&known)) else {
        return Err(Ok("Its cluster cannot be read.".to_owned()));
    };
    let said = all_said(&known, app).remove(&made.id).unwrap_or_default();
    let wanted = |metric: &str, _: &str| match metric {
        "virt_vm_state" => wants("running"),
        "virt_vm_cpu_pct" | "virt_vm_memory_pct" | "virt_vm_disk_pct" => wants("load"),
        "virt_vm_backup" => wants("backup") && m.covered != Some(false),
        _ => false,
    };
    maker
        .checks(&mut tx, made.id, app, &said, wanted)
        .await
        .map_err(|e| in_words(service_error(e)))?;
    tx.commit().await.map_err(|e| broken(e.into()))?;
    Ok(made)
}

fn app_of(known: &Known) -> String {
    let app = known
        .cluster
        .params
        .get("app")
        .and_then(serde_json::Value::as_str);
    app.unwrap_or_default().to_owned()
}

/// Machines.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct MachineIds {
    /// 100 at most.
    pub ids: Vec<i64>,
}

async fn set_ignored(
    state: &AppState,
    caller: &Caller,
    ids: &[i64],
    on: bool,
) -> Result<Json<ChangedReply>, ApiError> {
    caller.require(Permission::InventoryEdit)?;
    few(ids.len())?;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let rows: Vec<i64> = mine(&mut conn, caller, ids).await?.iter().map(|m| m.id).collect();
    let changed = store::ignore(&mut conn, &rows, on)
        .await
        .map_err(ApiError::internal)?;
    drop(conn);
    if !changed.is_empty() {
        let action = if on {
            "virtualization.ignore"
        } else {
            "virtualization.restore"
        };
        note(state, caller, action, json!({ "name": changed.join(", ") })).await?;
    }
    Ok(Json(ChangedReply {
        changed: changed.len(),
    }))
}

async fn note(
    state: &AppState,
    caller: &Caller,
    action: &'static str,
    detail: serde_json::Value,
) -> Result<(), ApiError> {
    let event = AuditEvent {
        action,
        outcome: Outcome::Success,
        target: None,
        detail,
    };
    let (actor, origin) = (caller.actor(), caller.origin());
    state
        .store
        .audit(&actor, &origin, &event)
        .await
        .map_err(ApiError::internal)?;
    Ok(())
}

/// Nobody wants these machines in Sentinel: they are not proposed any more,
/// and no check speaks of their backups.
#[utoipa::path(post, path = "/api/v2/virtualization/machines/ignore", tag = "devices", request_body = MachineIds,
    responses((status = 200, body = ChangedReply), (status = 400, body = super::ErrorBody),
              (status = 403, body = super::ErrorBody)))]
pub async fn ignore(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(body): ApiJson<MachineIds>,
) -> Result<Json<ChangedReply>, ApiError> {
    set_ignored(&state, &caller, &body.ids, true).await
}

/// Proposes ignored machines again.
#[utoipa::path(post, path = "/api/v2/virtualization/machines/restore", tag = "devices", request_body = MachineIds,
    responses((status = 200, body = ChangedReply), (status = 400, body = super::ErrorBody),
              (status = 403, body = super::ErrorBody)))]
pub async fn restore(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(body): ApiJson<MachineIds>,
) -> Result<Json<ChangedReply>, ApiError> {
    set_ignored(&state, &caller, &body.ids, false).await
}

/// Whether it is a host.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct IsSame {
    /// The host.
    pub host_id: i64,
    /// It is, or it is not.
    pub same: bool,
}

/// Says that a machine is a host, or is not. With "is not" for a host that it
/// was taken for, the host loses the checks that came with it.
#[utoipa::path(post, path = "/api/v2/virtualization/machines/{id}/same", tag = "devices", request_body = IsSame,
    params(("id" = i64, Path, description = "Machine id")),
    responses((status = 204), (status = 403, body = super::ErrorBody), (status = 404, body = super::ErrorBody),
              (status = 409, description = "The host is another machine", body = super::ErrorBody)))]
pub async fn same_machine(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
    ApiJson(body): ApiJson<IsSame>,
) -> Result<axum::http::StatusCode, ApiError> {
    caller
        .require_on_host(&state.store, Permission::InventoryEdit, body.host_id)
        .await?;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let all = mine(&mut conn, &caller, &[id]).await?;
    drop(conn);
    let m = all
        .first()
        .ok_or_else(|| ApiError::NotFound("The machine was not found.".to_owned()))?;
    let was = m.host_id == Some(body.host_id);
    decide(&state, &caller, (Thing::Machine(id), &m.name, was), &body).await?;
    settle(&state).await;
    Ok(axum::http::StatusCode::NO_CONTENT)
}

async fn decide(
    state: &AppState,
    caller: &Caller,
    (thing, name, was): (Thing, &str, bool),
    body: &IsSame,
) -> Result<(), ApiError> {
    let mut tx = state.store.pool().begin().await.map_err(ApiError::internal)?;
    if body.same {
        if !was
            && !store::is_host(&mut tx, thing, body.host_id)
                .await
                .map_err(ApiError::internal)?
        {
            let why = "The host is another machine already, or this one is another host.";
            return Err(ApiError::Conflict(why.to_owned()));
        }
    } else {
        store::is_not_host(&mut tx, thing, body.host_id)
            .await
            .map_err(ApiError::internal)?;
        if was {
            let machine = matches!(thing, Thing::Machine(_));
            Services::remove_virt_checks_of(
                &mut tx,
                body.host_id,
                machine,
                &caller.actor(),
                &caller.origin(),
            )
            .await
            .map_err(service_error)?;
        }
    }
    tx.commit().await.map_err(ApiError::internal)?;
    let detail = json!({ "name": name, "host_id": body.host_id, "same": body.same });
    note(state, caller, "virtualization.same", detail).await
}

/// A node whose cluster this person may see.
async fn node(state: &AppState, caller: &Caller, id: i64) -> Result<(Node, App), ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let clusters = clusters(&mut conn, &caller.access.scope).await?;
    let nodes = store::nodes(&mut conn).await.map_err(ApiError::internal)?;
    nodes
        .into_iter()
        .filter(|n| n.id == id)
        .find_map(|n| {
            let (_, settings) = clusters.iter().find(|(c, _)| c.host_id == n.cluster_id)?;
            Some((n, settings.app))
        })
        .ok_or_else(|| ApiError::NotFound("The node was not found.".to_owned()))
}

/// Adds the checks of a node to the host that it is.
async fn watch_node(
    maker: &Maker<'_>,
    tx: &mut PgConnection,
    (cluster, host): (i64, i64),
    app: App,
    new: bool,
) -> Result<(), ApiError> {
    let known = round::known(tx, cluster).await.map_err(ApiError::internal)?;
    let Some(known) = known else { return Ok(()) };
    let said = all_said(&known, app).remove(&host).unwrap_or_default();
    let wanted = |metric: &str, recommend: &str| {
        recommend == "watch" && !metric.starts_with(said::OF_MACHINES) && (new || on_known_node(metric))
    };
    maker
        .checks(tx, host, app, &said, wanted)
        .await
        .map_err(service_error)
}

/// Says that a node is a host, or is not. With "is" the host also gets the
/// checks of a node.
#[utoipa::path(post, path = "/api/v2/virtualization/nodes/{id}/same", tag = "devices", request_body = IsSame,
    params(("id" = i64, Path, description = "Node id")),
    responses((status = 204), (status = 403, body = super::ErrorBody), (status = 404, body = super::ErrorBody),
              (status = 409, description = "The host is another node", body = super::ErrorBody)))]
pub async fn same_node(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
    ApiJson(body): ApiJson<IsSame>,
) -> Result<axum::http::StatusCode, ApiError> {
    caller
        .require_on_host(&state.store, Permission::InventoryEdit, body.host_id)
        .await?;
    let (n, app) = node(&state, &caller, id).await?;
    if n.cluster_id == body.host_id {
        return Err(ApiError::Conflict("This host stands for the cluster.".to_owned()));
    }
    let was = n.host_id == Some(body.host_id);
    decide(&state, &caller, (Thing::Node(id), &n.name, was), &body).await?;
    if body.same {
        let maker = Maker::new(&state, &caller);
        let mut tx = state.store.pool().begin().await.map_err(ApiError::internal)?;
        watch_node(&maker, &mut tx, (n.cluster_id, body.host_id), app, false).await?;
        tx.commit().await.map_err(ApiError::internal)?;
    }
    settle(&state).await;
    Ok(axum::http::StatusCode::NO_CONTENT)
}

/// Where a node goes.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct AddNode {
    /// The folder; that of the cluster when it is left out.
    #[serde(default)]
    pub folder_id: Option<i64>,
}

/// Adds a node that is no host yet, such as one that joined the cluster.
#[utoipa::path(post, path = "/api/v2/virtualization/nodes/{id}/add", tag = "devices", request_body = AddNode,
    params(("id" = i64, Path, description = "Node id")),
    responses((status = 200, body = Named), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody), (status = 409, body = super::ErrorBody)))]
pub async fn add_node(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
    ApiJson(body): ApiJson<AddNode>,
) -> Result<Json<Named>, ApiError> {
    caller.require(Permission::InventoryEdit)?;
    let (n, app) = node(&state, &caller, id).await?;
    if n.host_id.is_some() {
        return Err(ApiError::Conflict("It is a host already.".to_owned()));
    }
    let maker = Maker::new(&state, &caller);
    let mut tx = state.store.pool().begin().await.map_err(ApiError::internal)?;
    let folder = match body.folder_id {
        Some(folder) => folder,
        None => sentinel_store::hosts::get(&mut tx, n.cluster_id, false)
            .await
            .map_err(ApiError::internal)?
            .map(|h| h.folder_id)
            .ok_or_else(|| ApiError::NotFound("The cluster was not found.".to_owned()))?,
    };
    let host = make_node(&maker, &mut tx, &n, folder, app).await?;
    watch_node(&maker, &mut tx, (n.cluster_id, host.id), app, true).await?;
    tx.commit().await.map_err(ApiError::internal)?;
    settle(&state).await;
    Ok(Json(host))
}
