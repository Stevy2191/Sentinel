//! Real restores into a real database (phase 4, H2), history included. They
//! need PostgreSQL's client programs on the `PATH`, and skip without a test
//! database; see `scripts/test-db.sh`.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use sentinel_backup::BackupError;
use sentinel_backup::file::{Contents, Reason};
use sentinel_backup::key::BackupKey;
use sentinel_server::backups::Backups;
use sentinel_server::backups::restore::{self, RestoreFailed, db_config};
use sentinel_server::config::Config;
use sentinel_server::secrets::{KeyRing, adopt, load_or_create_backup_key, load_or_create_key};
use sentinel_server::settings::{BACKUP_KEY_ID_SETTING, KEY_ID_SETTING, Settings};
use sentinel_store::Store;
use sentinel_store::restore::RestoreError;
use sentinel_store::testing::TestDb;
use sqlx::AssertSqlSafe;

/// Three days with a point a minute, some of it compressed; a problem that
/// is open with a message on its way; a person who is signed in. The jobs are
/// off before there is anything for them to do: two cannot make averages at once.
const DATA: &str = "
    SELECT alter_job(job_id, scheduled => false) FROM timescaledb_information.jobs
        WHERE proc_name LIKE 'policy_refresh%' OR proc_name LIKE 'policy_compression%';
    INSERT INTO users (username, display_name, password_hash) VALUES ('kim', 'Kim', 'x');
    INSERT INTO hosts (folder_id, name, check_mode) SELECT id, 'core-sw-01', 'agent' FROM folders WHERE parent_id IS NULL;
    INSERT INTO metrics (series_id, at, value)
        SELECT 1, now() - make_interval(mins => m), m FROM generate_series(1, 4320) m;
    SELECT compress_chunk(c) FROM show_chunks('metrics', older_than => INTERVAL '2 days') c;
    CALL refresh_continuous_aggregate('metrics_5m', NULL, now() - INTERVAL '1 day');
    SELECT compress_chunk(c) FROM show_chunks('metrics_5m', older_than => INTERVAL '1 day') c;
    INSERT INTO problems (host_id, service, severity, output, opened_at, last_change_at, announced)
        SELECT id, '', 'high', 'No answer', now() - INTERVAL '1 hour', now(), true FROM hosts;
    INSERT INTO check_status (host_id, service, state, state_type, output, last_check, status)
        SELECT id, '', 'DOWN', 'hard', 'No answer', now() - INTERVAL '1 minute', '{}' FROM hosts;
    INSERT INTO notifications (kind, recipient, channel_kind, channel, address, subject, body)
        VALUES ('problem', 'Kim', 'email', 'Email', 'kim@example.org', 'Down', 'Down');
";

/// What must be the same before and after.
const SUMS: &str = "
    SELECT concat_ws(' | ',
        (SELECT concat_ws(' ', count(*), round(sum(value)::numeric, 3), min(at), max(at)) FROM metrics),
        (SELECT concat_ws(' ', count(*), sum(samples), round(sum(avg)::numeric, 3)) FROM metrics_5m),
        (SELECT count(*) FROM timescaledb_information.chunks WHERE is_compressed),
        (SELECT count(*) FROM timescaledb_information.jobs WHERE hypertable_name IS NOT NULL),
        (SELECT string_agg(name, ',') FROM hosts),
        (SELECT string_agg(output, ',') FROM problems))";

struct Set {
    db: TestDb,
    config: Config,
    backups: Backups,
    dir: tempfile::TempDir,
}

fn config(db: &TestDb, dir: &std::path::Path) -> Result<Config> {
    let path = |name: &str| dir.join(name).display().to_string();
    // CI has the image's own programs here; the ones on its PATH are newer.
    let pg_dir = std::env::var("SENTINEL_PG_DIR").map(|d| ("SENTINEL_PG_DIR".to_owned(), d));
    Ok(Config::from_vars(
        [
            ("SENTINEL_DATABASE_URL".to_owned(), db.url()),
            ("SENTINEL_SECRETS_DIR".to_owned(), path("secrets")),
            ("SENTINEL_BACKUP_DIR".to_owned(), path("backups")),
            ("SENTINEL_DATABASE_WAIT_SECONDS".to_owned(), "5".to_owned()),
        ]
        .into_iter()
        .chain(pg_dir),
    )?)
}

