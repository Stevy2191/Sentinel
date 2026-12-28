//! First-run setup state (migration 0010): one row saying whether the
//! first admin exists, the hash of the open setup code, and whether the
//! setup steps are finished. Developer notes:
//! `v2/docs/dev/first-run-setup.md`.

use sqlx::PgConnection;

use crate::StoreError;

/// The setup state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FirstRun {
    /// SHA-256 of the open setup code.
    pub code_hash: Option<Vec<u8>>,
    /// Wrong codes since the current one was made.
    pub failed_codes: i32,
    /// The first admin.
    pub admin_user_id: Option<i64>,
    /// The first admin was created.
    pub account_created: bool,
    /// The setup steps are finished (or skipped).
    pub completed: bool,
    /// Any account exists.
    pub any_users: bool,
}

/// Reads the state; `lock` holds the row until the transaction ends, so
/// two people cannot create the first admin at once.
pub async fn get(conn: &mut PgConnection, lock: bool) -> Result<FirstRun, StoreError> {
    let row = if lock {
        sqlx::query_as!(
            FirstRun,
            r#"SELECT code_hash, failed_codes, admin_user_id,
                      account_created_at IS NOT NULL AS "account_created!",
                      completed_at IS NOT NULL AS "completed!",
                      EXISTS (SELECT 1 FROM users) AS "any_users!"
               FROM first_run WHERE id = 1 FOR UPDATE"#
        )
        .fetch_one(&mut *conn)
        .await?
    } else {
        sqlx::query_as!(
            FirstRun,
            r#"SELECT code_hash, failed_codes, admin_user_id,
                      account_created_at IS NOT NULL AS "account_created!",
                      completed_at IS NOT NULL AS "completed!",
                      EXISTS (SELECT 1 FROM users) AS "any_users!"
               FROM first_run WHERE id = 1"#
        )
        .fetch_one(&mut *conn)
        .await?
    };
    Ok(row)
}

/// Stores a new setup code's hash and resets the failure count.
pub async fn set_code(conn: &mut PgConnection, hash: &[u8]) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE first_run SET code_hash = $1, failed_codes = 0 WHERE id = 1",
        hash
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Counts a wrong setup code; returns the count.
pub async fn add_failed_code(conn: &mut PgConnection) -> Result<i32, StoreError> {
    let n = sqlx::query_scalar!(
        "UPDATE first_run SET failed_codes = failed_codes + 1 WHERE id = 1 RETURNING failed_codes"
    )
    .fetch_one(&mut *conn)
    .await?;
    Ok(n)
}

/// Records the first admin and drops the setup code.
pub async fn set_admin(conn: &mut PgConnection, user_id: i64) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE first_run SET admin_user_id = $1, account_created_at = now(), code_hash = NULL,
                failed_codes = 0
         WHERE id = 1",
        user_id
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Marks the setup steps finished.
pub async fn complete(conn: &mut PgConnection) -> Result<(), StoreError> {
    sqlx::query!("UPDATE first_run SET completed_at = now() WHERE id = 1 AND completed_at IS NULL")
        .execute(&mut *conn)
        .await?;
    Ok(())
}
