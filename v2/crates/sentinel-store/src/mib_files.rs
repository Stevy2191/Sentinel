//! MIB files that people added (migration 0120). Developer notes:
//! `v2/docs/dev/mibs.md`.

use sqlx::PgConnection;

use crate::StoreError;

/// A file, without its content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MibFile {
    /// Its id. A file that is added again gets a new one.
    pub id: i64,
    /// What it was called.
    pub file_name: String,
    /// The modules in it.
    pub modules: Vec<String>,
    /// How long it is.
    pub bytes: i64,
    /// Who added it.
    pub added_by: String,
    /// When (Unix seconds).
    pub added_at: i64,
}

/// A file with its content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MibSource {
    /// What it was called.
    pub file_name: String,
    /// The modules in it.
    pub modules: Vec<String>,
    /// The content.
    pub source: String,
}

/// All of them, by name.
pub async fn list(conn: &mut PgConnection) -> Result<Vec<MibFile>, StoreError> {
    Ok(sqlx::query_as!(
        MibFile,
        r#"SELECT id, file_name, modules, octet_length(source)::BIGINT AS "bytes!", added_by,
                  extract(epoch FROM added_at)::BIGINT AS "added_at!"
           FROM mib_files ORDER BY lower(file_name), id"#
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// All of them with their content, in the order they were added.
pub async fn sources(conn: &mut PgConnection) -> Result<Vec<MibSource>, StoreError> {
    Ok(sqlx::query_as!(
        MibSource,
        "SELECT file_name, modules, source FROM mib_files ORDER BY id"
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Changes when the files do.
pub async fn stamp(conn: &mut PgConnection) -> Result<String, StoreError> {
    Ok(sqlx::query_scalar!(
        r#"SELECT concat_ws('/', current_database(), count(*), max(id)) AS "stamp!" FROM mib_files"#
    )
    .fetch_one(&mut *conn)
    .await?)
}

/// Adds one.
pub async fn add(conn: &mut PgConnection, file: &MibSource, by: &str) -> Result<i64, StoreError> {
    Ok(sqlx::query_scalar!(
        "INSERT INTO mib_files (file_name, modules, source, added_by) VALUES ($1, $2, $3, $4) RETURNING id",
        file.file_name,
        &file.modules,
        file.source,
        by
    )
    .fetch_one(&mut *conn)
    .await?)
}

/// Deletes one and returns its name.
pub async fn delete(conn: &mut PgConnection, id: i64) -> Result<Option<String>, StoreError> {
    Ok(
        sqlx::query_scalar!("DELETE FROM mib_files WHERE id = $1 RETURNING file_name", id)
            .fetch_optional(&mut *conn)
            .await?,
    )
}

/// Lets one change at a time look at all of them and then save, until the
/// transaction ends.
pub async fn lock(conn: &mut PgConnection) -> Result<(), StoreError> {
    sqlx::query!("LOCK TABLE mib_files IN SHARE ROW EXCLUSIVE MODE")
        .execute(&mut *conn)
        .await?;
    Ok(())
}
