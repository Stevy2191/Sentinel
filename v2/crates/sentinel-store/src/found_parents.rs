//! Parents that Sentinel finds by itself, and where it is (migration 0092).
//! What it makes of them is in `sentinel_server::connections::parents`.
//! Developer notes: `v2/docs/dev/connections.md`.

use std::collections::BTreeSet;

use sqlx::PgConnection;

use crate::StoreError;

/// Where Sentinel is plugged in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    /// The host.
    pub host_id: i64,
    /// Its name.
    pub name: String,
    /// `person`, `address` or `mac_table`.
    pub found_by: String,
}

/// Where Sentinel is plugged in, if that is known.
pub async fn place(conn: &mut PgConnection) -> Result<Option<Place>, StoreError> {
    Ok(sqlx::query_as!(
        Place,
        "SELECT p.host_id, h.name, p.found_by FROM sentinel_place p JOIN hosts h ON h.id = p.host_id"
    )
    .fetch_optional(&mut *conn)
    .await?)
}

/// Sets it. `false` when there is no such host.
pub async fn set_place(conn: &mut PgConnection, host: i64, found_by: &str) -> Result<bool, StoreError> {
    let done = sqlx::query!(
        "INSERT INTO sentinel_place (host_id, found_by, at) SELECT id, $2, now() FROM hosts WHERE id = $1
         ON CONFLICT (one) DO UPDATE SET host_id = EXCLUDED.host_id, found_by = EXCLUDED.found_by, at = EXCLUDED.at",
        host,
        found_by
    )
    .execute(&mut *conn)
    .await?;
    Ok(done.rows_affected() > 0)
}

/// Forgets it, so that Sentinel looks for it again.
pub async fn forget_place(conn: &mut PgConnection) -> Result<(), StoreError> {
    sqlx::query!("DELETE FROM sentinel_place")
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// The first devices of sites (migration 0181).
pub async fn firsts(conn: &mut PgConnection) -> Result<BTreeSet<i64>, StoreError> {
    Ok(sqlx::query_scalar!("SELECT host_id FROM first_at_site")
        .fetch_all(&mut *conn)
        .await?
        .into_iter()
        .collect())
}

/// Says whether a host is the first at its site. `false` when it was that
/// already, or there is no such host.
pub async fn set_first(conn: &mut PgConnection, host: i64, first: bool) -> Result<bool, StoreError> {
    let done = if first {
        sqlx::query!(
            "INSERT INTO first_at_site (host_id, at) SELECT id, now() FROM hosts WHERE id = $1 ON CONFLICT DO NOTHING",
            host
        )
        .execute(&mut *conn)
        .await?
    } else {
        sqlx::query!("DELETE FROM first_at_site WHERE host_id = $1", host)
            .execute(&mut *conn)
            .await?
    };
    Ok(done.rows_affected() > 0)
}

/// An address that a host is read at, to see which of its own addresses
/// Sentinel uses for it.
pub async fn an_address(conn: &mut PgConnection) -> Result<Option<String>, StoreError> {
    Ok(sqlx::query_scalar!(
        r#"SELECT host(h.address) AS "a!" FROM hosts h JOIN snmp_devices d ON d.host_id = h.id
           WHERE h.address IS NOT NULL AND h.state = 'enabled' ORDER BY d.answered_at DESC NULLS LAST LIMIT 1"#
    )
    .fetch_optional(&mut *conn)
    .await?)
}

/// The one host with this address, if there is just one.
pub async fn at_address(conn: &mut PgConnection, address: &str) -> Result<Option<i64>, StoreError> {
    let ids = sqlx::query_scalar!(
        r#"SELECT DISTINCT h.id AS "id!" FROM hosts h CROSS JOIN LATERAL unnest(h.addresses || h.address) AS a (address)
           WHERE host(a.address) = $1
           UNION
           SELECT DISTINCT i.host_id FROM arp_stays s JOIN interfaces i ON i.mac = s.mac
           WHERE host(s.address) = $1 AND s.until IS NULL
           LIMIT 2"#,
        address
    )
    .fetch_all(&mut *conn)
    .await?;
    Ok(if let [id] = ids[..] { Some(id) } else { None })
}

/// The switch with the station that has this address on the port with the
/// fewest others.
pub async fn plugged_into(conn: &mut PgConnection, address: &str) -> Result<Option<i64>, StoreError> {
    let ports = sqlx::query!(
        r#"SELECT s.host_id, s.interface_id,
                  (SELECT count(DISTINCT o.mac) FROM mac_stays o WHERE o.interface_id = s.interface_id AND o.until IS NULL)
                    AS "stations!"
           FROM mac_stays s JOIN interfaces i ON i.id = s.interface_id AND i.kind <> 'virtual'
           WHERE s.until IS NULL AND s.mac IN (SELECT mac FROM arp_stays WHERE host(address) = $1 AND until IS NULL)
           GROUP BY s.host_id, s.interface_id ORDER BY 3, 1 LIMIT 2"#,
        address
    )
    .fetch_all(&mut *conn)
    .await?;
    Ok(match &ports[..] {
        [one] => Some(one.host_id),
        [one, next, ..] if one.stations < next.stations => Some(one.host_id),
        _ => None,
    })
}

/// The hosts that others can be behind: network devices, and whatever has a
/// MAC table.
pub async fn passing_on(conn: &mut PgConnection) -> Result<BTreeSet<i64>, StoreError> {
    Ok(sqlx::query_scalar!(
        r#"SELECT id AS "id!" FROM hosts WHERE kind = 'network'
           UNION SELECT host_id FROM table_reads WHERE kind = 'mac'
                 AND EXISTS (SELECT 1 FROM mac_stays s WHERE s.host_id = table_reads.host_id)"#
    )
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .collect())
}

/// A host and one of its parents: kept, proposed or declined.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Pair {
    /// The host.
    pub host_id: i64,
    /// What it is reached through.
    pub parent_id: i64,
    /// `person`, `links` or `traceroute`; empty for a declined one.
    pub source: String,
}

