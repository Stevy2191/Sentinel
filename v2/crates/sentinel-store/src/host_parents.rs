//! Host parents (migration 0033): the hosts a host is reached through.
//! Developer notes: `v2/docs/dev/one-outage-one-alert.md`.

use sqlx::PgConnection;

use crate::StoreError;

/// A host next to another.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Relative {
    /// Id.
    pub id: i64,
    /// Name.
    pub name: String,
    /// Its folder.
    pub folder_id: i64,
    /// The state of its own check (`up`, `down`, `unreachable`, `pending`),
    /// if it has one.
    pub state: Option<String>,
    /// Who says that one is behind the other: `person`, `links` or
    /// `traceroute`.
    pub source: String,
}

/// Only one change at a time, so that two together cannot make a loop.
pub async fn lock(conn: &mut PgConnection) -> Result<(), StoreError> {
    sqlx::query!("SELECT pg_advisory_xact_lock(7333)")
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// A host's parents, by name.
pub async fn parents(conn: &mut PgConnection, host: i64) -> Result<Vec<Relative>, StoreError> {
    Ok(sqlx::query_as!(
        Relative,
        r#"SELECT h.id, h.name, h.folder_id, lower(cs.state) AS state, hp.source
           FROM host_parents hp JOIN hosts h ON h.id = hp.parent_id
           LEFT JOIN check_status cs ON cs.host_id = h.id AND cs.service = ''
           WHERE hp.host_id = $1 ORDER BY lower(h.name)"#,
        host
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// The hosts right behind a host, by name.
pub async fn children(conn: &mut PgConnection, host: i64) -> Result<Vec<Relative>, StoreError> {
    Ok(sqlx::query_as!(
        Relative,
        r#"SELECT h.id, h.name, h.folder_id, lower(cs.state) AS state, hp.source
           FROM host_parents hp JOIN hosts h ON h.id = hp.host_id
           LEFT JOIN check_status cs ON cs.host_id = h.id AND cs.service = ''
           WHERE hp.parent_id = $1 ORDER BY lower(h.name)"#,
        host
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Adds a parent.
pub async fn add(conn: &mut PgConnection, host: i64, parent: i64) -> Result<(), StoreError> {
    sqlx::query!(
        "INSERT INTO host_parents (host_id, parent_id) VALUES ($1, $2) ON CONFLICT DO NOTHING",
        host,
        parent
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Takes one away.
pub async fn remove(conn: &mut PgConnection, host: i64, parent: i64) -> Result<(), StoreError> {
    sqlx::query!(
        "DELETE FROM host_parents WHERE host_id = $1 AND parent_id = $2",
        host,
        parent
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Whether `parent` is the host itself or somewhere behind it, so that it
/// cannot be its parent.
pub async fn is_behind(conn: &mut PgConnection, parent: i64, host: i64) -> Result<bool, StoreError> {
    Ok(sqlx::query_scalar!(
        r#"WITH RECURSIVE down (id) AS (
               SELECT $2::bigint
               UNION
               SELECT hp.host_id FROM down JOIN host_parents hp ON hp.parent_id = down.id
           )
           SELECT EXISTS (SELECT 1 FROM down WHERE id = $1) AS "x!""#,
        parent,
        host
    )
    .fetch_one(&mut *conn)
    .await?)
}

/// A host and every host behind it, any number of steps away, with
/// their folders.
pub async fn below(conn: &mut PgConnection, host: i64) -> Result<Vec<(i64, i64)>, StoreError> {
    Ok(sqlx::query!(
        r#"WITH RECURSIVE down (id) AS (
               SELECT $1::bigint
               UNION
               SELECT hp.host_id FROM down JOIN host_parents hp ON hp.parent_id = down.id
           )
           SELECT h.id, h.folder_id FROM down JOIN hosts h ON h.id = down.id ORDER BY h.id"#,
        host
    )
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .map(|r| (r.id, r.folder_id))
    .collect())
}

/// A host and every host it is reached through, any number of steps away, with
/// their folders.
pub async fn above(conn: &mut PgConnection, host: i64) -> Result<Vec<(i64, i64)>, StoreError> {
    Ok(sqlx::query!(
        r#"WITH RECURSIVE up (id) AS (
               SELECT $1::bigint
               UNION
               SELECT hp.parent_id FROM up JOIN host_parents hp ON hp.host_id = up.id
           )
           SELECT h.id, h.folder_id FROM up JOIN hosts h ON h.id = up.id ORDER BY h.id"#,
        host
    )
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .map(|r| (r.id, r.folder_id))
    .collect())
}

/// A host that is behind another one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Behind {
    /// The host.
    pub host_id: i64,
    /// Its folder.
    pub folder_id: i64,
    /// The name of its parent.
    pub parent: String,
    /// The parent's folder.
    pub parent_folder: i64,
}

/// The hosts that have parents, but not this one; a row for each parent, by
/// host, then the parent's name.
pub async fn behind_others(conn: &mut PgConnection, host: i64) -> Result<Vec<Behind>, StoreError> {
    Ok(sqlx::query_as!(
        Behind,
        r#"SELECT h.id AS host_id, h.folder_id, p.name AS parent, p.folder_id AS parent_folder
           FROM host_parents hp JOIN hosts h ON h.id = hp.host_id JOIN hosts p ON p.id = hp.parent_id
           WHERE NOT EXISTS (SELECT 1 FROM host_parents o WHERE o.host_id = h.id AND o.parent_id = $1)
           ORDER BY h.id, lower(p.name)"#,
        host
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Whether every parent of the host that says something is down.
pub async fn cut_off(conn: &mut PgConnection, host: i64) -> Result<bool, StoreError> {
    Ok(sqlx::query_scalar!(r#"SELECT host_cut_off($1) AS "x!""#, host)
        .fetch_one(&mut *conn)
        .await?)
}

/// A problem caused by another.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Symptom {
    /// The problem.
    pub id: i64,
    /// Its host.
    pub host_id: i64,
    /// The host's name.
    pub host: String,
    /// Service; `""` for the host.
    pub service: String,
    /// Trigger; `""` for the check's own state.
    pub trigger: String,
    /// Severity.
    pub severity: String,
}

/// The open problems a problem causes, in these folders, worst first.
pub async fn symptoms(
    conn: &mut PgConnection,
    problem: i64,
    scope: Option<&[i64]>,
    limit: i64,
) -> Result<Vec<Symptom>, StoreError> {
    Ok(sqlx::query_as!(
        Symptom,
        r#"SELECT p.id, p.host_id, h.name AS host, p.service, p.trigger, p.shown_severity AS severity
           FROM problems p JOIN hosts h ON h.id = p.host_id
           WHERE p.root_id = $1 AND p.closed_at IS NULL AND ($2::bigint[] IS NULL OR h.folder_id = ANY($2))
           ORDER BY array_position(ARRAY['disaster', 'high', 'average', 'warning', 'information'], p.shown_severity),
                    lower(h.name), p.service, p.trigger LIMIT $3"#,
        problem,
        scope,
        limit
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// The name of the site of this host, when every link to it is down.
pub async fn site_cut_off(conn: &mut PgConnection, host: i64) -> Result<Option<String>, StoreError> {
    Ok(sqlx::query_scalar!(
        "SELECT f.name FROM redundancy_problems g JOIN folders f ON f.id = g.cuts_off
         WHERE g.state = 'all_down' AND g.problem_id IS NOT NULL AND host_within($1, f.id)
         ORDER BY g.problem_id LIMIT 1",
        host
    )
    .fetch_optional(&mut *conn)
    .await?)
}

/// The hosts that cannot be reached because of an open problem, of a host
/// or of the links to their site, in
/// these folders, by name.
pub async fn unreachable(
    conn: &mut PgConnection,
    problem: i64,
    scope: Option<&[i64]>,
    limit: i64,
) -> Result<Vec<(i64, String)>, StoreError> {
    Ok(sqlx::query!(
        r#"SELECT h.id, h.name FROM problems p
           CROSS JOIN LATERAL (
               SELECT id FROM hosts_cut_off_by(p.host_id) AS b(id) WHERE p.service = ''
               UNION
               SELECT cs.host_id FROM check_status cs
               WHERE cs.service = '' AND cs.state = 'UNREACHABLE' AND site_cut_off(cs.host_id) = p.id
           ) AS c(id) JOIN hosts h ON h.id = c.id
           WHERE p.id = $1 AND p.trigger = '' AND p.closed_at IS NULL
             AND ($2::bigint[] IS NULL OR h.folder_id = ANY($2))
           ORDER BY lower(h.name) LIMIT $3"#,
        problem,
        scope,
        limit
    )
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .map(|r| (r.id, r.name))
    .collect())
}

/// A checked host and one of the parents that count for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    /// The host.
    pub host_id: i64,
    /// Its name.
    pub host: String,
    /// Its folder.
    pub folder_id: i64,
    /// When it last answered, if it does (Unix seconds).
    pub up_at: Option<i64>,
    /// The parent.
    pub parent_id: i64,
    /// The parent is DOWN or UNREACHABLE.
    pub parent_down: bool,
}

/// Every link between hosts that says something, by the host's name.
pub async fn links(conn: &mut PgConnection) -> Result<Vec<Link>, StoreError> {
    Ok(sqlx::query_as!(
        Link,
        r#"SELECT h.id AS host_id, h.name AS host, h.folder_id,
                  CASE WHEN cs.state = 'UP' THEN extract(epoch FROM cs.last_check)::BIGINT END AS up_at,
                  s.parent_id AS "parent_id!", s.state IN ('DOWN', 'UNREACHABLE') AS "parent_down!"
           FROM host_parent_states s JOIN hosts h ON h.id = s.host_id
           JOIN check_status cs ON cs.host_id = h.id AND cs.service = ''
           WHERE h.state = 'enabled' AND h.check_mode <> 'none'
           ORDER BY lower(h.name), h.id"#
    )
    .fetch_all(&mut *conn)
    .await?)
}
