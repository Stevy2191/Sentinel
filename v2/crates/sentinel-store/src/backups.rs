//! What became of each backup (migration 0110), and what a backup has to
//! know about the database it is made from. Developer notes:
//! `v2/docs/dev/backups.md`.

use sqlx::PgConnection;

use crate::{MIGRATOR, Store, StoreError};

/// A finished backup, or one that failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    /// `nightly`, `manual` or `update`.
    pub reason: String,
    /// `full` or `settings`.
    pub contents: String,
    /// Who asked; empty for Sentinel itself.
    pub asked_by: String,
    /// Unix seconds.
    pub started_at: i64,
    /// Unix seconds.
    pub finished_at: i64,
    /// The file; `None` when it failed.
    pub file: Option<String>,
    /// Its size.
    pub bytes: Option<i64>,
    /// Why it failed.
    pub error: Option<String>,
}

/// Records one.
pub async fn record(conn: &mut PgConnection, r: &Run) -> Result<(), StoreError> {
    sqlx::query!(
        "INSERT INTO backup_runs (reason, contents, asked_by, started_at, finished_at, file, bytes, error)
         VALUES ($1, $2, $3, to_timestamp($4::BIGINT), to_timestamp($5::BIGINT), $6, $7, left($8, 2000))",
        r.reason,
        r.contents,
        r.asked_by,
        r.started_at,
        r.finished_at,
        r.file,
        r.bytes,
        r.error
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// The last ones, newest first.
pub async fn recent(conn: &mut PgConnection, limit: i64) -> Result<Vec<Run>, StoreError> {
    let rows = sqlx::query_as!(
        Run,
        r#"SELECT reason, contents, asked_by,
                  extract(epoch FROM started_at)::BIGINT AS "started_at!",
                  extract(epoch FROM finished_at)::BIGINT AS "finished_at!",
                  file, bytes, error
           FROM backup_runs ORDER BY started_at DESC, id DESC LIMIT $1"#,
        limit
    )
    .fetch_all(conn)
    .await?;
    Ok(rows)
}

/// Forgets what is older than a year.
pub async fn purge(conn: &mut PgConnection) -> Result<(), StoreError> {
    sqlx::query!("DELETE FROM backup_runs WHERE started_at < now() - INTERVAL '400 days'")
        .execute(conn)
        .await?;
    Ok(())
}

/// The versions a restore has to match.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Versions {
    /// The newest migration.
    pub schema: i64,
    /// PostgreSQL.
    pub postgres: String,
    /// TimescaleDB.
    pub timescale: String,
}

impl Store {
    /// The versions of this database; `None` when it is still empty.
    pub async fn versions(&self) -> Result<Option<Versions>, StoreError> {
        let (Some(schema), Some(timescale)) = (self.schema_version().await?, self.timescale_version().await?)
        else {
            return Ok(None);
        };
        let postgres = sqlx::query_scalar!(r#"SELECT current_setting('server_version') AS "v!""#)
            .fetch_one(self.pool())
            .await?;
        Ok(Some(Versions {
            schema,
            postgres: postgres.split_whitespace().next().unwrap_or_default().to_owned(),
            timescale,
        }))
    }

    /// Whether [`Store::migrate`] would change a database that is in use
    /// already.
    pub async fn needs_migration(&self) -> Result<bool, StoreError> {
        if self.schema_version().await?.is_none() {
            return Ok(false);
        }
        // Not a macro, see `schema_version`.
        let applied: Vec<i64> = sqlx::query_scalar("SELECT version FROM _sqlx_migrations WHERE success")
            .fetch_all(self.pool())
            .await?;
        Ok(MIGRATOR.iter().any(|m| !applied.contains(&m.version)))
    }
}
