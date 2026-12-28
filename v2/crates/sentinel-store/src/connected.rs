//! What is connected to a device, with all that is known of it, and the names
//! of stations (migration 0093). Where each one is, is decided in
//! `sentinel_server::connections::place`. Developer notes:
//! `v2/docs/dev/connections.md`.

use sqlx::PgConnection;

use crate::StoreError;

/// A station on a port, on one of the switches that have it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seen {
    /// The station.
    pub mac: String,
    /// The switch.
    pub host_id: i64,
    /// The port.
    pub port_id: i64,
    /// VLAN; 0 when the switch does not say.
    pub vlan: i32,
    /// Since when (Unix seconds).
    pub since: i64,
    /// Until when (Unix seconds).
    pub seen: i64,
}

/// Every place, in the last day, of every station that this device had in its
/// MAC table in the last day. Only ports with a connector.
pub async fn sightings(conn: &mut PgConnection, host: i64, at: i64) -> Result<Vec<Seen>, StoreError> {
    Ok(sqlx::query_as!(
        Seen,
        r#"SELECT s.mac::TEXT AS "mac!", s.host_id, s.interface_id AS port_id, s.vlan,
                  extract(epoch FROM s.since)::BIGINT AS "since!",
                  extract(epoch FROM coalesce(s.until, r.at, s.since))::BIGINT AS "seen!"
           FROM mac_stays s JOIN interfaces i ON i.id = s.interface_id AND i.kind <> 'virtual'
           LEFT JOIN table_reads r ON r.host_id = s.host_id AND r.kind = 'mac' AND r.vlan = s.vlan
           WHERE s.mac IN (SELECT mac FROM mac_stays WHERE host_id = $1)
             AND coalesce(s.until, r.at, s.since) > to_timestamp($2::BIGINT) - INTERVAL '1 day'
           ORDER BY s.id"#,
        host,
        at
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// How many stations each of these ports had in the last day.
pub async fn stations_on(
    conn: &mut PgConnection,
    ports: &[i64],
    at: i64,
) -> Result<Vec<(i64, i64)>, StoreError> {
    Ok(sqlx::query!(
        r#"SELECT interface_id, count(DISTINCT mac) AS "n!" FROM mac_stays
           WHERE interface_id = ANY($1)
             AND coalesce(until, to_timestamp($2::BIGINT)) > to_timestamp($2::BIGINT) - INTERVAL '1 day'
           GROUP BY interface_id"#,
        ports,
        at
    )
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .map(|r| (r.interface_id, r.n))
    .collect())
}

/// Something a device or a person says is on a port, or on a port of the
/// bundle that it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OnPort {
    /// The port.
    pub port_id: i64,
    /// `switch`, `router`, `access_point`, `phone`, `server` or `other`; for
    /// a link that no neighbor tells of, `switch` or `other`.
    pub kind: String,
    /// Which of our hosts it is.
    pub host_id: Option<i64>,
    /// The name of that host, and its folder.
    pub host: Option<String>,
    /// Its folder.
    pub folder_id: Option<i64>,
    /// What it calls itself; empty when only the link is known.
    pub name: String,
}

/// What is known to be on these ports.
pub async fn said_of(conn: &mut PgConnection, ports: &[i64]) -> Result<Vec<OnPort>, StoreError> {
    Ok(sqlx::query_as!(
        OnPort,
        r#"WITH these AS (
               SELECT id AS port_id, id AS via FROM interfaces WHERE id = ANY($1)
               UNION SELECT bundle_id, id FROM interfaces WHERE bundle_id = ANY($1)
               UNION SELECT id, bundle_id FROM interfaces WHERE id = ANY($1) AND bundle_id IS NOT NULL
           )
           SELECT t.port_id AS "port_id!", n.kind AS "kind!", n.peer_id AS host_id, h.name AS "host?", h.folder_id AS "folder_id?",
                  n.name AS "name!"
           FROM these t JOIN neighbors n ON n.interface_id = t.via AND n.gone_at IS NULL
           LEFT JOIN hosts h ON h.id = n.peer_id
           UNION
           SELECT t.port_id, CASE WHEN h.kind = 'network' OR EXISTS (SELECT 1 FROM mac_stays m WHERE m.host_id = h.id)
                                  THEN 'switch' ELSE 'other' END, h.id, h.name, h.folder_id, ''
           FROM these t
           JOIN links l ON t.via IN (l.a_port_id, l.b_port_id) AND NOT l.hidden AND NOT l.faded
           JOIN hosts h ON h.id = CASE WHEN l.a_port_id = t.via THEN l.b_host_id ELSE l.a_host_id END
           WHERE NOT EXISTS (SELECT 1 FROM neighbors n WHERE n.interface_id = t.via AND n.gone_at IS NULL AND n.peer_id = h.id)
           ORDER BY 1, 2, 6, 3"#,
        ports
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// An address of a station, and its names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Address {
    /// The station.
    pub mac: String,
    /// The address.
    pub address: String,
    /// Its name in DNS.
    pub dns: Option<String>,
    /// What it calls itself over NetBIOS.
    pub netbios: Option<String>,
}

/// The addresses that these stations have now or had in the last day.
pub async fn addresses(
    conn: &mut PgConnection,
    macs: &[String],
    at: i64,
) -> Result<Vec<Address>, StoreError> {
    Ok(sqlx::query_as!(
        Address,
        r#"SELECT s.mac::TEXT AS "mac!", host(s.address) AS "address!", n.dns, n.netbios
           FROM arp_stays s LEFT JOIN station_names n ON n.address = s.address
           WHERE s.mac = ANY($1::TEXT[]::MACADDR[])
             AND coalesce(s.until, to_timestamp($2::BIGINT)) > to_timestamp($2::BIGINT) - INTERVAL '1 day'
           GROUP BY s.mac, s.address, n.dns, n.netbios ORDER BY s.mac, s.address"#,
        macs,
        at
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// What the device with an address calls itself over LLDP or CDP.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaysItIs {
    /// The address.
    pub address: String,
    /// Its name.
    pub name: String,
}

/// The names that these stations tell switches, by address. An address that
/// two of them claim has none.
pub async fn said_at(conn: &mut PgConnection, macs: &[String]) -> Result<Vec<SaysItIs>, StoreError> {
    Ok(sqlx::query_as!(
        SaysItIs,
        r#"SELECT host(n.address) AS "address!", min(n.name) AS "name!" FROM neighbors n
           WHERE n.gone_at IS NULL AND n.name <> ''
             AND n.address IN (SELECT address FROM arp_stays WHERE mac = ANY($1::TEXT[]::MACADDR[]))
           GROUP BY n.address HAVING count(DISTINCT n.name) = 1"#,
        macs
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// The hosts that each of these stations is, by the MAC addresses of its
/// ports, or else by the address that routers have for it, or had in the last
/// day while no other station took it. Two hosts with one address are both
/// that station, the older first. A MAC address that two hosts have on their
/// ports, or for two addresses, is none of them.
pub async fn owners(conn: &mut PgConnection, macs: &[String], at: i64) -> Result<Vec<Owner>, StoreError> {
    Ok(sqlx::query_as!(
        Owner,
        r#"WITH ports AS (
               SELECT DISTINCT i.mac, i.host_id FROM interfaces i
               WHERE i.mac = ANY($1::TEXT[]::MACADDR[]) AND i.if_index IS NOT NULL
           ), held AS (
               SELECT DISTINCT s.mac, host(s.address) AS address FROM arp_stays s
               WHERE s.mac = ANY($1::TEXT[]::MACADDR[])
                 AND coalesce(s.until, to_timestamp($2::BIGINT)) > to_timestamp($2::BIGINT) - INTERVAL '1 day'
                 AND (s.until IS NULL OR NOT EXISTS (
                     SELECT 1 FROM arp_stays n WHERE n.address = s.address AND n.mac <> s.mac
                     AND coalesce(n.until, 'infinity') > s.until))
           ), routers AS (
               SELECT a.mac, h.id AS host_id, a.address FROM held a JOIN hosts h ON host(h.address) = a.address
               WHERE NOT EXISTS (SELECT 1 FROM ports p WHERE p.mac = a.mac)
           ), owners AS (
               SELECT mac, min(host_id) AS host_id FROM ports GROUP BY mac HAVING count(*) = 1
               UNION ALL
               SELECT mac, host_id FROM routers
               WHERE mac IN (SELECT mac FROM routers GROUP BY mac HAVING count(DISTINCT address) = 1)
           )
           SELECT o.mac::TEXT AS "mac!", h.id AS host_id, h.name, h.folder_id
           FROM owners o JOIN hosts h ON h.id = o.host_id ORDER BY o.mac, h.id"#,
        macs,
        at
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// A station that is one of our hosts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Owner {
    /// The station.
    pub mac: String,
    /// The host.
    pub host_id: i64,
    /// Its name.
    pub name: String,
    /// Its folder.
    pub folder_id: i64,
}

/// A station that only the ARP table of this device knows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Only {
    /// The station.
    pub mac: String,
    /// The port or VLAN interface it is on.
    pub port_id: Option<i64>,
    /// Since when (Unix seconds).
    pub since: i64,
    /// When it was seen last (Unix seconds).
    pub seen: i64,
}

/// Stations that this device has an address for, now, and that no switch has
/// in its MAC table for a day.
pub async fn only_in_arp(conn: &mut PgConnection, host: i64, at: i64) -> Result<Vec<Only>, StoreError> {
    Ok(sqlx::query_as!(
        Only,
        r#"SELECT s.mac::TEXT AS "mac!", min(s.interface_id) AS port_id,
                  extract(epoch FROM min(s.since))::BIGINT AS "since!",
                  extract(epoch FROM max(coalesce(r.at, s.since)))::BIGINT AS "seen!"
           FROM arp_stays s LEFT JOIN table_reads r ON r.host_id = s.host_id AND r.kind = 'arp' AND r.vlan = 0
           WHERE s.host_id = $1 AND s.until IS NULL
             AND NOT EXISTS (SELECT 1 FROM mac_stays m WHERE m.mac = s.mac
                             AND coalesce(m.until, to_timestamp($2::BIGINT)) > to_timestamp($2::BIGINT) - INTERVAL '1 day')
             AND NOT EXISTS (SELECT 1 FROM interfaces i WHERE i.host_id = $1 AND i.mac = s.mac)
           GROUP BY s.mac ORDER BY s.mac"#,
        host,
        at
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Addresses on our own networks whose names were not asked for a day.
pub async fn nameless(conn: &mut PgConnection, at: i64, limit: i64) -> Result<Vec<String>, StoreError> {
    Ok(sqlx::query_scalar!(
        r#"SELECT host(a.address) AS "a!" FROM (SELECT DISTINCT address FROM arp_stays WHERE until IS NULL) AS a
           LEFT JOIN station_names n ON n.address = a.address
           WHERE (a.address <<= '10.0.0.0/8' OR a.address <<= '172.16.0.0/12' OR a.address <<= '192.168.0.0/16'
                  OR a.address <<= 'fc00::/7')
             AND (n.asked_at IS NULL OR n.asked_at < to_timestamp($1::BIGINT) - INTERVAL '1 day')
           ORDER BY n.asked_at NULLS FIRST, a.address LIMIT $2"#,
        at,
        limit
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Keeps the names of an address, and the addresses that DNS gives for the
/// first of them. One that did not answer has none.
pub async fn named(
    conn: &mut PgConnection,
    address: &str,
    dns: Option<&str>,
    netbios: Option<&str>,
    points_to: Option<&[String]>,
    at: i64,
) -> Result<(), StoreError> {
    sqlx::query!(
        "INSERT INTO station_names (address, dns, netbios, points_to, asked_at)
         VALUES ($1::TEXT::INET, $2, $3, $4::TEXT[]::INET[], to_timestamp($5::BIGINT))
         ON CONFLICT (address) DO UPDATE SET dns = EXCLUDED.dns, netbios = EXCLUDED.netbios,
             points_to = EXCLUDED.points_to, asked_at = EXCLUDED.asked_at",
        address,
        dns,
        netbios,
        points_to,
        at
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}
