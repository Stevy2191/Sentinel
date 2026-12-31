//! What devices hear on their ports, over LLDP and CDP (migration 0072).
//! Which of our hosts a neighbor is, is decided in
//! `sentinel_server::devices::neighbors`; this module only keeps it.
//! Developer notes: `v2/docs/dev/devices.md`.

use std::collections::BTreeMap;

use ipnet::IpNet;
use serde::Serialize;
use sqlx::PgConnection;

use crate::StoreError;

/// A neighbor as a device tells of it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Heard {
    /// On which port.
    pub interface_id: Option<i64>,
    /// `lldp` or `cdp`.
    pub protocol: String,
    /// What it is recognized by: chassis id or device id.
    pub key: String,
    /// Its name.
    pub name: String,
    /// Its port, as it says it.
    pub port: String,
    /// What people wrote on that port.
    pub port_label: String,
    /// What it says it is.
    pub description: String,
    /// Its address.
    pub address: Option<String>,
    /// `switch`, `router`, `access_point`, `phone`, `server` or `other`.
    pub kind: String,
    /// Which of our hosts it is.
    pub peer_id: Option<i64>,
    /// And which port of it.
    pub peer_port_id: Option<i64>,
}

/// Keeps what a device hears now. `complete`: it was read to the end, so
/// what is missing on a port that is up is gone.
pub async fn sync(
    conn: &mut PgConnection,
    host: i64,
    now: &[Heard],
    complete: bool,
    at: i64,
) -> Result<(), StoreError> {
    sqlx::query!(
        "INSERT INTO neighbors AS n (host_id, interface_id, protocol, key, name, port, port_label, description,
                                     address, kind, peer_id, peer_port_id, first_seen, last_seen)
         SELECT $1, r.interface_id, r.protocol, r.key, r.name, r.port, r.port_label, r.description,
                r.address, r.kind, r.peer_id, r.peer_port_id, to_timestamp($3::BIGINT), to_timestamp($3::BIGINT)
         FROM jsonb_to_recordset($2) AS r (interface_id BIGINT, protocol TEXT, key TEXT, name TEXT, port TEXT,
              port_label TEXT, description TEXT, address INET, kind TEXT, peer_id BIGINT, peer_port_id BIGINT)
         ON CONFLICT (host_id, interface_id, protocol, key) DO UPDATE
         SET name = EXCLUDED.name, port = EXCLUDED.port, port_label = EXCLUDED.port_label,
             description = EXCLUDED.description, address = EXCLUDED.address, kind = EXCLUDED.kind,
             peer_id = EXCLUDED.peer_id, peer_port_id = EXCLUDED.peer_port_id,
             first_seen = CASE WHEN n.gone_at IS NULL THEN n.first_seen ELSE EXCLUDED.first_seen END,
             last_seen = EXCLUDED.last_seen, gone_at = NULL",
        host,
        sqlx::types::Json(now) as _,
        at
    )
    .execute(&mut *conn)
    .await?;
    if complete {
        sqlx::query!(
            "UPDATE neighbors n SET gone_at = to_timestamp($2::BIGINT)
             WHERE n.host_id = $1 AND n.gone_at IS NULL AND n.last_seen < to_timestamp($2::BIGINT)
               AND NOT EXISTS (SELECT 1 FROM interfaces i
                               WHERE i.id = n.interface_id AND i.if_index IS NOT NULL AND i.down_since IS NOT NULL)",
            host,
            at
        )
        .execute(&mut *conn)
        .await?;
        crate::stations::mark_read(conn, host, "neighbors", &[0], at).await?;
    }
    Ok(())
}

/// A neighbor as it is kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Neighbor {
    /// On which port, and its name.
    pub interface_id: Option<i64>,
    /// `lldp` or `cdp`.
    pub protocol: String,
    /// What it is recognized by.
    pub key: String,
    /// Its name.
    pub name: String,
    /// Its port, as it says it.
    pub port: String,
    /// What people wrote on that port.
    pub port_label: String,
    /// What it says it is.
    pub description: String,
    /// Its address.
    pub address: Option<IpNet>,
    /// `switch`, `router`, `access_point`, `phone`, `server` or `other`.
    pub kind: String,
    /// Which of our hosts it is.
    pub peer_id: Option<i64>,
    /// The name of that host, and its folder.
    pub peer: Option<String>,
    /// Its folder.
    pub peer_folder: Option<i64>,
    /// Its model, when it is read over SNMP too.
    pub peer_model: Option<String>,
    /// Which port of it, and that port's name.
    pub peer_port_id: Option<i64>,
    /// The name of that port.
    pub peer_port: Option<String>,
    /// The bundle that port is in.
    pub peer_bundle: Option<String>,
    /// Since when it is there (Unix seconds).
    pub first_seen: i64,
    /// When it was heard last (Unix seconds).
    pub last_seen: i64,
    /// It is not there any more.
    pub gone: bool,
}

