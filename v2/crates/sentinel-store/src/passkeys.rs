//! Passkeys and their ceremony state (migration 0006). The server crate
//! turns `credential` and `state` into webauthn-rs types; this module only
//! stores JSON. Developer notes: `v2/docs/dev/passkeys.md`.

use serde_json::Value;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::StoreError;
use crate::users::User;

/// A stored passkey.
#[derive(Debug, Clone)]
pub struct PasskeyRow {
    /// Id.
    pub id: i64,
    /// Owner.
    pub user_id: i64,
    /// Name the user gave it.
    pub name: String,
    /// webauthn-rs `Passkey` as JSON.
    pub credential: Value,
    /// When it was added (RFC 3339, UTC).
    pub created_at: String,
    /// When it was last used (RFC 3339, UTC).
    pub last_used_at: Option<String>,
}

/// The opaque id passkeys know the user by.
pub async fn webauthn_id(conn: &mut PgConnection, user_id: i64) -> Result<Option<Uuid>, StoreError> {
    let id = sqlx::query_scalar!("SELECT webauthn_id FROM users WHERE id = $1", user_id)
        .fetch_optional(&mut *conn)
        .await?;
    Ok(id)
}

/// The user a passkey's user handle belongs to.
pub async fn user_by_webauthn_id(conn: &mut PgConnection, id: Uuid) -> Result<Option<User>, StoreError> {
    let user = sqlx::query_as!(
        User,
        "SELECT id, username, display_name, email, source, must_change_password, disabled,
                token_version, second_step_required
         FROM users WHERE webauthn_id = $1",
        id
    )
    .fetch_optional(&mut *conn)
    .await?;
    Ok(user)
}

/// A user's passkeys, oldest first.
pub async fn list(conn: &mut PgConnection, user_id: i64) -> Result<Vec<PasskeyRow>, StoreError> {
    let rows = sqlx::query_as!(
        PasskeyRow,
        r#"SELECT id, user_id, name, credential,
                  to_char(created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS "created_at!",
                  to_char(last_used_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS last_used_at
           FROM passkeys WHERE user_id = $1 ORDER BY id"#,
        user_id
    )
    .fetch_all(&mut *conn)
    .await?;
    Ok(rows)
}

/// Stores a new passkey. A credential id registered before fails with a
/// unique violation.
pub async fn insert(
    conn: &mut PgConnection,
    user_id: i64,
    cred_id: &[u8],
    name: &str,
    credential: &Value,
) -> Result<i64, StoreError> {
    let id = sqlx::query_scalar!(
        "INSERT INTO passkeys (user_id, cred_id, name, credential) VALUES ($1, $2, $3, $4) RETURNING id",
        user_id,
        cred_id,
        name,
        credential
    )
    .fetch_one(&mut *conn)
    .await?;
    Ok(id)
}

/// Records a use, with the updated credential (signature counter, backup
/// state) when it changed.
pub async fn record_use(
    conn: &mut PgConnection,
    id: i64,
    credential: Option<&Value>,
) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE passkeys SET last_used_at = now(), credential = COALESCE($2, credential) WHERE id = $1",
        id,
        credential
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Deletes one of a user's passkeys. True if it existed.
pub async fn delete(conn: &mut PgConnection, user_id: i64, id: i64) -> Result<bool, StoreError> {
    let done = sqlx::query!("DELETE FROM passkeys WHERE id = $1 AND user_id = $2", id, user_id)
        .execute(&mut *conn)
        .await?;
    Ok(done.rows_affected() == 1)
}

/// How many passkeys a user has.
pub async fn count(conn: &mut PgConnection, user_id: i64) -> Result<i64, StoreError> {
    let n = sqlx::query_scalar!(
        r#"SELECT count(*) AS "n!" FROM passkeys WHERE user_id = $1"#,
        user_id
    )
    .fetch_one(&mut *conn)
    .await?;
    Ok(n)
}

/// Saves a ceremony's state for `ttl_seconds`.
pub async fn save_ceremony(
    conn: &mut PgConnection,
    id: &str,
    kind: &str,
    user_id: Option<i64>,
    state: &Value,
    ttl_seconds: i64,
) -> Result<(), StoreError> {
    sqlx::query!(
        "INSERT INTO passkey_ceremonies (id, kind, user_id, state, expires_at)
         VALUES ($1, $2, $3, $4, now() + make_interval(secs => $5::bigint::double precision))",
        id,
        kind,
        user_id,
        state,
        ttl_seconds
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Takes (deletes and returns) an unexpired ceremony of this kind, so each
/// challenge can be answered once.
pub async fn take_ceremony(
    conn: &mut PgConnection,
    id: &str,
    kind: &str,
) -> Result<Option<(Option<i64>, Value)>, StoreError> {
    let row = sqlx::query!(
        "DELETE FROM passkey_ceremonies WHERE id = $1 AND kind = $2 AND expires_at > now()
         RETURNING user_id, state",
        id,
        kind
    )
    .fetch_optional(&mut *conn)
    .await?;
    Ok(row.map(|r| (r.user_id, r.state)))
}

/// Removes expired ceremonies.
pub async fn purge_ceremonies(conn: &mut PgConnection) -> Result<u64, StoreError> {
    let done = sqlx::query!("DELETE FROM passkey_ceremonies WHERE expires_at <= now()")
        .execute(&mut *conn)
        .await?;
    Ok(done.rows_affected())
}
