//! Sign-ins for devices (migration 0065). Secrets are sealed by the server;
//! this module only keeps the bytes. Developer notes:
//! `v2/docs/dev/credentials.md`.

use serde_json::Value;
use sqlx::PgConnection;

use crate::StoreError;

/// The unique index on names.
pub const NAME_TAKEN: &str = "credentials_name";

/// A credential.
#[derive(Debug, Clone, PartialEq)]
pub struct Credential {
    /// Id.
    pub id: i64,
    /// Name.
    pub name: String,
    /// `snmp_v1`, `snmp_v2c`, `snmp_v3`, `ssh`, later `web`.
    pub kind: String,
    /// What may be shown: user name and algorithms.
    pub settings: Value,
    /// The rest, sealed.
    pub secrets: Option<Vec<u8>>,
    /// It may be used in these folders and below them.
    pub folders: Vec<i64>,
    /// It may be used on the hosts of these groups.
    pub host_groups: Vec<i64>,
    /// When a device last accepted it (Unix seconds).
    pub last_worked_at: Option<i64>,
    /// Which one.
    pub last_worked_host: Option<i64>,
    /// When it last failed (Unix seconds).
    pub last_failed_at: Option<i64>,
    /// On which host.
    pub last_failed_host: Option<i64>,
    /// How.
    pub last_error: Option<String>,
}

/// What people set, without the secrets.
#[derive(Debug, Clone, Copy)]
pub struct Fields<'a> {
    /// Name.
    pub name: &'a str,
    /// Kind.
    pub kind: &'a str,
    /// What may be shown.
    pub settings: &'a Value,
    /// Folders it may be used in.
    pub folders: &'a [i64],
    /// Host groups it may be used on.
    pub host_groups: &'a [i64],
}