/// The neighbors of a device, by port.
pub async fn list(conn: &mut PgConnection, host: i64) -> Result<Vec<Neighbor>, StoreError> {
    Ok(sqlx::query_as!(
        Neighbor,
        r#"SELECT n.interface_id, n.protocol, n.key, n.name, n.port, n.port_label, n.description,
                  n.address AS "address: IpNet", n.kind, n.peer_id, h.name AS "peer?", h.folder_id AS "peer_folder?",
                  (SELECT v.facts ->> 'model' FROM host_inventory v WHERE v.host_id = n.peer_id AND v.item = 'device' LIMIT 1) AS peer_model,
                  n.peer_port_id, p.name AS "peer_port?", b.name AS "peer_bundle?",
                  extract(epoch FROM n.first_seen)::BIGINT AS "first_seen!",
                  extract(epoch FROM n.last_seen)::BIGINT AS "last_seen!",
                  n.gone_at IS NOT NULL AS "gone!"
           FROM neighbors n
           LEFT JOIN interfaces i ON i.id = n.interface_id
           LEFT JOIN hosts h ON h.id = n.peer_id
           LEFT JOIN interfaces p ON p.id = n.peer_port_id
           LEFT JOIN interfaces b ON b.id = p.bundle_id
           WHERE n.host_id = $1
           ORDER BY i.if_index NULLS LAST, n.gone_at IS NOT NULL, n.protocol DESC, n.name, n.id"#,
        host
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// A neighbor that is none of our hosts yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unknown {
    /// Its row.
    pub id: i64,
    /// The device that heard it.
    pub host_id: i64,
    /// What it said.
    pub heard: Heard,
}

/// Neighbors that are none of our hosts yet, but could be this one by their
/// name, address, chassis id or MAC address.
pub async fn maybe(conn: &mut PgConnection, host: i64) -> Result<Vec<Unknown>, StoreError> {
    Ok(sqlx::query!(
        r#"WITH h AS MATERIALIZED (
               SELECT h.id, h.addresses || h.address AS addresses, h.name, h.dns_name, d.sys_name, d.chassis
               FROM hosts h LEFT JOIN snmp_devices d ON d.host_id = h.id WHERE h.id = $1
           ), names AS (
               SELECT split_part(lower(btrim(n)), '.', 1) AS name
               FROM h, unnest(ARRAY[h.name, h.dns_name, h.sys_name]) n WHERE n <> ''
           ), keys AS (
               SELECT lower(chassis) AS key FROM h WHERE chassis IS NOT NULL
               UNION SELECT i.mac::TEXT FROM interfaces i WHERE i.host_id = $1 AND i.mac IS NOT NULL
           ), addresses AS (
               SELECT host(a) AS address FROM h, unnest(h.addresses) a WHERE a IS NOT NULL
           )
           -- Each list is worked out once, not for each neighbor: there can be thousands.
           SELECT n.id, n.host_id, n.interface_id, n.protocol, n.key, n.name, n.port, n.port_label,
                  n.description, host(n.address) AS address, n.kind
           FROM neighbors n
           WHERE n.host_id <> $1 AND n.peer_id IS NULL AND n.gone_at IS NULL
             AND (split_part(lower(btrim(n.name)), '.', 1) IN (SELECT name FROM names)
                  OR lower(n.key) IN (SELECT key FROM keys)
                  OR host(n.address) IN (SELECT address FROM addresses))
           ORDER BY n.id LIMIT 200"#,
        host
    )
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .map(|r| Unknown {
        id: r.id,
        host_id: r.host_id,
        heard: Heard {
            interface_id: r.interface_id,
            protocol: r.protocol,
            key: r.key,
            name: r.name,
            port: r.port,
            port_label: r.port_label,
            description: r.description,
            address: r.address,
            kind: r.kind,
            ..Heard::default()
        },
    })
    .collect())
}

/// Writes down which of our hosts a neighbor is, and which port of it.
pub async fn set_peer(
    conn: &mut PgConnection,
    id: i64,
    peer: i64,
    port: Option<i64>,
) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE neighbors SET peer_id = $2, peer_port_id = $3 WHERE id = $1",
        id,
        peer,
        port
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Our hosts that a neighbor may be, by what it says of itself.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Candidates {
    /// By chassis id.
    pub chassis: BTreeMap<String, Vec<i64>>,
    /// By the MAC address of a port.
    pub macs: BTreeMap<String, Vec<i64>>,
    /// By the MAC address that routers have for the address of a host: also for
    /// one whose ports nobody can read.
    pub held: BTreeMap<String, Vec<i64>>,
    /// By address.
    pub addresses: BTreeMap<String, Vec<i64>>,
    /// Hosts with the names they go by, in small letters.
    pub names: Vec<(i64, String)>,
    /// The chassis ids of those hosts, where they are known.
    pub known: BTreeMap<i64, String>,
}

/// Looks for hosts, other than this one, with these chassis ids, addresses
/// (without a prefix) and names (small letters, without a domain). `at`: now.
pub async fn candidates(
    conn: &mut PgConnection,
    host: i64,
    chassis: &[String],
    macs: &[String],
    addresses: &[String],
    names: &[String],
    at: i64,
) -> Result<Candidates, StoreError> {
    let mut out = Candidates::default();
    for r in sqlx::query!(
        r#"SELECT chassis AS "chassis!", host_id FROM snmp_devices WHERE chassis = ANY($1) AND host_id <> $2"#,
        chassis,
        host
    )
    .fetch_all(&mut *conn)
    .await?
    {
        out.chassis.entry(r.chassis).or_default().push(r.host_id);
    }
    for r in sqlx::query!(
        r#"SELECT DISTINCT mac::TEXT AS "mac!", host_id FROM interfaces
           WHERE mac = ANY($1::TEXT[]::MACADDR[]) AND host_id <> $2"#,
        macs,
        host
    )
    .fetch_all(&mut *conn)
    .await?
    {
        out.macs.entry(r.mac).or_default().push(r.host_id);
    }
    for o in crate::connected::owners(&mut *conn, macs, at).await? {
        if o.host_id != host {
            out.held.entry(o.mac).or_default().push(o.host_id);
        }
    }
    for r in sqlx::query!(
        r#"SELECT DISTINCT host(a.address) AS "address!", h.id
           FROM hosts h CROSS JOIN LATERAL unnest(h.addresses || h.address) AS a (address)
           WHERE host(a.address) = ANY($1) AND h.id <> $2"#,
        addresses,
        host
    )
    .fetch_all(&mut *conn)
    .await?
    {
        out.addresses.entry(r.address).or_default().push(r.id);
    }
    for r in sqlx::query!(
        r#"SELECT DISTINCT h.id, lower(btrim(n.name)) AS "name!"
           FROM hosts h LEFT JOIN snmp_devices d ON d.host_id = h.id
           CROSS JOIN LATERAL unnest(ARRAY[h.name, h.dns_name, d.sys_name]) AS n (name)
           WHERE split_part(lower(btrim(n.name)), '.', 1) = ANY($1) AND h.id <> $2"#,
        names,
        host
    )
    .fetch_all(&mut *conn)
    .await?
    {
        out.names.push((r.id, r.name));
    }
    let named = out.names.iter().map(|(id, _)| *id);
    let ids: Vec<i64> = named
        .chain(out.macs.values().flatten().copied())
        .chain(out.held.values().flatten().copied())
        .chain(out.addresses.values().flatten().copied())
        .collect();
    for r in sqlx::query!(
        r#"SELECT host_id, chassis AS "chassis!" FROM snmp_devices WHERE host_id = ANY($1) AND chassis IS NOT NULL"#,
        &ids
    )
    .fetch_all(&mut *conn)
    .await?
    {
        out.known.insert(r.host_id, r.chassis);
    }
    Ok(out)
}

/// Writes down what a device calls itself to its neighbors. What it did not
/// say stays.
pub async fn itself(
    conn: &mut PgConnection,
    host: i64,
    sys_name: Option<&str>,
    chassis: Option<&str>,
) -> Result<(), StoreError> {
    sqlx::query!(
        "INSERT INTO snmp_devices AS d (host_id, sys_name, chassis) SELECT id, $2, $3 FROM hosts WHERE id = $1
         ON CONFLICT (host_id) DO UPDATE
         SET sys_name = coalesce(EXCLUDED.sys_name, d.sys_name), chassis = coalesce(EXCLUDED.chassis, d.chassis)
         WHERE (d.sys_name, d.chassis) IS DISTINCT FROM
               (coalesce(EXCLUDED.sys_name, d.sys_name), coalesce(EXCLUDED.chassis, d.chassis))",
        host,
        sys_name,
        chassis
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Removes neighbors that were not heard for 90 days.
pub async fn purge(conn: &mut PgConnection) -> Result<u64, StoreError> {
    Ok(
        sqlx::query!("DELETE FROM neighbors WHERE last_seen < now() - INTERVAL '90 days'")
            .execute(&mut *conn)
            .await?
            .rows_affected(),
    )
}
