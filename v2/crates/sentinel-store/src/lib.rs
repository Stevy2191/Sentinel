//! Database access for the Sentinel 2 server: the PostgreSQL connection pool,
//! the embedded migrations and (as later tasks add them) the queries.
//!
//! The server calls [`Store::connect`] and then [`Store::migrate`] before it
//! listens (#62), so a running server always has an up-to-date schema.
//! Developer notes: `v2/docs/dev/database.md`.

use std::str::FromStr;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

pub mod address_use;
pub mod agents;
pub mod alerts;
pub mod api_tokens;
pub mod assistants;
pub mod audit;
pub mod auto_add;
pub mod backups;
pub mod certificates;
pub mod circuits;
pub mod comments;
pub mod config_rules;
pub mod config_versions;
pub mod connected;
pub mod credentials;
pub mod custom_fields;
pub mod device_configs;
pub mod device_offers;
pub mod device_profiles;
pub mod device_values;
pub mod directory;
pub mod discovery;
pub mod downtime_series;
pub mod downtimes;
pub mod find;
pub mod first_run;
pub mod folders;
pub mod found_parents;
pub mod front_panels;
pub mod graphs;
pub mod health;
pub mod help;
pub mod history;
pub mod host_groups;
pub mod host_inventory;
pub mod host_parents;
pub mod hosts;
pub mod interfaces;
pub mod ip_sla;
pub mod jacks;
pub mod labels;
pub mod latency;
pub mod lines;
pub mod links;
pub mod links_between;
pub mod locks;
pub mod map_changes;
pub mod maps;
pub mod metrics;
pub mod mfa;
pub mod mib_files;
pub mod microsoft;
pub mod moved;
pub mod nagios;
pub mod neighbors;
pub mod on_call;
pub mod outside;
pub mod outside_routes;
pub mod overview;
pub mod overview_boxes;
pub mod overview_pages;
pub mod passkeys;
pub mod pending_changes;
pub mod port_traffic;
pub mod problem_list;
pub mod problems;
pub mod redundancy;
pub mod reports;
pub mod restore;
pub mod retired;
pub mod roles;
pub mod rules;
pub mod service_dependencies;
pub mod services;
pub mod sessions;
pub mod settings;
pub mod snmp_devices;
pub mod ssh_keys;
pub mod stations;
pub mod status;
pub mod tags;
pub mod telling;
#[doc(hidden)]
pub mod testing;
pub mod tickets;
pub mod time_periods;
pub mod tool_runs;
pub mod triggers;
pub mod tunnels;
pub mod uptime;
pub mod user_credentials;
pub mod user_groups;
pub mod users;
pub mod views;
pub mod virt;
pub mod webhooks;
pub mod whereabouts;

use sqlx::migrate::{MigrateError, Migrator};
use sqlx::postgres::{PgConnectOptions, PgPool, PgPoolOptions};

/// The migrations in `v2/migrations`, compiled into the binary.
pub static MIGRATOR: Migrator = sqlx::migrate!("../../migrations");

/// How to reach the database.
#[derive(Clone)]
pub struct DbConfig {
    /// A `postgres://` URL. It can hold a password, so it is never logged
    /// or shown; use [`DbConfig::describe`] for messages.
    pub url: String,
    /// A password that replaces any password in [`DbConfig::url`]. It is
    /// passed as is, so it may hold characters a URL would need escaped
    /// (`/`, `@`, `:`, `#`, `%`).
    pub password: Option<String>,
    /// Largest number of pooled connections.
    pub max_connections: u32,
    /// How long [`Store::connect`] keeps retrying before it gives up, so the
    /// server can start before the database is ready (as in Docker Compose).
    pub wait: Duration,
}

