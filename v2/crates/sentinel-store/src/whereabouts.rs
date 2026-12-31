//! At which site a host runs (migration 0270). What is made of it is decided
//! in `sentinel_server::connections::runs_at`. Developer notes:
//! `v2/docs/dev/where-a-host-runs.md`.

use sqlx::PgConnection;

use crate::StoreError;

/// A host that can run elsewhere: anything that is not part of the network
/// itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Movable {
    /// The host.
    pub id: i64,
    /// Its folder.
    pub folder_id: i64,
    /// It answers, or nobody asks it.
    pub up: bool,
}

/// All of them.
pub async fn movable(conn: &mut PgConnection) -> Result<Vec<Movable>, StoreError> {
    Ok(sqlx::query_as!(
        Movable,
        r#"SELECT h.id, h.folder_id, (h.state = 'enabled' AND (h.check_mode = 'none' OR coalesce(cs.state = 'UP', false))) AS "up!"
           FROM hosts h LEFT JOIN check_status cs ON cs.host_id = h.id AND cs.service = ''
           WHERE h.kind IN ('device', 'ups', 'printer') AND h.check_mode <> 'self'
             AND NOT EXISTS (SELECT 1 FROM outside_services o WHERE o.host_id = h.id)
             AND NOT EXISTS (SELECT 1 FROM table_reads r WHERE r.host_id = h.id AND r.kind = 'mac')
           ORDER BY h.id"#
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// A port that has one of these hosts now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sighting {
    /// The host.
    pub host_id: i64,
    /// The switch.
    pub switch_id: i64,
    /// Its folder.
    pub folder_id: i64,
    /// The port.
    pub port_id: i64,
    /// Since when, as far as we know (Unix seconds); `None`: it is new.
    pub since: Option<i64>,
    /// When the switch said so last (Unix seconds).
    pub read: i64,
}

/// Where these hosts are in the MAC tables now. A host is found by the MAC
/// addresses that its ports and its agent have, and by the one that a router
/// has for its address. One that belongs to two of our hosts says nothing.
pub async fn sightings(conn: &mut PgConnection) -> Result<Vec<Sighting>, StoreError> {
    Ok(sqlx::query_as!(
        Sighting,
        r#"WITH own AS (
               SELECT i.host_id, i.mac FROM interfaces i WHERE i.mac IS NOT NULL AND i.if_index IS NOT NULL
               UNION
               SELECT a.host_id, m.mac FROM agents a CROSS JOIN LATERAL unnest(a.macs) AS m (mac)
               WHERE a.host_id IS NOT NULL
           ), routed AS (
               SELECT DISTINCT h.id AS host_id, s.mac FROM hosts h
               JOIN arp_stays s ON s.address = host(h.address)::INET AND s.until IS NULL
               WHERE NOT EXISTS (SELECT 1 FROM own o WHERE o.mac = s.mac)
           ), known AS (
               SELECT mac, min(host_id) AS host_id FROM (SELECT * FROM own UNION ALL SELECT * FROM routed) AS a
               GROUP BY mac HAVING count(DISTINCT host_id) = 1
           )
           SELECT k.host_id AS "host_id!", s.host_id AS switch_id, w.folder_id, s.interface_id AS port_id,
                  extract(epoch FROM min(g.since))::BIGINT AS since, extract(epoch FROM max(r.at))::BIGINT AS "read!"
           FROM known k
           JOIN mac_stays s ON s.mac = k.mac AND s.until IS NULL AND s.host_id <> k.host_id
           JOIN interfaces i ON i.id = s.interface_id AND i.kind <> 'virtual'
           JOIN hosts w ON w.id = s.host_id
           JOIN table_reads r ON r.host_id = s.host_id AND r.kind = 'mac' AND r.vlan = s.vlan
           LEFT JOIN host_sightings g ON g.host_id = k.host_id AND g.port_id = s.interface_id
           GROUP BY k.host_id, s.host_id, w.folder_id, s.interface_id
           ORDER BY 1, 4"#
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// A station in the MAC table of a switch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Station {
    /// The switch.
    pub switch_id: i64,
    /// The port.
    pub port_id: i64,
    /// Its MAC address.
    pub mac: String,
    /// Since when (Unix seconds). One that was on another port of the switch
    /// meanwhile is here only since then.
    pub since: i64,
    /// When the switch said so last (Unix seconds).
    pub read: i64,
}

/// All that these switches have in their MAC tables now.
pub async fn stations(
    conn: &mut PgConnection,
    switches: &[i64],
    at: i64,
) -> Result<Vec<Station>, StoreError> {
    Ok(sqlx::query_as!(
        Station,
        r#"SELECT s.host_id AS switch_id, s.interface_id AS port_id, s.mac::TEXT AS "mac!",
                  extract(epoch FROM min(greatest(s.since, s.left_other)))::BIGINT AS "since!", extract(epoch FROM max(r.at))::BIGINT AS "read!"
           FROM (SELECT m.*, max(m.until) OVER (PARTITION BY m.host_id, m.vlan, m.mac) AS left_other
                 FROM mac_stays m WHERE m.host_id = ANY($1)
                   AND (m.until IS NULL OR m.until > to_timestamp($2::BIGINT) - INTERVAL '1 day')) s
           JOIN interfaces i ON i.id = s.interface_id AND i.kind <> 'virtual'
           JOIN table_reads r ON r.host_id = s.host_id AND r.kind = 'mac' AND r.vlan = s.vlan
           WHERE s.until IS NULL
           GROUP BY s.host_id, s.interface_id, s.mac"#,
        switches,
        at
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Takes back that hosts ran at a site when they were only seen on one of these
/// ports, which turned out to lead to another one. Each is where it was before.
/// Not what is older than a week: the port can have been another one's then.
pub async fn take_back(conn: &mut PgConnection, ports: &[i64], at: i64) -> Result<(), StoreError> {
    sqlx::query!(
        "DELETE FROM host_stays WHERE port_id = ANY($1)
             AND (until IS NULL OR until > to_timestamp($2::BIGINT) - INTERVAL '7 days')",
        ports,
        at
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!(
        "UPDATE host_stays s SET until = NULL
         WHERE s.id = (SELECT l.id FROM host_stays l WHERE l.host_id = s.host_id ORDER BY l.since DESC, l.id DESC LIMIT 1)
           AND s.until IS NOT NULL"
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Keeps which ports have which hosts, as `(host, port, since)`, and forgets
/// all others.
pub async fn keep_sightings(conn: &mut PgConnection, now: &[(i64, i64, i64)]) -> Result<(), StoreError> {
    let hosts: Vec<i64> = now.iter().map(|n| n.0).collect();
    let ports: Vec<i64> = now.iter().map(|n| n.1).collect();
    let since: Vec<i64> = now.iter().map(|n| n.2).collect();
    sqlx::query!(
        "DELETE FROM host_sightings g WHERE NOT EXISTS (
             SELECT 1 FROM unnest($1::BIGINT[], $2::BIGINT[]) AS n (host, port)
             WHERE n.host = g.host_id AND n.port = g.port_id)",
        &hosts,
        &ports
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!(
        "INSERT INTO host_sightings (host_id, port_id, since)
         SELECT n.host, n.port, to_timestamp(n.since) FROM unnest($1::BIGINT[], $2::BIGINT[], $3::BIGINT[]) AS n (host, port, since)
         ON CONFLICT DO NOTHING",
        &hosts,
        &ports,
        &since
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// The other sites that these ports lead to, as people say of a circuit on
/// them, as `(port, site)`. A bundle leads where its ports do.
pub async fn circuits_lead(conn: &mut PgConnection, ports: &[i64]) -> Result<Vec<(i64, i64)>, StoreError> {
    Ok(sqlx::query!(
        r#"SELECT i.id AS "port!", c.leads_to AS "site!" FROM circuits c JOIN interfaces p ON p.id = c.interface_id
           JOIN interfaces i ON i.id = p.id OR i.id = p.bundle_id OR i.bundle_id = p.id
           WHERE i.id = ANY($1) AND c.leads_to IS NOT NULL ORDER BY 1, 2"#,
        ports
    )
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .map(|r| (r.port, r.site))
    .collect())
}

/// The folders of switches whose MAC tables were read since then.
pub async fn read_in(conn: &mut PgConnection, since: i64) -> Result<Vec<i64>, StoreError> {
    Ok(sqlx::query_scalar!(
        "SELECT DISTINCT h.folder_id FROM table_reads r JOIN hosts h ON h.id = r.host_id
         WHERE r.kind = 'mac' AND r.at >= to_timestamp($1::BIGINT)",
        since
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// A time that a host ran at a site.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stay {
    /// Id.
    pub id: i64,
    /// The host.
    pub host_id: i64,
    /// The site.
    pub site_id: i64,
    /// The switch and port it was seen on last.
    pub switch_id: Option<i64>,
    /// See `switch_id`.
    pub port_id: Option<i64>,
    /// Since when (Unix seconds).
    pub since: i64,
    /// When it was seen there last.
    pub seen: i64,
    /// Until when; `None`: now.
    pub until: Option<i64>,
    /// Not its own site, where it was before.
    pub away: bool,
}

/// The sites that a host ran at, the latest first, or where all are now.
pub async fn stays(conn: &mut PgConnection, host: Option<i64>) -> Result<Vec<Stay>, StoreError> {
    Ok(sqlx::query_as!(
        Stay,
        r#"SELECT id, host_id, site_id, switch_id, port_id, extract(epoch FROM since)::BIGINT AS "since!",
                  extract(epoch FROM seen)::BIGINT AS "seen!", extract(epoch FROM until)::BIGINT AS until, away
           FROM host_stays WHERE CASE WHEN $1::BIGINT IS NULL THEN until IS NULL ELSE host_id = $1 END
           ORDER BY host_id, since DESC, id DESC LIMIT CASE WHEN $1::BIGINT IS NULL THEN NULL ELSE 100 END"#,
        host
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// The sites that each host was at before now, as `(host, site)`.
pub async fn been_at(conn: &mut PgConnection) -> Result<Vec<(i64, i64)>, StoreError> {
    Ok(
        sqlx::query!("SELECT DISTINCT host_id, site_id FROM host_stays WHERE until IS NOT NULL")
            .fetch_all(&mut *conn)
            .await?
            .into_iter()
            .map(|r| (r.host_id, r.site_id))
            .collect(),
    )
}

/// Where a host is now, and since when.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Arrival {
    /// The host.
    pub host_id: i64,
    /// The site.
    pub site_id: i64,
    /// The switch and its port.
    pub switch_id: i64,
    /// See `switch_id`.
    pub port_id: i64,
    /// Since when (Unix seconds).
    pub since: i64,
    /// When it was seen there last.
    pub seen: i64,
}

/// Ends the stay of a host and begins the next. `forget`: what was known
/// before was wrong.
pub async fn arrive(conn: &mut PgConnection, a: &Arrival, forget: bool) -> Result<(), StoreError> {
    if forget {
        sqlx::query!("DELETE FROM host_stays WHERE host_id = $1", a.host_id)
            .execute(&mut *conn)
            .await?;
    }
    sqlx::query!(
        "UPDATE host_stays SET until = greatest(since, to_timestamp($2::BIGINT)) WHERE host_id = $1 AND until IS NULL",
        a.host_id,
        a.since
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!(
        "INSERT INTO host_stays (host_id, site_id, switch_id, port_id, since, seen)
         VALUES ($1, $2, $3, $4, to_timestamp($5::BIGINT), to_timestamp($6::BIGINT))",
        a.host_id,
        a.site_id,
        a.switch_id,
        a.port_id,
        a.since,
        a.seen
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Hosts that are still where they were: the port that has them now, and when
/// it said so.
pub async fn still_there(conn: &mut PgConnection, now: &[Arrival]) -> Result<(), StoreError> {
    let col = |f: fn(&Arrival) -> i64| -> Vec<i64> { now.iter().map(f).collect() };
    sqlx::query!(
        "UPDATE host_stays s SET switch_id = n.switch, port_id = n.port, seen = to_timestamp(n.seen)
         FROM unnest($1::BIGINT[], $2::BIGINT[], $3::BIGINT[], $4::BIGINT[]) AS n (host, switch, port, seen)
         WHERE s.host_id = n.host AND s.until IS NULL
           AND (s.port_id IS DISTINCT FROM n.port OR s.seen <> to_timestamp(n.seen))",
        &col(|a| a.host_id),
        &col(|a| a.switch_id),
        &col(|a| a.port_id),
        &col(|a| a.seen)
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Notes which hosts are away now; all others are not.
pub async fn set_away(conn: &mut PgConnection, hosts: &[i64]) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE host_stays SET away = (until IS NULL AND host_id = ANY($1))
         WHERE until IS NULL AND away IS DISTINCT FROM (host_id = ANY($1))",
        hosts
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Why nobody can say where a host runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unclear {
    /// The host.
    pub host_id: i64,
    /// `unread`, `behind` or `both`.
    pub why: String,
    /// The site it is about.
    pub site_id: i64,
    /// The other one, for `both`.
    pub other_id: Option<i64>,
}

/// Keeps why it is not clear where some hosts run, and forgets all others.
pub async fn keep_unclear(conn: &mut PgConnection, now: &[Unclear]) -> Result<(), StoreError> {
    let hosts: Vec<i64> = now.iter().map(|n| n.host_id).collect();
    let why: Vec<String> = now.iter().map(|n| n.why.clone()).collect();
    let sites: Vec<i64> = now.iter().map(|n| n.site_id).collect();
    let others: Vec<Option<i64>> = now.iter().map(|n| n.other_id).collect();
    sqlx::query!("DELETE FROM host_unclear WHERE host_id <> ALL($1)", &hosts)
        .execute(&mut *conn)
        .await?;
    sqlx::query!(
        "INSERT INTO host_unclear (host_id, why, site_id, other_id)
         SELECT * FROM unnest($1::BIGINT[], $2::TEXT[], $3::BIGINT[], $4::BIGINT[])
         ON CONFLICT (host_id) DO UPDATE SET why = EXCLUDED.why, site_id = EXCLUDED.site_id, other_id = EXCLUDED.other_id
         WHERE (host_unclear.why, host_unclear.site_id, host_unclear.other_id)
               IS DISTINCT FROM (EXCLUDED.why, EXCLUDED.site_id, EXCLUDED.other_id)",
        &hosts,
        &why,
        &sites,
        &others as &[Option<i64>]
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Why nobody can say where this host runs, when that is so.
pub async fn unclear(conn: &mut PgConnection, host: i64) -> Result<Option<Unclear>, StoreError> {
    Ok(sqlx::query_as!(
        Unclear,
        "SELECT host_id, why, site_id, other_id FROM host_unclear WHERE host_id = $1",
        host
    )
    .fetch_optional(&mut *conn)
    .await?)
}

/// Forgets stays that ended more than two years ago, and those in folders
/// that are no sites any more.
pub async fn purge(conn: &mut PgConnection, now: i64) -> Result<(), StoreError> {
    sqlx::query!(
        "DELETE FROM host_stays WHERE until < to_timestamp($1::BIGINT) - INTERVAL '2 years'
             OR site_id IN (SELECT id FROM folders WHERE NOT is_site)",
        now
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}
