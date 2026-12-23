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

/// Migration 0028 guesses what the hosts from before are, only where it is
/// plain.
#[tokio::test]
async fn existing_hosts_get_a_kind() -> Result<()> {
    let Some(db) = TestDb::new().await? else {
        return Ok(());
    };
    db.store.migrate().await?;
    let pool = db.store.pool();
    // Name, address, DNS name, kinds of its services, what it is.
    type Before = (
        &'static str,
        Option<&'static str>,
        Option<&'static str>,
        &'static [&'static str],
        &'static str,
    );
    let hosts: [Before; 9] = [
        ("core-sw-01", Some("10.20.0.2"), None, &["icmp", "http"], "device"),
        (
            "both",
            Some("10.20.0.3"),
            Some("example.net"),
            &["domain"],
            "device",
        ),
        (
            "nas-01",
            None,
            Some("nas-01.example.org"),
            &["icmp", "http", "domain"],
            "device",
        ),
        ("vps", None, Some("example.com"), &["domain", "tcp"], "device"),
        ("bare", None, Some("example.edu"), &[], "device"),
        (
            "domain",
            None,
            Some("example.org"),
            &["dns", "domain", "icmp", "tls"],
            "domain",
        ),
        ("site", None, Some("www.example.org"), &["http", "tls"], "website"),
        ("backup", None, None, &["push"], "job"),
        ("empty", None, None, &[], "device"),
    ];
    for (name, address, dns, services, _) in hosts {
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO hosts (folder_id, name, address, dns_name, check_mode)
             VALUES (1, $1, $2::inet, $3, 'none') RETURNING id",
        )
        .bind(name)
        .bind(address)
        .bind(dns)
        .fetch_one(pool)
        .await?;
        for kind in services {
            sqlx::query("INSERT INTO services (host_id, name, kind) VALUES ($1, $2, $2)")
                .bind(id)
                .bind(kind)
                .execute(pool)
                .await?;
        }
    }
    let (_, guess) = include_str!("../../../migrations/0028_host_kind.sql")
        .split_once("-- Hosts from before")
        .expect("the migration's second part");
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!("-- {guess}")))
        .execute(pool)
        .await?;
    for (name, .., kind) in hosts {
        let found: String = sqlx::query_scalar("SELECT kind FROM hosts WHERE name = $1")
            .bind(name)
            .fetch_one(pool)
            .await?;
        assert_eq!(found, kind, "{name}");
    }
    Ok(db.drop_db().await?)
}

/// Migration 0029 clears what a host check left behind on hosts that no
/// longer have one, and nothing else.
#[tokio::test]
async fn old_host_check_results_are_cleared() -> Result<()> {
    let Some(db) = TestDb::new().await? else {
        return Ok(());
    };
    db.store.migrate().await?;
    let pool = db.store.pool();
    for (name, mode) in [("www", "none"), ("core-sw-01", "icmp")] {
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO hosts (folder_id, name, address, check_mode)
             VALUES (1, $1, '10.20.0.2', $2) RETURNING id",
        )
        .bind(name)
        .bind(mode)
        .fetch_one(pool)
        .await?;
        for service in ["", "HTTP"] {
            sqlx::query(
                "INSERT INTO check_status (host_id, service, state, state_type, output, status)
                 VALUES ($1, $2, 'CRITICAL', 'hard', 'old', '{}')",
            )
            .bind(id)
            .bind(service)
            .execute(pool)
            .await?;
            sqlx::query(
                "INSERT INTO problems (host_id, service, severity, output, opened_at, last_change_at)
                 VALUES ($1, $2, 'high', 'old', now(), now())",
            )
            .bind(id)
            .bind(service)
            .execute(pool)
            .await?;
        }
    }
    sqlx::raw_sql(include_str!(
        "../../../migrations/0029_no_host_check_leftovers.sql"
    ))
    .execute(pool)
    .await?;
    for sql in [
        "SELECT h.name || '/' || c.service FROM check_status c JOIN hosts h ON h.id = c.host_id ORDER BY 1",
        "SELECT h.name || '/' || p.service FROM problems p JOIN hosts h ON h.id = p.host_id
         WHERE p.closed_at IS NULL ORDER BY 1",
    ] {
        let left: Vec<String> = sqlx::query_scalar(sql).fetch_all(pool).await?;
        assert_eq!(left, ["core-sw-01/", "core-sw-01/HTTP", "www/HTTP"]);
    }
    let changes: i64 = sqlx::query_scalar("SELECT count(*) FROM state_changes")
        .fetch_one(pool)
        .await?;
    assert_eq!(changes, 4, "the past stays");
    Ok(db.drop_db().await?)
}