impl DbConfig {
    /// A config with the defaults: 20 connections, wait up to 60 seconds.
    pub fn new(url: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            password: None,
            max_connections: 20,
            wait: Duration::from_secs(60),
        }
    }

    fn options(&self) -> Result<PgConnectOptions, StoreError> {
        let options = PgConnectOptions::from_str(&self.url)
            // sqlx's parse errors can quote the URL; keep only the kind.
            .map_err(|e| StoreError::BadUrl(url_error_kind(&e)))?
            .application_name("sentinel");
        Ok(match &self.password {
            Some(password) => options.password(password),
            None => options,
        })
    }

    /// `host:port/database`, without user or password, for messages.
    pub fn describe(&self) -> String {
        match PgConnectOptions::from_str(&self.url) {
            Ok(o) => format!(
                "{}:{}/{}",
                o.get_host(),
                o.get_port(),
                o.get_database().unwrap_or("(default)")
            ),
            Err(_) => "(unparsable database URL)".to_owned(),
        }
    }
}

// The URL can hold a password: never print it, even in debug output.
impl std::fmt::Debug for DbConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DbConfig")
            .field("target", &self.describe())
            .field("max_connections", &self.max_connections)
            .field("wait", &self.wait)
            .finish()
    }
}

/// Everything that can go wrong in the store, worded for an administrator
/// reading the server's startup log.
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    /// The URL could not be parsed. The URL itself is left out on purpose.
    #[error("the database URL is not valid: {0}")]
    BadUrl(String),
    /// The database did not answer within [`DbConfig::wait`].
    #[error("could not connect to the database at {target} within {waited:?}: {source}")]
    Connect {
        /// `host:port/database`.
        target: String,
        /// How long we tried.
        waited: Duration,
        /// The last error.
        source: sqlx::Error,
    },
    /// The PostgreSQL server has no TimescaleDB extension package.
    #[error(
        "TimescaleDB is not installed on this PostgreSQL server. Sentinel needs \
         PostgreSQL 16 with TimescaleDB (for example the timescale/timescaledb:2.x-pg16 image)"
    )]
    TimescaleMissing,
    /// TimescaleDB is installed but not loaded at server start.
    #[error(
        "TimescaleDB is installed but not loaded. Add timescaledb to \
         shared_preload_libraries in postgresql.conf and restart PostgreSQL"
    )]
    TimescaleNotPreloaded,
    /// The database was migrated by a newer Sentinel than this one.
    #[error(
        "the database has migration {0}, which this version of Sentinel does not know: \
         it was upgraded by a newer Sentinel. Run that version, or restore a backup \
         taken before the upgrade"
    )]
    DatabaseTooNew(i64),
    /// A migration that was already applied has since been edited.
    #[error(
        "migration {0} was changed after it was applied to this database. Applied \
         migrations must never be edited; this build is broken, do not start it"
    )]
    MigrationEdited(i64),
    /// Any other migration failure.
    #[error("database migration failed: {0}")]
    Migrate(MigrateError),
    /// A query failed.
    #[error("database query failed: {0}")]
    Query(#[from] sqlx::Error),
}

impl StoreError {
    /// The constraint or unique index name, if this is a unique violation
    /// (a duplicate user name, for example).
    pub fn unique_violation(&self) -> Option<&str> {
        match self {
            Self::Query(sqlx::Error::Database(e)) if e.is_unique_violation() => {
                Some(e.constraint().unwrap_or(""))
            }
            _ => None,
        }
    }

    /// Whether something else still refers to the row (or it refers to one
    /// that is not there).
    pub fn foreign_key_violation(&self) -> bool {
        matches!(self, Self::Query(sqlx::Error::Database(e)) if e.is_foreign_key_violation())
    }
}

impl From<MigrateError> for StoreError {
    fn from(e: MigrateError) -> Self {
        match e {
            MigrateError::VersionMissing(v) => Self::DatabaseTooNew(v),
            MigrateError::VersionMismatch(v) => Self::MigrationEdited(v),
            other => Self::Migrate(other),
        }
    }
}

