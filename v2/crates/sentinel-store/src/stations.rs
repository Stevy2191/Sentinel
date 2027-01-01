//! Which station is on which port, and which address it has, as switches and
//! routers tell it (migration 0090). Only what changed is written: a table that
//! says the same as before costs one row in `table_reads`.
//! Developer notes: `v2/docs/dev/connections.md`.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use sqlx::PgConnection;

use crate::StoreError;

/// Someone who comes back to the same port within this time never left: a
/// switch forgets who is quiet for five minutes.
const NEVER_LEFT: i64 = 86_400;

/// A station on a port, as a switch has it in its MAC table.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct OnPort {
    /// The VLAN; 0 when the switch does not say.
    pub vlan: i32,
    /// The station, `02:00:00:00:00:01`.
    pub mac: String,
    /// The port.
    pub interface_id: i64,
}

/// Which VLANs of a MAC table were read to their end. What is missing in
/// another one is not gone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Whole {
    /// All there are.
    All,
    /// Only these.
    Vlans(BTreeSet<i32>),
}

impl Whole {
    fn has(&self, vlan: i32) -> bool {
        match self {
            Self::All => true,
            Self::Vlans(v) => v.contains(&vlan),
        }
    }
}

/// Keeps the MAC table of a switch as it is now.
pub async fn sync_macs(
    conn: &mut PgConnection,
    host: i64,
    now: &[OnPort],
    whole: &Whole,
    at: i64,
) -> Result<(), StoreError> {
    let now: BTreeMap<(i32, &str), i64> = now
        .iter()
        .rev()
        .map(|s| ((s.vlan, s.mac.as_str()), s.interface_id))
        .collect();
    let there = sqlx::query!(
        r#"SELECT id, vlan, mac::TEXT AS "mac!", interface_id FROM mac_stays WHERE host_id = $1 AND until IS NULL"#,
        host
    )
    .fetch_all(&mut *conn)
    .await?;
    let mut left = Vec::new();
    let mut stayed = BTreeSet::new();
    for r in &there {
        match now.get(&(r.vlan, r.mac.as_str())) {
            Some(port) if *port == r.interface_id => {
                stayed.insert((r.vlan, r.mac.as_str()));
            }
            // On another port, whether or not the rest was read.
            Some(_) => left.push(r.id),
            None if whole.has(r.vlan) => left.push(r.id),
            None => {}
        }
    }
    if !left.is_empty() {
        sqlx::query!(
            "UPDATE mac_stays s SET until = greatest(s.since,
                 (SELECT r.at FROM table_reads r WHERE r.host_id = s.host_id AND r.kind = 'mac' AND r.vlan = s.vlan))
             WHERE s.id = ANY($1)",
            &left
        )
        .execute(&mut *conn)
        .await?;
    }
    let (mut vlans, mut macs, mut ports) = (Vec::new(), Vec::new(), Vec::new());
    for ((vlan, mac), port) in now.iter().filter(|(k, _)| !stayed.contains(*k)) {
        vlans.push(*vlan);
        macs.push((*mac).to_owned());
        ports.push(*port);
    }
    if !macs.is_empty() {
        sqlx::query!(
            "WITH new AS (
                 SELECT * FROM unnest($2::INTEGER[], $3::TEXT[]::MACADDR[], $4::BIGINT[]) AS n (vlan, mac, port)
             ), last AS (
                 SELECT DISTINCT ON (s.vlan, s.mac) s.id, s.vlan, s.mac, s.interface_id, s.until
                 FROM mac_stays s WHERE s.host_id = $1 AND s.mac = ANY($3::TEXT[]::MACADDR[]) AND s.until IS NOT NULL
                 ORDER BY s.vlan, s.mac, s.until DESC, s.id DESC
             ), back AS (
                 UPDATE mac_stays s SET until = NULL FROM last l JOIN new n
                     ON n.vlan = l.vlan AND n.mac = l.mac AND n.port = l.interface_id
                 WHERE s.id = l.id AND l.until > to_timestamp($5::BIGINT - $6::BIGINT)
                 RETURNING s.vlan, s.mac
             )
             INSERT INTO mac_stays (host_id, interface_id, vlan, mac, since)
             SELECT $1, n.port, n.vlan, n.mac, to_timestamp($5::BIGINT) FROM new n
             WHERE NOT EXISTS (SELECT 1 FROM back b WHERE b.vlan = n.vlan AND b.mac = n.mac)",
            host,
            &vlans,
            &macs,
            &ports,
            at,
            NEVER_LEFT
        )
        .execute(&mut *conn)
        .await?;
    }
    let mut read: BTreeSet<i32> = match whole {
        // Also those that are empty now.
        Whole::All => there.iter().map(|r| r.vlan).collect(),
        Whole::Vlans(v) => v.clone(),
    };
    if *whole == Whole::All {
        read.extend(now.keys().map(|(vlan, _)| *vlan));
        read.insert(0);
    }
    mark_read(conn, host, "mac", &read.into_iter().collect::<Vec<_>>(), at).await
}

