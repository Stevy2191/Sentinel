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

/// Migration 0160 gives hypervisors a category of their own, and whatever
/// was set up for "Servers" still covers them.
#[tokio::test]
async fn hypervisors_get_a_category_and_nothing_loses_them() -> Result<()> {
    for own in [false, true] {
        let Some(db) = TestDb::new().await? else {
            return Ok(());
        };
        let pool = db.store.pool();
        MIGRATOR.run_to(159, pool).await?;
        if own {
            // Someone made one already.
            sqlx::query("INSERT INTO tag_choices (group_id, name) VALUES (5, 'hypervisors')")
                .execute(pool)
                .await?;
        }
        sqlx::raw_sql(
            "INSERT INTO folders (parent_id, name) VALUES (1, 'Cluster');
             INSERT INTO folders (parent_id, name) SELECT id, 'Rack' FROM folders WHERE name = 'Cluster';
             INSERT INTO hosts (folder_id, name, check_mode)
                 SELECT CASE WHEN n LIKE 'rack%' THEN (SELECT id FROM folders WHERE name = 'Rack') ELSE 1 END, n, 'none'
                 FROM unnest('{own-hv,rack-hv,rack-srv,srv,by-hand}'::text[]) n;
             CREATE FUNCTION pg_temp.choice(g BIGINT, k TEXT) RETURNS BIGINT LANGUAGE sql
                 AS 'SELECT id FROM public.tag_choices WHERE group_id = g AND built_in = k';
             INSERT INTO folder_tags SELECT id, 1, pg_temp.choice(1, 'hypervisor') FROM folders WHERE name = 'Cluster';
             INSERT INTO host_tags SELECT h.id, 1, pg_temp.choice(1, v.role), 'manual'
                 FROM hosts h JOIN (VALUES ('own-hv', 'hypervisor'), ('rack-srv', 'server'), ('srv', 'server'),
                                           ('by-hand', 'hypervisor')) v (name, role) USING (name);
             INSERT INTO host_tags SELECT id, 5, pg_temp.choice(5, 'servers'),
                 CASE name WHEN 'by-hand' THEN 'manual' ELSE 'auto' END FROM hosts;
             INSERT INTO host_groups (name) VALUES ('Servers'), ('Network');
             INSERT INTO host_group_conditions (group_id, kind, tag_group_id, choice_id)
                 SELECT id, 'tag', 5, pg_temp.choice(5, lower(name)) FROM host_groups;
             INSERT INTO rules (rule_set, position, settings) VALUES ('test', 0, '{\"a\": 1}');
             INSERT INTO rule_conditions (rule_id, kind, tag_group_id, choice_id)
                 SELECT id, 'tag', 5, pg_temp.choice(5, 'servers') FROM rules;
             INSERT INTO alert_actions (name, steps, conditions) VALUES ('Admin', '[]', jsonb_build_array(
                 jsonb_build_object('kind', 'severity', 'at_least', 'high'),
                 jsonb_build_object('kind', 'tag', 'group_id', 5, 'choice_ids',
                                    jsonb_build_array(pg_temp.choice(5, 'servers')))));
             INSERT INTO downtimes (starts_at, ends_at, reason, author)
                 VALUES (now() - interval '3 days', now() - interval '2 days', 'over', 'a'),
                        (now(), now() + interval '1 day', 'now', 'a');
             INSERT INTO downtime_targets SELECT id, 0, 'tag', pg_temp.choice(5, 'servers'), 5, 'Category: Servers'
                 FROM downtimes;",
        )
        .execute(pool)
        .await?;
        db.store.migrate().await?;

        let key = "(SELECT built_in FROM tag_choices WHERE id = choice_id)";
        let texts = async |sql: String| {
            sqlx::query_scalar::<_, String>(sqlx::AssertSqlSafe(sql))
                .fetch_all(pool)
                .await
        };
        assert_eq!(
            texts(format!(
                "SELECT h.name || ' ' || {key} FROM host_tags t JOIN hosts h ON h.id = host_id
                 WHERE group_id = 5 ORDER BY h.name"
            ))
            .await?,
            [
                "by-hand servers",
                "own-hv hypervisors",
                "rack-hv hypervisors",
                "rack-srv servers",
                "srv servers"
            ]
        );
        let choices =
            texts("SELECT built_in FROM tag_choices WHERE group_id = 5 ORDER BY position, id".to_owned())
                .await?;
        assert_eq!(choices.iter().filter(|c| *c == "hypervisors").count(), 1);
        if !own {
            assert_eq!(choices[..4], ["network", "servers", "hypervisors", "power"]);
        }
        assert_eq!(
            texts("SELECT built_in FROM tag_choices WHERE group_id = 5 ORDER BY shipped_position".to_owned())
                .await?[..4],
            ["network", "servers", "hypervisors", "power"]
        );
        assert_eq!(
            texts(format!(
                "SELECT g.name || ' ' || {key} FROM host_group_conditions c JOIN host_groups g ON g.id = c.group_id
                 ORDER BY 1"
            ))
            .await?,
            ["Network network", "Servers hypervisors", "Servers servers"]
        );
        assert_eq!(
            texts(format!("SELECT {key} FROM rule_conditions ORDER BY 1")).await?,
            ["hypervisors", "servers"]
        );
        assert_eq!(
            texts(
                "SELECT c.built_in FROM alert_actions a, jsonb_array_elements(a.conditions->1->'choice_ids') i
                 JOIN tag_choices c ON c.id = i::BIGINT WHERE a.name = 'Admin' ORDER BY 1"
                    .to_owned()
            )
            .await?,
            ["hypervisors", "servers"]
        );
        assert_eq!(
            texts(
                "SELECT d.reason || ' ' || c.built_in FROM downtime_targets t JOIN downtimes d ON d.id = t.downtime_id
                 JOIN tag_choices c ON c.id = t.ref_id ORDER BY 1"
                    .to_owned()
            )
            .await?,
            ["now hypervisors", "now servers", "over servers"]
        );
        db.drop_db().await?;
    }
    Ok(())
}
