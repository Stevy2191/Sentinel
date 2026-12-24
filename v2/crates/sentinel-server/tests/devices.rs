//! Reading devices over SNMP (phase 3, B3), against a test database (they
//! skip without one; see `scripts/test-db.sh`) and simulated devices.

use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use sentinel_server::credentials::{self, CredentialInput};
use sentinel_server::devices::values::{Reading, Values, graphs};
use sentinel_server::devices::{ANSWERS_NAME, SnmpCollector, ports};
use sentinel_server::ingest::{Ingest, IngestConfig, Judge, Skipped};
use sentinel_server::scheduler::{
    CheckId, CheckSpec, Collected, Collector, DeviceCheck, DeviceSpec, ProbeKind, Probes, Scheduler,
    SchedulerConfig,
};
use sentinel_server::secrets::{KeyRing, SecretKey};
use sentinel_server::settings::Settings;
use sentinel_simdevice::{Access, Device, Serving, serve};
use sentinel_snmp::Snmp;
use sentinel_store::audit::{Actor, Origin};
use sentinel_store::host_inventory::{self, Facts, ITSELF};
use sentinel_store::hosts::{self, HostFields};
use sentinel_store::interfaces::{self, Seen};
use sentinel_store::testing::TestDb;
use sentinel_store::{device_values, problems, services, status};
use serde_json::{Value, json};

const SWITCH: &str = include_str!("../../sentinel-simdevice/devices/edgeswitch.snmprec");
const LIMIT: Duration = Duration::from_secs(20);

struct Lab {
    db: TestDb,
    settings: Settings,
    sim: Serving,
    host: i64,
}

impl Lab {
    /// A switch that takes the community `site-ro`, as a host with "SNMP
    /// answers" and a check of a port.
    async fn new() -> Result<Option<Self>> {
        let Some(db) = TestDb::migrated().await? else {
            return Ok(None);
        };
        let settings = Settings::new(db.store.clone(), Arc::new(KeyRing::new(SecretKey::generate()?)));
        let sim = Device::from_text(SWITCH)?;
        let sim = serve("127.0.0.1:0".parse()?, sim, Access::community("site-ro")).await?;
        let mut conn = db.store.pool().acquire().await?;
        let host = hosts::insert(
            &mut conn,
            1,
            &HostFields {
                kind: "device",
                name: "core-sw-01",
                dns_name: None,
                address: Some("127.0.0.1/32".parse()?),
                addresses: &[],
                check_mode: "none",
                check_port: None,
                check_target: "address",
                notes: "",
                links: &json!([]),
            },
        )
        .await?;
        // The port first: its result must still find the other's problem.
        for (name, part) in [("Interface 0/1", "port"), (ANSWERS_NAME, "answers")] {
            services::insert(&mut conn, host, name, "snmp", &json!({ "part": part })).await?;
        }
        drop(conn);
        Ok(Some(Self {
            db,
            settings,
            sim,
            host,
        }))
    }

    async fn credential(&self, name: &str, community: &str) -> Result<i64> {
        let input = CredentialInput {
            name: name.to_owned(),
            kind: "snmp_v2c".to_owned(),
            community: Some(community.to_owned()),
            folders: vec![1],
            ..CredentialInput::default()
        };
        let (actor, origin) = (Actor::system("test"), Origin::default());
        let made = credentials::save(&self.db.store, &self.settings, None, &input, &actor, &origin).await?;
        Ok(made.id)
    }

    fn collector(&self) -> SnmpCollector {
        let keys = self.settings.key_ring();
        SnmpCollector::new(self.db.store.clone(), keys, Snmp::default())
    }

    fn spec(&self, credentials: &[i64]) -> CheckSpec {
        let check = |name: &str, part: &str| DeviceCheck {
            name: name.to_owned(),
            params: json!({ "part": part }),
        };
        CheckSpec {
            id: CheckId::Device(self.host),
            host_id: self.host,
            service: String::new(),
            kind: ProbeKind::Snmp,
            target: Some("127.0.0.1".to_owned()),
            params: Value::Null,
            secrets: Value::Null,
            interval: 60,
            retry_interval: 60,
            max_attempts: 3,
            device: Some(Arc::new(DeviceSpec {
                port: self.sim.addr.port(),
                credentials: credentials.to_vec(),
                checks: vec![check("Interface 0/1", "port"), check(ANSWERS_NAME, "answers")],
            })),
        }
    }
}

