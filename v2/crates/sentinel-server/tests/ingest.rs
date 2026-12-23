//! The ingest pipeline and the problems table (task D3), against a test
//! database (they skip without one; see `scripts/test-db.sh`).
//!
//! Issues covered: #24 (one open problem per check, repeats counted), #30
//! (pausing or disabling closes problems and drops results), #33 (editing a
//! host's settings does not reset its checks), #34 (host checks open
//! problems in the same table as services).

use anyhow::{Result, anyhow};
use sentinel_server::access::Scope;
use sentinel_server::hosts::{CheckMode, HostInput, HostState as Watch, Hosts};
use sentinel_server::ingest::{CheckResult, Ingest, IngestConfig, Judge, Measured, Skipped, Verdict};
use sentinel_state::{HostState, ServiceState};
use sentinel_store::audit::{Actor, Origin};
use sentinel_store::hosts::{self, HostFields};
use sentinel_store::metrics::{self, Kind, SeriesKey};
use sentinel_store::problems::{self, ProblemKey};
use sentinel_store::testing::TestDb;
use serde_json::{Value, json};

const T0: i64 = 1_797_000_000;

async fn host(db: &TestDb, name: &str, check_mode: &str) -> Result<i64> {
    let mut conn = db.store.pool().acquire().await?;
    let links = json!([]);
    Ok(hosts::insert(
        &mut conn,
        1,
        &HostFields {
            kind: "device",
            name,
            dns_name: None,
            address: Some("10.20.0.10/32".parse()?),
            addresses: &[],
            check_mode,
            check_port: None,
            check_target: "address",
            notes: "",
            links: &links,
        },
    )
    .await?)
}

async fn add_service(db: &TestDb, host_id: i64, name: &str, kind: &str, params: Value) -> Result<i64> {
    let mut conn = db.store.pool().acquire().await?;
    Ok(sentinel_store::services::insert(&mut conn, host_id, name, kind, &params).await?)
}

fn service(host_id: i64, service: &str, at: i64, state: ServiceState, output: &str) -> CheckResult {
    CheckResult {
        host_id,
        service: service.to_owned(),
        at,
        verdict: Verdict::Service(state),
        output: output.to_owned(),
        values: vec![],
        passive: false,
    }
}

fn host_check(host_id: i64, at: i64, state: HostState) -> CheckResult {
    CheckResult {
        host_id,
        service: String::new(),
        at,
        verdict: Verdict::Host(state),
        output: format!("{state:?}"),
        values: vec![],
        passive: false,
    }
}

async fn judge(j: &mut Judge, db: &TestDb, r: &CheckResult) -> Result<Vec<String>> {
    j.result(&db.store, r)
        .await?
        .map_err(|why| anyhow!("skipped: {why:?}"))
}

async fn open(db: &TestDb, host_id: Option<i64>) -> Result<Vec<problems::Problem>> {
    let mut conn = db.store.pool().acquire().await?;
    Ok(problems::list_open(&mut conn, host_id).await?)
}

async fn status(db: &TestDb, host_id: i64, svc: &str) -> Result<Option<Value>> {
    let mut conn = db.store.pool().acquire().await?;
    Ok(problems::status(&mut conn, host_id, svc).await?)
}

fn actor() -> Actor {
    Actor::system("test")
}

