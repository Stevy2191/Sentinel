//! Scheduled downtime (migration 0032): what was planned, and what it comes
//! down to host by host. Developer notes: `v2/docs/dev/downtime.md`.

use sqlx::PgConnection;

use crate::StoreError;
use crate::audit::Actor;

/// A planned downtime. Times are seconds since the epoch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Downtime {
    /// Id.
    pub id: i64,
    /// Begins.
    pub starts_at: i64,
    /// Planned end.
    pub ends_at: i64,
    /// Why.
    pub reason: String,
    /// Who planned it.
    pub author: String,
    /// When.
    pub created_at: i64,
    /// Ended early (before `starts_at`: canceled).
    pub ended_at: Option<i64>,
    /// By.
    pub ended_by: Option<String>,
    /// The recurring downtime it was made from.
    pub series_id: Option<i64>,
    /// The day of that one, `YYYY-MM-DD`; none once the series changed.
    pub series_day: Option<String>,
}

/// What a downtime is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    /// `host`, `service`, `folder`, `tag` or `host_group`.
    pub kind: String,
    /// Its id (a tag's choice).
    pub ref_id: i64,
    /// The tag's group.
    pub tag_group_id: Option<i64>,
    /// Its name when the downtime was planned.
    pub name: String,
}

/// A host or service that a downtime holds for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cover {
    /// Id.
    pub id: i64,
    /// The downtime.
    pub downtime_id: i64,
    /// The host.
    pub host_id: i64,
    /// `""`: the host with all its services.
    pub service: String,
    /// From.
    pub starts_at: i64,
    /// Until.
    pub ends_at: i64,
}

/// Which downtimes.
#[derive(Debug, Clone, Default)]
pub struct Filter<'a> {
    /// Only those for a host in these folders (the user's scope).
    pub scope: Option<&'a [i64]>,
    /// Only `active`, `upcoming` and/or `ended` ones.
    pub states: Option<&'a [String]>,
    /// Only those for this host.
    pub host_id: Option<i64>,
    /// Text to find in the reason, author and targets.
    pub search: Option<&'a str>,
    /// Only this one.
    pub id: Option<i64>,
    /// Leave out what recurring downtimes are yet to do.
    pub single: bool,
    /// Only those that go on at some time between these.
    pub between: Option<(i64, i64)>,
    /// The column to sort by, one of `SORTS`; without it what goes on comes first.
    pub sort: Option<&'a str>,
    /// From the end.
    pub desc: bool,
}

/// What downtimes can be sorted by.
pub const SORTS: &[&str] = &["reason", "for", "when", "by"];

