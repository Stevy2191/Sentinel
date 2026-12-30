//! Figures for the Overview page: totals per state, open problems over time,
//! the noisiest checks and how long hosts were down. Developer notes:
//! `v2/docs/dev/problems.md`.

use sqlx::{AssertSqlSafe, FromRow, PgConnection};

use crate::StoreError;
use crate::status::{OUTSIDE, PLACES, TIME};
use crate::uptime::{seconds, seen};

/// What the figures are about.
#[derive(Debug, Clone, Copy, Default)]
pub struct Reach<'a> {
    /// Only these folders (the user's scope); `None` is all.
    pub scope: Option<&'a [i64]>,
    /// Only this folder and everything below it.
    pub folder_id: Option<i64>,
}

pub(crate) const IN_REACH: &str = "($1::bigint[] IS NULL OR h.folder_id = ANY($1))
      AND ($2::bigint IS NULL OR h.folder_id IN (SELECT id FROM below))";

async fn states(
    conn: &mut PgConnection,
    reach: Reach<'_>,
    sql: String,
) -> Result<Vec<(String, i64)>, StoreError> {
    // Only fixed text goes into the statement; values are bound.
    Ok(sqlx::query_as(AssertSqlSafe(sql))
        .bind(reach.scope)
        .bind(reach.folder_id)
        .fetch_all(&mut *conn)
        .await?)
}

// Whether the check of host `h.id` and `{service}` is only not well because of
// something else that is in downtime: the host above it, or a service it
// depends on. Asked only for checks that are not well.
fn planned_cause(service: &str) -> String {
    format!(
        "EXISTS (SELECT 1 FROM problems r WHERE r.id = cause_of(h.id, {service})
                 AND downtime_at(r.host_id, r.service, now()) IS NOT NULL)"
    )
}

// Every service in reach as the totals count it: of outside services, or of
// all other hosts.
pub(crate) fn counted_services(outside: bool) -> String {
    format!(
        "counted_services AS (
            SELECT s.id, s.host_id, s.name, s.kind, s.params, cs.output, (cs.status->>'last_change')::bigint AS since_s,
                   CASE WHEN h.state <> 'enabled' THEN h.state
                                   WHEN s.state <> 'enabled' THEN s.state
                                   WHEN downtime_at(h.id, s.name, now()) IS NOT NULL THEN 'downtime'
                                   WHEN cs.state IN ('CRITICAL', 'WARNING', 'UNKNOWN') AND {} THEN 'affected'
                                   ELSE lower(coalesce(cs.state, 'PENDING')) END AS state
            FROM services s JOIN hosts h ON h.id = s.host_id
            LEFT JOIN check_status cs ON cs.host_id = s.host_id AND cs.service = s.name
            WHERE {IN_REACH} AND {OUTSIDE} = {outside}
        )",
        planned_cause("s.name")
    )
}

// The state of host `h` as the totals count it. Needs `counted_services`, and
// `cs`, the status of its own check.
pub(crate) fn counted_host() -> String {
    format!(
        "CASE WHEN h.state <> 'enabled' THEN h.state
              WHEN downtime_at(h.id, '', now()) IS NOT NULL THEN 'downtime'
              WHEN h.check_mode = 'none' THEN
                  coalesce((SELECT CASE WHEN bool_or(c.state IN ('critical', 'warning', 'unknown')) THEN 'trouble'
                                        WHEN bool_or(c.state = 'pending') THEN 'pending' ELSE 'ok' END
                            FROM counted_services c
                            WHERE c.host_id = h.id AND c.state NOT IN ('paused', 'disabled')
                            HAVING count(*) > 0), 'none')
              WHEN cs.state = 'UNREACHABLE' AND {} THEN 'affected'
              ELSE lower(coalesce(cs.state, 'PENDING')) END",
        planned_cause("''")
    )
}

