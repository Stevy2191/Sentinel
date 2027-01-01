//! Reading devices over SNMP (phase 3, B3), against a test database (they
//! skip without one; see `scripts/test-db.sh`) and simulated devices.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use sentinel_profiles::format::{Limits, Pair};
use sentinel_server::access::Scope;
use sentinel_server::credentials::{self, CredentialInput};
use sentinel_server::devices::values::{Reading, Values, graphs};
use sentinel_server::devices::{ANSWERS_NAME, SnmpCollector, ports};
use sentinel_server::ingest::{Ingest, IngestConfig, Judge, Skipped, Verdict};
use sentinel_server::maps::fast::{Fast, Wanted};
use sentinel_server::scheduler::{
    CheckId, CheckSpec, Collected, Collector, DeviceCheck, DeviceSpec, ProbeKind, Probes, Scheduler,
    SchedulerConfig,
};
use sentinel_server::secrets::{KeyRing, SecretKey};
use sentinel_server::services::{ServiceError, ServiceInput, Services};
use sentinel_server::settings::Settings;
use sentinel_simdevice::{Access, Cell, Device, Serving, serve};
use sentinel_snmp::Snmp;
use sentinel_state::ServiceState;
use sentinel_store::audit::{Actor, Origin};
use sentinel_store::host_inventory::{self, Facts, ITSELF};
use sentinel_store::hosts::{self, HostFields};
use sentinel_store::interfaces::{self, Kind, Seen};
use sentinel_store::neighbors::{self, Neighbor};
use sentinel_store::testing::TestDb;
use sentinel_store::{device_values, metrics, problems, services, status};
use serde_json::{Value, json};

