//! Webhooks out (migration 0049): who gets which events, and the outbox.
//! The database queues a delivery in the same transaction as the event;
//! the server fills in the body and sends it. Developer notes:
//! `v2/docs/dev/webhooks.md`.

use serde_json::Value;
use sqlx::PgConnection;

use crate::StoreError;

/// The unique index on names.
pub const NAME_TAKEN: &str = "webhooks_name";

/// A webhook.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Webhook {
    /// Id.
    pub id: i64,
    /// Name.
    pub name: String,
    /// It is in use.
    pub enabled: bool,
    /// Events it gets.
    pub events: Vec<String>,
    /// Least severity, for events of problems.
    pub min_severity: String,
    /// Address, headers and key, sealed.
    pub secrets: Option<Vec<u8>>,
    /// Nothing is sent until then (Unix seconds).
    pub paused_until: Option<i64>,
}

/// What people set, without the secrets.
#[derive(Debug, Clone, Copy)]
pub struct Fields<'a> {
    /// Name.
    pub name: &'a str,
    /// It is in use.
    pub enabled: bool,
    /// Events it gets.
    pub events: &'a [String],
    /// Least severity.
    pub min_severity: &'a str,
}

/// Every webhook, by name.
pub async fn list(conn: &mut PgConnection) -> Result<Vec<Webhook>, StoreError> {
    Ok(sqlx::query_as!(
        Webhook,
        "SELECT id, name, enabled, events, min_severity, secrets,
                extract(epoch FROM CASE WHEN paused_until > now() THEN paused_until END)::BIGINT AS paused_until
         FROM webhooks ORDER BY lower(name)"
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Makes one, without its secrets; returns its id.
pub async fn insert(conn: &mut PgConnection, f: &Fields<'_>) -> Result<i64, StoreError> {
    Ok(sqlx::query_scalar!(
        "INSERT INTO webhooks (name, enabled, events, min_severity) VALUES ($1, $2, $3, $4) RETURNING id",
        f.name,
        f.enabled,
        f.events,
        f.min_severity
    )
    .fetch_one(&mut *conn)
    .await?)
}

/// Changes one, but not its secrets, and lets it try again at once. One
/// that is turned off drops what it still had to send.
pub async fn update(conn: &mut PgConnection, id: i64, f: &Fields<'_>) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE webhooks SET name = $2, enabled = $3, events = $4, min_severity = $5, paused_until = NULL,
                updated_at = now()
         WHERE id = $1",
        id,
        f.name,
        f.enabled,
        f.events,
        f.min_severity
    )
    .execute(&mut *conn)
    .await?;
    if !f.enabled {
        sqlx::query!(
            "UPDATE webhook_deliveries SET state = 'canceled', finished_at = now(),
                    answer = 'The webhook was turned off.'
             WHERE webhook_id = $1 AND state = 'queued'",
            id
        )
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

/// Replaces the sealed secrets.
pub async fn set_secrets(conn: &mut PgConnection, id: i64, sealed: &[u8]) -> Result<(), StoreError> {
    sqlx::query!("UPDATE webhooks SET secrets = $2 WHERE id = $1", id, sealed)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// Deletes one, with its log.
pub async fn delete(conn: &mut PgConnection, id: i64) -> Result<(), StoreError> {
    sqlx::query!("DELETE FROM webhooks WHERE id = $1", id)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// Why nothing got through lately: the last answer, unless something was
/// delivered since.
pub async fn last_error(conn: &mut PgConnection, id: i64) -> Result<Option<String>, StoreError> {
    Ok(sqlx::query_scalar!(
        "SELECT CASE WHEN state <> 'sent' THEN answer END FROM webhook_deliveries
         WHERE webhook_id = $1 AND answer IS NOT NULL AND state <> 'canceled'
           AND created_at > now() - interval '7 days'
         ORDER BY coalesce(finished_at, now()) DESC, attempts DESC, id DESC LIMIT 1",
        id
    )
    .fetch_optional(&mut *conn)
    .await?
    .flatten())
}

/// Queues a test with this body; returns the delivery's id.
pub async fn queue_test(conn: &mut PgConnection, webhook_id: i64, body: &str) -> Result<i64, StoreError> {
    sqlx::query!(
        "UPDATE webhooks SET paused_until = NULL WHERE id = $1",
        webhook_id
    )
    .execute(&mut *conn)
    .await?;
    Ok(sqlx::query_scalar!(
        "INSERT INTO webhook_deliveries (webhook_id, event, body) VALUES ($1, 'test', $2) RETURNING id",
        webhook_id,
        body
    )
    .fetch_one(&mut *conn)
    .await?)
}

/// Tests asked for in the last minute.
pub async fn tests_lately(conn: &mut PgConnection, webhook_id: i64) -> Result<i64, StoreError> {
    Ok(sqlx::query_scalar!(
        r#"SELECT count(*) AS "n!" FROM webhook_deliveries
           WHERE webhook_id = $1 AND event = 'test' AND created_at > now() - interval '1 minute'"#,
        webhook_id
    )
    .fetch_one(&mut *conn)
    .await?)
}

/// A delivery in the log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Logged {
    /// Id.
    pub id: i64,
    /// When it happened (RFC 3339).
    pub at: String,
    /// Event.
    pub event: String,
    /// Its problem.
    pub problem_id: Option<i64>,
    /// `queued`, `sending`, `sent`, `failed` or `canceled`.
    pub state: String,
    /// Tries so far.
    pub attempts: i32,
    /// HTTP status of the last one.
    pub status: Option<i32>,
    /// What the other side said, or what went wrong.
    pub answer: Option<String>,
    /// What was sent.
    pub body: Option<String>,
    /// The next try (RFC 3339), while it waits.
    pub next_try: Option<String>,
}

/// The newest deliveries of a webhook, before this id.
pub async fn log(
    conn: &mut PgConnection,
    webhook_id: i64,
    before: Option<i64>,
    failed: bool,
    limit: i64,
) -> Result<Vec<Logged>, StoreError> {
    Ok(sqlx::query_as!(
        Logged,
        r#"SELECT id, to_char(created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS "at!", event,
                  problem_id, state, attempts, status, answer, body,
                  CASE WHEN state = 'queued'
                       THEN to_char(due_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') END AS next_try
           FROM webhook_deliveries
           WHERE webhook_id = $1 AND ($2::BIGINT IS NULL OR id < $2) AND (NOT $3 OR state = 'failed')
           ORDER BY id DESC LIMIT $4"#,
        webhook_id,
        before,
        failed,
        limit
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Sends a finished delivery once more; false when there is none like it.
pub async fn resend(conn: &mut PgConnection, webhook_id: i64, id: i64) -> Result<bool, StoreError> {
    let done = sqlx::query!(
        "UPDATE webhook_deliveries SET state = 'queued', attempts = 0, due_at = now(), finished_at = NULL,
                give_up_at = now() + interval '1 day'
         WHERE id = $2 AND webhook_id = $1 AND state IN ('sent', 'failed', 'canceled')",
        webhook_id,
        id
    )
    .execute(&mut *conn)
    .await?;
    Ok(done.rows_affected() > 0)
}

/// Webhooks with something to send now, without the ones named.
pub async fn waiting(conn: &mut PgConnection, busy: &[i64]) -> Result<Vec<i64>, StoreError> {
    Ok(sqlx::query_scalar!(
        "SELECT w.id FROM webhooks w
         WHERE w.id <> ALL ($1) AND (w.paused_until IS NULL OR w.paused_until <= now())
           AND EXISTS (SELECT 1 FROM webhook_deliveries d
                       WHERE d.webhook_id = w.id AND d.state IN ('queued', 'sending') AND d.due_at <= now())",
        busy
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// A delivery to send now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outgoing {
    /// Id.
    pub id: i64,
    /// Event.
    pub event: String,
    /// The row that says what happened.
    pub source_id: Option<i64>,
    /// Its problem.
    pub problem_id: Option<i64>,
    /// The body, once it is written.
    pub body: Option<String>,
    /// How many tries, with this one.
    pub attempts: i32,
}

/// Takes the oldest deliveries of a webhook that are due, for `lease`
/// seconds. Those that waited for a day are given up.
pub async fn claim(
    conn: &mut PgConnection,
    webhook_id: i64,
    limit: i64,
    lease: i32,
) -> Result<Vec<Outgoing>, StoreError> {
    sqlx::query!(
        "UPDATE webhook_deliveries SET state = 'failed', finished_at = now(),
                answer = coalesce(answer, 'It could not be sent within a day.')
         WHERE webhook_id = $1 AND state IN ('queued', 'sending') AND due_at <= now() AND give_up_at <= now()",
        webhook_id
    )
    .execute(&mut *conn)
    .await?;
    let mut rows = sqlx::query_as!(
        Outgoing,
        "UPDATE webhook_deliveries SET state = 'sending', attempts = attempts + 1,
                due_at = now() + make_interval(secs => $3)
         WHERE id IN (SELECT id FROM webhook_deliveries
                      WHERE webhook_id = $1 AND state IN ('queued', 'sending') AND due_at <= now()
                      ORDER BY id LIMIT $2 FOR UPDATE SKIP LOCKED)
         RETURNING id, event, source_id, problem_id, body, attempts",
        webhook_id,
        limit,
        f64::from(lease)
    )
    .fetch_all(&mut *conn)
    .await?;
    rows.sort_by_key(|r| r.id);
    Ok(rows)
}

/// Keeps the body, so that every try sends the same.
pub async fn set_body(conn: &mut PgConnection, id: i64, body: &str) -> Result<(), StoreError> {
    sqlx::query!("UPDATE webhook_deliveries SET body = $2 WHERE id = $1", id, body)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// What came of a try.
#[derive(Debug, Clone, Copy)]
pub struct Tried<'a> {
    /// It got there.
    pub ok: bool,
    /// HTTP status.
    pub status: Option<i32>,
    /// What the other side said, or what went wrong.
    pub answer: &'a str,
    /// Seconds until the next try; `None`: there is none.
    pub retry_in: Option<i32>,
}

/// Notes what came of a try.
pub async fn tried(conn: &mut PgConnection, id: i64, t: &Tried<'_>) -> Result<(), StoreError> {
    let state = match (t.ok, t.retry_in) {
        (true, _) => "sent",
        (false, Some(_)) => "queued",
        (false, None) => "failed",
    };
    sqlx::query!(
        "UPDATE webhook_deliveries SET state = $2, status = $3, answer = $4,
                due_at = now() + make_interval(secs => $5),
                finished_at = CASE WHEN $2 = 'queued' THEN NULL ELSE now() END
         WHERE id = $1",
        id,
        state,
        t.status,
        t.answer,
        f64::from(t.retry_in.unwrap_or(0))
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// The other side cannot be reached: nothing goes there for a while, and
/// these, which were taken but not tried, wait too.
pub async fn hold(
    conn: &mut PgConnection,
    webhook_id: i64,
    seconds: i32,
    untried: &[i64],
) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE webhooks SET paused_until = now() + make_interval(secs => $2) WHERE id = $1",
        webhook_id,
        f64::from(seconds)
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!(
        "UPDATE webhook_deliveries SET state = 'queued', attempts = attempts - 1, due_at = now()
         WHERE id = ANY ($1) AND state = 'sending'",
        untried
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Something that happened to a problem.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProblemEvent {
    /// When (Unix seconds).
    pub at: i64,
    /// Who did it; `None`: Sentinel.
    pub actor: Option<String>,
    /// What the check said, or what the person wrote.
    pub text: String,
    /// More, by kind.
    pub detail: Value,
    /// Who acknowledged the problem.
    pub acked_by: Option<String>,
    /// Its ticket.
    pub ticket: Option<String>,
    /// Where that is.
    pub ticket_url: Option<String>,
}

/// One event of a problem; `None` when it is gone.
pub async fn problem_event(conn: &mut PgConnection, id: i64) -> Result<Option<ProblemEvent>, StoreError> {
    Ok(sqlx::query_as!(
        ProblemEvent,
        r#"SELECT extract(epoch FROM e.at)::BIGINT AS "at!", e.actor, e.text, e.detail, p.acked_by, p.ticket,
                  p.ticket_url
           FROM problem_events e JOIN problems p ON p.id = e.problem_id WHERE e.id = $1"#,
        id
    )
    .fetch_optional(&mut *conn)
    .await?)
}

/// A change of the configuration. Secrets are not in it.
#[derive(Debug, Clone, PartialEq)]
pub struct ConfigChange {
    /// When (Unix seconds).
    pub at: i64,
    /// Who.
    pub actor: String,
    /// `user`, `token` or `system`.
    pub actor_kind: String,
    /// Kind of object.
    pub object_type: String,
    /// Its id.
    pub object_id: String,
    /// Its name.
    pub name: Option<String>,
    /// `[{"path", "before", "after"}]`.
    pub diff: Value,
}

/// One change; `None` when it is gone.
pub async fn config_change(conn: &mut PgConnection, id: i64) -> Result<Option<ConfigChange>, StoreError> {
    Ok(sqlx::query_as!(
        ConfigChange,
        r#"SELECT extract(epoch FROM at)::BIGINT AS "at!", actor_name AS actor, actor_kind::text AS "actor_kind!",
                  object_type, object_id,
                  coalesce(after ->> 'name', before ->> 'name', after ->> 'username', before ->> 'username') AS name,
                  coalesce(diff, '[]') AS "diff!"
           FROM config_changes WHERE id = $1"#,
        id
    )
    .fetch_optional(&mut *conn)
    .await?)
}

/// Removes deliveries older than this many days that are not waiting.
pub async fn purge(conn: &mut PgConnection, days: i32) -> Result<u64, StoreError> {
    let done = sqlx::query!(
        "DELETE FROM webhook_deliveries WHERE created_at < now() - make_interval(days => $1)
         AND state NOT IN ('queued', 'sending')",
        days
    )
    .execute(&mut *conn)
    .await?;
    Ok(done.rows_affected())
}
