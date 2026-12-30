//! What the boxes of the Overview pages show that the figures in
//! [`overview`](crate::overview) do not: every host and service by itself,
//! how many were in trouble when, and what each check measured last.
//! Developer notes: `v2/docs/dev/overview-pages.md`.

use serde_json::Value;
use sqlx::{AssertSqlSafe, FromRow, PgConnection};

use crate::StoreError;
use crate::overview::{IN_REACH, Reach, counted_host, counted_services};
use crate::status::{OUTSIDE, PLACES, TIME};
use crate::uptime::TELLS_UP;

/// A host as the totals count it.
#[derive(Debug, Clone, FromRow)]
pub struct HostNow {
    /// Host.
    pub host_id: i64,
    /// Its name.
    pub host: String,
    /// The site it is in, if any.
    pub site_id: Option<i64>,
    /// That site's name.
    pub site: Option<String>,
    /// As in [`overview::hosts`](crate::overview::hosts).
    pub state: String,
    /// What its check said last; for one that is not enabled, why.
    pub output: String,
    /// Since when it is so (UTC, RFC 3339).
    pub since: Option<String>,
}

/// Every host in reach but the outside services, by name.
pub async fn hosts(conn: &mut PgConnection, reach: Reach<'_>) -> Result<Vec<HostNow>, StoreError> {
    let sql = format!(
        "WITH {PLACES}, {}
         SELECT h.id AS host_id, h.name AS host, p.site_id, p.site, {} AS state,
                CASE WHEN h.state <> 'enabled' THEN h.state_note ELSE coalesce(cs.output, '') END AS output,
                to_char(CASE WHEN h.state <> 'enabled' THEN h.state_since
                             WHEN h.check_mode = 'none' THEN (SELECT to_timestamp(min(c.since_s)) FROM counted_services c
                                                              WHERE c.host_id = h.id AND c.state IN ('critical', 'warning', 'unknown'))
                             ELSE to_timestamp((cs.status->>'last_change')::bigint) END AT TIME ZONE 'UTC', {TIME}) AS since
         FROM hosts h JOIN places p ON p.id = h.folder_id
         LEFT JOIN check_status cs ON cs.host_id = h.id AND cs.service = ''
         WHERE {IN_REACH} AND NOT {OUTSIDE} ORDER BY lower(h.name), h.id",
        counted_services(false),
        counted_host()
    );
    Ok(sqlx::query_as(AssertSqlSafe(sql))
        .bind(reach.scope)
        .bind(reach.folder_id)
        .fetch_all(&mut *conn)
        .await?)
}

/// A service as the totals count it.
#[derive(Debug, Clone, FromRow)]
pub struct ServiceNow {
    /// Service.
    pub id: i64,
    /// Its host.
    pub host_id: i64,
    /// Its name.
    pub name: String,
    /// `icmp`, `snmp` and so on.
    pub kind: String,
    /// Which part of a device it watches, for the kinds that have parts.
    pub part: String,
    /// The value of that part that it watches.
    pub metric: String,
    /// As in [`overview::services`](crate::overview::services).
    pub state: String,
    /// What it said last.
    pub output: String,
    /// Since when it is so (UTC, RFC 3339).
    pub since: Option<String>,
}

/// Every service in reach but those of outside services, by name.
pub async fn services(conn: &mut PgConnection, reach: Reach<'_>) -> Result<Vec<ServiceNow>, StoreError> {
    let sql = format!(
        "WITH {PLACES}, {}
         SELECT id, host_id, name, kind, coalesce(params->>'part', '') AS part, coalesce(params->>'metric', '') AS metric,
                state, coalesce(output, '') AS output,
                to_char(to_timestamp(since_s) AT TIME ZONE 'UTC', {TIME}) AS since
         FROM counted_services ORDER BY lower(name), id",
        counted_services(false)
    );
    Ok(sqlx::query_as(AssertSqlSafe(sql))
        .bind(reach.scope)
        .bind(reach.folder_id)
        .fetch_all(&mut *conn)
        .await?)
}

/// What was in trouble at some time in a step.
#[derive(Debug, Clone, PartialEq, FromRow)]
pub struct Step {
    /// The step's start (UTC, RFC 3339).
    pub at: String,
    /// Down hosts or critical services.
    pub critical: i64,
    /// Services with a warning.
    pub warning: i64,
    /// Hosts that could not be reached, or services nobody could tell of.
    pub unknown: i64,
}

