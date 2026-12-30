//! What happened to a host and its services: state changes (written by a
//! database trigger on `check_status`, migration 0026), problems open and
//! closed, and configuration changes. Developer notes:
//! `v2/docs/dev/host-pages.md`.

use serde_json::Value;
use sqlx::PgConnection;

use crate::StoreError;

/// A check changed state.
#[derive(Debug, Clone)]
pub struct StateChange {
    /// Id; higher is newer.
    pub id: i64,
    /// When (RFC 3339).
    pub at: String,
    /// The service's name; `""` for the host check.
    pub service: String,
    /// The service's id, if it still exists.
    pub service_id: Option<i64>,
    /// State before; `None` for the first result.
    pub old_state: Option<String>,
    /// New state.
    pub state: String,
    /// `soft` while it is retried, then `hard`.
    pub state_type: String,
    /// What the check said.
    pub output: String,
}

/// Which rows of a list: skip `offset`, then at most `limit`.
#[derive(Debug, Clone, Copy)]
pub struct Rows {
    /// Rows to return.
    pub limit: i64,
    /// Rows to skip.
    pub offset: i64,
}

/// A host's state changes, newest first, and how many there are in all.
/// `service`: only this check (`""` = the host check).
pub async fn state_changes(
    conn: &mut PgConnection,
    host_id: i64,
    service: Option<&str>,
    hard_only: bool,
    page: Rows,
) -> Result<(Vec<StateChange>, i64), StoreError> {
    let rows = sqlx::query_as!(
        StateChange,
        r#"SELECT c.id, to_char(c.at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS "at!",
                  c.service, s.id AS "service_id?", c.old_state, c.state, c.state_type, c.output
           FROM state_changes c
           LEFT JOIN services s ON s.host_id = c.host_id AND s.name = c.service
           WHERE c.host_id = $1
             AND ($2::TEXT IS NULL OR c.service = $2)
             AND (NOT $3 OR c.state_type = 'hard')
           ORDER BY c.id DESC LIMIT $4 OFFSET $5"#,
        host_id,
        service,
        hard_only,
        page.limit,
        page.offset
    )
    .fetch_all(&mut *conn)
    .await?;
    let total = sqlx::query_scalar!(
        r#"SELECT count(*) AS "n!" FROM state_changes
           WHERE host_id = $1
             AND ($2::TEXT IS NULL OR service = $2)
             AND (NOT $3 OR state_type = 'hard')"#,
        host_id,
        service,
        hard_only
    )
    .fetch_one(&mut *conn)
    .await?;
    Ok((rows, total))
}

/// Removes state changes older than `days`.
pub async fn purge_state_changes(conn: &mut PgConnection, days: i32) -> Result<u64, StoreError> {
    let done = sqlx::query!(
        "DELETE FROM state_changes WHERE at < now() - make_interval(days => $1)",
        days
    )
    .execute(&mut *conn)
    .await?;
    Ok(done.rows_affected())
}

/// A problem, for a history list.
#[derive(Debug, Clone)]
pub struct PastProblem {
    /// Id.
    pub id: i64,
    /// Service name; `""` for the host check.
    pub service: String,
    /// The service's id, if it still exists.
    pub service_id: Option<i64>,
    /// Trigger name; `""` for the check's own state.
    pub trigger: String,
    /// Severity.
    pub severity: String,
    /// Latest output.
    pub output: String,
    /// Opened (RFC 3339).
    pub opened_at: String,
    /// Closed (RFC 3339), if closed.
    pub closed_at: Option<String>,
    /// Why it closed.
    pub close_note: String,
    /// Times raised while open.
    pub times_fired: i32,
    /// The problem that causes it.
    pub root_id: Option<i64>,
}

