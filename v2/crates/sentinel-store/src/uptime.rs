//! When hosts were up and when they were not: for the availability on the
//! Overview page and the last day in the Hosts list. Developer notes:
//! `v2/docs/dev/problems.md`.

use sqlx::{AssertSqlSafe, FromRow, PgConnection};

use crate::StoreError;

// The services that tell whether a host without a check of its own (a website,
// say) is up. A certificate or a domain name that runs out soon, or a high
// value over SNMP, is trouble, but nothing is down.
pub(crate) const TELLS_UP: &str = "('http', 'tcp', 'dns', 'icmp', 'push')";

/// How long a multirange is, in seconds.
pub(crate) fn seconds(spans: &str) -> String {
    format!(
        "(SELECT coalesce(sum(extract(epoch FROM upper(r) - lower(r))), 0)::float8 FROM unnest({spans}) AS r)"
    )
}

/// The table expression `seen` (and those it needs): for every host `h` that
/// `only` picks, multiranges of when it was watched (`spans`: since it was
/// added, without scheduled downtime and pauses), when it was down (`down`,
/// not cut to `spans`), and when it was in downtime (`planned`) or `paused`.
/// `since` is how far back, as an interval. Both are fixed text, never input.
pub(crate) fn seen(since: &str, only: &str) -> String {
    seen_between(&format!("(now() - INTERVAL '{since}')"), "now()", only)
}

/// The same between two moments, which are fixed text or parameters.
fn seen_between(from: &str, to: &str, only: &str) -> String {
    format!(
        "telling AS (
            SELECT s.host_id, s.name FROM services s JOIN hosts h ON h.id = s.host_id
            WHERE h.check_mode = 'none' AND s.state = 'enabled' AND s.kind IN {TELLS_UP} AND {only}
        ), better AS (
            -- When such a service was well, or only had a warning.
            SELECT host_id, service, range_agg(tstzrange(at, until)) AS spans
            -- The newest state has no end yet: greatest() alone would skip the NULL.
            FROM (SELECT c.host_id, c.service, c.state, c.at,
                         greatest(coalesce(lead(c.at) OVER (PARTITION BY c.host_id, c.service ORDER BY c.id), 'infinity'), c.at) AS until
                  FROM state_changes c JOIN telling t ON t.host_id = c.host_id AND t.name = c.service
                  WHERE c.state_type = 'hard') c
            WHERE state <> 'CRITICAL' GROUP BY host_id, service
        ), failed AS (
            SELECT p.host_id, unnest(tstzmultirange(tstzrange(p.opened_at, CASE WHEN p.closed_at IS NOT NULL
                                                                                THEN greatest(p.closed_at, p.opened_at) END))
                                     - coalesce(b.spans, '{{}}')) AS span
            FROM problems p JOIN telling t ON t.host_id = p.host_id AND t.name = p.service
            LEFT JOIN better b ON b.host_id = p.host_id AND b.service = p.service
            WHERE p.trigger = '' AND p.root_id IS NULL
              AND (p.closed_at IS NULL OR p.closed_at > {from})
        ), kept AS (
            SELECT h.id AS host_id, h.folder_id, h.check_mode,
                   tstzmultirange(tstzrange(greatest(h.created_at, {from}), greatest(h.created_at, {from}, {to}))) AS whole,
                   coalesce((SELECT range_agg(tstzrange(d.starts_at, greatest(d.ends_at, d.starts_at)))
                             FROM downtime_hosts d WHERE d.host_id = h.id
                               AND (d.service = '' OR EXISTS (SELECT 1 FROM telling t WHERE t.host_id = h.id AND t.name = d.service))
                               AND d.ends_at > {from}), '{{}}') AS planned,
                   coalesce((SELECT range_agg(tstzrange(x.started_at, coalesce(x.ended_at, 'infinity')))
                             FROM host_pauses x WHERE x.host_id = h.id
                               AND (x.ended_at IS NULL OR x.ended_at > {from})), '{{}}') AS paused,
                   CASE WHEN h.check_mode = 'none' THEN coalesce((SELECT range_agg(f.span) FROM failed f WHERE f.host_id = h.id), '{{}}')
                   ELSE coalesce((SELECT range_agg(tstzrange(p.opened_at, CASE WHEN p.closed_at IS NOT NULL
                                                                              THEN greatest(p.closed_at, p.opened_at) END))
                             FROM problems p WHERE p.host_id = h.id AND p.service = '' AND p.trigger = ''
                               AND (p.closed_at IS NULL OR p.closed_at > {from})), '{{}}') END AS down
            FROM hosts h WHERE {only}
        ), seen AS (
            SELECT host_id, folder_id, check_mode, whole, planned, paused, down, whole - planned - paused AS spans FROM kept
        )"
    )
}

/// After `seen`: when a host was behind something that is down, so that nobody
/// can say how it is.
const AWAY: &str = "away AS (
        SELECT host_id, range_agg(tstzrange(at, until)) AS spans
        FROM (SELECT c.host_id, c.state, c.at,
                     greatest(coalesce(lead(c.at) OVER (PARTITION BY c.host_id ORDER BY c.id), 'infinity'), c.at) AS until
              FROM state_changes c JOIN seen s ON s.host_id = c.host_id AND s.check_mode <> 'none'
              WHERE c.service = '' AND c.state_type = 'hard') c
        WHERE state = 'UNREACHABLE' GROUP BY host_id
    )";

