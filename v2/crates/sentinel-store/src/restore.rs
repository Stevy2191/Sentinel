//! A restore, as far as the database server is concerned: a backup goes into
//! a database of its own beside the one in use, and only when it is complete
//! and checked do the two change names. The one that was in use stays for a
//! week as `<name>_before_restore`. Developer notes: `v2/docs/dev/backups.md`.
//!
//! Names of databases cannot be parameters, so these statements are put
//! together here, with [`quoted`] names that come from the configuration.

use std::time::Duration;

use serde_json::json;
use sqlx::postgres::{PgConnectOptions, PgConnection};
use sqlx::{AssertSqlSafe, ConnectOptions, Connection};

use crate::{DbConfig, MIGRATOR, Store, StoreError};

const RESTORING: &str = "_restoring";
const BEFORE: &str = "_before_restore";
/// PostgreSQL cuts longer names off.
const MAX_NAME: usize = 63;
/// How long the database from before a restore stays.
pub const KEEP_BEFORE_DAYS: i64 = 7;
/// "rest": one restore of a database at a time.
const LOCK: i32 = 0x7265_7374;

/// Why a restore cannot go on.
#[derive(Debug, thiserror::Error)]
pub enum RestoreError {
    /// Another one runs.
    #[error("another restore is running; wait until it is done")]
    Busy,
    /// A name that leaves no room for the others.
    #[error("the database name {0:?} cannot be used: Sentinel needs a database of its own, with a name of up to {max} characters", max = MAX_NAME - BEFORE.len())]
    BadName(String),
    /// The database user may not make databases.
    #[error(
        "the database user {0:?} may not create databases; a restore needs that. As a PostgreSQL administrator, run: ALTER USER \"{0}\" SUPERUSER"
    )]
    NotAllowed(String),
    /// The backup needs a TimescaleDB that is not there.
    #[error(
        "this backup needs TimescaleDB {needs}, and the database server has {has}. Start the database with \
         the image timescale/timescaledb:{needs}-pg16, restore, and update it afterwards"
    )]
    Timescale {
        /// The version it was made with.
        needs: String,
        /// The newest one there is.
        has: String,
    },
    /// There is nothing to go back to.
    #[error(
        "there is no database from before a restore to go back to; it is kept for {KEEP_BEFORE_DAYS} days"
    )]
    NothingBefore,
    /// The databases stayed in use.
    #[error("the databases could not change places, because something stays connected to them")]
    InUse,
    /// The database.
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl From<sqlx::Error> for RestoreError {
    fn from(e: sqlx::Error) -> Self {
        Self::Store(e.into())
    }
}

