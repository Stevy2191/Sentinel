//! Database integration tests for the migration runner and the first
//! migration. They need `SENTINEL_TEST_DATABASE_URL` (set by
//! `scripts/test-db.sh` and by CI) and skip without it, unless
//! `SENTINEL_TEST_REQUIRE_DB` is set, in which case they fail.

use anyhow::Result;
use sentinel_store::testing::TestDb;
use sentinel_store::{MIGRATOR, StoreError};

#[tokio::test]
async fn migrations_apply_to_an_empty_database_and_rerun_is_a_no_op() -> Result<()> {
    let Some(db) = TestDb::new().await? else {
        return Ok(());
    };
    assert_eq!(db.store.schema_version().await?, None);

    db.store.migrate().await?;
    let latest = MIGRATOR.iter().map(|m| m.version).max();
    assert_eq!(db.store.schema_version().await?, latest);

    // A second start (or a second server) changes nothing.
    db.store.migrate().await?;
    assert_eq!(db.store.schema_version().await?, latest);

    Ok(db.drop_db().await?)
}

#[tokio::test]
async fn first_migration_creates_platform_tables_and_timescaledb() -> Result<()> {
    let Some(db) = TestDb::new().await? else {
        return Ok(());
    };
    db.store.migrate().await?;
    assert!(db.store.timescale_version().await?.is_some());

    for table in ["settings", "config_changes", "audit_log"] {
        let found: Option<String> = sqlx::query_scalar("SELECT to_regclass($1)::text")
            .bind(table)
            .fetch_one(db.store.pool())
            .await?;
        assert_eq!(found.as_deref(), Some(table));
    }

    // Every time column in these tables is TIMESTAMPTZ.
    let naive: Vec<String> = sqlx::query_scalar(
        "SELECT table_name || '.' || column_name FROM information_schema.columns
         WHERE table_schema = 'public' AND data_type = 'timestamp without time zone'",
    )
    .fetch_all(db.store.pool())
    .await?;
    assert!(naive.is_empty(), "use TIMESTAMPTZ: {naive:?}");

    Ok(db.drop_db().await?)
}

#[tokio::test]
async fn audit_log_is_append_only() -> Result<()> {
    let Some(db) = TestDb::new().await? else {
        return Ok(());
    };
    db.store.migrate().await?;
    let pool = db.store.pool();
    let zero = vec![0u8; 32];
    let one = vec![1u8; 32];
    sqlx::query(
        "INSERT INTO audit_log (actor_kind, actor_name, action, outcome, prev_hash, hash)
         VALUES ('system', 'test', 'test.event', 'success', $1, $2)",
    )
    .bind(&zero)
    .bind(&one)
    .execute(pool)
    .await?;

    for stmt in [
        "UPDATE audit_log SET actor_name = 'someone else'",
        "DELETE FROM audit_log",
        "TRUNCATE audit_log",
    ] {
        let err = sqlx::query(stmt).execute(pool).await.expect_err(stmt).to_string();
        assert!(err.contains("append-only"), "{stmt}: {err}");
    }
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM audit_log")
        .fetch_one(pool)
        .await?;
    assert_eq!(count, 1);

    Ok(db.drop_db().await?)
}

#[tokio::test]
async fn config_changes_requires_before_and_after_to_match_the_action() -> Result<()> {
    let Some(db) = TestDb::new().await? else {
        return Ok(());
    };
    db.store.migrate().await?;
    let insert = "INSERT INTO config_changes
        (actor_kind, actor_name, object_type, object_id, action, before, after)
        VALUES ('user', 'admin', 'host', '1', $1, $2::jsonb, $3::jsonb)";
    let cases = [
        ("create", None, Some("{}"), true),
        ("create", Some("{}"), Some("{}"), false),
        ("update", Some("{}"), Some("{}"), true),
        ("update", None, Some("{}"), false),
        ("delete", Some("{}"), None, true),
        ("delete", Some("{}"), Some("{}"), false),
        ("rename", Some("{}"), Some("{}"), false),
    ];
    for (action, before, after, ok) in cases {
        let res = sqlx::query(insert)
            .bind(action)
            .bind(before)
            .bind(after)
            .execute(db.store.pool())
            .await;
        assert_eq!(res.is_ok(), ok, "{action} {before:?} {after:?}: {res:?}");
    }
    Ok(db.drop_db().await?)
}

#[tokio::test]
async fn a_database_from_a_newer_sentinel_is_refused() -> Result<()> {
    let Some(db) = TestDb::new().await? else {
        return Ok(());
    };
    db.store.migrate().await?;
    // Pretend a newer build applied migration 9999.
    sqlx::query(
        "INSERT INTO _sqlx_migrations (version, description, success, checksum, execution_time)
         SELECT 9999, 'from the future', true, checksum, 0 FROM _sqlx_migrations LIMIT 1",
    )
    .execute(db.store.pool())
    .await?;

    let err = db.store.migrate().await.expect_err("must refuse");
    assert!(matches!(err, StoreError::DatabaseTooNew(9999)), "{err}");
    assert!(err.to_string().contains("newer Sentinel"), "{err}");

    Ok(db.drop_db().await?)
}

#[tokio::test]
async fn an_edited_migration_is_refused() -> Result<()> {
    let Some(db) = TestDb::new().await? else {
        return Ok(());
    };
    db.store.migrate().await?;
    sqlx::query("UPDATE _sqlx_migrations SET checksum = '\\x00'::bytea WHERE version = 1")
        .execute(db.store.pool())
        .await?;

    let err = db.store.migrate().await.expect_err("must refuse");
    assert!(matches!(err, StoreError::MigrationEdited(1)), "{err}");

    Ok(db.drop_db().await?)
}