const SWITCH: &str = include_str!("../../sentinel-simdevice/devices/edgeswitch.snmprec");
const UPS: &str = include_str!("../../sentinel-simdevice/devices/ups.snmprec");
const GATEWAY: &str = include_str!("../../sentinel-simdevice/devices/unifi-gateway.snmprec");
const UNIFI: &str = include_str!("../../sentinel-simdevice/devices/unifi-switch.snmprec");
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
        Self::with(SWITCH).await
    }

    /// The same with another device.
    async fn with(device: &str) -> Result<Option<Self>> {
        let Some(db) = TestDb::migrated().await? else {
            return Ok(None);
        };
        let settings = Settings::new(db.store.clone(), Arc::new(KeyRing::new(SecretKey::generate()?)));
        let sim = Device::from_text(device)?;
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
            levels: Default::default(),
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
                watch: Vec::new(),
                others: std::collections::BTreeMap::new(),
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

/// A switch whose community has an empty view answers and gives nothing. That
/// is one problem, and what was known of the device stays.
#[tokio::test]
async fn a_device_without_data_is_one_problem() -> Result<()> {
    let Some(lab) = Lab::new().await? else {
        return Ok(());
    };
    let spec = lab.spec(&[lab.credential("site", "site-ro").await?]);
    let snmp = lab.collector();
    let mut judge = Judge::default();
    judge
        .results(&lab.db.store, &snmp.collect(&spec, LIMIT).await.results)
        .await?;
    let known = || async {
        let mut conn = lab.db.store.pool().acquire().await?;
        let d = sentinel_store::snmp_devices::get(&mut conn, lab.host).await?;
        let parts = host_inventory::list(&mut conn, lab.host).await?;
        anyhow::Ok(d.map(|d| (d.profile, d.object_id, d.description, parts.len())))
    };
    let before = known().await?;

    let mut all = Default::default();
    lab.sim.device.change(|tree| all = std::mem::take(tree));
    for n in 0..4 {
        let mut got = snmp.collect(&spec, LIMIT).await;
        assert!(!got.ok);
        assert!(
            of(&got, ANSWERS_NAME).starts_with("The device answers, but gives no data."),
            "{got:?}"
        );
        assert_eq!(got.results[0].verdict, Verdict::Service(ServiceState::Critical));
        assert_eq!(got.results[1].verdict, Verdict::Service(ServiceState::Unknown));
        for r in &mut got.results {
            r.at += (n + 1) * 60;
        }
        judge.results(&lab.db.store, &got.results).await?;
    }
    let causes: Vec<String> =
        sqlx::query_scalar("SELECT service FROM problems WHERE closed_at IS NULL AND root_id IS NULL")
            .fetch_all(lab.db.store.pool())
            .await?;
    assert_eq!(causes, [ANSWERS_NAME]);
    assert_eq!(known().await?, before);

    // Without its name, but with its ports, it is fine.
    let system = sentinel_snmp::Oid::from_slice(&sentinel_snmp::SYSTEM);
    lab.sim.device.change(|tree| {
        *tree = all;
        tree.retain(|o, _| !o.starts_with(&system));
    });
    let got = snmp.collect(&spec, LIMIT).await;
    assert!(got.ok);
    assert!(of(&got, ANSWERS_NAME).starts_with("Answers in "), "{got:?}");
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

/// The last hour of a port that loses packets all the time is known after a
/// start of Sentinel.
#[tokio::test]
async fn the_last_hour_of_a_port_is_in_the_graphs() -> Result<()> {
    use sentinel_server::devices::port_hour::Hour;
    let Some(lab) = Lab::new().await? else {
        return Ok(());
    };
    let now: i64 = sqlx::query_scalar("SELECT extract(epoch FROM now())::BIGINT")
        .fetch_one(lab.db.store.pool())
        .await?;
    let ingest = Ingest::start(lab.db.store.clone(), IngestConfig::default());
    for minute in 1..=64 {
        let of = |metric: &str, v: f64| Reading::gauge(metric, "7", "/s", v).graphed();
        let all = [
            of("port.out", 130e6),
            of("port.out_unicast", 9_000.0),
            of("port.out_multicast", 1_000.0),
            of("port.out_discards", 100.0),
            of("port.in_errors", 0.25),
        ];
        let result = graphs(lab.host, now - minute * 60, &all);
        ingest.submit_all(result.into_iter().collect()).await?;
    }
    ingest.flush().await;
    let mut conn = lab.db.store.pool().acquire().await?;
    let speed = Some(1_000_000_000);
    let hour = Hour::read(&mut conn, lab.host, 7, speed, false, now).await?;
    assert!(hour.dropped(Some(80.0)).is_some_and(|v| (v - 0.99).abs() < 0.01));
    assert_eq!(hour.damaged(), Some(0.25));
    let none = Hour::read(&mut conn, lab.host, 8, speed, false, now).await?;
    assert_eq!((none.dropped(None), none.damaged()), (None, None));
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
            .all(|i| i.gone_at.is_none())
    );
    drop(conn);
    Ok(lab.db.drop_db().await?)
}

#[tokio::test]
async fn a_poll_finds_out_what_the_device_is() -> Result<()> {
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
    assert_eq!(known.profile.as_deref(), Some("edgeswitch"));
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

    // The same device again: only the poll itself is asked for, its CPU and
    // memory, and its uplink in three questions.
    snmp.tables_read(lab.host).await;
    let before = lab.sim.device.requests();
    snmp.collect(&spec, LIMIT).await;
    assert_eq!(lab.sim.device.requests(), before + 5);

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
    assert_eq!(
        told,
        [
            ("version", Some("1.9.3.5372984"), Some("2.0.0")),
            ("serial", Some("SIMSERIAL001"), Some("SIMSERIAL009")),
        ]
    );
    drop(conn);
    Ok(lab.db.drop_db().await?)
}

/// What was measured of a port, by its name.
fn measured(got: &Collected, id: i64, metric: &str) -> Option<f64> {
    let id = id.to_string();
    let values = got.results.iter().flat_map(|r| &r.values);
    values
        .filter(|v| v.metric == metric && v.instance == id)
        .find_map(|v| v.value)
}

/// Lets a minute or more go by for the device and for Sentinel.
async fn pass(lab: &Lab, snmp: &SnmpCollector, seconds: u64) {
    let time = Duration::from_secs(seconds);
    lab.sim.device.pass(time);
    snmp.pass(lab.host, time).await;
}

/// The spec with a check that watches this port.
fn watching(lab: &Lab, credentials: &[i64], port: i64) -> CheckSpec {
    let mut spec = lab.spec(credentials);
    if let Some(d) = spec.device.as_mut().and_then(Arc::get_mut) {
        d.checks[0].params = json!({"part": "port", "instance": port.to_string()});
    }
    spec
}

#[tokio::test]
async fn ports_are_read_at_two_speeds() -> Result<()> {
    let Some(lab) = Lab::new().await? else {
        return Ok(());
    };
    let credential = lab.credential("site", "site-ro").await?;
    let snmp = lab.collector();
    snmp.collect(&lab.spec(&[credential]), LIMIT).await;
    let mut conn = lab.db.store.pool().acquire().await?;
    let all = interfaces::list(&mut conn, lab.host).await?;
    let id = |name: &str| all.iter().find(|i| i.seen.name == name).map_or(0, |i| i.id);
    let (one, two) = (id("0/1"), id("0/2"));
    let first = &all[0].seen;
    assert_eq!(
        (first.kind, first.speed_bps, first.description.as_str()),
        (Kind::Physical, Some(1_000_000_000), "Uplink to MDF")
    );

    // A minute later only the port with a check is read, with everything.
    let spec = watching(&lab, &[credential], one);
    pass(&lab, &snmp, 60).await;
    let got = snmp.collect(&spec, LIMIT).await;
    let near = |v: Option<f64>, want: f64| v.is_some_and(|v| (v - want).abs() < want / 20.0);
    // It was not read by itself before, but its counters are known.
    assert!(near(measured(&got, one, "port.in"), 100_000.0), "{got:?}");
    assert!(near(measured(&got, one, "port.out"), 25_000.0));
    assert_eq!(measured(&got, one, "port.in_errors"), Some(0.0));
    assert_eq!(measured(&got, two, "port.in"), None);

    // It goes down: that is known at once, the others' state later.
    let down = || Cell::Fixed(sentinel_simdevice::Value::Integer(2));
    for port in ["1", "2"] {
        lab.sim
            .device
            .set(&format!("1.3.6.1.2.1.2.2.1.8.{port}"), down())?;
    }
    pass(&lab, &snmp, 60).await;
    snmp.collect(&spec, LIMIT).await;
    let all = interfaces::list(&mut conn, lab.host).await?;
    let state = |id: i64| {
        all.iter()
            .find(|i| i.id == id)
            .map(|i| i.seen.oper_status.clone())
    };
    assert_eq!(
        (state(one).as_deref(), state(two).as_deref()),
        (Some("down"), Some("up"))
    );

    // After five minutes all of them.
    pass(&lab, &snmp, 180).await;
    let got = snmp.collect(&spec, LIMIT).await;
    assert!(measured(&got, two, "port.in").is_some());
    let all = interfaces::list(&mut conn, lab.host).await?;
    assert_eq!(
        all.iter()
            .find(|i| i.id == two)
            .map(|i| i.seen.oper_status.as_str()),
        Some("down")
    );
    let values = device_values::list(&mut conn, lab.host).await?;
    let used = values
        .iter()
        .find(|v| v.metric == "port.in_used" && v.instance == one.to_string());
    assert!(near(used.and_then(|v| v.value), 0.01));
    drop(conn);
    Ok(lab.db.drop_db().await?)
}

#[tokio::test]
async fn ports_on_a_map_are_read_often_while_somebody_looks() -> Result<()> {
    let Some(lab) = Lab::new().await? else {
        return Ok(());
    };
    let credential = lab.credential("site", "site-ro").await?;
    lab.collector().collect(&lab.spec(&[credential]), LIMIT).await;
    let mut conn = lab.db.store.pool().acquire().await?;
    let all = interfaces::list(&mut conn, lab.host).await?;
    sqlx::query("INSERT INTO host_settings (host_id, key, value) VALUES ($1, 'snmp.port', $2)")
        .bind(lab.host)
        .bind(json!(lab.sim.addr.port()))
        .execute(&mut *conn)
        .await?;
    drop(conn);
    let wanted = |port: &interfaces::Interface, name: &str| Wanted {
        host: lab.host,
        port: port.id,
        number: u32::try_from(port.seen.if_index).unwrap_or(0),
        name: name.to_owned(),
        speed: port.seen.speed_bps,
    };
    let (one, two) = (&all[0], &all[1]);
    // The second one got another name since the last poll.
    let look = || vec![wanted(one, &one.seen.name), wanted(two, "old name")];
    let fast = Fast::new(lab.db.store.clone(), lab.settings.clone(), Snmp::default());
    fast.look(look());
    let numbers = |port: i64| fast.numbers(lab.host, port);
    let pass = |seconds: u64| {
        lab.sim.device.pass(Duration::from_secs(seconds));
        fast.pass(Duration::from_secs(seconds));
    };
    assert!(fast.read(lab.host).await?);
    assert_eq!(numbers(one.id), None);
    for _ in 0..4 {
        pass(10);
        assert!(fast.read(lab.host).await?);
    }
    let Some(got) = numbers(one.id) else {
        anyhow::bail!("nothing was read");
    };
    let near = |v: Option<f64>, want: f64| v.is_some_and(|v| (v - want).abs() < want / 20.0);
    assert!(
        near(got.coming, 100_000.0) && near(got.going, 25_000.0),
        "{got:?}"
    );
    assert_eq!(got.errors, Some(0.0));
    assert_eq!(numbers(two.id), None);

    // More traffic shows after half a minute at most.
    let more = Cell::Counter64 {
        start: 1e12,
        rate: 50_000.0,
    };
    lab.sim.device.set("1.3.6.1.2.1.31.1.1.1.6.1", more)?;
    for _ in 0..6 {
        pass(10);
        fast.look(look());
        assert!(fast.read(lab.host).await?);
    }
    assert!(near(numbers(one.id).and_then(|n| n.coming), 400_000.0));

    // Nobody asks any more: it stops by itself.
    pass(61);
    assert!(!fast.read(lab.host).await?);
    assert_eq!(numbers(one.id), None);
    Ok(lab.db.drop_db().await?)
}

#[tokio::test]
async fn a_restart_leaves_a_gap_and_no_spike() -> Result<()> {
    let Some(lab) = Lab::new().await? else {
        return Ok(());
    };
    let credential = lab.credential("site", "site-ro").await?;
    let snmp = lab.collector();
    let spec = lab.spec(&[credential]);
    snmp.collect(&spec, LIMIT).await;
    let mut seen = Vec::new();
    for restart in [false, true, false] {
        if restart {
            lab.sim.device.restart();
        }
        pass(&lab, &snmp, 300).await;
        let got = snmp.collect(&spec, LIMIT).await;
        let traffic = got.results.iter().flat_map(|r| &r.values);
        let traffic: Vec<f64> = traffic
            .filter(|v| v.metric == "port.in")
            .filter_map(|v| v.value)
            .collect();
        assert!(traffic.iter().all(|v| *v < 1e9), "{traffic:?}");
        seen.push(!traffic.is_empty());
    }
    assert_eq!(seen, [true, false, true]);
    Ok(lab.db.drop_db().await?)
}

#[tokio::test]
async fn vlans_come_from_two_places() -> Result<()> {
    use sentinel_simdevice::Value as V;
    let Some(lab) = Lab::new().await? else {
        return Ok(());
    };
    let spec = lab.spec(&[lab.credential("site", "site-ro").await?]);
    let sim = &lab.sim.device;
    let set = |oid: &str, v: V| sim.set(oid, Cell::Fixed(v));
    let bytes = |b: &[u8]| V::OctetString(b.to_vec().into());
    // The standard tables: port 1 is in VLAN 1 and carries 20 to 22, with
    // port 2 in 20 without a tag.
    let bridge = "1.3.6.1.2.1.17.7.1.4";
    set(&format!("{bridge}.5.1.1.1"), V::Gauge32(1))?;
    set(&format!("{bridge}.5.1.1.2"), V::Gauge32(20))?;
    for (vlan, all, plain) in [(1, 0x80, 0x80), (20, 0xC0, 0x40), (21, 0x80, 0), (22, 0x80, 0)] {
        set(&format!("{bridge}.2.1.4.0.{vlan}"), bytes(&[all, 0]))?;
        set(&format!("{bridge}.2.1.5.0.{vlan}"), bytes(&[plain, 0]))?;
    }
    set("1.3.6.1.2.1.10.7.2.1.19.1", V::Integer(3))?;
    set("1.3.6.1.2.1.10.7.2.1.19.2", V::Integer(2))?;
    lab.collector().collect(&spec, LIMIT).await;
    let mut conn = lab.db.store.pool().acquire().await?;
    let all = interfaces::list(&mut conn, lab.host).await?;
    let of = |all: &[interfaces::Interface], n: usize| {
        let s = all[n].seen.clone();
        (s.vlan, s.tagged_vlans, s.duplex)
    };
    let full = Some("full".to_owned());
    assert_eq!(of(&all, 0), (Some(1), "20-22".to_owned(), full.clone()));
    assert_eq!(of(&all, 1), (Some(20), String::new(), Some("half".to_owned())));

    // Cisco has its own: port 1 is a trunk, port 2 in VLAN 30.
    sim.change(|t| t.retain(|oid, _| !oid.to_string().starts_with(bridge)));
    set(
        "1.3.6.1.2.1.1.2.0",
        V::ObjectIdentifier("1.3.6.1.4.1.9.1.1208".parse()?),
    )?;
    let trunk = "1.3.6.1.4.1.9.9.46.1.6.1.1";
    set("1.3.6.1.4.1.9.9.68.1.2.2.1.2.2", V::Integer(30))?;
    // VLANs 1 and 9 to 12, and 1025.
    set(&format!("{trunk}.4.1"), bytes(&[0x40, 0x78]))?;
    set(&format!("{trunk}.5.1"), V::Integer(1))?;
    set(&format!("{trunk}.14.1"), V::Integer(1))?;
    set(&format!("{trunk}.14.2"), V::Integer(2))?;
    set(&format!("{trunk}.17.1"), bytes(&[0x40]))?;
    lab.collector().collect(&spec, LIMIT).await;
    let all = interfaces::list(&mut conn, lab.host).await?;
    assert_eq!(of(&all, 0), (Some(1), "9-12,1025".to_owned(), full));
    assert_eq!(of(&all, 1).0, Some(30));
    drop(conn);
    Ok(lab.db.drop_db().await?)
}

/// Gives ports other numbers, as a device does: `to` says the new number of
/// each, or that it is gone.
fn renumber(device: &Device, to: impl Fn(u32) -> Option<u32>) {
    const TABLES: [&str; 3] = [
        "1.3.6.1.2.1.2.2.1.",
        "1.3.6.1.2.1.31.1.1.1.",
        "1.3.6.1.2.1.10.7.2.1.",
    ];
    device.change(|tree| {
        let old = std::mem::take(tree);
        for (oid, cell) in old {
            let text = oid.to_string();
            let port = TABLES.iter().any(|t| text.starts_with(t));
            let Some((column, n)) = text.rsplit_once('.').filter(|_| port) else {
                tree.insert(oid, cell);
                continue;
            };
            let Some(n) = n.parse().ok().and_then(&to) else {
                continue;
            };
            // The number of a port is also a value.
            let cell = if column == "1.3.6.1.2.1.2.2.1.1" {
                Cell::Fixed(sentinel_simdevice::Value::Integer(i32::try_from(n).unwrap_or(0)))
            } else {
                cell
            };
            if let Ok(oid) = format!("{column}.{n}").parse() {
                tree.insert(oid, cell);
            }
        }
    });
}

/// A stack of switches with ports `Gi1/0/1` to `Gi1/0/24` and two more,
/// with a different load on each: port `n` takes in `n` kB a second.
fn stack(sim: &Device) -> Result<()> {
    let rec =
        sentinel_simdevice::snmprec::parse(include_str!("../../sentinel-simdevice/devices/cisco.snmprec"))?;
    sim.change(|t| *t = rec.tree);
    load(sim, 1..=26, 0.0)
}

fn load(sim: &Device, ports: std::ops::RangeInclusive<u32>, start: f64) -> Result<()> {
    for n in ports {
        let rate = f64::from(n) * 1000.0;
        sim.set(
            &format!("1.3.6.1.2.1.31.1.1.1.6.{n}"),
            Cell::Counter64 { start, rate },
        )?;
    }
    Ok(())
}

/// What each port takes in, in kB a second, by its id.
fn loads(got: &Collected) -> BTreeMap<String, f64> {
    let values = got.results.iter().flat_map(|r| &r.values);
    values
        .filter(|v| v.metric == "port.in")
        .filter_map(|v| Some((v.instance.clone(), (v.value? / 8000.0).round())))
        .collect()
}

#[tokio::test]
async fn ports_keep_their_history_through_changes() -> Result<()> {
    let Some(lab) = Lab::new().await? else {
        return Ok(());
    };
    let sim = &lab.sim.device;
    stack(sim)?;
    let spec = lab.spec(&[lab.credential("site", "site-ro").await?]);
    let snmp = lab.collector();
    snmp.collect(&spec, LIMIT).await;
    pass(&lab, &snmp, 300).await;
    let before = loads(&snmp.collect(&spec, LIMIT).await);
    let mut conn = lab.db.store.pool().acquire().await?;
    let mut ids = BTreeMap::new();
    for i in interfaces::list(&mut conn, lab.host).await? {
        assert_eq!(
            before.get(&i.id.to_string()),
            Some(&(i.seen.if_index as f64)),
            "{i:?}"
        );
        ids.insert(i.seen.name, i.id);
    }
    assert_eq!(ids.len(), 26);

    // 1. A restart gives every port another number, and two trade places.
    renumber(sim, |n| {
        Some(match n {
            1 => 502,
            2 => 501,
            n => n + 500,
        })
    });
    sim.restart();
    snmp.collect(&spec, LIMIT).await;
    pass(&lab, &snmp, 300).await;
    let after = loads(&snmp.collect(&spec, LIMIT).await);
    assert_eq!(after, before, "each port still has its own traffic");

    // 2. A second switch joins the stack and comes first, without a restart.
    // A port that is read by itself notices at the next poll.
    let watched = watching(
        &lab,
        &spec.device.as_ref().map_or(vec![], |d| d.credentials.clone()),
        ids["Gi1/0/5"],
    );
    let rec =
        sentinel_simdevice::snmprec::parse(include_str!("../../sentinel-simdevice/devices/cisco.snmprec"))?;
    let own = Device::new(rec);
    renumber(&own, |n| Some(n + 500));
    renumber(sim, |n| Some(n + 100));
    let mut joined = Vec::new();
    own.change(|t| joined.extend(t.iter().map(|(o, c)| (o.clone(), c.clone()))));
    sim.change(|t| {
        for (oid, cell) in joined {
            let text = oid.to_string();
            if !text.starts_with("1.3.6.1.2.1.2.2.") && !text.starts_with("1.3.6.1.2.1.31.") {
                continue;
            }
            let name = |v: &[u8]| String::from_utf8_lossy(v).replace("1/0/", "2/0/").into_bytes();
            let cell = match cell {
                Cell::Fixed(sentinel_simdevice::Value::OctetString(b)) if b.len() == 6 => {
                    let mut mac = b.to_vec();
                    mac[3] ^= 0xFF;
                    Cell::Fixed(sentinel_simdevice::Value::OctetString(mac.into()))
                }
                Cell::Fixed(sentinel_simdevice::Value::OctetString(b)) => {
                    Cell::Fixed(sentinel_simdevice::Value::OctetString(name(&b).into()))
                }
                other => other,
            };
            t.insert(oid, cell);
        }
    });
    pass(&lab, &snmp, 60).await;
    let got = snmp.collect(&watched, LIMIT).await;
    let now = interfaces::list(&mut conn, lab.host).await?;
    assert_eq!(now.len(), 52);
    for (name, id) in &ids {
        let i = now.iter().find(|i| i.id == *id);
        assert_eq!(i.map(|i| (&i.seen.name, i.gone)), Some((name, false)));
    }
    let loaded = loads(&got);
    for (id, load) in &before {
        assert_eq!(loaded.get(id), Some(load), "no gap and no spike");
    }

    // 3. The first switch is replaced: the same names, other MAC addresses,
    // counters that begin again. The ports are the same places as before.
    for n in 601..=626 {
        let mac = vec![2, 0, 0, 9, 0, u8::try_from(n - 600)?];
        sim.set(
            &format!("1.3.6.1.2.1.2.2.1.6.{n}"),
            Cell::Fixed(sentinel_simdevice::Value::OctetString(mac.into())),
        )?;
        let cell = Cell::Counter64 {
            start: -1e9,
            rate: 1000.0,
        };
        sim.set(&format!("1.3.6.1.2.1.31.1.1.1.6.{n}"), cell)?;
    }
    pass(&lab, &snmp, 300).await;
    let first = loads(&snmp.collect(&spec, LIMIT).await);
    assert!(
        ids.values().all(|id| !first.contains_key(&id.to_string())),
        "a gap"
    );
    assert_eq!(interfaces::list(&mut conn, lab.host).await?.len(), 52);

    // 4. The second switch leaves: its ports are gone, and are the same ones
    // when it is back.
    let mut gone = Vec::new();
    sim.change(|t| {
        gone.extend(t.iter().map(|(o, c)| (o.clone(), c.clone())));
    });
    renumber(sim, |n| (n > 600).then_some(n));
    pass(&lab, &snmp, 300).await;
    snmp.collect(&spec, LIMIT).await;
    let now = interfaces::list(&mut conn, lab.host).await?;
    assert_eq!((now.len(), now.iter().filter(|i| i.gone).count()), (52, 26));
    sim.change(|t| t.extend(gone));
    pass(&lab, &snmp, 300).await;
    snmp.collect(&spec, LIMIT).await;
    let now = interfaces::list(&mut conn, lab.host).await?;
    assert_eq!((now.len(), now.iter().filter(|i| i.gone).count()), (52, 0));
    drop(conn);
    Ok(lab.db.drop_db().await?)
}

#[tokio::test]
async fn a_ups_says_when_the_power_is_out() -> Result<()> {
    use sentinel_simdevice::Value as V;
    let Some(lab) = Lab::with(UPS).await? else {
        return Ok(());
    };
    let set = |oid: &str, n: i32| lab.sim.device.set(oid, Cell::Fixed(V::Integer(n)));
    let mut spec = lab.spec(&[lab.credential("site", "site-ro").await?]);
    if let Some(d) = spec.device.as_mut().and_then(Arc::get_mut) {
        let want = |(name, metric): (&str, &str)| DeviceCheck {
            name: name.to_owned(),
            params: json!({"part": "health", "metric": metric, "instance": ""}),
            levels: Default::default(),
        };
        let all = [
            ("Power", "power_source"),
            ("Battery", "battery_status"),
            ("Battery charge", "battery_charge"),
            ("Battery minutes left", "battery_minutes"),
            ("Load", "ups_load"),
            ("Battery pack", "battery_pack"),
            ("Self-test", "self_test"),
            ("UPS temperature", "case_temperature"),
        ];
        d.checks.extend(all.map(want));
    }
    let snmp = lab.collector();
    let state = |got: &Collected, service: &str| {
        let r = got.results.iter().find(|r| r.service == service);
        r.map(|r| (r.verdict, r.output.clone()))
    };
    let is = |state: ServiceState, text: &str| Some((Verdict::Service(state), text.to_owned()));
    let got = snmp.collect(&spec, LIMIT).await;
    for (name, text) in [
        ("Power", "On utility power."),
        ("Battery", "Normal."),
        ("Battery charge", "96 %."),
        ("Battery minutes left", "41 min."),
        ("Load", "34 %."),
        ("Battery pack", "Good."),
        ("Self-test", "Passed."),
        ("UPS temperature", "37.5 C."),
    ] {
        assert_eq!(state(&got, name), is(ServiceState::Ok, text), "{name}");
    }
    let mut conn = lab.db.store.pool().acquire().await?;
    let device = sentinel_store::snmp_devices::get(&mut conn, lab.host).await?;
    let profile = device.and_then(|d| d.profile);
    assert_eq!(profile.as_deref(), Some("tripp-lite-ups"));
    let parts = host_inventory::list(&mut conn, lab.host).await?;
    let facts = &parts
        .iter()
        .find(|i| i.item == ITSELF)
        .expect("it is known")
        .facts;
    assert_eq!(facts.get("model").map(String::as_str), Some("SMART1500RM2UN"));
    assert_eq!(facts.get("version").map(String::as_str), Some("20.2.1"));
    let serial = facts.get("serial").map(String::as_str);
    assert_eq!(serial, Some("0000AA0AA000000001"));
    assert!(said(&lab).await?.iter().any(|s| s == "output_power : 460"));
    // The power goes out.
    set("1.3.6.1.2.1.33.1.4.1.0", 5)?;
    set("1.3.6.1.2.1.33.1.2.4.0", 40)?;
    set("1.3.6.1.2.1.33.1.2.3.0", 12)?;
    let got = snmp.collect(&spec, LIMIT).await;
    assert_eq!(
        state(&got, "Power"),
        is(ServiceState::Critical, "On battery, 40 % charged, 12 min left.")
    );
    assert_eq!(
        state(&got, "Battery charge").map(|s| s.0),
        Some(Verdict::Service(ServiceState::Warning))
    );
    drop(conn);
    Ok(lab.db.drop_db().await?)
}

#[tokio::test]
async fn health_is_read_as_the_profile_says() -> Result<()> {
    use sentinel_simdevice::Value as V;
    let Some(lab) = Lab::new().await? else {
        return Ok(());
    };
    let sim = &lab.sim.device;
    let set = |oid: &str, v: V| sim.set(oid, Cell::Fixed(v));
    let named = |oid: &str| {
        V::ObjectIdentifier(
            oid.parse()
                .unwrap_or_else(|_| sentinel_snmp::Oid::from_slice(&[0, 0])),
        )
    };
    // Nobody knows this one.
    set("1.3.6.1.2.1.1.2.0", named("1.3.6.1.4.1.32473.1"))?;
    // Two cores, a disk nearly full, and RAM.
    set("1.3.6.1.2.1.25.3.3.1.2.196608", V::Integer(10))?;
    set("1.3.6.1.2.1.25.3.3.1.2.196609", V::Integer(30))?;
    for (n, name, kind, size, used) in [(1, "Memory", 2, 1000, 250), (31, "/config", 4, 200, 192)] {
        let storage = "1.3.6.1.2.1.25.2.3.1";
        set(
            &format!("{storage}.2.{n}"),
            named(&format!("1.3.6.1.2.1.25.2.1.{kind}")),
        )?;
        set(&format!("{storage}.3.{n}"), V::from(name))?;
        set(&format!("{storage}.5.{n}"), V::Integer(size))?;
        set(&format!("{storage}.6.{n}"), V::Integer(used))?;
    }
    // A temperature in tenths, a broken fan, a voltage, a sensor of a module
    // that is not there, and one of a kind nobody knows.
    for (n, name, kind, digits, value, status) in [
        (101, "Temp 1", 8, 1, 415, 1),
        (102, "Rear fan", 10, 0, 0, 3),
        (103, "PSU A", 4, 2, 1203, 1),
        (104, "Temp 2", 8, 0, 0, 2),
        (105, "Door", 12, 0, 1, 1),
    ] {
        let sensor = "1.3.6.1.2.1.99.1.1.1";
        for (column, v) in [(1, kind), (2, 9), (3, digits), (4, value), (5, status)] {
            set(&format!("{sensor}.{column}.{n}"), V::Integer(v))?;
        }
        set(&format!("1.3.6.1.2.1.47.1.1.1.1.7.{n}"), V::from(name))?;
    }
    // Parts that say how they are; the last is an empty slot.
    for (n, name, class, state) in [
        (201, "Power supply 1", 6, 3),
        (202, "Power supply 2", 6, 2),
        (203, "Slot 3", 9, 1),
    ] {
        set(&format!("1.3.6.1.2.1.47.1.1.1.1.5.{n}"), V::Integer(class))?;
        set(&format!("1.3.6.1.2.1.47.1.1.1.1.7.{n}"), V::from(name))?;
        set(&format!("1.3.6.1.2.1.131.1.1.1.3.{n}"), V::Integer(state))?;
    }
    let mut spec = lab.spec(&[lab.credential("site", "site-ro").await?]);
    let want = |name: &str, metric: &str, instance: &str| DeviceCheck {
        name: name.to_owned(),
        params: json!({"part": "health", "metric": metric, "instance": instance}),
        levels: Default::default(),
    };
    if let Some(d) = spec.device.as_mut().and_then(Arc::get_mut) {
        d.checks.extend([
            want("CPU", "cpu_pct", ""),
            want("Storage /config", "storage_pct", "/config"),
            want("Fan", "fan_speed", "Rear fan"),
            want("Supply 1", "part_state", "Power supply 1"),
            want("Supply 2", "part_state", "Power supply 2"),
            want("Volts", "voltage", "PSU A"),
            want("Gone", "temperature", "Temp 9"),
        ]);
    }
    let snmp = lab.collector();
    let got = snmp.collect(&spec, LIMIT).await;
    let states: BTreeMap<&str, (String, &str)> = got
        .results
        .iter()
        .map(|r| {
            (
                r.service.as_str(),
                (format!("{:?}", r.verdict), r.output.as_str()),
            )
        })
        .collect();
    for (name, state, output) in [
        ("CPU", "Service(Ok)", "20 %."),
        (
            "Storage /config",
            "Service(Critical)",
            "/config: 96 %, CRIT at 95 %.",
        ),
        ("Fan", "Service(Critical)", "Rear fan: broken."),
        ("Supply 1", "Service(Ok)", "Power supply 1: works."),
        ("Supply 2", "Service(Critical)", "Power supply 2: does not work."),
        ("Volts", "Service(Ok)", "PSU A: 12.03 V."),
    ] {
        assert_eq!(states.get(name), Some(&(state.to_owned(), output)), "{name}");
    }
    assert_eq!(states.get("Gone"), None, "one poll does not say that it is gone");
    let graphs: Vec<(&str, &str)> = got
        .results
        .iter()
        .filter(|r| r.service == device_values::DEVICE)
        .flat_map(|r| &r.values)
        .map(|v| (v.metric.as_str(), v.instance.as_str()))
        .collect();
    assert_eq!(
        graphs,
        [
            ("memory_pct", "Memory"),
            ("cpu_pct", ""),
            ("storage_pct", "/config"),
            ("temperature", "Temp 1"),
            ("voltage", "PSU A"),
        ],
        "a voltage only because a check looks at it"
    );
    let mut conn = lab.db.store.pool().acquire().await?;
    let all = device_values::list(&mut conn, lab.host).await?;
    let word = all
        .iter()
        .find(|v| v.metric == "part_state" && v.instance == "Power supply 2");
    assert_eq!(word.and_then(|v| v.text.as_deref()), Some("does not work"));
    drop(conn);

    // Another row: its name is read at once.
    set("1.3.6.1.2.1.99.1.1.1.1.106", V::Integer(8))?;
    set("1.3.6.1.2.1.99.1.1.1.4.106", V::Integer(50))?;
    set("1.3.6.1.2.1.47.1.1.1.1.7.106", V::from("Temp 9"))?;
    let got = snmp.collect(&spec, LIMIT).await;
    assert_eq!(of(&got, "Gone"), "Temp 9: 50 C.");

    // Levels of its own come before those of the profile, and wait.
    let limits = |warning, for_minutes| Limits {
        high: Some(Pair {
            warning: Some(warning),
            ..Pair::default()
        }),
        for_minutes,
        ..Limits::default()
    };
    if let Some(d) = spec.device.as_mut().and_then(Arc::get_mut) {
        for c in &mut d.checks {
            match c.name.as_str() {
                "CPU" => c.levels = BTreeMap::from([("cpu_pct".to_owned(), limits(15.0, 10))]),
                "Storage /config" => {
                    c.levels = BTreeMap::from([("storage_pct".to_owned(), Limits::default())]);
                }
                _ => {}
            }
        }
    }
    let got = snmp.collect(&spec, LIMIT).await;
    assert_eq!(of(&got, "Storage /config"), "/config: 96 %.", "never a problem");
    assert_eq!(of(&got, "CPU"), "20 %, WARN at 15 % (for 0 of 10 min so far).");
    // Another Sentinel does not wait again for what was a problem already.
    let services = Services::new(lab.db.store.clone(), lab.settings.key_ring());
    let input: ServiceInput = serde_json::from_value(json!({
        "name": "CPU", "kind": "snmp", "params": {"part": "health", "metric": "cpu_pct", "instance": ""}
    }))?;
    let (actor, origin) = (Actor::system("test"), Origin::default());
    services
        .create(&Scope::All, lab.host, &input, &actor, &origin)
        .await?;
    let mut warned = got
        .results
        .iter()
        .find(|r| r.service == "CPU")
        .cloned()
        .expect("judged");
    warned.verdict = Verdict::Service(ServiceState::Warning);
    let judged = Judge::default().result(&lab.db.store, &warned).await?;
    assert!(judged.is_ok(), "{judged:?}");
    let got = lab.collector().collect(&spec, LIMIT).await;
    assert_eq!(of(&got, "CPU"), "20 %, WARN at 15 %.");

    // What was before: a disk that filled up by 2 % a day, and a processor
    // that is at 50 % at this hour of the week.
    let mut conn = lab.db.store.pool().acquire().await?;
    let now = jiff::Timestamp::now().as_second();
    for (metric, instance, hours, value) in [
        (
            "storage_pct",
            "/config",
            (1..=7 * 24),
            (|h: i64| 96.0 - h as f64 / 12.0) as fn(i64) -> f64,
        ),
        ("cpu_pct", "", (1..=15 * 24), |_| 50.0),
    ] {
        let key = metrics::SeriesKey {
            host_id: lab.host,
            service: "@device",
            metric,
            instance,
            kind: metrics::Kind::Gauge,
            unit: "%",
        };
        let series_id = metrics::series(&mut conn, &key).await?;
        let points: Vec<metrics::Point> = hours
            .map(|h| metrics::Point {
                series_id,
                at: now - h * 3600,
                value: Some(value(h)),
                text: None,
            })
            .collect();
        metrics::insert(&mut conn, &points).await?;
    }
    drop(conn);
    let half: Limits = serde_json::from_value(json!({"change": {"drop_percent": 50, "since": "usual"}}))?;
    if let Some(d) = spec.device.as_mut().and_then(Arc::get_mut) {
        for c in &mut d.checks {
            c.levels = match c.name.as_str() {
                "CPU" => BTreeMap::from([("cpu_pct".to_owned(), half)]),
                _ => BTreeMap::new(),
            };
        }
    }
    let got = lab.collector().collect(&spec, LIMIT).await;
    assert_eq!(
        of(&got, "Storage /config"),
        "/config: 96 %, CRIT at 95 %, full in about 2 days at the pace of the last days."
    );
    assert_eq!(of(&got, "CPU"), "20 %, usually 50.");
    Ok(lab.db.drop_db().await?)
}

#[tokio::test]
async fn checks_of_a_device_bring_the_one_they_need() -> Result<()> {
    let Some(lab) = Lab::new().await? else {
        return Ok(());
    };
    let mut conn = lab.db.store.pool().acquire().await?;
    for s in services::for_host(&mut conn, lab.host).await? {
        services::delete(&mut conn, s.id).await?;
    }
    let services = Services::new(lab.db.store.clone(), lab.settings.key_ring());
    let (actor, origin) = (Actor::system("test"), Origin::default());
    let input: ServiceInput = serde_json::from_value(json!({
        "name": "CPU", "kind": "snmp", "params": {"part": "health", "metric": "cpu_pct", "instance": ""}
    }))?;
    let cpu = services
        .create(&Scope::All, lab.host, &input, &actor, &origin)
        .await?;
    let all = services::for_host(&mut conn, lab.host).await?;
    let answers = all.iter().find(|s| s.name == ANSWERS_NAME).map(|s| s.id);
    let answers = answers.expect("it came with the first one");
    assert_eq!(all.len(), 2);
    let kept = services.delete(&Scope::All, answers, &actor, &origin).await;
    assert!(matches!(kept, Err(ServiceError::Needed)));
    services.delete(&Scope::All, cpu.id, &actor, &origin).await?;
    services.delete(&Scope::All, answers, &actor, &origin).await?;
    drop(conn);
    Ok(lab.db.drop_db().await?)
}

#[tokio::test]
async fn a_restart_is_noticed_after_sentinel_was_off() -> Result<()> {
    let Some(lab) = Lab::new().await? else {
        return Ok(());
    };
    let mut spec = lab.spec(&[lab.credential("site", "site-ro").await?]);
    if let Some(d) = spec.device.as_mut().and_then(Arc::get_mut) {
        d.checks.push(DeviceCheck {
            name: "Restarted".to_owned(),
            params: json!({"part": "restart"}),
            levels: Default::default(),
        });
    }
    let got = lab.collector().collect(&spec, LIMIT).await;
    assert_eq!(of(&got, "Restarted"), "Up for 14 days.");
    // Another Sentinel each time: only the database remembers.
    let got = lab.collector().collect(&spec, LIMIT).await;
    assert_eq!(of(&got, "Restarted"), "Up for 14 days.");
    lab.sim.device.restart();
    lab.sim.device.pass(Duration::from_secs(1));
    lab.collector().collect(&spec, LIMIT).await;
    let got = lab.collector().collect(&spec, LIMIT).await;
    assert_eq!(
        of(&got, "Restarted"),
        "It started again, after 14 days.",
        "it is told until some minutes later"
    );
    // With an agent on it, it is a server: only good to know.
    let verdict = |got: &Collected| {
        let found = got.results.iter().find(|r| r.service == "Restarted");
        found.map(|r| r.verdict)
    };
    assert_eq!(verdict(&got), Some(Verdict::Service(ServiceState::Warning)));
    sqlx::query(
        "INSERT INTO agents (public_key, state, host_id, version, hostname, os, os_name, kernel, arch)
         VALUES (decode(repeat('01', 32), 'hex'), 'trusted', $1, '0.1.0', 'sw', 'linux', '', '', '')",
    )
    .bind(lab.host)
    .execute(lab.db.store.pool())
    .await?;
    let got = lab.collector().collect(&spec, LIMIT).await;
    assert_eq!(verdict(&got), Some(Verdict::Notice));
    let mut conn = lab.db.store.pool().acquire().await?;
    let up = sentinel_store::snmp_devices::uptime(&mut conn, lab.host).await?;
    let known = sentinel_store::snmp_devices::get(&mut conn, lab.host).await?;
    let booted = known.and_then(|k| k.booted_at);
    assert!(up.is_some_and(|u| u.restarted_at == booted));
    drop(conn);
    Ok(lab.db.drop_db().await?)
}

/// A second switch as a host, known by its LLDP chassis id and with ports.
async fn core(lab: &Lab) -> Result<(i64, i64)> {
    let mut conn = lab.db.store.pool().acquire().await?;
    let fields = HostFields {
        kind: "network",
        name: "core-sw-01.example.org",
        dns_name: None,
        address: Some("10.20.0.1/32".parse()?),
        addresses: &[],
        check_mode: "none",
        check_port: None,
        check_target: "address",
        notes: "",
        links: &json!([]),
    };
    let id = hosts::insert(&mut conn, 1, &fields).await?;
    neighbors::itself(&mut conn, id, Some("sim-core"), Some("24:5a:4c:0a:0b:0c")).await?;
    let ids = ports::sync(&mut conn, id, vec![port(7, "0/1"), port(8, "0/2")], true, 1000).await?;
    Ok((id, ids[&7]))
}

#[tokio::test]
async fn neighbors_are_found_and_kept() -> Result<()> {
    use sentinel_simdevice::Value as V;
    let Some(lab) = Lab::new().await? else {
        return Ok(());
    };
    let (core, its_port) = core(&lab).await?;
    let credential = lab.credential("site", "site-ro").await?;
    let snmp = lab.collector();
    let spec = lab.spec(&[credential]);
    let sim = &lab.sim.device;
    let set = |oid: String, v: V| sim.set(&oid, Cell::Fixed(v));
    let text = |s: &str| V::OctetString(s.as_bytes().to_vec().into());
    // The same switch over CDP on port 48, and a phone on port 3.
    let cdp = "1.3.6.1.4.1.9.9.23.1.2.1.1";
    for (n, name, platform, does, last) in [
        (48, "sim-core(ABC123)", "example EX-9500", 0x28, 1),
        (3, "SEP001122334455", "Example IP Phone", 0x90, 77),
    ] {
        set(format!("{cdp}.3.{n}.1"), V::Integer(1))?;
        set(
            format!("{cdp}.4.{n}.1"),
            V::OctetString(vec![10, 20, 0, last].into()),
        )?;
        set(format!("{cdp}.6.{n}.1"), text(name))?;
        set(format!("{cdp}.7.{n}.1"), text("0/1"))?;
        set(format!("{cdp}.8.{n}.1"), text(platform))?;
        set(
            format!("{cdp}.9.{n}.1"),
            V::OctetString(vec![0, 0, 0, does].into()),
        )?;
    }
    for n in [3, 48] {
        set(format!("1.3.6.1.2.1.2.2.1.8.{n}"), V::Integer(1))?;
    }
    snmp.collect(&spec, LIMIT).await;
    let mut conn = lab.db.store.pool().acquire().await?;
    let known = interfaces::list(&mut conn, lab.host).await?;
    let on = |n: i64| known.iter().find(|p| p.seen.if_index == n).map_or(0, |p| p.id);
    let all = neighbors::list(&mut conn, lab.host).await?;
    let told = |n: &Neighbor| {
        (
            n.interface_id,
            n.protocol.clone(),
            n.kind.clone(),
            n.peer_id,
            n.peer_port_id,
        )
    };
    // Someone adds the phone: it is known at once, not after the next look.
    let phone = all.iter().find(|n| n.kind == "phone").expect("a phone");
    let added = hosts::insert(
        &mut conn,
        1,
        &HostFields {
            kind: "device",
            name: &phone.name.to_uppercase(),
            dns_name: None,
            address: None,
            addresses: &[],
            check_mode: "none",
            check_port: None,
            check_target: "address",
            notes: "",
            links: &json!([]),
        },
    )
    .await?;
    sentinel_server::devices::neighbors::recognize(&mut conn, added).await?;
    let again = neighbors::list(&mut conn, lab.host).await?;
    let phone = again.iter().find(|n| n.kind == "phone");
    assert_eq!(phone.and_then(|n| n.peer_id), Some(added));
    hosts::delete(&mut conn, added).await?;

    let us = |s: &str| s.to_owned();
    assert_eq!(
        all.iter().map(told).collect::<Vec<_>>(),
        [
            (Some(on(3)), us("cdp"), us("phone"), None, None),
            (Some(on(48)), us("lldp"), us("switch"), Some(core), Some(its_port)),
            (Some(on(48)), us("cdp"), us("switch"), Some(core), Some(its_port)),
        ]
    );
    let role = |all: &[interfaces::Interface], n: i64| {
        let p = all.iter().find(|p| p.seen.if_index == n);
        p.map(|p| (p.role.clone(), p.role_reason.clone()))
            .unwrap_or_default()
    };
    assert_eq!(
        role(&known, 48),
        (us("uplink"), us("Connected to sim-core, port 0/1 (LLDP)"))
    );
    assert_eq!(role(&known, 3).0, "phone");

    // An uplink is read at every poll without a check of it.
    pass(&lab, &snmp, 60).await;
    let got = snmp.collect(&spec, LIMIT).await;
    assert!(measured(&got, on(48), "port.in").is_some());
    assert!(measured(&got, on(3), "port.in").is_none());

    // The phone is unplugged and its port in use by something else: gone.
    // The uplink goes down: it still leads to the core.
    sim.change(|t| {
        t.retain(|oid, _| !oid.to_string().starts_with(cdp) && !oid.to_string().starts_with("1.0.8802"))
    });
    set("1.3.6.1.2.1.2.2.1.8.48".to_owned(), V::Integer(2))?;
    // Another second, as that is what times are kept in.
    tokio::time::sleep(Duration::from_millis(1100)).await;
    pass(&lab, &snmp, 300).await;
    snmp.collect(&spec, LIMIT).await;
    let all = neighbors::list(&mut conn, lab.host).await?;
    assert_eq!(
        all.iter().map(|n| n.gone).collect::<Vec<_>>(),
        [true, false, false]
    );
    let known = interfaces::list(&mut conn, lab.host).await?;
    assert_eq!(role(&known, 48).0, "uplink");
    assert_eq!(role(&known, 3).0, "access");
    assert!(
        known
            .iter()
            .any(|p| p.seen.if_index == 48 && p.down_since.is_some())
    );

    // The core goes: what was heard stays, without a host.
    hosts::delete(&mut conn, core).await?;
    let all = neighbors::list(&mut conn, lab.host).await?;
    assert!(
        all.iter()
            .all(|n| n.peer_id.is_none() && n.peer_port_id.is_none())
    );
    drop(conn);
    Ok(lab.db.drop_db().await?)
}

/// UniFi switches do not pass on what a neighbor does, and UniFi gateways
/// only say "Debian".
#[tokio::test]
async fn a_link_to_a_host_we_know_as_a_gateway_gets_alerts() -> Result<()> {
    use sentinel_simdevice::Value as V;
    let Some(lab) = Lab::new().await? else {
        return Ok(());
    };
    let (gateway, _) = core(&lab).await?;
    let mut conn = lab.db.store.pool().acquire().await?;
    sqlx::query("UPDATE hosts SET kind = 'device' WHERE id = $1")
        .bind(gateway)
        .execute(&mut *conn)
        .await?;
    let credential = lab.credential("site", "site-ro").await?;
    let lldp = "1.0.8802.1.1.2.1.4.1.1";
    let text = |s: &str| V::OctetString(s.as_bytes().to_vec().into());
    let set = |oid: &str, v: V| lab.sim.device.set(oid, Cell::Fixed(v));
    set(
        &format!("{lldp}.10.0.48.1"),
        text("Debian GNU/Linux 13 (trixie) Linux 4.19.152-ui-alpine aarch64"),
    )?;
    set(&format!("{lldp}.12.0.48.1"), V::OctetString(vec![0].into()))?;
    set("1.3.6.1.2.1.2.2.1.8.48", V::Integer(1))?;
    let mut spec = lab.spec(&[credential]);
    if let Some(d) = spec.device.as_mut().and_then(Arc::get_mut) {
        d.watch = vec!["uplink".to_owned(), "network_link".to_owned()];
    }
    let port = async |conn: &mut sqlx::PgConnection| -> Result<(String, bool)> {
        let all = interfaces::list(conn, lab.host).await?;
        let p = all.iter().find(|p| p.seen.if_index == 48).expect("port 48");
        let watched = interfaces::with_check(conn, lab.host).await?;
        Ok((p.role.clone(), watched.iter().any(|w| w.id == p.id)))
    };
    let snmp = lab.collector();
    snmp.collect(&spec, LIMIT).await;
    assert_eq!(port(&mut conn).await?, ("access".to_owned(), false));

    sqlx::query(
        "INSERT INTO host_tags (host_id, group_id, choice_id, source)
         SELECT $1, group_id, c.id, 'auto' FROM tag_choices c JOIN tag_groups g ON g.id = group_id
         WHERE g.built_in = 'role' AND c.built_in = 'firewall'",
    )
    .bind(gateway)
    .execute(&mut *conn)
    .await?;
    // As after an update: the port was known before.
    lab.collector().collect(&spec, LIMIT).await;
    assert_eq!(port(&mut conn).await?, ("uplink".to_owned(), true));
    drop(conn);
    Ok(lab.db.drop_db().await?)
}

/// The switch on the other end says nothing, but it is in the MAC table.
#[tokio::test]
async fn a_switch_in_the_mac_table_makes_a_port_a_link() -> Result<()> {
    let Some(lab) = Lab::new().await? else {
        return Ok(());
    };
    let (other, _) = core(&lab).await?;
    let mut conn = lab.db.store.pool().acquire().await?;
    let credential = lab.credential("site", "site-ro").await?;
    let spec = lab.spec(&[credential]);
    lab.collector().collect(&spec, LIMIT).await;
    // The table is read beside the poll.
    let mut port = None;
    for _ in 0..100 {
        let behind = sentinel_store::stations::behind(&mut conn, lab.host).await?;
        port = behind.iter().find(|b| b.stations < 8).map(|b| b.port_id);
        if port.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let port = port.expect("a port with a few stations");
    let all = interfaces::list(&mut conn, lab.host).await?;
    let p = all.iter().find(|p| p.id == port).expect("the port");
    assert_eq!(p.role, "unused");
    let status = format!("1.3.6.1.2.1.2.2.1.8.{}", p.seen.if_index);
    lab.sim
        .device
        .set(&status, Cell::Fixed(sentinel_simdevice::Value::Integer(1)))?;
    // One of them is a switch of ours.
    sqlx::query(
        "UPDATE interfaces SET mac = (SELECT mac FROM mac_stays WHERE interface_id = $2 ORDER BY mac LIMIT 1)
         WHERE id = (SELECT min(id) FROM interfaces WHERE host_id = $1)",
    )
    .bind(other)
    .bind(port)
    .execute(&mut *conn)
    .await?;
    lab.collector().collect(&spec, LIMIT).await;
    let all = interfaces::list(&mut conn, lab.host).await?;
    let p = all.iter().find(|p| p.id == port).expect("the port");
    assert_eq!(
        (p.role.as_str(), p.role_reason.as_str()),
        ("network_link", "core-sw-01.example.org is behind it (MAC table)")
    );
    drop(conn);
    Ok(lab.db.drop_db().await?)
}

/// What was down before anybody watched it is no news.
#[tokio::test]
async fn a_port_that_is_down_gets_its_check_when_it_comes_up() -> Result<()> {
    use sentinel_simdevice::Value as V;
    let Some(lab) = Lab::new().await? else {
        return Ok(());
    };
    let credential = lab.credential("site", "site-ro").await?;
    let mut spec = lab.spec(&[credential]);
    if let Some(d) = spec.device.as_mut().and_then(Arc::get_mut) {
        d.watch = vec!["uplink".to_owned()];
    }
    let set = |v: i32| {
        let oid = "1.3.6.1.2.1.2.2.1.8.48";
        lab.sim.device.set(oid, Cell::Fixed(V::Integer(v)))
    };
    let checks = async || -> Result<i64> {
        let count =
            "SELECT count(*) FROM services s JOIN interfaces i ON s.params ->> 'instance' = i.id::TEXT
                     WHERE s.host_id = $1 AND s.params ->> 'part' = 'port' AND i.if_index = 48";
        let count = sqlx::query_scalar(count).bind(lab.host);
        Ok(count.fetch_one(lab.db.store.pool()).await?)
    };
    set(2)?;
    lab.collector().collect(&spec, LIMIT).await;
    // It is an uplink, as a bundle is by a port of it.
    let role = "UPDATE interfaces SET role = 'uplink' WHERE if_index = 48";
    sqlx::query(role).execute(lab.db.store.pool()).await?;
    lab.collector().collect(&spec, LIMIT).await;
    let role = "SELECT role FROM interfaces WHERE if_index = 48";
    let role: String = sqlx::query_scalar(role).fetch_one(lab.db.store.pool()).await?;
    assert_eq!((role.as_str(), checks().await?), ("uplink", 0));
    set(1)?;
    lab.collector().collect(&spec, LIMIT).await;
    assert_eq!(checks().await?, 1);
    Ok(lab.db.drop_db().await?)
}

#[tokio::test]
async fn uplinks_get_a_check_that_says_it_all() -> Result<()> {
    use sentinel_simdevice::Value as V;
    let Some(lab) = Lab::new().await? else {
        return Ok(());
    };
    let credential = lab.credential("site", "site-ro").await?;
    let snmp = lab.collector();
    let mut spec = lab.spec(&[credential]);
    if let Some(d) = spec.device.as_mut().and_then(Arc::get_mut) {
        d.watch = vec!["uplink".to_owned()];
    }
    let set = |column: u32, v: V| {
        let oid = format!("1.3.6.1.2.1.2.2.1.{column}.48");
        lab.sim.device.set(&oid, Cell::Fixed(v))
    };
    set(8, V::Integer(1))?;
    set(9, V::TimeTicks(1000))?;
    snmp.collect(&spec, LIMIT).await;
    let mut conn = lab.db.store.pool().acquire().await?;
    let known = interfaces::list(&mut conn, lab.host).await?;
    let find = |n: i64| {
        known
            .iter()
            .find(|p| p.seen.if_index == n)
            .expect("it has this port")
    };
    let (up, other) = (find(48), find(3));
    assert_eq!(up.role, "uplink");
    let name = format!("Interface {}", up.seen.name);
    let checks = async |conn: &mut sqlx::PgConnection| -> Result<Vec<(i64, String)>> {
        let all = services::for_host(conn, lab.host).await?;
        Ok(all.into_iter().map(|s| (s.id, s.name)).collect())
    };
    let made = checks(&mut conn).await?;
    let made = made
        .iter()
        .find(|(_, n)| *n == name)
        .expect("it came by itself")
        .0;

    // It is called as people call the port, and follows them.
    let called = async |conn: &mut sqlx::PgConnection| -> Result<String> {
        let s = services::get(conn, made, false).await?;
        Ok(s.map(|s| s.name).unwrap_or_default())
    };
    let alias = "1.3.6.1.2.1.31.1.1.1.18.48";
    let named = lab.collector();
    lab.sim
        .device
        .set(alias, Cell::Fixed(V::from("Kitchen camera")))?;
    let mut own = watching(&lab, &[credential], up.id);
    if let Some(d) = own.device.as_mut().and_then(Arc::get_mut) {
        d.checks[0].name.clone_from(&name);
    }
    let got = named.collect(&own, LIMIT).await;
    let camera = format!("{name} (Kitchen camera)");
    assert_eq!(called(&mut conn).await?, camera);
    assert!(!of(&got, &camera).is_empty(), "under its new name: {got:?}");
    let got = named.collect(&own, LIMIT).await;
    assert!(!of(&got, &camera).is_empty(), "the scheduler does not know yet");
    lab.sim.device.set(alias, Cell::Fixed(V::from("Hall camera")))?;
    lab.collector().collect(&own, LIMIT).await;
    assert_eq!(called(&mut conn).await?, format!("{name} (Hall camera)"));
    let ours = services::get(&mut conn, made, false).await?.expect("it is there");
    services::update(&mut conn, made, "The camera", &ours.params).await?;
    lab.sim.device.set(alias, Cell::Fixed(V::from("Another")))?;
    lab.collector().collect(&own, LIMIT).await;
    assert_eq!(called(&mut conn).await?, "The camera", "a person said so");

    // What it says at each poll.
    let watched = |port: i64| {
        let mut spec = watching(&lab, &[credential], port);
        if let Some(d) = spec.device.as_mut().and_then(Arc::get_mut) {
            d.watch = vec!["uplink".to_owned()];
        }
        spec
    };
    let spec = watched(up.id);
    let say = async || {
        pass(&lab, &snmp, 60).await;
        let got = snmp.collect(&spec, LIMIT).await;
        of(&got, "Interface 0/1").to_owned()
    };
    let speed = up.seen.speed_bps.expect("it has a speed");
    let fast = sentinel_server::devices::port_check::speed(speed);
    assert!(say().await.starts_with(&format!("Up, {fast}, ")));
    set(8, V::Integer(2))?;
    set(9, V::TimeTicks(2000))?;
    assert_eq!(say().await, "The port is down.");
    set(8, V::Integer(1))?;
    set(9, V::TimeTicks(3000))?;
    assert!(
        say().await.starts_with(&format!("Up, {fast}")),
        "once is not often"
    );
    // There and back between two polls, and slower since.
    set(9, V::TimeTicks(4000))?;
    lab.sim
        .device
        .set("1.3.6.1.2.1.31.1.1.1.15.48", Cell::Fixed(V::Gauge32(100)))?;
    set(5, V::Gauge32(100_000_000))?;
    assert_eq!(
        say().await,
        format!("Up, went up or down 4 times in 10 minutes, runs at 100 Mbit/s, usually {fast}.")
    );
    set(7, V::Integer(2))?;
    assert_eq!(say().await, "Shut down on the device.");
    set(7, V::Integer(1))?;

    // Whoever deletes it does not want it, until someone adds it again.
    let services = Services::new(lab.db.store.clone(), lab.settings.key_ring());
    let (actor, origin) = (Actor::user(1, "Dana"), Origin::default());
    services.delete(&Scope::All, made, &actor, &origin).await?;
    pass(&lab, &snmp, 300).await;
    snmp.collect(&spec, LIMIT).await;
    assert!(checks(&mut conn).await?.iter().all(|(_, n)| *n != name));
    let add = async |port: i64| {
        let input: ServiceInput = serde_json::from_value(json!({
            "name": format!("Port {port}"), "kind": "snmp",
            "params": {"part": "port", "instance": port.to_string(), "levels": {"port_used": {}}}
        }))
        .expect("an input");
        services
            .create(&Scope::All, lab.host, &input, &actor, &origin)
            .await
    };
    add(up.id).await?;
    add(other.id).await?;
    assert!(matches!(add(1_000_000).await, Err(ServiceError::Invalid(_))));
    drop(conn);
    Ok(lab.db.drop_db().await?)
}

#[tokio::test]
async fn bundles_and_empty_ports_are_known_at_once() -> Result<()> {
    use sentinel_simdevice::Value as V;
    let Some(lab) = Lab::new().await? else {
        return Ok(());
    };
    let spec = lab.spec(&[lab.credential("site", "site-ro").await?]);
    let sim = &lab.sim.device;
    stack(sim)?;
    let set = |oid: &str, v: V| sim.set(oid, Cell::Fixed(v));
    let text = |s: &str| V::OctetString(s.as_bytes().to_vec().into());
    // Two bundles: one with a protocol, one without.
    for (n, name) in [(101, "Po1"), (102, "Po2")] {
        set(
            &format!("1.3.6.1.2.1.2.2.1.2.{n}"),
            text(&format!("Port-channel{}", n - 100)),
        )?;
        set(&format!("1.3.6.1.2.1.2.2.1.3.{n}"), V::Integer(53))?;
        set(&format!("1.3.6.1.2.1.2.2.1.8.{n}"), V::Integer(1))?;
        set(&format!("1.3.6.1.2.1.31.1.1.1.1.{n}"), text(name))?;
    }
    for (n, to) in [(1, 101), (2, 101), (4, 0), (5, 5)] {
        set(&format!("1.2.840.10006.300.43.1.2.1.1.13.{n}"), V::Integer(to))?;
    }
    for (above, below) in [(101, 7), (102, 4), (102, 5), (0, 102), (4, 0)] {
        set(&format!("1.3.6.1.2.1.31.1.2.1.3.{above}.{below}"), V::Integer(1))?;
    }
    // Up for 20 days. Port 3 was never used, port 6 until yesterday.
    let day = 8_640_000;
    set("1.3.6.1.2.1.1.3.0", V::TimeTicks(20 * day))?;
    set("1.3.6.1.2.1.2.2.1.9.3", V::TimeTicks(0))?;
    set("1.3.6.1.2.1.2.2.1.9.6", V::TimeTicks(19 * day))?;
    lab.collector().collect(&spec, LIMIT).await;
    let mut conn = lab.db.store.pool().acquire().await?;
    let known = interfaces::list(&mut conn, lab.host).await?;
    let of = |n: i64| known.iter().find(|p| p.seen.if_index == n);
    let bundle = |n: i64| of(n).and_then(|p| p.bundle_id);
    let id = |n: i64| of(n).map(|p| p.id);
    assert_eq!((bundle(1), bundle(2), bundle(7)), (id(101), id(101), None));
    assert_eq!((bundle(4), bundle(5)), (id(102), id(102)));
    assert_eq!(of(3).map(|p| p.role.as_str()), Some("unused"));
    assert_eq!(of(6).map(|p| p.role.as_str()), Some("access"));
    drop(conn);
    Ok(lab.db.drop_db().await?)
}

/// What a device offers: new, gone, and back (C3, #40).
#[tokio::test]
async fn things_come_and_go() -> Result<()> {
    use sentinel_simdevice::Value as V;
    use sentinel_store::device_offers;
    let Some(lab) = Lab::new().await? else {
        return Ok(());
    };
    let sim = &lab.sim.device;
    // The host has been here for a while.
    sqlx::query("UPDATE hosts SET created_at = now() - INTERVAL '2 days'")
        .execute(lab.db.store.pool())
        .await?;
    sqlx::query("DELETE FROM services WHERE name = 'Interface 0/1'")
        .execute(lab.db.store.pool())
        .await?;
    let supply = |n: u32, name: &str, state: i32| -> Result<()> {
        sim.set(
            &format!("1.3.6.1.2.1.47.1.1.1.1.5.{n}"),
            Cell::Fixed(V::Integer(6)),
        )?;
        sim.set(
            &format!("1.3.6.1.2.1.47.1.1.1.1.7.{n}"),
            Cell::Fixed(V::from(name)),
        )?;
        sim.set(
            &format!("1.3.6.1.2.1.131.1.1.1.3.{n}"),
            Cell::Fixed(V::Integer(state)),
        )?;
        Ok(())
    };
    supply(201, "Power supply 1", 3)?;
    supply(202, "Power supply 2", 2)?;
    let services = Services::new(lab.db.store.clone(), lab.settings.key_ring());
    let input: ServiceInput = serde_json::from_value(json!({
        "name": "Supply 2", "kind": "snmp",
        "params": {"part": "health", "metric": "part_state", "instance": "Power supply 2"}
    }))?;
    let (actor, origin) = (Actor::system("test"), Origin::default());
    services
        .create(&Scope::All, lab.host, &input, &actor, &origin)
        .await?;
    let mut spec = lab.spec(&[lab.credential("site", "site-ro").await?]);
    if let Some(d) = spec.device.as_mut().and_then(Arc::get_mut) {
        d.checks.retain(|c| c.name == ANSWERS_NAME);
        d.checks.push(DeviceCheck {
            name: input.name.clone(),
            params: input.params.clone(),
            levels: Default::default(),
        });
    }
    let mut snmp = lab.collector();
    let mut judge = Judge::default();
    let mut minute = 0;
    let store = &lab.db.store;
    let mut poll = async |snmp: &SnmpCollector| -> Result<Collected> {
        let mut got = snmp.collect(&spec, LIMIT).await;
        minute += 1;
        for r in &mut got.results {
            r.at += minute * 60;
        }
        judge.results(store, &got.results).await?;
        Ok(got)
    };
    let status = async |name: &str| -> Result<(String, bool)> {
        let row = "SELECT state, gone_at IS NOT NULL FROM check_status WHERE service = $1";
        Ok(sqlx::query_as(row).bind(name).fetch_one(store.pool()).await?)
    };
    let mut conn = store.pool().acquire().await?;
    for _ in 0..3 {
        poll(&snmp).await?;
    }
    assert_eq!(problems::list_open(&mut conn, None).await?.len(), 1);
    let offers = device_offers::list(&mut conn, lab.host).await?;
    let one = |offers: &[device_offers::Offer], instance: &str| {
        let o = offers.iter().find(|o| o.instance == instance);
        o.cloned().expect("it is offered")
    };
    let (first, second) = (one(&offers, "Power supply 1"), one(&offers, "Power supply 2"));
    assert!(first.is_new, "nobody was asked: {first:?}");
    assert!(!second.is_new && second.service_id.is_some(), "{second:?}");
    let named = [("part_state".to_owned(), "Power supply 1".to_owned())];
    device_offers::ignore(&mut conn, lab.host, device_offers::SNMP, &named, "sam", "A spare").await?;

    // A read that fails says nothing about what is there.
    let parts: sentinel_snmp::Oid = "1.3.6.1.2.1.131".parse().expect("an OID");
    sim.quirks(|q| q.refuse = vec![(parts, sentinel_simdevice::ErrorStatus::GenErr)]);
    for _ in 0..4 {
        let got = poll(&snmp).await?;
        assert!(
            of(&got, "Supply 2").starts_with("It could not be read"),
            "{got:?}"
        );
    }
    sim.quirks(|q| q.refuse.clear());
    assert_eq!(problems::list_open(&mut conn, None).await?.len(), 1);

    // Someone takes the broken one out.
    let state: sentinel_snmp::Oid = "1.3.6.1.2.1.131.1.1.1.3.202".parse().expect("an OID");
    sim.change(|t| {
        t.remove(&state);
    });
    supply(203, "Power supply 3", 3)?;
    for _ in 0..2 {
        let got = poll(&snmp).await?;
        assert!(!got.results.iter().any(|r| r.service == "Supply 2"));
    }
    assert_eq!(status("Supply 2").await?.0, "UNKNOWN", "not sure yet");
    let got = poll(&snmp).await?;
    assert!(
        of(&got, ANSWERS_NAME).ends_with(" Not there any more: Supply 2."),
        "{got:?}"
    );
    assert_eq!(status("Supply 2").await?, ("PENDING".to_owned(), true));
    assert_eq!(problems::list_open(&mut conn, None).await?, []);
    let note: String = sqlx::query_scalar("SELECT close_note FROM problems")
        .fetch_one(store.pool())
        .await?;
    assert_eq!(note, "The device does not have this any more.");
    let offers = device_offers::list(&mut conn, lab.host).await?;
    assert!(one(&offers, "Power supply 2").gone_at.is_some());
    assert!(one(&offers, "Power supply 3").is_new);
    let first = one(&offers, "Power supply 1");
    assert_eq!(
        (first.is_new, first.ignored_reason.as_str()),
        (false, "A spare"),
        "what was decided stays"
    );
    let changed = device_offers::changed(&mut conn).await?;
    assert_eq!(
        changed.iter().map(|c| (c.new, c.gone)).collect::<Vec<_>>(),
        [(1, 1)]
    );

    // Another Sentinel knows it still, and it is one problem for the device.
    snmp = lab.collector();
    for _ in 0..3 {
        let got = poll(&snmp).await?;
        assert!(of(&got, ANSWERS_NAME).ends_with("Supply 2."), "{got:?}");
    }
    let open = problems::list_open(&mut conn, None).await?;
    assert_eq!(
        open.iter().map(|p| p.service.as_str()).collect::<Vec<_>>(),
        [ANSWERS_NAME]
    );

    // A new one is put in.
    supply(202, "Power supply 2", 3)?;
    for _ in 0..3 {
        poll(&snmp).await?;
    }
    assert_eq!(status("Supply 2").await?, ("OK".to_owned(), false));
    assert_eq!(problems::list_open(&mut conn, None).await?, []);
    let offers = device_offers::list(&mut conn, lab.host).await?;
    let second = one(&offers, "Power supply 2");
    assert!(second.gone_at.is_none() && !second.is_new, "{second:?}");
    drop(conn);
    Ok(lab.db.drop_db().await?)
}

/// Switches that say how they are in Broadcom's tables (C4).
#[tokio::test]
async fn an_edgeswitch_tells_of_its_parts() -> Result<()> {
    use sentinel_simdevice::Value as V;
    let Some(lab) = Lab::new().await? else {
        return Ok(());
    };
    let set = |oid: &str, v: V| {
        lab.sim
            .device
            .set(&format!("1.3.6.1.4.1.4413.1.1.{oid}"), Cell::Fixed(v))
    };
    set("1.1.1.3.0", V::from("ES-48-500W"))?;
    set("1.1.1.4.0", V::from("000000000001"))?;
    let load = "    5 Secs (  6.7004%)   60 Secs (  8.776%)  300 Secs (  7.8696%)";
    set("1.1.4.9.0", V::from(load))?;
    set("1.1.4.1.0", V::Integer(250_000))?;
    set("1.1.4.2.0", V::Integer(1_000_000))?;
    // One unit; two sensors, one without a state; two fans; one supply and
    // an empty place for another.
    set("43.1.15.1.2.1", V::Integer(2))?;
    for (column, unit) in [
        ("43.1.8.1.5.1.0", 48),
        ("43.1.8.1.5.1.1", 51),
        ("43.1.8.1.4.1.0", 1),
    ] {
        set(column, V::Integer(unit))?;
    }
    for (oid, v) in [
        ("43.1.6.1.3.0", 2),
        ("43.1.6.1.3.1", 3),
        ("43.1.6.1.4.0", 4300),
        ("43.1.6.1.4.1", 0),
        ("43.1.7.1.3.0", 2),
        ("43.1.7.1.3.1", 1),
    ] {
        set(oid, V::Integer(v))?;
    }
    let poe = "1.3.6.1.2.1.105.1.3.1.1";
    let sim = &lab.sim.device;
    sim.set(&format!("{poe}.2.1"), Cell::Fixed(V::Integer(500)))?;
    sim.set(&format!("{poe}.4.1"), Cell::Fixed(V::Integer(450)))?;

    let spec = lab.spec(&[lab.credential("site", "site-ro").await?]);
    assert!(lab.collector().collect(&spec, LIMIT).await.ok);
    let mut conn = lab.db.store.pool().acquire().await?;
    let device = sentinel_store::snmp_devices::get(&mut conn, lab.host).await?;
    assert_eq!(device.and_then(|d| d.profile).as_deref(), Some("edgeswitch"));
    let parts = host_inventory::list(&mut conn, lab.host).await?;
    let facts = &parts
        .iter()
        .find(|i| i.item == ITSELF)
        .expect("it is known")
        .facts;
    assert_eq!(facts.get("model").map(String::as_str), Some("ES-48-500W"));
    let said = said(&lab).await?;
    for want in [
        "cpu_pct : 8.776",
        "memory_pct : 75",
        "temperature 1: 48",
        "temperature 2: 51",
        "temperature_state : Too warm",
        "fan_state 1: Works",
        "fan_state 2: Failed",
        "fan_speed 1: 4300",
        "power_supply_state 1: Works",
        "poe_pct : 90",
    ] {
        assert!(said.iter().any(|s| s == want), "{want}: {said:#?}");
    }
    drop(conn);
    Ok(lab.db.drop_db().await?)
}

/// A UniFi switch says nothing of its PoE.
#[tokio::test]
async fn a_unifi_switch_tells_of_its_parts() -> Result<()> {
    let Some(lab) = Lab::with(UNIFI).await? else {
        return Ok(());
    };
    let spec = lab.spec(&[lab.credential("site", "site-ro").await?]);
    assert!(lab.collector().collect(&spec, LIMIT).await.ok);
    let mut conn = lab.db.store.pool().acquire().await?;
    let device = sentinel_store::snmp_devices::get(&mut conn, lab.host).await?;
    assert_eq!(device.and_then(|d| d.profile).as_deref(), Some("unifi-switch"));
    let parts = host_inventory::list(&mut conn, lab.host).await?;
    let facts = parts.iter().find(|i| i.item == ITSELF).map(|i| &i.facts);
    let fact = |f: &str| facts.and_then(|all| all.get(f)).map(String::as_str);
    assert_eq!(fact("model"), Some("USW-Pro-48-PoE"));
    assert_eq!(fact("version"), Some("7.6.11.17272"));
    drop(conn);
    assert_eq!(
        said(&lab).await?,
        [
            "cpu_pct : 19.5",
            "fan_speed 1: 4680",
            "fan_speed 2: 4790",
            "fan_state 1: Works",
            "fan_state 2: Works",
            "memory_pct : 66",
            "power_supply_state : Works",
            "temperature 1: 36",
            "temperature 2: 41",
            "temperature 3: 26",
            "temperature 4: 43",
            "temperature 5: 37",
            "temperature 6: 39",
            "temperature 7: 43",
            "temperature 8: 46",
            "temperature_state : Normal",
        ]
    );
    Ok(lab.db.drop_db().await?)
}

/// A UniFi gateway: places without a sensor or a fan are left out.
#[tokio::test]
async fn a_unifi_gateway_tells_how_it_is() -> Result<()> {
    let Some(lab) = Lab::with(GATEWAY).await? else {
        return Ok(());
    };
    let spec = lab.spec(&[lab.credential("site", "site-ro").await?]);
    assert!(lab.collector().collect(&spec, LIMIT).await.ok);
    let mut conn = lab.db.store.pool().acquire().await?;
    let device = sentinel_store::snmp_devices::get(&mut conn, lab.host).await?;
    assert_eq!(device.and_then(|d| d.profile).as_deref(), Some("unifi-gateway"));
    drop(conn);
    assert_eq!(
        said(&lab).await?,
        [
            "cpu_pct : 25",
            "fan_speed CPU: 4000",
            "fan_speed HDD: 0",
            "load_average 1: 2.5",
            "load_average 15: 2.1",
            "load_average 5: 2.25",
            "memory_pct : 62.5",
            "temperature CPU: 45.25",
            "temperature Local: 44",
            "temperature PHY: 42.5",
            "temperature cpu (2): 61",
        ]
    );
    Ok(lab.db.drop_db().await?)
}

/// What was read last, without the ports: "metric instance: value".
async fn said(lab: &Lab) -> Result<Vec<String>> {
    let mut conn = lab.db.store.pool().acquire().await?;
    let all = device_values::list(&mut conn, lab.host).await?;
    drop(conn);
    Ok(all
        .iter()
        .filter(|v| !v.metric.starts_with("if_"))
        .map(|v| {
            let value = v.value.map(|n| n.to_string()).or_else(|| v.text.clone());
            format!("{} {}: {}", v.metric, v.instance, value.unwrap_or_default())
        })
        .collect())
}

/// Which way traffic goes: the default route, neighbors and a pair of
/// routers (F3).
#[tokio::test]
async fn traffic_on_a_backup_path_is_a_problem() -> Result<()> {
    use sentinel_simdevice::Value as V;
    let Some(lab) = Lab::new().await? else {
        return Ok(());
    };
    let sim = &lab.sim.device;
    let route = |last: u32| format!("1.3.6.1.2.1.4.24.7.1.7.1.4.0.0.0.0.0.2.0.0.1.4.10.20.0.{last}");
    let set = |oid: &str, v: V| sim.set(oid, Cell::Fixed(v));
    let gone = |oid: &str| -> Result<()> {
        let oid: sentinel_snmp::Oid = oid.parse()?;
        sim.change(|t| drop(t.remove(&oid)));
        Ok(())
    };
    let bgp = "1.3.6.1.2.1.15.3.1";
    let peer = "10.20.9.1";
    let vrrp = "1.3.6.1.2.1.68.1.3.1.3.7.10";
    let ospf = "1.3.6.1.2.1.14.10.1";
    set("1.3.6.1.2.1.4.1.0", V::Integer(1))?;
    set(&route(1), V::Integer(1))?;
    set(&format!("{bgp}.2.{peer}"), V::Integer(6))?;
    set(&format!("{bgp}.7.{peer}"), V::IpAddress([10, 20, 9, 1]))?;
    set(&format!("{ospf}.1.10.20.7.2.0"), V::IpAddress([10, 20, 7, 2]))?;
    set(&format!("{ospf}.6.10.20.7.2.0"), V::Integer(8))?;
    set(vrrp, V::Integer(3))?;
    // Its own addresses, two of them of no use.
    for (address, port, mask) in [
        ("10.20.0.2", 1, [255, 255, 255, 0]),
        ("127.0.0.1", 2, [255, 0, 0, 0]),
        ("10.20.9.2", 99, [255, 255, 255, 0]),
    ] {
        set(&format!("1.3.6.1.2.1.4.20.1.2.{address}"), V::Integer(port))?;
        set(&format!("1.3.6.1.2.1.4.20.1.3.{address}"), V::IpAddress(mask))?;
    }

    let services = Services::new(lab.db.store.clone(), lab.settings.key_ring());
    let (actor, origin) = (Actor::system("test"), Origin::default());
    let mut names = Vec::new();
    for (name, metric, instance) in [
        ("Default route", "default_route", ""),
        ("BGP", "bgp_neighbor_state", peer),
        ("OSPF", "ospf_neighbor_state", "10.20.7.2"),
        ("VRRP", "vrrp_state", "10"),
    ] {
        let input: ServiceInput = serde_json::from_value(json!({
            "name": name, "kind": "snmp",
            "params": {"part": "health", "metric": metric, "instance": instance}
        }))?;
        let made = services
            .create(&Scope::All, lab.host, &input, &actor, &origin)
            .await?;
        names.push((name, made.id));
    }
    let credential = lab.credential("site", "site-ro").await?;
    let snmp = lab.collector();
    let poll = async || -> Result<Vec<String>> {
        let mut spec = lab.spec(&[credential]);
        let mut checks = Vec::new();
        for (name, id) in &names {
            checks.push(DeviceCheck {
                name: (*name).to_owned(),
                params: services.get(&Scope::All, *id).await?.params,
                levels: Default::default(),
            });
        }
        if let Some(d) = spec.device.as_mut().and_then(Arc::get_mut) {
            d.checks = checks;
        }
        let got = snmp.collect(&spec, LIMIT).await;
        let mut said = Vec::new();
        for (name, _) in &names {
            let r = got.results.iter().find(|r| r.service == *name);
            said.push(r.map_or_else(String::new, |r| match r.verdict {
                Verdict::Service(s) => format!("{} {}", format!("{s:?}").to_uppercase(), r.output),
                _ => format!("{:?}", r.verdict),
            }));
        }
        Ok(said)
    };
    let fine = [
        "OK 0/1 via 10.20.0.1.",
        "OK 10.20.9.1: Established.",
        "OK 10.20.7.2: Full.",
        "OK 10: In charge.",
    ];
    assert_eq!(poll().await?, fine);
    let way = "SELECT name FROM interfaces WHERE default_route";
    let ways: Vec<String> = sqlx::query_scalar(way).fetch_all(lab.db.store.pool()).await?;
    assert_eq!(ways, ["0/1"]);
    let own = "SELECT a.address::TEXT || ' ' || i.name FROM interface_addresses a JOIN interfaces i ON i.id = a.interface_id";
    let own: Vec<String> = sqlx::query_scalar(own).fetch_all(lab.db.store.pool()).await?;
    assert_eq!(own, ["10.20.0.2/24 0/1"]);

    // The other way out, and the other router of the pair took over.
    gone(&route(1))?;
    set(&route(2), V::Integer(2))?;
    set(vrrp, V::Integer(2))?;
    gone(&format!("{ospf}.6.10.20.7.2.0"))?;
    set(&format!("{bgp}.2.{peer}"), V::Integer(1))?;
    let other = "WARNING 0/2 via 10.20.0.2, usually 0/1 via 10.20.0.1. Traffic is on a backup path.";
    let said = poll().await?;
    assert_eq!(
        said,
        [
            other,
            "CRITICAL 10.20.9.1: Idle.",
            "",
            "WARNING 10: Standby, usually In charge. Traffic is on a backup path.",
        ]
    );
    poll().await?;
    let said = poll().await?;
    assert_eq!(said[2], "CRITICAL Lost: the device does not list it any more.");

    // Both ways at once is no backup, and no way at all is a problem.
    set(&route(1), V::Integer(1))?;
    assert_eq!(poll().await?[0], "OK 0/1 via 10.20.0.1, 0/2 via 10.20.0.2.");
    gone(&route(1))?;
    gone(&route(2))?;
    for _ in 0..2 {
        poll().await?;
    }
    assert!(poll().await?[0].starts_with("CRITICAL Lost"));

    // Someone says that the other way is how it should be.
    set(&route(2), V::Integer(2))?;
    assert_eq!(poll().await?[0], other);
    let (name, id) = names[0];
    let forget: sentinel_server::services::ServiceUpdate = serde_json::from_value(json!({
        "name": name, "params": {"part": "health", "metric": "default_route", "instance": ""}
    }))?;
    services.update(&Scope::All, id, &forget, &actor, &origin).await?;
    poll().await?;
    let params = services.get(&Scope::All, id).await?.params;
    assert_eq!(params["usual"], "0/2 via 10.20.0.2");

    // A firewall numbers its routes instead of naming a next hop. What an
    // earlier version kept of that is still the usual way.
    let numbered = |port: u32| format!("1.3.6.1.2.1.4.24.7.1.7.1.4.0.0.0.0.0.2.0.{port}.1.4.0.0.0.{port}");
    gone(&route(2))?;
    set(&numbered(1), V::Integer(1))?;
    let old = "UPDATE services SET params = params || '{\"usual\": \"0/1 via 0.0.0.1\"}' WHERE id = $1";
    sqlx::query(old).bind(id).execute(lab.db.store.pool()).await?;
    assert_eq!(poll().await?[0], "OK 0/1.");
    gone(&numbered(1))?;
    set(&numbered(2), V::Integer(2))?;
    assert_eq!(
        poll().await?[0],
        "WARNING 0/2, usually 0/1. Traffic is on a backup path."
    );
    Ok(lab.db.drop_db().await?)
}

/// A FortiGate alone, and then in a pair (C4).
#[tokio::test]
async fn a_fortigate_tells_of_itself_and_its_pair() -> Result<()> {
    use sentinel_simdevice::Value as V;
    let Some(lab) = Lab::new().await? else {
        return Ok(());
    };
    let set = |oid: &str, v: V| {
        lab.sim
            .device
            .set(&format!("1.3.6.1.4.1.12356.10{oid}"), Cell::Fixed(v))
    };
    let model: sentinel_snmp::Oid = "1.3.6.1.4.1.12356.101.1.2005".parse()?;
    lab.sim
        .device
        .set("1.3.6.1.2.1.1.2.0", Cell::Fixed(V::ObjectIdentifier(model)))?;
    set("0.1.1.1.0", V::from("FGT-SIM-1"))?;
    set("1.4.1.1.0", V::from("v7.4.5,build2702,240911 (GA.M)"))?;
    // CPU, memory, a model without a disk, sessions.
    for (oid, n) in [(3, 7), (4, 61), (6, 0), (7, 0), (8, 4200)] {
        set(&format!("1.4.1.{oid}.0"), V::Integer(n))?;
    }
    for (n, name, alarm) in [(1, "CPU ON-DIE Temperature", 0), (2, "PS2 Status", 1)] {
        set(&format!("1.4.3.2.1.2.{n}"), V::from(name))?;
        set(&format!("1.4.3.2.1.4.{n}"), V::Integer(alarm))?;
    }
    set("1.3.2.1.1.2.1", V::from("root"))?;
    // Two DHCP servers of one virtual domain.
    set("1.23.2.1.1.2.1.1", V::Integer(12))?;
    set("1.23.2.1.1.2.1.3", V::Integer(91))?;
    set("1.4.8.2.1.2.1", V::from("wan1"))?;
    set("1.4.8.2.1.3.1", V::Integer(0))?;
    set("1.4.8.2.1.4.1", V::from("8.512"))?;
    // One health check of SD-WAN through two lines, one of them dead.
    for (n, port, state, latency, loss) in [
        (1, "wan1", 0, "13.039", "0.000"),
        (2, "wan2", 1, "0.000", "100.000"),
    ] {
        for (column, v) in [(2, "Internet"), (5, latency), (9, loss), (14, port)] {
            set(&format!("1.4.9.2.1.{column}.{n}"), V::from(v))?;
        }
        set(&format!("1.4.9.2.1.4.{n}"), V::Integer(state))?;
    }
    // Two phase 2 of one tunnel, both down.
    for (n, part) in [(1, "lan"), (2, "phones")] {
        let set = |column: u32, v: V| set(&format!("1.12.2.2.1.{column}.1.{n}"), v);
        set(2, V::from("to-annex"))?;
        set(3, V::from(part))?;
        set(4, V::IpAddress([203, 0, 113, 20]))?;
        set(6, V::IpAddress([198, 51, 100, 2]))?;
        set(11, V::IpAddress([10, 20, 40 + 4 * n, 0]))?;
        set(12, V::IpAddress([10, 20, 43 + 4 * n, 255]))?;
        set(18, V::Counter64(1000))?;
        set(19, V::Counter64(0))?;
        set(20, V::Integer(1))?;
    }
    // Alone, it is the only member and in sync with nobody.
    set("1.13.1.1.0", V::Integer(1))?;
    set("1.13.2.1.1.11.1", V::from("fw-01"))?;
    set("1.13.2.1.1.12.1", V::Integer(0))?;

    let spec = lab.spec(&[lab.credential("site", "site-ro").await?]);
    assert!(lab.collector().collect(&spec, LIMIT).await.ok);
    let mut conn = lab.db.store.pool().acquire().await?;
    let device = sentinel_store::snmp_devices::get(&mut conn, lab.host).await?;
    assert_eq!(device.and_then(|d| d.profile).as_deref(), Some("fortigate"));
    let parts = host_inventory::list(&mut conn, lab.host).await?;
    let facts = parts.iter().find(|i| i.item == ITSELF).map(|i| &i.facts);
    let serial = facts.and_then(|f| f.get("serial")).map(String::as_str);
    assert_eq!(serial, Some("FGT-SIM-1"));
    drop(conn);
    let now = said(&lab).await?;
    for want in [
        "cpu_pct : 7",
        "memory_pct : 61",
        "sessions : 4200",
        "hardware_state : PS2 Status: Alarm",
        "link_monitor_state wan1: Alive",
        "link_monitor_latency wan1: 8.512",
        "sdwan_line_state Internet, wan1: Alive",
        "sdwan_line_state Internet, wan2: Dead",
        "sdwan_line_latency Internet, wan1: 13.039",
        "sdwan_line_loss Internet, wan2: 100",
        "dhcp_usage 1: 12",
        "dhcp_usage 3: 91",
        "tunnel_state to-annex: Down",
        "tunnel_gateway to-annex: 203.0.113.20",
        "tunnel_local to-annex: 198.51.100.2",
        "tunnel_networks to-annex: 10.20.44.0/22, 10.20.48.0/22",
    ] {
        assert!(now.iter().any(|s| s == want), "{want}: {now:#?}");
    }
    let has = |all: &[String], metric: &str| all.iter().any(|s| s.starts_with(metric));
    assert!(
        !has(&now, "ha_sync_state") && !has(&now, "ha_unit") && !has(&now, "storage_pct"),
        "{now:#?}"
    );

    // Active and passive.
    set("1.13.1.1.0", V::Integer(3))?;
    set("1.13.2.1.1.12.1", V::Integer(1))?;
    set("1.13.2.1.1.11.2", V::from("fw-02"))?;
    set("1.13.2.1.1.12.2", V::Integer(0))?;
    set("1.12.2.2.1.20.1.1", V::Integer(2))?;
    assert!(lab.collector().collect(&spec, LIMIT).await.ok);
    let now = said(&lab).await?;
    for want in [
        "ha_sync_state fw-01: In sync",
        "ha_sync_state fw-02: Not the same as on the other member",
        "ha_unit : FGT-SIM-1",
        "tunnel_state to-annex: Up, but not for phones (10.20.48.0/22)",
    ] {
        assert!(now.iter().any(|s| s == want), "{want}: {now:#?}");
    }
    Ok(lab.db.drop_db().await?)
}

/// What a Cisco device measures itself, and its QoS classes (phase 4, F8).
#[tokio::test]
async fn cisco_ip_sla_and_qos() -> Result<()> {
    use sentinel_simdevice::Value as V;
    let recording = include_str!("../../sentinel-simdevice/devices/cisco.snmprec");
    let Some(lab) = Lab::with(recording).await? else {
        return Ok(());
    };
    let set = |oid: &str, v: V| {
        lab.sim
            .device
            .set(&format!("1.3.6.1.4.1.9.9.{oid}"), Cell::Fixed(v))
    };
    // 10: a ping with a tag. 20: test calls, in microseconds. 30: not started.
    for (n, kind, sense, state) in [(10, 1, 4, 6), (20, 9, 1, 6), (30, 1, 1, 5)] {
        set(&format!("42.1.2.1.1.4.{n}"), V::Integer(kind))?;
        set(&format!("42.1.2.1.1.6.{n}"), V::Integer(60))?;
        set(&format!("42.1.2.2.1.2.{n}"), V::from(&[10, 20, 40, 1][..]))?;
        set(&format!("42.1.2.9.1.10.{n}"), V::Integer(state))?;
        set(&format!("42.1.2.10.1.1.{n}"), V::Gauge32(12))?;
        set(&format!("42.1.2.10.1.2.{n}"), V::Integer(sense))?;
    }
    set("42.1.2.1.1.3.10", V::from("annex"))?;
    set("42.1.2.2.1.37.20", V::Integer(2))?;
    for (column, v) in [
        (1, 990),
        (2, 19_800_000),
        (26, 6),
        (27, 3),
        (29, 1),
        (42, 434),
        (46, 1500),
    ] {
        set(&format!("42.1.5.2.1.{column}.20"), V::Gauge32(v))?;
    }
    // One policy, out of port 1, with two classes.
    set("166.1.1.1.1.3.18", V::Integer(2))?;
    set("166.1.1.1.1.4.18", V::Integer(1))?;
    for (object, config, kind, parent) in [(1, 50, 1, 0), (2, 100, 2, 1), (3, 101, 2, 1), (4, 60, 4, 2)] {
        set(&format!("166.1.5.1.1.2.18.{object}"), V::Gauge32(config))?;
        set(&format!("166.1.5.1.1.3.18.{object}"), V::Integer(kind))?;
        set(&format!("166.1.5.1.1.4.18.{object}"), V::Gauge32(parent))?;
    }
    set("166.1.7.1.1.1.100", V::from("voice"))?;
    set("166.1.7.1.1.1.101", V::from("class-default"))?;
    for object in [2, 3] {
        set(&format!("166.1.15.1.1.6.18.{object}"), V::Counter64(1000))?;
        set(&format!("166.1.15.1.1.17.18.{object}"), V::Counter64(0))?;
    }

    let spec = lab.spec(&[lab.credential("site", "site-ro").await?]);
    assert!(lab.collector().collect(&spec, LIMIT).await.ok);
    let now = said(&lab).await?;
    for want in [
        "sla_state annex: No answer in time",
        "sla_kind annex: Ping",
        "sla_target annex: 10.20.40.1",
        "sla_state Operation 20: OK",
        "sla_kind Operation 20: UDP jitter",
        "sla_every Operation 20: 60",
        "sla_rtt Operation 20: 20",
        "sla_loss_pct Operation 20: 1",
        "sla_jitter Operation 20: 1.5",
        "sla_mos Operation 20: 4.34",
        "sla_state Operation 30: Not running",
    ] {
        assert!(now.iter().any(|s| s == want), "{want}: {now:#?}");
    }
    assert!(!now.iter().any(|s| s.starts_with("sla_rtt annex")), "{now:#?}");
    let mut conn = lab.db.store.pool().acquire().await?;
    let classes = sentinel_store::ip_sla::classes(&mut conn, lab.host).await?;
    let names: Vec<(&str, &str)> = classes
        .iter()
        .map(|c| (c.way.as_str(), c.class.as_str()))
        .collect();
    assert_eq!(names, [("out", "class-default"), ("out", "voice")]);
    assert!(classes.iter().all(|c| c.port_id.is_some()), "{classes:#?}");
    let all = sentinel_store::ip_sla::operations(&mut conn, lab.host).await?;
    assert_eq!(all.len(), 3);
    assert_eq!((all[0].rtt, all[1].rtt), (None, Some(20.0)));
    drop(conn);
    Ok(lab.db.drop_db().await?)
}

/// Cisco: a stack with IOS, one of its switches lost, and a Nexus (C4).
#[tokio::test]
async fn cisco_switches_tell_of_themselves() -> Result<()> {
    use sentinel_simdevice::Value as V;
    let recording = include_str!("../../sentinel-simdevice/devices/cisco.snmprec");
    let Some(lab) = Lab::with(recording).await? else {
        return Ok(());
    };
    let set = |oid: &str, v: V| {
        lab.sim
            .device
            .set(&format!("1.3.6.1.4.1.9.9.{oid}"), Cell::Fixed(v))
    };
    // The state is part of the name, as on a real one.
    set("13.1.3.1.2.1", V::from("SW#1, Sensor#1, GREEN "))?;
    set("13.1.3.1.6.1", V::Integer(1))?;
    set("13.1.5.1.2.1", V::from("Sw1, PS1 Normal, RPS NotExist"))?;
    // No pair: the mode says so, whatever else is in the table.
    set("388.1.1.4.0", V::Integer(1))?;
    set("388.1.2.2.1.1.1000", V::Gauge32(1))?;
    set("388.1.2.2.1.2.1000", V::Integer(1))?;
    // It is alone, so its stack ports have nobody to talk to.
    set("500.1.2.1.1.1.1000", V::Integer(1))?;
    set("500.1.2.1.1.6.1000", V::Integer(4))?;
    for port in [1, 2] {
        set(&format!("500.1.2.2.1.1.{port}"), V::Integer(2))?;
    }

    let snmp = lab.collector();
    let spec = lab.spec(&[lab.credential("site", "site-ro").await?]);
    let profile = async || -> Result<Option<String>> {
        let mut conn = lab.db.store.pool().acquire().await?;
        let device = sentinel_store::snmp_devices::get(&mut conn, lab.host).await?;
        Ok(device.and_then(|d| d.profile))
    };
    assert!(snmp.collect(&spec, LIMIT).await.ok);
    assert_eq!(profile().await?.as_deref(), Some("cisco-ios"));
    let now = said(&lab).await?;
    for want in [
        "cpu_pct 1: 23",
        "memory_pct : 60",
        "temperature_state SW#1, Sensor#1: Normal",
        "temperature SW#1, Sensor#1: 31",
        "temperature Switch 1 - Inlet Temp Sensor: 41.5",
        "fan_state Switch 1 Fan 1: Works",
        "fan_state Switch 1 Fan 2: Failed",
        "power_supply_state Sw1, PS1, RPS: Works",
    ] {
        assert!(now.iter().any(|s| s == want), "{want}: {now:#?}");
    }
    let has = |all: &[String], start: &str| all.iter().any(|s| s.starts_with(start));
    assert!(
        !has(&now, "stack_") && !has(&now, "vss_") && !has(&now, "power_supply_state Switch 1 PS B"),
        "{now:#?}"
    );
    drop(snmp);

    // Two that act as one, with one of the two ports between them down.
    set("388.1.1.4.0", V::Integer(2))?;
    for (part, id, role) in [(1000, 1, 2), (500, 2, 3)] {
        set(&format!("388.1.2.2.1.1.{part}"), V::Gauge32(id))?;
        set(&format!("388.1.2.2.1.2.{part}"), V::Integer(role))?;
    }
    for (column, v) in [(3, V::Integer(1)), (5, V::Gauge32(2)), (6, V::Gauge32(1))] {
        set(&format!("388.1.3.1.1.{column}.1"), v)?;
    }
    // Warmer, with another switch that has gone since.
    set("13.1.3.1.2.1", V::from("SW#1, Sensor#1, YELLOW "))?;
    set("13.1.3.1.6.1", V::Integer(2))?;
    set("500.1.2.1.1.1.2000", V::Integer(2))?;
    set("500.1.2.1.1.6.2000", V::Integer(11))?;
    let snmp = lab.collector();
    assert!(snmp.collect(&spec, LIMIT).await.ok);
    let now = said(&lab).await?;
    for want in [
        "temperature_state SW#1, Sensor#1: Too warm",
        "vss_member_state 1: Active",
        "vss_member_state 2: Standby",
        "vss_link_state Gi1/0/1: Up",
        "vss_link_ports_pct Gi1/0/1: 50",
        "stack_member_state 1: Ready",
        "stack_member_state 2: Was removed",
        "stack_cable_state : Gi1/0/1: Down, Gi1/0/2: Down",
    ] {
        assert!(now.iter().any(|s| s == want), "{want}: {now:#?}");
    }
    drop(snmp);

    let text = "Cisco NX-OS(tm) n9000, Software (n9000-dk9), Version 9.3(5), RELEASE SOFTWARE";
    lab.sim
        .device
        .set("1.3.6.1.2.1.1.1.0", Cell::Fixed(V::from(text)))?;
    set("109.1.1.1.1.12.1", V::Gauge32(6_000_000))?;
    set("109.1.1.1.1.13.1", V::Gauge32(18_000_000))?;
    // An empty place for a power supply, and one that failed.
    set("117.1.1.2.1.2.1010", V::Integer(1))?;
    set("117.1.1.2.1.2.1011", V::Integer(8))?;
    assert!(lab.collector().collect(&spec, LIMIT).await.ok);
    assert_eq!(profile().await?.as_deref(), Some("cisco-nx-os"));
    let now = said(&lab).await?;
    for want in [
        "memory_pct : 25",
        "fan_state Switch 1 - FAN-T1: Works",
        "part_power_state Switch 1 - Power Supply A: On",
        "part_power_state Switch 1 - 12V Rail: Failed",
    ] {
        assert!(now.iter().any(|s| s == want), "{want}: {now:#?}");
    }
    assert!(!has(&now, "part_power_state Switch 1 - Inlet"), "{now:#?}");
    Ok(lab.db.drop_db().await?)
}

/// A ProCurve, and then an Aruba CX at the same address (C4).
#[tokio::test]
async fn hp_and_aruba_switches_tell_of_themselves() -> Result<()> {
    use sentinel_simdevice::Value as V;
    let Some(lab) = Lab::new().await? else {
        return Ok(());
    };
    let sim = &lab.sim.device;
    let is = |object: &str, text: &str| -> Result<()> {
        sim.set(
            "1.3.6.1.2.1.1.2.0",
            Cell::Fixed(V::ObjectIdentifier(object.parse()?)),
        )?;
        sim.set("1.3.6.1.2.1.1.1.0", Cell::Fixed(V::from(text)))?;
        Ok(())
    };
    let hp = |oid: &str, v: V| sim.set(&format!("1.3.6.1.4.1.11.2.14.11.{oid}"), Cell::Fixed(v));
    let cx = |oid: &str, v: V| sim.set(&format!("1.3.6.1.4.1.47196.4.1.1.3.{oid}"), Cell::Fixed(v));
    let facts = async || -> Result<BTreeMap<String, String>> {
        let mut conn = lab.db.store.pool().acquire().await?;
        let parts = host_inventory::list(&mut conn, lab.host).await?;
        let own = parts.into_iter().find(|i| i.item == ITSELF);
        Ok(own.map(|i| i.facts.into_iter().collect()).unwrap_or_default())
    };
    let spec = lab.spec(&[lab.credential("site", "site-ro").await?]);

    is(
        "1.3.6.1.4.1.11.2.3.7.11.152",
        "HP J9729A 2920-48G-POE+ Switch, revision WB.16.02.0014, ROM WB.16.03",
    )?;
    hp("5.1.9.6.1.0", V::Integer(12))?;
    hp("5.1.1.2.1.1.1.6.1", V::Integer(75_000_000))?;
    hp("5.1.1.2.1.1.1.7.1", V::Integer(25_000_000))?;
    for (n, name, state) in [
        (1, "Fan Sensor", 4),
        (2, "Power Supply Sensor", 2),
        (3, "Redundant Power Supply Sensor", 5),
    ] {
        hp(&format!("1.2.6.1.7.{n}"), V::from(name))?;
        hp(&format!("1.2.6.1.4.{n}"), V::Integer(state))?;
    }
    hp("1.2.8.1.1.2.0", V::from("Chassis"))?;
    hp("1.2.8.1.1.3.0", V::from("21C"))?;
    assert!(lab.collector().collect(&spec, LIMIT).await.ok);
    let own = facts().await?;
    assert_eq!(own.get("model").map(String::as_str), Some("J9729A 2920-48G-POE+"));
    assert_eq!(own.get("version").map(String::as_str), Some("WB.16.02.0014"));
    let now = said(&lab).await?;
    for want in [
        "cpu_pct : 12",
        "memory_pct : 25",
        "sensor_state Fan Sensor: Good",
        "sensor_state Power Supply Sensor: Bad",
        "temperature Chassis: 21",
    ] {
        assert!(now.iter().any(|s| s == want), "{want}: {now:#?}");
    }
    assert!(!now.iter().any(|s| s.contains("Redundant")), "{now:#?}");

    is("1.3.6.1.4.1.47196.4.1.1.1.50", "Aruba JL635A  GL.10.06.0110")?;
    // Its rows are counted by the names of the modules.
    cx("22.1.0.1.1.3.1.49.1.49", V::Gauge32(9))?;
    cx("22.1.0.1.1.4.1.49.1.49", V::Gauge32(33))?;
    cx("11.3.1.1.5.1.1.1.1", V::from("1/1-PHY-01"))?;
    cx("11.3.1.1.6.1.1.1.1", V::from("max"))?;
    cx("11.3.1.1.7.1.1.1.1", V::Integer(28_500))?;
    cx("11.5.1.1.4.1.1.1", V::from("1/1/1"))?;
    cx("11.5.1.1.10.1.1.1", V::Integer(5))?;
    for (n, state) in [(1, 1), (2, 2)] {
        cx(&format!("11.2.1.1.3.1.{n}"), V::from(format!("1/{n}")))?;
        cx(&format!("11.2.1.1.11.1.{n}"), V::Integer(state))?;
    }
    assert!(lab.collector().collect(&spec, LIMIT).await.ok);
    assert_eq!(
        facts().await?.get("version").map(String::as_str),
        Some("GL.10.06.0110")
    );
    let now = said(&lab).await?;
    for want in [
        "cpu_pct : 9",
        "memory_pct : 33",
        "temperature_state 1/1-PHY-01: High",
        "temperature 1/1-PHY-01: 28.5",
        "fan_state 1/1/1: Failed",
        "power_supply_state 1/1: Works",
    ] {
        assert!(now.iter().any(|s| s == want), "{want}: {now:#?}");
    }
    assert!(
        !now.iter().any(|s| s.starts_with("power_supply_state 1/2")),
        "{now:#?}"
    );
    Ok(lab.db.drop_db().await?)
}

/// Values of a port by metric, words too.
async fn port_values(lab: &Lab, name: &str) -> Result<BTreeMap<String, String>> {
    let mut conn = lab.db.store.pool().acquire().await?;
    let ports = interfaces::list(&mut conn, lab.host).await?;
    let id = ports.iter().find(|p| p.seen.name == name).map_or(0, |p| p.id);
    let all = device_values::list(&mut conn, lab.host).await?.into_iter();
    Ok(all
        .filter(|v| v.instance == id.to_string())
        .map(|v| {
            let value = v.value.map(|n| n.to_string()).or(v.text);
            (v.metric, value.unwrap_or_default())
        })
        .collect())
}

fn has(got: &BTreeMap<String, String>, want: &[(&str, &str)]) {
    for (metric, value) in want {
        assert_eq!(
            got.get(*metric).map(String::as_str),
            Some(*value),
            "{metric}: {got:#?}"
        );
    }
}

/// A printer that knows the standard tables, and a Brother (E4).
#[tokio::test]
async fn printers_tell_of_toner_and_jams() -> Result<()> {
    use sentinel_simdevice::Value as V;
    let recording = include_str!("../../sentinel-simdevice/devices/printer.snmprec");
    let Some(lab) = Lab::with(recording).await? else {
        return Ok(());
    };
    let credential = lab.credential("site", "site-ro").await?;
    let mut spec = lab.spec(&[credential]);
    if let Some(d) = spec.device.as_mut().and_then(Arc::get_mut) {
        let want = |(name, metric, instance): (&str, &str, &str)| DeviceCheck {
            name: name.to_owned(),
            params: json!({"part": "health", "metric": metric, "instance": instance}),
            levels: Default::default(),
        };
        let all = [
            ("Printer", "printer_state", ""),
            ("Black toner", "supply_pct", "Black toner"),
            ("Cyan toner", "supply_pct", "Cyan toner"),
            ("Waste", "supply_pct", "Room for waste toner"),
        ];
        d.checks.extend(all.map(want));
    }
    let snmp = lab.collector();
    let state = |got: &Collected, service: &str| {
        let r = got.results.iter().find(|r| r.service == service);
        r.map(|r| (r.verdict, r.output.clone()))
    };
    let is = |state: ServiceState, text: &str| Some((Verdict::Service(state), text.to_owned()));
    let known = async || -> Result<(Option<String>, BTreeMap<String, String>)> {
        let mut conn = lab.db.store.pool().acquire().await?;
        let device = sentinel_store::snmp_devices::get(&mut conn, lab.host).await?;
        let parts = host_inventory::list(&mut conn, lab.host).await?;
        let itself = parts.into_iter().find(|i| i.item == ITSELF);
        let facts = itself.map(|i| i.facts.into_iter().collect()).unwrap_or_default();
        Ok((device.and_then(|d| d.profile), facts))
    };

    let got = snmp.collect(&spec, LIMIT).await;
    assert_eq!(state(&got, "Printer"), is(ServiceState::Ok, "Ready."));
    assert_eq!(
        state(&got, "Black toner"),
        is(ServiceState::Ok, "Black toner: 68 %.")
    );
    assert_eq!(
        state(&got, "Cyan toner").map(|s| s.0),
        Some(Verdict::Service(ServiceState::Warning))
    );
    assert_eq!(
        state(&got, "Waste"),
        is(ServiceState::Ok, "Room for waste toner: Has room.")
    );
    let (profile, facts) = known().await?;
    assert_eq!(profile.as_deref(), Some("printer"));
    assert_eq!(facts["model"], "Example Laser 4000dn");
    assert_eq!(facts["serial"], "EX0040001");
    let now = said(&lab).await?;
    assert!(now.iter().any(|s| s == "supply_pct Drum: 71"), "{now:#?}");
    assert!(now.iter().any(|s| s == "page_count : 48211"), "{now:#?}");
    assert!(
        !now.iter().any(|s| s.starts_with("memory_pct")),
        "full on purpose"
    );

    // A jam behind an open door.
    let trouble = "1.3.6.1.2.1.25.3.5.1.2.1";
    let bits = V::OctetString(vec![0b0000_1100, 0].into());
    lab.sim.device.set(trouble, Cell::Fixed(bits))?;
    let got = snmp.collect(&spec, LIMIT).await;
    assert_eq!(
        state(&got, "Printer"),
        is(ServiceState::Critical, "A door is open, Paper jam.")
    );

    // A Brother has its own list, with what the standard one does not say.
    let object = V::ObjectIdentifier("1.3.6.1.4.1.2435.2.3.9.1".parse()?);
    lab.sim.device.set("1.3.6.1.2.1.1.2.0", Cell::Fixed(object))?;
    let mut list = vec![0x81, 1, 4, 0, 0, 0, 90];
    list.extend([0x6f, 1, 4, 0, 0, 0x03, 0x20, 0x41, 1, 4, 0, 0, 0x19, 0xc8, 0xff]);
    lab.sim.device.set(
        "1.3.6.1.4.1.2435.2.3.9.4.2.1.5.5.8.0",
        Cell::Fixed(V::OctetString(list.into())),
    )?;
    let snmp = lab.collector();
    let got = snmp.collect(&spec, LIMIT).await;
    assert_eq!(known().await?.0.as_deref(), Some("brother-printer"));
    let (verdict, text) = state(&got, "Black toner").expect("it is read");
    assert_eq!(verdict, Verdict::Service(ServiceState::Warning));
    assert!(text.starts_with("Black toner: 8 %"), "{text}");
    assert!(said(&lab).await?.iter().any(|s| s == "supply_pct Drum: 66"));
    Ok(lab.db.drop_db().await?)
}

/// Optics and power over Ethernet in Broadcom's tables (D7).
#[tokio::test]
async fn an_edgeswitch_tells_of_optics_and_power() -> Result<()> {
    use sentinel_simdevice::Value as V;
    let Some(lab) = Lab::new().await? else {
        return Ok(());
    };
    let set = |oid: &str, v: i32| lab.sim.device.set(oid, Cell::Fixed(V::Integer(v)));
    for (column, v) in [(2, 415), (5, -245), (6, -612)] {
        set(&format!("1.3.6.1.4.1.4413.1.1.43.1.18.1.{column}.2"), v)?;
        // An optic that does not measure.
        set(&format!("1.3.6.1.4.1.4413.1.1.43.1.18.1.{column}.3"), 0)?;
    }
    for (port, status, milliwatts) in [(1, 3, 6_400), (2, 2, 0), (3, 4, 0)] {
        set(&format!("1.3.6.1.2.1.105.1.1.1.6.1.{port}"), status)?;
        set(&format!("1.3.6.1.4.1.4413.1.1.15.1.1.1.2.1.{port}"), milliwatts)?;
    }
    let credential = lab.credential("site", "site-ro").await?;
    let snmp = lab.collector();
    snmp.collect(&lab.spec(&[credential]), LIMIT).await;
    has(
        &port_values(&lab, "0/2").await?,
        &[
            ("port.optic_temp", "41.5"),
            ("port.light_out", "-2.45"),
            ("port.light_in", "-6.12"),
            ("port.poe", "waiting"),
        ],
    );
    has(
        &port_values(&lab, "0/1").await?,
        &[("port.poe", "on"), ("port.poe_power", "6.4")],
    );
    let third = port_values(&lab, "0/3").await?;
    assert!(!third.contains_key("port.light_in"));

    // The check of a port says that its power has a fault.
    let mut conn = lab.db.store.pool().acquire().await?;
    let ports = interfaces::list(&mut conn, lab.host).await?;
    let id = ports.iter().find(|p| p.seen.name == "0/3").map_or(0, |p| p.id);
    drop(conn);
    let spec = watching(&lab, &[credential], id);
    pass(&lab, &snmp, 60).await;
    let got = snmp.collect(&spec, LIMIT).await;
    let said = of(&got, "Interface 0/1");
    assert!(said.contains("its power over Ethernet has a fault"), "{said}");
    Ok(lab.db.drop_db().await?)
}

/// Which kinds of errors a port has, with what only Cisco counts.
#[tokio::test]
async fn a_port_tells_the_kinds_of_its_errors() -> Result<()> {
    use sentinel_simdevice::Value as V;
    let Some(lab) = Lab::with(include_str!("../../sentinel-simdevice/devices/cisco.snmprec")).await? else {
        return Ok(());
    };
    let set = |total: u32, fcs: u32, symbol: u32, runts: i32| -> Result<()> {
        let put = |oid: &str, v: V| lab.sim.device.set(oid, Cell::Fixed(v));
        put("1.3.6.1.2.1.2.2.1.14.2", V::Counter32(total))?;
        put("1.3.6.1.2.1.10.7.2.1.3.2", V::Counter32(fcs))?;
        put("1.3.6.1.2.1.10.7.2.1.13.2", V::Counter32(0))?;
        put("1.3.6.1.2.1.10.7.2.1.18.2", V::Counter32(symbol))?;
        // A plain number, though it only goes up.
        put("1.3.6.1.4.1.9.2.2.1.1.10.2", V::Integer(runts))?;
        Ok(())
    };
    let spec = lab.spec(&[lab.credential("site", "site-ro").await?]);
    let snmp = lab.collector();
    set(1000, 100, 800, 90)?;
    snmp.collect(&spec, LIMIT).await;
    pass(&lab, &snmp, 300).await;
    set(1900, 400, 1100, 240)?;
    snmp.collect(&spec, LIMIT).await;
    let mut conn = lab.db.store.pool().acquire().await?;
    let ports = interfaces::list(&mut conn, lab.host).await?;
    let id = ports.iter().find(|p| p.seen.if_index == 2).map_or(0, |p| p.id);
    let all = device_values::list(&mut conn, lab.host).await?;
    drop(conn);
    // In five minutes.
    let count = |metric: &str| {
        let v = all
            .iter()
            .find(|v| v.metric == metric && v.instance == id.to_string());
        v.and_then(|v| v.value).map(|v| (v * 300.0).round())
    };
    for (metric, n) in [
        ("port.err_crc", Some(300.0)),
        ("port.err_symbol", Some(300.0)),
        ("port.err_short", Some(150.0)),
        ("port.err_other", Some(150.0)),
        ("port.err_long", None),
    ] {
        assert_eq!(count(metric), n, "{metric}");
    }
    Ok(lab.db.drop_db().await?)
}

/// Optics as sensors with limits, and power by part (D7).
#[tokio::test]
async fn a_cisco_switch_tells_of_optics_and_power() -> Result<()> {
    use sentinel_simdevice::Value as V;
    let Some(lab) = Lab::with(include_str!("../../sentinel-simdevice/devices/cisco.snmprec")).await? else {
        return Ok(());
    };
    let set = |oid: &str, v: V| lab.sim.device.set(oid, Cell::Fixed(v));
    let entity = "1.3.6.1.2.1.47.1.1.1.1";
    let sensor = "1.3.6.1.4.1.9.9.91.1.1.1.1";
    let limit = "1.3.6.1.4.1.9.9.91.1.2.1.1";
    // The port, the module in it, and its sensors. The last sensor does not
    // name the port: it is in the module.
    let port = V::ObjectIdentifier("1.3.6.1.2.1.2.2.1.1.25".parse()?);
    set("1.3.6.1.2.1.47.1.3.2.1.2.1060.0", port)?;
    for (n, name, inside, kind, value) in [
        (1061, "SFP-10G-LR", 1060, 0, 0),
        (1062, "GigabitEthernet1/0/25 Receive Power Sensor", 1061, 14, -173),
        (1063, "GigabitEthernet1/0/25 Transmit Power Sensor", 1061, 14, -23),
        (1064, "Module Temperature Sensor", 1061, 8, 312),
    ] {
        set(&format!("{entity}.4.{n}"), V::Integer(inside))?;
        set(&format!("{entity}.7.{n}"), V::from(name))?;
        if kind != 0 {
            for (column, v) in [(1, kind), (2, 9), (3, 1), (4, value), (5, 1)] {
                set(&format!("{sensor}.{column}.{n}"), V::Integer(v))?;
            }
        }
    }
    // Another one, without limits.
    let port = V::ObjectIdentifier("1.3.6.1.2.1.2.2.1.1.26".parse()?);
    set("1.3.6.1.2.1.47.1.3.2.1.2.1070.0", port)?;
    for (n, name, inside) in [
        (1071, "Optic", 1070),
        (1072, "GigabitEthernet1/0/26 Receive Power Sensor", 1071),
    ] {
        set(&format!("{entity}.4.{n}"), V::Integer(inside))?;
        set(&format!("{entity}.7.{n}"), V::from(name))?;
    }
    set(&format!("{entity}.13.1071"), V::from("SFP-10G-LR-S"))?;
    for (column, v) in [(1, 14), (2, 9), (3, 1), (4, -187), (5, 1)] {
        set(&format!("{sensor}.{column}.1072"), V::Integer(v))?;
    }
    // High alarm, high warning, low warning, low alarm.
    for (n, severity, relation, value) in [(1, 20, 4, 10), (2, 10, 4, 5), (3, 10, 2, -141), (4, 20, 2, -161)]
    {
        for (column, v) in [(2, severity), (3, relation), (4, value)] {
            set(&format!("{limit}.{column}.1062.{n}"), V::Integer(v))?;
        }
    }
    set(
        "1.3.6.1.2.1.47.1.3.2.1.2.1005.0",
        V::ObjectIdentifier("1.3.6.1.2.1.2.2.1.1.2".parse()?),
    )?;
    set("1.3.6.1.2.1.105.1.1.1.6.1.9", V::Integer(3))?;
    set("1.3.6.1.4.1.9.9.402.1.2.1.11.1.9", V::Integer(1005))?;
    set("1.3.6.1.4.1.9.9.402.1.2.1.9.1.9", V::Integer(15_400))?;

    let credential = lab.credential("site", "site-ro").await?;
    let snmp = lab.collector();
    snmp.collect(&lab.spec(&[credential]), LIMIT).await;
    let mut conn = lab.db.store.pool().acquire().await?;
    let ports = interfaces::list(&mut conn, lab.host).await?;
    drop(conn);
    let by_number = |n: i64| ports.iter().find(|p| p.seen.if_index == n).expect("a port");
    let optic = by_number(25);
    has(
        &port_values(&lab, &optic.seen.name).await?,
        &[
            ("port.light_in", "-17.3"),
            ("port.light_in_low", "-16.1"),
            ("port.light_in_high", "1"),
            ("port.light_out", "-2.3"),
            ("port.optic_temp", "31.2"),
        ],
    );
    has(
        &port_values(&lab, &by_number(2).seen.name).await?,
        &[("port.poe", "on"), ("port.poe_power", "15.4")],
    );
    let other = port_values(&lab, &by_number(26).seen.name).await?;
    has(
        &other,
        &[("port.light_in", "-18.7"), ("port.light_in_needs", "-14.4")],
    );
    assert!(!other.contains_key("port.light_in_low"), "the device gave none");
    let spec = watching(&lab, &[credential], optic.id);
    pass(&lab, &snmp, 60).await;
    let got = snmp.collect(&spec, LIMIT).await;
    let said = of(&got, "Interface 0/1");
    assert!(
        said.contains("its optic gets too little light (-17.3 dBm, limit -16.1 dBm)"),
        "{said}"
    );
    Ok(lab.db.drop_db().await?)
}

/// Optics and power in the tables of HP and Aruba (D7).
#[tokio::test]
async fn an_hp_switch_tells_of_optics_and_power() -> Result<()> {
    use sentinel_simdevice::Value as V;
    let Some(lab) = Lab::new().await? else {
        return Ok(());
    };
    let set = |oid: &str, v: i32| lab.sim.device.set(oid, Cell::Fixed(V::Integer(v)));
    let hp = V::ObjectIdentifier("1.3.6.1.4.1.11.2.3.7.11.181".parse()?);
    lab.sim.device.set("1.3.6.1.2.1.1.2.0", Cell::Fixed(hp))?;
    for (column, v) in [
        (11, 38_500),
        (14, -2_100),
        (15, -99_999_999),
        (18, 75_000),
        (19, -5_000),
        (34, 15_849),
        (35, 158),
    ] {
        set(&format!("1.3.6.1.4.1.11.2.14.11.5.1.82.1.1.1.1.{column}.4"), v)?;
    }
    set("1.3.6.1.2.1.105.1.1.1.6.1.5", 3)?;
    set("1.3.6.1.4.1.11.2.14.11.1.9.1.1.1.8.1.5", 3_200)?;
    let credential = lab.credential("site", "site-ro").await?;
    lab.collector().collect(&lab.spec(&[credential]), LIMIT).await;
    has(
        &port_values(&lab, "0/4").await?,
        &[
            ("port.light_in", "-40"),
            ("port.light_in_low", "-18.01"),
            ("port.light_in_high", "2"),
            ("port.light_out", "-2.1"),
            ("port.optic_temp", "38.5"),
            ("port.optic_temp_high", "75"),
        ],
    );
    has(
        &port_values(&lab, "0/5").await?,
        &[("port.poe", "on"), ("port.poe_power", "3.2")],
    );
    Ok(lab.db.drop_db().await?)
}

/// An EdgeSwitch without the standard PoE table, only with the watts in its
/// maker's.
#[tokio::test]
async fn a_switch_tells_only_the_watts() -> Result<()> {
    use sentinel_simdevice::Value as V;
    let Some(lab) = Lab::new().await? else {
        return Ok(());
    };
    for (port, milliwatts) in [(5, 6_400), (6, 0)] {
        let oid = format!("1.3.6.1.4.1.4413.1.1.15.1.1.1.2.1.{port}");
        lab.sim.device.set(&oid, Cell::Fixed(V::Integer(milliwatts)))?;
    }
    let credential = lab.credential("site", "site-ro").await?;
    lab.collector().collect(&lab.spec(&[credential]), LIMIT).await;
    has(
        &port_values(&lab, "0/5").await?,
        &[("port.poe", "on"), ("port.poe_power", "6.4")],
    );
    let idle = port_values(&lab, "0/6").await?;
    has(&idle, &[("port.poe_power", "0")]);
    assert!(
        !idle.iter().any(|v| format!("{v:?}").contains("port.poe\"")),
        "{idle:?}"
    );
    Ok(lab.db.drop_db().await?)
}

/// Parts come, go and are replaced, each with its date (C5).
#[tokio::test]
async fn parts_are_kept_with_every_change() -> Result<()> {
    use sentinel_simdevice::Value as V;
    let recording = include_str!("../../sentinel-simdevice/devices/cisco.snmprec");
    let Some(lab) = Lab::with(recording).await? else {
        return Ok(());
    };
    let sim = &lab.sim.device;
    let entity = |column: u32, n: u32| format!("1.3.6.1.2.1.47.1.1.1.1.{column}.{n}");
    let part = |n: u32, class: i32, name: &str, model: &str, serial: &str| -> Result<()> {
        sim.set(&entity(5, n), Cell::Fixed(V::Integer(class)))?;
        for (column, text) in [(7, name), (13, model), (11, serial)] {
            sim.set(&entity(column, n), Cell::Fixed(V::from(text)))?;
        }
        Ok(())
    };
    part(1030, 6, "Switch 1 - Power Supply A", "PWR-EX-350", "SIMPSU1")?;
    part(1040, 9, "Te1/0/25", "SFP-10G-SR", "SIMOPT1")?;
    let spec = lab.spec(&[lab.credential("site", "site-ro").await?]);
    let looked = async || -> Result<Vec<String>> {
        assert!(lab.collector().collect(&spec, LIMIT).await.ok);
        let mut conn = lab.db.store.pool().acquire().await?;
        let mut told: Vec<String> = host_inventory::changes(&mut conn, lab.host, 50)
            .await?
            .into_iter()
            .map(|c| {
                let side = |s: Option<String>| s.unwrap_or_else(|| "-".to_owned());
                format!("{} {}: {} > {}", c.item, c.field, side(c.before), side(c.after))
            })
            .collect();
        told.sort();
        Ok(told)
    };
    assert!(looked().await?.is_empty(), "the first look is no change");
    let mut conn = lab.db.store.pool().acquire().await?;
    let parts = host_inventory::list(&mut conn, lab.host).await?;
    let kinds: Vec<(&str, Option<&str>)> = parts
        .iter()
        .map(|p| (p.item.as_str(), p.facts.get("kind").map(String::as_str)))
        .collect();
    assert_eq!(
        kinds,
        [
            ("Switch 1 - Power Supply A", Some("power_supply")),
            ("Te1/0/25", Some("optic")),
            (ITSELF, None),
        ]
    );

    let take_out = |n: u32| {
        sim.change(|t| {
            for column in [5, 7, 11, 13] {
                if let Ok(o) = entity(column, n).parse() {
                    t.remove(&o);
                }
            }
        });
    };
    // Another supply in the same place, and the optic is taken out.
    part(1030, 6, "Switch 1 - Power Supply A", "PWR-EX-350", "SIMPSU2")?;
    take_out(1040);
    let told = [
        "Switch 1 - Power Supply A serial: SIMPSU1 > SIMPSU2",
        "Te1/0/25 : SFP-10G-SR > -",
    ];
    assert_eq!(looked().await?, told);
    // Right after a restart not everything is there yet: that is no change.
    sim.restart();
    take_out(1030);
    assert_eq!(looked().await?, told);
    let parts = host_inventory::list(&mut conn, lab.host).await?;
    assert_eq!(parts.iter().filter(|p| p.gone_at.is_some()).count(), 1);
    drop(conn);
    Ok(lab.db.drop_db().await?)
}

#[tokio::test]
async fn single_values_are_checked() -> Result<()> {
    let Some(lab) = Lab::new().await? else {
        return Ok(());
    };
    let id = lab.credential("Switches", "site-ro").await?;
    let mut spec = lab.spec(&[id]);
    let device = spec.device.as_mut().and_then(Arc::get_mut).expect("a device");
    let descr = "1.3.6.1.2.1.1.1.0";
    device.checks = [
        (
            "Says EdgeSwitch",
            json!({"oid": descr, "expect": "edgeswitch", "any_case": true}),
        ),
        ("Says other", json!({"oid": descr, "expect": "Something else"})),
        // Without the 0 at the end, as many write it.
        ("Up for a while", json!({"oid": "1.3.6.1.2.1.1.3", "warn_low": 1})),
        ("Not there", json!({"oid": "1.3.6.1.4.1.9999.1.0"})),
        (ANSWERS_NAME, json!({"part": "answers"})),
    ]
    .into_iter()
    .map(|(name, mut params)| {
        if params.get("part").is_none() {
            params["part"] = json!("value");
        }
        DeviceCheck {
            name: name.to_owned(),
            params,
            levels: Default::default(),
        }
    })
    .collect();
    let got = lab.collector().collect(&spec, LIMIT).await;
    let verdict = |name: &str| {
        got.results
            .iter()
            .find(|r| r.service == name)
            .map(|r| r.verdict)
            .expect("a result")
    };
    let is = Verdict::Service;
    assert_eq!(
        verdict("Says EdgeSwitch"),
        is(ServiceState::Ok),
        "{}",
        of(&got, "Says EdgeSwitch")
    );
    assert_eq!(verdict("Says other"), is(ServiceState::Critical));
    assert_eq!(
        verdict("Up for a while"),
        is(ServiceState::Ok),
        "{}",
        of(&got, "Up for a while")
    );
    assert_eq!(verdict("Not there"), is(ServiceState::Unknown));
    assert_eq!(
        of(&got, "Not there"),
        "The device has no value at 1.3.6.1.4.1.9999.1.0."
    );
    Ok(lab.db.drop_db().await?)
}

/// What is written to the log.
#[derive(Clone, Default)]
struct Log(Arc<std::sync::Mutex<Vec<u8>>>);

impl Log {
    /// What was written since the last time.
    fn take(&self) -> String {
        let mut all = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        String::from_utf8_lossy(&std::mem::take(&mut *all)).into_owned()
    }
}

impl std::io::Write for Log {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// A device may say anything. What it says is kept as far as it makes sense,
/// and never costs a whole poll, the database or other devices.
#[tokio::test]
async fn nonsense_is_survived() -> Result<()> {
    use sentinel_simdevice::nonsense::{Dice, rounds, spoil};
    const DEVICES: [&str; 7] = [
        SWITCH,
        UPS,
        GATEWAY,
        UNIFI,
        include_str!("../../sentinel-simdevice/devices/cisco.snmprec"),
        include_str!("../../sentinel-simdevice/devices/printer.snmprec"),
        include_str!("../../sentinel-simdevice/devices/radio.snmprec"),
    ];
    // Its name, number and uptime stay, or it would not be read any further.
    let system: &[u32] = &[1, 3, 6, 1, 2, 1, 1];
    let Some(lab) = Lab::new().await? else {
        return Ok(());
    };
    let log = Log::default();
    let to = log.clone();
    let _heard = tracing::subscriber::set_default(
        tracing_subscriber::fmt()
            .with_max_level(tracing::Level::WARN)
            .with_ansi(false)
            .with_writer(move || to.clone())
            .finish(),
    );
    let spec = lab.spec(&[lab.credential("site", "site-ro").await?]);
    tracing::warn!("this is heard");
    assert!(log.take().contains("this is heard"));
    let mut kept = 0;
    for seed in 0..rounds(21) {
        let mut dice = Dice::new(seed);
        let good = Device::from_text(DEVICES[usize::try_from(seed)? % DEVICES.len()])?;
        let mut tree = sentinel_simdevice::Tree::new();
        good.change(|t| tree = t.clone());
        let mut bad = tree.clone();
        let share = [2, 5, 20][dice.below(3)];
        spoil(&mut bad, &mut dice, share);
        for (oid, cell) in &tree {
            if oid.arcs().starts_with(system) {
                bad.insert(oid.clone(), cell.clone());
            }
        }
        lab.sim.device.change(|t| *t = bad.clone());
        // Another start, so that it is looked at anew.
        let snmp = lab.collector();
        for _ in 0..2 {
            let got = snmp.collect(&spec, LIMIT).await;
            assert!(got.ok, "round {seed}: {got:?}");
            let said = log.take();
            assert!(said.is_empty(), "round {seed}: {said}");
            // Then other nonsense, with counters that jump.
            spoil(&mut bad, &mut dice, 30);
            lab.sim.device.change(|t| {
                for (oid, cell) in &bad {
                    if !oid.arcs().starts_with(system) {
                        t.insert(oid.clone(), cell.clone());
                    }
                }
            });
            pass(&lab, &snmp, 300).await;
        }
        let mut conn = lab.db.store.pool().acquire().await?;
        kept += device_values::list(&mut conn, lab.host).await?.len();
    }
    // What does make sense is not lost over the rest.
    assert!(kept > 1_000, "{kept}");
    Ok(lab.db.drop_db().await?)
}
