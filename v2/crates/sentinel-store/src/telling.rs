//! Who is told, and when: the one place where a problem becomes something
//! people hear about (`problems.announced`). The engine and the triggers
//! only open problems, held back; [`settle`] lets them go. Developer notes:
//! `v2/docs/dev/one-outage-one-alert.md`.

use sqlx::PgConnection;

use crate::StoreError;

/// The longest a problem waits for a newer check of what it depends on
/// (seconds). Rather a needless alert than none.
pub const WAIT_AT_MOST: i64 = 300;

/// Works out what causes the open problems (of one host, or all), and lets
/// go of those that people should hear of now. Returns them.
///
/// A problem is held back while
/// - its host or service is in downtime (#23), or it flaps;
/// - alerts are off for its host;
/// - it is a symptom: its host is down, or cut off by hosts above it, or a
///   service it depends on is critical;
/// - what it depends on was not checked since it began (its host and
///   the services it depends on, or for a host down one of its parents), or that is just failing itself. The
///   answer comes within seconds, as [`waiting`] is checked at once; after
///   [`WAIT_AT_MOST`] people are told anyway.
pub async fn settle(conn: &mut PgConnection, host: Option<i64>, now: i64) -> Result<Vec<i64>, StoreError> {
    // Rows someone else is working on are left for the next time.
    sqlx::query!(
        "UPDATE problems p SET root_id = r.root,
                root_over_at = CASE WHEN r.root IS NULL THEN to_timestamp($2::BIGINT) ELSE p.root_over_at END
         FROM (SELECT o.id, nullif(cause_of(o.host_id, o.service), o.id) AS root FROM problems o
               WHERE o.closed_at IS NULL AND ($1::bigint IS NULL OR o.host_id = $1)
               ORDER BY o.id FOR UPDATE OF o SKIP LOCKED) r
         WHERE p.id = r.id AND p.root_id IS DISTINCT FROM r.root",
        host,
        now
    )
    .execute(&mut *conn)
    .await?;
    Ok(sqlx::query_scalar!(
        r#"UPDATE problems SET announced = true, held = false WHERE id IN (
               SELECT p.id FROM problems_held p
               WHERE ($1::bigint IS NULL OR p.host_id = $1)
                 AND downtime_at(p.host_id, p.service, to_timestamp($2::BIGINT)) IS NULL
                 AND (NOT p.waits OR to_timestamp($2::BIGINT) >= p.held_from + make_interval(secs => $3)))
           RETURNING id"#,
        host,
        now,
        WAIT_AT_MOST as f64
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Hosts to check now, because a problem waits for their answer.
pub async fn waiting(conn: &mut PgConnection, now: i64) -> Result<Vec<i64>, StoreError> {
    Ok(sqlx::query_scalar!(
        r#"WITH w AS (
               SELECT host_id, service, service = '' AND trigger = '' AS own FROM problems_held
               WHERE waits AND downtime_at(host_id, service, to_timestamp($1::BIGINT)) IS NULL
           )
           SELECT host_id AS "id!" FROM w
           UNION
           SELECT s.parent_id FROM w JOIN host_parent_states s ON w.own AND s.host_id = w.host_id
           UNION
           SELECT s.on_host_id FROM w JOIN service_dependency_states s
             ON s.host_id = w.host_id AND s.service = w.service"#,
        now
    )
    .fetch_all(&mut *conn)
    .await?)
}
