//! Recurring downtime (migration 0045): when it comes back, and the
//! ordinary downtimes made from it a week ahead. Developer notes:
//! `v2/docs/dev/downtime.md`.

use sqlx::PgConnection;

use crate::StoreError;
use crate::audit::Actor;
use crate::downtimes::Target;

/// Downtimes are made this long before they begin (seconds).
pub const AHEAD: i64 = 7 * 86_400;

/// When a downtime comes back. Checked by the caller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pattern {
    /// `daily`, `weekly` or `monthly`.
    pub repeats: String,
    /// `mon` to `sun`: none when daily, one or more when weekly, one when
    /// monthly.
    pub days: Vec<String>,
    /// Monthly: the 1st to 4th of that day, or -1, the last.
    pub week: Option<i32>,
    /// From, `HH:MM`.
    pub from: String,
    /// Until, `HH:MM`, on the next day when not after `from`.
    pub to: String,
    /// Time zone.
    pub time_zone: String,
    /// The first day it may be on, `YYYY-MM-DD`.
    pub first_day: String,
    /// The last one.
    pub last_day: Option<String>,
}

/// A recurring downtime. Times are seconds since the epoch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Series {
    /// Id.
    pub id: i64,
    /// Why.
    pub reason: String,
    /// When it comes back.
    pub pattern: Pattern,
    /// Who planned it.
    pub author: String,
    /// When.
    pub created_at: i64,
    /// Ended.
    pub ended_at: Option<i64>,
    /// By.
    pub ended_by: Option<String>,
    /// The downtime of it that goes on now.
    pub active_id: Option<i64>,
    /// The next one that is not skipped.
    pub next: Option<Occurrence>,
}

/// One time that a series comes back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Occurrence {
    /// The series.
    pub series_id: i64,
    /// The day it begins, in the series' time zone.
    pub day: String,
    /// Begins.
    pub starts_at: i64,
    /// Ends.
    pub ends_at: i64,
}

/// Today in a time zone.
pub async fn today(conn: &mut PgConnection, zone: &str, now: i64) -> Result<String, StoreError> {
    Ok(sqlx::query_scalar!(
        r#"SELECT (to_timestamp($1::BIGINT) AT TIME ZONE $2)::date::text AS "day!""#,
        now,
        zone
    )
    .fetch_one(&mut *conn)
    .await?)
}

/// Plans a series.
pub async fn insert(
    conn: &mut PgConnection,
    p: &Pattern,
    reason: &str,
    author: &Actor,
    now: i64,
) -> Result<i64, StoreError> {
    Ok(sqlx::query_scalar!(
        "INSERT INTO downtime_series (reason, repeats, days, week, from_time, to_time, time_zone,
                                      first_day, last_day, author_id, author, changed_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8::text::date, $9::text::date, $10, $11,
                 to_timestamp($12::BIGINT)) RETURNING id",
        reason,
        p.repeats,
        &p.days,
        p.week,
        p.from,
        p.to,
        p.time_zone,
        p.first_day,
        p.last_day,
        author.id,
        author.name,
        now
    )
    .fetch_one(&mut *conn)
    .await?)
}

