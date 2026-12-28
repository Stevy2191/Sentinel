//! Saved views: a list page's filters under a name, per person (migration
//! 0025). Developer notes: `v2/docs/dev/live-and-lists.md`.

use sqlx::PgConnection;

use crate::{Store, StoreError};

/// A saved view.
#[derive(Debug, Clone)]
pub struct SavedView {
    /// Id.
    pub id: i64,
    /// Its name.
    pub name: String,
    /// The page's query string, without the `?`.
    pub query: String,
}

/// Saves a view; the same name on the same page replaces the old one.
/// `None` when the person already has `max` views on this page.
pub async fn save(
    conn: &mut PgConnection,
    user_id: i64,
    page: &str,
    name: &str,
    query: &str,
    max: i64,
) -> Result<Option<i64>, StoreError> {
    let id = sqlx::query_scalar!(
        "INSERT INTO saved_views (user_id, page, name, query)
         SELECT $1, $2, $3, $4
         WHERE (SELECT count(*) FROM saved_views
                WHERE user_id = $1 AND page = $2 AND lower(name) <> lower($3)) < $5
         ON CONFLICT (user_id, page, lower(name)) DO UPDATE SET name = $3, query = $4
         RETURNING id",
        user_id,
        page,
        name,
        query,
        max
    )
    .fetch_optional(&mut *conn)
    .await?;
    Ok(id)
}

impl Store {
    /// A person's views of a page, by name.
    pub async fn saved_views(&self, user_id: i64, page: &str) -> Result<Vec<SavedView>, StoreError> {
        let rows = sqlx::query_as!(
            SavedView,
            "SELECT id, name, query FROM saved_views
             WHERE user_id = $1 AND page = $2 ORDER BY lower(name)",
            user_id,
            page
        )
        .fetch_all(self.pool())
        .await?;
        Ok(rows)
    }

    /// Deletes a person's own view.
    pub async fn delete_saved_view(&self, user_id: i64, id: i64) -> Result<bool, StoreError> {
        let done = sqlx::query!(
            "DELETE FROM saved_views WHERE id = $1 AND user_id = $2",
            id,
            user_id
        )
        .execute(self.pool())
        .await?;
        Ok(done.rows_affected() == 1)
    }
}