#[tokio::test]
async fn a_problem_opens_only_when_the_state_is_hard() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let web = host(&db, "web-01", "icmp").await?;
    let mut j = Judge::default();
    judge(&mut j, &db, &service(web, "HTTP", T0, ServiceState::Ok, "200 OK")).await?;
    // Default: 3 attempts. Two failures are soft, the third is hard.
    for n in 1..=2 {
        let events = judge(
            &mut j,
            &db,
            &service(web, "HTTP", T0 + 60 * n, ServiceState::Critical, "timed out"),
        )
        .await?;
        assert!(
            !events.contains(&"problem_opened".to_owned()),
            "attempt {n}: {events:?}"
        );
        assert!(open(&db, Some(web)).await?.is_empty());
    }
    let events = judge(
        &mut j,
        &db,
        &service(web, "HTTP", T0 + 180, ServiceState::Critical, "timed out"),
    )
    .await?;
    assert!(events.contains(&"problem_opened".to_owned()), "{events:?}");
    let now = open(&db, Some(web)).await?;
    assert_eq!(now.len(), 1);
    assert_eq!(
        (now[0].service.as_str(), now[0].severity.as_str()),
        ("HTTP", "high")
    );
    assert_eq!(now[0].opened_at, T0 + 180);
    let stored = status(&db, web, "HTTP")
        .await?
        .ok_or_else(|| anyhow!("no status"))?;
    assert_eq!(stored["state"], "CRITICAL");
    assert_eq!(stored["state_type"], "hard");

    // Recovery closes it.
    judge(
        &mut j,
        &db,
        &service(web, "HTTP", T0 + 240, ServiceState::Ok, "200 OK"),
    )
    .await?;
    assert!(open(&db, Some(web)).await?.is_empty());

    // A host set to one attempt opens at the first failure (the person's
    // own setting, read from the inherited settings).
    let db_host = host(&db, "db-01", "icmp").await?;
    Hosts::new(db.store.clone())
        .set_setting(
            &Scope::All,
            db_host,
            "check.max_attempts",
            &json!(1),
            &actor(),
            &Origin::default(),
        )
        .await?;
    let mut j = Judge::default();
    judge(
        &mut j,
        &db,
        &service(db_host, "Disk", T0, ServiceState::Ok, "40%"),
    )
    .await?;
    judge(
        &mut j,
        &db,
        &service(db_host, "Disk", T0 + 60, ServiceState::Warning, "85%"),
    )
    .await?;
    let now = open(&db, Some(db_host)).await?;
    assert_eq!(now.len(), 1);
    assert_eq!(now[0].severity, "warning");
    db.drop_db().await?;
    Ok(())
}

#[tokio::test]
async fn one_open_problem_per_check_and_repeats_are_counted() -> Result<()> {
    // #24
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let h = host(&db, "core-sw-01", "icmp").await?;
    let key = ProblemKey {
        host_id: h,
        service: "Uplink",
        trigger: "",
    };
    let mut conn = db.store.pool().acquire().await?;
    let (first, new) = problems::open(&mut conn, &key, "high", "down", T0, false, false).await?;
    assert!(new);
    let (again, new) = problems::open(&mut conn, &key, "high", "still down", T0 + 60, false, false).await?;
    assert!(!new);
    assert_eq!(first, again, "the same problem, not a second one");
    let p = problems::open_for(&mut conn, &key)
        .await?
        .ok_or_else(|| anyhow!("none"))?;
    assert_eq!(p.times_fired, 2);
    assert_eq!(p.opened_at, T0, "keeps when it started");
    assert_eq!(p.output, "still down");

    // The index refuses a second open row written by hand.
    let dup = sqlx::query(
        "INSERT INTO problems (host_id, service, severity, output, opened_at, last_change_at)
         VALUES ($1, 'Uplink', 'high', 'x', now(), now())",
    )
    .bind(h)
    .execute(&mut *conn)
    .await;
    assert!(dup.is_err());

    // Once closed, the next failure is a new problem.
    assert!(problems::close(&mut conn, &key, T0 + 120, "back up").await?);
    let (third, new) = problems::open(&mut conn, &key, "high", "down again", T0 + 300, false, false).await?;
    assert!(new);
    assert_ne!(third, first);
    drop(conn);
    db.drop_db().await?;
    Ok(())
}

