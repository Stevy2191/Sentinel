//! Overview pages that people put together themselves (migration 0250).
//! Developer notes: `v2/docs/dev/overview-pages.md`.

use serde_json::Value;
use sqlx::PgConnection;

use crate::StoreError;

/// A page.
#[derive(Debug, Clone)]
pub struct OverviewPage {
    /// Id.
    pub id: i64,
    /// Whose it is.
    pub user_id: i64,
    /// Their name.
    pub owner: String,
    /// Its name.
    pub name: String,
    /// Everyone can open it.
    pub shared: bool,
    /// What is on it and where.
    pub boxes: Value,
}

/// What a person can open: their own pages by name, then shared ones.
pub async fn list(conn: &mut PgConnection, user_id: i64) -> Result<Vec<OverviewPage>, StoreError> {
    Ok(sqlx::query_as!(
        OverviewPage,
        r#"SELECT p.id, p.user_id, coalesce(nullif(u.display_name, ''), u.username) AS "owner!", p.name, p.shared, p.boxes
           FROM overview_pages p JOIN users u ON u.id = p.user_id
           WHERE p.user_id = $1 OR p.shared
           ORDER BY p.user_id <> $1, lower(p.name), p.id"#,
        user_id
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Whether a person has another page with this name.
pub async fn name_taken(
    conn: &mut PgConnection,
    user_id: i64,
    name: &str,
    but: Option<i64>,
) -> Result<bool, StoreError> {
    Ok(sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM overview_pages
                          WHERE user_id = $1 AND lower(name) = lower($2) AND id IS DISTINCT FROM $3) AS "taken!""#,
        user_id,
        name,
        but
    )
    .fetch_one(&mut *conn)
    .await?)
}

/// Adds a page. `None` when the person already has `max`.
pub async fn insert(
    conn: &mut PgConnection,
    user_id: i64,
    name: &str,
    shared: bool,
    boxes: &Value,
    max: i64,
) -> Result<Option<i64>, StoreError> {
    Ok(sqlx::query_scalar!(
        "INSERT INTO overview_pages (user_id, name, shared, boxes)
         SELECT $1, $2, $3, $4
         WHERE (SELECT count(*) FROM overview_pages WHERE user_id = $1) < $5
         RETURNING id",
        user_id,
        name,
        shared,
        boxes,
        max
    )
    .fetch_optional(&mut *conn)
    .await?)
}

/// Changes a person's own page.
pub async fn update(
    conn: &mut PgConnection,
    user_id: i64,
    id: i64,
    name: &str,
    shared: bool,
    boxes: &Value,
) -> Result<bool, StoreError> {
    let done = sqlx::query!(
        "UPDATE overview_pages SET name = $3, shared = $4, boxes = $5, updated_at = now()
         WHERE id = $1 AND user_id = $2",
        id,
        user_id,
        name,
        shared,
        boxes
    )
    .execute(&mut *conn)
    .await?;
    Ok(done.rows_affected() == 1)
}

/// Deletes a person's own page.
pub async fn delete(conn: &mut PgConnection, user_id: i64, id: i64) -> Result<bool, StoreError> {
    let done = sqlx::query!(
        "DELETE FROM overview_pages WHERE id = $1 AND user_id = $2",
        id,
        user_id
    )
    .execute(&mut *conn)
    .await?;
    Ok(done.rows_affected() == 1)
}