/// How many hosts are in each state, each counted once. Beside the states of
/// the Hosts page there are `downtime` (in downtime now, however it is),
/// `affected` (unreachable because of something in downtime) and, for hosts
/// without a check of their own, `ok` and `trouble`, as their services are;
/// `none` has no services either. With `outside` it is only the outside
/// services, and without it only the others.
pub async fn hosts(
    conn: &mut PgConnection,
    reach: Reach<'_>,
    outside: bool,
) -> Result<Vec<(String, i64)>, StoreError> {
    let sql = format!(
        "WITH {PLACES}, {}
         SELECT {}, count(*)
         FROM hosts h LEFT JOIN check_status cs ON cs.host_id = h.id AND cs.service = ''
         WHERE {IN_REACH} AND {OUTSIDE} = {outside} GROUP BY 1",
        counted_services(outside),
        counted_host()
    );
    states(conn, reach, sql).await
}

/// How many services are in each state, each counted once. Beside the states
/// of the Services page there are `downtime` and `affected`, as for
/// [`hosts`]. Those of outside services are left out.
pub async fn services(conn: &mut PgConnection, reach: Reach<'_>) -> Result<Vec<(String, i64)>, StoreError> {
    let sql = format!(
        "WITH {PLACES}, {} SELECT state, count(*) FROM counted_services GROUP BY 1",
        counted_services(false)
    );
    states(conn, reach, sql).await
}

/// A host that is not well, or whose services are not.
#[derive(Debug, Clone, FromRow)]
pub struct Troubled {
    /// Host.
    pub host_id: i64,
    /// Its name.
    pub host: String,
    /// It is an outside service.
    pub outside: bool,
    /// It has no check of its own: it is as its services are.
    pub by_services: bool,
    /// `down` or `unreachable`, when it is.
    pub own_state: Option<String>,
    /// Since when (UTC, RFC 3339).
    pub own_since: Option<String>,
    /// Someone acknowledged that, or what causes it.
    pub own_acked: bool,
    /// Its critical services.
    pub critical: i64,
    /// Warning.
    pub warning: i64,
    /// Unknown.
    pub unknown: i64,
    /// Since when the first of them is not well (UTC, RFC 3339).
    pub since: Option<String>,
    /// How many of them someone acknowledged, or what causes them.
    pub acked: i64,
}

/// Every host that [`hosts`] counts as down, unreachable or in trouble, or
/// with services that [`services`] counts as not well.
pub async fn troubled(conn: &mut PgConnection, reach: Reach<'_>) -> Result<Vec<Troubled>, StoreError> {
    let acked = |service: &str| {
        format!(
            "coalesce((SELECT bool_and(p.acked_at IS NOT NULL OR r.acked_at IS NOT NULL)
                       FROM problems p LEFT JOIN problems r ON r.id = p.root_id
                       WHERE p.host_id = h.id AND p.service = {service} AND p.closed_at IS NULL), false)"
        )
    };
    let sql = format!(
        "WITH {PLACES}, own AS (
            SELECT h.id AS host_id, lower(cs.state) AS state, (cs.status->>'last_change')::bigint AS since_s, {} AS acked
            FROM hosts h JOIN check_status cs ON cs.host_id = h.id AND cs.service = ''
            WHERE {IN_REACH} AND h.state = 'enabled' AND h.check_mode <> 'none' AND cs.state IN ('DOWN', 'UNREACHABLE')
              AND downtime_at(h.id, '', now()) IS NULL AND NOT (cs.state = 'UNREACHABLE' AND {})
        ), bad AS (
            SELECT h.id AS host_id, cs.state, (cs.status->>'last_change')::bigint AS since_s, {} AS acked
            FROM services s JOIN hosts h ON h.id = s.host_id
            JOIN check_status cs ON cs.host_id = s.host_id AND cs.service = s.name
            WHERE {IN_REACH} AND h.state = 'enabled' AND s.state = 'enabled' AND cs.state IN ('CRITICAL', 'WARNING', 'UNKNOWN')
              AND downtime_at(h.id, s.name, now()) IS NULL AND NOT {}
        )
        SELECT h.id AS host_id, h.name AS host, {OUTSIDE} AS outside, h.check_mode = 'none' AS by_services, o.state AS own_state,
               to_char(to_timestamp(o.since_s) AT TIME ZONE 'UTC', {TIME}) AS own_since, coalesce(o.acked, false) AS own_acked,
               b.critical, b.warning, b.unknown, to_char(to_timestamp(b.since_s) AT TIME ZONE 'UTC', {TIME}) AS since, b.acked
        FROM hosts h LEFT JOIN own o ON o.host_id = h.id
        CROSS JOIN LATERAL (
            SELECT count(*) FILTER (WHERE bad.state = 'CRITICAL') AS critical, count(*) FILTER (WHERE bad.state = 'WARNING') AS warning,
                   count(*) FILTER (WHERE bad.state = 'UNKNOWN') AS unknown, min(bad.since_s) AS since_s,
                   -- What a host that is down takes with it goes with the host.
                   count(*) FILTER (WHERE bad.acked OR o.acked) AS acked
            FROM bad WHERE bad.host_id = h.id
        ) b
        WHERE o.host_id IS NOT NULL OR b.since_s IS NOT NULL OR b.critical + b.warning + b.unknown > 0
        ORDER BY lower(h.name), h.id",
        acked("''"),
        planned_cause("''"),
        acked("s.name"),
        planned_cause("s.name")
    );
    Ok(sqlx::query_as(AssertSqlSafe(sql))
        .bind(reach.scope)
        .bind(reach.folder_id)
        .fetch_all(&mut *conn)
        .await?)
}