/// A stretch of a host's last 24 hours in which it was not simply up.
#[derive(Debug, Clone, PartialEq, FromRow)]
pub struct Stretch {
    /// Its host.
    pub host_id: i64,
    /// Now, the end of the day (Unix seconds).
    pub now: i64,
    /// Seconds of the day it was watched.
    pub watched: f64,
    /// Seconds of those it was down.
    pub down: f64,
    /// `down`, `unreachable`, `planned`, `paused` or `unwatched` (before it
    /// was added); `None` on the one row of a host that was up all day.
    pub state: Option<String>,
    /// When it began (Unix seconds).
    pub starts: Option<f64>,
    /// When it ended; now, if it has not.
    pub ends: Option<f64>,
}

/// The last 24 hours of these hosts, by host and time. Stretches never
/// overlap. Left out are disabled hosts, Sentinel's own, and those where
/// nothing tells whether they are up.
pub async fn last_day(conn: &mut PgConnection, hosts: &[i64]) -> Result<Vec<Stretch>, StoreError> {
    let only = "h.id = ANY($1) AND h.state <> 'disabled' AND h.check_mode <> 'self'";
    let day = "tstzmultirange(tstzrange(now() - INTERVAL '1 day', now()))";
    let sql = format!(
        "WITH {seen}, {AWAY}, told AS (
            SELECT s.host_id, s.spans, s.down * s.spans AS down, s.planned * s.whole AS planned,
                   (s.paused - s.planned) * s.whole AS paused, {day} - s.whole AS unwatched,
                   coalesce(a.spans, '{{}}') * s.spans - s.down AS unreachable
            FROM seen s LEFT JOIN away a ON a.host_id = s.host_id
            WHERE s.check_mode <> 'none' OR EXISTS (SELECT 1 FROM telling t WHERE t.host_id = s.host_id)
        )
        SELECT t.host_id, extract(epoch FROM now())::bigint AS now, {watched} AS watched, {down} AS down, v.state,
               extract(epoch FROM lower(v.r))::float8 AS starts, extract(epoch FROM upper(v.r))::float8 AS ends
        FROM told t LEFT JOIN LATERAL (
            SELECT 'down' AS state, unnest(t.down) AS r
            UNION ALL SELECT 'unreachable', unnest(t.unreachable)
            UNION ALL SELECT 'planned', unnest(t.planned)
            UNION ALL SELECT 'paused', unnest(t.paused)
            UNION ALL SELECT 'unwatched', unnest(t.unwatched)
        ) v ON true
        ORDER BY t.host_id, v.r",
        seen = seen("1 day", only),
        watched = seconds("t.spans"),
        down = seconds("t.down"),
    );
    Ok(sqlx::query_as(AssertSqlSafe(sql))
        .bind(hosts)
        .fetch_all(&mut *conn)
        .await?)
}

/// A stretch of time in which a host was watched, or in which it was down.
#[derive(Debug, Clone, PartialEq, FromRow)]
pub struct Watch {
    /// The host.
    pub host_id: i64,
    /// Its name.
    pub host: String,
    /// The site it is in.
    pub site: Option<String>,
    /// It was down; else it was watched, up or down.
    pub down: bool,
    /// Start (Unix seconds).
    pub from: f64,
    /// End.
    pub to: f64,
}

/// When hosts were watched and when they were down between two moments
/// (Unix seconds), without planned downtime and pauses. One that could not be
/// reached because of another counts as down here: whoever needed it had to do
/// without. Left out are disabled hosts, Sentinel's own, outside services, and those where nothing
/// tells whether they are up.
pub async fn between(
    conn: &mut PgConnection,
    scope: Option<&[i64]>,
    hosts: Option<&[i64]>,
    from: i64,
    to: i64,
) -> Result<Vec<Watch>, StoreError> {
    let only = format!(
        "h.state <> 'disabled' AND h.check_mode <> 'self' AND NOT {}
         AND ($1::bigint[] IS NULL OR h.folder_id = ANY($1)) AND ($3::bigint[] IS NULL OR h.id = ANY($3))",
        crate::status::OUTSIDE
    );
    // Only fixed text goes into the statement; values are bound.
    let sql = format!(
        "WITH {places}, {seen}, {AWAY}
         SELECT s.host_id, h.name AS host, pl.site, v.down, extract(epoch FROM lower(v.r))::float8 AS \"from\",
                extract(epoch FROM upper(v.r))::float8 AS \"to\"
         FROM seen s LEFT JOIN away a ON a.host_id = s.host_id JOIN hosts h ON h.id = s.host_id JOIN places pl ON pl.id = s.folder_id
         CROSS JOIN LATERAL (
             SELECT false AS down, unnest(s.spans) AS r UNION ALL SELECT true, unnest((s.down + coalesce(a.spans, '{{}}')) * s.spans)
         ) v
         WHERE s.check_mode <> 'none' OR EXISTS (SELECT 1 FROM telling t WHERE t.host_id = s.host_id)
         ORDER BY lower(h.name), s.host_id, v.down, v.r",
        places = crate::status::PLACES,
        seen = seen_between("to_timestamp($4)", "least(to_timestamp($5), now())", &only),
    );
    Ok(sqlx::query_as(AssertSqlSafe(sql))
        .bind(scope)
        .bind(None::<i64>)
        .bind(hosts)
        .bind(from as f64)
        .bind(to as f64)
        .fetch_all(&mut *conn)
        .await?)
}
