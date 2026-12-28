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
        .execute(&mut *conn)
        .await?;
    sqlx::query!("DELETE FROM backup_trials WHERE started_at < now() - INTERVAL '400 days'")
        .execute(conn)
        .await?;
    Ok(())
}

/// A backup that was restored to see whether it can be, and thrown away.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trial {
    /// The backup's file.
    pub file: String,
    /// Unix seconds.
    pub started_at: i64,
    /// Unix seconds.
    pub finished_at: i64,
    /// Hosts in it; `None` when it failed.
    pub hosts: Option<i64>,
    /// Why it failed.
    pub error: Option<String>,
}

/// Records one.
pub async fn record_trial(conn: &mut PgConnection, t: &Trial) -> Result<(), StoreError> {
    sqlx::query!(
        "INSERT INTO backup_trials (file, started_at, finished_at, hosts, error)
         VALUES ($1, to_timestamp($2::BIGINT), to_timestamp($3::BIGINT), $4, left($5, 2000))",
        t.file,
        t.started_at,
        t.finished_at,
        t.hosts,
        t.error
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// The last trial of each backup, newest first.
pub async fn trials(conn: &mut PgConnection) -> Result<Vec<Trial>, StoreError> {
    let rows = sqlx::query_as!(
        Trial,
        r#"SELECT file,
                  extract(epoch FROM started_at)::BIGINT AS "started_at!",
                  extract(epoch FROM finished_at)::BIGINT AS "finished_at!",
                  hosts, error
           FROM (SELECT DISTINCT ON (file) * FROM backup_trials ORDER BY file, started_at DESC, id DESC) t
           ORDER BY started_at DESC, id DESC"#
    )
    .fetch_all(conn)
    .await?;
    Ok(rows)
}

/// How the copies elsewhere are doing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Copies {
    /// Where, in words.
    pub place: String,
    /// The last time that every backup was there (Unix seconds).
    pub ok_at: Option<i64>,
    /// How many were there then.
    pub files: i64,
    /// Their size.
    pub bytes: i64,
    /// Why it fails now.
    pub error: Option<String>,
}

/// Records that every backup is at `place`.
pub async fn copied(conn: &mut PgConnection, place: &str, files: i64, bytes: i64) -> Result<(), StoreError> {
    sqlx::query!(
        "INSERT INTO backup_copies (place, ok_at, files, bytes) VALUES ($1, now(), $2, $3)
         ON CONFLICT (one) DO UPDATE
         SET place = excluded.place, ok_at = excluded.ok_at, files = excluded.files,
             bytes = excluded.bytes, failing_since = NULL, error = NULL",
        place,
        files,
        bytes
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// Records that copying to `place` failed. What was said of another place
/// goes.
pub async fn copying_failed(conn: &mut PgConnection, place: &str, error: &str) -> Result<(), StoreError> {
    sqlx::query!(
        "INSERT INTO backup_copies AS c (place, failing_since, error) VALUES ($1, now(), left($2, 2000))
         ON CONFLICT (one) DO UPDATE
         SET place = excluded.place, error = excluded.error,
             failing_since = CASE WHEN c.place = excluded.place
                                  THEN COALESCE(c.failing_since, now()) ELSE now() END,
             ok_at = CASE WHEN c.place = excluded.place THEN c.ok_at END,
             files = CASE WHEN c.place = excluded.place THEN c.files ELSE 0 END,
             bytes = CASE WHEN c.place = excluded.place THEN c.bytes ELSE 0 END",
        place,
        error
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// Reads [`Copies`]; `None` when none were made yet.
pub async fn copies(conn: &mut PgConnection) -> Result<Option<Copies>, StoreError> {
    let row = sqlx::query_as!(
        Copies,
        "SELECT place, extract(epoch FROM ok_at)::BIGINT AS ok_at, files, bytes, error FROM backup_copies"
    )
    .fetch_optional(conn)
    .await?;
    Ok(row)
}

/// How the backups are doing, for Sentinel's check of itself.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Doing {
    /// Whether one is made every night.
    pub nightly: bool,
    /// The newest one that worked (Unix seconds).
    pub made_at: Option<i64>,
    /// Why the last one failed; `None` when it worked.
    pub failed: Option<String>,
    /// From when on there should have been one: the first account, the
    /// update that brought backups, or the last restore.
    pub since: Option<i64>,
    /// Why the last trial failed; `None` when it worked.
    pub trial_failed: Option<String>,
    /// Why copying them elsewhere has failed for over two hours.
    pub copies_failed: Option<String>,
}

/// Reads [`Doing`].
pub async fn doing(conn: &mut PgConnection) -> Result<Doing, StoreError> {
    let r = sqlx::query!(
        r#"SELECT COALESCE((SELECT value FROM settings WHERE key = 'backup.nightly') <> 'false', true) AS "nightly!",
                  (SELECT extract(epoch FROM max(started_at))::BIGINT FROM backup_runs WHERE error IS NULL) AS made_at,
                  (SELECT error FROM backup_runs ORDER BY started_at DESC, id DESC LIMIT 1) AS failed,
                  (SELECT error FROM backup_trials ORDER BY started_at DESC, id DESC LIMIT 1) AS trial_failed,
                  (SELECT error FROM backup_copies
                   WHERE failing_since < now() - INTERVAL '2 hours'
                     AND EXISTS (SELECT 1 FROM settings WHERE key = 'backup.copies' AND value <> '"none"'))
                      AS copies_failed,
                  (SELECT extract(epoch FROM min(created_at))::BIGINT FROM users) AS first_account,
                  (SELECT extract(epoch FROM max(at))::BIGINT FROM restores) AS restored_at"#
    )
    .fetch_one(&mut *conn)
    .await?;
    // Not a macro: sqlx's own table.
    let updated: Option<i64> = sqlx::query_scalar(
        "SELECT extract(epoch FROM installed_on)::BIGINT FROM _sqlx_migrations WHERE version = 112",
    )
    .fetch_optional(conn)
    .await?;
    Ok(Doing {
        nightly: r.nightly,
        made_at: r.made_at,
        failed: r.failed,
        // Nobody has an account: nothing to lose yet.
        since: r
            .first_account
            .map(|a| a.max(updated.unwrap_or(0)).max(r.restored_at.unwrap_or(0))),
        trial_failed: r.trial_failed,
        copies_failed: r.copies_failed,
    })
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