/// Problems that were open at some time in a step, of one severity.
#[derive(Debug, Clone, FromRow)]
pub struct Bar {
    /// The step's start (UTC, RFC 3339).
    pub at: String,
    /// Severity; `None` for a step without problems.
    pub severity: Option<String>,
    /// How many.
    pub problems: i64,
}

/// Open problems over the last `hours`, in steps of `step` hours that end
/// now, oldest first. Every step is there. Time in downtime, the problem's own
/// or its cause's, does not count.
pub async fn trend(
    conn: &mut PgConnection,
    reach: Reach<'_>,
    hours: i32,
    step: i32,
) -> Result<Vec<Bar>, StoreError> {
    let sql = format!(
        "WITH {PLACES}, found AS (
            SELECT p.shown_severity,
                   tstzmultirange(tstzrange(p.opened_at, CASE WHEN p.closed_at IS NOT NULL
                                                                         THEN greatest(p.closed_at, p.opened_at) END, '[]'))
                     - coalesce((SELECT range_agg(tstzrange(d.starts_at, d.ends_at)) FROM downtime_hosts d
                                 WHERE (d.host_id = p.host_id AND d.service IN ('', p.service))
                                    OR (d.host_id = r.host_id AND d.service IN ('', r.service))), '{{}}')
                     -- A deleted host has only the downtime its problem opened in.
                     - coalesce((SELECT tstzmultirange(tstzrange(d.starts_at, greatest(coalesce(d.ended_at, d.ends_at), d.starts_at)))
                                 FROM downtimes d WHERE h.deleted AND d.id = p.downtime_id), '{{}}') AS spans
            FROM problems p JOIN problem_hosts h ON h.id = p.host_id
            LEFT JOIN problems r ON r.id = p.root_id
            WHERE {IN_REACH}
              AND (p.closed_at IS NULL OR p.closed_at > now() - make_interval(hours => $3))
        )
        SELECT to_char(t.at AT TIME ZONE 'UTC', {TIME}) AS at, f.shown_severity AS severity,
               count(f.shown_severity) AS problems
        FROM (SELECT now() - make_interval(hours => n) AS at
              FROM generate_series($4, $3, $4) AS n) t
        LEFT JOIN found f ON f.spans && tstzrange(t.at, t.at + make_interval(hours => $4), '()')
        GROUP BY t.at, f.shown_severity ORDER BY t.at"
    );
    Ok(sqlx::query_as(AssertSqlSafe(sql))
        .bind(reach.scope)
        .bind(reach.folder_id)
        .bind(hours)
        .bind(step)
        .fetch_all(&mut *conn)
        .await?)
}

