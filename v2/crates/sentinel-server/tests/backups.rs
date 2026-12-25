//! Backups of a real database (phase 4, H1). They need PostgreSQL's client
//! programs on the `PATH`, and skip without a test database; see
//! `scripts/test-db.sh`.

use std::fs::File;
use std::io::Read;
use std::sync::Arc;

use anyhow::{Context, Result};
use sentinel_backup::file::{Contents, Reader, Reason};
use sentinel_backup::pg::{HISTORY, NEVER};
use sentinel_server::backups::{Backups, BackupsError};
use sentinel_server::config::Config;
use sentinel_server::secrets::{KeyRing, SecretKey};
use sentinel_server::settings::{SettingDef, Settings};
use sentinel_store::audit::{Actor, Origin};
use sentinel_store::backups::recent;
use sentinel_store::testing::TestDb;
use serde_json::json;

struct Set {
    db: TestDb,
    settings: Settings,
    backups: Backups,
    dir: tempfile::TempDir,
}

async fn set() -> Result<Option<Set>> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(None);
    };
    let dir = tempfile::tempdir()?;
    let path = |name: &str| dir.path().join(name).display().to_string();
    // CI has the image's own programs here; the ones on its PATH are newer.
    let pg_dir = std::env::var("SENTINEL_PG_DIR").map(|d| ("SENTINEL_PG_DIR".to_owned(), d));
    let config = Config::from_vars(
        [
            ("SENTINEL_DATABASE_URL".to_owned(), db.url()),
            ("SENTINEL_SECRETS_DIR".to_owned(), path("secrets")),
            ("SENTINEL_BACKUP_DIR".to_owned(), path("backups")),
        ]
        .into_iter()
        .chain(pg_dir),
    )?;
    let keys = Arc::new(KeyRing::new(SecretKey::generate()?));
    let settings = Settings::new(db.store.clone(), keys);
    settings.check_key().await?;
    let backups = Backups::new(&config, db.store.clone(), settings.clone())?;
    Ok(Some(Set {
        db,
        settings,
        backups,
        dir,
    }))
}

async fn change(s: &Set, key: &str, value: serde_json::Value) -> Result<()> {
    let def = SettingDef::find(key).context("no such setting")?;
    let by = Actor::system("test");
    Ok(s.settings.set(def, &value, &by, &Origin::default()).await?)
}

#[tokio::test]
async fn a_backup_is_encrypted_and_opens_with_the_key() -> Result<()> {
    let Some(s) = set().await? else { return Ok(()) };
    let made = s.backups.run(Reason::Manual, Contents::Full, "Kim").await?;
    let shelf = s.backups.shelf();
    let path = shelf.path(&made.name).context("no file")?;

    let mut raw = Vec::new();
    File::open(&path)?.read_to_end(&mut raw)?;
    assert_eq!(raw.len() as u64, made.bytes);
    assert!(!raw.windows(5).any(|w| w == b"PGDMP"), "not encrypted");

    let (mut r, sealed) = Reader::open(File::open(&path)?, s.backups.key())?;
    assert_eq!(r.header.contents, Contents::Full);
    assert!(r.header.schema >= 110);
    assert!(!r.header.timescale.is_empty());
    let secret = SecretKey::from_base64(&sealed.secret_key, "the backup")?;
    assert_eq!(secret.key_id(), s.settings.keys().key_id());
    let mut dump = Vec::new();
    r.read_to_end(&mut dump)?;
    assert!(dump.starts_with(b"PGDMP"));

    let mut conn = s.db.store.pool().acquire().await?;
    let runs = recent(&mut conn, 10).await?;
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].file.as_deref(), Some(made.name.as_str()));
    assert_eq!((runs[0].asked_by.as_str(), &runs[0].error), ("Kim", &None));
    drop(conn);
    s.db.drop_db().await?;
    Ok(())
}

