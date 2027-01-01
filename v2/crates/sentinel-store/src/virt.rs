//! Clusters of hypervisors, their nodes and machines, and which hosts those
//! are (migration 0300). Developer notes: `v2/docs/dev/virtualization.md`.

use std::collections::HashMap;
use std::net::IpAddr;

use ipnet::IpNet;
use serde::Serialize;
use sqlx::PgConnection;
use sqlx::types::Json;
use uuid::Uuid;

use crate::StoreError;

// ---------------------------------------------------------------------------
// What a round read

/// What is said of a cluster.
#[derive(Debug, Clone)]
pub struct ClusterNow<'a> {
    /// Which hypervisor.
    pub app: &'a str,
    /// Its name, or that of the only node.
    pub name: &'a str,
    /// One node that is in no cluster.
    pub single: bool,
    /// Version, if that was asked.
    pub version: Option<&'a str>,
    /// More than half of the nodes are there.
    pub quorum: Option<bool>,
    /// Such as `HEALTH_OK`.
    pub ceph: Option<&'a str>,
}

/// Writes a cluster down. `false` when the host is gone.
pub async fn set_cluster(
    conn: &mut PgConnection,
    host: i64,
    c: &ClusterNow<'_>,
    at: i64,
) -> Result<bool, StoreError> {
    let done = sqlx::query!(
        "INSERT INTO virt_clusters AS v (host_id, app, name, single, version, quorum, ceph, read_at)
         SELECT a.host_id, $2, $3, $4, $5, $6, $7, to_timestamp($8::BIGINT) FROM services a
         WHERE a.host_id = $1 AND a.kind = 'virt' AND a.params ->> 'part' = 'answers'
         ON CONFLICT (host_id) DO UPDATE
         SET app = EXCLUDED.app, name = EXCLUDED.name, single = EXCLUDED.single,
             version = coalesce(EXCLUDED.version, v.version), quorum = EXCLUDED.quorum, ceph = EXCLUDED.ceph,
             read_at = EXCLUDED.read_at",
        host,
        c.app,
        c.name,
        c.single,
        c.version,
        c.quorum,
        c.ceph,
        at
    )
    .execute(&mut *conn)
    .await?;
    Ok(done.rows_affected() > 0)
}

/// What is said of a node. What is `None` and seldom asked stays as it was.
#[derive(Debug, Clone, Default, Serialize)]
pub struct NodeNow {
    /// Name.
    pub name: String,
    /// The rest of the cluster sees it.
    pub online: bool,
    /// Its address in the cluster.
    pub address: Option<IpAddr>,
    /// Percent of all CPUs.
    pub cpu_pct: Option<f64>,
    /// CPU threads.
    pub cpus: Option<f64>,
    /// Bytes.
    pub memory_used: Option<f64>,
    /// Bytes.
    pub memory_total: Option<f64>,
    /// Of the disk of its system (bytes).
    pub disk_used: Option<f64>,
    /// Bytes.
    pub disk_total: Option<f64>,
    /// Seconds.
    pub uptime: Option<f64>,
    /// Seldom asked.
    pub version: Option<String>,
    /// Seldom asked.
    pub updates: Option<i32>,
    /// Seldom asked.
    pub certificates: Option<Vec<String>>,
}

