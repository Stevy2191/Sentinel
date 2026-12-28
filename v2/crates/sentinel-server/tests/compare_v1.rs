//! Sentinel 1's database, made with its own migrations, beside this one's.
//! Needs PostgreSQL + TimescaleDB: run `v2/scripts/test-db.sh`.

use anyhow::{Context, Result};
use sentinel_server::compare_v1::compare;
use sentinel_store::testing::TestDb;
use sqlx::AssertSqlSafe;

async fn sentinel_1() -> Result<Option<TestDb>> {
    let Some(db) = TestDb::new().await? else {
        return Ok(None);
    };
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../backend/migrations");
    let mut files: Vec<_> = std::fs::read_dir(&dir)?
        .map(|f| Ok(f?.path()))
        .collect::<Result<Vec<_>>>()?;
    files.retain(|f| f.extension().is_some_and(|e| e == "sql"));
    files.sort();
    for f in files {
        let sql = std::fs::read_to_string(&f)?;
        sqlx::raw_sql(AssertSqlSafe(sql))
            .execute(db.store.pool())
            .await
            .with_context(|| f.display().to_string())?;
    }
    Ok(Some(db))
}

#[tokio::test]
async fn both_say_the_same_of_a_device_or_it_is_listed() -> Result<()> {
    let (Some(v1), Some(v2)) = (sentinel_1().await?, TestDb::migrated().await?) else {
        return Ok(());
    };
    // Ten hours, 5 minutes apart. In Sentinel 1 the third port has no twin.
    sqlx::raw_sql(
        "INSERT INTO sites (name) VALUES ('HQ');
         INSERT INTO snmp_credentials (name, version) VALUES ('Switches', '2c');
         INSERT INTO devices (site_id, credential_id, name, host, model, serial)
             SELECT (SELECT id FROM sites WHERE name = 'HQ'), (SELECT id FROM snmp_credentials), d.*
             FROM (VALUES ('core-sw-01', '10.20.1.1', 'EX-48', 'EXAMPLE1'),
                          ('ups-01', 'ups-01.example.org', NULL, NULL),
                          ('gone-sw', '10.20.1.9', NULL, NULL)) d;
         INSERT INTO device_interfaces (device_id, if_index, name, alias, speed_bps, oper_status)
             SELECT id, n, 'port ' || n, CASE n WHEN 1 THEN 'Uplink' ELSE '' END, 1000000000, 'up'
             FROM devices, generate_series(1, 3) n WHERE name = 'core-sw-01';
         INSERT INTO metrics.series (device_id, metric, instance, interface_id)
             SELECT device_id, 'if_in_bps', id::text, id FROM device_interfaces
             UNION ALL SELECT i.device_id, m, i.id::text, i.id FROM device_interfaces i,
                              unnest(ARRAY['if_in_errors_pm', 'if_out_errors_pm']) m WHERE i.if_index = 1
             UNION ALL SELECT id, 'ups_charge_pct', '', NULL FROM devices WHERE name = 'ups-01';
         INSERT INTO metrics.samples (time, series_id, value)
             SELECT date_trunc('hour', now()) - n * interval '5 minutes', id,
                    CASE metric WHEN 'if_in_bps' THEN 50000000 WHEN 'ups_charge_pct' THEN 100 ELSE 120 END
             FROM metrics.series, generate_series(1, 120) n;",
    )
    .execute(v1.store.pool())
    .await?;
    // Port 1 agrees; port 2 is read as half as much, is slower and is down.
    sqlx::raw_sql(
        "INSERT INTO hosts (folder_id, name, address, dns_name)
             SELECT min(id), 'Core switch', '10.20.1.1'::inet, NULL FROM folders
             UNION ALL SELECT min(id), 'Battery', '10.20.1.2', 'ups-01.example.org' FROM folders;
         INSERT INTO snmp_devices (host_id, looked_at) SELECT id, now() FROM hosts;
         INSERT INTO host_inventory (host_id, item, facts)
             SELECT id, 'device', '{\"model\": \"ex-48\", \"serial\": \"EXAMPLE2\"}' FROM hosts WHERE name = 'Core switch';
         INSERT INTO interfaces (host_id, key, name, description, if_index, speed_bps, oper_status)
             SELECT id, n, 'Port ' || n, CASE n WHEN 1 THEN 'Uplink' ELSE '' END, n,
                    1000000000 / n, CASE n WHEN 1 THEN 'up' ELSE 'down' END
             FROM hosts, generate_series(1, 2) n WHERE name = 'Core switch';
         INSERT INTO series (host_id, service, metric, instance, kind, unit)
             SELECT host_id, '@device', 'port.in', id::text, 'gauge', 'bps' FROM interfaces
             UNION ALL SELECT host_id, '@device', 'port.errors', id::text, 'gauge', '/s' FROM interfaces WHERE if_index = 1
             UNION ALL SELECT id, '@device', 'battery_charge', '', 'gauge', '%' FROM hosts WHERE name = 'Battery';
         INSERT INTO metrics (series_id, at, value)
             SELECT s.id, date_trunc('hour', now()) - n * interval '5 minutes' + interval '7 seconds',
                    CASE WHEN s.metric = 'battery_charge' THEN 99 WHEN s.metric = 'port.errors' THEN 4 WHEN i.if_index = 1 THEN 51000000 ELSE 25000000 END
             FROM series s LEFT JOIN interfaces i ON i.id::text = s.instance, generate_series(1, 120) n;",
    )
    .execute(v2.store.pool())
    .await?;

    let mut conn = v2.store.pool().acquire().await?;
    let r = compare(&v1.url(), &mut conn, 7).await?;
    drop(conn);
    assert_eq!((r.devices, r.ports, r.values, r.same), (2, 2, 4, 3), "{r}");
    let has = |lines: &[String], what: &str| {
        assert!(lines.iter().any(|l| l.contains(what)), "{what} is not in {r}")
    };
    for what in [
        "core-sw-01: serial number \"EXAMPLE1\" and \"EXAMPLE2\"",
        "core-sw-01: Port 2: speed 1000000000 and 500000000",
        "core-sw-01: Port 2: up and down right now",
        "core-sw-01: ports only in Sentinel 1: port 3",
        "core-sw-01: Port 2: port.in: 10 of 10 hours differ",
        ": 50000000 and 25000000",
    ] {
        has(&r.differences, what);
    }
    assert_eq!(r.differences.len(), 5, "{r}");
    has(&r.notes, "gone-sw: Sentinel 2 reads no device");
    has(&r.notes, "core-sw-01: 1 of 3 if_in_bps");

    // A database of something else.
    let mut conn = v2.store.pool().acquire().await?;
    let e = compare(&v2.url(), &mut conn, 7).await.expect_err("no Sentinel 1");
    assert!(e.to_string().contains("no database of Sentinel 1"), "{e}");
    drop(conn);
    v1.drop_db().await?;
    v2.drop_db().await?;
    Ok(())
}
