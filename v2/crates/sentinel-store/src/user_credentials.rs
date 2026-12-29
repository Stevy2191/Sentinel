//! SSH sign-ins that belong to one person (migration 0230). Secrets are
//! sealed by the server; this module only keeps the bytes. Every query takes
//! the person, but for [`sealed`]. Developer notes: `v2/docs/dev/credentials.md`.

use serde_json::Value;
use sqlx::PgConnection;

use crate::StoreError;

/// The unique index on names.
pub const NAME_TAKEN: &str = "user_credentials_name";

/// One of a person's.
#[derive(Debug, Clone, PartialEq)]
pub struct UserCredential {
    /// Id.
    pub id: i64,
    /// Whose it is.
    pub user_id: i64,
    /// Name.
    pub name: String,
    /// What may be shown to them.
    pub settings: Value,
    /// The rest, sealed.
    pub secrets: Option<Vec<u8>>,
    /// When it was used last (Unix seconds).
    pub last_used_at: Option<i64>,
    /// On which host.
    pub last_used_host: Option<i64>,
    /// That host's name.
    pub last_used_name: Option<String>,
    /// Why that failed; none when it worked.
    pub last_error: Option<String>,
}

/// Those of a person, by name.
pub async fn list(conn: &mut PgConnection, user: i64) -> Result<Vec<UserCredential>, StoreError> {
    Ok(sqlx::query_as!(
        UserCredential,
        r#"SELECT c.id, c.user_id, c.name, c.settings, c.secrets,
                  extract(epoch FROM c.last_used_at)::BIGINT AS last_used_at, c.last_used_host,
                  h.name AS "last_used_name?", c.last_error
           FROM user_credentials c LEFT JOIN hosts h ON h.id = c.last_used_host
           WHERE c.user_id = $1 ORDER BY lower(c.name)"#,
        user
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// How many a person has.
pub async fn count(conn: &mut PgConnection, user: i64) -> Result<i64, StoreError> {
    Ok(sqlx::query_scalar!(
        r#"SELECT count(*) AS "n!" FROM user_credentials WHERE user_id = $1"#,
        user
    )
    .fetch_one(&mut *conn)
    .await?)
}

/// Makes one, without its secrets; returns its id.
pub async fn insert(
    conn: &mut PgConnection,
    user: i64,
    name: &str,
    settings: &Value,
) -> Result<i64, StoreError> {
    Ok(sqlx::query_scalar!(
        "INSERT INTO user_credentials (user_id, name, settings) VALUES ($1, $2, $3) RETURNING id",
        user,
        name,
        settings
    )
    .fetch_one(&mut *conn)
    .await?)
}

/// Changes one of a person's.
pub async fn update(
    conn: &mut PgConnection,
    user: i64,
    id: i64,
    name: &str,
    settings: &Value,
) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE user_credentials SET name = $3, settings = $4, updated_at = now() WHERE id = $2 AND user_id = $1",
        user,
        id,
        name,
        settings
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Replaces the sealed secrets of one of a person's.
pub async fn set_secrets(
    conn: &mut PgConnection,
    user: i64,
    id: i64,
    sealed: &[u8],
) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE user_credentials SET secrets = $3 WHERE id = $2 AND user_id = $1",
        user,
        id,
        sealed
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Deletes one of a person's. False when there is none.
pub async fn delete(conn: &mut PgConnection, user: i64, id: i64) -> Result<bool, StoreError> {
    let gone = sqlx::query!(
        "DELETE FROM user_credentials WHERE id = $2 AND user_id = $1",
        user,
        id
    );
    Ok(gone.execute(&mut *conn).await?.rows_affected() == 1)
}

/// Deletes all of a person's, and which devices may get them. For when
/// somebody else could get into the account. Answers with how many there were.
pub async fn forget(conn: &mut PgConnection, user: i64) -> Result<u64, StoreError> {
    sqlx::query!("DELETE FROM user_devices WHERE user_id = $1", user)
        .execute(&mut *conn)
        .await?;
    let gone = sqlx::query!("DELETE FROM user_credentials WHERE user_id = $1", user);
    Ok(gone.execute(&mut *conn).await?.rows_affected())
}

/// One, for the sign-in that its owner asked for.
pub async fn sealed(conn: &mut PgConnection, id: i64) -> Result<Option<UserCredential>, StoreError> {
    Ok(sqlx::query_as!(
        UserCredential,
        r#"SELECT id, user_id, name, settings, secrets,
                  extract(epoch FROM last_used_at)::BIGINT AS last_used_at, last_used_host,
                  NULL::TEXT AS last_used_name, last_error
           FROM user_credentials WHERE id = $1"#,
        id
    )
    .fetch_optional(&mut *conn)
    .await?)
}

/// Notes how it went on a device.
pub async fn used(
    conn: &mut PgConnection,
    id: i64,
    host: i64,
    error: Option<&str>,
) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE user_credentials SET last_used_at = now(), last_used_host = $2, last_error = left($3, 500)
         WHERE id = $1",
        id,
        host,
        error
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// The SSH key (kind and fingerprint) of a host's device that a person said
/// may get their password.
pub async fn device(
    conn: &mut PgConnection,
    user: i64,
    host: i64,
) -> Result<Option<(String, String)>, StoreError> {
    let met = sqlx::query!(
        "SELECT kind, fingerprint FROM user_devices WHERE user_id = $1 AND host_id = $2",
        user,
        host
    );
    Ok(met
        .fetch_optional(&mut *conn)
        .await?
        .map(|r| (r.kind, r.fingerprint)))
}

/// A person says that this device may get their password.
pub async fn meet(
    conn: &mut PgConnection,
    user: i64,
    host: i64,
    kind: &str,
    fingerprint: &str,
) -> Result<(), StoreError> {
    sqlx::query!(
        "INSERT INTO user_devices (user_id, host_id, kind, fingerprint) VALUES ($1, $2, $3, $4)
         ON CONFLICT (user_id, host_id) DO UPDATE
         SET kind = excluded.kind, fingerprint = excluded.fingerprint, met_at = now()",
        user,
        host,
        kind,
        fingerprint
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}
