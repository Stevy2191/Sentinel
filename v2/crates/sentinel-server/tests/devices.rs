//! Reading devices over SNMP (phase 3, B3), against a test database (they
//! skip without one; see `scripts/test-db.sh`) and simulated devices.

use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use sentinel_server::credentials::{self, CredentialInput};
use sentinel_server::devices::{ANSWERS_NAME, SnmpCollector};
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
use sentinel_store::hosts::{self, HostFields};
use sentinel_store::testing::TestDb;
use sentinel_store::{problems, services};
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
    let before = lab.sim.device.requests();
    assert!(lab.collector().collect(&spec, LIMIT).await.ok);
    assert_eq!(lab.sim.device.requests(), before + 1);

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
