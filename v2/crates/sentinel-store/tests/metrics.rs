//! Database tests for the metrics store (task D2) and the retention rule
//! (#26, #36, #43). They skip without a test database; see
//! `scripts/test-db.sh`.

use anyhow::Result;
use sentinel_store::hosts::{self, HostFields};
use sentinel_store::metrics::{self, Kind, Point, Resolution, Retained, SeriesKey};
use sentinel_store::testing::TestDb;
use serde_json::json;

async fn host(db: &TestDb) -> Result<i64> {
    let mut conn = db.store.pool().acquire().await?;
    let links = json!([]);
    Ok(hosts::insert(
        &mut conn,
        1,
        &HostFields {
            kind: "device",
            name: "core-sw-01",
            dns_name: None,
            address: Some("10.20.0.2/32".parse()?),
            addresses: &[],
            check_mode: "icmp",
            check_port: None,
            check_target: "address",
            notes: "",
            links: &links,
        },
    )
    .await?)
}

fn key(host_id: i64, metric: &str, kind: Kind) -> SeriesKey<'_> {
    SeriesKey {
        host_id,
        service: "",
        metric,
        instance: "",
        kind,
        unit: " ms",
    }
}

#[tokio::test]
async fn points_are_stored_and_rolled_up() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let host = host(&db).await?;
    let mut conn = db.store.pool().acquire().await?;
    let rtt = metrics::series(&mut conn, &key(host, "rtt_avg", Kind::Gauge)).await?;
    assert_eq!(
        metrics::series(&mut conn, &key(host, "rtt_avg", Kind::Gauge)).await?,
        rtt,
        "same series"
    );
    let status = metrics::series(&mut conn, &key(host, "status", Kind::Text)).await?;
    assert_ne!(rtt, status);

    // Two hours of one-minute points ending an hour ago, values 0..9.
    let now: i64 = sqlx::query_scalar("SELECT extract(epoch FROM now())::BIGINT")
        .fetch_one(&mut *conn)
        .await?;
    let start = (now - 3 * 3600) / 3600 * 3600;
    let points: Vec<Point> = (0..120)
        .map(|i| Point {
            series_id: rtt,
            at: start + i * 60,
            value: Some(f64::from(i32::try_from(i % 10).unwrap_or(0))),
            text: None,
        })
        .chain([Point {
            series_id: status,
            at: start,
            value: None,
            text: Some("up".to_owned()),
        }])
        .collect();
    assert_eq!(metrics::insert(&mut conn, &points).await?, 121);
    assert_eq!(metrics::insert(&mut conn, &[]).await?, 0);

    let raw = metrics::read(&mut conn, rtt, start, start + 600, Resolution::Raw).await?;
    assert_eq!(raw.len(), 10);
    assert_eq!((raw[3].at, raw[3].avg, raw[3].samples), (start + 180, 3.0, 1));

    // The aggregates answer at once (real-time), and after a refresh.
    let five = metrics::read(&mut conn, rtt, start, start + 7200, Resolution::FiveMinutes).await?;
    assert_eq!(five.len(), 24);
    assert_eq!(
        (five[0].avg, five[0].min, five[0].max, five[0].samples),
        (2.0, 0.0, 4.0, 5)
    );
    for sql in [
        "CALL refresh_continuous_aggregate('metrics_5m', NULL, now() - interval '1 hour')",
        "CALL refresh_continuous_aggregate('metrics_1h', NULL, now() - interval '1 hour')",
        "CALL refresh_continuous_aggregate('metrics_1d', NULL, now() - interval '1 hour')",
    ] {
        // The database's own job may be refreshing it at this moment.
        let mut tries = 0;
        while let Err(e) = sqlx::query(sql).execute(&mut *conn).await {
            tries += 1;
            if tries > 20 || !e.to_string().contains("concurrent refresh") {
                return Err(e.into());
            }
            tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        }
    }
    let hours = metrics::read(&mut conn, rtt, start, start + 7200, Resolution::Hour).await?;
    assert_eq!(hours.len(), 2);
    assert_eq!((hours[0].avg, hours[0].samples, hours[0].max), (4.5, 60, 9.0));
    let days = metrics::read(&mut conn, rtt, start - 86_400, now, Resolution::Day).await?;
    assert_eq!(days.iter().map(|d| d.samples).sum::<i64>(), 120);

    assert_eq!(
        metrics::latest(&mut conn, status).await?,
        Some((start, None, Some("up".to_owned())))
    );
    assert_eq!(
        metrics::latest(&mut conn, rtt).await?.map(|l| (l.0, l.1)),
        Some((start + 119 * 60, Some(9.0)))
    );

    // A point is a number or text, never both or neither.
    let both = metrics::insert(
        &mut conn,
        &[Point {
            series_id: rtt,
            at: now,
            value: Some(1.0),
            text: Some("x".to_owned()),
        }],
    )
    .await;
    assert!(both.is_err());
    // Deleting the host deletes its series.
    drop(conn);
    let mut conn = db.store.pool().acquire().await?;
    hosts::delete(&mut conn, host).await?;
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM series")
        .fetch_one(&mut *conn)
        .await?;
    assert_eq!(left, 0);
    drop(conn);
    Ok(db.drop_db().await?)
}