/// Notes when something was read of a device to its end.
pub(crate) async fn mark_read(
    conn: &mut PgConnection,
    host: i64,
    kind: &str,
    vlans: &[i32],
    at: i64,
) -> Result<(), StoreError> {
    sqlx::query!(
        "INSERT INTO table_reads (host_id, kind, vlan, at)
         SELECT $1, $2, v, to_timestamp($4::BIGINT) FROM unnest($3::INTEGER[]) AS v
         ON CONFLICT (host_id, kind, vlan) DO UPDATE SET at = EXCLUDED.at",
        host,
        kind,
        vlans,
        at
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// The address of a station, as a router has it in its ARP table.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct HasAddress {
    /// The port or VLAN interface it is on, when we know it.
    pub interface_id: Option<i64>,
    /// The address, without a prefix.
    pub address: String,
    /// The station.
    pub mac: String,
}

/// Keeps the ARP table of a router as it is now. `whole`: it was read to
/// its end.
pub async fn sync_arp(
    conn: &mut PgConnection,
    host: i64,
    now: &[HasAddress],
    whole: bool,
    at: i64,
) -> Result<(), StoreError> {
    let now: HashMap<(Option<i64>, &str), &str> = now
        .iter()
        .map(|a| ((a.interface_id, a.address.as_str()), a.mac.as_str()))
        .collect();
    let there = sqlx::query!(
        r#"SELECT id, interface_id, host(address) AS "address!", mac::TEXT AS "mac!"
           FROM arp_stays WHERE host_id = $1 AND until IS NULL"#,
        host
    )
    .fetch_all(&mut *conn)
    .await?;
    let mut left = Vec::new();
    let mut stayed = BTreeSet::new();
    for r in &there {
        let key = (r.interface_id, r.address.as_str());
        match now.get(&key) {
            Some(mac) if *mac == r.mac => {
                stayed.insert(key);
            }
            Some(_) => left.push(r.id),
            None if whole => left.push(r.id),
            None => {}
        }
    }
    if !left.is_empty() {
        sqlx::query!(
            "UPDATE arp_stays s SET until = greatest(s.since,
                 (SELECT r.at FROM table_reads r WHERE r.host_id = s.host_id AND r.kind = 'arp' AND r.vlan = 0))
             WHERE s.id = ANY($1)",
            &left
        )
        .execute(&mut *conn)
        .await?;
    }
    let (mut ports, mut addresses, mut macs) = (Vec::new(), Vec::new(), Vec::new());
    for ((port, address), mac) in now.iter().filter(|(k, _)| !stayed.contains(*k)) {
        ports.push(*port);
        addresses.push((*address).to_owned());
        macs.push((*mac).to_owned());
    }
    if !macs.is_empty() {
        sqlx::query!(
            "WITH new AS (
                 SELECT * FROM unnest($2::BIGINT[], $3::TEXT[]::INET[], $4::TEXT[]::MACADDR[]) AS n (port, address, mac)
             ), last AS (
                 SELECT DISTINCT ON (s.interface_id, s.address) s.id, s.interface_id, s.address, s.mac, s.until
                 FROM arp_stays s WHERE s.host_id = $1 AND s.address = ANY($3::TEXT[]::INET[]) AND s.until IS NOT NULL
                 ORDER BY s.interface_id, s.address, s.until DESC, s.id DESC
             ), back AS (
                 UPDATE arp_stays s SET until = NULL FROM last l JOIN new n
                     ON n.port IS NOT DISTINCT FROM l.interface_id AND n.address = l.address AND n.mac = l.mac
                 WHERE s.id = l.id AND l.until > to_timestamp($5::BIGINT - $6::BIGINT)
                 RETURNING s.interface_id, s.address
             )
             INSERT INTO arp_stays (host_id, interface_id, address, mac, since)
             SELECT $1, n.port, n.address, n.mac, to_timestamp($5::BIGINT) FROM new n
             WHERE NOT EXISTS (SELECT 1 FROM back b
                               WHERE b.interface_id IS NOT DISTINCT FROM n.port AND b.address = n.address)",
            host,
            &ports as &[Option<i64>],
            &addresses,
            &macs,
            at,
            NEVER_LEFT
        )
        .execute(&mut *conn)
        .await?;
    }
    if whole {
        mark_read(conn, host, "arp", &[0], at).await?;
    }
    Ok(())
}