fn of<'a>(got: &'a Collected, service: &str) -> &'a str {
    got.results
        .iter()
        .find(|r| r.service == service)
        .map_or("", |r| &r.output)
}

#[tokio::test]
async fn a_quiet_device_is_one_problem() -> Result<()> {
    let Some(lab) = Lab::new().await? else {
        return Ok(());
    };
    let spec = lab.spec(&[lab.credential("site", "site-ro").await?]);
    let snmp = lab.collector();
    let got = snmp.collect(&spec, LIMIT).await;
    assert!(got.ok);
    assert!(of(&got, ANSWERS_NAME).starts_with("sim-edgeswitch answers in "));
    assert_eq!(got.results[0].values[0].metric, "response_time");
    let mut judge = Judge::default();
    judge.results(&lab.db.store, &got.results).await?;

    // An error is an answer.
    lab.sim.device.quirks(|q| {
        q.refuse = vec![(
            sentinel_snmp::Oid::from_slice(&[1]),
            sentinel_simdevice::ErrorStatus::GenErr,
        )];
    });
    assert!(snmp.collect(&spec, LIMIT).await.ok);

    lab.sim.device.quirks(|q| {
        q.refuse.clear();
        q.silent = true;
    });
    // Three polls to be sure; the second and third wait only once.
    for n in 0..3 {
        let mut got = snmp.collect(&spec, LIMIT).await;
        assert!(!got.ok);
        assert!(of(&got, ANSWERS_NAME).starts_with("No answer."), "{got:?}");
        for r in &mut got.results {
            r.at += (n + 1) * 60;
        }
        judge.results(&lab.db.store, &got.results).await?;
    }
    let open: Vec<(String, String, Option<i64>)> = sqlx::query_as(
        "SELECT p.service, p.severity, p.root_id FROM problems p WHERE p.closed_at IS NULL ORDER BY p.service DESC",
    )
    .fetch_all(lab.db.store.pool())
    .await?;
    assert_eq!(open.len(), 2, "{open:?}");
    let (cause, symptom) = (&open[0], &open[1]);
    assert_eq!((cause.0.as_str(), cause.2), (ANSWERS_NAME, None));
    assert_eq!(symptom.0, "Interface 0/1");
    assert!(symptom.2.is_some(), "a symptom of the other: {open:?}");

    // Back again: the cause is over.
    lab.sim.device.quirks(|q| q.silent = false);
    let mut got = snmp.collect(&spec, LIMIT).await;
    for r in &mut got.results {
        r.at += 300;
    }
    judge.results(&lab.db.store, &got.results).await?;
    let mut conn = lab.db.store.pool().acquire().await?;
    let s = problems::status(&mut conn, lab.host, ANSWERS_NAME).await?;
    assert_eq!(s.unwrap_or_default()["state"], "OK");
    drop(conn);
    Ok(lab.db.drop_db().await?)
}

#[tokio::test]
async fn the_credential_that_worked_is_kept() -> Result<()> {
    let Some(lab) = Lab::new().await? else {
        return Ok(());
    };
    let old = lab.credential("old", "not-this-one").await?;
    let right = lab.credential("site", "site-ro").await?;
    let spec = lab.spec(&[old, right]);
    assert!(lab.collector().collect(&spec, LIMIT).await.ok);
    let last: Vec<(i64, bool, bool)> = sqlx::query_as(
        "SELECT id, last_worked_at IS NOT NULL, last_failed_at IS NOT NULL FROM credentials ORDER BY id",
    )
    .fetch_all(lab.db.store.pool())
    .await?;
    assert_eq!(last, [(old, false, true), (right, true, false)]);

    // After a restart the wrong one is not sent any more.
    let failed = "SELECT last_failed_at::TEXT FROM credentials WHERE last_failed_at IS NOT NULL";
    let before: String = sqlx::query_scalar(failed).fetch_one(lab.db.store.pool()).await?;
    assert!(lab.collector().collect(&spec, LIMIT).await.ok);
    let after: String = sqlx::query_scalar(failed).fetch_one(lab.db.store.pool()).await?;
    assert_eq!(after, before);

    // Without any there is nothing to try, and it says so.
    let got = lab.collector().collect(&lab.spec(&[]), LIMIT).await;
    assert!(!got.ok);
    assert!(of(&got, ANSWERS_NAME).starts_with("No SNMP credential"));
    Ok(lab.db.drop_db().await?)
}

