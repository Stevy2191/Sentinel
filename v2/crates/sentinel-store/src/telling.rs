//! Who is told, and when: the one place where a problem becomes something
//! people hear about (`problems.announced`). The engine and the triggers
//! only open problems, held back; [`settle`] and [`settle_checks`] let them go. Developer notes:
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
    settle_of(conn, host, None, now).await
}

/// [`settle`] after these checks of one host were judged ("" is the host
/// check). It looks at what they can change: their own problems and those
/// of the host's services that depend on them, or everything of the host
/// after its host check. All else follows with the next [`settle`] for all.
///
/// This runs after every single check, and mostly there is nothing to do,
/// so a quick look comes first. A server with 67 failing checks would
/// otherwise have all 67 looked at for each of its results.
pub async fn settle_checks(
    conn: &mut PgConnection,
    host: i64,
    checks: &[&str],
    now: i64,
) -> Result<Vec<i64>, StoreError> {
    if checks.is_empty() || !any_open(conn, host).await? {
        return Ok(Vec::new());
    }
    if checks.contains(&"") {
        return settle_of(conn, Some(host), None, now).await;
    }
    let mut services: Vec<String> = checks.iter().map(|&s| s.to_owned()).collect();
    services.extend(
        sqlx::query_scalar!(
            "SELECT s.name FROM service_links l JOIN services s ON s.id = l.service_id
             WHERE l.depends_on_id = ANY(ARRAY(SELECT d.id FROM services d
                                               WHERE d.host_id = $1 AND d.name = ANY($2)))
               AND s.host_id = $1",
            host,
            &services
        )
        .fetch_all(&mut *conn)
        .await?,
    );
    settle_of(conn, Some(host), Some(&services), now).await
}

async fn settle_of(
    conn: &mut PgConnection,
    host: Option<i64>,
    services: Option<&[String]>,
    now: i64,
) -> Result<Vec<i64>, StoreError> {
    // Rows someone else is working on are left for the next time.
    sqlx::query!(
        "UPDATE problems p SET root_id = r.root,
                root_over_at = CASE WHEN r.root IS NULL THEN to_timestamp($2::BIGINT) ELSE p.root_over_at END
         FROM (SELECT o.id, nullif(cause_of(o.host_id, o.service), o.id) AS root FROM problems o
               WHERE o.closed_at IS NULL AND ($1::bigint IS NULL OR o.host_id = $1)
                 AND ($3::text[] IS NULL OR o.service = ANY($3))
               ORDER BY o.id FOR UPDATE OF o SKIP LOCKED) r
         WHERE p.id = r.id AND p.root_id IS DISTINCT FROM r.root",
        host,
        now,
        services
    )
    .execute(&mut *conn)
    .await?;
    if !any_held(conn, host, services).await? {
        return Ok(Vec::new());
    }
    // One plan for all hosts, made once per connection. Left alone,
    // PostgreSQL makes a new one each time, which takes many times longer
    // than running it (7 ms, too long for hundreds of checks a second).
    sqlx::query!("SET LOCAL plan_cache_mode = force_generic_plan")
        .execute(&mut *conn)
        .await?;
    let told = sqlx::query_scalar!(
        r#"UPDATE problems SET announced = true, held = false WHERE id IN (
               SELECT p.id FROM problems_held p
               WHERE ($1::bigint IS NULL OR p.host_id = $1)
                 AND ($4::text[] IS NULL OR p.service = ANY($4))
                 AND downtime_at(p.host_id, p.service, to_timestamp($2::BIGINT)) IS NULL
                 AND (NOT p.waits OR to_timestamp($2::BIGINT) >= p.held_from + make_interval(secs => $3)))
           RETURNING id"#,
        host,
        now,
        WAIT_AT_MOST as f64,
        services
    )
    .fetch_all(&mut *conn)
    .await?;
    sqlx::query!("SET LOCAL plan_cache_mode TO DEFAULT")
        .execute(&mut *conn)
        .await?;
    Ok(told)
}

/// Whether the host has an open problem.
async fn any_open(conn: &mut PgConnection, host: i64) -> Result<bool, StoreError> {
    Ok(sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM problems WHERE closed_at IS NULL AND host_id = $1) AS "any!""#,
        host
    )
    .fetch_one(&mut *conn)
    .await?)
}

/// Whether there is an open problem that may still be told: what
/// `problems_held` starts from.
async fn any_held(
    conn: &mut PgConnection,
    host: Option<i64>,
    services: Option<&[String]>,
) -> Result<bool, StoreError> {
    Ok(sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM problems
                          WHERE closed_at IS NULL AND held AND root_id IS NULL
                            AND ($1::bigint IS NULL OR host_id = $1)
                            AND ($2::text[] IS NULL OR service = ANY($2))) AS "any!""#,
        host,
        services
    )
    .fetch_one(&mut *conn)
    .await?)
}

/// Hosts to check now, because a problem waits for their answer.
pub async fn waiting(conn: &mut PgConnection, now: i64) -> Result<Vec<i64>, StoreError> {
    Ok(sqlx::query_scalar!(
        r#"WITH w AS (
               SELECT host_id, service, (service = '' AND trigger = '')
                      OR (SELECT check_mode = 'none' FROM hosts WHERE id = host_id) AS by_parents FROM problems_held
               WHERE waits AND downtime_at(host_id, service, to_timestamp($1::BIGINT)) IS NULL
           )
           SELECT host_id AS "id!" FROM w
           UNION
           SELECT s.parent_id FROM w JOIN host_parent_states s ON w.by_parents AND s.host_id = w.host_id
           UNION
           SELECT s.on_host_id FROM w JOIN service_dependency_states s
             ON s.host_id = w.host_id AND s.service = w.service"#,
        now
    )
    .fetch_all(&mut *conn)
    .await?)
}