/// Changes a series. What it made that has not begun is taken back, to be
/// made again; days that were skipped stay skipped.
pub async fn update(
    conn: &mut PgConnection,
    id: i64,
    p: &Pattern,
    reason: &str,
    now: i64,
) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE downtime_series SET reason = $2, repeats = $3, days = $4, week = $5, from_time = $6,
                to_time = $7, time_zone = $8, first_day = $9::text::date, last_day = $10::text::date,
                changed_at = to_timestamp($11::BIGINT) WHERE id = $1",
        id,
        reason,
        p.repeats,
        &p.days,
        p.week,
        p.from,
        p.to,
        p.time_zone,
        p.first_day,
        p.last_day,
        now
    )
    .execute(&mut *conn)
    .await?;
    take_back(conn, id, now).await?;
    sqlx::query!(
        "UPDATE downtimes SET series_day = NULL WHERE series_id = $1 AND series_day IS NOT NULL
           AND coalesce(ended_at, ends_at) <= to_timestamp($2::BIGINT)
           AND coalesce(ended_at >= starts_at, true)",
        id,
        now
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Removes what a series made that has not begun, except skipped days.
async fn take_back(conn: &mut PgConnection, id: i64, now: i64) -> Result<(), StoreError> {
    sqlx::query!(
        "DELETE FROM downtimes WHERE series_id = $1 AND ended_at IS NULL
           AND starts_at > to_timestamp($2::BIGINT)",
        id,
        now
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Ends a series: it does not come back. One that goes on now stays.
pub async fn end(conn: &mut PgConnection, id: i64, at: i64, by: &str) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE downtime_series SET ended_at = to_timestamp($2::BIGINT), ended_by = $3 WHERE id = $1",
        id,
        at,
        by
    )
    .execute(&mut *conn)
    .await?;
    take_back(conn, id, at).await
}

/// Series that go on (or `ended` ones), soonest first; or only one.
pub async fn list(
    conn: &mut PgConnection,
    id: Option<i64>,
    ended: Option<bool>,
    now: i64,
) -> Result<Vec<Series>, StoreError> {
    let rows = sqlx::query!(
        r#"SELECT s.id, s.reason, s.repeats, s.days, s.week, s.from_time, s.to_time, s.time_zone,
                  s.first_day::text AS "first_day!", s.last_day::text AS last_day, s.author,
                  extract(epoch FROM s.created_at)::BIGINT AS "created_at!",
                  extract(epoch FROM s.ended_at)::BIGINT AS ended_at, s.ended_by,
                  a.id AS "active_id?", n.day AS "next_day?", n.starts_at AS "next_starts?", n.ends_at AS "next_ends?"
           FROM downtime_series s
           LEFT JOIN LATERAL (
               SELECT d.id FROM downtimes d
               WHERE d.series_id = s.id AND d.ended_at IS NULL AND d.starts_at <= to_timestamp($3::BIGINT)
                 AND d.ends_at > to_timestamp($3::BIGINT)
               ORDER BY d.ends_at DESC LIMIT 1) a ON true
           LEFT JOIN LATERAL (
               SELECT o.day::text AS day, extract(epoch FROM o.starts_at)::BIGINT AS starts_at,
                      extract(epoch FROM o.ends_at)::BIGINT AS ends_at
               FROM greatest((to_timestamp($3::BIGINT) AT TIME ZONE s.time_zone)::date, s.first_day) AS f (day)
               CROSS JOIN LATERAL downtime_series_days(s, f.day, f.day + 200) o
               WHERE s.ended_at IS NULL AND o.starts_at > to_timestamp($3::BIGINT)
                 AND NOT EXISTS (SELECT 1 FROM downtimes d WHERE d.series_id = s.id AND d.series_day = o.day
                                   AND d.ended_at IS NOT NULL)
               ORDER BY o.starts_at LIMIT 1) n ON true
           WHERE ($1::bigint IS NULL OR s.id = $1)
             AND ($2::bool IS NULL OR (s.ended_at IS NOT NULL OR (a.id IS NULL AND n.day IS NULL)) = $2)
           ORDER BY a.id IS NULL, n.starts_at, coalesce(s.ended_at, s.last_day::timestamptz) DESC, s.id"#,
        id,
        ended,
        now
    )
    .fetch_all(&mut *conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| Series {
            id: r.id,
            reason: r.reason,
            pattern: Pattern {
                repeats: r.repeats,
                days: r.days,
                week: r.week,
                from: r.from_time,
                to: r.to_time,
                time_zone: r.time_zone,
                first_day: r.first_day,
                last_day: r.last_day,
            },
            author: r.author,
            created_at: r.created_at,
            ended_at: r.ended_at,
            ended_by: r.ended_by,
            active_id: r.active_id,
            next: match (r.next_day, r.next_starts, r.next_ends) {
                (Some(day), Some(starts_at), Some(ends_at)) => Some(Occurrence {
                    series_id: r.id,
                    day,
                    starts_at,
                    ends_at,
                }),
                _ => None,
            },
        })
        .collect())
}

