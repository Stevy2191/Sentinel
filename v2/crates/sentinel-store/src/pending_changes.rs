//! Changes that wait to be activated (phase 2, F3). What they do is the
//! server's `api::changes`.

use sqlx::PgConnection;

use crate::StoreError;
use crate::audit::{Actor, ActorKind};

/// A change that waits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Waiting {
    /// Id.
    pub id: i64,
    /// Since when (Unix seconds).
    pub at: i64,
    /// What left it.
    pub by_kind: ActorKind,
    /// Its id (a user's or a token's).
    pub by_id: Option<i64>,
    /// Its name.
    pub by_name: String,
    /// What to do, sealed.
    pub op: String,
}

/// One at a time adds or decides, until the end of the transaction.
pub async fn lock(conn: &mut PgConnection) -> Result<(), StoreError> {
    sqlx::query!("SELECT pg_advisory_xact_lock(hashtextextended('pending_changes', 0))")
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// All that wait, oldest first.
pub async fn waiting(conn: &mut PgConnection) -> Result<Vec<Waiting>, StoreError> {
    Ok(sqlx::query_as!(
        Waiting,
        r#"SELECT id, extract(epoch FROM at)::bigint AS "at!", by_kind AS "by_kind: ActorKind", by_id,
                  by_name, op AS "op!"
           FROM pending_changes WHERE state = 'waiting' ORDER BY id"#
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Adds one.
pub async fn insert(conn: &mut PgConnection, by: &Actor, op: &str) -> Result<i64, StoreError> {
    Ok(sqlx::query_scalar!(
        "INSERT INTO pending_changes (by_kind, by_id, by_name, op) VALUES ($1, $2, $3, $4) RETURNING id",
        by.kind as ActorKind,
        by.id,
        by.name,
        op
    )
    .fetch_one(&mut *conn)
    .await?)
}

/// Marks these as activated or discarded, and forgets what they were.
pub async fn decide(
    conn: &mut PgConnection,
    ids: &[i64],
    activated: bool,
    by: &str,
) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE pending_changes
         SET state = $2, op = NULL, decided_at = now(), decided_by = $3
         WHERE id = ANY($1) AND state = 'waiting'",
        ids,
        if activated { "activated" } else { "discarded" },
        by
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Removes those decided more than a year ago; the audit log has them.
pub async fn purge(conn: &mut PgConnection) -> Result<u64, StoreError> {
    Ok(
        sqlx::query!("DELETE FROM pending_changes WHERE decided_at < now() - interval '1 year'")
            .execute(&mut *conn)
            .await?
            .rows_affected(),
    )
}
