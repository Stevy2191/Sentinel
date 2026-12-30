//! Changes that AI assistants propose, and what assistants did. What a
//! proposal does is the server's `assistants::proposals`.

use serde_json::Value;
use sqlx::PgConnection;

use crate::StoreError;

/// Days until nobody can say yes any more.
pub const DAYS_TO_DECIDE: i32 = 7;

/// A proposal.
#[derive(Debug, Clone, PartialEq)]
pub struct Proposal {
    /// Id.
    pub id: i64,
    /// Whom the assistant works for.
    pub user_id: i64,
    /// The assistant.
    pub app: String,
    /// What it is about.
    pub title: String,
    /// Why.
    pub why: String,
    /// What to do, sealed; gone once decided.
    pub steps: Option<String>,
    /// `waiting`, `running`, `done`, `failed`, `rejected` or `expired`.
    pub state: String,
    /// Since when (Unix seconds).
    pub created_at: i64,
    /// Until when somebody can say yes (Unix seconds).
    pub expires_at: i64,
    /// When it was decided (Unix seconds).
    pub decided_at: Option<i64>,
    /// What the person said with a no.
    pub answer: Option<String>,
    /// How each step went.
    pub outcome: Option<Value>,
}

/// A new one.
#[derive(Debug, Clone, Copy)]
pub struct NewProposal<'a> {
    /// Whom the assistant works for.
    pub user_id: i64,
    /// The assistant.
    pub app: &'a str,
    /// What it is about.
    pub title: &'a str,
    /// Why.
    pub why: &'a str,
    /// What to do, sealed.
    pub steps: &'a str,
}

/// One at a time adds for a person, until the end of the transaction.
/// Returns how many wait.
pub async fn lock_waiting(conn: &mut PgConnection, user_id: i64) -> Result<i64, StoreError> {
    sqlx::query!(
        "SELECT pg_advisory_xact_lock(hashtextextended('assistant_proposals', $1))",
        user_id
    )
    .execute(&mut *conn)
    .await?;
    Ok(sqlx::query_scalar!(
        r#"SELECT count(*) AS "n!" FROM assistant_proposals
           WHERE user_id = $1 AND state = 'waiting' AND expires_at > now()"#,
        user_id
    )
    .fetch_one(&mut *conn)
    .await?)
}

/// Adds one that waits.
pub async fn insert(conn: &mut PgConnection, new: &NewProposal<'_>) -> Result<i64, StoreError> {
    Ok(sqlx::query_scalar!(
        "INSERT INTO assistant_proposals (user_id, app, title, why, steps, expires_at)
         VALUES ($1, $2, $3, $4, $5, now() + make_interval(days => $6)) RETURNING id",
        new.user_id,
        new.app,
        new.title,
        new.why,
        new.steps,
        DAYS_TO_DECIDE
    )
    .fetch_one(&mut *conn)
    .await?)
}