/// A server with something in it.
async fn set() -> Result<Option<Set>> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(None);
    };
    let dir = tempfile::tempdir()?;
    let config = config(&db, dir.path())?;
    let (key, _) = load_or_create_key(None, &config.secrets_dir)?;
    let settings = Settings::new(db.store.clone(), Arc::new(KeyRing::new(key)));
    settings.check_key().await?;
    let backups = Backups::new(&config, db.store.clone(), settings)?;
    backups.register_key().await?;
    for statement in DATA.split(";\n").filter(|s| !s.trim().is_empty()) {
        sqlx::raw_sql(statement).execute(db.store.pool()).await?;
    }
    Ok(Some(Set {
        db,
        config,
        backups,
        dir,
    }))
}

impl Set {
    async fn backup(&self, contents: Contents) -> Result<PathBuf> {
        let made = self.backups.run(Reason::Manual, contents, "").await?;
        self.backups.shelf().path(&made.name).context("no file")
    }

    fn key(&self) -> Result<BackupKey> {
        Ok(BackupKey::parse(&self.backups.key().to_text())?)
    }

    /// The server as it starts after a restore.
    async fn started(&self) -> Result<Store> {
        started(&self.config).await
    }
}

async fn started(config: &Config) -> Result<Store> {
    let store = Store::connect(&db_config(config, 3)).await?;
    let id = async |key: &str| {
        let v = store.setting(key).await?;
        anyhow::Ok(v.and_then(|v| v.as_str().map(str::to_owned)))
    };
    let (secret, backup) = (id(KEY_ID_SETTING).await?, id(BACKUP_KEY_ID_SETTING).await?);
    adopt(&config.secrets_dir, secret.as_deref(), backup.as_deref())?;
    let (key, _) = load_or_create_key(None, &config.secrets_dir)?;
    Settings::new(store.clone(), Arc::new(KeyRing::new(key)))
        .check_key()
        .await?;
    Ok(store)
}

async fn text(store: &Store, sql: &'static str) -> Result<String> {
    Ok(sqlx::query_scalar(sql).fetch_one(store.pool()).await?)
}

async fn number(store: &Store, sql: &str) -> Result<i64> {
    Ok(sqlx::query_scalar(AssertSqlSafe(sql.to_owned()))
        .fetch_one(store.pool())
        .await?)
}

#[tokio::test]
async fn everything_comes_back_and_there_is_a_way_back() -> Result<()> {
    let Some(s) = set().await? else { return Ok(()) };
    let before = text(&s.db.store, SUMS).await?;
    let file = s.backup(Contents::Full).await?;
    let running = s.started().await?;
    sqlx::raw_sql("DELETE FROM hosts; DELETE FROM metrics; UPDATE users SET display_name = 'Later'")
        .execute(running.pool())
        .await?;

    let done = restore::restore(&s.config, &file, s.key()?, "Kim").await?;
    assert_eq!((done.hosts, done.people, done.audit_log_broken), (1, 1, false));

    // The server that ran meanwhile notices, and gets no connection to a
    // database it knows nothing about.
    assert!(running.ping().await.is_err());
    tokio::time::timeout(Duration::from_secs(20), running.replaced()).await?;

    let now = s.started().await?;
    assert_eq!(text(&now, SUMS).await?, before);
    // What was on its way is not sent again, and nobody hears of an old
    // problem before its check ran.
    assert_eq!(
        text(&now, "SELECT string_agg(state, ',') FROM notifications").await?,
        "canceled"
    );
    let pause = "SELECT coalesce(alert_pause(p, now()), 'none') FROM problems p";
    assert_eq!(text(&now, pause).await?, "restored");
    let later = "SELECT coalesce(alert_pause(p, now() + INTERVAL '16 minutes'), 'none') FROM problems p";
    assert_eq!(text(&now, later).await?, "none");
    sqlx::query("UPDATE check_status SET last_check = now()")
        .execute(now.pool())
        .await?;
    assert_eq!(text(&now, pause).await?, "none");
    let worker = "SELECT count(*) FROM pg_stat_activity WHERE datname = current_database()
                  AND backend_type = 'TimescaleDB Background Worker Scheduler'";
    assert_eq!(number(&now, worker).await?, 1);
    let who = "SELECT actor_name FROM audit_log WHERE action = 'backup.restore'";
    assert_eq!(text(&now, who).await?, "Kim");
    assert!(now.verify_audit_chain().await?.is_none());
    // The averages are worked out up to now, not only in view of the points.
    sqlx::raw_sql("ALTER MATERIALIZED VIEW metrics_5m SET (timescaledb.materialized_only = true)")
        .execute(now.pool())
        .await?;
    assert!(number(&now, "SELECT count(*) FROM metrics_5m").await? >= 860);
    // New points find their place.
    sqlx::query("INSERT INTO metrics (series_id, at, value) VALUES (1, now(), 1)")
        .execute(now.pool())
        .await?;

    // The one from before is there for a week.
    assert!(!now.forget_before_restore().await?);
    now.pool().close().await;
    restore::undo(&s.config).await?;
    let back = s.started().await?;
    assert_eq!(text(&back, "SELECT display_name FROM users").await?, "Later");
    // And forward again.
    back.pool().close().await;
    restore::undo(&s.config).await?;
    let again = s.started().await?;
    assert_eq!(text(&again, "SELECT display_name FROM users").await?, "Kim");
    assert_eq!(number(&again, worker).await?, 1);

    let aside = "current_database() || '_before_restore'";
    let old = format!(
        "DO $$ BEGIN EXECUTE format('COMMENT ON DATABASE %I IS %L', {aside}, 'sentinel: set aside 1000'); END $$"
    );
    sqlx::raw_sql(AssertSqlSafe(old)).execute(again.pool()).await?;
    assert!(again.forget_before_restore().await?);
    assert!(!again.forget_before_restore().await?);
    again.pool().close().await;
    let nothing = restore::undo(&s.config).await;
    assert!(
        matches!(nothing, Err(RestoreFailed::Database(RestoreError::NothingBefore))),
        "{nothing:?}"
    );
    s.db.drop_db().await?;
    Ok(())
}