#[tokio::test]
async fn pausing_or_disabling_closes_problems_and_drops_results() -> Result<()> {
    // #30
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let h = host(&db, "fs-01", "icmp").await?;
    let hosts = Hosts::new(db.store.clone());
    hosts
        .set_setting(
            &Scope::All,
            h,
            "check.max_attempts",
            &json!(1),
            &actor(),
            &Origin::default(),
        )
        .await?;
    let mut j = Judge::default();
    judge(
        &mut j,
        &db,
        &service(h, "Disk", T0, ServiceState::Critical, "98%"),
    )
    .await?;
    judge(&mut j, &db, &host_check(h, T0, HostState::Up)).await?;
    assert_eq!(open(&db, Some(h)).await?.len(), 1);

    hosts
        .set_state(
            &Scope::All,
            h,
            Watch::Paused,
            "disk swap",
            &actor(),
            &Origin::default(),
        )
        .await?;
    assert!(open(&db, Some(h)).await?.is_empty());
    let closed: (String,) = sqlx::query_as("SELECT close_note FROM problems WHERE host_id = $1")
        .bind(h)
        .fetch_one(db.store.pool())
        .await?;
    assert_eq!(closed.0, "Host paused: disk swap");
    assert!(status(&db, h, "Disk").await?.is_none(), "results dropped");
    assert!(status(&db, h, "").await?.is_none());

    // Results for a paused host are skipped.
    let skipped = j
        .result(
            &db.store,
            &service(h, "Disk", T0 + 60, ServiceState::Critical, "98%"),
        )
        .await?;
    assert_eq!(skipped, Err(Skipped::NotEnabled));
    assert!(status(&db, h, "Disk").await?.is_none());

    // Enabled again: checks start fresh.
    hosts
        .set_state(&Scope::All, h, Watch::Enabled, "", &actor(), &Origin::default())
        .await?;
    judge(
        &mut j,
        &db,
        &service(h, "Disk", T0 + 120, ServiceState::Ok, "40%"),
    )
    .await?;
    assert_eq!(
        status(&db, h, "Disk").await?.ok_or_else(|| anyhow!("none"))?["state"],
        "OK"
    );

    // Disabling does the same, with its own note.
    judge(
        &mut j,
        &db,
        &service(h, "Disk", T0 + 180, ServiceState::Critical, "99%"),
    )
    .await?;
    assert_eq!(open(&db, Some(h)).await?.len(), 1);
    hosts
        .set_state(&Scope::All, h, Watch::Disabled, "", &actor(), &Origin::default())
        .await?;
    assert!(open(&db, Some(h)).await?.is_empty());
    let notes: Vec<(String,)> =
        sqlx::query_as("SELECT close_note FROM problems WHERE host_id = $1 ORDER BY id")
            .bind(h)
            .fetch_all(db.store.pool())
            .await?;
    assert_eq!(notes.last().map(|n| n.0.as_str()), Some("Host disabled"));
    db.drop_db().await?;
    Ok(())
}

#[tokio::test]
async fn editing_a_host_does_not_reset_its_checks() -> Result<()> {
    // #33
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let h = host(&db, "app-01", "icmp").await?;
    let hosts = Hosts::new(db.store.clone());
    hosts
        .set_setting(
            &Scope::All,
            h,
            "check.max_attempts",
            &json!(1),
            &actor(),
            &Origin::default(),
        )
        .await?;
    let mut j = Judge::default();
    judge(&mut j, &db, &service(h, "CPU", T0, ServiceState::Warning, "91%")).await?;
    let before = status(&db, h, "CPU").await?;
    let problem = open(&db, Some(h)).await?;
    assert_eq!(problem.len(), 1);

    hosts
        .set_setting(
            &Scope::All,
            h,
            "check.interval_seconds",
            &json!(30),
            &actor(),
            &Origin::default(),
        )
        .await?;
    let mut conn = db.store.pool().acquire().await?;
    let links = json!([]);
    hosts::update(
        &mut conn,
        h,
        &HostFields {
            kind: "device",
            name: "app-01",
            dns_name: Some("app-01.example.org"),
            address: Some("10.20.0.11/32".parse()?),
            addresses: &[],
            check_mode: "icmp",
            check_port: None,
            check_target: "address",
            notes: "moved",
            links: &links,
        },
    )
    .await?;
    drop(conn);
    assert_eq!(status(&db, h, "CPU").await?, before);
    assert_eq!(open(&db, Some(h)).await?, problem);
    db.drop_db().await?;
    Ok(())
}

#[tokio::test]
async fn host_checks_open_problems_in_the_same_table() -> Result<()> {
    // #34
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let h = host(&db, "srv-01", "agent").await?;
    let mut j = Judge::default();
    judge(&mut j, &db, &host_check(h, T0, HostState::Up)).await?;
    judge(&mut j, &db, &service(h, "Memory", T0, ServiceState::Ok, "50%")).await?;
    for n in 1..=3 {
        judge(&mut j, &db, &host_check(h, T0 + 60 * n, HostState::Down)).await?;
    }
    let now = open(&db, None).await?;
    assert_eq!(now.len(), 1);
    assert_eq!((now[0].host_id, now[0].service.as_str()), (h, ""));
    assert_eq!(now[0].severity, "high");

    // A host verdict for a service (or the other way round) is refused.
    let wrong = CheckResult {
        verdict: Verdict::Host(HostState::Down),
        ..service(h, "Memory", T0 + 300, ServiceState::Ok, "")
    };
    assert_eq!(j.result(&db.store, &wrong).await?, Err(Skipped::Mismatch));
    db.drop_db().await?;
    Ok(())
}