/// A person's proposals, newest first: those that wait, or all.
pub async fn list(
    conn: &mut PgConnection,
    user_id: i64,
    waiting: bool,
    limit: i64,
) -> Result<Vec<Proposal>, StoreError> {
    Ok(sqlx::query_as!(
        Proposal,
        r#"SELECT id, user_id, app, title, why, steps, answer, outcome,
                  CASE WHEN state = 'waiting' AND expires_at <= now() THEN 'expired' ELSE state END AS "state!",
                  extract(epoch FROM created_at)::bigint AS "created_at!",
                  extract(epoch FROM expires_at)::bigint AS "expires_at!",
                  extract(epoch FROM decided_at)::bigint AS decided_at
           FROM assistant_proposals
           WHERE user_id = $1 AND (NOT $2 OR (state = 'waiting' AND expires_at > now()))
           ORDER BY id DESC LIMIT $3"#,
        user_id,
        waiting,
        limit
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// One of a person's proposals.
pub async fn get(conn: &mut PgConnection, user_id: i64, id: i64) -> Result<Option<Proposal>, StoreError> {
    Ok(sqlx::query_as!(
        Proposal,
        r#"SELECT id, user_id, app, title, why, steps, answer, outcome,
                  CASE WHEN state = 'waiting' AND expires_at <= now() THEN 'expired' ELSE state END AS "state!",
                  extract(epoch FROM created_at)::bigint AS "created_at!",
                  extract(epoch FROM expires_at)::bigint AS "expires_at!",
                  extract(epoch FROM decided_at)::bigint AS decided_at
           FROM assistant_proposals WHERE user_id = $1 AND id = $2"#,
        user_id,
        id
    )
    .fetch_optional(&mut *conn)
    .await?)
}

/// Takes one that waits, to run it. False when it does not wait any more, so
/// it can never run twice.
pub async fn start(conn: &mut PgConnection, user_id: i64, id: i64) -> Result<bool, StoreError> {
    Ok(sqlx::query!(
        "UPDATE assistant_proposals SET state = 'running', decided_at = now()
         WHERE user_id = $1 AND id = $2 AND state = 'waiting' AND expires_at > now()",
        user_id,
        id
    )
    .execute(&mut *conn)
    .await?
    .rows_affected()
        == 1)
}

/// Says how one that ran went, and forgets what it was in detail.
pub async fn finish(conn: &mut PgConnection, id: i64, ok: bool, outcome: &Value) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE assistant_proposals SET state = $2, outcome = $3, steps = NULL
         WHERE id = $1 AND state = 'running'",
        id,
        if ok { "done" } else { "failed" },
        outcome
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Says no to one that waits.
pub async fn reject(
    conn: &mut PgConnection,
    user_id: i64,
    id: i64,
    answer: Option<&str>,
) -> Result<bool, StoreError> {
    Ok(sqlx::query!(
        "UPDATE assistant_proposals SET state = 'rejected', decided_at = now(), answer = $3, steps = NULL
         WHERE user_id = $1 AND id = $2 AND state = 'waiting'",
        user_id,
        id,
        answer
    )
    .execute(&mut *conn)
    .await?
    .rows_affected()
        == 1)
}

/// Closes those that nobody decided in time and those that a stop of
/// Sentinel cut short, and removes what was decided more than a year ago;
/// the audit log has them.
pub async fn purge(conn: &mut PgConnection) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE assistant_proposals SET state = 'expired', decided_at = now(), steps = NULL
         WHERE state = 'waiting' AND expires_at <= now()"
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!(
        "UPDATE assistant_proposals SET state = 'failed', steps = NULL,
                outcome = '[{\"ok\": false, \"message\": \"Sentinel stopped before this was done. Look at what was changed.\"}]'
         WHERE state = 'running' AND decided_at < now() - interval '1 hour'"
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!("DELETE FROM assistant_proposals WHERE decided_at < now() - interval '1 year'")
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// Something an assistant did, from the audit log.
#[derive(Debug, Clone, PartialEq)]
pub struct Activity {
    /// Position in the audit log.
    pub seq: i64,
    /// When (Unix seconds).
    pub at: i64,
    /// What, e.g. `assistant.read`.
    pub action: String,
    /// `success`, `failure` or `denied`.
    pub outcome: String,
    /// The rest.
    pub detail: Value,
}

/// What the assistants of a person did in the last 30 days, newest first.
pub async fn activity(
    conn: &mut PgConnection,
    user_id: i64,
    limit: i64,
) -> Result<Vec<Activity>, StoreError> {
    Ok(sqlx::query_as!(
        Activity,
        r#"SELECT chain_seq AS seq, extract(epoch FROM at)::bigint AS "at!", action, outcome, detail
           FROM audit_log
           WHERE action LIKE 'assistant.%' AND detail->>'user_id' = $1::bigint::text
             AND at > now() - interval '30 days'
           ORDER BY chain_seq DESC LIMIT $2"#,
        user_id,
        limit
    )
    .fetch_all(&mut *conn)
    .await?)
}