#[test]
fn resolution_follows_the_span() {
    assert_eq!(Resolution::for_span(3600), Resolution::Raw);
    assert_eq!(Resolution::for_span(86_400), Resolution::FiveMinutes);
    assert_eq!(Resolution::for_span(30 * 86_400), Resolution::Hour);
    assert_eq!(Resolution::for_span(365 * 86_400), Resolution::Day);
}

#[tokio::test]
async fn retention_can_be_changed() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut conn = db.store.pool().acquire().await?;
    assert!(
        !metrics::set_retention(&mut conn, Retained::Raw, 30).await?,
        "already 30"
    );
    assert!(metrics::set_retention(&mut conn, Retained::Raw, 14).await?);
    let days: Option<String> = sqlx::query_scalar(
        "SELECT config->>'drop_after' FROM timescaledb_information.jobs
         WHERE proc_name = 'policy_retention' AND hypertable_name = 'metrics'",
    )
    .fetch_optional(&mut *conn)
    .await?;
    assert_eq!(days.as_deref(), Some("14 days"));
    assert!(metrics::set_retention(&mut conn, Retained::Hour, 400).await?);
    drop(conn);
    Ok(db.drop_db().await?)
}

/// Tables that do not need a retention policy, and why. A new table must
/// be added here or get a retention policy or purge: this is how #26,
/// #36 and #43 ("grows forever") cannot come back unnoticed.
const NO_RETENTION: &[(&str, &str)] = &[
    // Configuration: as big as what people set up.
    ("backup_runs", "purged after 400 days (backups::purge)"),
    ("backup_trials", "purged after 400 days (backups::purge)"),
    ("backup_copies", "one row"),
    ("restores", "one row per restore"),
    ("settings", "configuration"),
    ("folders", "configuration"),
    ("folder_settings", "configuration"),
    ("hosts", "configuration"),
    ("snmp_devices", "one row per host"),
    ("interfaces", "one row per port, also of those that are gone"),
    ("interface_numbers", "a row when a restart renumbers a port"),
    ("neighbors", "purged 90 days after they were last heard"),
    ("device_offers", "purged 30 days after the device lost it"),
    ("tool_runs", "purged after 90 days (tool_runs::purge)"),
    ("device_values", "purged after a week without a new reading"),
    ("maps", "one row per folder and way of looking at it"),
    ("map_changes", "as big as what people change by hand"),
    ("map_revisions", "one row per folder"),
    ("detection_policies", "configuration"),
    ("scans", "configuration"),
    ("auto_add_rules", "configuration"),
    (
        "found_certificates",
        "purged 30 days after they were last seen (certificates::purge)",
    ),
    ("auto_added", "purged after a year (auto_add::purge)"),
    ("scan_runs", "purged after 90 days (discovery::purge)"),
    (
        "found_devices",
        "purged 30 days after they were last seen, a year when ignored (discovery::purge)",
    ),
    ("host_inventory", "one row per part of a device"),
    (
        "host_inventory_changes",
        "hardware and firmware change a few times a year",
    ),
    ("alert_templates", "configuration"),
    (
        "deleted_hosts",
        "one small row per deleted host that had problems; problems are kept",
    ),
    ("host_settings", "configuration"),
    (
        "config_versions",
        "a year (config_versions::purge), but the newest 50 stay",
    ),
    ("assistants", "configuration"),
    ("assistant_codes", "removed when they run out"),
    ("assistant_tokens", "removed when they run out"),
    (
        "assistant_proposals",
        "retention::apply: 1 year after they are decided",
    ),
    (
        "pending_changes",
        "a year after they are decided (pending_changes::purge)",
    ),
    ("help_articles", "configuration"),
    ("help_images", "removed when no article shows them"),
    ("services", "configuration"),
    ("triggers", "configuration"),
    ("trigger_state", "one row per trigger"),
    ("tag_groups", "configuration"),
    ("tag_choices", "configuration"),
    ("folder_tags", "configuration"),
    ("host_tags", "configuration (one per host and group)"),
    ("tag_suggestions", "one per host and group"),
    (
        "host_labels",
        "configuration (at most 50 per host plus automatic)",
    ),
    ("downtimes", "as big as what people plan"),
    ("downtime_targets", "as big as what people plan"),
    ("downtime_series", "configuration"),
    ("nagios_links", "at most one per host and service"),
    ("downtime_series_targets", "configuration"),
    ("downtime_hosts", "one per downtime and host; reports need them"),
    ("host_parents", "configuration"),
    ("service_dependencies", "configuration"),
    ("time_periods", "configuration"),
    ("on_call_rotations", "configuration"),
    ("on_call_covers", "removed a month after they end (add_cover)"),
    ("custom_fields", "configuration (at most 50)"),
    ("host_custom_fields", "configuration (one per host and field)"),
    (
        "front_panels",
        "configuration (one per device model, at most 500)",
    ),
    ("redundancy_groups", "configuration (at most 50 per site)"),
    ("redundancy_members", "configuration (at most 20 per group)"),
    ("circuits", "configuration (at most 100 per site)"),
    ("device_profiles", "configuration (at most 200)"),
    ("mib_files", "configuration (at most 2,000)"),
    ("saved_graphs", "configuration (at most 200 per person)"),
    ("alert_channels", "configuration"),
    ("alert_actions", "configuration"),
    ("user_media", "a few per account"),
    (
        "alert_escalations",
        "one per problem and action; deleted with either",
    ),
    ("alert_steps", "a few per escalation"),
    ("alert_updates", "emptied every few seconds"),
    ("notifications", "purged hourly (`retention.delivery_log_days`)"),
    ("delivery_attempts", "deleted with their message"),
    ("ticket_desks", "configuration"),
    ("tickets", "one per problem; purged when their problems are gone"),
    ("ticket_problems", "one per problem with a ticket"),
    ("ticket_comments", "deleted with their ticket"),
    ("ticket_jobs", "emptied as the service desk hears of them"),
    ("webhooks", "configuration"),
    ("report_defaults", "one row"),
    ("report_setups", "configuration, at most 200"),
    ("reports", "one per incident or run; people delete them"),
    ("report_versions", "one per correction"),
    ("report_problems", "at most 50 per report"),
    ("report_mails", "one per address and report; deleted with it"),
    ("follow_ups", "what people write"),
    ("problem_causes", "at most one per problem"),
    ("credentials", "configuration"),
    ("credential_places", "configuration"),
    (
        "webhook_deliveries",
        "purged hourly (`retention.delivery_log_days`)",
    ),
    ("user_groups", "configuration"),
    ("user_group_members", "configuration"),
    ("host_groups", "configuration"),
    ("host_group_conditions", "configuration"),
    ("host_group_hosts", "configuration"),
    ("rules", "configuration"),
    ("rule_conditions", "configuration"),
    ("roles", "configuration"),
    ("role_grants", "configuration"),
    ("role_grant_groups", "configuration"),
    ("user_roles", "configuration"),
    ("user_scopes", "configuration"),
    ("microsoft_groups", "configuration"),
    ("microsoft_group_roles", "configuration"),
    ("microsoft_group_folders", "configuration"),
    ("microsoft_group_members", "a few per account"),
    ("directory_groups", "configuration"),
    ("directory_group_roles", "configuration"),
    ("directory_group_folders", "configuration"),
    ("directory_group_members", "a few per account"),
    ("directory_sync", "one row"),
    ("first_run", "one row"),
    ("series", "one row per measured thing; deleted with its host"),
    (
        "check_status",
        "one row per check; deleted with its host or on pause",
    ),
    // Accounts: as big as the number of people.
    ("users", "accounts"),
    ("password_history", "last 5 per account"),
    ("saved_views", "at most 50 per account and page"),
    ("overview_pages", "at most 20 per account"),
    ("mfa_totp", "one per account"),
    ("mfa_recovery_codes", "ten per account"),
    ("passkeys", "a few per account"),
    ("api_tokens", "a few per account"),
    ("breached_passwords", "offline list an admin loads"),
    ("agent_server_key", "one row"),
    ("agent_tokens", "purged hourly, 30 days after they end"),
    ("agents", "a few per server; those that wait are purged hourly"),
    ("agent_runs", "at most 20 per agent"),
    // Purged every hour by `Store::purge_sessions`.
    ("state_changes", "purged hourly (`retention.state_history_days`)"),
    ("sessions", "purged hourly"),
    ("mac_stays", "purged hourly (30 days)"),
    ("arp_stays", "purged hourly (30 days)"),
    ("table_reads", "one row per VLAN of a device"),
    ("links", "as many as there are cables; gone after 7 days unseen"),
    ("links_changed", "one row"),
    ("station_names", "one row per address"),
    ("host_sightings", "the ports that have a host now"),
    (
        "host_stays",
        "purged each round (2 years); a row per change of site",
    ),
    ("host_unclear", "at most one row per host"),
    ("moved_groups", "one row per pair of sites"),
    ("moved_problems", "part of the problem"),
    ("moved_hosts", "part of the problem; one row per host"),
    ("ssh_keys", "one row per device; goes with its host"),
    ("user_credentials", "written by people; at most 20 each"),
    ("user_devices", "one row per person and device they sign in to"),
    ("config_copies", "one row per device; goes with its host"),
    (
        "device_configs",
        "purged hourly (2 years); a row per change, not per copy",
    ),
    ("config_rules", "written by people"),
    ("config_rule_groups", "written by people"),
    ("config_results", "one row per device and rule"),
    ("outside_routes", "purged hourly (30 days)"),
    ("outside_services", "one row per host; written by people"),
    ("wall_jacks", "one row per port; written by people"),
    ("subnets", "written by people"),
    ("line_links", "a few rows per VPN tunnel"),
    ("interface_addresses", "the addresses that routers have now"),
    ("sentinel_place", "one row"),
    ("parent_proposals", "a few rows per host"),
    ("parents_declined", "a few rows per host"),
    ("paths_traced", "one row per host"),
    ("passkey_ceremonies", "purged hourly"),
    ("invitations", "purged hourly"),
    ("password_resets", "purged hourly"),
    // Kept forever by decision (plan: retention table).
    ("audit_log", "kept forever (tamper-evident; plan)"),
    ("config_changes", "kept forever (plan)"),
    (
        "problems",
        "kept forever (plan: problem history feeds reports and SLA)",
    ),
    ("problem_events", "part of the problem"),
    ("comments", "notes people write; deleted with their host"),
    ("first_at_site", "one row per site at most"),
    (
        "host_pauses",
        "availability history; a few rows per host per year",
    ),
];