/// Only one refresh or change at a time.
pub async fn lock(conn: &mut PgConnection) -> Result<(), StoreError> {
    sqlx::query!("SELECT pg_advisory_xact_lock(7332)")
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// Plans one.
pub async fn insert(
    conn: &mut PgConnection,
    starts_at: i64,
    ends_at: i64,
    reason: &str,
    author: &Actor,
) -> Result<i64, StoreError> {
    Ok(sqlx::query_scalar!(
        "INSERT INTO downtimes (starts_at, ends_at, reason, author_id, author)
         VALUES (to_timestamp($1::BIGINT), to_timestamp($2::BIGINT), $3, $4, $5) RETURNING id",
        starts_at,
        ends_at,
        reason,
        author.id,
        author.name
    )
    .fetch_one(&mut *conn)
    .await?)
}

/// Changes its times and reason.
pub async fn update(
    conn: &mut PgConnection,
    id: i64,
    starts_at: i64,
    ends_at: i64,
    reason: &str,
) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE downtimes SET starts_at = to_timestamp($2::BIGINT), ends_at = to_timestamp($3::BIGINT),
                reason = $4 WHERE id = $1",
        id,
        starts_at,
        ends_at,
        reason
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Ends it early.
pub async fn end(conn: &mut PgConnection, id: i64, at: i64, by: &str) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE downtimes SET ended_at = to_timestamp($2::BIGINT), ended_by = $3 WHERE id = $1",
        id,
        at,
        by
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// One downtime, locked for update.
pub async fn get(conn: &mut PgConnection, id: i64) -> Result<Option<Downtime>, StoreError> {
    Ok(sqlx::query_as!(
        Downtime,
        r#"SELECT id, extract(epoch FROM starts_at)::BIGINT AS "starts_at!",
                  extract(epoch FROM ends_at)::BIGINT AS "ends_at!", reason, author,
                  extract(epoch FROM created_at)::BIGINT AS "created_at!",
                  extract(epoch FROM ended_at)::BIGINT AS ended_at, ended_by,
                  series_id, series_day::text AS series_day
           FROM downtimes WHERE id = $1 FOR UPDATE"#,
        id
    )
    .fetch_optional(&mut *conn)
    .await?)
}

/// Those that go on or are to come.
pub async fn live(conn: &mut PgConnection, now: i64) -> Result<Vec<Downtime>, StoreError> {
    Ok(sqlx::query_as!(
        Downtime,
        r#"SELECT id, extract(epoch FROM starts_at)::BIGINT AS "starts_at!",
                  extract(epoch FROM ends_at)::BIGINT AS "ends_at!", reason, author,
                  extract(epoch FROM created_at)::BIGINT AS "created_at!",
                  extract(epoch FROM ended_at)::BIGINT AS ended_at, ended_by,
                  series_id, series_day::text AS series_day
           FROM downtimes WHERE ended_at IS NULL AND ends_at > to_timestamp($1::BIGINT) ORDER BY id"#,
        now
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// One page of downtimes, and how many match: what goes on first, then what
/// comes next, then what ended last.
pub async fn page(
    conn: &mut PgConnection,
    f: &Filter<'_>,
    now: i64,
    limit: i64,
    offset: i64,
) -> Result<(Vec<Downtime>, i64), StoreError> {
    let search = crate::status::like(f.search);
    let (from, until) = f.between.unzip();
    let rows = sqlx::query!(
        r#"WITH d AS (
               SELECT d.*, coalesce(ended_at, ends_at) AS until,
                      CASE WHEN ended_at IS NOT NULL OR ends_at <= to_timestamp($6::BIGINT) THEN 'ended'
                           WHEN starts_at <= to_timestamp($6::BIGINT) THEN 'active'
                           ELSE 'upcoming' END AS state
               FROM downtimes d
           )
           SELECT id, extract(epoch FROM starts_at)::BIGINT AS "starts_at!",
                  extract(epoch FROM ends_at)::BIGINT AS "ends_at!", reason, author,
                  extract(epoch FROM created_at)::BIGINT AS "created_at!",
                  extract(epoch FROM ended_at)::BIGINT AS ended_at, ended_by,
                  series_id, series_day::text AS series_day, count(*) OVER () AS "total!"
           FROM d
           CROSS JOIN LATERAL (SELECT CASE $12::text
                   WHEN 'reason' THEN lower(reason) WHEN 'by' THEN lower(author)
                   WHEN 'when' THEN to_char(starts_at AT TIME ZONE 'UTC', 'YYYYMMDDHH24MISS')
                   WHEN 'for' THEN (SELECT min(lower(t.name)) FROM downtime_targets t WHERE t.downtime_id = d.id)
                   END AS key) o
           WHERE ($1::bigint[] IS NULL OR EXISTS (
                     SELECT 1 FROM downtime_hosts c JOIN hosts h ON h.id = c.host_id
                     WHERE c.downtime_id = d.id AND h.folder_id = ANY($1))
                  OR EXISTS (
                     SELECT 1 FROM downtime_targets t
                     WHERE t.downtime_id = d.id AND t.kind = 'folder' AND t.ref_id = ANY($1)))
             AND ($2::text[] IS NULL OR state = ANY($2))
             AND ($3::bigint IS NULL OR EXISTS (
                     SELECT 1 FROM downtime_hosts c WHERE c.downtime_id = d.id AND c.host_id = $3))
             AND ($4::text IS NULL OR reason ILIKE $4 OR author ILIKE $4 OR EXISTS (
                     SELECT 1 FROM downtime_targets t WHERE t.downtime_id = d.id AND t.name ILIKE $4))
             AND ($5::bigint IS NULL OR id = $5)
             AND NOT ($9 AND series_id IS NOT NULL AND state = 'upcoming')
             AND ($10::bigint IS NULL OR (
                     starts_at < to_timestamp($11::BIGINT)
                     -- One that was canceled is shown where it would have been.
                     AND CASE WHEN ended_at < starts_at THEN ends_at ELSE until END > to_timestamp($10)))
           ORDER BY CASE WHEN NOT $13 THEN o.key END NULLS LAST, CASE WHEN $13 THEN o.key END DESC NULLS LAST,
                    array_position(ARRAY['active', 'upcoming', 'ended'], state),
                    CASE WHEN state = 'upcoming' THEN starts_at END,
                    CASE WHEN state = 'active' THEN until END, until DESC, id DESC
           LIMIT $7 OFFSET $8"#,
        f.scope,
        f.states,
        f.host_id,
        search,
        f.id,
        now,
        limit,
        offset,
        f.single,
        from,
        until,
        f.sort,
        f.desc
    )
    .fetch_all(&mut *conn)
    .await?;
    let total = rows.first().map_or(0, |r| r.total);
    let list = rows
        .into_iter()
        .map(|r| Downtime {
            id: r.id,
            starts_at: r.starts_at,
            ends_at: r.ends_at,
            reason: r.reason,
            author: r.author,
            created_at: r.created_at,
            ended_at: r.ended_at,
            ended_by: r.ended_by,
            series_id: r.series_id,
            series_day: r.series_day,
        })
        .collect();
    Ok((list, total))
}

/// What these downtimes are for, as (downtime, target).
pub async fn targets(conn: &mut PgConnection, ids: &[i64]) -> Result<Vec<(i64, Target)>, StoreError> {
    Ok(sqlx::query!(
        "SELECT downtime_id, kind, ref_id, tag_group_id, name FROM downtime_targets
         WHERE downtime_id = ANY($1) ORDER BY downtime_id, position",
        ids
    )
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .map(|r| {
        (
            r.downtime_id,
            Target {
                kind: r.kind,
                ref_id: r.ref_id,
                tag_group_id: r.tag_group_id,
                name: r.name,
            },
        )
    })
    .collect())
}

/// Sets what a downtime is for.
pub async fn replace_targets(conn: &mut PgConnection, id: i64, targets: &[Target]) -> Result<(), StoreError> {
    sqlx::query!("DELETE FROM downtime_targets WHERE downtime_id = $1", id)
        .execute(&mut *conn)
        .await?;
    for (n, t) in (0_i32..).zip(targets) {
        sqlx::query!(
            "INSERT INTO downtime_targets (downtime_id, position, kind, ref_id, tag_group_id, name)
             VALUES ($1, $2, $3, $4, $5, $6)",
            id,
            n,
            t.kind,
            t.ref_id,
            t.tag_group_id,
            t.name
        )
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

/// The places these downtimes hold for from now on.
pub async fn covers(conn: &mut PgConnection, ids: &[i64], now: i64) -> Result<Vec<Cover>, StoreError> {
    Ok(sqlx::query_as!(
        Cover,
        r#"SELECT id, downtime_id, host_id, service,
                  extract(epoch FROM starts_at)::BIGINT AS "starts_at!",
                  extract(epoch FROM ends_at)::BIGINT AS "ends_at!"
           FROM downtime_hosts WHERE downtime_id = ANY($1) AND ends_at > to_timestamp($2::BIGINT)"#,
        ids,
        now
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Adds places, all with the same times.
pub async fn add_covers(
    conn: &mut PgConnection,
    downtime_id: i64,
    places: &[(i64, String)],
    starts_at: i64,
    ends_at: i64,
) -> Result<(), StoreError> {
    let hosts: Vec<i64> = places.iter().map(|p| p.0).collect();
    let services: Vec<String> = places.iter().map(|p| p.1.clone()).collect();
    sqlx::query!(
        "INSERT INTO downtime_hosts (downtime_id, host_id, service, starts_at, ends_at)
         SELECT $1, h, s, to_timestamp($4::BIGINT), to_timestamp($5::BIGINT)
         FROM unnest($2::bigint[], $3::text[]) AS p(h, s)",
        downtime_id,
        &hosts,
        &services,
        starts_at,
        ends_at
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Gives places other times.
pub async fn move_covers(
    conn: &mut PgConnection,
    ids: &[i64],
    starts_at: Option<i64>,
    ends_at: i64,
) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE downtime_hosts SET starts_at = coalesce(to_timestamp($2::BIGINT), starts_at),
                ends_at = to_timestamp($3::BIGINT) WHERE id = ANY($1)",
        ids,
        starts_at,
        ends_at
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Ends places now; those that had not begun are removed.
pub async fn end_covers(conn: &mut PgConnection, ids: &[i64], now: i64) -> Result<(), StoreError> {
    sqlx::query!(
        "DELETE FROM downtime_hosts WHERE id = ANY($1) AND starts_at >= to_timestamp($2::BIGINT)",
        ids,
        now
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!(
        "UPDATE downtime_hosts SET ends_at = to_timestamp($2::BIGINT) WHERE id = ANY($1)",
        ids,
        now
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// How many hosts, and single services, each of these downtimes is or was
/// for, in these folders: (downtime, hosts, services).
pub async fn sizes(
    conn: &mut PgConnection,
    ids: &[i64],
    scope: Option<&[i64]>,
) -> Result<Vec<(i64, i64, i64)>, StoreError> {
    Ok(sqlx::query!(
        r#"SELECT c.downtime_id, count(DISTINCT c.host_id) FILTER (WHERE c.service = '') AS "hosts!",
                  count(DISTINCT (c.host_id, c.service)) FILTER (WHERE c.service <> '') AS "services!"
           FROM downtime_hosts c JOIN hosts h ON h.id = c.host_id
           WHERE c.downtime_id = ANY($1) AND ($2::bigint[] IS NULL OR h.folder_id = ANY($2))
           GROUP BY c.downtime_id"#,
        ids,
        scope
    )
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .map(|r| (r.downtime_id, r.hosts, r.services))
    .collect())
}

/// A host a downtime is or was for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    /// The host.
    pub host_id: i64,
    /// Its name.
    pub host: String,
    /// Only this service; `""` for the whole host.
    pub service: String,
}

/// The hosts and services a downtime is or was for, by name.
pub async fn places(
    conn: &mut PgConnection,
    id: i64,
    scope: Option<&[i64]>,
    limit: i64,
) -> Result<Vec<Place>, StoreError> {
    Ok(sqlx::query_as!(
        Place,
        r#"SELECT DISTINCT ON (lower(h.name), c.host_id, c.service) c.host_id, h.name AS host, c.service
           FROM downtime_hosts c JOIN hosts h ON h.id = c.host_id
           WHERE c.downtime_id = $1 AND ($2::bigint[] IS NULL OR h.folder_id = ANY($2))
           ORDER BY lower(h.name), c.host_id, c.service LIMIT $3"#,
        id,
        scope,
        limit
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Tells open pages of hosts whose downtime began or ended in `(since, now]`
/// by the clock alone.
pub async fn announce(conn: &mut PgConnection, since: i64, now: i64) -> Result<(), StoreError> {
    sqlx::query!(
        r#"SELECT pg_notify('sentinel_live', host_id::text) AS "n: ()" FROM (
               SELECT DISTINCT host_id FROM downtime_hosts
               WHERE (starts_at > to_timestamp($1::BIGINT) AND starts_at <= to_timestamp($2::BIGINT))
                  OR (ends_at > to_timestamp($1::BIGINT) AND ends_at <= to_timestamp($2::BIGINT))) h"#,
        since,
        now
    )
    .fetch_all(&mut *conn)
    .await?;
    Ok(())
}
