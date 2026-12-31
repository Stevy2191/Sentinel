//! Servers that run at another site than their own: one problem for each pair
//! of sites (migration 0270). Developer notes:
//! `v2/docs/dev/where-a-host-runs.md`.

use sqlx::PgConnection;

use crate::StoreError;

/// A host that is away, or was until just now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Away {
    /// The host.
    pub host_id: i64,
    /// Its name.
    pub name: String,
    /// Its folder.
    pub folder_id: i64,
    /// Where it runs.
    pub site_id: i64,
    /// The switch and port it is seen on.
    pub switch_id: Option<i64>,
    /// See `switch_id`.
    pub port_id: Option<i64>,
    /// Since when (Unix seconds).
    pub since: i64,
}

/// Hosts that are away, are checked, and that people are told of. One that
/// went back and forth more than four times in the day before `at` stays until
/// it was in one place for an hour.
pub async fn away(conn: &mut PgConnection, at: i64) -> Result<Vec<Away>, StoreError> {
    Ok(sqlx::query_as!(
        Away,
        r#"SELECT h.id AS host_id, h.name, h.folder_id, s.site_id AS "site_id!", s.switch_id, s.port_id,
                  extract(epoch FROM s.since)::BIGINT AS "since!"
           FROM hosts h CROSS JOIN LATERAL (
               SELECT a.* FROM host_stays a WHERE a.host_id = h.id AND a.away
                 AND (a.until IS NULL
                      OR (EXISTS (SELECT 1 FROM host_stays n WHERE n.host_id = h.id AND n.until IS NULL AND NOT n.away
                                    AND n.since > to_timestamp($1::BIGINT) - INTERVAL '1 hour')
                          AND (SELECT count(*) FROM host_stays n WHERE n.host_id = h.id
                                 AND n.until > to_timestamp($1::BIGINT) - INTERVAL '1 day') > 4))
               ORDER BY a.since DESC LIMIT 1) s
           WHERE h.state = 'enabled' AND h.alerts
           ORDER BY s.since, lower(h.name), h.id"#,
        at
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// The check that carries the problem of a pair of sites.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    /// The site that they belong to.
    pub home_id: i64,
    /// The site that they run at.
    pub site_id: i64,
    /// The check, its host and name; `None` when that host was deleted.
    pub check: Option<(i64, i64, String)>,
    /// The host of the check is checked, and people are told of it.
    pub usable: bool,
}

/// Every pair of sites with a check.
pub async fn groups(conn: &mut PgConnection) -> Result<Vec<Group>, StoreError> {
    Ok(sqlx::query!(
        r#"SELECT g.home_id, g.site_id, s.id AS "id?", s.host_id AS "host_id?", s.name AS "name?",
                  coalesce(h.state = 'enabled' AND h.alerts, false) AS "usable!"
           FROM moved_groups g LEFT JOIN services s ON s.id = g.service_id LEFT JOIN hosts h ON h.id = s.host_id
           ORDER BY g.home_id, g.site_id"#
    )
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .map(|r| Group {
        home_id: r.home_id,
        site_id: r.site_id,
        check: r.id.zip(r.host_id).zip(r.name).map(|((id, h), n)| (id, h, n)),
        usable: r.usable,
    })
    .collect())
}

/// Gives a pair of sites its check.
pub async fn set_check(
    conn: &mut PgConnection,
    home: i64,
    site: i64,
    service: i64,
) -> Result<(), StoreError> {
    sqlx::query!(
        "INSERT INTO moved_groups (home_id, site_id, service_id) VALUES ($1, $2, $3)
         ON CONFLICT (home_id, site_id) DO UPDATE SET service_id = EXCLUDED.service_id",
        home,
        site,
        service
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Forgets a pair of sites.
pub async fn forget(conn: &mut PgConnection, home: i64, site: i64) -> Result<(), StoreError> {
    sqlx::query!(
        "DELETE FROM moved_groups WHERE home_id = $1 AND site_id = $2",
        home,
        site
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Checks whose sites are no more, as `(id, host, name)`.
pub async fn left_over(conn: &mut PgConnection) -> Result<Vec<(i64, i64, String)>, StoreError> {
    Ok(sqlx::query!(
        "SELECT s.id, s.host_id, s.name FROM services s
         WHERE s.kind = 'moved' AND NOT EXISTS (SELECT 1 FROM moved_groups g WHERE g.service_id = s.id)"
    )
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .map(|r| (r.id, r.host_id, r.name))
    .collect())
}

/// Notes what a problem is about. True when it is new.
pub async fn begin(conn: &mut PgConnection, problem: i64, home: i64, site: i64) -> Result<bool, StoreError> {
    let done = sqlx::query!(
        "INSERT INTO moved_problems (problem_id, home_id, site_id) VALUES ($1, $2, $3) ON CONFLICT DO NOTHING",
        problem,
        home,
        site
    )
    .execute(&mut *conn)
    .await?;
    Ok(done.rows_affected() == 1)
}

/// Adds a host to a problem, or brings it up to date. True when it was not in
/// it, or was back.
pub async fn join(conn: &mut PgConnection, problem: i64, a: &Away) -> Result<bool, StoreError> {
    let was = sqlx::query_scalar!(
        r#"SELECT until IS NULL AS "there!" FROM moved_hosts WHERE problem_id = $1 AND host_id = $2"#,
        problem,
        a.host_id
    )
    .fetch_optional(&mut *conn)
    .await?;
    sqlx::query!(
        "INSERT INTO moved_hosts (problem_id, host_id, switch_id, port_id, since)
         VALUES ($1, $2, $3, $4, to_timestamp($5::BIGINT))
         ON CONFLICT (problem_id, host_id) DO UPDATE
             SET switch_id = EXCLUDED.switch_id, port_id = EXCLUDED.port_id, since = EXCLUDED.since, until = NULL
         WHERE (moved_hosts.switch_id, moved_hosts.port_id, moved_hosts.since, moved_hosts.until)
               IS DISTINCT FROM (EXCLUDED.switch_id, EXCLUDED.port_id, EXCLUDED.since, NULL)",
        problem,
        a.host_id,
        a.switch_id,
        a.port_id,
        a.since
    )
    .execute(&mut *conn)
    .await?;
    Ok(was != Some(true))
}

/// Takes all hosts but these out of a problem. Returns who left, as
/// `(host, name, it is back at its site)`.
pub async fn leave(
    conn: &mut PgConnection,
    problem: i64,
    but: &[i64],
    at: i64,
) -> Result<Vec<(i64, String, bool)>, StoreError> {
    Ok(sqlx::query!(
        r#"UPDATE moved_hosts m
           SET until = greatest(m.since, coalesce(
                   (SELECT s.since FROM host_stays s WHERE s.host_id = m.host_id AND s.until IS NULL AND NOT s.away
                                                       AND s.since > m.since), to_timestamp($3::BIGINT)))
           FROM hosts h
           WHERE h.id = m.host_id AND m.problem_id = $1 AND m.until IS NULL AND m.host_id <> ALL($2)
           RETURNING h.id AS "id!", h.name AS "name!",
                     NOT EXISTS (SELECT 1 FROM hosts_away a WHERE a.host_id = h.id) AS "back!""#,
        problem,
        but,
        at
    )
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .map(|r| (r.id, r.name, r.back))
    .collect())
}

/// What a problem is about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct About {
    /// The site that they belong to; `None` when it was deleted.
    pub home_id: Option<i64>,
    /// The site that they run at.
    pub site_id: Option<i64>,
}

/// The sites of a problem, when it is one of servers that moved.
pub async fn about(conn: &mut PgConnection, problem: i64) -> Result<Option<About>, StoreError> {
    Ok(sqlx::query_as!(
        About,
        "SELECT home_id, site_id FROM moved_problems WHERE problem_id = $1",
        problem
    )
    .fetch_optional(&mut *conn)
    .await?)
}

/// A host of such a problem.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Member {
    /// The host.
    pub host_id: i64,
    /// Its name.
    pub name: String,
    /// Its folder.
    pub folder_id: i64,
    /// How it is now.
    pub state: Option<String>,
    /// The switch and port it is or was seen on.
    pub switch_id: Option<i64>,
    /// See `switch_id`.
    pub port_id: Option<i64>,
    /// Since when it runs there (Unix seconds).
    pub since: i64,
    /// When it was back.
    pub until: Option<i64>,
}

/// The hosts of a problem, those that are away first, then by name.
pub async fn members(conn: &mut PgConnection, problem: i64) -> Result<Vec<Member>, StoreError> {
    Ok(sqlx::query_as!(
        Member,
        r#"SELECT m.host_id, h.name, h.folder_id, cs.state AS "state?", m.switch_id, m.port_id,
                  extract(epoch FROM m.since)::BIGINT AS "since!", extract(epoch FROM m.until)::BIGINT AS until
           FROM moved_hosts m JOIN hosts h ON h.id = m.host_id
           LEFT JOIN check_status cs ON cs.host_id = h.id AND cs.service = ''
           WHERE m.problem_id = $1 ORDER BY m.until IS NOT NULL, lower(h.name), h.id"#,
        problem
    )
    .fetch_all(&mut *conn)
    .await?)
}
