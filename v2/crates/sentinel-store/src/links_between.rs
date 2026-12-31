//! Which devices are linked (migration 0091), and what that is worked out
//! from. The working out is in `sentinel_server::connections::links`.
//! Developer notes: `v2/docs/dev/connections.md`.

use sqlx::PgConnection;

use crate::StoreError;

/// How sure a link is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Basis {
    /// Both devices say so.
    BothEnds,
    /// One of them does.
    OneEnd,
    /// A person does.
    Person,
    /// Worked out from what devices say about others: it can be wrong.
    WorkedOut,
}

impl Basis {
    /// As it is stored.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::BothEnds => "both_ends",
            Self::OneEnd => "one_end",
            Self::Person => "person",
            Self::WorkedOut => "worked_out",
        }
    }

    fn parse(s: &str) -> Self {
        match s {
            "both_ends" => Self::BothEnds,
            "one_end" => Self::OneEnd,
            "person" => Self::Person,
            _ => Self::WorkedOut,
        }
    }
}

/// One end of a link.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct End {
    /// The host.
    pub host_id: i64,
    /// Its port, when that is known.
    pub port_id: Option<i64>,
    /// The bundle that port is in.
    pub bundle_id: Option<i64>,
}

/// A link: one cable. `a` is the host with the lower id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    /// Id; 0 for one that is not kept yet.
    pub id: i64,
    /// One end.
    pub a: End,
    /// The other.
    pub b: End,
    /// How sure it is.
    pub basis: Basis,
    /// Who says so: `lldp`, `cdp`, `person`, `mac_table`.
    pub sources: Vec<String>,
    /// A person drew it.
    pub by_person: bool,
    /// A person does not want to see it.
    pub hidden: bool,
    /// Since when it is known (Unix seconds).
    pub first_seen: i64,
    /// When it was seen last; `None` for a person's own.
    pub last_seen: Option<i64>,
    /// Since when nobody says so any more, though both ends can be asked.
    pub unseen_since: Option<i64>,
    /// That is a day ago.
    pub faded: bool,
}

impl Link {
    /// Nobody can be sure of it: it was worked out, or one device says so over
    /// CDP alone, which some switches in between pass on. A cable that a person
    /// draws takes its place.
    pub fn gives_way(&self) -> bool {
        self.basis == Basis::WorkedOut || (self.basis == Basis::OneEnd && self.sources == ["cdp"])
    }
}

/// All links, hidden ones too, by id.
pub async fn list(conn: &mut PgConnection) -> Result<Vec<Link>, StoreError> {
    Ok(sqlx::query!(
        r#"SELECT l.id, l.a_host_id, l.a_port_id, p.bundle_id AS "a_bundle?", l.b_host_id, l.b_port_id,
                  q.bundle_id AS "b_bundle?", l.basis, l.sources, l.by_person, l.hidden, l.faded,
                  extract(epoch FROM l.first_seen)::BIGINT AS "first_seen!",
                  extract(epoch FROM l.last_seen)::BIGINT AS last_seen,
                  extract(epoch FROM l.unseen_since)::BIGINT AS unseen_since
           FROM links l LEFT JOIN interfaces p ON p.id = l.a_port_id LEFT JOIN interfaces q ON q.id = l.b_port_id
           ORDER BY l.id"#
    )
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .map(|r| Link {
        id: r.id,
        a: End {
            host_id: r.a_host_id,
            port_id: r.a_port_id,
            bundle_id: r.a_bundle,
        },
        b: End {
            host_id: r.b_host_id,
            port_id: r.b_port_id,
            bundle_id: r.b_bundle,
        },
        basis: Basis::parse(&r.basis),
        sources: r.sources,
        by_person: r.by_person,
        hidden: r.hidden,
        first_seen: r.first_seen,
        last_seen: r.last_seen,
        unseen_since: r.unseen_since,
        faded: r.faded,
    })
    .collect())
}

/// A number that goes up when a link comes, goes or is another one, and not
/// when it was only seen again.
pub async fn changed(conn: &mut PgConnection) -> Result<i64, StoreError> {
    Ok(sqlx::query_scalar!("SELECT n FROM links_changed")
        .fetch_one(&mut *conn)
        .await?)
}