/// How many hosts, or `services`, were in trouble in each of `steps` steps of
/// `minutes` that end now, oldest first. Each counts once in a step, as the
/// worst it was. Retries, downtime (its own or its cause's) and pauses do not
/// count, nor do outside services.
pub async fn history(
    conn: &mut PgConnection,
    reach: Reach<'_>,
    services: bool,
    minutes: i32,
    steps: i32,
) -> Result<Vec<Step>, StoreError> {
    let checks = if services {
        "SELECT h.id AS host_id, s.name AS service FROM services s JOIN hosts h ON h.id = s.host_id
         WHERE s.state = 'enabled' AND"
            .to_owned()
    } else {
        // One without a check of its own is down when what tells is critical.
        format!(
            "SELECT h.id AS host_id, '' AS service FROM hosts h
             WHERE h.check_mode <> 'none' AND h.state = 'enabled' AND {IN_REACH} AND NOT {OUTSIDE}
             UNION ALL
             SELECT h.id, s.name FROM services s JOIN hosts h ON h.id = s.host_id
             WHERE h.check_mode = 'none' AND s.state = 'enabled' AND s.kind IN {TELLS_UP} AND"
        )
    };
    let counts_once = if services {
        "b.host_id, b.service"
    } else {
        "b.host_id"
    };
    let ranks = if services {
        "CASE state WHEN 'CRITICAL' THEN 3 WHEN 'WARNING' THEN 2 WHEN 'UNKNOWN' THEN 1 END"
    } else {
        "CASE WHEN state = 'DOWN' OR (service <> '' AND state = 'CRITICAL') THEN 3 WHEN state = 'UNREACHABLE' THEN 1 END"
    };
    let sql = format!(
        "WITH {PLACES}, checks AS (
            {checks} h.state = 'enabled' AND {IN_REACH} AND NOT {OUTSIDE}
        ), start AS MATERIALIZED (
            SELECT now() - make_interval(mins => $3 * $4) AS at
        ), recent AS (
            SELECT c.host_id, c.service, c.state, c.at, c.id FROM state_changes c JOIN checks USING (host_id, service)
            WHERE c.state_type = 'hard' AND c.at > (SELECT at FROM start)
        ), before AS (
            -- How a check was when the time began. Asked only for those that
            -- changed since or are not well now: the others were well.
            SELECT k.host_id, k.service, coalesce(w.state, CASE WHEN NOT k.changed THEN k.state END) AS state,
                   coalesce(w.at, to_timestamp(k.since_s)) AS at, 0::bigint AS id
            FROM (SELECT ch.*, cs.state, (cs.status->>'last_change')::bigint AS since_s,
                         EXISTS (SELECT 1 FROM recent r WHERE r.host_id = ch.host_id AND r.service = ch.service) AS changed
                  FROM checks ch LEFT JOIN check_status cs USING (host_id, service)) k
            LEFT JOIN LATERAL (
                SELECT c.state, c.at FROM state_changes c
                WHERE c.host_id = k.host_id AND c.service = k.service AND c.state_type = 'hard' AND c.at <= (SELECT at FROM start)
                ORDER BY c.id DESC LIMIT 1
            ) w ON true
            WHERE k.changed OR k.state NOT IN ('OK', 'UP', 'PENDING')
        ), spans AS (
            SELECT host_id, service, {ranks} AS rank, at,
                   lead(at) OVER (PARTITION BY host_id, service ORDER BY id) AS until
            FROM (SELECT * FROM recent UNION ALL SELECT host_id, service, state, at, id FROM before WHERE state IS NOT NULL) a
        ), bad AS (
            SELECT s.host_id, s.service, s.rank,
                   -- The newest state has no end yet: greatest() alone would skip the NULL.
                   tstzmultirange(tstzrange(s.at, CASE WHEN s.until IS NOT NULL THEN greatest(s.until, s.at) END))
                     - coalesce((SELECT range_agg(tstzrange(d.starts_at, d.ends_at)) FROM downtime_hosts d
                                 WHERE d.host_id = s.host_id AND d.service IN ('', s.service)), '{{}}')
                     - coalesce((SELECT range_agg(tstzrange(d.starts_at, d.ends_at)) FROM problems p
                                 JOIN problems r ON r.id = p.root_id
                                 JOIN downtime_hosts d ON d.host_id = r.host_id AND d.service IN ('', r.service)
                                 WHERE p.host_id = s.host_id AND p.service = s.service
                                   AND (p.closed_at IS NULL OR p.closed_at > (SELECT at FROM start))), '{{}}')
                     - coalesce((SELECT range_agg(tstzrange(x.started_at, x.ended_at)) FROM host_pauses x
                                 WHERE x.host_id = s.host_id), '{{}}') AS times
            FROM spans s WHERE s.rank IS NOT NULL AND (s.until IS NULL OR s.until > (SELECT at FROM start))
        ), worst AS (
            SELECT t.n, {counts_once}, max(b.rank) AS rank
            FROM generate_series(1, $4) t(n)
            JOIN bad b ON b.times && tstzrange(now() - make_interval(mins => $3 * t.n), now() - make_interval(mins => $3 * (t.n - 1)), '()')
            GROUP BY t.n, {counts_once}
        )
        SELECT to_char((now() - make_interval(mins => $3 * t.n)) AT TIME ZONE 'UTC', {TIME}) AS at,
               count(*) FILTER (WHERE w.rank = 3) AS critical, count(*) FILTER (WHERE w.rank = 2) AS warning,
               count(*) FILTER (WHERE w.rank = 1) AS unknown
        FROM generate_series(1, $4) t(n) LEFT JOIN worst w ON w.n = t.n
        GROUP BY t.n ORDER BY t.n DESC"
    );
    Ok(sqlx::query_as(AssertSqlSafe(sql))
        .bind(reach.scope)
        .bind(reach.folder_id)
        .bind(minutes)
        .bind(steps)
        .fetch_all(&mut *conn)
        .await?)
}