#[tokio::test]
async fn quiet_checks_go_unknown_and_agent_hosts_go_down() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let pinged = host(&db, "ping-01", "icmp").await?;
    let agent = host(&db, "agent-01", "agent").await?;
    let mut j = Judge::default();
    for h in [pinged, agent] {
        add_service(&db, h, "Load", "tcp", json!({"port": 22})).await?;
        judge(&mut j, &db, &host_check(h, T0, HostState::Up)).await?;
        judge(&mut j, &db, &service(h, "Load", T0, ServiceState::Ok, "0.4")).await?;
    }
    // A result for a check that is not (or no longer) a service is left alone.
    judge(&mut j, &db, &service(pinged, "Gone", T0, ServiceState::Ok, "")).await?;
    // Fresh: nothing to do.
    assert_eq!(j.sweep_stale(&db.store, T0 + 60).await?, 0);
    // Three intervals of silence: both services and the agent's heartbeat;
    // the pinged host's own check is the scheduler's business. The silence
    // is the confirmation: HARD at once, with a problem.
    assert_eq!(j.sweep_stale(&db.store, T0 + 181).await?, 3);
    for h in [pinged, agent] {
        let s = status(&db, h, "Load").await?.ok_or_else(|| anyhow!("none"))?;
        assert_eq!(
            (s["state"].as_str(), s["state_type"].as_str()),
            (Some("UNKNOWN"), Some("hard")),
            "{s}"
        );
    }
    let agent_status = status(&db, agent, "").await?.ok_or_else(|| anyhow!("none"))?;
    assert_eq!(
        (
            agent_status["state"].as_str(),
            agent_status["state_type"].as_str()
        ),
        (Some("DOWN"), Some("hard"))
    );
    assert_eq!(
        status(&db, pinged, "").await?.ok_or_else(|| anyhow!("none"))?["state"],
        "UP"
    );
    assert_eq!(
        open(&db, Some(agent)).await?.len(),
        2,
        "agent down and its Load unknown"
    );
    assert_eq!(
        status(&db, pinged, "Gone")
            .await?
            .ok_or_else(|| anyhow!("none"))?["state"],
        "OK"
    );
    db.drop_db().await?;
    Ok(())
}

#[tokio::test]
async fn domain_checks_go_stale_by_their_own_interval() -> Result<()> {
    // A domain check runs at most every 12 h, so 3 minutes of quiet is
    // normal; 3 x 12 h is not.
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let h = host(&db, "web-01", "icmp").await?;
    add_service(&db, h, "Domain", "domain", json!({"domain": "example.org"})).await?;
    let mut j = Judge::default();
    judge(&mut j, &db, &service(h, "Domain", T0, ServiceState::Ok, "OK")).await?;
    assert_eq!(j.sweep_stale(&db.store, T0 + 181).await?, 0);
    assert_eq!(j.sweep_stale(&db.store, T0 + 3 * 43_200 - 1).await?, 0);
    assert!(open(&db, Some(h)).await?.is_empty());
    assert_eq!(j.sweep_stale(&db.store, T0 + 3 * 43_200).await?, 1);
    let s = status(&db, h, "Domain").await?.ok_or_else(|| anyhow!("none"))?;
    assert_eq!(s["state"], "UNKNOWN");
    db.drop_db().await?;
    Ok(())
}

