//! Notes people leave on a host or a service (migration 0031).

use sqlx::PgConnection;

use crate::StoreError;
use crate::audit::Actor;

/// A note.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comment {
    /// Id.
    pub id: i64,
    /// Host.
    pub host_id: i64,
    /// The service it is about; `None` = the host.
    pub service_id: Option<i64>,
    /// When (UTC, RFC 3339).
    pub at: String,
    /// Who wrote it (user id).
    pub author_id: Option<i64>,
    /// Their name then.
    pub author: String,
    /// The note.
    pub text: String,
}

/// Adds one and returns its id.
pub async fn insert(
    conn: &mut PgConnection,
    host_id: i64,
    service_id: Option<i64>,
    author: &Actor,
    text: &str,
) -> Result<i64, StoreError> {
    Ok(sqlx::query_scalar!(
        "INSERT INTO comments (host_id, service_id, author_id, author, text)
         VALUES ($1, $2, $3, $4, $5) RETURNING id",
        host_id,
        service_id,
        author.id,
        author.name,
        text
    )
    .fetch_one(&mut *conn)
    .await?)
}

/// A host's own notes, or one service's, newest first, at most 200.
pub async fn list(
    conn: &mut PgConnection,
    host_id: i64,
    service_id: Option<i64>,
) -> Result<Vec<Comment>, StoreError> {
    Ok(sqlx::query_as!(
        Comment,
        r#"SELECT id, host_id, service_id, to_char(at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS "at!",
                  author_id, author, text
           FROM comments WHERE host_id = $1 AND service_id IS NOT DISTINCT FROM $2
           ORDER BY id DESC LIMIT 200"#,
        host_id,
        service_id
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// One note.
pub async fn get(conn: &mut PgConnection, id: i64) -> Result<Option<Comment>, StoreError> {
    Ok(sqlx::query_as!(
        Comment,
        r#"SELECT id, host_id, service_id, to_char(at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS "at!",
                  author_id, author, text
           FROM comments WHERE id = $1"#,
        id
    )
    .fetch_optional(&mut *conn)
    .await?)
}

/// Removes one.
pub async fn delete(conn: &mut PgConnection, id: i64) -> Result<bool, StoreError> {
    let done = sqlx::query!("DELETE FROM comments WHERE id = $1", id)
        .execute(&mut *conn)
        .await?;
    Ok(done.rows_affected() == 1)
}
