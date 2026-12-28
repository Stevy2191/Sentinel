//! Earlier versions of the configuration (phase 2, F2). What a document
//! holds and how it is restored is the server's `versions`.

use serde_json::Value;
use sqlx::PgConnection;

use crate::StoreError;

/// Audit actions that change what a version holds, as `LIKE` patterns.
const ABOUT: &[&str] = &[
    "folder.%",
    "folder_setting.%",
    "rule.%",
    "rule_set.%",
    "tags.group.%",
    "tags.folder.%",
    "tags.reset",
    "host_group.%",
    "time_period.%",
    "alert_action.%",
    "alert_channel.%",
    "alert_template.%",
    "credential.%",
];

/// A version without its document.
#[derive(Debug, Clone, PartialEq)]
pub struct Version {
    /// Id.
    pub id: i64,
    /// When it was made (Unix seconds).
    pub at: i64,
    /// Who made the changes.
    pub people: Vec<String>,
    /// When the version was made that it went back to (Unix seconds).
    pub restored_from: Option<i64>,
    /// What differs from the version before.
    pub changes: Value,
}

/// What a version holds.
#[derive(Debug, Clone, PartialEq)]
pub struct Content {
    /// The document.
    pub doc: Value,
    /// Names to ids.
    pub ids: Value,
    /// The newest audit entry it includes.
    pub audit_id: i64,
}

/// A version to save.
#[derive(Debug, Clone, Copy)]
pub struct NewVersion<'a> {
    /// Who made the changes.
    pub people: &'a [String],
    /// The newest audit entry it includes.
    pub audit_id: i64,
    /// The version it went back to.
    pub restored_from: Option<i64>,
    /// What differs from the version before.
    pub changes: &'a Value,
    /// The document.
    pub doc: &'a Value,
    /// Names to ids.
    pub ids: &'a Value,
}

/// The newest audit entry about configuration (0: none).
pub async fn newest_change(conn: &mut PgConnection) -> Result<i64, StoreError> {
    let about: Vec<String> = ABOUT.iter().map(|s| (*s).to_owned()).collect();
    Ok(sqlx::query_scalar!(
        r#"SELECT COALESCE(max(id), 0) AS "id!" FROM audit_log WHERE action LIKE ANY($1)"#,
        &about
    )
    .fetch_one(&mut *conn)
    .await?)
}

/// Who changed configuration after one audit entry, up to another.
pub async fn people(conn: &mut PgConnection, after: i64, until: i64) -> Result<Vec<String>, StoreError> {
    let about: Vec<String> = ABOUT.iter().map(|s| (*s).to_owned()).collect();
    Ok(sqlx::query_scalar!(
        "SELECT DISTINCT actor_name FROM audit_log
         WHERE id > $1 AND id <= $2 AND action LIKE ANY($3) ORDER BY actor_name",
        after,
        until,
        &about
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// One at a time saves or restores, until the end of the transaction.
pub async fn lock(conn: &mut PgConnection) -> Result<(), StoreError> {
    sqlx::query!("SELECT pg_advisory_xact_lock(hashtextextended('config_versions', 0))")
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// The newest version's content.
pub async fn newest(conn: &mut PgConnection) -> Result<Option<Content>, StoreError> {
    Ok(sqlx::query_as!(
        Content,
        "SELECT doc, ids, audit_id FROM config_versions ORDER BY id DESC LIMIT 1"
    )
    .fetch_optional(&mut *conn)
    .await?)
}

/// A version's content.
pub async fn content(conn: &mut PgConnection, id: i64) -> Result<Option<Content>, StoreError> {
    Ok(sqlx::query_as!(
        Content,
        "SELECT doc, ids, audit_id FROM config_versions WHERE id = $1",
        id
    )
    .fetch_optional(&mut *conn)
    .await?)
}

/// Saves a version.
pub async fn insert(conn: &mut PgConnection, v: &NewVersion<'_>) -> Result<i64, StoreError> {
    Ok(sqlx::query_scalar!(
        "INSERT INTO config_versions (at, people, audit_id, restored_from, changes, doc, ids)
         VALUES (clock_timestamp(), $1, $2, $3, $4, $5, $6) RETURNING id",
        v.people,
        v.audit_id,
        v.restored_from,
        v.changes,
        v.doc,
        v.ids
    )
    .fetch_one(&mut *conn)
    .await?)
}

/// Versions, newest first, older than `before`.
pub async fn list(
    conn: &mut PgConnection,
    before: Option<i64>,
    limit: i64,
) -> Result<Vec<Version>, StoreError> {
    Ok(sqlx::query_as!(
        Version,
        r#"SELECT v.id, extract(epoch FROM v.at)::bigint AS "at!", v.people,
                  extract(epoch FROM r.at)::bigint AS restored_from, v.changes
           FROM config_versions v LEFT JOIN config_versions r ON r.id = v.restored_from
           WHERE $1::bigint IS NULL OR v.id < $1
           ORDER BY v.id DESC LIMIT $2"#,
        before,
        limit
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Removes versions older than a year, but never the newest 50.
pub async fn purge(conn: &mut PgConnection) -> Result<u64, StoreError> {
    Ok(sqlx::query!(
        "DELETE FROM config_versions WHERE at < now() - INTERVAL '365 days'
         AND id NOT IN (SELECT id FROM config_versions ORDER BY id DESC LIMIT 50)"
    )
    .execute(&mut *conn)
    .await?
    .rows_affected())
}

/// Every account's id and user name.
pub async fn user_names(conn: &mut PgConnection) -> Result<Vec<(i64, String)>, StoreError> {
    Ok(sqlx::query!("SELECT id, username FROM users")
        .fetch_all(&mut *conn)
        .await?
        .into_iter()
        .map(|r| (r.id, r.username))
        .collect())
}