/// All parents there are.
pub async fn all(conn: &mut PgConnection) -> Result<Vec<Pair>, StoreError> {
    Ok(sqlx::query_as!(
        Pair,
        "SELECT host_id, parent_id, source FROM host_parents ORDER BY host_id, parent_id"
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Those that wait for a person.
pub async fn proposed(conn: &mut PgConnection) -> Result<Vec<Pair>, StoreError> {
    Ok(sqlx::query_as!(
        Pair,
        "SELECT host_id, parent_id, source FROM parent_proposals ORDER BY host_id, parent_id"
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Those a person said no to.
pub async fn declined(conn: &mut PgConnection) -> Result<Vec<Pair>, StoreError> {
    Ok(sqlx::query_as!(
        Pair,
        r#"SELECT host_id, parent_id, '' AS "source!" FROM parents_declined ORDER BY host_id, parent_id"#
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Adds a parent that was found. Nothing when it is there already or a host
/// is gone.
pub async fn add(conn: &mut PgConnection, p: &Pair) -> Result<(), StoreError> {
    sqlx::query!(
        "INSERT INTO host_parents (host_id, parent_id, source)
         SELECT h.id, p.id, $3 FROM hosts h, hosts p WHERE h.id = $1 AND p.id = $2 ON CONFLICT DO NOTHING",
        p.host_id,
        p.parent_id,
        p.source
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Lets one wait for a person.
pub async fn propose(conn: &mut PgConnection, p: &Pair, at: i64) -> Result<(), StoreError> {
    sqlx::query!(
        "INSERT INTO parent_proposals (host_id, parent_id, source, found_at)
         SELECT h.id, p.id, $3, to_timestamp($4::BIGINT) FROM hosts h, hosts p WHERE h.id = $1 AND p.id = $2
         ON CONFLICT (host_id, parent_id) DO UPDATE SET source = EXCLUDED.source",
        p.host_id,
        p.parent_id,
        p.source,
        at
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Takes one from the list. `false` when it is not there.
pub async fn unpropose(conn: &mut PgConnection, host: i64, parent: i64) -> Result<bool, StoreError> {
    let done = sqlx::query!(
        "DELETE FROM parent_proposals WHERE host_id = $1 AND parent_id = $2",
        host,
        parent
    )
    .execute(&mut *conn)
    .await?;
    Ok(done.rows_affected() > 0)
}

/// Notes that a person does not want this one.
pub async fn decline(conn: &mut PgConnection, host: i64, parent: i64) -> Result<(), StoreError> {
    sqlx::query!(
        "INSERT INTO parents_declined (host_id, parent_id) VALUES ($1, $2) ON CONFLICT DO NOTHING",
        host,
        parent
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Forgets that a person did not want this one.
pub async fn undecline(conn: &mut PgConnection, host: i64, parent: i64) -> Result<(), StoreError> {
    sqlx::query!(
        "DELETE FROM parents_declined WHERE host_id = $1 AND parent_id = $2",
        host,
        parent
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// A person decided about the parents of a host: they are the person's own
/// from now on, and nothing waits any more.
pub async fn by_person(conn: &mut PgConnection, host: i64) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE host_parents SET source = 'person' WHERE host_id = $1 AND source <> 'person'",
        host
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!(
        "DELETE FROM parents_declined d WHERE d.host_id = $1
         AND EXISTS (SELECT 1 FROM host_parents hp WHERE hp.host_id = d.host_id AND hp.parent_id = d.parent_id)",
        host
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!("DELETE FROM parent_proposals WHERE host_id = $1", host)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// A parent that waits for a person, with names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proposal {
    /// Id.
    pub id: i64,
    /// The host.
    pub host_id: i64,
    /// Its name.
    pub host: String,
    /// Its folder.
    pub host_folder: i64,
    /// What it may be reached through.
    pub parent_id: i64,
    /// Its name.
    pub parent: String,
    /// Its folder.
    pub parent_folder: i64,
    /// `links` or `traceroute`.
    pub source: String,
    /// How sure the link between the two is, when it comes from links.
    pub basis: Option<String>,
    /// Since when it waits (Unix seconds).
    pub found_at: i64,
}

/// What waits for a person, by the parent's name and then the host's.
pub async fn proposals(conn: &mut PgConnection) -> Result<Vec<Proposal>, StoreError> {
    Ok(sqlx::query_as!(
        Proposal,
        r#"SELECT pp.id, h.id AS host_id, h.name AS host, h.folder_id AS host_folder,
                  p.id AS parent_id, p.name AS parent, p.folder_id AS parent_folder, pp.source,
                  (SELECT l.basis FROM links l WHERE pp.source = 'links' AND NOT l.hidden
                     AND l.a_host_id = least(h.id, p.id) AND l.b_host_id = greatest(h.id, p.id)
                   ORDER BY array_position(ARRAY['both_ends', 'person', 'one_end', 'worked_out'], l.basis) LIMIT 1) AS basis,
                  extract(epoch FROM pp.found_at)::BIGINT AS "found_at!"
           FROM parent_proposals pp JOIN hosts h ON h.id = pp.host_id JOIN hosts p ON p.id = pp.parent_id
           ORDER BY lower(p.name), p.id, lower(h.name), h.id"#
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Hosts that are up and have no parent, no proposal and no link, whose way
/// was not traced for a day, with their addresses.
pub async fn to_trace(
    conn: &mut PgConnection,
    at: i64,
    limit: i64,
) -> Result<Vec<(i64, String)>, StoreError> {
    Ok(sqlx::query!(
        r#"SELECT h.id, host(h.address) AS "address!" FROM hosts h
           JOIN check_status cs ON cs.host_id = h.id AND cs.service = '' AND cs.state = 'UP'
           LEFT JOIN paths_traced t ON t.host_id = h.id
           WHERE h.state = 'enabled' AND h.address IS NOT NULL
             AND h.kind IN ('device', 'network', 'ups', 'printer')
             AND (t.at IS NULL OR t.at < to_timestamp($1::BIGINT) - INTERVAL '1 day')
             AND NOT EXISTS (SELECT 1 FROM sentinel_place s WHERE s.host_id = h.id)
             AND NOT EXISTS (SELECT 1 FROM host_parents hp WHERE hp.host_id = h.id)
             AND NOT EXISTS (SELECT 1 FROM parent_proposals pp WHERE pp.host_id = h.id)
             AND NOT EXISTS (SELECT 1 FROM links l WHERE NOT l.hidden AND h.id IN (l.a_host_id, l.b_host_id))
           ORDER BY t.at NULLS FIRST, h.id LIMIT $2"#,
        at,
        limit
    )
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .map(|r| (r.id, r.address))
    .collect())
}

/// Notes that the way to a host was traced.
pub async fn traced(conn: &mut PgConnection, host: i64, at: i64) -> Result<(), StoreError> {
    sqlx::query!(
        "INSERT INTO paths_traced (host_id, at) SELECT id, to_timestamp($2::BIGINT) FROM hosts WHERE id = $1
         ON CONFLICT (host_id) DO UPDATE SET at = EXCLUDED.at",
        host,
        at
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}
