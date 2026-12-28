//! People's own device profiles (migration 0075). Developer notes:
//! `v2/docs/dev/device-profiles.md`.

use sqlx::PgConnection;

use crate::StoreError;

/// A profile someone saved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnProfile {
    /// Its id.
    pub id: String,
    /// The file.
    pub source: String,
    /// No device gets it by itself.
    pub hidden: bool,
    /// Who saved it last.
    pub saved_by: String,
    /// When (Unix seconds).
    pub saved_at: i64,
}

/// A host whose device was read, and what its profile depends on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadHost {
    /// The host.
    pub id: i64,
    /// Its name.
    pub name: String,
    /// Its folder.
    pub folder_id: i64,
    /// `sysObjectID`.
    pub object_id: Option<String>,
    /// `sysDescr`.
    pub description: Option<String>,
    /// The profile it has.
    pub profile: Option<String>,
}

/// All of them, by id.
pub async fn list(conn: &mut PgConnection) -> Result<Vec<OwnProfile>, StoreError> {
    Ok(sqlx::query_as!(
        OwnProfile,
        r#"SELECT id, source, hidden, saved_by, extract(epoch FROM saved_at)::BIGINT AS "saved_at!"
           FROM device_profiles ORDER BY id"#
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Saves one, in place of what was there. `false` when it is new and there
/// are `max` already.
pub async fn save(
    conn: &mut PgConnection,
    (id, source): (&str, &str),
    hidden: bool,
    by: &str,
    max: i64,
) -> Result<bool, StoreError> {
    let done = sqlx::query!(
        "INSERT INTO device_profiles (id, source, hidden, saved_by)
         SELECT $1, $2, $3, $4 WHERE (SELECT count(*) FROM device_profiles WHERE id <> $1) < $5
         ON CONFLICT (id) DO UPDATE
         SET source = EXCLUDED.source, hidden = EXCLUDED.hidden, saved_by = EXCLUDED.saved_by, saved_at = now()",
        id,
        source,
        hidden,
        by,
        max
    )
    .execute(&mut *conn)
    .await?;
    Ok(done.rows_affected() > 0)
}

/// Deletes one. `false` when there is none.
pub async fn delete(conn: &mut PgConnection, id: &str) -> Result<bool, StoreError> {
    let done = sqlx::query!("DELETE FROM device_profiles WHERE id = $1", id)
        .execute(&mut *conn)
        .await?;
    Ok(done.rows_affected() > 0)
}

/// Every host whose device was read, by name.
pub async fn hosts(conn: &mut PgConnection) -> Result<Vec<ReadHost>, StoreError> {
    Ok(sqlx::query_as!(
        ReadHost,
        "SELECT h.id, h.name, h.folder_id, d.object_id, d.description, d.profile
         FROM snmp_devices d JOIN hosts h ON h.id = d.host_id
         WHERE d.looked_at IS NOT NULL ORDER BY lower(h.name), h.id"
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Lets one change at a time look at all of them and then save, until the
/// transaction ends.
pub async fn lock(conn: &mut PgConnection) -> Result<(), StoreError> {
    sqlx::query!("LOCK TABLE device_profiles IN SHARE ROW EXCLUSIVE MODE")
        .execute(&mut *conn)
        .await?;
    Ok(())
}
