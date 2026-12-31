//! Subnets and which of their addresses are in use (phase 4, F7). Developer
//! notes: `v2/docs/dev/address-use.md`. Only IPv4: nobody runs out of the
//! other addresses.

use std::net::Ipv4Addr;

use ipnet::Ipv4Net;
use sqlx::PgConnection;

use crate::StoreError;

/// A subnet as people wrote it down.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Subnet {
    /// Id.
    pub id: i64,
    /// `10.20.50.0/24`.
    pub network: String,
    /// Empty: what the router says.
    pub name: String,
    /// VLAN.
    pub vlan: Option<i32>,
    /// Its site or folder.
    pub folder_id: Option<i64>,
    /// First address that DHCP hands out.
    pub dhcp_first: Option<String>,
    /// And the last.
    pub dhcp_last: Option<String>,
    /// Not in the list.
    pub hidden: bool,
}

/// All of them.
pub async fn subnets(conn: &mut PgConnection) -> Result<Vec<Subnet>, StoreError> {
    Ok(sqlx::query_as!(
        Subnet,
        r#"SELECT id, network::TEXT AS "network!", name, vlan, folder_id,
                  host(dhcp_first) AS dhcp_first, host(dhcp_last) AS dhcp_last, hidden
           FROM subnets ORDER BY network"#
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Writes one down, by its network. Gives its id.
pub async fn save(conn: &mut PgConnection, s: &Subnet) -> Result<i64, StoreError> {
    Ok(sqlx::query_scalar!(
        "INSERT INTO subnets (network, name, vlan, folder_id, dhcp_first, dhcp_last, hidden)
         VALUES ($1::TEXT::CIDR, $2, $3, $4, $5::TEXT::INET, $6::TEXT::INET, $7)
         ON CONFLICT (network) DO UPDATE SET name = EXCLUDED.name, vlan = EXCLUDED.vlan, folder_id = EXCLUDED.folder_id,
             dhcp_first = EXCLUDED.dhcp_first, dhcp_last = EXCLUDED.dhcp_last, hidden = EXCLUDED.hidden, updated_at = now()
         RETURNING id",
        s.network,
        s.name,
        s.vlan,
        s.folder_id,
        s.dhcp_first,
        s.dhcp_last,
        s.hidden
    )
    .fetch_one(&mut *conn)
    .await?)
}

/// Forgets what people wrote down about one.
pub async fn delete(conn: &mut PgConnection, id: i64) -> Result<bool, StoreError> {
    let done = sqlx::query!("DELETE FROM subnets WHERE id = $1", id)
        .execute(&mut *conn)
        .await?;
    Ok(done.rows_affected() > 0)
}

/// Keeps the addresses that a router has itself: port, address and prefix.
pub async fn sync_own(
    conn: &mut PgConnection,
    host: i64,
    own: &[(i64, Ipv4Net)],
    at: i64,
) -> Result<(), StoreError> {
    let ports: Vec<i64> = own.iter().map(|o| o.0).collect();
    let addresses: Vec<String> = own.iter().map(|o| o.1.to_string()).collect();
    sqlx::query!(
        "DELETE FROM interface_addresses WHERE host_id = $1 AND NOT (address = ANY($2::TEXT[]::INET[]))",
        host,
        &addresses
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!(
        "INSERT INTO interface_addresses (host_id, address, interface_id, at)
         SELECT DISTINCT ON (address) $1::BIGINT, address, port, to_timestamp($4::BIGINT)
         FROM unnest($2::BIGINT[], $3::TEXT[]::INET[]) AS n (port, address) ORDER BY address, port
         ON CONFLICT (host_id, address) DO UPDATE SET interface_id = EXCLUDED.interface_id, at = EXCLUDED.at",
        host,
        &ports,
        &addresses,
        at
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// An address that a router has itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Own {
    /// The router.
    pub host_id: i64,
    /// Its name.
    pub host: String,
    /// Its folder.
    pub folder_id: i64,
    /// Name of the port or VLAN interface.
    pub port: String,
    /// What people wrote on it.
    pub description: String,
    /// The address with its prefix: `10.20.50.1/24`.
    pub address: String,
}

/// The addresses of all routers, on ports that are still there.
pub async fn own(conn: &mut PgConnection) -> Result<Vec<Own>, StoreError> {
    Ok(sqlx::query_as!(
        Own,
        r#"SELECT h.id AS host_id, h.name AS host, h.folder_id, i.name AS port, i.description, a.address::TEXT AS "address!"
           FROM interface_addresses a JOIN hosts h ON h.id = a.host_id JOIN interfaces i ON i.id = a.interface_id
           WHERE i.gone_at IS NULL ORDER BY h.id, a.address"#
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// An address that is in use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seen {
    /// The address.
    pub address: Ipv4Addr,
    /// The device that has it, when a router tells.
    pub mac: Option<String>,
    /// When it was seen last (Unix seconds); `None` for a host that does not
    /// answer and that no router has seen.
    pub at: Option<i64>,
}

/// Every address that a router saw somebody have in the last 30 days, that a
/// router or a host has itself, or that a scan found, with who has it.
/// `within`: only in this network. `folders`: only what hosts in these saw.
pub async fn seen(
    conn: &mut PgConnection,
    within: Option<Ipv4Net>,
    folders: Option<&[i64]>,
) -> Result<Vec<Seen>, StoreError> {
    let rows = sqlx::query!(
        r#"WITH ours AS MATERIALIZED (
               SELECT id, address FROM hosts WHERE $2::BIGINT[] IS NULL OR folder_id = ANY($2)
           ), seen AS (
               SELECT s.address, s.mac, coalesce(s.until, greatest(r.at, s.since), s.since) AS at
               FROM arp_stays s JOIN ours o ON o.id = s.host_id
               LEFT JOIN table_reads r ON r.host_id = s.host_id AND r.kind = 'arp' AND r.vlan = 0
               UNION ALL
               SELECT host(a.address)::INET, i.mac, a.at
               FROM interface_addresses a JOIN ours o ON o.id = a.host_id JOIN interfaces i ON i.id = a.interface_id
               UNION ALL
               SELECT host(o.address)::INET, NULL, CASE WHEN c.state = 'UP' THEN c.last_check END
               FROM ours o LEFT JOIN check_status c ON c.host_id = o.id AND c.service = '' WHERE o.address IS NOT NULL
               UNION ALL
               SELECT host(a)::INET, f.mac, f.last_seen FROM found_devices f CROSS JOIN LATERAL unnest(f.address || f.addresses) AS a
               WHERE f.last_seen > now() - INTERVAL '30 days' AND ($2::BIGINT[] IS NULL OR f.folder_id = ANY($2))
           )
           SELECT host(address) AS "address!", mac::TEXT AS mac, extract(epoch FROM max(at))::BIGINT AS at
           FROM seen WHERE family(address) = 4 AND ($1::TEXT IS NULL OR address <<= $1::TEXT::CIDR)
           GROUP BY address, mac ORDER BY address, max(at) DESC NULLS LAST"#,
        within.map(|n| n.to_string()),
        folders
    )
    .fetch_all(&mut *conn)
    .await?;
    Ok(rows
        .into_iter()
        .filter_map(|r| {
            Some(Seen {
                address: r.address.parse().ok()?,
                mac: r.mac,
                at: r.at,
            })
        })
        .collect())
}

/// Who had an address in the table of one router, in turn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Turn {
    /// The router.
    pub host_id: i64,
    /// Its port, when that is known.
    pub port_id: Option<i64>,
    /// The address.
    pub address: Ipv4Addr,
    /// The device.
    pub mac: String,
}

/// The turns of the last day of every address that more than one device had
/// on the same port of the same router, the earliest first. Not between
/// parts of one device.
pub async fn turns(
    conn: &mut PgConnection,
    folders: Option<&[i64]>,
    at: i64,
) -> Result<Vec<Turn>, StoreError> {
    let rows = sqlx::query!(
        r#"WITH day AS MATERIALIZED (
               SELECT s.host_id, s.interface_id, s.address, s.mac, s.since, s.id FROM arp_stays s JOIN hosts h ON h.id = s.host_id
               WHERE coalesce(s.until, 'infinity') > to_timestamp($2::BIGINT) - INTERVAL '1 day' AND family(s.address) = 4
                 AND ($1::BIGINT[] IS NULL OR h.folder_id = ANY($1))
           ), several AS (
               SELECT d.host_id, d.interface_id, d.address FROM day d
               GROUP BY 1, 2, 3 HAVING count(DISTINCT d.mac) > 1 AND NOT EXISTS (
                   SELECT 1 FROM interfaces i WHERE i.mac = ANY(array_agg(d.mac))
                   GROUP BY i.host_id HAVING count(DISTINCT i.mac) = count(DISTINCT d.mac))
           )
           SELECT d.host_id, d.interface_id AS "port_id?", host(d.address) AS "address!", d.mac::TEXT AS "mac!"
           FROM day d JOIN several s ON s.host_id = d.host_id AND s.address = d.address
                AND s.interface_id IS NOT DISTINCT FROM d.interface_id
           ORDER BY d.host_id, d.interface_id, d.address, d.since, d.id"#,
        folders,
        at
    )
    .fetch_all(&mut *conn)
    .await?;
    Ok(rows
        .into_iter()
        .filter_map(|r| {
            Some(Turn {
                host_id: r.host_id,
                port_id: r.port_id,
                address: r.address.parse().ok()?,
                mac: r.mac,
            })
        })
        .collect())
}

/// Addresses with the VLAN that switches have their devices in now.
pub async fn vlans(conn: &mut PgConnection) -> Result<Vec<(Ipv4Addr, i32)>, StoreError> {
    Ok(sqlx::query!(
        r#"SELECT DISTINCT host(s.address) AS "address!", m.vlan FROM arp_stays s JOIN mac_stays m ON m.mac = s.mac
           WHERE s.until IS NULL AND m.until IS NULL AND m.vlan > 0 AND family(s.address) = 4"#
    )
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .filter_map(|r| Some((r.address.parse().ok()?, r.vlan)))
    .collect())
}

/// An address whose name leads to another one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Elsewhere {
    /// The address.
    pub address: Ipv4Addr,
    /// The name that DNS gives for it.
    pub name: String,
    /// The addresses that DNS gives for that name.
    pub points_to: Vec<String>,
}

/// Those that a person can do something about. Left out are names
/// - that stay on the same device: a router often has one for all of its
///   addresses;
/// - that three or more addresses have that are no host's, such as "iphone"
///   or a name that a maker gives all of its devices: nobody's entry is old;
/// - of a device with a made-up MAC address (a phone; not a KVM guest), which
///   is another one tomorrow;
/// - that lead to the asking server itself (127.0.0.0/8);
/// - of a device with two connections: the address that the name leads to is
///   in use and has the same name. When the device there had this address
///   before, it moved and the entry is old, which is told.
pub async fn elsewhere(conn: &mut PgConnection) -> Result<Vec<Elsewhere>, StoreError> {
    Ok(sqlx::query!(
        r#"WITH has AS (
               SELECT a.host_id, host(a.address) AS address FROM interface_addresses a
               JOIN interfaces i ON i.id = a.interface_id WHERE i.gone_at IS NULL
               UNION SELECT id, host(address) FROM hosts WHERE address IS NOT NULL),
           common AS (
               SELECT lower(dns) AS dns FROM station_names n
               WHERE dns IS NOT NULL AND NOT EXISTS (SELECT 1 FROM has h WHERE h.address = host(n.address))
               GROUP BY 1 HAVING count(*) >= 3),
           away AS (
               SELECT address AS at, host(address) AS address, dns, ARRAY(SELECT host(p) FROM unnest(points_to) AS p) AS points_to
               FROM station_names WHERE dns IS NOT NULL AND cardinality(points_to) > 0
                 AND NOT (address = ANY(points_to)) AND family(address) = 4
                 AND NOT EXISTS (SELECT 1 FROM unnest(points_to) AS p WHERE p <<= '127.0.0.0/8'))
           SELECT address AS "address!", dns AS "name!", points_to AS "points_to!" FROM away
           WHERE NOT EXISTS (SELECT 1 FROM has a JOIN has b ON b.host_id = a.host_id
                             WHERE a.address = away.address AND b.address = ANY(away.points_to))
             AND (lower(dns) NOT IN (SELECT dns FROM common)
                  OR EXISTS (SELECT 1 FROM has h WHERE h.address = away.address))
             AND NOT EXISTS (SELECT 1 FROM arp_stays s WHERE s.address = away.at AND s.until IS NULL
                             AND s.mac::TEXT ~ '^.[26ae]' AND s.mac::TEXT NOT LIKE '52:54:00:%')
             AND NOT EXISTS (
                 SELECT 1 FROM station_names o JOIN arp_stays t ON t.address = o.address AND t.until IS NULL
                 WHERE host(o.address) = ANY(away.points_to) AND lower(o.dns) = lower(away.dns)
                   AND NOT EXISTS (SELECT 1 FROM arp_stays e
                                   WHERE e.address = away.at AND e.mac = t.mac AND e.until IS NOT NULL))"#
    )
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .filter_map(|r| {
        Some(Elsewhere {
            address: r.address.parse().ok()?,
            name: r.name,
            points_to: r.points_to,
        })
    })
    .collect())
}

/// Hosts with an address in a network: the address, id, name and folder.
pub async fn hosts_in(
    conn: &mut PgConnection,
    within: Ipv4Net,
) -> Result<Vec<(Ipv4Addr, i64, String, i64)>, StoreError> {
    Ok(sqlx::query!(
        r#"SELECT host(address) AS "address!", id, name, folder_id FROM hosts
           WHERE address IS NOT NULL AND host(address)::INET <<= $1::TEXT::CIDR ORDER BY id"#,
        within.to_string()
    )
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .filter_map(|r| Some((r.address.parse().ok()?, r.id, r.name, r.folder_id)))
    .collect())
}
