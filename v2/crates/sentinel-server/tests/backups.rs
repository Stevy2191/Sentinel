//! Backups of a real database (phase 4, H1). They need PostgreSQL's client
//! programs on the `PATH`, and skip without a test database; see
//! `scripts/test-db.sh`.

use std::fs::File;
use std::io::Read;
use std::sync::Arc;

use anyhow::{Context, Result};
use sentinel_backup::file::{Contents, Reader, Reason};
use sentinel_backup::pg::{HISTORY, NEVER};
use sentinel_server::backups::{Backups, BackupsError, copies};
use sentinel_server::config::Config;
use sentinel_server::secrets::{KeyRing, SecretKey};
use sentinel_server::settings::{SettingDef, Settings, SettingsError};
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

/// Needs the S3 storage that `scripts/offsite-servers.sh` starts.
#[tokio::test]
async fn copies_elsewhere() -> Result<()> {
    let Ok(url) = std::env::var("SENTINEL_TEST_S3") else {
        return Ok(());
    };
    let Some(s) = set().await? else { return Ok(()) };
    let by = Actor::system("test");
    let save = async |pairs: Vec<(&str, serde_json::Value)>| {
        let mut changes = Vec::new();
        for (key, value) in pairs {
            changes.push((SettingDef::find(key).context("no such setting")?, value));
        }
        Ok::<_, anyhow::Error>(s.settings.set_many(&changes, &by, &Origin::default()).await)
    };
    let state = async || {
        let mut conn = s.db.store.pool().acquire().await?;
        let row = sentinel_store::backups::copies(&mut conn).await?;
        Ok::<_, anyhow::Error>((
            row,
            sentinel_store::backups::doing(&mut conn).await?.copies_failed,
        ))
    };
    // Off, as set.
    s.backups.copy_elsewhere().await?;
    assert_eq!(state().await?, (None, None));

    let folder = format!("copies-{}", std::process::id());
    save(vec![
        ("backup.copies", json!("s3")),
        ("backup.s3_url", json!(url)),
        ("backup.s3_bucket", json!("backups")),
        ("backup.s3_folder", json!(folder)),
        ("backup.s3_key_id", json!("backup")),
        ("backup.s3_secret", json!("only-for-tests")),
    ])
    .await??;
    let place = copies::place(&s.settings, &[]).await?.context("no place")?;
    s.backups.try_place(&place).await?;
    assert_eq!(place.list().await?, []);

    // What an older server left there, and a file of somebody else's.
    let old = |n: u32| format!("sentinel-2020010{n}-020000-manual.backup");
    let file = tempfile::NamedTempFile::new()?;
    std::fs::write(file.path(), "x")?;
    for name in (1..=5).map(old).chain(["notes.txt".to_owned()]) {
        place.put(&name, file.path()).await?;
    }
    let first = s.backups.run(Reason::Manual, Contents::Settings, "").await?;
    let second = s.backups.run(Reason::Manual, Contents::Settings, "").await?;
    s.backups.copy_elsewhere().await?;
    let names = async || {
        let mut n: Vec<String> = place.list().await?.into_iter().map(|c| c.name).collect();
        n.sort();
        Ok::<_, anyhow::Error>(n)
    };
    // The last five of those made by hand, wherever they were made.
    let mut want = vec!["notes.txt".to_owned(), old(3), old(4), old(5)];
    want.extend([first.name.clone(), second.name.clone()]);
    want.sort();
    assert_eq!(names().await?, want);
    let row = state().await?.0.context("not recorded")?;
    let bytes = i64::try_from(first.bytes + second.bytes)? + 3;
    assert_eq!((row.files, row.bytes, row.error), (5, bytes, None));
    assert!(row.ok_at.is_some() && row.place.starts_with(&format!("backups/{folder} at ")));

    // One that is not whole there is copied again.
    place.put(&second.name, file.path()).await?;
    s.backups.copy_elsewhere().await?;
    let there = place.list().await?;
    let again = there.iter().find(|c| c.name == second.name).context("gone")?;
    assert_eq!(again.bytes, second.bytes);

    // A failure is told after two hours, and only while copies are wanted.
    save(vec![("backup.s3_secret", json!("wrong-one"))]).await??;
    assert!(s.backups.copy_elsewhere().await.is_err());
    let (row, failed) = state().await?;
    let row = row.context("not recorded")?;
    assert!(row.ok_at.is_some());
    assert!(row.error.is_some_and(|e| e.contains("does not accept")));
    assert_eq!(failed, None);
    sqlx::query("UPDATE backup_copies SET failing_since = failing_since - INTERVAL '3 hours'")
        .execute(s.db.store.pool())
        .await?;
    assert!(s.backups.copy_elsewhere().await.is_err());
    assert!(state().await?.1.is_some());

    // The secret does not go to another address by itself.
    let moved = save(vec![("backup.s3_url", json!("https://s3.example.org"))]).await?;
    assert!(
        matches!(&moved, Err(SettingsError::Several(w)) if w[0].0 == "backup.s3_secret"),
        "{moved:?}"
    );
    save(vec![("backup.copies", json!("none"))]).await??;
    assert_eq!(state().await?.1, None);
    for name in names().await? {
        place.remove(&name).await?;
    }
    s.db.drop_db().await?;
    Ok(())
}

#[tokio::test]
async fn a_share_password_stays_with_its_server() -> Result<()> {
    let Some(s) = set().await? else { return Ok(()) };
    let by = Actor::system("test");
    let save = async |pairs: &[(&str, &str)]| {
        let mut changes = Vec::new();
        for (key, value) in pairs {
            changes.push((SettingDef::find(key).context("no such setting")?, json!(value)));
        }
        Ok::<_, anyhow::Error>(s.settings.set_many(&changes, &by, &Origin::default()).await)
    };
    let (path, password) = ("backup.share_path", "backup.share_password");
    assert!(save(&[(path, "nas")]).await?.is_err(), "no share");
    save(&[(path, r"\\nas\backups"), (password, "hush")]).await??;
    save(&[(path, "//NAS/backups/sentinel")]).await??;
    assert!(save(&[(path, r"\\other\backups")]).await?.is_err());
    save(&[(path, r"\\other\backups"), (password, "hush")]).await??;
    s.db.drop_db().await?;
    Ok(())
}