/// Another server, new and empty, with keys of its own: "the server is gone".
/// The backup is one of only the settings, from an older version.
#[tokio::test]
async fn onto_a_new_server() -> Result<()> {
    let Some(s) = set().await? else { return Ok(()) };
    sqlx::raw_sql("DELETE FROM _sqlx_migrations WHERE version = 111; DROP TABLE restores")
        .execute(s.db.store.pool())
        .await?;
    let file = s.backup(Contents::Settings).await?;
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let dir = tempfile::tempdir()?;
    let other = config(&db, dir.path())?;
    let own = load_or_create_backup_key(None, &other.secrets_dir)?.id();
    load_or_create_key(None, &other.secrets_dir)?;

    let header = restore::look(&file)?;
    assert!(restore::known_key(&other, &header)?.is_none());
    let err = restore::restore(&other, &file, BackupKey::generate()?, "").await;
    assert!(
        matches!(err, Err(RestoreFailed::Backup(BackupError::WrongKeyOrDamaged))),
        "{err:?}"
    );

    restore::restore(&other, &file, s.key()?, "").await?;
    let now = started(&other).await?;
    // The server is now the one from the backup, with its keys.
    let (secret, _) = load_or_create_key(None, &other.secrets_dir)?;
    assert_eq!(
        secret.key_id(),
        load_or_create_key(None, &s.config.secrets_dir)?.0.key_id()
    );
    let backup_key = load_or_create_backup_key(None, &other.secrets_dir)?;
    assert_eq!(backup_key.id(), s.backups.key().id());
    assert_ne!(backup_key.id(), own);

    assert_eq!(
        text(&now, "SELECT string_agg(name, ',') FROM hosts").await?,
        "core-sw-01"
    );
    for empty in [
        "problems",
        "metrics",
        "metrics_5m",
        "timescaledb_information.chunks",
    ] {
        assert_eq!(
            number(&now, &format!("SELECT count(*) FROM {empty}")).await?,
            0,
            "{empty}"
        );
    }
    assert!(!now.needs_migration().await?);
    // Measurements begin anew, and their averages with them.
    sqlx::query("INSERT INTO metrics (series_id, at, value) VALUES (1, now() - INTERVAL '1 hour', 5)")
        .execute(now.pool())
        .await?;
    sqlx::raw_sql("CALL refresh_continuous_aggregate('metrics_5m', NULL, NULL)")
        .execute(now.pool())
        .await?;
    assert_eq!(number(&now, "SELECT count(*) FROM metrics_5m").await?, 1);
    now.pool().close().await;
    db.drop_db().await?;
    s.db.drop_db().await?;
    Ok(())
}

