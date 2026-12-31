//! What the network map shows, and where everything stands on it (migration
//! 0100). What belongs on a map is decided in `sentinel_server::maps`.
//! Developer notes: `v2/docs/dev/network-map.md`.

use serde_json::Value;
use sqlx::types::Json;
use sqlx::{AssertSqlSafe, PgConnection};

use crate::StoreError;
use crate::status::{CONFIRMED, PLACES};

/// A host that may be on a map.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Candidate {
    /// Host id.
    pub id: i64,
    /// Its name.
    pub name: String,
    /// `network`, `device` and so on.
    pub kind: String,
    /// Its address.
    pub address: Option<String>,
    /// The folder it is in.
    pub folder_id: i64,
    /// In the folder of the map, or below it.
    pub inside: bool,
    /// Its site.
    pub site_id: Option<i64>,
    /// That site's name.
    pub site: Option<String>,
    /// The name of the site it runs at, when that is not its own.
    pub runs_at: Option<String>,
    /// `up`, `down`, `unreachable`, `pending`, `paused`, `disabled`, or
    /// `none` when it is not checked. While a change is being confirmed it is
    /// the one before, as in the list of problems.
    pub state: String,
    /// Since when (Unix seconds).
    pub since: Option<i64>,
}

/// Every host but Sentinel's own, by id.
pub async fn candidates(conn: &mut PgConnection, folder: i64) -> Result<Vec<Candidate>, StoreError> {
    let sql = format!(
        "WITH {PLACES}
         SELECT h.id, h.name, h.kind, host(h.address) AS address, h.folder_id,
                h.folder_id IN (SELECT id FROM below) AS inside, p.site_id, p.site,
                (SELECT f.name FROM hosts_away a JOIN folders f ON f.id = a.site_id WHERE a.host_id = h.id) AS runs_at,
                CASE WHEN h.state <> 'enabled' THEN h.state
                     WHEN h.check_mode = 'none' THEN 'none'
                     ELSE lower(coalesce(cs.state, 'PENDING')) END AS state,
                CASE WHEN h.state <> 'enabled' THEN extract(epoch FROM h.state_since)::BIGINT
                     ELSE cs.since_s END AS since
         FROM hosts h JOIN places p ON p.id = h.folder_id
         LEFT JOIN {CONFIRMED} cs ON cs.host_id = h.id AND cs.service = ''
         WHERE h.check_mode <> 'self' AND $1::BIGINT[] IS NULL
         ORDER BY h.id"
    );
    Ok(sqlx::query_as(AssertSqlSafe(sql))
        // The fragment counts its folder as the second.
        .bind(None::<Vec<i64>>)
        .bind(folder)
        .fetch_all(&mut *conn)
        .await?)
}