/// What a switch has behind one of its ports now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Behind {
    /// The port.
    pub port_id: i64,
    /// How many stations.
    pub stations: i64,
    /// Our hosts among them, by the addresses of their ports. An address that
    /// two hosts have tells nothing.
    pub hosts: Vec<i64>,
}

/// What a switch has behind its ports, by its MAC table.
pub async fn behind(conn: &mut PgConnection, host: i64) -> Result<Vec<Behind>, StoreError> {
    Ok(sqlx::query_as!(
        Behind,
        r#"WITH now AS (
               SELECT DISTINCT interface_id, mac FROM mac_stays WHERE host_id = $1 AND until IS NULL
           ), owners AS (
               SELECT mac, min(host_id) AS host_id FROM interfaces
               WHERE mac IN (SELECT mac FROM now) AND if_index IS NOT NULL
               GROUP BY mac HAVING count(DISTINCT host_id) = 1
           )
           SELECT n.interface_id AS port_id, count(*) AS "stations!",
                  coalesce(array_agg(DISTINCT o.host_id) FILTER (WHERE o.host_id <> $1), '{}') AS "hosts!"
           FROM now n LEFT JOIN owners o ON o.mac = n.mac
           GROUP BY n.interface_id ORDER BY 1"#,
        host
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Removes what nobody has seen for 30 days.
pub async fn purge(conn: &mut PgConnection) -> Result<u64, StoreError> {
    let mut gone = 0;
    // Addresses that nobody has any more are not asked for again.
    gone += sqlx::query!("DELETE FROM station_names WHERE asked_at < now() - INTERVAL '30 days'")
        .execute(&mut *conn)
        .await?
        .rows_affected();
    gone += sqlx::query!("DELETE FROM mac_stays WHERE until < now() - INTERVAL '30 days'")
        .execute(&mut *conn)
        .await?
        .rows_affected();
    gone += sqlx::query!("DELETE FROM arp_stays WHERE until < now() - INTERVAL '30 days'")
        .execute(&mut *conn)
        .await?
        .rows_affected();
    // Those of a device, or a VLAN, that was not read since then.
    gone += sqlx::query!(
        "DELETE FROM mac_stays s USING table_reads r
         WHERE s.until IS NULL AND r.host_id = s.host_id AND r.kind = 'mac' AND r.vlan = s.vlan
           AND r.at < now() - INTERVAL '30 days' AND s.since < now() - INTERVAL '30 days'"
    )
    .execute(&mut *conn)
    .await?
    .rows_affected();
    gone += sqlx::query!(
        "DELETE FROM arp_stays s USING table_reads r
         WHERE s.until IS NULL AND r.host_id = s.host_id AND r.kind = 'arp' AND r.vlan = 0
           AND r.at < now() - INTERVAL '30 days' AND s.since < now() - INTERVAL '30 days'"
    )
    .execute(&mut *conn)
    .await?
    .rows_affected();
    Ok(gone)
}