/// Alerts sent in each of the steps of [`trend`], oldest first. Those that
/// went out as one message count once; tests do not count.
pub async fn alerts(
    conn: &mut PgConnection,
    reach: Reach<'_>,
    hours: i32,
    step: i32,
) -> Result<Vec<i64>, StoreError> {
    // A message is retried for hours at most, so one made two days earlier
    // is not in it.
    let sql = format!(
        "WITH {PLACES}, sent AS (
            SELECT coalesce(h.batch_id, h.id) AS message, h.finished_at FROM notifications h
            WHERE h.state = 'sent' AND h.kind <> 'test'
              AND h.created_at > now() - make_interval(hours => $3 + 48)
              AND h.finished_at > now() - make_interval(hours => $3) AND {IN_REACH}
        )
        SELECT count(DISTINCT s.message)
        FROM (SELECT now() - make_interval(hours => n) AS at
              FROM generate_series($4, $3, $4) AS n) t
        LEFT JOIN sent s ON s.finished_at > t.at AND s.finished_at <= t.at + make_interval(hours => $4)
        GROUP BY t.at ORDER BY t.at"
    );
    Ok(sqlx::query_scalar(AssertSqlSafe(sql))
        .bind(reach.scope)
        .bind(reach.folder_id)
        .bind(hours)
        .bind(step)
        .fetch_all(&mut *conn)
        .await?)
}

/// A check that raised problems.
#[derive(Debug, Clone, FromRow)]
pub struct Noisy {
    /// Host.
    pub host_id: i64,
    /// Its name.
    pub host: String,
    /// Service name; `""` for the host itself.
    pub service: String,
    /// Trigger name; `""` for the check's own state.
    pub trigger: String,
    /// The newest of its problems.
    pub problem_id: i64,
    /// Times raised.
    pub times: i64,
}

/// What was raised most in the last 7 days, the most first.
pub async fn noisiest(
    conn: &mut PgConnection,
    reach: Reach<'_>,
    limit: i64,
) -> Result<Vec<Noisy>, StoreError> {
    let sql = format!(
        "WITH {PLACES} SELECT p.host_id, h.name AS host, p.service, p.trigger, max(p.id) AS problem_id,
                sum(p.times_fired)::bigint AS times
         FROM problems p JOIN hosts h ON h.id = p.host_id
         WHERE {IN_REACH} AND p.last_change_at > now() - INTERVAL '7 days'
         GROUP BY p.host_id, h.name, p.service, p.trigger
         ORDER BY times DESC, problem_id DESC LIMIT $3"
    );
    Ok(sqlx::query_as(AssertSqlSafe(sql))
        .bind(reach.scope)
        .bind(reach.folder_id)
        .bind(limit)
        .fetch_all(&mut *conn)
        .await?)
}

/// How long a host was watched and was down, in seconds.
#[derive(Debug, Clone, FromRow)]
pub struct Uptime {
    /// Host.
    pub host_id: i64,
    /// The site it is in, if any.
    pub site_id: Option<i64>,
    /// That site's name.
    pub site: Option<String>,
    /// Watched in the last 24 hours.
    pub watched_day: f64,
    /// Down in the last 24 hours.
    pub down_day: f64,
    /// Watched in the last 30 days.
    pub watched_month: f64,
    /// Down in the last 30 days.
    pub down_month: f64,
}

