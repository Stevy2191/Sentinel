//! Triggers (migration 0023): conditions over metrics on a host, and what
//! the evaluator found last. Developer notes: `v2/docs/dev/triggers.md`.

use serde_json::Value;
use sqlx::PgConnection;

use crate::StoreError;

/// The unique index behind "this host already has a trigger by that name".
pub const NAME_TAKEN: &str = "triggers_host_name";

/// A trigger row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trigger {
    /// Id.
    pub id: i64,
    /// Host.
    pub host_id: i64,
    /// The service it is shown under; `""` = the host.
    pub service: String,
    /// Name, unique on the host (any case).
    pub name: String,
    /// When true, a problem opens.
    pub expression: String,
    /// When true, the problem closes; `None` = when `expression` is false.
    pub recovery: Option<String>,
    /// Severity of its problem.
    pub severity: String,
    /// Evaluated or not.
    pub enabled: bool,
    /// Its problem may be closed by hand.
    pub manual_close: bool,
}

/// The editable fields.
#[derive(Debug, Clone, Copy)]
pub struct TriggerFields<'a> {
    /// Service (`""` = the host).
    pub service: &'a str,
    /// Name.
    pub name: &'a str,
    /// Expression.
    pub expression: &'a str,
    /// Recovery expression.
    pub recovery: Option<&'a str>,
    /// Severity.
    pub severity: &'a str,
    /// Enabled.
    pub enabled: bool,
    /// Its problem may be closed by hand.
    pub manual_close: bool,
}

/// Adds a trigger. A duplicate name is a unique violation on [`NAME_TAKEN`].
pub async fn insert(conn: &mut PgConnection, host_id: i64, f: &TriggerFields<'_>) -> Result<i64, StoreError> {
    Ok(sqlx::query_scalar!(
        "INSERT INTO triggers (host_id, service, name, expression, recovery, severity, enabled, manual_close)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8) RETURNING id",
        host_id,
        f.service,
        f.name,
        f.expression,
        f.recovery,
        f.severity,
        f.enabled,
        f.manual_close
    )
    .fetch_one(&mut *conn)
    .await?)
}

/// Changes a trigger. A duplicate name is a unique violation on [`NAME_TAKEN`].
pub async fn update(conn: &mut PgConnection, id: i64, f: &TriggerFields<'_>) -> Result<bool, StoreError> {
    let done = sqlx::query!(
        "UPDATE triggers SET service = $2, name = $3, expression = $4, recovery = $5, severity = $6,
                enabled = $7, manual_close = $8, updated_at = now()
         WHERE id = $1",
        id,
        f.service,
        f.name,
        f.expression,
        f.recovery,
        f.severity,
        f.enabled,
        f.manual_close
    )
    .execute(&mut *conn)
    .await?;
    Ok(done.rows_affected() == 1)
}

/// One trigger; `lock` takes a row lock until the transaction ends.
pub async fn get(conn: &mut PgConnection, id: i64, lock: bool) -> Result<Option<Trigger>, StoreError> {
    let row = if lock {
        sqlx::query_as!(
            Trigger,
            "SELECT id, host_id, service, name, expression, recovery, severity, enabled, manual_close
             FROM triggers WHERE id = $1 FOR UPDATE",
            id
        )
        .fetch_optional(&mut *conn)
        .await?
    } else {
        sqlx::query_as!(
            Trigger,
            "SELECT id, host_id, service, name, expression, recovery, severity, enabled, manual_close
             FROM triggers WHERE id = $1",
            id
        )
        .fetch_optional(&mut *conn)
        .await?
    };
    Ok(row)
}