#[tokio::test]
async fn a_device_is_one_entry_in_the_plan() -> Result<()> {
    let Some(lab) = Lab::new().await? else {
        return Ok(());
    };
    let id = lab.credential("site", "site-ro").await?;
    for (key, value) in [
        ("snmp.credentials", json!([id])),
        ("snmp.port", json!(lab.sim.addr.port())),
    ] {
        sqlx::query("INSERT INTO host_settings (host_id, key, value) VALUES ($1, $2, $3)")
            .bind(lab.host)
            .bind(key)
            .bind(value)
            .execute(lab.db.store.pool())
            .await?;
    }
    let mut probes = Probes::default();
    probes.collect(ProbeKind::Snmp, Arc::new(lab.collector()));
    let ingest = Ingest::start(lab.db.store.clone(), IngestConfig::default());
    let checks = Scheduler::start(
        lab.db.store.clone(),
        lab.settings.clone(),
        ingest.clone(),
        probes,
        SchedulerConfig::default(),
    );
    checks.reload().await;
    assert_eq!(checks.stats().checks, 1);
    assert_eq!(checks.check_now(lab.host).await, 1);
    for _ in 0..100 {
        if ingest.stats().judged == 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    ingest.flush().await;
    let stats = ingest.stats();
    assert_eq!((stats.judged, stats.points_written), (2, 1));
    let mut conn = lab.db.store.pool().acquire().await?;
    let s = problems::status(&mut conn, lab.host, ANSWERS_NAME).await?;
    assert_eq!(s.unwrap_or_default()["state"], "OK");
    drop(conn);

    // One such check per host.
    let mut conn = lab.db.store.pool().acquire().await?;
    let twice = services::insert(&mut conn, lab.host, "Again", "snmp", &json!({"part": "answers"})).await;
    assert_eq!(
        twice
            .err()
            .and_then(|e| e.unique_violation().map(str::to_owned))
            .as_deref(),
        Some(services::ANSWERS_TAKEN)
    );
    drop(conn);
    Ok(lab.db.drop_db().await?)
}

#[tokio::test]
async fn results_of_a_paused_host_are_dropped_together() -> Result<()> {
    let Some(lab) = Lab::new().await? else {
        return Ok(());
    };
    let spec = lab.spec(&[lab.credential("site", "site-ro").await?]);
    let got = lab.collector().collect(&spec, LIMIT).await;
    sqlx::query("UPDATE hosts SET state = 'paused' WHERE id = $1")
        .bind(lab.host)
        .execute(lab.db.store.pool())
        .await?;
    let judged = Judge::default().results(&lab.db.store, &got.results).await?;
    assert_eq!(judged.len(), 2);
    assert!(judged.iter().all(|j| *j == Err(Skipped::NotEnabled)));
    Ok(lab.db.drop_db().await?)
}

fn port(if_index: i64, name: &str) -> Seen {
    Seen {
        name: name.to_owned(),
        if_index,
        mac: Some(format!("02:00:00:00:00:{}{}", 0, name.len())),
        admin_status: "up".to_owned(),
        oper_status: "up".to_owned(),
        ..Seen::default()
    }
}

#[tokio::test]
async fn a_port_keeps_its_id_when_numbers_change() -> Result<()> {
    let Some(lab) = Lab::new().await? else {
        return Ok(());
    };
    let mut conn = lab.db.store.pool().acquire().await?;
    let first = ports::sync(&mut conn, lab.host, vec![port(1, "a"), port(2, "bb")], true, 1000).await?;
    // Swapped by a restart, and a new one.
    let now = vec![port(1, "bb"), port(2, "a"), port(3, "ccc")];
    let second = ports::sync(&mut conn, lab.host, now, true, 2000).await?;
    assert_eq!((second[&1], second[&2]), (first[&2], first[&1]));
    // One is taken out, and comes back with another number.
    ports::sync(
        &mut conn,
        lab.host,
        vec![port(1, "bb"), port(3, "ccc")],
        true,
        3000,
    )
    .await?;
    let all = interfaces::list(&mut conn, lab.host).await?;
    assert_eq!(
        all.iter().filter(|i| i.gone).map(|i| i.id).collect::<Vec<_>>(),
        [first[&1]]
    );
    let last = ports::sync(
        &mut conn,
        lab.host,
        vec![port(1, "bb"), port(3, "ccc"), port(9, "a")],
        true,
        4000,
    )
    .await?;
    assert_eq!(last[&9], first[&1]);
    // What a flow of then is about.
    for (number, at, id) in [
        (1, 1500, Some(first[&1])),
        (1, 2500, Some(first[&2])),
        (2, 2500, Some(first[&1])),
        (2, 3500, None),
        (9, 5000, Some(first[&1])),
        (1, 500, None),
    ] {
        assert_eq!(
            interfaces::at_number(&mut conn, lab.host, number, at).await?,
            id,
            "{number} at {at}"
        );
    }
    drop(conn);
    Ok(lab.db.drop_db().await?)
}

#[tokio::test]
async fn values_are_kept_and_graphs_outlive_checks() -> Result<()> {
    let Some(lab) = Lab::new().await? else {
        return Ok(());
    };
    let now: i64 = sqlx::query_scalar("SELECT extract(epoch FROM now())::BIGINT")
        .fetch_one(lab.db.store.pool())
        .await?;
    let values = Values::default();
    let read = |rate: f64, power: f64| {
        vec![
            Reading::gauge("port.in", "7", "bps", rate).graphed().named("0/7"),
            Reading::gauge("port.out", "7", "bps", rate).graphed(),
            Reading::gauge("port.in", "8", "bps", rate).graphed(),
            Reading::gauge("optic.power", "7", "dBm", power),
            Reading::text("port.duplex", "7", "full"),
        ]
    };
    let (one, two) = (read(100.0, -3.0), read(300.0, -3.5));
    values.keep(&lab.db.store, lab.host, now - 60, &one).await?;
    // As after a restart of Sentinel: the range goes on.
    let values = Values::default();
    values.keep(&lab.db.store, lab.host, now, &two).await?;
    let mut conn = lab.db.store.pool().acquire().await?;
    let all = device_values::list(&mut conn, lab.host).await?;
    assert_eq!(all.len(), 5);
    let v = all.iter().find(|v| v.metric == "port.in" && v.instance == "7");
    let v = v.map(|v| (v.value, v.low, v.high, v.label.as_str(), v.at));
    assert_eq!(v, Some((Some(300.0), Some(100.0), Some(300.0), "0/7", now)));

    // Graphs are written without a check, and nothing is judged.
    let ingest = Ingest::start(lab.db.store.clone(), IngestConfig::default());
    for (at, r) in [(now - 60, &one), (now, &two)] {
        ingest
            .submit_all(graphs(lab.host, at, r).into_iter().collect())
            .await?;
    }
    ingest.flush().await;
    let stats = ingest.stats();
    assert_eq!((stats.judged, stats.points_written), (0, 6));
    // A check sees those of its port, or one of them.
    for (name, params, metrics) in [
        (
            "Port 7",
            json!({"part": "port", "instance": "7"}),
            &["port.in", "port.out"][..],
        ),
        (
            "Out",
            json!({"part": "port", "instance": "7", "metric": "port.out"}),
            &["port.out"],
        ),
        ("Port 9", json!({"part": "port", "instance": "9"}), &[]),
    ] {
        services::insert(&mut conn, lab.host, name, "snmp", &params).await?;
        let got = status::check_series(&mut conn, lab.host, name, 10).await?;
        assert_eq!(
            got.iter().map(|s| s.metric.as_str()).collect::<Vec<_>>(),
            metrics,
            "{name}"
        );
    }
    drop(conn);
    Ok(lab.db.drop_db().await?)
}

#[tokio::test]
async fn changes_of_hardware_have_a_date() -> Result<()> {
    let Some(lab) = Lab::new().await? else {
        return Ok(());
    };
    let device = |version: &str, psu: bool| {
        let facts = |k: &str, v: &str| Facts::from([(k.to_owned(), v.to_owned())]);
        let mut all = std::collections::BTreeMap::from([(ITSELF.to_owned(), facts("version", version))]);
        if psu {
            all.insert("PSU 1".to_owned(), facts("model", "PWR-1"));
        }
        all
    };
    let mut conn = lab.db.store.pool().acquire().await?;
    for (version, psu, at, changes) in [
        ("1.0", true, 1000, 0),
        ("1.0", true, 2000, 0),
        ("1.1", false, 3000, 2),
        ("1.1", true, 4000, 1),
    ] {
        let got = host_inventory::sync(&mut conn, lab.host, &device(version, psu), true, at).await?;
        assert_eq!(got.len(), changes, "at {at}");
    }
    let last = host_inventory::changes(&mut conn, lab.host, 10).await?;
    assert_eq!(last.len(), 3);
    assert_eq!(
        (last[0].item.as_str(), last[0].at, last[0].after.as_deref()),
        ("PSU 1", 4000, Some("PWR-1"))
    );
    assert!(
        host_inventory::list(&mut conn, lab.host)
            .await?
            .iter()
            .all(|i| !i.gone)
    );
    drop(conn);
    Ok(lab.db.drop_db().await?)
}

#[tokio::test]
async fn a_poll_finds_out_what_the_device_is() -> Result<()> {
    use sentinel_simdevice::Cell;
    let Some(lab) = Lab::new().await? else {
        return Ok(());
    };
    let spec = lab.spec(&[lab.credential("site", "site-ro").await?]);
    let snmp = lab.collector();
    snmp.collect(&spec, LIMIT).await;
    let mut conn = lab.db.store.pool().acquire().await?;
    let known = sentinel_store::snmp_devices::get(&mut conn, lab.host)
        .await?
        .unwrap_or_default();
    assert_eq!(known.profile.as_deref(), Some("generic"));
    assert_eq!(known.credential.map(|c| c.1).as_deref(), Some("site"));
    assert!(known.booted_at < known.looked_at);
    let labels = sentinel_store::labels::list(&mut conn, Some(lab.host)).await?;
    let labels: Vec<_> = labels
        .iter()
        .map(|l| (l.key.as_str(), l.value.as_str(), l.automatic))
        .collect();
    assert_eq!(
        labels,
        [("model", "ES-48-500W", true), ("vendor", "Ubiquiti", true)]
    );

    // The same device again: only the poll itself is asked for.
    let before = lab.sim.device.requests();
    snmp.collect(&spec, LIMIT).await;
    assert_eq!(lab.sim.device.requests(), before + 1);

    // Another serial number behind the same name: it is noticed as soon as
    // something else about it changes, here the firmware in its description.
    let text = |s: &str| Cell::Fixed(sentinel_simdevice::Value::from(s));
    lab.sim
        .device
        .set("1.3.6.1.2.1.1.1.0", text("EdgeSwitch 48-Port 500W, 2.0.0"))?;
    lab.sim
        .device
        .set("1.3.6.1.2.1.47.1.1.1.1.11.1", text("SIMSERIAL009"))?;
    snmp.collect(&spec, LIMIT).await;
    let changes = host_inventory::changes(&mut conn, lab.host, 10).await?;
    let told: Vec<_> = changes
        .iter()
        .map(|c| (c.field.as_str(), c.before.as_deref(), c.after.as_deref()))
        .collect();
    assert_eq!(told, [("serial", Some("SIMSERIAL001"), Some("SIMSERIAL009"))]);
    drop(conn);
    Ok(lab.db.drop_db().await?)
}