/// Every credential, by name.
pub async fn list(conn: &mut PgConnection) -> Result<Vec<Credential>, StoreError> {
    Ok(sqlx::query_as!(
        Credential,
        r#"SELECT id, name, kind, settings, secrets,
                  ARRAY(SELECT p.folder_id FROM credential_places p
                        WHERE p.credential_id = c.id AND p.folder_id IS NOT NULL ORDER BY 1) AS "folders!",
                  ARRAY(SELECT p.host_group_id FROM credential_places p
                        WHERE p.credential_id = c.id AND p.host_group_id IS NOT NULL ORDER BY 1) AS "host_groups!",
                  extract(epoch FROM last_worked_at)::BIGINT AS last_worked_at, last_worked_host,
                  extract(epoch FROM last_failed_at)::BIGINT AS last_failed_at, last_failed_host, last_error
           FROM credentials c ORDER BY lower(name)"#
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Makes one, without its secrets; returns its id.
pub async fn insert(conn: &mut PgConnection, f: &Fields<'_>) -> Result<i64, StoreError> {
    let id = sqlx::query_scalar!(
        "INSERT INTO credentials (name, kind, settings) VALUES ($1, $2, $3) RETURNING id",
        f.name,
        f.kind,
        f.settings
    )
    .fetch_one(&mut *conn)
    .await?;
    set_places(conn, id, f).await?;
    Ok(id)
}

/// Changes one, but not its secrets.
pub async fn update(conn: &mut PgConnection, id: i64, f: &Fields<'_>) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE credentials SET name = $2, kind = $3, settings = $4, updated_at = now() WHERE id = $1",
        id,
        f.name,
        f.kind,
        f.settings
    )
    .execute(&mut *conn)
    .await?;
    set_places(conn, id, f).await
}

async fn set_places(conn: &mut PgConnection, id: i64, f: &Fields<'_>) -> Result<(), StoreError> {
    sqlx::query!("DELETE FROM credential_places WHERE credential_id = $1", id)
        .execute(&mut *conn)
        .await?;
    sqlx::query!(
        "INSERT INTO credential_places (credential_id, folder_id, host_group_id)
         SELECT $1::BIGINT, f, NULL::BIGINT FROM unnest($2::BIGINT[]) f
         UNION ALL SELECT $1::BIGINT, NULL::BIGINT, g FROM unnest($3::BIGINT[]) g",
        id,
        f.folders,
        f.host_groups
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Replaces the sealed secrets. How it went with the old ones says nothing
/// any more.
pub async fn set_secrets(conn: &mut PgConnection, id: i64, sealed: &[u8]) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE credentials SET secrets = $2, last_worked_at = NULL, last_worked_host = NULL,
                last_failed_at = NULL, last_failed_host = NULL, last_error = NULL
         WHERE id = $1",
        id,
        sealed
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Deletes one.
pub async fn delete(conn: &mut PgConnection, id: i64) -> Result<(), StoreError> {
    sqlx::query!("DELETE FROM credentials WHERE id = $1", id)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// Holds one until the end of the transaction, so that no setting can begin
/// to use it. False when there is none.
pub async fn lock(conn: &mut PgConnection, id: i64) -> Result<bool, StoreError> {
    Ok(
        sqlx::query_scalar!("SELECT id FROM credentials WHERE id = $1 FOR UPDATE", id)
            .fetch_optional(&mut *conn)
            .await?
            .is_some(),
    )
}

/// The kinds of those that exist, kept from being deleted until the end of
/// the transaction.
pub async fn keep(conn: &mut PgConnection, ids: &[i64]) -> Result<Vec<(i64, String)>, StoreError> {
    Ok(sqlx::query!(
        "SELECT id, kind FROM credentials WHERE id = ANY($1) ORDER BY id FOR KEY SHARE",
        ids
    )
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .map(|r| (r.id, r.kind))
    .collect())
}

/// Where it is chosen, in words, at most five.
pub async fn uses(conn: &mut PgConnection, id: i64) -> Result<Vec<String>, StoreError> {
    Ok(sqlx::query_scalar!(
        r#"SELECT u.what AS "what!" FROM (
               SELECT 'the folder ' || f.name AS what FROM folder_settings s JOIN folders f ON f.id = s.folder_id
               WHERE s.key IN ('snmp.credentials', 'ssh.credentials') AND s.value @> to_jsonb($1::BIGINT)
               UNION ALL
               SELECT 'the host ' || h.name FROM host_settings s JOIN hosts h ON h.id = s.host_id
               WHERE s.key IN ('snmp.credentials', 'ssh.credentials') AND s.value @> to_jsonb($1::BIGINT)
               UNION ALL
               SELECT 'a rule in Thresholds and settings' FROM rules r
               WHERE r.settings -> 'snmp.credentials' @> to_jsonb($1::BIGINT)
                  OR r.settings -> 'ssh.credentials' @> to_jsonb($1::BIGINT)
           ) u ORDER BY 1 LIMIT 5"#,
        id
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Names of those that may be used in exactly this folder.
pub async fn using_folder(conn: &mut PgConnection, folder: i64) -> Result<Vec<String>, StoreError> {
    Ok(sqlx::query_scalar!(
        "SELECT c.name FROM credentials c JOIN credential_places p ON p.credential_id = c.id
         WHERE p.folder_id = $1 ORDER BY lower(c.name)",
        folder
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Names of those that may be used on this host group.
pub async fn using_host_group(conn: &mut PgConnection, group: i64) -> Result<Vec<String>, StoreError> {
    Ok(sqlx::query_scalar!(
        "SELECT c.name FROM credentials c JOIN credential_places p ON p.credential_id = c.id
         WHERE p.host_group_id = $1 ORDER BY lower(c.name)",
        group
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Notes that a device accepted it.
pub async fn worked(conn: &mut PgConnection, id: i64, host: i64) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE credentials SET last_worked_at = now(), last_worked_host = $2 WHERE id = $1",
        id,
        host
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Notes that it failed on a device, and how.
pub async fn failed(conn: &mut PgConnection, id: i64, host: i64, error: &str) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE credentials SET last_failed_at = now(), last_failed_host = $2, last_error = $3 WHERE id = $1",
        id,
        host,
        error
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// What it takes to sign in: kind, what may be shown, and the secrets as
/// they are kept.
#[derive(Debug, Clone, PartialEq)]
pub struct Sealed {
    /// Id.
    pub id: i64,
    /// Kind.
    pub kind: String,
    /// User name and algorithms.
    pub settings: Value,
    /// The rest, sealed.
    pub secrets: Option<Vec<u8>>,
}

/// These credentials, in no order. Those that are gone are left out.
pub async fn sealed(conn: &mut PgConnection, ids: &[i64]) -> Result<Vec<Sealed>, StoreError> {
    Ok(sqlx::query_as!(
        Sealed,
        "SELECT id, kind, settings, secrets FROM credentials WHERE id = ANY($1)",
        ids
    )
    .fetch_all(&mut *conn)
    .await?)
}