#[tokio::test]
async fn a_restore_that_fails_changes_nothing() -> Result<()> {
    let Some(s) = set().await? else { return Ok(()) };
    let secrets = || anyhow::Ok(std::fs::read_dir(&s.config.secrets_dir)?.count());
    let had = secrets()?;

    // More than one chunk of the file.
    sqlx::query(
        "INSERT INTO metrics (series_id, at, value)
         SELECT 2, now() - make_interval(secs => s), random() FROM generate_series(1, 200000) s",
    )
    .execute(s.db.store.pool())
    .await?;
    let before = text(&s.db.store, SUMS).await?;
    let file = s.backup(Contents::Full).await?;
    // The last bytes are missing: pg_restore alone would not notice.
    let whole = std::fs::read(&file)?;
    let cut = s.dir.path().join("cut.backup");
    std::fs::write(&cut, &whole[..whole.len() - 1])?;
    let err = restore::restore(&s.config, &cut, s.key()?, "").await;
    assert!(
        matches!(err, Err(RestoreFailed::Backup(BackupError::CutOff))),
        "{err:?}"
    );

    // Two at once.
    let db = db_config(&s.config, 1);
    let (a, b) = tokio::join!(
        sentinel_store::restore::Databases::connect(&db),
        sentinel_store::restore::Databases::connect(&db),
    );
    assert!(a.is_ok() != b.is_ok(), "both or neither got the lock");
    drop((a, b));

    let left = number(
        &s.db.store,
        "SELECT count(*) FROM pg_database
         WHERE datname IN (current_database() || '_restoring', current_database() || '_before_restore')",
    );
    assert_eq!(left.await?, 0);
    assert_eq!(secrets()?, had);
    // Not even its connections.
    assert_eq!(text(&s.db.store, SUMS).await?, before);
    s.db.drop_db().await?;
    Ok(())
}

#[tokio::test]
async fn a_backup_is_tried_once_a_week() -> Result<()> {
    let Some(s) = set().await? else { return Ok(()) };
    let store = &s.db.store;
    let doing = async || {
        let mut conn = store.pool().acquire().await?;
        anyhow::Ok(sentinel_store::backups::doing(&mut conn).await?)
    };
    // Nothing to try.
    s.backups.weekly_trial().await?;
    assert_eq!(number(store, "SELECT count(*) FROM backup_trials").await?, 0);

    let before = text(store, SUMS).await?;
    let file = s.backup(Contents::Full).await?;
    for _ in 0..2 {
        s.backups.weekly_trial().await?;
    }
    assert_eq!(
        text(
            store,
            "SELECT string_agg(format('%s %s', hosts, error), ',') FROM backup_trials"
        )
        .await?,
        format!("{} ", number(store, "SELECT count(*) FROM hosts").await?)
    );
    let now = doing().await?;
    assert_eq!((now.nightly, now.failed, now.trial_failed), (true, None, None));
    assert!(now.made_at.is_some() && now.since.is_some());

    // The server in use noticed nothing, and nothing stays.
    assert_eq!(text(store, SUMS).await?, before);
    assert_eq!(number(store, "SELECT count(*) FROM restores").await?, 0);
    let left = "SELECT count(*) FROM pg_database WHERE datname = current_database() || '_restoring'";
    assert_eq!(number(store, left).await?, 0);

    // A week later it is damaged.
    sqlx::query("UPDATE backup_trials SET started_at = started_at - interval '7 days'")
        .execute(store.pool())
        .await?;
    let whole = std::fs::read(&file)?;
    std::fs::write(&file, &whole[..whole.len() - 1])?;
    s.backups.weekly_trial().await?;
    let why = doing().await?.trial_failed;
    assert_eq!(why, Some(BackupError::WrongKeyOrDamaged.to_string()));
    assert_eq!(number(store, left).await?, 0);
    // The same one is not tried again and again.
    s.backups.weekly_trial().await?;
    assert_eq!(number(store, "SELECT count(*) FROM backup_trials").await?, 2);

    // Turned off.
    sqlx::raw_sql(
        "DELETE FROM backup_trials;
         INSERT INTO settings (key, value) VALUES ('backup.trial', 'false'), ('backup.nightly', 'false')",
    )
    .execute(store.pool())
    .await?;
    s.backups.weekly_trial().await?;
    assert_eq!(number(store, "SELECT count(*) FROM backup_trials").await?, 0);
    assert!(!doing().await?.nightly);
    s.db.drop_db().await?;
    Ok(())
}