/// A number that a check looks at, as it was last.
#[derive(Debug, Clone, FromRow)]
pub struct Reading {
    /// Service.
    pub id: i64,
    /// Its host.
    pub host_id: i64,
    /// Its name.
    pub service: String,
    /// Its kind.
    pub kind: String,
    /// Its settings.
    pub params: Value,
    /// What the port it watches is for.
    pub port_role: Option<String>,
    /// The profile of the host's device.
    pub profile: Option<String>,
    /// The system of the host's agent.
    pub system: Option<String>,
    /// Which number.
    pub metric: String,
    /// The number.
    pub value: f64,
    /// Its unit.
    pub unit: String,
}

/// The last numbers of every enabled check that measures something. Those of
/// devices are read from what is known of the device; a port's is `port_used`,
/// in percent of its speed. Nothing older than two days (a check of a
/// certificate can be a day apart).
pub async fn readings(conn: &mut PgConnection) -> Result<Vec<Reading>, StoreError> {
    let sql = "WITH enabled AS (
            SELECT s.id, s.host_id, s.name AS service, s.kind, s.params
            FROM services s JOIN hosts h ON h.id = s.host_id WHERE s.state = 'enabled' AND h.state = 'enabled'
        )
        SELECT e.*, NULL::text AS port_role, d.profile,
               (SELECT a.os FROM agents a WHERE a.host_id = e.host_id AND a.state = 'trusted' ORDER BY a.id DESC LIMIT 1) AS system,
               v.metric, v.value, v.unit
        FROM enabled e JOIN device_values v ON v.host_id = e.host_id AND v.metric = e.params->>'metric'
             AND v.instance = coalesce(e.params->>'instance', '')
        LEFT JOIN snmp_devices d ON d.host_id = e.host_id
        WHERE e.params->>'part' = 'health' AND v.value IS NOT NULL AND v.at > now() - INTERVAL '1 hour'
        UNION ALL
        SELECT e.*, i.role, NULL, NULL, 'port_used', 100 * max(v.value) / i.speed_bps, '%'
        FROM enabled e JOIN interfaces i ON i.host_id = e.host_id AND i.id::text = e.params->>'instance'
        JOIN device_values v ON v.host_id = e.host_id AND v.instance = i.id::text AND v.metric IN ('port.in', 'port.out')
        WHERE e.kind = 'snmp' AND e.params->>'part' = 'port' AND i.speed_bps > 0 AND v.value IS NOT NULL
          AND v.at > now() - INTERVAL '1 hour'
        GROUP BY e.id, e.host_id, e.service, e.kind, e.params, i.role, i.speed_bps
        UNION ALL
        SELECT e.*, NULL, NULL, NULL, r.metric, m.value, r.unit
        FROM enabled e JOIN series r ON r.host_id = e.host_id AND r.service = e.service AND r.instance = ''
             AND r.metric IN ('rtt_avg', 'rtt_median', 'loss', 'connect_time', 'response_time', 'days_left', 'value')
        CROSS JOIN LATERAL (
            SELECT value FROM metrics WHERE series_id = r.id AND at > now() - INTERVAL '2 days' ORDER BY at DESC LIMIT 1
        ) m
        WHERE m.value IS NOT NULL";
    Ok(sqlx::query_as(sql).fetch_all(&mut *conn).await?)
}