fn quoted(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

/// The newest migration this version knows.
pub fn newest_migration() -> i64 {
    MIGRATOR.iter().map(|m| m.version).max().unwrap_or_default()
}

/// The database server, seen from outside Sentinel's own database.
pub struct Databases {
    conn: PgConnection,
    options: PgConnectOptions,
    name: String,
}

/// What came with a backup and has to be known afterwards.
#[derive(Debug, Clone)]
pub struct Restored {
    /// When the backup was made, Unix seconds.
    pub backup_at: i64,
    /// `full` or `settings`.
    pub contents: String,
    /// The file.
    pub file: String,
    /// Who asked; empty for the command.
    pub asked_by: String,
}

impl Databases {
    /// Connects, and makes sure that no other restore runs.
    pub async fn connect(config: &DbConfig) -> Result<Self, RestoreError> {
        // Its notices are about what is meant to happen here.
        let options = config.options()?.options([("client_min_messages", "error")]);
        let name = options
            .get_database()
            .unwrap_or_else(|| options.get_username())
            .to_owned();
        if name.len() > MAX_NAME - BEFORE.len()
            || ["postgres", "template0", "template1"].contains(&name.as_str())
        {
            return Err(RestoreError::BadName(name));
        }
        // Every PostgreSQL server has this one.
        let mut conn = options.clone().database("postgres").connect().await?;
        let (user, may): (String, bool) = sqlx::query_as(
            "SELECT rolname::text, rolsuper OR rolcreatedb FROM pg_roles WHERE rolname = current_user",
        )
        .fetch_one(&mut conn)
        .await?;
        if !may {
            return Err(RestoreError::NotAllowed(user));
        }
        let free: bool = sqlx::query_scalar("SELECT pg_try_advisory_lock($1, hashtext($2))")
            .bind(LOCK)
            .bind(&name)
            .fetch_one(&mut conn)
            .await?;
        if !free {
            return Err(RestoreError::Busy);
        }
        Ok(Self { conn, options, name })
    }

    fn named(&self, end: &str) -> String {
        format!("{}{end}", self.name)
    }

    /// The database a backup goes into.
    pub fn restoring(&self) -> String {
        self.named(RESTORING)
    }

    async fn run(&mut self, sql: String) -> Result<(), sqlx::Error> {
        sqlx::raw_sql(AssertSqlSafe(sql)).execute(&mut self.conn).await?;
        Ok(())
    }

    async fn exists(&mut self, name: &str) -> Result<bool, sqlx::Error> {
        sqlx::query_scalar("SELECT EXISTS (SELECT FROM pg_database WHERE datname = $1)")
            .bind(name)
            .fetch_one(&mut self.conn)
            .await
    }

    /// Makes an empty database with TimescaleDB ready to take a dump.
    pub async fn prepare(&mut self, timescale: &str) -> Result<(), RestoreError> {
        let there: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT FROM pg_available_extension_versions
                            WHERE name = 'timescaledb' AND version = $1)",
        )
        .bind(timescale)
        .fetch_one(&mut self.conn)
        .await?;
        if !there {
            let has: Option<String> = sqlx::query_scalar(
                "SELECT default_version FROM pg_available_extensions WHERE name = 'timescaledb'",
            )
            .fetch_optional(&mut self.conn)
            .await?;
            let has = has.ok_or(StoreError::TimescaleMissing)?;
            let needs = timescale.to_owned();
            return Err(RestoreError::Timescale { needs, has });
        }
        self.abandon().await?;
        let new = quoted(&self.restoring());
        self.run(format!("CREATE DATABASE {new} TEMPLATE template0"))
            .await?;
        let mut inside = self.inside().await?;
        // One that is there under this name, so it holds nothing to escape.
        let sql = format!("CREATE EXTENSION timescaledb VERSION '{timescale}'");
        sqlx::raw_sql(AssertSqlSafe(sql)).execute(&mut inside).await?;
        sqlx::raw_sql("SELECT timescaledb_pre_restore()")
            .execute(&mut inside)
            .await?;
        inside.close().await?;
        Ok(())
    }

    async fn inside(&self) -> Result<PgConnection, sqlx::Error> {
        self.options.clone().database(&self.restoring()).connect().await
    }

    /// The dump is in: brings the database into service, and to this
    /// version's migrations.
    pub async fn open_restored(
        &mut self,
        settings_only: bool,
        backup_at: i64,
    ) -> Result<Store, RestoreError> {
        let mut inside = self.inside().await?;
        sqlx::raw_sql("SELECT timescaledb_post_restore()")
            .execute(&mut inside)
            .await?;
        if settings_only {
            // The catalog came with the list of chunks, but not their rows.
            let tables: Vec<String> = sqlx::query_scalar(
                "SELECT format('%I.%I', hypertable_schema, hypertable_name)
                 FROM timescaledb_information.hypertables
                 UNION ALL
                 SELECT format('%I.%I', view_schema, view_name)
                 FROM timescaledb_information.continuous_aggregates",
            )
            .fetch_all(&mut inside)
            .await?;
            for t in tables {
                sqlx::query(
                    "SELECT drop_chunks($1::text::regclass, older_than => now() + interval '100 years')",
                )
                .bind(t)
                .execute(&mut inside)
                .await?;
            }
        }
        inside.close().await?;
        let store = Store::from_options(self.options.clone().database(&self.restoring()), 4).await?;
        store.migrate().await?;
        if !settings_only {
            store.catch_up_averages(backup_at).await?;
        }
        // A dump has no statistics; without them the first queries are slow.
        sqlx::raw_sql("ANALYZE")
            .execute(store.pool())
            .await
            .map_err(StoreError::from)?;
        Ok(store)
    }

    /// Removes a database that did not make it.
    pub async fn abandon(&mut self) -> Result<(), RestoreError> {
        let new = quoted(&self.restoring());
        self.run(format!("DROP DATABASE IF EXISTS {new} WITH (FORCE)"))
            .await?;
        Ok(())
    }

    /// Puts the restored database in the place of the one in use, which is
    /// kept. All connections to both end; Sentinel starts anew then (see
    /// [`Store::replaced`]).
    pub async fn swap(&mut self, restored: Store) -> Result<(), RestoreError> {
        restored.pool().close().await;
        let before = quoted(&self.named(BEFORE));
        self.run(format!("DROP DATABASE IF EXISTS {before} WITH (FORCE)"))
            .await?;
        let new = self.restoring();
        self.change_places(&new).await
    }

    /// Goes back to the database from before the restore. The restored one
    /// is kept in turn.
    pub async fn undo(&mut self) -> Result<(), RestoreError> {
        let before = self.named(BEFORE);
        if !self.exists(&before).await? {
            return Err(RestoreError::NothingBefore);
        }
        // Left by a restore that broke off; its name is needed for a moment.
        self.abandon().await?;
        self.change_places(&before).await
    }

    /// `new` becomes the database in use, and the one in use the one before.
    async fn change_places(&mut self, new: &str) -> Result<(), RestoreError> {
        let (name, aside) = (self.name.clone(), self.named(BEFORE));
        let has_old = self.exists(&name).await?;
        let mut both = vec![new.to_owned()];
        if has_old {
            both.push(name.clone());
        }
        let renamed = self.rename(&both, new, &name, &aside, has_old).await;
        // The one in use opens again, whichever that is now.
        let opened = self.allow(&name, true).await;
        renamed?;
        opened?;
        // The server does it too when it starts, in case this process ends with
        // the container.
        let store = Store::from_options(self.options.clone(), 1).await?;
        if !store.ensure_worker().await? {
            tracing::warn!("TimescaleDB's background worker did not start; restart the database container");
        }
        store.pool().close().await;
        Ok(())
    }

    async fn allow(&mut self, name: &str, yes: bool) -> Result<(), sqlx::Error> {
        let name = quoted(name);
        self.run(format!("ALTER DATABASE {name} ALLOW_CONNECTIONS {yes}"))
            .await
    }

    async fn rename(
        &mut self,
        both: &[String],
        new: &str,
        name: &str,
        aside: &str,
        has_old: bool,
    ) -> Result<(), RestoreError> {
        // Nobody comes back in: not Sentinel, not TimescaleDB's own workers.
        for d in both {
            self.allow(d, false).await?;
        }
        let mut sql = "BEGIN;".to_owned();
        if has_old {
            // Through a name of its own, for `aside` may be `new`.
            let (old, moving) = (quoted(name), quoted(&self.named("_moving")));
            sql += &format!("ALTER DATABASE {old} RENAME TO {moving};");
            sql += &format!("ALTER DATABASE {} RENAME TO {old};", quoted(new));
            sql += &format!("ALTER DATABASE {moving} RENAME TO {};", quoted(aside));
            // When it was set aside, for `forget_before_restore`.
            sql += &format!(
                "DO $$ BEGIN EXECUTE format('COMMENT ON DATABASE %I IS %L', '{}', \
                 'sentinel: set aside ' || extract(epoch FROM now())::bigint); END $$;",
                aside.replace('\'', "''")
            );
        } else {
            sql += &format!("ALTER DATABASE {} RENAME TO {};", quoted(new), quoted(name));
        }
        sql += "COMMIT;";
        for _ in 0..40 {
            sqlx::query("SELECT pg_terminate_backend(pid) FROM pg_stat_activity WHERE datname = ANY($1)")
                .bind(both)
                .execute(&mut self.conn)
                .await?;
            match self.run(sql.clone()).await {
                Ok(()) => return Ok(()),
                // object_in_use: a connection is still on its way out.
                Err(sqlx::Error::Database(e)) if e.code().as_deref() == Some("55006") => {
                    self.run("ROLLBACK".to_owned()).await?;
                    tokio::time::sleep(Duration::from_millis(250)).await;
                }
                Err(e) => {
                    let _ = self.run("ROLLBACK".to_owned()).await;
                    return Err(e.into());
                }
            }
        }
        Err(RestoreError::InUse)
    }
}