/// The database handle the server passes around. Cheap to clone.
#[derive(Clone, Debug)]
pub struct Store {
    pool: PgPool,
    replaced: tokio::sync::watch::Receiver<bool>,
}

/// Pool options whose connections all go to one and the same database. A
/// restore puts another one in its place under the same name and ends every
/// connection; what this process still knows is about the old one, so it
/// gets no new connection and has to start anew. Says when that happens.
fn one_database(max_connections: u32) -> (PgPoolOptions, tokio::sync::watch::Receiver<bool>) {
    let (tell, replaced) = tokio::sync::watch::channel(false);
    let (tell, first) = (Arc::new(tell), Arc::new(OnceLock::<i64>::new()));
    let options = PgPoolOptions::new()
        .max_connections(max_connections)
        .acquire_timeout(Duration::from_secs(10))
        .after_connect(move |conn, _| {
            let (tell, first) = (tell.clone(), first.clone());
            Box::pin(async move {
                let id: i64 = sqlx::query_scalar(
                    "SELECT oid::bigint FROM pg_database WHERE datname = current_database()",
                )
                .fetch_one(conn)
                .await?;
                if *first.get_or_init(|| id) == id {
                    return Ok(());
                }
                tell.send_replace(true);
                // The pool tries again at once, and logs it every time.
                tokio::time::sleep(Duration::from_secs(1)).await;
                Err(sqlx::Error::PoolClosed)
            })
        });
    (options, replaced)
}

impl Store {
    /// Opens the pool, retrying until [`DbConfig::wait`] runs out.
    pub async fn connect(config: &DbConfig) -> Result<Self, StoreError> {
        let options = config.options()?;
        let target = config.describe();
        let started = Instant::now();
        let mut last_log = None::<Instant>;
        loop {
            match Self::from_options(options.clone(), config.max_connections).await {
                Ok(store) => {
                    tracing::info!(%target, "connected to the database");
                    return Ok(store);
                }
                Err(source) if started.elapsed() >= config.wait => {
                    return Err(StoreError::Connect {
                        target,
                        waited: config.wait,
                        source,
                    });
                }
                Err(e) => {
                    if last_log.is_none_or(|t| t.elapsed() >= Duration::from_secs(5)) {
                        tracing::warn!(%target, error = %e, "database not reachable yet, retrying");
                        last_log = Some(Instant::now());
                    }
                    tokio::time::sleep(Duration::from_millis(500)).await;
                }
            }
        }
    }

    /// Wraps an existing pool (tests and tools).
    pub fn from_pool(pool: PgPool) -> Self {
        let (_, replaced) = tokio::sync::watch::channel(false);
        Self { pool, replaced }
    }

    async fn from_options(options: PgConnectOptions, max_connections: u32) -> Result<Self, sqlx::Error> {
        let (pool, replaced) = one_database(max_connections);
        let pool = pool.connect_with(options).await?;
        Ok(Self { pool, replaced })
    }

    /// Returns once a restore has put another database in the place of this
    /// one. This store cannot be used any more then.
    pub async fn replaced(&self) {
        let mut replaced = self.replaced.clone();
        if replaced.wait_for(|r| *r).await.is_err() {
            // Nobody left who could say so.
            std::future::pending::<()>().await;
        }
    }

    /// The connection pool, for queries in this crate's later modules.
    pub fn pool(&self) -> &PgPool {
        &self.pool
    }

    /// Checks that TimescaleDB is available, then applies every migration
    /// not yet applied, in order. Safe to run from several servers at once
    /// (sqlx takes an advisory lock). Refuses a database that is newer than
    /// this build or whose applied migrations were edited.
    pub async fn migrate(&self) -> Result<(), StoreError> {
        self.check_timescale().await?;
        let before = self.schema_version().await.unwrap_or(None);
        MIGRATOR.run(&self.pool).await?;
        let after = self.schema_version().await?;
        if before == after {
            tracing::info!(version = ?after, "database schema is up to date");
        } else {
            tracing::info!(from = ?before, to = ?after, "database schema migrated");
        }
        Ok(())
    }