/// Hosts that say they are servers to those next to them.
pub async fn heard_as_servers(conn: &mut PgConnection) -> Result<Vec<i64>, StoreError> {
    Ok(sqlx::query_scalar!(
        r#"SELECT DISTINCT peer_id AS "id!" FROM neighbors
           WHERE peer_id IS NOT NULL AND gone_at IS NULL
           GROUP BY peer_id HAVING bool_and(kind = 'server') ORDER BY 1"#
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Ports that lead to the internet: host and port.
pub async fn internet_ports(conn: &mut PgConnection) -> Result<Vec<(i64, i64)>, StoreError> {
    Ok(sqlx::query!(
        "SELECT host_id, id FROM interfaces
         WHERE role = 'wan' AND gone_at IS NULL AND admin_status <> 'down' ORDER BY id"
    )
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .map(|r| (r.host_id, r.id))
    .collect())
}

/// A member of a redundancy group: a host, or a port, also that of a circuit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Redundant {
    /// The group.
    pub group_id: i64,
    /// Used only when a primary one fails.
    pub backup: bool,
    /// The group runs on its backup now.
    pub on_backup: bool,
    /// The host, when it is one.
    pub host_id: Option<i64>,
    /// The port, when it is one.
    pub port_id: Option<i64>,
}

/// What people say backs each other up.
pub async fn redundant(conn: &mut PgConnection) -> Result<Vec<Redundant>, StoreError> {
    Ok(sqlx::query_as!(
        Redundant,
        r#"SELECT m.group_id, m.used_for = 'backup' AS "backup!", g.state = 'on_backup' AS "on_backup!",
                  m.host_id, coalesce(m.interface_id, c.interface_id) AS port_id
           FROM redundancy_members m
           JOIN redundancy_groups g ON g.id = m.group_id
           LEFT JOIN circuits c ON c.id = m.circuit_id
           ORDER BY m.group_id, m.place, m.id"#
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// The VLAN that each host has its address in: its MAC address comes from the
/// ARP tables of routers, and the VLAN from the MAC tables of switches.
pub async fn vlans(conn: &mut PgConnection) -> Result<Vec<(i64, i64)>, StoreError> {
    Ok(sqlx::query!(
        r#"SELECT DISTINCT ON (h.id) h.id, s.vlan::BIGINT AS "vlan!"
           FROM hosts h
           JOIN arp_stays a ON a.address = h.address AND a.until IS NULL
           JOIN mac_stays s ON s.mac = a.mac AND s.until IS NULL AND s.vlan > 0
           GROUP BY h.id, s.vlan
           ORDER BY h.id, count(*) DESC, s.vlan"#
    )
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .map(|r| (r.id, r.vlan))
    .collect())
}

/// Devices with stations on more than one of their networks, or that exchange
/// routes with others: those route, also when they are switches.
pub async fn routing_switches(conn: &mut PgConnection) -> Result<Vec<i64>, StoreError> {
    Ok(sqlx::query_scalar!(
        r#"SELECT host_id AS "id!" FROM arp_stays WHERE until IS NULL AND interface_id IS NOT NULL
         GROUP BY host_id HAVING count(DISTINCT interface_id) > 1
         UNION SELECT host_id FROM device_values
         WHERE metric IN ('bgp_neighbor_state', 'ospf_neighbor_state') AND at > now() - INTERVAL '1 day'
         ORDER BY 1"#
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// A host in the ARP table of another.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Routed {
    /// Whose table it is.
    pub host_id: i64,
    /// On which of its ports.
    pub port_id: i64,
    /// The host in it.
    pub peer_id: i64,
    /// The ports of that one with this MAC address: more than one when they
    /// share it.
    pub peer_ports: Vec<i64>,
    /// When the table was read (Unix seconds).
    pub at: i64,
}

/// Who has whom in their ARP table, known by the MAC address of a port or by
/// the address that Sentinel checks.
pub async fn routed(conn: &mut PgConnection) -> Result<Vec<Routed>, StoreError> {
    Ok(sqlx::query_as!(
        Routed,
        r#"SELECT a.host_id, a.interface_id AS "port_id!", p.host_id AS "peer_id!",
                  coalesce(array_agg(DISTINCT p.port_id) FILTER (WHERE p.port_id IS NOT NULL), '{}') AS "peer_ports!",
                  extract(epoch FROM max(coalesce(r.at, a.since)))::BIGINT AS "at!"
           FROM arp_stays a
           JOIN LATERAL (
               SELECT i.host_id, i.id AS port_id FROM interfaces i WHERE i.mac = a.mac AND i.gone_at IS NULL
               UNION ALL SELECT h.id, NULL FROM hosts h WHERE h.address = a.address
           ) p ON p.host_id <> a.host_id
           LEFT JOIN table_reads r ON r.host_id = a.host_id AND r.kind = 'arp'
           WHERE a.until IS NULL AND a.interface_id IS NOT NULL
           GROUP BY a.host_id, a.interface_id, p.host_id
           ORDER BY a.host_id, a.interface_id, p.host_id"#
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// A neighbor that a router has over OSPF or BGP, and is a host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session {
    /// Whose neighbor it is.
    pub host_id: i64,
    /// The neighbor.
    pub peer_id: i64,
    /// `ospf` or `bgp`.
    pub protocol: String,
    /// They exchange routes.
    pub up: bool,
    /// Somebody wants to know when they do not.
    pub watched: bool,
    /// When that was read (Unix seconds).
    pub at: i64,
}

/// Who exchanges routes with whom. A neighbor is known by its address: that
/// of a host, or one that an ARP table has with the MAC address of a port of
/// just one host.
pub async fn sessions(conn: &mut PgConnection) -> Result<Vec<Session>, StoreError> {
    Ok(sqlx::query_as!(
        Session,
        r#"WITH told AS (
               SELECT v.host_id, v.instance, split_part(v.metric, '_', 1) AS protocol, v.at,
                      CASE v.metric WHEN 'bgp_neighbor_state' THEN v.value = 6 ELSE v.value >= 4 END AS up
               FROM device_values v
               WHERE v.metric IN ('bgp_neighbor_state', 'ospf_neighbor_state') AND v.value IS NOT NULL
                 -- Not one that the device does not list any more.
                 AND v.at > (SELECT max(at) FROM device_values WHERE host_id = v.host_id AND metric = v.metric)
                            - INTERVAL '30 minutes'
           ), known AS (
               SELECT host(address) AS address, id AS host_id, 0 AS way FROM hosts WHERE address IS NOT NULL
               UNION ALL
               SELECT host(a.address), min(i.host_id), 1 FROM arp_stays a
               JOIN interfaces i ON i.mac = a.mac AND i.gone_at IS NULL
               WHERE a.until IS NULL AND host(a.address) IN (SELECT instance FROM told)
               GROUP BY 1 HAVING count(DISTINCT i.host_id) = 1
           )
           SELECT DISTINCT ON (t.host_id, t.protocol, t.instance)
                  t.host_id AS "host_id!", k.host_id AS "peer_id!", t.protocol AS "protocol!", t.up AS "up!",
                  extract(epoch FROM t.at)::BIGINT AS "at!",
                  EXISTS (SELECT 1 FROM services s WHERE s.host_id = t.host_id AND s.kind = 'snmp' AND s.state = 'enabled'
                            AND s.params ->> 'metric' = t.protocol || '_neighbor_state'
                            AND s.params ->> 'instance' = t.instance) AS "watched!"
           FROM told t JOIN known k ON k.address = t.instance AND k.host_id <> t.host_id
           ORDER BY t.host_id, t.protocol, t.instance, k.way, k.host_id"#
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// A port at the end of a link, and what goes through it now.
#[derive(Debug, Clone, PartialEq)]
pub struct Port {
    /// Its id.
    pub id: i64,
    /// Its host.
    pub host_id: i64,
    /// Its number on the device, while it is there.
    pub if_index: Option<i64>,
    /// Short name.
    pub name: String,
    /// What people wrote on the device.
    pub description: String,
    /// Bits per second.
    pub speed_bps: Option<i64>,
    /// `up`, `down` and so on.
    pub oper_status: String,
    /// The bundle it is in.
    pub bundle_id: Option<i64>,
    /// Bits per second that come in.
    pub coming: Option<f64>,
    /// And go out.
    pub going: Option<f64>,
    /// Errors per second.
    pub errors: Option<f64>,
    /// When this was read (Unix seconds).
    pub read_at: Option<i64>,
}

/// These ports.
pub async fn ports(conn: &mut PgConnection, ids: &[i64]) -> Result<Vec<Port>, StoreError> {
    Ok(sqlx::query_as!(
        Port,
        r#"SELECT i.id, i.host_id, i.if_index, i.name, i.description, i.oper_status, i.bundle_id,
                  -- VLANs and bridges name a speed that means nothing.
                  CASE WHEN i.kind <> 'virtual' THEN i.speed_bps END AS speed_bps,
                  max(v.value) FILTER (WHERE v.metric = 'port.in') AS coming,
                  max(v.value) FILTER (WHERE v.metric = 'port.out') AS going,
                  max(v.value) FILTER (WHERE v.metric = 'port.errors') AS errors,
                  extract(epoch FROM max(v.at) FILTER (WHERE v.metric IN ('port.in', 'port.out')))::BIGINT AS read_at
           FROM interfaces i
           LEFT JOIN device_values v ON v.host_id = i.host_id AND v.instance = i.id::TEXT
                                    AND v.metric IN ('port.in', 'port.out', 'port.errors')
           WHERE i.id = ANY($1) GROUP BY i.id ORDER BY i.id"#,
        ids
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Whether the host has this port.
pub async fn has_port(conn: &mut PgConnection, host: i64, port: i64) -> Result<bool, StoreError> {
    Ok(sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM interfaces WHERE id = $2 AND host_id = $1 AND gone_at IS NULL) AS "there!""#,
        host,
        port
    )
    .fetch_one(&mut *conn)
    .await?)
}

/// How long a ping of these hosts took last, in milliseconds, when that was
/// in the last 15 minutes. The host check goes first.
pub async fn latencies(conn: &mut PgConnection, hosts: &[i64]) -> Result<Vec<(i64, f64)>, StoreError> {
    Ok(sqlx::query!(
        r#"SELECT DISTINCT ON (s.host_id) s.host_id, m.value AS "ms!"
           FROM series s
           CROSS JOIN LATERAL (SELECT value FROM metrics
                               WHERE series_id = s.id AND at > now() - INTERVAL '15 minutes' AND value IS NOT NULL
                               ORDER BY at DESC LIMIT 1) m
           WHERE s.host_id = ANY($1) AND s.metric = 'rtt_avg'
           ORDER BY s.host_id, s.service <> '', s.id"#,
        hosts
    )
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .map(|r| (r.host_id, r.ms))
    .collect())
}

/// How many stations each host has on ports that lead to no other device of
/// the network.
pub async fn stations(conn: &mut PgConnection, hosts: &[i64]) -> Result<Vec<(i64, i64)>, StoreError> {
    Ok(sqlx::query!(
        r#"SELECT s.host_id, count(DISTINCT s.mac) AS "n!"
           FROM mac_stays s JOIN interfaces i ON i.id = s.interface_id
           WHERE s.until IS NULL AND s.host_id = ANY($1) AND i.role NOT IN ('uplink', 'network_link', 'wan')
           GROUP BY s.host_id"#,
        hosts
    )
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .map(|r| (r.host_id, r.n))
    .collect())
}

/// A map as it was drawn last.
#[derive(Debug, Clone)]
pub struct Stored {
    /// It was drawn in the last ten minutes.
    pub recent: bool,
    /// What was drawn.
    pub signature: String,
    /// What it remembers.
    pub places: Json<Value>,
    /// The drawing.
    pub drawing: Json<Value>,
    /// Goes up with every new drawing.
    pub version: i64,
    /// Why it is only a grid.
    pub fault: Option<String>,
    /// There are places to go back to, from before someone tidied up then
    /// (Unix seconds).
    pub tidied_at: Option<i64>,
    /// Who did.
    pub tidied_by: Option<String>,
}

/// The map of a folder. After [`lock`], nobody else changes it until the
/// transaction ends.
pub async fn get(conn: &mut PgConnection, folder: i64, variant: &str) -> Result<Option<Stored>, StoreError> {
    Ok(sqlx::query_as!(
        Stored,
        r#"SELECT signature, places AS "places: Json<Value>", drawing AS "drawing: Json<Value>", version, fault,
                  drawn_at > now() - INTERVAL '10 minutes' AS "recent!",
                  extract(epoch FROM tidied_at)::BIGINT AS tidied_at, tidied_by
           FROM maps WHERE folder_id = $1 AND variant = $2"#,
        folder,
        variant
    )
    .fetch_optional(&mut *conn)
    .await?)
}

/// One drawing of a folder at a time, until the transaction ends.
pub async fn lock(conn: &mut PgConnection, folder: i64) -> Result<(), StoreError> {
    sqlx::query!(
        "SELECT pg_advisory_xact_lock(7335, ($1::BIGINT % 2147483647)::INTEGER)",
        folder
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// A drawing to keep.
#[derive(Debug, Clone, Copy)]
pub struct Drawn<'a> {
    /// What was drawn.
    pub signature: &'a str,
    /// What it remembers.
    pub places: &'a Value,
    /// The drawing.
    pub drawing: &'a Value,
    /// Why it is only a grid.
    pub fault: Option<&'a str>,
}

/// Keeps a drawing in place of the one before, and returns its version.
/// `None` when the folder was deleted meanwhile.
pub async fn save(
    conn: &mut PgConnection,
    folder: i64,
    variant: &str,
    d: Drawn<'_>,
) -> Result<Option<i64>, StoreError> {
    Ok(sqlx::query_scalar!(
        "INSERT INTO maps (folder_id, variant, signature, places, drawing, fault)
         SELECT id, $2, $3, $4, $5, $6 FROM folders WHERE id = $1
         ON CONFLICT (folder_id, variant) DO UPDATE
         SET signature = EXCLUDED.signature, places = EXCLUDED.places, drawing = EXCLUDED.drawing,
             fault = EXCLUDED.fault, version = maps.version + 1, drawn_at = now()
         RETURNING version",
        folder,
        variant,
        d.signature,
        d.places,
        d.drawing,
        d.fault
    )
    .fetch_optional(&mut *conn)
    .await?)
}

/// Remembers the places as they are now, before someone tidies up.
pub async fn keep_places(
    conn: &mut PgConnection,
    folder: i64,
    variant: &str,
    by: &str,
) -> Result<bool, StoreError> {
    let done = sqlx::query!(
        "UPDATE maps SET places_before = places, tidied_at = now(), tidied_by = $3
         WHERE folder_id = $1 AND variant = $2",
        folder,
        variant,
        by
    )
    .execute(&mut *conn)
    .await?;
    Ok(done.rows_affected() > 0)
}

/// Goes back to the places from before, which then are gone. `None` when
/// there were none.
pub async fn take_places_before(
    conn: &mut PgConnection,
    folder: i64,
    variant: &str,
) -> Result<Option<Value>, StoreError> {
    let before = sqlx::query_scalar!(
        "SELECT places_before FROM maps WHERE folder_id = $1 AND variant = $2 FOR UPDATE",
        folder,
        variant
    )
    .fetch_optional(&mut *conn)
    .await?
    .flatten();
    if before.is_some() {
        sqlx::query!(
            "UPDATE maps SET places_before = NULL, tidied_at = NULL, tidied_by = NULL
             WHERE folder_id = $1 AND variant = $2",
            folder,
            variant
        )
        .execute(&mut *conn)
        .await?;
    }
    Ok(before)
}

/// Someone looks at it. Written at most once an hour.
pub async fn looked(conn: &mut PgConnection, folder: i64, variant: &str) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE maps SET looked_at = now()
         WHERE folder_id = $1 AND variant = $2 AND looked_at < now() - INTERVAL '1 hour'",
        folder,
        variant
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// The maps someone looked at in the last 90 days: folder and variant.
pub async fn in_use(conn: &mut PgConnection) -> Result<Vec<(i64, String)>, StoreError> {
    Ok(sqlx::query!(
        "SELECT folder_id, variant FROM maps WHERE looked_at > now() - INTERVAL '90 days' ORDER BY 1, 2"
    )
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .map(|r| (r.folder_id, r.variant))
    .collect())
}

/// Maps that are only a grid: the name of the folder, and why.
pub async fn faults(conn: &mut PgConnection) -> Result<Vec<(String, String)>, StoreError> {
    Ok(sqlx::query!(
        r#"SELECT f.name, m.fault AS "fault!" FROM maps m JOIN folders f ON f.id = m.folder_id
           WHERE m.fault IS NOT NULL ORDER BY 1"#
    )
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .map(|r| (r.name, r.fault))
    .collect())
}
