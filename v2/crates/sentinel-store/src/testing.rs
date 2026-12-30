//! Test helper: a throwaway database per test, shared by every crate's
//! database tests. Not for production use.

use std::str::FromStr;
use std::sync::atomic::{AtomicU32, Ordering};

use sqlx::postgres::{PgConnectOptions, PgPool};
use sqlx::{AssertSqlSafe, ConnectOptions, Connection};

use crate::{Store, StoreError};

/// A database of its own for one test. It goes away at the end, or with
/// [`TestDb::drop_db`]; a test that panics leaves it behind in the throwaway
/// server. Each one that stays keeps a background worker of TimescaleDB busy,
/// and without a free one, tests of what those workers do fail.
pub struct TestDb {
    admin: PgPool,
    name: String,
    gone: bool,
    /// The store on the new, empty database (not migrated).
    pub store: Store,
}

impl TestDb {
    /// Creates an empty database on `SENTINEL_TEST_DATABASE_URL`. Returns
    /// `None` when that is not set, so the test can skip; panics instead
    /// when `SENTINEL_TEST_REQUIRE_DB` is set (CI, `scripts/test-db.sh`).
    pub async fn new() -> Result<Option<Self>, StoreError> {
        let Ok(url) = std::env::var("SENTINEL_TEST_DATABASE_URL") else {
            assert!(
                std::env::var_os("SENTINEL_TEST_REQUIRE_DB").is_none(),
                "SENTINEL_TEST_REQUIRE_DB is set but SENTINEL_TEST_DATABASE_URL is not"
            );
            eprintln!("skipped: SENTINEL_TEST_DATABASE_URL is not set (use scripts/test-db.sh)");
            return Ok(None);
        };
        static N: AtomicU32 = AtomicU32::new(0);
        let name = format!(
            "sentinel_test_{}_{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        );
        let base = PgConnectOptions::from_str(&url)?;
        let admin = PgPool::connect_with(base.clone()).await?;
        // The name is ours (digits and underscores), so formatting it in is safe.
        sqlx::raw_sql(AssertSqlSafe(format!(r#"CREATE DATABASE "{name}""#)))
            .execute(&admin)
            .await?;
        let pool = PgPool::connect_with(base.database(&name)).await?;
        Ok(Some(Self {
            admin,
            name,
            gone: false,
            store: Store::from_pool(pool),
        }))
    }

    /// Like [`TestDb::new`], with migrations applied.
    pub async fn migrated() -> Result<Option<Self>, StoreError> {
        let Some(db) = Self::new().await? else {
            return Ok(None);
        };
        db.store.migrate().await?;
        Ok(Some(db))
    }

    /// The address of this database, for programs that connect themselves.
    pub fn url(&self) -> String {
        let url = std::env::var("SENTINEL_TEST_DATABASE_URL").unwrap_or_default();
        let (address, query) = url.split_once('?').unwrap_or((&url, ""));
        let server = address.rsplit_once('/').map_or(address, |(s, _)| s);
        format!("{server}/{}?{query}", self.name)
    }

    /// Returns once a transaction in this database waits for a lock that
    /// another one holds; panics after 20 seconds without one.
    pub async fn someone_waits_for_a_lock(&self) -> Result<(), StoreError> {
        for _ in 0..400 {
            let waiting: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT FROM pg_locks l JOIN pg_stat_activity a USING (pid)
                 WHERE NOT l.granted AND a.datname = current_database())",
            )
            .fetch_one(self.store.pool())
            .await?;
            if waiting {
                return Ok(());
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        panic!("nobody waits for a lock");
    }

    /// Drops the database.
    pub async fn drop_db(mut self) -> Result<(), StoreError> {
        self.gone = true;
        self.store.pool().close().await;
        sqlx::raw_sql(AssertSqlSafe(self.drop_sql()))
            .execute(&self.admin)
            .await?;
        Ok(())
    }

    fn drop_sql(&self) -> String {
        format!(r#"DROP DATABASE IF EXISTS "{}" WITH (FORCE)"#, self.name)
    }
}

impl Drop for TestDb {
    fn drop(&mut self) {
        if self.gone || std::thread::panicking() {
            return;
        }
        let (server, sql) = (self.admin.connect_options(), self.drop_sql());
        // On a thread of its own: this one may be busy running the test.
        let done = std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?;
            runtime.block_on(async {
                let mut conn = server.connect().await?;
                sqlx::raw_sql(AssertSqlSafe(sql)).execute(&mut conn).await?;
                conn.close().await
            })
        })
        .join();
        if !matches!(done, Ok(Ok(()))) {
            eprintln!("could not drop {}: {done:?}", self.name);
        }
    }
}