/// What these series are for, as (series, target).
pub async fn targets(conn: &mut PgConnection, ids: &[i64]) -> Result<Vec<(i64, Target)>, StoreError> {
    Ok(sqlx::query!(
        "SELECT series_id, kind, ref_id, tag_group_id, name FROM downtime_series_targets
         WHERE series_id = ANY($1) ORDER BY series_id, position",
        ids
    )
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .map(|r| {
        (
            r.series_id,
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

/// Sets what a series is for.
pub async fn replace_targets(conn: &mut PgConnection, id: i64, targets: &[Target]) -> Result<(), StoreError> {
    sqlx::query!("DELETE FROM downtime_series_targets WHERE series_id = $1", id)
        .execute(&mut *conn)
        .await?;
    for (n, t) in (0_i32..).zip(targets) {
        sqlx::query!(
            "INSERT INTO downtime_series_targets (series_id, position, kind, ref_id, tag_group_id, name)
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

/// Makes the downtimes that begin within [`AHEAD`] and are not made yet;
/// with `only`, that day of that series, however far away. Returns their
/// ids. Needs the downtime lock.
pub async fn make(
    conn: &mut PgConnection,
    only: Option<(i64, &str)>,
    now: i64,
) -> Result<Vec<i64>, StoreError> {
    let (series, day) = only.unzip();
    let ids = sqlx::query_scalar!(
        "INSERT INTO downtimes (starts_at, ends_at, reason, author_id, author, series_id, series_day)
         SELECT greatest(o.starts_at, s.changed_at), o.ends_at, s.reason, s.author_id, s.author, s.id, o.day
         FROM downtime_series s
         CROSS JOIN LATERAL (SELECT (to_timestamp($1::BIGINT) AT TIME ZONE s.time_zone)::date AS day) t
         CROSS JOIN LATERAL downtime_series_days(
             s, coalesce($4::text::date, t.day - 1), coalesce($4::text::date, t.day + 8)) o
         WHERE s.ended_at IS NULL AND ($3::bigint IS NULL OR s.id = $3)
           AND o.ends_at > greatest(to_timestamp($1::BIGINT), s.changed_at)
           AND ($3::bigint IS NOT NULL OR o.starts_at < to_timestamp($2::BIGINT))
           AND NOT EXISTS (SELECT 1 FROM downtimes d WHERE d.series_id = s.id AND d.series_day = o.day)
         ORDER BY o.starts_at, s.id
         RETURNING id",
        now,
        now + AHEAD,
        series,
        day
    )
    .fetch_all(&mut *conn)
    .await?;
    if !ids.is_empty() {
        sqlx::query!(
            "INSERT INTO downtime_targets (downtime_id, position, kind, ref_id, tag_group_id, name)
             SELECT d.id, t.position, t.kind, t.ref_id, t.tag_group_id, t.name
             FROM downtimes d JOIN downtime_series_targets t ON t.series_id = d.series_id
             WHERE d.id = ANY($1)",
            &ids
        )
        .execute(&mut *conn)
        .await?;
    }
    Ok(ids)
}

/// The downtime made for a day of a series, as (id, begins, ended).
pub async fn made(
    conn: &mut PgConnection,
    series: i64,
    day: &str,
) -> Result<Option<(i64, i64, bool)>, StoreError> {
    Ok(sqlx::query!(
        r#"SELECT id, extract(epoch FROM starts_at)::BIGINT AS "starts_at!", ended_at IS NOT NULL AS "ended!"
           FROM downtimes WHERE series_id = $1 AND series_day = $2::text::date"#,
        series,
        day
    )
    .fetch_optional(&mut *conn)
    .await?
    .map(|r| (r.id, r.starts_at, r.ended)))
}

/// Forgets a skipped downtime, so that it is made again.
pub async fn forget(conn: &mut PgConnection, downtime: i64) -> Result<(), StoreError> {
    sqlx::query!("DELETE FROM downtimes WHERE id = $1", downtime)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// What these series are yet to do between two moments, beyond the
/// downtimes already made.
pub async fn to_come(
    conn: &mut PgConnection,
    ids: &[i64],
    (from, until): (i64, i64),
    now: i64,
    limit: i64,
) -> Result<Vec<Occurrence>, StoreError> {
    Ok(sqlx::query_as!(
        Occurrence,
        r#"SELECT s.id AS series_id, o.day::text AS "day!",
                  extract(epoch FROM o.starts_at)::BIGINT AS "starts_at!",
                  extract(epoch FROM o.ends_at)::BIGINT AS "ends_at!"
           FROM downtime_series s
           CROSS JOIN LATERAL downtime_series_days(
               s, (to_timestamp($2::BIGINT) AT TIME ZONE s.time_zone)::date - 1,
               (to_timestamp($3::BIGINT) AT TIME ZONE s.time_zone)::date) o
           WHERE s.id = ANY($1) AND s.ended_at IS NULL
             AND o.ends_at > to_timestamp($2::BIGINT) AND o.starts_at < to_timestamp($3::BIGINT)
             AND o.starts_at > to_timestamp($4::BIGINT)
             AND NOT EXISTS (SELECT 1 FROM downtimes d WHERE d.series_id = s.id AND d.series_day = o.day)
           ORDER BY o.starts_at, s.id LIMIT $5"#,
        ids,
        from,
        until,
        now,
        limit
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// What downtimes held back since a moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Summary {
    /// Downtimes that began, and were not over before then.
    pub downtimes: i64,
    /// Problems that opened in one.
    pub problems: i64,
    /// Of those, still open when it was over, so people were told then.
    pub told_after: i64,
}

/// [`Summary`] for hosts in these folders.
pub async fn summary(
    conn: &mut PgConnection,
    scope: Option<&[i64]>,
    since: i64,
    now: i64,
) -> Result<Summary, StoreError> {
    Ok(sqlx::query_as!(
        Summary,
        r#"WITH d AS (
               SELECT id, coalesce(ended_at, ends_at) AS until FROM downtimes
               WHERE starts_at <= to_timestamp($3::BIGINT) AND coalesce(ended_at, ends_at) > to_timestamp($2::BIGINT)
                 AND coalesce(ended_at >= starts_at, true)
                 AND ($1::bigint[] IS NULL OR EXISTS (
                     SELECT 1 FROM downtime_hosts c JOIN hosts h ON h.id = c.host_id
                     WHERE c.downtime_id = downtimes.id AND h.folder_id = ANY($1)))
           ), p AS (
               SELECT p.announced AND d.until <= to_timestamp($3::BIGINT)
                      AND coalesce(p.closed_at > d.until, true) AS told
               FROM problems p JOIN d ON d.id = p.downtime_id JOIN hosts h ON h.id = p.host_id
               WHERE p.opened_at > to_timestamp($2::BIGINT)
                 AND ($1::bigint[] IS NULL OR h.folder_id = ANY($1))
           )
           SELECT (SELECT count(*) FROM d) AS "downtimes!", (SELECT count(*) FROM p) AS "problems!",
                  (SELECT count(*) FROM p WHERE told) AS "told_after!""#,
        scope,
        since,
        now
    )
    .fetch_one(&mut *conn)
    .await?)
}