impl Store {
    /// The averages are worked out every few minutes, for the last hour or
    /// day only. What came in just before the backup was not in them yet, and
    /// is too old for that now: without this the graphs would have a gap.
    async fn catch_up_averages(&self, backup_at: i64) -> Result<(), StoreError> {
        // Each is made from the one before it.
        let views: Vec<String> = sqlx::query_scalar(
            "SELECT format('%I.%I', user_view_schema, user_view_name)
             FROM _timescaledb_catalog.continuous_agg ORDER BY mat_hypertable_id",
        )
        .fetch_all(self.pool())
        .await?;
        for view in views {
            // TimescaleDB may be at the same one, which it began with at once.
            let mut tries = 0;
            // Not older than that: where measurements are gone already, it
            // would remove their averages too. Not in a transaction either.
            while let Err(e) = sqlx::query(
                "CALL refresh_continuous_aggregate($1::text::regclass,
                      to_timestamp($2::bigint) - interval '3 days', now())",
            )
            .bind(&view)
            .bind(backup_at)
            .execute(self.pool())
            .await
            {
                tries += 1;
                if tries == 10 {
                    return Err(e.into());
                }
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        }
        Ok(())
    }

    /// Makes sure that TimescaleDB's worker of this database runs, and says
    /// whether it does. It ends with the other connections in a restore and
    /// does not come back by itself; without it nothing is compressed,
    /// averaged or removed until PostgreSQL starts again.
    pub async fn ensure_worker(&self) -> Result<bool, StoreError> {
        // Not macros: PostgreSQL's and TimescaleDB's own.
        for _ in 0..20 {
            let runs: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT FROM pg_stat_activity WHERE datname = current_database()
                                AND backend_type = 'TimescaleDB Background Worker Scheduler')",
            )
            .fetch_one(self.pool())
            .await?;
            if runs {
                return Ok(true);
            }
            sqlx::raw_sql("SELECT _timescaledb_functions.start_background_workers()")
                .execute(self.pool())
                .await?;
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        Ok(false)
    }

    /// Prepares a restored database for its new life, in it: what was on its
    /// way out when the backup was made is not sent again, and the restore is
    /// on record. Who opens it next reads that in the audit log too.
    pub async fn settle_restored(&self, r: &Restored) -> Result<(), StoreError> {
        let mut tx = self.pool().begin().await?;
        sqlx::query!("UPDATE notifications SET state = 'canceled', finished_at = now() WHERE state IN ('queued', 'sending')")
            .execute(&mut *tx)
            .await?;
        sqlx::query!("UPDATE webhook_deliveries SET state = 'canceled', finished_at = now() WHERE state IN ('queued', 'sending')")
            .execute(&mut *tx)
            .await?;
        sqlx::query!("DELETE FROM alert_updates")
            .execute(&mut *tx)
            .await?;
        // A ticket that was about to be opened may well have been.
        sqlx::query!("DELETE FROM ticket_jobs").execute(&mut *tx).await?;
        sqlx::query!("UPDATE tickets SET state = 'canceled' WHERE state = 'new'")
            .execute(&mut *tx)
            .await?;
        sqlx::query!(
            "INSERT INTO restores (backup_at, contents, file, asked_by)
             VALUES (to_timestamp($1::BIGINT), $2, $3, $4)",
            r.backup_at,
            r.contents,
            r.file,
            r.asked_by
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        self.audit(
            &crate::audit::Actor::system(if r.asked_by.is_empty() {
                "restore command"
            } else {
                &r.asked_by
            }),
            &crate::audit::Origin::default(),
            &crate::audit::AuditEvent {
                action: "backup.restore",
                outcome: crate::audit::Outcome::Success,
                target: None,
                detail: json!({ "file": r.file, "backup_made_at": r.backup_at, "contents": r.contents }),
            },
        )
        .await?;
        Ok(())
    }

    /// How many hosts and people there are, to say what was restored.
    pub async fn restored_counts(&self) -> Result<(i64, i64), StoreError> {
        let r = sqlx::query!(
            r#"SELECT (SELECT count(*) FROM hosts) AS "hosts!", (SELECT count(*) FROM users) AS "people!""#
        )
        .fetch_one(self.pool())
        .await?;
        Ok((r.hosts, r.people))
    }

    /// Removes the database from before a restore when its week is over;
    /// says whether it did.
    pub async fn forget_before_restore(&self) -> Result<bool, StoreError> {
        // Not a macro: PostgreSQL's own tables.
        let name: Option<String> = sqlx::query_scalar(
            "SELECT datname::text FROM pg_database
             WHERE datname = current_database() || $1
               AND substring(shobj_description(oid, 'pg_database') FROM '^sentinel: set aside (\\d+)$')::bigint
                   < extract(epoch FROM now() - make_interval(days => $2))",
        )
        .bind(BEFORE)
        .bind(i32::try_from(KEEP_BEFORE_DAYS).unwrap_or(7))
        .fetch_optional(self.pool())
        .await?;
        let Some(name) = name else { return Ok(false) };
        sqlx::raw_sql(AssertSqlSafe(format!(
            "DROP DATABASE {} WITH (FORCE)",
            quoted(&name)
        )))
        .execute(self.pool())
        .await?;
        Ok(true)
    }
}
