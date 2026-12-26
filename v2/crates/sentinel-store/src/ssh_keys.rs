//! The identities of devices Sentinel signs in to over SSH (migration 0170).
//! Developer notes: `v2/docs/dev/config-backup.md`.

use sqlx::PgConnection;

use crate::StoreError;

/// What is known of a device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Known {
    /// Such as `ssh-ed25519`.
    pub kind: String,
    /// `SHA256:...`.
    pub fingerprint: String,
    /// Since when (Unix seconds).
    pub first_seen_at: i64,
    /// The kind of another one that it showed since.
    pub new_kind: Option<String>,
    /// Its fingerprint.
    pub new_fingerprint: Option<String>,
    /// When it came first (Unix seconds).
    pub new_seen_at: Option<i64>,
}

/// The identity of a host's device.
pub async fn get(conn: &mut PgConnection, host: i64) -> Result<Option<Known>, StoreError> {
    Ok(sqlx::query_as!(
        Known,
        r#"SELECT kind, fingerprint, extract(epoch FROM first_seen_at)::BIGINT AS "first_seen_at!",
                  new_kind, new_fingerprint, extract(epoch FROM new_seen_at)::BIGINT AS new_seen_at
           FROM ssh_keys WHERE host_id = $1"#,
        host
    )
    .fetch_optional(&mut *conn)
    .await?)
}

/// Remembers the first identity. When that is the one there is, another one
/// seen since is forgotten.
pub async fn seen(
    conn: &mut PgConnection,
    host: i64,
    kind: &str,
    fingerprint: &str,
) -> Result<(), StoreError> {
    sqlx::query!(
        "INSERT INTO ssh_keys (host_id, kind, fingerprint)
         SELECT id, $2, $3 FROM hosts WHERE id = $1
         ON CONFLICT (host_id) DO UPDATE SET new_kind = NULL, new_fingerprint = NULL, new_seen_at = NULL
         WHERE ssh_keys.fingerprint = excluded.fingerprint AND ssh_keys.new_kind IS NOT NULL",
        host,
        kind,
        fingerprint
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Writes down that the device showed another one. True the first time.
pub async fn differs(
    conn: &mut PgConnection,
    host: i64,
    kind: &str,
    fingerprint: &str,
) -> Result<bool, StoreError> {
    let changed = sqlx::query!(
        "UPDATE ssh_keys SET new_kind = $2, new_fingerprint = $3, new_seen_at = now()
         WHERE host_id = $1 AND fingerprint <> $3 AND new_fingerprint IS DISTINCT FROM $3",
        host,
        kind,
        fingerprint
    )
    .execute(&mut *conn)
    .await?;
    Ok(changed.rows_affected() == 1)
}

/// Takes the other one from now on, if it is still the one with this
/// fingerprint. Answers with the one before.
pub async fn accept(
    conn: &mut PgConnection,
    host: i64,
    fingerprint: &str,
) -> Result<Option<String>, StoreError> {
    Ok(sqlx::query_scalar!(
        r#"WITH was AS (SELECT fingerprint FROM ssh_keys WHERE host_id = $1 FOR UPDATE)
           UPDATE ssh_keys k SET kind = k.new_kind, fingerprint = k.new_fingerprint, first_seen_at = now(),
                  new_kind = NULL, new_fingerprint = NULL, new_seen_at = NULL
           FROM was WHERE k.host_id = $1 AND k.new_fingerprint = $2
           RETURNING was.fingerprint AS "fingerprint!""#,
        host,
        fingerprint
    )
    .fetch_optional(&mut *conn)
    .await?)
}
