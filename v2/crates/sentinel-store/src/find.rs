//! Finds devices in the MAC and ARP tables of the last 30 days, and hosts
//! (phase 4, F1). What was typed is read in `sentinel_server::connections::asked`.
//! Developer notes: `v2/docs/dev/find-a-device.md`.

use sqlx::PgConnection;

use crate::StoreError;

/// What to look for, one entry each. The patterns are those of `LIKE`, in
/// small letters.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Asks {
    /// Which question it belongs to.
    pub n: Vec<i32>,
    /// `mac` (without colons), `address` or `name`.
    pub kind: Vec<String>,
    /// The pattern.
    pub pattern: Vec<String>,
    /// How well it fits: 0 is best.
    pub rank: Vec<i32>,
}

/// A station that fits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    /// Which question it answers.
    pub n: i32,
    /// The station.
    pub mac: String,
    /// How many there are for this question.
    pub total: i64,
}

/// The stations that fit, the best first, at most `limit` for each question.
/// `makers`: the first halves of MAC addresses (`00:00:0c:00:00:00`) that fit
/// question 0. `folders`: only what hosts in these have seen.
pub async fn stations(
    conn: &mut PgConnection,
    asks: &Asks,
    makers: &[String],
    folders: Option<&[i64]>,
    limit: i64,
) -> Result<Vec<Hit>, StoreError> {
    Ok(sqlx::query_as!(
        Hit,
        r#"WITH asks AS MATERIALIZED (
               SELECT * FROM unnest($1::INTEGER[], $2::TEXT[], $3::TEXT[], $4::INTEGER[]) AS a (n, kind, pattern, rank)
           ), seen_by AS MATERIALIZED (
               SELECT id FROM hosts WHERE $6::BIGINT[] IS NULL OR folder_id = ANY($6)
           ), addressed AS MATERIALIZED (
               SELECT s.mac, s.address, max(coalesce(s.until, 'infinity')) AS last
               FROM arp_stays s JOIN seen_by b ON b.id = s.host_id GROUP BY s.mac, s.address
           ), here AS MATERIALIZED (
               SELECT mac, max(last) AS last FROM (
                   SELECT s.mac, max(coalesce(s.until, 'infinity')) AS last
                   FROM mac_stays s JOIN seen_by b ON b.id = s.host_id GROUP BY s.mac
                   UNION ALL SELECT mac, last FROM addressed
               ) AS a GROUP BY mac
           ), called AS (
               SELECT a.mac, lower(w.name) AS name FROM addressed a JOIN station_names n ON n.address = a.address
               CROSS JOIN LATERAL (VALUES (n.dns), (n.netbios)) AS w (name)
               WHERE w.name IS NOT NULL
               UNION SELECT a.mac, lower(n.name) FROM addressed a JOIN neighbors n ON n.address = a.address
               WHERE n.gone_at IS NULL AND n.name <> ''
               UNION SELECT h.mac, lower(n.name) FROM here h JOIN neighbors n ON n.key = h.mac::TEXT
               WHERE n.gone_at IS NULL AND n.name <> ''
           ), found AS (
               SELECT a.n, h.mac, a.rank FROM here h
               JOIN asks a ON a.kind = 'mac' AND replace(h.mac::TEXT, ':', '') LIKE a.pattern
               UNION ALL
               -- Who has the address now goes before who had it.
               SELECT a.n, s.mac, a.rank + CASE WHEN s.last = 'infinity' THEN 0 ELSE 5 END FROM addressed s
               JOIN asks a ON a.kind = 'address' AND host(s.address) LIKE a.pattern
               UNION ALL
               SELECT a.n, c.mac, a.rank FROM called c JOIN asks a ON a.kind = 'name' AND c.name LIKE a.pattern
               UNION ALL
               SELECT 0, h.mac, 9 FROM here h WHERE trunc(h.mac) = ANY($5::TEXT[]::MACADDR[])
           ), best AS (
               SELECT f.n, f.mac, min(f.rank) AS rank, max(h.last) AS last
               FROM found f JOIN here h ON h.mac = f.mac GROUP BY f.n, f.mac
           ), sorted AS (
               SELECT n, mac, row_number() OVER (PARTITION BY n ORDER BY rank, last DESC, mac) AS place,
                      count(*) OVER (PARTITION BY n) AS total
               FROM best
           )
           SELECT n AS "n!", mac::TEXT AS "mac!", total AS "total!" FROM sorted WHERE place <= $7 ORDER BY n, place"#,
        &asks.n,
        &asks.kind,
        &asks.pattern,
        &asks.rank,
        makers,
        folders,
        limit
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// A host that fits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostHit {
    /// Which question it answers.
    pub n: i32,
    /// The host.
    pub id: i64,
    /// Its name.
    pub name: String,
    /// Its address.
    pub address: Option<String>,
    /// How many there are for this question.
    pub total: i64,
}

/// Devices in Sentinel that fit by name, address, serial number or the MAC
/// address of a port, the best first.
pub async fn hosts(
    conn: &mut PgConnection,
    asks: &Asks,
    folders: Option<&[i64]>,
    limit: i64,
) -> Result<Vec<HostHit>, StoreError> {
    Ok(sqlx::query_as!(
        HostHit,
        r#"WITH asks AS MATERIALIZED (
               SELECT * FROM unnest($1::INTEGER[], $2::TEXT[], $3::TEXT[], $4::INTEGER[]) AS a (n, kind, pattern, rank)
           ), ours AS MATERIALIZED (
               SELECT id, name, dns_name, address FROM hosts
               WHERE kind IN ('device', 'network', 'ups', 'printer') AND ($5::BIGINT[] IS NULL OR folder_id = ANY($5))
           ), words AS MATERIALIZED (
               SELECT id, 'name' AS kind, lower(name) AS word FROM ours
               UNION SELECT id, 'name', lower(dns_name) FROM ours WHERE dns_name IS NOT NULL
               UNION SELECT id, 'address', host(address) FROM ours WHERE address IS NOT NULL
               UNION SELECT o.id, 'name', lower(i.facts ->> 'serial') FROM ours o JOIN host_inventory i ON i.host_id = o.id
                     WHERE i.gone_at IS NULL AND i.facts ->> 'serial' <> ''
               UNION SELECT o.id, 'mac', replace(p.mac::TEXT, ':', '') FROM ours o JOIN interfaces p ON p.host_id = o.id
                     WHERE p.mac IS NOT NULL AND p.if_index IS NOT NULL
           ), best AS (
               SELECT a.n, w.id, min(a.rank) AS rank FROM words w JOIN asks a ON a.kind = w.kind AND w.word LIKE a.pattern
               GROUP BY a.n, w.id
           ), sorted AS (
               SELECT b.n, o.id, o.name, host(o.address) AS address,
                      row_number() OVER (PARTITION BY b.n ORDER BY b.rank, lower(o.name), o.id) AS place,
                      count(*) OVER (PARTITION BY b.n) AS total
               FROM best b JOIN ours o ON o.id = b.id
           )
           SELECT n AS "n!", id AS "id!", name AS "name!", address, total AS "total!"
           FROM sorted WHERE place <= $6 ORDER BY n, place"#,
        &asks.n,
        &asks.kind,
        &asks.pattern,
        &asks.rank,
        folders,
        limit
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// The stations of the last 30 days that these hosts are, by the MAC
/// addresses of their ports or by their address; the host first.
pub async fn stations_of(conn: &mut PgConnection, hosts: &[i64]) -> Result<Vec<(i64, String)>, StoreError> {
    Ok(sqlx::query!(
        r#"SELECT DISTINCT a.host_id AS "host_id!", a.mac::TEXT AS "mac!" FROM (
               SELECT i.host_id, i.mac FROM interfaces i
               WHERE i.host_id = ANY($1) AND i.mac IS NOT NULL AND i.if_index IS NOT NULL
                 AND (EXISTS (SELECT 1 FROM mac_stays m WHERE m.mac = i.mac) OR EXISTS (SELECT 1 FROM arp_stays s WHERE s.mac = i.mac))
               UNION
               SELECT h.id, s.mac FROM hosts h JOIN arp_stays s ON s.address = host(h.address)::INET
               WHERE h.id = ANY($1) AND s.until IS NULL
           ) AS a ORDER BY 1, 2"#,
        hosts
    )
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .map(|r| (r.host_id, r.mac))
    .collect())
}

/// The serial number that each of these hosts says it has.
pub async fn serials(conn: &mut PgConnection, hosts: &[i64]) -> Result<Vec<(i64, String)>, StoreError> {
    Ok(sqlx::query!(
        r#"SELECT host_id, facts ->> 'serial' AS "serial!" FROM host_inventory
           WHERE host_id = ANY($1) AND item = 'device' AND gone_at IS NULL AND facts ->> 'serial' <> ''"#,
        hosts
    )
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .map(|r| (r.host_id, r.serial))
    .collect())
}

/// A stay on a port with a connector.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stay {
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
    /// Until when; `None` while it is there, as of `seen`.
    pub until: Option<i64>,
    /// When it was seen there last.
    pub seen: i64,
}

/// Every stay of these stations in the last 30 days.
pub async fn stays(conn: &mut PgConnection, macs: &[String]) -> Result<Vec<Stay>, StoreError> {
    Ok(sqlx::query_as!(
        Stay,
        r#"SELECT s.mac::TEXT AS "mac!", s.host_id, s.interface_id AS port_id, s.vlan,
                  extract(epoch FROM s.since)::BIGINT AS "since!", extract(epoch FROM s.until)::BIGINT AS until,
                  extract(epoch FROM coalesce(s.until, greatest(r.at, s.since), s.since))::BIGINT AS "seen!"
           FROM mac_stays s JOIN interfaces i ON i.id = s.interface_id AND i.kind <> 'virtual'
           LEFT JOIN table_reads r ON r.host_id = s.host_id AND r.kind = 'mac' AND r.vlan = s.vlan
           WHERE s.mac = ANY($1::TEXT[]::MACADDR[]) ORDER BY s.id"#,
        macs
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// How many stations a port had in the day before each of these moments.
pub async fn stations_then(
    conn: &mut PgConnection,
    ports: &[i64],
    at: &[i64],
) -> Result<Vec<(i64, i64, i64)>, StoreError> {
    Ok(sqlx::query!(
        r#"SELECT a.port AS "port!", a.at AS "at!", n.n AS "n!"
           FROM unnest($1::BIGINT[], $2::BIGINT[]) AS a (port, at)
           CROSS JOIN LATERAL (
               SELECT count(DISTINCT s.mac) AS n FROM mac_stays s
               WHERE s.interface_id = a.port AND s.since <= to_timestamp(a.at)
                 AND coalesce(s.until, 'infinity') > to_timestamp(a.at) - INTERVAL '1 day') AS n"#,
        ports,
        at
    )
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .map(|r| (r.port, r.at, r.n))
    .collect())
}

/// An address that a station has or had.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Addressed {
    /// The station.
    pub mac: String,
    /// The router.
    pub host_id: i64,
    /// Its port or VLAN interface, when that is known.
    pub port_id: Option<i64>,
    /// The address.
    pub address: String,
    /// Since when (Unix seconds).
    pub since: i64,
    /// Until when; `None` while it has it, as of `seen`.
    pub until: Option<i64>,
    /// When it was seen last.
    pub seen: i64,
    /// Its name in DNS.
    pub dns: Option<String>,
    /// What it calls itself over NetBIOS.
    pub netbios: Option<String>,
}

/// The addresses of these stations in the last 30 days, the latest first.
pub async fn addresses(conn: &mut PgConnection, macs: &[String]) -> Result<Vec<Addressed>, StoreError> {
    Ok(sqlx::query_as!(
        Addressed,
        r#"SELECT * FROM (
               SELECT s.mac::TEXT AS "mac!", s.host_id, s.interface_id AS port_id, host(s.address) AS "address!",
                      extract(epoch FROM s.since)::BIGINT AS "since!", extract(epoch FROM s.until)::BIGINT AS until,
                      extract(epoch FROM coalesce(s.until, greatest(r.at, s.since), s.since))::BIGINT AS "seen!",
                      n.dns, n.netbios
               FROM arp_stays s LEFT JOIN table_reads r ON r.host_id = s.host_id AND r.kind = 'arp' AND r.vlan = 0
               LEFT JOIN station_names n ON n.address = s.address
               WHERE s.mac = ANY($1::TEXT[]::MACADDR[])
           ) AS a ORDER BY "seen!" DESC, "address!", host_id"#,
        macs
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// What these stations call themselves over LLDP, by the MAC address they
/// give there. One with two names has none.
pub async fn said(conn: &mut PgConnection, macs: &[String]) -> Result<Vec<(String, String)>, StoreError> {
    Ok(sqlx::query!(
        r#"SELECT key AS "mac!", min(name) AS "name!" FROM neighbors
           WHERE gone_at IS NULL AND name <> '' AND key = ANY($1) GROUP BY key HAVING count(DISTINCT name) = 1"#,
        macs
    )
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .map(|r| (r.mac, r.name))
    .collect())
}

/// Names of hosts and the folders they are in.
pub async fn host_names(conn: &mut PgConnection, ids: &[i64]) -> Result<Vec<(i64, String, i64)>, StoreError> {
    Ok(
        sqlx::query!("SELECT id, name, folder_id FROM hosts WHERE id = ANY($1)", ids)
            .fetch_all(&mut *conn)
            .await?
            .into_iter()
            .map(|r| (r.id, r.name, r.folder_id))
            .collect(),
    )
}