/// Only one working out at a time.
pub async fn lock(conn: &mut PgConnection) -> Result<(), StoreError> {
    sqlx::query!("SELECT pg_advisory_xact_lock(7334)")
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// Writes a link: a new one without an id, or what changed of one.
pub async fn save(conn: &mut PgConnection, l: &Link) -> Result<(), StoreError> {
    let basis = l.basis.as_str();
    if l.id == 0 {
        // Nothing when a host was deleted meanwhile.
        sqlx::query!(
            "INSERT INTO links (a_host_id, a_port_id, b_host_id, b_port_id, basis, sources, by_person, hidden,
                                first_seen, last_seen, unseen_since, faded)
             SELECT a.id, (SELECT id FROM interfaces WHERE id = $2), b.id, (SELECT id FROM interfaces WHERE id = $4),
                    $5, $6, $7, $8, to_timestamp($9::BIGINT), to_timestamp($10::BIGINT), to_timestamp($11::BIGINT), $12
             FROM hosts a, hosts b WHERE a.id = $1 AND b.id = $3",
            l.a.host_id,
            l.a.port_id,
            l.b.host_id,
            l.b.port_id,
            basis,
            &l.sources,
            l.by_person,
            l.hidden,
            l.first_seen,
            l.last_seen,
            l.unseen_since,
            l.faded
        )
        .execute(&mut *conn)
        .await?;
        return Ok(());
    }
    sqlx::query!(
        "UPDATE links SET a_port_id = (SELECT id FROM interfaces WHERE id = $2),
                b_port_id = (SELECT id FROM interfaces WHERE id = $3), basis = $4, sources = $5,
                last_seen = to_timestamp($6::BIGINT), unseen_since = to_timestamp($7::BIGINT), faded = $8
         WHERE id = $1",
        l.id,
        l.a.port_id,
        l.b.port_id,
        basis,
        &l.sources,
        l.last_seen,
        l.unseen_since,
        l.faded
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Takes links away.
pub async fn remove(conn: &mut PgConnection, ids: &[i64]) -> Result<(), StoreError> {
    sqlx::query!("DELETE FROM links WHERE id = ANY($1)", ids)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// What one device says it hears on a port, and which of our hosts that is.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Said {
    /// The device that says so.
    pub host_id: i64,
    /// On which port of its own.
    pub port_id: Option<i64>,
    /// `lldp` or `cdp`.
    pub protocol: String,
    /// What the other says it is (`neighbors.kind`).
    pub kind: String,
    /// Which of our hosts it is.
    pub peer_id: Option<i64>,
    /// And which port of it.
    pub peer_port_id: Option<i64>,
    /// Since when (Unix seconds).
    pub first_seen: i64,
    /// When last (Unix seconds).
    pub last_seen: i64,
}

/// What each device heard when it was last read. What a device said that
/// cannot be read right now still counts; what one said a week ago that is up
/// and is not read any more does not.
pub async fn said(conn: &mut PgConnection, at: i64) -> Result<Vec<Said>, StoreError> {
    Ok(sqlx::query_as!(
        Said,
        r#"SELECT n.host_id, n.interface_id AS port_id, n.protocol, n.kind, n.peer_id, n.peer_port_id,
                  extract(epoch FROM n.first_seen)::BIGINT AS "first_seen!",
                  extract(epoch FROM n.last_seen)::BIGINT AS "last_seen!"
           FROM neighbors n
           JOIN hosts h ON h.id = n.host_id
           LEFT JOIN table_reads r ON r.host_id = n.host_id AND r.kind = 'neighbors' AND r.vlan = 0
           LEFT JOIN check_status cs ON cs.host_id = h.id AND cs.service = ''
           WHERE n.gone_at IS NULL
             AND n.last_seen >= coalesce(r.at, to_timestamp($1::BIGINT) - INTERVAL '2 hours')
             AND (greatest(r.at, n.last_seen) > to_timestamp($1::BIGINT) - INTERVAL '7 days' OR h.state <> 'enabled'
                  OR cs.state IN ('DOWN', 'UNREACHABLE'))
           ORDER BY n.id"#,
        at
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// The hosts that cannot be asked right now: down, cut off, paused, or silent
/// over SNMP for two hours to a week though they are up.
pub async fn unreadable(conn: &mut PgConnection, at: i64) -> Result<Vec<i64>, StoreError> {
    Ok(sqlx::query_scalar!(
        "SELECT h.id FROM hosts h
         LEFT JOIN check_status cs ON cs.host_id = h.id AND cs.service = ''
         LEFT JOIN table_reads r ON r.host_id = h.id AND r.kind = 'neighbors' AND r.vlan = 0
         WHERE cs.state IN ('DOWN', 'UNREACHABLE') OR h.state <> 'enabled'
            OR (r.at < to_timestamp($1::BIGINT) - INTERVAL '2 hours'
                AND r.at > to_timestamp($1::BIGINT) - INTERVAL '7 days')",
        at
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// The bundle of each port that is in one.
pub async fn bundles(conn: &mut PgConnection) -> Result<Vec<(i64, i64)>, StoreError> {
    Ok(
        sqlx::query!(r#"SELECT id, bundle_id AS "bundle_id!" FROM interfaces WHERE bundle_id IS NOT NULL"#)
            .fetch_all(&mut *conn)
            .await?
            .into_iter()
            .map(|r| (r.id, r.bundle_id))
            .collect(),
    )
}

/// A port on which a switch has one of our hosts in its MAC table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spotted {
    /// The host whose address it is.
    pub host_id: i64,
    /// The switch.
    pub on_host_id: i64,
    /// Its port.
    pub on_port_id: i64,
    /// How many stations were on that port in the last day.
    pub stations: i64,
    /// When it was seen there last (Unix seconds).
    pub last_seen: i64,
}

/// Where switches have our hosts: only ports with a connector, from the last
/// time each host was seen anywhere, at most a day ago. A host is known by the
/// MAC addresses of its ports, or by the one that routers have for its
/// address; two hosts with one address are both there. A MAC address that two
/// hosts have on their ports, or for two addresses, says nothing.
pub async fn spotted(conn: &mut PgConnection, at: i64) -> Result<Vec<Spotted>, StoreError> {
    Ok(sqlx::query_as!(
        Spotted,
        r#"WITH ports AS (
               SELECT DISTINCT i.mac, i.host_id FROM interfaces i WHERE i.mac IS NOT NULL AND i.if_index IS NOT NULL
           ), routers AS (
               SELECT DISTINCT s.mac, h.id AS host_id, host(s.address) AS address FROM arp_stays s
               JOIN hosts h ON h.address IS NOT NULL AND host(h.address) = host(s.address)
               WHERE coalesce(s.until, to_timestamp($1::BIGINT)) > to_timestamp($1::BIGINT) - INTERVAL '1 day'
                 AND NOT EXISTS (SELECT 1 FROM ports p WHERE p.mac = s.mac)
           ), owners AS (
               SELECT mac, min(host_id) AS host_id FROM ports GROUP BY mac HAVING count(*) = 1
               UNION ALL
               SELECT mac, host_id FROM routers
               WHERE mac IN (SELECT mac FROM routers GROUP BY mac HAVING count(DISTINCT address) = 1)
           ), places AS (
               SELECT o.host_id, s.host_id AS on_host_id, s.interface_id, coalesce(s.until, r.at, s.since) AS seen
               FROM owners o JOIN mac_stays s ON s.mac = o.mac AND s.host_id <> o.host_id
               JOIN interfaces i ON i.id = s.interface_id AND i.kind <> 'virtual'
               LEFT JOIN table_reads r ON r.host_id = s.host_id AND r.kind = 'mac' AND r.vlan = s.vlan
           ), latest AS (
               SELECT p.*, max(p.seen) OVER (PARTITION BY p.host_id) AS newest FROM places p
           ), recent AS (
               SELECT * FROM latest
               WHERE seen >= newest - INTERVAL '15 minutes' AND newest > to_timestamp($1::BIGINT) - INTERVAL '1 day'
           ), counted AS (
               SELECT s.interface_id, count(DISTINCT s.mac) AS n FROM mac_stays s
               WHERE s.interface_id IN (SELECT interface_id FROM recent)
                 AND coalesce(s.until, to_timestamp($1::BIGINT)) > to_timestamp($1::BIGINT) - INTERVAL '1 day'
               GROUP BY s.interface_id
           )
           SELECT l.host_id AS "host_id!", l.on_host_id, l.interface_id AS on_port_id, min(c.n) AS "stations!",
                  extract(epoch FROM max(l.seen))::BIGINT AS "last_seen!"
           FROM recent l JOIN counted c USING (interface_id)
           GROUP BY l.host_id, l.on_host_id, l.interface_id ORDER BY 1, 2, 3"#,
        at
    )
    .fetch_all(&mut *conn)
    .await?)
}
