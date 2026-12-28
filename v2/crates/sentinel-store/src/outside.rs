//! Outside services: hosts that stand for a service of somebody else
//! (phase 4, F9). Developer notes: `v2/docs/dev/outside-services.md`.

use sqlx::PgConnection;

use crate::StoreError;

/// An outside service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outside {
    /// Its host.
    pub host_id: i64,
    /// The host's name.
    pub host: String,
    /// The host's folder.
    pub folder_id: i64,
    /// `enabled`, `disabled` or `paused`.
    pub state: String,
    /// What stops working without it.
    pub affects: String,
    /// The status page for people; `''` for none.
    pub page: String,
    /// The way to it is followed.
    pub follow: bool,
    /// Open problems on the host that need someone, the worst first, at most
    /// 50: `[{id, severity, opened, by}]`.
    pub open: serde_json::Value,
    /// All open problems on it.
    pub problems: i64,
}

/// All of them, by name.
pub async fn list(conn: &mut PgConnection) -> Result<Vec<Outside>, StoreError> {
    Ok(sqlx::query_as!(
        Outside,
        r#"SELECT o.host_id, h.name AS host, h.folder_id, h.state, o.affects, o.page, o.follow,
                  (SELECT count(*) FROM problems p WHERE p.host_id = h.id AND p.closed_at IS NULL) AS "problems!",
                  (SELECT coalesce(jsonb_agg(to_jsonb(x) - 'rank' ORDER BY x.rank, x.opened), '[]') FROM (
                      SELECT p.id, p.shown_severity AS severity, extract(epoch FROM p.opened_at)::BIGINT AS opened,
                             p.acked_by AS "by",
                             array_position(ARRAY['disaster', 'high', 'average', 'warning', 'information'],
                                            p.shown_severity) AS rank
                      FROM problems p
                      WHERE p.host_id = h.id AND p.closed_at IS NULL AND p.root_id IS NULL
                        AND coalesce(p.suppressed_until <= now(), true)
                        AND downtime_at(p.host_id, p.service, now()) IS NULL
                      ORDER BY rank, p.opened_at LIMIT 50) x) AS "open!"
           FROM outside_services o JOIN hosts h ON h.id = o.host_id
           ORDER BY lower(h.name), h.id"#
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// What a person wrote about one.
pub async fn get(conn: &mut PgConnection, host: i64) -> Result<Option<(String, String, bool)>, StoreError> {
    Ok(sqlx::query!(
        "SELECT affects, page, follow FROM outside_services WHERE host_id = $1",
        host
    )
    .fetch_optional(&mut *conn)
    .await?
    .map(|r| (r.affects, r.page, r.follow)))
}

/// Makes a host an outside service, or changes what is written about it.
pub async fn save(
    conn: &mut PgConnection,
    host: i64,
    affects: &str,
    page: &str,
    follow: bool,
) -> Result<(), StoreError> {
    sqlx::query!(
        "INSERT INTO outside_services (host_id, affects, page, follow) VALUES ($1, $2, $3, $4)
         ON CONFLICT (host_id) DO UPDATE SET affects = EXCLUDED.affects, page = EXCLUDED.page,
             follow = EXCLUDED.follow, updated_at = now()",
        host,
        affects,
        page,
        follow
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// The host stays, but no longer as an outside service.
pub async fn forget(conn: &mut PgConnection, host: i64) -> Result<(), StoreError> {
    sqlx::query!("DELETE FROM outside_services WHERE host_id = $1", host)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// A check of an outside service.
#[derive(Debug, Clone, PartialEq)]
pub struct Check {
    /// Its host.
    pub host_id: i64,
    /// Its service; `None` for the host's own check.
    pub service_id: Option<i64>,
    /// Name of the service; `''` for the host's own check.
    pub service: String,
    /// `services.kind`; the check mode of the host for its own check.
    pub kind: String,
    /// `enabled`, `disabled` or `paused`.
    pub on: String,
    /// The latest state; `None` before the first.
    pub state: Option<String>,
    /// `soft` or `hard`.
    pub state_type: Option<String>,
    /// What it said.
    pub output: Option<String>,
    /// Since when it is so (Unix seconds).
    pub since: Option<i64>,
    /// When it last ran (Unix seconds).
    pub last_check: Option<i64>,
    /// How long the answer took (ms), in the last ten minutes.
    pub now_ms: Option<f64>,
    /// How long it usually takes (ms): half of the hours of the last week
    /// were faster.
    pub usual_ms: Option<f64>,
}

/// The checks of these hosts, by host and name.
pub async fn checks(conn: &mut PgConnection, hosts: &[i64]) -> Result<Vec<Check>, StoreError> {
    Ok(sqlx::query_as!(
        Check,
        r#"WITH all_checks AS (
               SELECT s.host_id, s.id AS service_id, s.name AS service, s.kind, s.state AS "on"
               FROM services s WHERE s.host_id = ANY($1)
               UNION ALL
               SELECT h.id, NULL, '', h.check_mode, h.state FROM hosts h
               WHERE h.id = ANY($1) AND h.check_mode <> 'none')
           SELECT a.host_id AS "host_id!", a.service_id AS "service_id?", a.service AS "service!",
                  a.kind AS "kind!", a."on" AS "on!", nullif(cs.state, 'PENDING') AS "state?",
                  cs.state_type AS "state_type?", cs.output AS "output?",
                  (cs.status ->> 'last_change')::BIGINT AS "since?",
                  extract(epoch FROM cs.last_check)::BIGINT AS "last_check?",
                  t.now_ms AS "now_ms?", u.usual_ms AS "usual_ms?"
           FROM all_checks a
           LEFT JOIN check_status cs ON cs.host_id = a.host_id AND cs.service = a.service
           LEFT JOIN series x ON x.host_id = a.host_id AND x.service = a.service AND x.instance = ''
                AND x.metric = CASE a.kind WHEN 'http' THEN 'response_time' WHEN 'latency' THEN 'rtt_median'
                                           WHEN 'icmp' THEN 'rtt_avg' WHEN 'tcp' THEN 'connect_time' END
           LEFT JOIN LATERAL (SELECT m.value AS now_ms FROM metrics m
                WHERE m.series_id = x.id AND m.value IS NOT NULL AND m.at > now() - interval '10 minutes'
                ORDER BY m.at DESC LIMIT 1) t ON true
           LEFT JOIN LATERAL (SELECT percentile_cont(0.5) WITHIN GROUP (ORDER BY m.avg) AS usual_ms
                FROM metrics_1h m WHERE m.series_id = x.id AND m.bucket > now() - interval '7 days') u ON true
           ORDER BY a.host_id, a.service"#,
        hosts
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// The state of a check, as far as the verdict needs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckState {
    /// Its host.
    pub host_id: i64,
    /// `services.kind`; the check mode of the host for its own check.
    pub kind: String,
    /// The latest state; `None` before the first.
    pub state: Option<String>,
    /// `soft` or `hard`.
    pub state_type: Option<String>,
}

/// The states of all outside services' checks that are turned on, by host.
/// Every count of problems asks for this, so it reads no measurements.
pub async fn states(conn: &mut PgConnection) -> Result<Vec<CheckState>, StoreError> {
    Ok(sqlx::query_as!(
        CheckState,
        r#"WITH on_now AS (
               SELECT h.id, h.check_mode FROM outside_services o JOIN hosts h ON h.id = o.host_id
               WHERE h.state = 'enabled'), all_checks AS (
               SELECT s.host_id, s.name AS service, s.kind FROM services s JOIN on_now h ON h.id = s.host_id
               WHERE s.state = 'enabled'
               UNION ALL
               SELECT h.id, '', h.check_mode FROM on_now h WHERE h.check_mode <> 'none')
           SELECT a.host_id AS "host_id!", a.kind AS "kind!", nullif(cs.state, 'PENDING') AS "state?",
                  cs.state_type AS "state_type?"
           FROM all_checks a
           LEFT JOIN check_status cs ON cs.host_id = a.host_id AND cs.service = a.service
           ORDER BY a.host_id"#
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// The hosts that are outside services.
pub async fn hosts(conn: &mut PgConnection) -> Result<Vec<i64>, StoreError> {
    Ok(
        sqlx::query_scalar!("SELECT host_id FROM outside_services ORDER BY host_id")
            .fetch_all(&mut *conn)
            .await?,
    )
}

/// A confirmed change of a check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Changed {
    /// Its host.
    pub host_id: i64,
    /// Its service; `''` for the host's own check.
    pub service: String,
    /// When (Unix seconds).
    pub at: i64,
    /// What it became.
    pub state: String,
}

/// The confirmed changes of these hosts' checks since a moment, the oldest
/// first, and for each check the last one before that.
pub async fn changes(conn: &mut PgConnection, hosts: &[i64], since: i64) -> Result<Vec<Changed>, StoreError> {
    Ok(sqlx::query_as!(
        Changed,
        r#"SELECT host_id AS "host_id!", service AS "service!", extract(epoch FROM at)::BIGINT AS "at!",
                  state AS "state!"
           FROM (SELECT id, host_id, service, at, state FROM state_changes
                 WHERE host_id = ANY($1) AND state_type = 'hard' AND at >= to_timestamp($2::BIGINT)
                 UNION ALL
                 (SELECT DISTINCT ON (host_id, service) id, host_id, service, at, state FROM state_changes
                  WHERE host_id = ANY($1) AND state_type = 'hard' AND at < to_timestamp($2::BIGINT)
                  ORDER BY host_id, service, id DESC)) c
           ORDER BY id"#,
        hosts,
        since
    )
    .fetch_all(&mut *conn)
    .await?)
}