/// Every enabled host that is checked; Sentinel's own and outside services are
/// left out. Down is what
/// its "host is down" problems cover. One without a check of its own is down
/// while one of its [`TELLS_UP`](crate::uptime) services is critical, unless something else
/// causes that. Scheduled downtime and paused time count neither as watched nor
/// as down.
pub async fn uptimes(conn: &mut PgConnection, reach: Reach<'_>) -> Result<Vec<Uptime>, StoreError> {
    let day = "tstzmultirange(tstzrange(now() - INTERVAL '1 day', now()))";
    let (watched_day, down_day) = (
        seconds(&format!("w.spans * {day}")),
        seconds(&format!("w.down * w.spans * {day}")),
    );
    let (watched_month, down_month) = (seconds("w.spans"), seconds("w.down * w.spans"));
    let sql = format!(
        "WITH {PLACES}, {}, w AS (
            SELECT s.*, pl.site_id, pl.site FROM seen s JOIN places pl ON pl.id = s.folder_id
        )
        SELECT host_id, site_id, site, {watched_day} AS watched_day, {down_day} AS down_day,
               {watched_month} AS watched_month, {down_month} AS down_month
        FROM w",
        seen(
            "30 days",
            &format!(
                "{IN_REACH} AND h.state = 'enabled' AND h.check_mode <> 'self' AND NOT {OUTSIDE}
                 AND (h.check_mode <> 'none' OR EXISTS (SELECT 1 FROM services s WHERE s.host_id = h.id AND s.state = 'enabled'))"
            )
        )
    );
    Ok(sqlx::query_as(AssertSqlSafe(sql))
        .bind(reach.scope)
        .bind(reach.folder_id)
        .fetch_all(&mut *conn)
        .await?)
}

/// How a host is, with everything on it.
#[derive(Debug, Clone, FromRow)]
pub struct Health {
    /// Host.
    pub host_id: i64,
    /// The site it is in, if any.
    pub site_id: Option<i64>,
    /// That site's name.
    pub site: Option<String>,
    /// The worst of the host and its services: `critical` (also when the
    /// host is down), `warning`, `unknown` (also when it is unreachable),
    /// `pending` or `ok`. What is in downtime does not count.
    pub state: String,
    /// The whole host is in downtime until then (UTC, RFC 3339).
    pub downtime_until: Option<String>,
    /// It is an outside service.
    pub outside: bool,
}

/// Every enabled host with its health, Sentinel's own left out.
pub async fn health(conn: &mut PgConnection, reach: Reach<'_>) -> Result<Vec<Health>, StoreError> {
    let sql = format!(
        "WITH {PLACES}, own AS (
            SELECT h.id AS host_id, pl.site_id, pl.site, h.check_mode, {OUTSIDE} AS outside,
                   (SELECT d.ends_at FROM downtimes d WHERE d.id = downtime_at(h.id, '', now())) AS until
            FROM hosts h JOIN places pl ON pl.id = h.folder_id
            WHERE {IN_REACH} AND h.state = 'enabled' AND h.check_mode <> 'self'
        ), states AS (
            SELECT o.host_id, CASE coalesce(cs.state, 'PENDING') WHEN 'DOWN' THEN 5 WHEN 'UNREACHABLE' THEN 3
                                                                 WHEN 'PENDING' THEN 2 ELSE 1 END AS bad
            FROM own o LEFT JOIN check_status cs ON cs.host_id = o.host_id AND cs.service = ''
            WHERE o.check_mode <> 'none' AND o.until IS NULL
            UNION ALL
            SELECT o.host_id, CASE coalesce(cs.state, 'PENDING') WHEN 'CRITICAL' THEN 5 WHEN 'WARNING' THEN 4
                                                                 WHEN 'UNKNOWN' THEN 3 WHEN 'PENDING' THEN 2 ELSE 1 END
            FROM own o JOIN services s ON s.host_id = o.host_id AND s.state = 'enabled'
            LEFT JOIN check_status cs ON cs.host_id = s.host_id AND cs.service = s.name
            WHERE o.until IS NULL AND downtime_at(o.host_id, s.name, now()) IS NULL
        )
        SELECT o.host_id, o.site_id, o.site,
               (ARRAY['ok', 'pending', 'unknown', 'warning', 'critical'])[
                   coalesce((SELECT max(bad) FROM states s WHERE s.host_id = o.host_id), 1)] AS state,
               to_char(o.until AT TIME ZONE 'UTC', {TIME}) AS downtime_until, o.outside
        FROM own o"
    );
    Ok(sqlx::query_as(AssertSqlSafe(sql))
        .bind(reach.scope)
        .bind(reach.folder_id)
        .fetch_all(&mut *conn)
        .await?)
}