/// Writes the nodes of a cluster down. Those that are not there any more go.
pub async fn set_nodes(conn: &mut PgConnection, cluster: i64, nodes: &[NodeNow]) -> Result<(), StoreError> {
    sqlx::query!(
        "INSERT INTO virt_nodes AS v (cluster_id, name, online, address, cpu_pct, cpus, memory_used, memory_total,
                                      disk_used, disk_total, uptime, version, updates, certificates)
         SELECT $1, n.name, n.online, n.address, n.cpu_pct, n.cpus, n.memory_used, n.memory_total,
                n.disk_used, n.disk_total, n.uptime, n.version, n.updates, coalesce(n.certificates, '{}')
         FROM jsonb_to_recordset($2) AS n (name TEXT, online BOOLEAN, address INET, cpu_pct FLOAT8, cpus FLOAT8,
              memory_used FLOAT8, memory_total FLOAT8, disk_used FLOAT8, disk_total FLOAT8, uptime FLOAT8,
              version TEXT, updates INTEGER, certificates TEXT[])
         ON CONFLICT (cluster_id, name) DO UPDATE
         SET online = EXCLUDED.online, address = coalesce(EXCLUDED.address, v.address), cpu_pct = EXCLUDED.cpu_pct,
             cpus = EXCLUDED.cpus, memory_used = EXCLUDED.memory_used, memory_total = EXCLUDED.memory_total,
             disk_used = EXCLUDED.disk_used, disk_total = EXCLUDED.disk_total, uptime = EXCLUDED.uptime,
             version = coalesce(EXCLUDED.version, v.version), updates = coalesce(EXCLUDED.updates, v.updates),
             certificates = CASE EXCLUDED.certificates WHEN '{}' THEN v.certificates ELSE EXCLUDED.certificates END",
        cluster,
        Json(nodes) as _
    )
    .execute(&mut *conn)
    .await?;
    let names: Vec<String> = nodes.iter().map(|n| n.name.clone()).collect();
    sqlx::query!(
        "DELETE FROM virt_nodes WHERE cluster_id = $1 AND name <> ALL ($2)",
        cluster,
        &names
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// What is said of a machine. What is `None` and seldom asked stays as it
/// was.
#[derive(Debug, Clone, Default, Serialize)]
pub struct MachineNow {
    /// Its number.
    pub vmid: i64,
    /// Name.
    pub name: String,
    /// It shares the kernel of its node.
    pub container: bool,
    /// Where it is.
    pub node: String,
    /// `running`, `stopped`, `paused` or `unknown`.
    pub status: &'static str,
    /// It runs now, or when it did last (Unix seconds).
    pub ran_at: Option<i64>,
    /// Why it is off, see the migration.
    pub off_why: Option<String>,
    /// Who switched it off.
    pub off_by: Option<String>,
    /// Percent of its CPUs.
    pub cpu_pct: Option<f64>,
    /// Its CPUs.
    pub cpus: Option<f64>,
    /// Bytes.
    pub memory_used: Option<f64>,
    /// Bytes.
    pub memory_total: Option<f64>,
    /// Bytes.
    pub disk_used: Option<f64>,
    /// Bytes.
    pub disk_total: Option<f64>,
    /// Seconds.
    pub uptime: Option<f64>,
    /// Tags.
    pub tags: Vec<String>,
    /// How high availability sees it.
    pub ha: Option<String>,
    /// Seldom asked.
    pub uuid: Option<Uuid>,
    /// Seldom asked.
    pub macs: Option<Vec<String>>,
    /// Seldom asked.
    pub addresses: Option<Vec<IpAddr>>,
    /// Seldom asked: when the last backup was (Unix seconds).
    pub backup_at: Option<i64>,
    /// How that went.
    pub backup_ok: Option<bool>,
    /// Seldom asked: a backup job covers it.
    pub covered: Option<bool>,
}

/// Writes the machines of a cluster down, and where they moved to. `gone`:
/// numbers of those that were deleted.
pub async fn set_machines(
    conn: &mut PgConnection,
    cluster: i64,
    machines: &[MachineNow],
    gone: &[i64],
    at: i64,
) -> Result<(), StoreError> {
    let all = Json(machines);
    // Another machine got the number.
    sqlx::query!(
        "DELETE FROM virt_machines m
         USING jsonb_to_recordset($2) AS n (vmid BIGINT, name TEXT, container BOOLEAN, uuid UUID)
         WHERE m.cluster_id = $1 AND m.vmid = n.vmid
           AND (m.uuid <> n.uuid OR m.container <> n.container OR (m.gone_at IS NOT NULL AND m.name <> n.name))",
        cluster,
        all as _
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!(
        "INSERT INTO virt_moves (machine_id, at, from_node, to_node)
         SELECT m.id, to_timestamp($3::BIGINT), m.node, n.node
         FROM virt_machines m JOIN jsonb_to_recordset($2) AS n (vmid BIGINT, node TEXT) ON n.vmid = m.vmid
         WHERE m.cluster_id = $1 AND m.node <> n.node AND m.gone_at IS NULL
         ON CONFLICT DO NOTHING",
        cluster,
        Json(machines) as _,
        at
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!(
        "INSERT INTO virt_machines AS v (cluster_id, vmid, name, container, node, status, ran_at, off_why, off_by, cpu_pct,
                                         cpus, memory_used, memory_total, disk_used, disk_total, uptime, tags, ha, uuid,
                                         macs, addresses, backup_at, backup_ok, covered, first_seen)
         SELECT $1, n.vmid, n.name, n.container, n.node, n.status, to_timestamp(n.ran_at), n.off_why, n.off_by, n.cpu_pct,
                n.cpus, n.memory_used, n.memory_total, n.disk_used, n.disk_total, n.uptime, n.tags, n.ha, n.uuid,
                coalesce(n.macs, '{}')::MACADDR[], coalesce(n.addresses, '{}')::INET[], to_timestamp(n.backup_at),
                n.backup_ok, n.covered, to_timestamp($3::BIGINT)
         FROM jsonb_to_recordset($2) AS n (vmid BIGINT, name TEXT, container BOOLEAN, node TEXT, status TEXT, ran_at BIGINT,
              off_why TEXT, off_by TEXT, cpu_pct FLOAT8, cpus FLOAT8, memory_used FLOAT8, memory_total FLOAT8,
              disk_used FLOAT8, disk_total FLOAT8, uptime FLOAT8, tags TEXT[], ha TEXT, uuid UUID, macs TEXT[],
              addresses TEXT[], backup_at BIGINT, backup_ok BOOLEAN, covered BOOLEAN)
         ON CONFLICT (cluster_id, vmid) DO UPDATE
         SET name = EXCLUDED.name, node = EXCLUDED.node, status = EXCLUDED.status, gone_at = NULL,
             since = CASE WHEN v.node = EXCLUDED.node THEN v.since ELSE EXCLUDED.first_seen END,
             ran_at = EXCLUDED.ran_at, off_why = EXCLUDED.off_why, off_by = EXCLUDED.off_by,
             cpu_pct = EXCLUDED.cpu_pct, cpus = EXCLUDED.cpus, memory_used = EXCLUDED.memory_used,
             memory_total = EXCLUDED.memory_total, disk_used = EXCLUDED.disk_used, disk_total = EXCLUDED.disk_total,
             uptime = EXCLUDED.uptime, tags = EXCLUDED.tags, ha = EXCLUDED.ha, uuid = coalesce(EXCLUDED.uuid, v.uuid),
             macs = CASE EXCLUDED.macs WHEN '{}' THEN v.macs ELSE EXCLUDED.macs END,
             addresses = CASE EXCLUDED.addresses WHEN '{}' THEN v.addresses ELSE EXCLUDED.addresses END,
             backup_at = coalesce(EXCLUDED.backup_at, v.backup_at),
             backup_ok = CASE WHEN EXCLUDED.backup_at IS NULL THEN v.backup_ok ELSE EXCLUDED.backup_ok END,
             covered = coalesce(EXCLUDED.covered, v.covered)",
        cluster,
        Json(machines) as _,
        at
    )
    .execute(&mut *conn)
    .await?;
    // One that is no host is of no interest when it is gone.
    sqlx::query!(
        "DELETE FROM virt_machines WHERE cluster_id = $1 AND host_id IS NULL AND vmid = ANY ($2)",
        cluster,
        gone
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!(
        "UPDATE virt_machines SET gone_at = to_timestamp($3::BIGINT), status = 'unknown', off_why = NULL, off_by = NULL
         WHERE cluster_id = $1 AND vmid = ANY ($2) AND gone_at IS NULL",
        cluster,
        gone,
        at
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// What is said of a storage.
#[derive(Debug, Clone, Default, Serialize)]
pub struct StorageNow {
    /// Name.
    pub name: String,
    /// `""`: every node has the same.
    pub node: String,
    /// For people, such as `NFS`.
    pub kind: String,
    /// It can be reached.
    pub active: bool,
    /// Bytes.
    pub used: Option<f64>,
    /// Bytes.
    pub total: Option<f64>,
    /// What a pool says of itself.
    pub health: Option<String>,
}

/// Writes the storages of a cluster down. Those of a node that is offline
/// stay as they were: it does not say.
pub async fn set_storages(
    conn: &mut PgConnection,
    cluster: i64,
    storages: &[StorageNow],
) -> Result<(), StoreError> {
    sqlx::query!(
        "INSERT INTO virt_storages (cluster_id, name, node, kind, active, used, total, health)
         SELECT $1, n.name, n.node, n.kind, n.active, n.used, n.total, n.health
         FROM jsonb_to_recordset($2) AS n (name TEXT, node TEXT, kind TEXT, active BOOLEAN, used FLOAT8, total FLOAT8,
                                           health TEXT)
         ON CONFLICT (cluster_id, name, node) DO UPDATE
         SET kind = EXCLUDED.kind, active = EXCLUDED.active, used = EXCLUDED.used, total = EXCLUDED.total,
             health = EXCLUDED.health",
        cluster,
        Json(storages) as _
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!(
        "DELETE FROM virt_storages s WHERE s.cluster_id = $1
           AND NOT EXISTS (SELECT 1 FROM jsonb_to_recordset($2) AS n (name TEXT, node TEXT)
                           WHERE n.name = s.name AND n.node = s.node)
           AND NOT EXISTS (SELECT 1 FROM virt_nodes n WHERE n.cluster_id = $1 AND n.name = s.node AND NOT n.online)",
        cluster,
        Json(storages) as _
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

// ---------------------------------------------------------------------------
// What was there before

/// A machine as it was.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Before {
    /// How it was.
    pub status: String,
    /// When it ran last (Unix seconds).
    pub ran_at: Option<i64>,
    /// Why it is off.
    pub off_why: Option<String>,
    /// Who switched it off.
    pub off_by: Option<String>,
}

/// The machines of a cluster as they were, by their numbers.
pub async fn before(conn: &mut PgConnection, cluster: i64) -> Result<HashMap<i64, Before>, StoreError> {
    Ok(sqlx::query!(
        "SELECT vmid, status, extract(epoch FROM ran_at)::BIGINT AS ran_at, off_why, off_by
         FROM virt_machines WHERE cluster_id = $1 AND gone_at IS NULL",
        cluster
    )
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .map(|r| {
        let was = Before {
            status: r.status,
            ran_at: r.ran_at,
            off_why: r.off_why,
            off_by: r.off_by,
        };
        (r.vmid, was)
    })
    .collect())
}

/// The addresses of the nodes of a cluster, and the certificates that they
/// may show.
pub async fn ways_in(
    conn: &mut PgConnection,
    cluster: i64,
) -> Result<Vec<(Option<IpAddr>, Vec<String>)>, StoreError> {
    Ok(sqlx::query!(
        r#"SELECT address AS "address: IpNet", certificates FROM virt_nodes WHERE cluster_id = $1
           ORDER BY online DESC, name"#,
        cluster
    )
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .map(|r| (r.address.map(|a| a.addr()), r.certificates))
    .collect())
}

// ---------------------------------------------------------------------------
// Which hosts they are

/// Finds the hosts that nodes and machines are, where that is sure, and those
/// that they may be.
///
/// A machine is the host whose agent found its UUID, or that has one of its
/// network cards: the agent, SNMP or a router says so. So is one with the
/// name and the address of a host, and a node. With only one of the two a
/// person has to say. Never two hosts, nor one that another machine is.
pub async fn link(conn: &mut PgConnection, cluster: i64) -> Result<(), StoreError> {
    sqlx::query!(
        "WITH open AS MATERIALIZED (
             SELECT id, uuid, macs, not_same FROM virt_machines
             WHERE cluster_id = $1 AND host_id IS NULL AND gone_at IS NULL),
         found AS (
             SELECT o.id, a.host_id, 1 AS how FROM open o JOIN agents a ON a.machine_uuid = o.uuid
             WHERE a.host_id IS NOT NULL
             UNION
             SELECT o.id, f.host_id, 2 FROM open o CROSS JOIN LATERAL (
                 SELECT a.host_id FROM agents a WHERE a.macs && o.macs AND a.host_id IS NOT NULL
                 UNION
                 SELECT i.host_id FROM interfaces i WHERE i.mac = ANY (o.macs)
                 UNION
                 SELECT h.id FROM arp_stays s JOIN hosts h ON host(h.address) = host(s.address)
                 WHERE s.mac = ANY (o.macs) AND s.until IS NULL) f
             WHERE NOT EXISTS (SELECT 1 FROM agents a WHERE a.host_id = f.host_id AND a.machine_uuid <> o.uuid)),
         best AS (
             SELECT f.id, min(f.host_id) AS host_id FROM found f
             WHERE f.how = (SELECT min(g.how) FROM found g WHERE g.id = f.id)
             GROUP BY f.id HAVING count(DISTINCT f.host_id) = 1),
         sure AS (
             SELECT min(b.id) AS id, b.host_id FROM best b JOIN open o ON o.id = b.id
             WHERE b.host_id <> ALL (o.not_same)
               AND NOT EXISTS (SELECT 1 FROM virt_machines m WHERE m.host_id = b.host_id AND m.gone_at IS NULL)
             GROUP BY b.host_id HAVING count(*) = 1),
         -- One that was deleted makes room.
         freed AS (
             DELETE FROM virt_machines m USING sure s WHERE m.host_id = s.host_id AND m.gone_at IS NOT NULL RETURNING m.id)
         UPDATE virt_machines m SET host_id = s.host_id, same_id = NULL, same_by = NULL, ignored_at = NULL
         FROM sure s WHERE m.id = s.id AND (SELECT count(*) FROM freed) >= 0
           AND NOT EXISTS (SELECT 1 FROM virt_machines o WHERE o.host_id = s.host_id)",
        cluster
    )
    .execute(&mut *conn)
    .await?;
    alike(conn, cluster).await
}

/// A node or a machine beside a host that it may be.
struct Pair {
    node: bool,
    id: i64,
    host_id: i64,
    named: bool,
    whole: bool,
    placed: bool,
}

/// The second half of [`link`]: by names, as in
/// [`crate::agents::hosts_alike`], and addresses.
async fn alike(conn: &mut PgConnection, cluster: i64) -> Result<(), StoreError> {
    let pairs = sqlx::query_as!(
        Pair,
        r#"WITH plain AS MATERIALIZED (
               SELECT h.id, lower(h.name) AS name,
                      trim('-' FROM regexp_replace(lower(split_part(h.name, '.', 1)), '[^[:alnum:]]+', '-', 'g')) AS short,
                      split_part(h.dns_name, '.', 1) AS dns,
                      (SELECT array_agg(host(a)) FROM unnest(h.addresses || h.address) a) AS places
               FROM hosts h WHERE h.check_mode <> 'self' AND h.id <> $1),
           open AS MATERIALIZED (
               SELECT false AS node, id, name, addresses, not_same, uuid FROM virt_machines
               WHERE cluster_id = $1 AND host_id IS NULL AND gone_at IS NULL
               UNION ALL
               SELECT true, id, name, CASE WHEN address IS NULL THEN '{}' ELSE ARRAY[address] END, not_same, NULL
               FROM virt_nodes WHERE cluster_id = $1 AND host_id IS NULL),
           said AS MATERIALIZED (
               SELECT o.*, lower(o.name) AS whole,
                      trim('-' FROM regexp_replace(lower(split_part(o.name, '.', 1)), '[^[:alnum:]]+', '-', 'g')) AS short,
                      (SELECT array_agg(host(a)) FROM unnest(o.addresses) a) AS places
               FROM open o),
           pairs AS (
               SELECT o.node, o.id, p.id AS host_id, o.uuid, p.name = o.whole AS whole,
                      (p.name = o.whole OR (o.short <> '' AND (p.short = o.short OR coalesce(p.dns = o.short, false)))) AS named,
                      coalesce(p.places && o.places, false) AS placed
               FROM said o JOIN plain p ON p.id <> ALL (o.not_same))
           SELECT a.node AS "node!", a.id AS "id!", a.host_id AS "host_id!", a.named AS "named!", a.whole AS "whole!",
                  a.placed AS "placed!"
           FROM pairs a
           WHERE (a.named OR a.placed)
             -- Another machine is this host, or its agent is on another one.
             AND NOT EXISTS (SELECT 1 FROM virt_machines m WHERE NOT a.node AND m.host_id = a.host_id)
             AND NOT EXISTS (SELECT 1 FROM virt_nodes n WHERE n.host_id = a.host_id)
             AND NOT EXISTS (SELECT 1 FROM agents g WHERE g.host_id = a.host_id AND g.machine_uuid <> a.uuid)
           ORDER BY a.node, a.id, a.host_id"#,
        cluster
    )
    .fetch_all(&mut *conn)
    .await?;
    // Of each: the host that it is, or the best one to ask about.
    let (mut sure, mut maybe): (Vec<&Pair>, Vec<&Pair>) = (Vec::new(), Vec::new());
    for of in pairs.chunk_by(|a, b| (a.node, a.id) == (b.node, b.id)) {
        let both: Vec<&Pair> = of.iter().filter(|p| p.named && p.placed).collect();
        let only = |p: &Pair| {
            let others = pairs
                .iter()
                .filter(|o| o.host_id == p.host_id && o.named && o.placed);
            others.count() == 1
        };
        if let [one] = both[..]
            && only(one)
        {
            sure.push(one);
        } else if let Some(p) = of.iter().max_by_key(|p| (p.named && p.placed, p.whole, p.named)) {
            maybe.push(p);
        }
    }
    let ids = |all: &[&Pair], node: bool| -> (Vec<i64>, Vec<i64>, Vec<String>) {
        let of = all.iter().filter(|p| p.node == node);
        let by = |p: &Pair| if p.named { "name" } else { "address" }.to_owned();
        let mut out = (Vec::new(), Vec::new(), Vec::new());
        for p in of {
            out.0.push(p.id);
            out.1.push(p.host_id);
            out.2.push(by(p));
        }
        out
    };
    let (m, h, _) = ids(&sure, false);
    sqlx::query!(
        "UPDATE virt_machines m SET host_id = s.host_id, same_id = NULL, same_by = NULL, ignored_at = NULL
         FROM unnest($1::BIGINT[], $2::BIGINT[]) AS s (id, host_id) WHERE m.id = s.id",
        &m,
        &h
    )
    .execute(&mut *conn)
    .await?;
    let (n, h, _) = ids(&sure, true);
    sqlx::query!(
        "UPDATE virt_nodes n SET host_id = s.host_id, same_id = NULL
         FROM unnest($1::BIGINT[], $2::BIGINT[]) AS s (id, host_id) WHERE n.id = s.id",
        &n,
        &h
    )
    .execute(&mut *conn)
    .await?;
    let (m, h, by) = ids(&maybe, false);
    sqlx::query!(
        "UPDATE virt_machines m SET same_id = s.host_id, same_by = s.by
         FROM virt_machines o LEFT JOIN unnest($2::BIGINT[], $3::BIGINT[], $4::TEXT[]) AS s (id, host_id, by) ON s.id = o.id
         WHERE m.id = o.id AND o.cluster_id = $1 AND (o.same_id, o.same_by) IS DISTINCT FROM (s.host_id, s.by)",
        cluster,
        &m,
        &h,
        &by
    )
    .execute(&mut *conn)
    .await?;
    let (n, h, _) = ids(&maybe, true);
    sqlx::query!(
        "UPDATE virt_nodes n SET same_id = s.host_id
         FROM virt_nodes o LEFT JOIN unnest($2::BIGINT[], $3::BIGINT[]) AS s (id, host_id) ON s.id = o.id
         WHERE n.id = o.id AND o.cluster_id = $1 AND o.same_id IS DISTINCT FROM s.host_id",
        cluster,
        &n,
        &h
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// What hosts are to a hypervisor, in a word or two for a list.
pub async fn kinds(conn: &mut PgConnection) -> Result<HashMap<i64, &'static str>, StoreError> {
    Ok(sqlx::query!(
        r#"SELECT host_id AS "host_id!", 0 AS "what!" FROM virt_clusters
           UNION ALL SELECT host_id, 1 FROM virt_nodes WHERE host_id IS NOT NULL
           UNION ALL SELECT host_id, CASE WHEN container THEN 3 ELSE 2 END FROM virt_machines WHERE host_id IS NOT NULL
           ORDER BY 2"#
    )
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .map(|r| {
        let word = match r.what {
            0 => "Cluster",
            1 => "Hypervisor",
            2 => "Virtual machine",
            _ => "Container",
        };
        (r.host_id, word)
    })
    .collect())
}

/// A host that a cluster answers checks of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Member {
    /// The host.
    pub host_id: i64,
    /// The host that stands for the cluster.
    pub cluster_id: i64,
    /// It is a machine, and not a node.
    pub machine: bool,
}

/// All of them.
pub async fn members(conn: &mut PgConnection) -> Result<Vec<Member>, StoreError> {
    Ok(sqlx::query_as!(
        Member,
        r#"SELECT host_id AS "host_id!", cluster_id AS "cluster_id!", machine AS "machine!" FROM virt_members"#
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Checks that only this cluster answers, on other hosts.
pub async fn checks_elsewhere(conn: &mut PgConnection, cluster: i64) -> Result<Vec<i64>, StoreError> {
    Ok(sqlx::query_scalar!(
        r#"SELECT DISTINCT s.id FROM services s JOIN virt_members m ON m.host_id = s.host_id
           WHERE m.cluster_id = $1 AND s.host_id <> $1 AND s.kind = 'virt' AND s.params ->> 'part' = 'health'
             AND m.machine = starts_with(s.params ->> 'metric', 'virt_vm_')
           ORDER BY s.id"#,
        cluster
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Why a host is not there, as its hypervisor says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Off {
    /// Which hypervisor.
    pub app: String,
    /// It was deleted.
    pub gone: bool,
    /// `person`, `backup` or `before`.
    pub why: Option<String>,
    /// Who switched it off.
    pub by: Option<String>,
}

/// Whether the machine that a host is was switched off on purpose, or was
/// deleted.
pub async fn off(conn: &mut PgConnection, host: i64) -> Result<Option<Off>, StoreError> {
    Ok(sqlx::query_as!(
        Off,
        r#"SELECT c.app, m.gone_at IS NOT NULL AS "gone!", m.off_why AS why, m.off_by AS by
           FROM virt_machines m JOIN virt_clusters c ON c.host_id = m.cluster_id
           WHERE m.host_id = $1
             AND (m.gone_at IS NOT NULL OR (m.status = 'stopped' AND m.off_why IN ('person', 'backup', 'before')))"#,
        host
    )
    .fetch_optional(&mut *conn)
    .await?)
}

/// A machine whose node is a host too, and the host that is its parent for
/// it now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    /// The machine.
    pub host_id: i64,
    /// The node that it runs on; `None`: it has the parent of a node, and no
    /// node (any more).
    pub node_id: Option<i64>,
}

/// Machines whose parents should be other ones: nobody set them, and they are
/// not the node.
pub async fn misplaced(conn: &mut PgConnection) -> Result<Vec<Place>, StoreError> {
    Ok(sqlx::query_as!(
        Place,
        r#"WITH want AS (
               SELECT m.host_id, n.host_id AS node_id FROM virt_machines m
               JOIN virt_nodes n ON n.cluster_id = m.cluster_id AND n.name = m.node
               WHERE m.host_id IS NOT NULL AND m.gone_at IS NULL AND n.host_id IS NOT NULL AND n.host_id <> m.host_id),
           have AS (
               SELECT host_id, array_agg(parent_id) AS parents, bool_or(source = 'person') AS own,
                      bool_or(source = 'hypervisor') AS by_us
               FROM host_parents GROUP BY host_id)
           SELECT coalesce(w.host_id, h.host_id) AS "host_id!", w.node_id AS "node_id?"
           FROM want w FULL JOIN have h ON h.host_id = w.host_id
           WHERE NOT coalesce(h.own, false)
             AND CASE WHEN w.node_id IS NULL
                           OR EXISTS (SELECT 1 FROM parents_declined d WHERE d.host_id = w.host_id AND d.parent_id = w.node_id)
                      THEN coalesce(h.by_us, false)
                      ELSE h.parents IS DISTINCT FROM ARRAY[w.node_id] END
           ORDER BY 1"#
    )
    .fetch_all(&mut *conn)
    .await?)
}

// ---------------------------------------------------------------------------
// For the pages

/// A host beside what it is in the hypervisor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostRef {
    /// Id.
    pub id: i64,
    /// Name.
    pub name: String,
    /// Its folder.
    pub folder_id: i64,
    /// As in a list of hosts: `up`, `down`, `unreachable`, `pending`,
    /// `paused`, `disabled` or `none`.
    pub state: String,
}

/// These hosts, by id.
pub async fn hosts(conn: &mut PgConnection, ids: &[i64]) -> Result<HashMap<i64, HostRef>, StoreError> {
    Ok(sqlx::query_as!(
        HostRef,
        r#"SELECT h.id, h.name, h.folder_id,
                  CASE WHEN h.state <> 'enabled' THEN h.state WHEN h.check_mode = 'none' THEN 'none'
                       ELSE lower(coalesce(cs.state, 'PENDING')) END AS "state!"
           FROM hosts h LEFT JOIN check_status cs ON cs.host_id = h.id AND cs.service = ''
           WHERE h.id = ANY ($1)"#,
        ids
    )
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .map(|h| (h.id, h))
    .collect())
}

/// A cluster, with the check that reads it.
#[derive(Debug, Clone, PartialEq)]
pub struct Cluster {
    /// The host that stands for it.
    pub host_id: i64,
    /// Its name in the hypervisor; `None` until it was read.
    pub name: Option<String>,
    /// The name of the host.
    pub host: String,
    /// The folder of the host.
    pub folder_id: i64,
    /// One node that is in no cluster.
    pub single: bool,
    /// Version.
    pub version: Option<String>,
    /// More than half of the nodes are there.
    pub quorum: Option<bool>,
    /// Ceph.
    pub ceph: Option<String>,
    /// When it was read last (Unix seconds).
    pub read_at: Option<i64>,
    /// The check.
    pub service_id: i64,
    /// Its settings.
    pub params: serde_json::Value,
    /// `ok`, `warning`, `critical`, `unknown`, `pending`, `paused` or
    /// `disabled`.
    pub state: String,
    /// What it said.
    pub output: String,
}

/// All clusters, by name.
pub async fn clusters(conn: &mut PgConnection) -> Result<Vec<Cluster>, StoreError> {
    Ok(sqlx::query_as!(
        Cluster,
        r#"SELECT h.id AS host_id, c.name AS "name?", h.name AS host, h.folder_id, coalesce(c.single, false) AS "single!",
                  c.version AS "version?", c.quorum AS "quorum?", c.ceph AS "ceph?",
                  extract(epoch FROM c.read_at)::BIGINT AS "read_at?", s.id AS service_id, s.params,
                  CASE WHEN h.state <> 'enabled' THEN h.state WHEN s.state <> 'enabled' THEN s.state
                       ELSE lower(coalesce(cs.state, 'PENDING')) END AS "state!",
                  coalesce(cs.output, '') AS "output!"
           FROM services s JOIN hosts h ON h.id = s.host_id LEFT JOIN virt_clusters c ON c.host_id = h.id
           LEFT JOIN check_status cs ON cs.host_id = s.host_id AND cs.service = s.name
           WHERE s.kind = 'virt' AND s.params ->> 'part' = 'answers'
           ORDER BY lower(coalesce(c.name, h.name)), h.id"#
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// A node of a cluster.
#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    /// Id.
    pub id: i64,
    /// Its cluster.
    pub cluster_id: i64,
    /// Name.
    pub name: String,
    /// The host that it is.
    pub host_id: Option<i64>,
    /// The host that it may be.
    pub same_id: Option<i64>,
    /// The rest of the cluster sees it.
    pub online: bool,
    /// Its address in the cluster.
    pub address: Option<String>,
    /// Percent of all CPUs.
    pub cpu_pct: Option<f64>,
    /// CPU threads.
    pub cpus: Option<f64>,
    /// Bytes.
    pub memory_used: Option<f64>,
    /// Bytes.
    pub memory_total: Option<f64>,
    /// Bytes.
    pub disk_used: Option<f64>,
    /// Bytes.
    pub disk_total: Option<f64>,
    /// Seconds.
    pub uptime: Option<f64>,
    /// Version.
    pub version: Option<String>,
    /// Updates that wait.
    pub updates: Option<i32>,
}

/// The nodes of all clusters, by name.
pub async fn nodes(conn: &mut PgConnection) -> Result<Vec<Node>, StoreError> {
    Ok(sqlx::query_as!(
        Node,
        "SELECT id, cluster_id, name, host_id, same_id, online, host(address) AS address, cpu_pct, cpus, memory_used,
                memory_total, disk_used, disk_total, uptime, version, updates
         FROM virt_nodes ORDER BY cluster_id, lower(name), id"
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// A storage of a cluster, with the check that watches it.
#[derive(Debug, Clone, PartialEq)]
pub struct Storage {
    /// Id.
    pub id: i64,
    /// Its cluster.
    pub cluster_id: i64,
    /// Name.
    pub name: String,
    /// `""`: every node has the same.
    pub node: String,
    /// For people.
    pub kind: String,
    /// It can be reached.
    pub active: bool,
    /// Bytes.
    pub used: Option<f64>,
    /// Bytes.
    pub total: Option<f64>,
    /// What a pool says of itself.
    pub health: Option<String>,
    /// The check that watches it, the worst if there are more.
    pub service_id: Option<i64>,
    /// `ok`, `warning`, `critical`, `unknown` or `pending`.
    pub state: Option<String>,
}

/// The storages of all clusters, by name.
pub async fn storages(conn: &mut PgConnection) -> Result<Vec<Storage>, StoreError> {
    Ok(sqlx::query_as!(
        Storage,
        r#"SELECT s.id, s.cluster_id, s.name, s.node, s.kind, s.active, s.used, s.total, s.health,
                  w.id AS "service_id?", w.state AS "state?"
           FROM virt_storages s
           LEFT JOIN virt_nodes n ON n.cluster_id = s.cluster_id AND n.name = s.node
           LEFT JOIN LATERAL (
               SELECT v.id, lower(coalesce(cs.state, 'PENDING')) AS state FROM services v
               LEFT JOIN check_status cs ON cs.host_id = v.host_id AND cs.service = v.name
               WHERE v.host_id = CASE s.node WHEN '' THEN s.cluster_id ELSE n.host_id END AND v.kind = 'virt'
                 AND v.params ->> 'metric' IN ('virt_storage_pct', 'virt_storage_state', 'virt_pool_state')
                 AND v.params ->> 'instance' = s.name AND v.state = 'enabled'
               ORDER BY array_position(ARRAY['CRITICAL', 'WARNING', 'UNKNOWN', 'OK'], cs.state), v.id LIMIT 1) w ON true
           ORDER BY s.cluster_id, s.node <> '', lower(s.name), lower(s.node), s.id"#
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// A machine of a cluster.
#[derive(Debug, Clone, PartialEq)]
pub struct Machine {
    /// Id.
    pub id: i64,
    /// Its cluster.
    pub cluster_id: i64,
    /// Its number there.
    pub vmid: i64,
    /// Name.
    pub name: String,
    /// It shares the kernel of its node.
    pub container: bool,
    /// Where it is.
    pub node: String,
    /// Since when (Unix seconds); `None` since before it was seen first.
    pub since: Option<i64>,
    /// `running`, `stopped`, `paused` or `unknown`.
    pub status: String,
    /// Why it is off.
    pub off_why: Option<String>,
    /// Who switched it off.
    pub off_by: Option<String>,
    /// Percent of its CPUs.
    pub cpu_pct: Option<f64>,
    /// Its CPUs.
    pub cpus: Option<f64>,
    /// Bytes.
    pub memory_used: Option<f64>,
    /// Bytes.
    pub memory_total: Option<f64>,
    /// Bytes; only of a container.
    pub disk_used: Option<f64>,
    /// Bytes.
    pub disk_total: Option<f64>,
    /// Seconds.
    pub uptime: Option<f64>,
    /// Tags.
    pub tags: Vec<String>,
    /// High availability looks after it.
    pub ha: Option<String>,
    /// Its addresses.
    pub addresses: Vec<String>,
    /// When the last backup was (Unix seconds).
    pub backup_at: Option<i64>,
    /// How that went.
    pub backup_ok: Option<bool>,
    /// A backup job covers it.
    pub covered: Option<bool>,
    /// The host that it is.
    pub host_id: Option<i64>,
    /// The host that it may be.
    pub same_id: Option<i64>,
    /// `name` or `address`.
    pub same_by: Option<String>,
    /// Nobody wants it in Sentinel.
    pub ignored: bool,
    /// Since when it is deleted (Unix seconds).
    pub gone_at: Option<i64>,
}

/// Which machines.
#[derive(Debug, Clone, Copy, Default)]
pub struct Which<'a> {
    /// With these ids.
    pub ids: Option<&'a [i64]>,
    /// That are this host.
    pub host: Option<i64>,
    /// Of these clusters.
    pub clusters: Option<&'a [i64]>,
}

/// Machines, by name.
pub async fn machines(conn: &mut PgConnection, which: &Which<'_>) -> Result<Vec<Machine>, StoreError> {
    Ok(sqlx::query_as!(
        Machine,
        r#"SELECT id, cluster_id, vmid, name, container, node, extract(epoch FROM since)::BIGINT AS since, status,
                  off_why, off_by, cpu_pct, cpus, memory_used, memory_total, disk_used, disk_total, uptime, tags, ha,
                  ARRAY(SELECT host(a.a) FROM unnest(addresses) WITH ORDINALITY a (a, n) ORDER BY a.n) AS "addresses!",
                  extract(epoch FROM backup_at)::BIGINT AS backup_at, backup_ok, covered, host_id, same_id, same_by,
                  ignored_at IS NOT NULL AS "ignored!", extract(epoch FROM gone_at)::BIGINT AS gone_at
           FROM virt_machines
           WHERE ($1::BIGINT[] IS NULL OR id = ANY ($1)) AND ($2::BIGINT IS NULL OR host_id = $2)
             AND ($3::BIGINT[] IS NULL OR cluster_id = ANY ($3))
           ORDER BY lower(name), vmid, id"#,
        which.ids,
        which.host,
        which.clusters
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// A move from one node to another.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Move {
    /// When (Unix seconds).
    pub at: i64,
    /// From there.
    pub from: String,
    /// To there.
    pub to: String,
}

/// The last moves of a machine, the newest first.
pub async fn moves(conn: &mut PgConnection, machine: i64, limit: i64) -> Result<Vec<Move>, StoreError> {
    Ok(sqlx::query_as!(
        Move,
        r#"SELECT extract(epoch FROM at)::BIGINT AS "at!", from_node AS "from!", to_node AS "to!"
           FROM virt_moves WHERE machine_id = $1 ORDER BY virt_moves.at DESC LIMIT $2"#,
        machine,
        limit
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Moves older than a year go.
pub async fn purge(conn: &mut PgConnection) -> Result<(), StoreError> {
    sqlx::query!("DELETE FROM virt_moves WHERE at < now() - INTERVAL '1 year'")
        .execute(&mut *conn)
        .await?;
    Ok(())
}

// ---------------------------------------------------------------------------
// What people decide

/// What a person looks at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Thing {
    /// A node, by id.
    Node(i64),
    /// A machine, by id.
    Machine(i64),
}

/// Says which host it is. `false` when it is one already, or the host is
/// another node or machine.
pub async fn is_host(conn: &mut PgConnection, thing: Thing, host: i64) -> Result<bool, StoreError> {
    let done = match thing {
        Thing::Node(id) => {
            sqlx::query!(
                "UPDATE virt_nodes SET host_id = $2, same_id = NULL, not_same = array_remove(not_same, $2)
                 WHERE id = $1 AND host_id IS NULL AND NOT EXISTS (SELECT 1 FROM virt_nodes WHERE host_id = $2)",
                id,
                host
            )
            .execute(&mut *conn)
            .await?
        }
        Thing::Machine(id) => {
            sqlx::query!("DELETE FROM virt_machines WHERE host_id = $1 AND gone_at IS NOT NULL", host)
                .execute(&mut *conn)
                .await?;
            sqlx::query!(
                "UPDATE virt_machines
                 SET host_id = $2, same_id = NULL, same_by = NULL, ignored_at = NULL, not_same = array_remove(not_same, $2)
                 WHERE id = $1 AND host_id IS NULL AND NOT EXISTS (SELECT 1 FROM virt_machines WHERE host_id = $2)",
                id,
                host
            )
            .execute(&mut *conn)
            .await?
        }
    };
    Ok(done.rows_affected() > 0)
}

/// Says that it is not this host, also when it was linked to it.
pub async fn is_not_host(conn: &mut PgConnection, thing: Thing, host: i64) -> Result<(), StoreError> {
    match thing {
        Thing::Node(id) => {
            sqlx::query!(
                "UPDATE virt_nodes SET host_id = nullif(host_id, $2), same_id = nullif(same_id, $2),
                        not_same = array_append(array_remove(not_same, $2), $2)
                 WHERE id = $1",
                id,
                host
            )
            .execute(&mut *conn)
            .await?;
        }
        Thing::Machine(id) => {
            sqlx::query!(
                "UPDATE virt_machines SET host_id = nullif(host_id, $2), same_id = nullif(same_id, $2),
                        not_same = array_append(array_remove(not_same, $2), $2)
                 WHERE id = $1",
                id,
                host
            )
            .execute(&mut *conn)
            .await?;
        }
    }
    Ok(())
}

/// Ignores machines, or ends that. Returns the names of those where that is
/// new.
pub async fn ignore(conn: &mut PgConnection, ids: &[i64], on: bool) -> Result<Vec<String>, StoreError> {
    Ok(sqlx::query_scalar!(
        "UPDATE virt_machines SET ignored_at = CASE WHEN $2 THEN now() END
         WHERE id = ANY ($1) AND host_id IS NULL AND (ignored_at IS NULL) = $2 RETURNING name",
        ids,
        on
    )
    .fetch_all(&mut *conn)
    .await?)
}