    /// Checks that the database answers (for health checks).
    pub async fn ping(&self) -> Result<(), StoreError> {
        sqlx::query("SELECT 1").execute(&self.pool).await?;
        Ok(())
    }

    /// The newest applied migration, or `None` on an empty database.
    pub async fn schema_version(&self) -> Result<Option<i64>, StoreError> {
        let exists: Option<String> =
            sqlx::query_scalar!(r#"SELECT to_regclass('_sqlx_migrations')::text AS "t""#)
                .fetch_one(&self.pool)
                .await?;
        if exists.is_none() {
            return Ok(None);
        }
        // Not a macro: the table does not exist when queries are prepared
        // against an empty database, and sqlx owns its layout anyway.
        let v: Option<i64> = sqlx::query_scalar("SELECT MAX(version) FROM _sqlx_migrations WHERE success")
            .fetch_one(&self.pool)
            .await?;
        Ok(v)
    }

    /// The TimescaleDB version installed in this database, if any.
    pub async fn timescale_version(&self) -> Result<Option<String>, StoreError> {
        let v = sqlx::query_scalar!(
            r#"SELECT extversion AS "v!" FROM pg_extension WHERE extname = 'timescaledb'"#
        )
        .fetch_optional(&self.pool)
        .await?;
        Ok(v)
    }

    async fn check_timescale(&self) -> Result<(), StoreError> {
        let available = sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM pg_available_extensions WHERE name = 'timescaledb') AS "e!""#
        )
        .fetch_one(&self.pool)
        .await?;
        if !available {
            return Err(StoreError::TimescaleMissing);
        }
        let preload = sqlx::query_scalar!(r#"SELECT current_setting('shared_preload_libraries') AS "p!""#)
            .fetch_one(&self.pool)
            .await?;
        if !preload.split(',').any(|l| l.trim() == "timescaledb") {
            return Err(StoreError::TimescaleNotPreloaded);
        }
        Ok(())
    }
}

/// A parse error's description without anything quoted from the input.
fn url_error_kind(e: &sqlx::Error) -> String {
    match e {
        sqlx::Error::Configuration(inner) => {
            // Messages such as "invalid port number" are safe; anything that
            // could echo the URL back is replaced.
            let msg = inner.to_string();
            if msg.contains("://") || msg.contains('@') {
                "it could not be parsed".to_owned()
            } else {
                msg
            }
        }
        _ => "it could not be parsed".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn describe_hides_credentials() {
        let c = DbConfig::new("postgres://sentinel:hunter2-secret@db.example.org:5433/sentinel");
        assert_eq!(c.describe(), "db.example.org:5433/sentinel");
        let debug = format!("{c:?}");
        assert!(!debug.contains("hunter2"), "{debug}");
    }

    #[test]
    fn no_two_migrations_share_a_number() {
        // Gaps are fine: work that goes on side by side has its own numbers.
        let versions: Vec<i64> = MIGRATOR.iter().map(|m| m.version).collect();
        assert_eq!(versions.first(), Some(&1));
        assert!(
            versions.windows(2).all(|w| w[0] < w[1]),
            "every migration needs a number of its own: {versions:?}"
        );
    }

    #[test]
    fn migration_files_follow_the_naming_rule() -> std::io::Result<()> {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../migrations");
        for entry in std::fs::read_dir(dir)? {
            let name = entry?.file_name().to_string_lossy().into_owned();
            let (num, rest) = name.split_at(name.find('_').unwrap_or(0));
            let ok = num.len() == 4
                && num.bytes().all(|b| b.is_ascii_digit())
                && rest.len() > 5
                && rest.ends_with(".sql")
                && rest[1..rest.len() - 4]
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
            assert!(ok, "{name}: migrations are named NNNN_lower_snake.sql");
        }
        Ok(())
    }
}