/// A host's problems: open ones first, then closed ones, newest first; and
/// how many there are in all.
pub async fn problems(
    conn: &mut PgConnection,
    host_id: i64,
    service: Option<&str>,
    page: Rows,
) -> Result<(Vec<PastProblem>, i64), StoreError> {
    let rows = sqlx::query_as!(
        PastProblem,
        r#"SELECT p.id, p.service, s.id AS "service_id?", p.trigger, p.severity, p.output,
                  to_char(p.opened_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS "opened_at!",
                  to_char(p.closed_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS closed_at,
                  p.close_note, p.times_fired, p.root_id
           FROM problems p
           LEFT JOIN services s ON s.host_id = p.host_id AND s.name = p.service
           WHERE p.host_id = $1 AND ($2::TEXT IS NULL OR p.service = $2)
           ORDER BY (p.closed_at IS NULL) DESC, p.opened_at DESC, p.id DESC
           LIMIT $3 OFFSET $4"#,
        host_id,
        service,
        page.limit,
        page.offset
    )
    .fetch_all(&mut *conn)
    .await?;
    let total = sqlx::query_scalar!(
        r#"SELECT count(*) AS "n!" FROM problems
           WHERE host_id = $1 AND ($2::TEXT IS NULL OR service = $2)"#,
        host_id,
        service
    )
    .fetch_one(&mut *conn)
    .await?;
    Ok((rows, total))
}

/// A configuration change.
#[derive(Debug, Clone)]
pub struct ConfigChange {
    /// Id; higher is newer.
    pub id: i64,
    /// When (RFC 3339).
    pub at: String,
    /// Who.
    pub actor: String,
    /// `host`, `host_setting` or `service`.
    pub object_type: String,
    /// `create`, `update` or `delete`.
    pub action: String,
    /// The object's name: the service, or the setting's key.
    pub name: String,
    /// What changed: `[{path, before, after}]`, secrets hidden.
    pub diff: Value,
}

/// Changes to a host, its own settings and its services, newest first; and
/// how many there are in all.
pub async fn config_changes(
    conn: &mut PgConnection,
    host_id: i64,
    page: Rows,
) -> Result<(Vec<ConfigChange>, i64), StoreError> {
    let rows = sqlx::query_as!(
        ConfigChange,
        r#"SELECT c.id, to_char(c.at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS "at!",
                  c.actor_name AS actor, c.object_type, c.action,
                  COALESCE(c.after ->> 'name', c.before ->> 'name',
                           c.after ->> 'key', c.before ->> 'key', '') AS "name!",
                  c.diff
           FROM config_changes c
           WHERE ((c.object_type = 'host' AND c.object_id = $1::BIGINT::TEXT)
               OR (c.object_type IN ('host_setting', 'service')
                   AND COALESCE(c.after, c.before) ->> 'host_id' = $1::BIGINT::TEXT))
           ORDER BY c.id DESC LIMIT $2 OFFSET $3"#,
        host_id,
        page.limit,
        page.offset
    )
    .fetch_all(&mut *conn)
    .await?;
    let total = sqlx::query_scalar!(
        r#"SELECT count(*) AS "n!" FROM config_changes c
           WHERE ((c.object_type = 'host' AND c.object_id = $1::BIGINT::TEXT)
               OR (c.object_type IN ('host_setting', 'service')
                   AND COALESCE(c.after, c.before) ->> 'host_id' = $1::BIGINT::TEXT))"#,
        host_id
    )
    .fetch_one(&mut *conn)
    .await?;
    Ok((rows, total))
}

/// Something a host's checks have measured, for writing trigger
/// expressions.
#[derive(Debug, Clone)]
pub struct MeasuredMetric {
    /// The service's name; `""` for the host check.
    pub service: String,
    /// Metric, e.g. `rtt_avg`.
    pub metric: String,
    /// Which one, when there are several; often `""`.
    pub instance: String,
    /// Unit.
    pub unit: String,
}

/// What a host's checks measure, by service and name (at most `limit`).
pub async fn metrics_of(
    conn: &mut PgConnection,
    host_id: i64,
    limit: i64,
) -> Result<Vec<MeasuredMetric>, StoreError> {
    Ok(sqlx::query_as!(
        MeasuredMetric,
        "SELECT service, metric, instance, unit FROM series
         WHERE host_id = $1 ORDER BY service, metric, instance LIMIT $2",
        host_id,
        limit
    )
    .fetch_all(&mut *conn)
    .await?)
}