#[tokio::test]
async fn one_every_night_and_no_more() -> Result<()> {
    let Some(s) = set().await? else { return Ok(()) };
    change(&s, "backup.nightly", json!(false)).await?;
    s.backups.nightly().await?;
    assert!(s.backups.shelf().list().unwrap_or_default().is_empty());

    // A server that nobody has set up yet has nothing to lose.
    change(&s, "backup.nightly", json!(true)).await?;
    s.backups.nightly().await?;
    assert!(s.backups.shelf().list().unwrap_or_default().is_empty());

    sqlx::query("INSERT INTO users (username, display_name, password_hash) VALUES ('kim', 'Kim', 'x')")
        .execute(s.db.store.pool())
        .await?;
    change(&s, "backup.contents", json!("settings")).await?;
    s.backups.nightly().await?;
    s.backups.nightly().await?;
    let kept = s.backups.shelf().list()?;
    assert_eq!(kept.len(), 1);
    let header = kept[0].header.as_ref().context("unreadable")?;
    assert_eq!(header.reason, Reason::Nightly);
    assert_eq!(header.contents, Contents::Settings);
    s.db.drop_db().await?;
    Ok(())
}

#[tokio::test]
async fn a_failure_is_recorded_and_leaves_no_file() -> Result<()> {
    let Some(s) = set().await? else { return Ok(()) };
    std::fs::write(s.dir.path().join("backups"), b"a file where the folder goes")?;
    let err = s.backups.run(Reason::Manual, Contents::Full, "").await;
    assert!(matches!(err, Err(BackupsError::NoPlace(_))), "{err:?}");
    let mut conn = s.db.store.pool().acquire().await?;
    let runs = recent(&mut conn, 10).await?;
    assert!(runs[0].file.is_none());
    let why = runs[0].error.clone().unwrap_or_default();
    assert!(why.contains("no place for backups"), "{why}");
    drop(conn);
    s.db.drop_db().await?;
    Ok(())
}

#[tokio::test]
async fn two_at_once() -> Result<()> {
    let Some(s) = set().await? else { return Ok(()) };
    s.backups.check_place()?;
    let lock = File::create(s.backups.shelf().dir().join(".lock"))?;
    lock.try_lock()?;
    let err = s.backups.run(Reason::Manual, Contents::Full, "").await;
    assert!(matches!(err, Err(BackupsError::Busy)), "{err:?}");
    drop(lock);
    s.backups.run(Reason::Manual, Contents::Full, "").await?;
    s.db.drop_db().await?;
    Ok(())
}

#[tokio::test]
async fn before_an_update() -> Result<()> {
    let Some(s) = set().await? else { return Ok(()) };
    assert!(!s.db.store.needs_migration().await?);
    // As if this version had one more.
    sqlx::query("DELETE FROM _sqlx_migrations WHERE version = 110")
        .execute(s.db.store.pool())
        .await?;
    assert!(s.db.store.needs_migration().await?);
    let run = s.backups.before_update().await?;
    s.backups.record(&run).await?;
    assert_eq!((run.reason.as_str(), run.contents.as_str()), ("update", "full"));
    s.db.drop_db().await?;

    // A new, empty database needs none.
    let Some(empty) = TestDb::new().await? else {
        return Ok(());
    };
    assert!(!empty.store.needs_migration().await?);
    empty.drop_db().await?;
    Ok(())
}

/// Rows that stay out of a backup must not be missed by rows that are in it:
/// the restore would fail on the foreign key.
#[tokio::test]
async fn nothing_in_a_backup_refers_to_what_is_left_out() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let refers: Vec<(String, String)> = sqlx::query_as(
        "SELECT r.relname::TEXT, t.relname::TEXT FROM pg_constraint c
         JOIN pg_class r ON r.oid = c.conrelid JOIN pg_class t ON t.oid = c.confrelid
         WHERE c.contype = 'f' AND c.connamespace = 'public'::regnamespace",
    )
    .fetch_all(db.store.pool())
    .await?;
    let tables: Vec<String> =
        sqlx::query_scalar("SELECT tablename::TEXT FROM pg_tables WHERE schemaname = 'public'")
            .fetch_all(db.store.pool())
            .await?;
    let settings_only: Vec<&str> = [NEVER, HISTORY].concat();
    for out in [NEVER, &settings_only] {
        for t in out {
            assert!(tables.iter().any(|x| x == t), "there is no table {t}");
        }
        for (from, to) in &refers {
            assert!(
                !out.contains(&to.as_str()) || out.contains(&from.as_str()),
                "{from} refers to {to}, which is left out: list it too (sentinel-backup/src/pg.rs)"
            );
        }
    }
    db.drop_db().await?;
    Ok(())
}
