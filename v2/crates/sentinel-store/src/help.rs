//! Your own Help articles and their pictures (migration 0060). Developer
//! notes: `v2/docs/dev/help.md`.

use sqlx::PgConnection;

use crate::StoreError;

/// An article.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Article {
    /// Its address: `our-...`.
    pub slug: String,
    /// Title.
    pub title: String,
    /// Markdown.
    pub body: String,
    /// When it changed last (Unix seconds).
    pub updated_at: i64,
    /// Who changed it.
    pub updated_by: String,
}

/// Every article, by title.
pub async fn articles(conn: &mut PgConnection) -> Result<Vec<Article>, StoreError> {
    Ok(sqlx::query_as!(
        Article,
        r#"SELECT slug, title, body, extract(epoch FROM updated_at)::BIGINT AS "updated_at!", updated_by
           FROM help_articles ORDER BY lower(title)"#
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// One article, locked for a change with `lock`.
pub async fn article(conn: &mut PgConnection, slug: &str, lock: bool) -> Result<Option<Article>, StoreError> {
    if lock {
        sqlx::query!("SELECT id FROM help_articles WHERE slug = $1 FOR UPDATE", slug)
            .fetch_optional(&mut *conn)
            .await?;
    }
    Ok(sqlx::query_as!(
        Article,
        r#"SELECT slug, title, body, extract(epoch FROM updated_at)::BIGINT AS "updated_at!", updated_by
           FROM help_articles WHERE slug = $1"#,
        slug
    )
    .fetch_optional(&mut *conn)
    .await?)
}

/// An article's title.
pub async fn title(conn: &mut PgConnection, slug: &str) -> Result<Option<String>, StoreError> {
    Ok(
        sqlx::query_scalar!("SELECT title FROM help_articles WHERE slug = $1", slug)
            .fetch_optional(&mut *conn)
            .await?,
    )
}

/// Adds an article; `false`: the title or address is taken.
pub async fn add(
    conn: &mut PgConnection,
    slug: &str,
    title: &str,
    body: &str,
    by: &str,
) -> Result<bool, StoreError> {
    let done = sqlx::query!(
        "INSERT INTO help_articles (slug, title, body, updated_by) VALUES ($1, $2, $3, $4)
         ON CONFLICT DO NOTHING",
        slug,
        title,
        body,
        by
    )
    .execute(&mut *conn)
    .await?;
    Ok(done.rows_affected() == 1)
}

/// Whether another article has this title.
pub async fn title_taken(conn: &mut PgConnection, title: &str, except: &str) -> Result<bool, StoreError> {
    Ok(sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM help_articles WHERE lower(title) = lower($1) AND slug <> $2) AS "x!""#,
        title,
        except
    )
    .fetch_one(&mut *conn)
    .await?)
}

/// Changes an article. Its address stays, so links keep working.
pub async fn update(
    conn: &mut PgConnection,
    slug: &str,
    title: &str,
    body: &str,
    by: &str,
) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE help_articles SET title = $2, body = $3, updated_by = $4, updated_at = now() WHERE slug = $1",
        slug,
        title,
        body,
        by
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Deletes an article.
pub async fn delete(conn: &mut PgConnection, slug: &str) -> Result<(), StoreError> {
    sqlx::query!("DELETE FROM help_articles WHERE slug = $1", slug)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// What uses an article as its runbook, in words, at most five.
pub async fn uses(conn: &mut PgConnection, slug: &str) -> Result<Vec<String>, StoreError> {
    Ok(sqlx::query_scalar!(
        r#"SELECT u.what AS "what!" FROM (
               SELECT 'the folder ' || f.name AS what FROM folder_settings s JOIN folders f ON f.id = s.folder_id
               WHERE s.key = 'help.runbook' AND s.value = to_jsonb($1::TEXT)
               UNION ALL
               SELECT 'the host ' || h.name FROM host_settings s JOIN hosts h ON h.id = s.host_id
               WHERE s.key = 'help.runbook' AND s.value = to_jsonb($1::TEXT)
               UNION ALL
               SELECT 'a rule in Thresholds and settings' FROM rules r
               WHERE r.settings -> 'help.runbook' = to_jsonb($1::TEXT)
               UNION ALL
               SELECT 'the service ' || s.name || ' on ' || h.name FROM services s JOIN hosts h ON h.id = s.host_id
               WHERE s.runbook = $1
           ) u ORDER BY 1 LIMIT 5"#,
        slug
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Keeps a picture; its id.
pub async fn add_image(conn: &mut PgConnection, kind: &str, data: &[u8]) -> Result<i64, StoreError> {
    Ok(sqlx::query_scalar!(
        "INSERT INTO help_images (kind, data) VALUES ($1, $2) RETURNING id",
        kind,
        data
    )
    .fetch_one(&mut *conn)
    .await?)
}

/// How many bytes all pictures have.
pub async fn image_bytes(conn: &mut PgConnection) -> Result<i64, StoreError> {
    Ok(
        sqlx::query_scalar!(
            r#"SELECT coalesce(sum(octet_length(data)), 0)::BIGINT AS "n!" FROM help_images"#
        )
        .fetch_one(&mut *conn)
        .await?,
    )
}

/// A picture: its kind and bytes.
pub async fn image(conn: &mut PgConnection, id: i64) -> Result<Option<(String, Vec<u8>)>, StoreError> {
    Ok(
        sqlx::query!("SELECT kind, data FROM help_images WHERE id = $1", id)
            .fetch_optional(&mut *conn)
            .await?
            .map(|r| (r.kind, r.data)),
    )
}

/// Removes pictures that no article shows. New ones get a day, since they
/// are added before the article is saved.
pub async fn sweep_images(conn: &mut PgConnection) -> Result<(), StoreError> {
    sqlx::query!(
        "DELETE FROM help_images i WHERE i.created_at < now() - INTERVAL '1 day' AND NOT EXISTS (
             SELECT 1 FROM help_articles a WHERE a.body ~ ('/help/images/' || i.id || '(\\D|$)'))"
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// A service's own runbook.
pub async fn service_runbook(conn: &mut PgConnection, service: i64) -> Result<Option<String>, StoreError> {
    Ok(
        sqlx::query_scalar!("SELECT runbook FROM services WHERE id = $1", service)
            .fetch_optional(&mut *conn)
            .await?
            .flatten(),
    )
}

/// Sets it; `None`: the host's counts.
pub async fn set_service_runbook(
    conn: &mut PgConnection,
    service: i64,
    slug: Option<&str>,
) -> Result<(), StoreError> {
    sqlx::query!("UPDATE services SET runbook = $2 WHERE id = $1", service, slug)
        .execute(&mut *conn)
        .await?;
    Ok(())
}