/// Hypertables and continuous aggregates kept forever by decision.
const KEPT_HYPERTABLES: &[&str] = &["metrics_1d"];

#[tokio::test]
async fn every_growing_table_has_retention() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let pool = db.store.pool();
    let hyper: Vec<String> = sqlx::query_scalar(
        "SELECT hypertable_name::TEXT FROM timescaledb_information.hypertables WHERE hypertable_schema = 'public'
         UNION SELECT view_name::TEXT FROM timescaledb_information.continuous_aggregates",
    )
    .fetch_all(pool)
    .await?;
    let with_policy: Vec<String> = sqlx::query_scalar(
        "SELECT hypertable_name::TEXT FROM timescaledb_information.jobs WHERE proc_name = 'policy_retention'",
    )
    .fetch_all(pool)
    .await?;
    let missing: Vec<&String> = hyper
        .iter()
        .filter(|h| !with_policy.contains(h) && !KEPT_HYPERTABLES.contains(&h.as_str()))
        .collect();
    assert!(
        missing.is_empty(),
        "hypertables without a retention policy: {missing:?}"
    );
    assert!(hyper.contains(&"metrics".to_owned()));

    let tables: Vec<String> = sqlx::query_scalar(
        "SELECT tablename::TEXT FROM pg_tables WHERE schemaname = 'public' AND tablename NOT LIKE '\\_sqlx%'",
    )
    .fetch_all(pool)
    .await?;
    let unknown: Vec<&String> = tables
        .iter()
        .filter(|t| !hyper.contains(t) && !NO_RETENTION.iter().any(|(n, _)| n == *t))
        .collect();
    assert!(
        unknown.is_empty(),
        "new tables need a retention policy, a purge, or a reason in NO_RETENTION: {unknown:?}"
    );
    let stale: Vec<&str> = NO_RETENTION
        .iter()
        .map(|(n, _)| *n)
        .filter(|n| !tables.iter().any(|t| t == n))
        .collect();
    assert!(
        stale.is_empty(),
        "NO_RETENTION lists tables that are gone: {stale:?}"
    );
    Ok(db.drop_db().await?)
}