/// A host's triggers, by name.
pub async fn for_host(conn: &mut PgConnection, host_id: i64) -> Result<Vec<Trigger>, StoreError> {
    Ok(sqlx::query_as!(
        Trigger,
        "SELECT id, host_id, service, name, expression, recovery, severity, enabled, manual_close
         FROM triggers WHERE host_id = $1 ORDER BY lower(name)",
        host_id
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Removes a trigger.
pub async fn delete(conn: &mut PgConnection, id: i64) -> Result<bool, StoreError> {
    let done = sqlx::query!("DELETE FROM triggers WHERE id = $1", id)
        .execute(&mut *conn)
        .await?;
    Ok(done.rows_affected() == 1)
}

/// Removes the triggers shown under a service (it is being removed).
pub async fn delete_for_service(
    conn: &mut PgConnection,
    host_id: i64,
    service: &str,
) -> Result<u64, StoreError> {
    let done = sqlx::query!(
        "DELETE FROM triggers WHERE host_id = $1 AND service = $2 AND service <> ''",
        host_id,
        service
    )
    .execute(&mut *conn)
    .await?;
    Ok(done.rows_affected())
}

/// Moves a trigger's problems to its new name (they are keyed by name).
pub async fn rename_problems(
    conn: &mut PgConnection,
    host_id: i64,
    service: &str,
    from: &str,
    to: &str,
) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE problems SET trigger = $4 WHERE host_id = $1 AND service = $2 AND trigger = $3",
        host_id,
        service,
        from,
        to
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// The trigger's evaluation state.
#[derive(Debug, Clone, PartialEq)]
pub struct TriggerState {
    /// Its problem is open.
    pub firing: bool,
    /// The last evaluation could not tell (no data).
    pub unknown: bool,
    /// Firing or not since (Unix seconds).
    pub since: Option<i64>,
    /// Last evaluated (Unix seconds).
    pub last_eval: i64,
    /// What it said.
    pub output: String,
    /// Each call's value: `[{call, value}]`.
    pub calls: Value,
    /// Its problem was closed by hand while it was still true: no new one
    /// until it was false once.
    pub dismissed: bool,
}

/// A trigger's state; `None` before its first evaluation.
pub async fn state(conn: &mut PgConnection, trigger_id: i64) -> Result<Option<TriggerState>, StoreError> {
    Ok(sqlx::query_as!(
        TriggerState,
        r#"SELECT firing, unknown, extract(epoch FROM since)::BIGINT AS since,
                  extract(epoch FROM last_eval)::BIGINT AS "last_eval!", output, calls, dismissed
           FROM trigger_state WHERE trigger_id = $1"#,
        trigger_id
    )
    .fetch_optional(&mut *conn)
    .await?)
}

/// Saves a trigger's state.
pub async fn save_state(
    conn: &mut PgConnection,
    trigger_id: i64,
    s: &TriggerState,
) -> Result<(), StoreError> {
    sqlx::query!(
        "INSERT INTO trigger_state (trigger_id, firing, unknown, since, last_eval, output, calls,
                                    dismissed)
         VALUES ($1, $2, $3, to_timestamp($4::BIGINT), to_timestamp($5::BIGINT), $6, $7, $8)
         ON CONFLICT (trigger_id) DO UPDATE SET firing = EXCLUDED.firing, unknown = EXCLUDED.unknown,
             since = EXCLUDED.since, last_eval = EXCLUDED.last_eval, output = EXCLUDED.output,
             calls = EXCLUDED.calls, dismissed = EXCLUDED.dismissed",
        trigger_id,
        s.firing,
        s.unknown,
        s.since,
        s.last_eval,
        s.output,
        s.calls,
        s.dismissed
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Its problem was closed by hand: no new one until it was false once.
pub async fn dismiss(conn: &mut PgConnection, trigger_id: i64) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE trigger_state SET dismissed = true, firing = false, since = now() WHERE trigger_id = $1",
        trigger_id
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Forgets a trigger's state (it changed or was turned off).
pub async fn clear_state(conn: &mut PgConnection, trigger_id: i64) -> Result<(), StoreError> {
    sqlx::query!("DELETE FROM trigger_state WHERE trigger_id = $1", trigger_id)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// An enabled trigger to evaluate, on an enabled host (and service).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Due {
    /// The trigger.
    pub trigger: Trigger,
    /// Its host's name (for messages).
    pub host_name: String,
}

/// Enabled triggers on enabled hosts whose service (if any) is enabled.
pub async fn due(conn: &mut PgConnection) -> Result<Vec<Due>, StoreError> {
    Ok(sqlx::query!(
        r#"SELECT t.id, t.host_id, t.service, t.name, t.expression, t.recovery, t.severity, t.enabled, t.manual_close,
                  h.name AS host_name
           FROM triggers t JOIN hosts h ON h.id = t.host_id
           WHERE t.enabled AND h.state = 'enabled'
             AND (t.service = '' OR EXISTS (
                   SELECT 1 FROM services s WHERE s.host_id = t.host_id AND s.name = t.service
                                              AND s.state = 'enabled'))
           ORDER BY t.id"#
    )
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .map(|r| Due {
        trigger: Trigger {
            id: r.id,
            host_id: r.host_id,
            service: r.service,
            name: r.name,
            expression: r.expression,
            recovery: r.recovery,
            severity: r.severity,
            enabled: r.enabled,
            manual_close: r.manual_close,
        },
        host_name: r.host_name,
    })
    .collect())
}

/// A number series a trigger can read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeriesName {
    /// Series id.
    pub id: i64,
    /// Host.
    pub host_id: i64,
    /// Service (`""` = the host check).
    pub service: String,
    /// Metric.
    pub metric: String,
    /// Instance.
    pub instance: String,
}

/// The number series (gauges and counters) of some hosts.
pub async fn series_of(conn: &mut PgConnection, host_ids: &[i64]) -> Result<Vec<SeriesName>, StoreError> {
    Ok(sqlx::query_as!(
        SeriesName,
        "SELECT s.id, s.host_id, s.service, s.metric, s.instance FROM series s
         JOIN hosts h ON h.id = s.host_id
         WHERE s.host_id = ANY($1) AND s.kind <> 'text'
           AND NOT (s.service = '' AND h.check_mode = 'none')
         ORDER BY s.id",
        host_ids
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Host ids by name (any case), for metrics of other hosts.
pub async fn host_ids(conn: &mut PgConnection, names: &[String]) -> Result<Vec<(String, i64)>, StoreError> {
    let lower: Vec<String> = names.iter().map(|n| n.to_lowercase()).collect();
    Ok(sqlx::query!(
        "SELECT lower(name) AS \"name!\", id FROM hosts WHERE lower(name) = ANY($1)",
        &lower
    )
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .map(|r| (r.name, r.id))
    .collect())
}

/// A series' number points: everything from `from` (Unix seconds) to
/// `to`, plus at least the last `last_n` before `to`; oldest first.
pub async fn samples(
    conn: &mut PgConnection,
    series_id: i64,
    from: i64,
    to: i64,
    last_n: i64,
) -> Result<Vec<(i64, f64)>, StoreError> {
    let mut rows: Vec<(i64, f64)> = sqlx::query!(
        r#"SELECT extract(epoch FROM at)::BIGINT AS "at!", value AS "value!" FROM metrics
           WHERE series_id = $1 AND value IS NOT NULL
             AND at > to_timestamp($2::BIGINT) AND at <= to_timestamp($3::BIGINT)
           ORDER BY at"#,
        series_id,
        from,
        to
    )
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .map(|r| (r.at, r.value))
    .collect();
    if last_n > 0 && i64::try_from(rows.len()).unwrap_or(i64::MAX) < last_n {
        let older: Vec<(i64, f64)> = sqlx::query!(
            r#"SELECT extract(epoch FROM at)::BIGINT AS "at!", value AS "value!" FROM metrics
               WHERE series_id = $1 AND value IS NOT NULL AND at <= to_timestamp($2::BIGINT)
               ORDER BY at DESC LIMIT $3"#,
            series_id,
            to,
            last_n
        )
        .fetch_all(&mut *conn)
        .await?
        .into_iter()
        .map(|r| (r.at, r.value))
        .collect();
        let first = rows.first().map_or(i64::MAX, |r| r.0);
        let mut extra: Vec<(i64, f64)> = older.into_iter().filter(|r| r.0 < first).collect();
        extra.reverse();
        extra.extend(rows);
        rows = extra;
    }
    Ok(rows)
}