#[tokio::test]
async fn late_pushes_go_critical_after_period_and_grace() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let h = host(&db, "backup-01", "icmp").await?;
    let id = add_service(
        &db,
        h,
        "Nightly backup",
        "push",
        json!({"period_seconds": 3600, "grace_seconds": 600}),
    )
    .await?;
    let mut j = Judge::default();
    // Never pinged: PENDING, not late.
    assert_eq!(j.sweep_stale(&db.store, T0 + 100_000).await?, 0);
    let mut conn = db.store.pool().acquire().await?;
    sentinel_store::services::push_seen(&mut conn, id, T0).await?;
    drop(conn);
    let mut ping = service(h, "Nightly backup", T0, ServiceState::Ok, "OK: Ping received.");
    ping.passive = true;
    judge(&mut j, &db, &ping).await?;
    // Past the period, inside the grace: fine. Past both: CRITICAL, hard.
    assert_eq!(j.sweep_stale(&db.store, T0 + 4_000).await?, 0);
    assert_eq!(j.sweep_stale(&db.store, T0 + 4_200).await?, 1);
    let s = status(&db, h, "Nightly backup")
        .await?
        .ok_or_else(|| anyhow!("none"))?;
    assert_eq!(
        (s["state"].as_str(), s["state_type"].as_str()),
        (Some("CRITICAL"), Some("hard")),
        "{s}"
    );
    assert!(
        s["output"]
            .as_str()
            .is_some_and(|o| o.starts_with("CRITICAL: No ping for 1 h 10 min")),
        "{s}"
    );
    assert_eq!(open(&db, Some(h)).await?.len(), 1);
    // Not again until another period and grace have passed.
    assert_eq!(j.sweep_stale(&db.store, T0 + 4_300).await?, 0);
    // A ping (even a bad one) is HARD at once and recovers on OK.
    let mut bad = service(
        h,
        "Nightly backup",
        T0 + 5_000,
        ServiceState::Warning,
        "WARNING: slow.",
    );
    bad.passive = true;
    judge(&mut j, &db, &bad).await?;
    let s = status(&db, h, "Nightly backup")
        .await?
        .ok_or_else(|| anyhow!("none"))?;
    assert_eq!(
        (s["state"].as_str(), s["state_type"].as_str()),
        (Some("WARNING"), Some("hard")),
        "{s}"
    );
    let mut good = service(h, "Nightly backup", T0 + 6_000, ServiceState::Ok, "OK.");
    good.passive = true;
    judge(&mut j, &db, &good).await?;
    assert!(open(&db, Some(h)).await?.is_empty());
    db.drop_db().await?;
    Ok(())
}

#[tokio::test]
async fn the_pipeline_writes_values_and_keeps_the_latest() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let h = host(&db, "rtr-01", "icmp").await?;
    let paused = host(&db, "rtr-02", "icmp").await?;
    Hosts::new(db.store.clone())
        .set_state(
            &Scope::All,
            paused,
            Watch::Paused,
            "",
            &actor(),
            &Origin::default(),
        )
        .await?;
    let ingest = Ingest::start(db.store.clone(), IngestConfig::default());
    let measured = |metric: &str, value: Option<f64>, text: Option<&str>| Measured {
        metric: metric.to_owned(),
        instance: String::new(),
        kind: if text.is_some() { Kind::Text } else { Kind::Gauge },
        unit: String::new(),
        value,
        text: text.map(str::to_owned),
    };
    for n in 0..10 {
        let mut r = service(h, "Ping", T0 + 60 * n, ServiceState::Ok, "ok");
        r.values = vec![
            measured("rtt_avg", Some(1.5 + n as f64), None),
            measured("note", None, Some("says \"hi\", then\nleaves")),
        ];
        ingest.submit_wait(r).await?;
    }
    let mut r = service(paused, "Ping", T0, ServiceState::Ok, "ok");
    r.values = vec![measured("rtt_avg", Some(9.0), None)];
    ingest.submit_wait(r).await?;
    ingest.flush().await;

    let stats = ingest.stats();
    assert_eq!(stats.accepted, 11);
    assert_eq!(stats.judged, 10, "the paused host's result is dropped");
    assert_eq!(stats.points_written, 20);
    assert_eq!(stats.errors, 0);

    let mut conn = db.store.pool().acquire().await?;
    let key = |metric, kind| SeriesKey {
        host_id: h,
        service: "Ping",
        metric,
        instance: "",
        kind,
        unit: "",
    };
    let rtt = metrics::series(&mut conn, &key("rtt_avg", Kind::Gauge)).await?;
    let note = metrics::series(&mut conn, &key("note", Kind::Text)).await?;
    assert_eq!(
        metrics::latest(&mut conn, rtt).await?,
        Some((T0 + 540, Some(10.5), None))
    );
    assert_eq!(
        metrics::latest(&mut conn, note).await?,
        Some((T0 + 540, None, Some("says \"hi\", then\nleaves".to_owned())))
    );
    let latest = ingest.latest(rtt).ok_or_else(|| anyhow!("no latest"))?;
    assert_eq!((latest.at, latest.value), (T0 + 540, Some(10.5)));
    let paused_rows: (i64,) = sqlx::query_as(
        "SELECT count(*) FROM metrics m JOIN series s ON s.id = m.series_id WHERE s.host_id = $1",
    )
    .bind(paused)
    .fetch_one(&mut *conn)
    .await?;
    assert_eq!(paused_rows.0, 0);
    drop(conn);
    db.drop_db().await?;
    Ok(())
}

#[tokio::test]
async fn a_full_queue_refuses_and_counts() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let h = host(&db, "edge-01", "icmp").await?;
    let ingest = Ingest::start(
        db.store.clone(),
        IngestConfig {
            capacity: 1,
            ..IngestConfig::default()
        },
    );
    // The test runtime has one thread: the worker cannot take anything
    // until this task waits, so the second result finds the queue full.
    assert!(
        ingest
            .submit(service(h, "Ping", T0, ServiceState::Ok, "ok"))
            .is_ok()
    );
    assert!(
        ingest
            .submit(service(h, "Ping", T0 + 60, ServiceState::Ok, "ok"))
            .is_err()
    );
    let stats = ingest.stats();
    assert_eq!((stats.accepted, stats.refused, stats.queued), (1, 1, 1));
    ingest.flush().await;
    assert_eq!(ingest.stats().judged, 1);
    db.drop_db().await?;
    Ok(())
}

#[tokio::test]
async fn taking_the_host_check_away_leaves_no_old_error() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let h = host(&db, "www", "icmp").await?;
    let mut j = Judge::default();
    judge(&mut j, &db, &host_check(h, T0, HostState::Up)).await?;
    for n in 1..=3 {
        judge(&mut j, &db, &host_check(h, T0 + 60 * n, HostState::Down)).await?;
        judge(
            &mut j,
            &db,
            &service(h, "HTTP", T0 + 60 * n, ServiceState::Critical, "refused"),
        )
        .await?;
    }
    assert_eq!(open(&db, Some(h)).await?.len(), 2);
    let changes = "SELECT count(*) FROM state_changes WHERE host_id = $1 AND service = ''";
    let past: i64 = sqlx::query_scalar(changes)
        .bind(h)
        .fetch_one(db.store.pool())
        .await?;
    assert!(past > 0);

    let hosts = Hosts::new(db.store.clone());
    let set = async |mode: CheckMode| -> Result<()> {
        let input = HostInput {
            name: "www".to_owned(),
            address: Some("10.20.0.10".to_owned()),
            check_mode: mode,
            ..HostInput::default()
        };
        hosts
            .update(&Scope::All, h, &input, &actor(), &Origin::default())
            .await?;
        Ok(())
    };
    set(CheckMode::None).await?;
    assert!(status(&db, h, "").await?.is_none());
    assert!(status(&db, h, "HTTP").await?.is_some(), "services keep theirs");
    let left = open(&db, Some(h)).await?;
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].service, "HTTP");
    let note: String =
        sqlx::query_scalar("SELECT close_note FROM problems WHERE host_id = $1 AND service = ''")
            .bind(h)
            .fetch_one(db.store.pool())
            .await?;
    assert_eq!(note, "Host check removed");
    let kept: i64 = sqlx::query_scalar(changes)
        .bind(h)
        .fetch_one(db.store.pool())
        .await?;
    assert_eq!(kept, past, "the past stays");

    // A check that was still running does not bring it back.
    let late = j
        .result(&db.store, &host_check(h, T0 + 240, HostState::Down))
        .await?;
    assert_eq!(late, Err(Skipped::NoHostCheck));
    assert!(status(&db, h, "").await?.is_none());

    // With a host check again it starts fresh.
    set(CheckMode::Icmp).await?;
    judge(&mut j, &db, &host_check(h, T0 + 300, HostState::Up)).await?;
    assert_eq!(
        status(&db, h, "").await?.ok_or_else(|| anyhow!("none"))?["state"],
        "UP"
    );
    db.drop_db().await?;
    Ok(())
}
