//! The check scheduler (task D4; #25) against a test database, with fake
//! probes (they skip without a database; see `scripts/test-db.sh`). The
//! timing rules themselves are unit-tested in `src/scheduler.rs`.

use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use anyhow::{Result, anyhow};
use sentinel_server::access::Scope;
use sentinel_server::hosts::{HostState as Watch, Hosts};
use sentinel_server::ingest::{Ingest, IngestConfig};
use sentinel_server::scheduler::{
    CheckId, CheckSpec, Probe, ProbeFuture, ProbeKind, ProbeOutput, Probes, Scheduler, SchedulerConfig,
};
use sentinel_server::secrets::{KeyRing, SecretKey};
use sentinel_server::settings::{SettingDef, Settings};
use sentinel_state::ServiceState;
use sentinel_store::audit::{Actor, Origin};
use sentinel_store::hosts::{self, HostFields};
use sentinel_store::problems;
use sentinel_store::services;
use sentinel_store::testing::TestDb;
use serde_json::{Value, json};

/// Records what it ran; answers `state` after `delay`.
struct Fake {
    state: ServiceState,
    delay: Duration,
    seen: Mutex<Vec<CheckSpec>>,
    running: AtomicUsize,
    most: AtomicUsize,
}

impl Fake {
    fn new(state: ServiceState, delay: Duration) -> Arc<Self> {
        Arc::new(Self {
            state,
            delay,
            seen: Mutex::new(Vec::new()),
            running: AtomicUsize::new(0),
            most: AtomicUsize::new(0),
        })
    }

    fn seen(&self) -> Vec<CheckSpec> {
        self.seen.lock().map(|s| s.clone()).unwrap_or_default()
    }
}

struct Handle(Arc<Fake>);

impl Probe for Handle {
    fn run(&self, spec: &CheckSpec, _timeout: Duration) -> ProbeFuture {
        let fake = self.0.clone();
        let spec = spec.clone();
        Box::pin(async move {
            let now = fake.running.fetch_add(1, Ordering::SeqCst) + 1;
            fake.most.fetch_max(now, Ordering::SeqCst);
            tokio::time::sleep(fake.delay).await;
            fake.running.fetch_sub(1, Ordering::SeqCst);
            if let Ok(mut s) = fake.seen.lock() {
                s.push(spec);
            }
            ProbeOutput::new(fake.state, "fake")
        })
    }
}

async fn host(db: &TestDb, name: &str, check_mode: &str) -> Result<i64> {
    let mut conn = db.store.pool().acquire().await?;
    let links = json!([]);
    Ok(hosts::insert(
        &mut conn,
        1,
        &HostFields {
            kind: "device",
            name,
            dns_name: Some(&format!("{name}.example.org")),
            address: Some("10.20.0.10/32".parse()?),
            addresses: &[],
            check_mode,
            check_port: (check_mode == "tcp").then_some(22),
            check_target: "address",
            notes: "",
            links: &links,
        },
    )
    .await?)
}

async fn service(db: &TestDb, host_id: i64, name: &str, kind: &str) -> Result<i64> {
    let mut conn = db.store.pool().acquire().await?;
    Ok(services::insert(&mut conn, host_id, name, kind, &json!({"path": "/"})).await?)
}

fn settings(db: &TestDb) -> Result<Settings> {
    Ok(Settings::new(
        db.store.clone(),
        Arc::new(KeyRing::new(SecretKey::generate()?)),
    ))
}

fn start(db: &TestDb, settings: &Settings, probes: Probes) -> (Ingest, Scheduler) {
    let ingest = Ingest::start(db.store.clone(), IngestConfig::default());
    let checks = Scheduler::start(
        db.store.clone(),
        settings.clone(),
        ingest.clone(),
        probes,
        SchedulerConfig {
            reload_every: Duration::from_millis(200),
            ..SchedulerConfig::default()
        },
    );
    (ingest, checks)
}

/// Waits (up to 10 s) until `f` is true.
async fn until<F, Fut>(what: &str, mut f: F) -> Result<()>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<bool>>,
{
    for _ in 0..200 {
        if f().await? {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    Err(anyhow!("timed out waiting for {what}"))
}

async fn stored(db: &TestDb, host_id: i64, svc: &str) -> Result<Option<Value>> {
    let mut conn = db.store.pool().acquire().await?;
    Ok(problems::status(&mut conn, host_id, svc).await?)
}

#[tokio::test]
async fn checks_run_and_reach_the_state_engine() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let web = host(&db, "web-01", "icmp").await?;
    let http = service(&db, web, "Home page", "http").await?;
    service(&db, web, "Heartbeat", "push").await?;
    let srv = host(&db, "srv-01", "agent").await?;
    service(&db, srv, "Intranet", "http").await?;
    let ssh = host(&db, "ssh-01", "tcp").await?;
    let off = host(&db, "old-01", "icmp").await?;
    Hosts::new(db.store.clone())
        .set_state(
            &Scope::All,
            off,
            Watch::Disabled,
            "",
            &Actor::system("test"),
            &Origin::default(),
        )
        .await?;

    let ping = Fake::new(ServiceState::Ok, Duration::ZERO);
    let web_probe = Fake::new(ServiceState::Critical, Duration::ZERO);
    let mut probes = Probes::default();
    probes
        .register(ProbeKind::Icmp, Arc::new(Handle(ping.clone())))
        .register(ProbeKind::Http, Arc::new(Handle(web_probe.clone())));
    let settings = settings(&db)?;
    let (_ingest, checks) = start(&db, &settings, probes);
    checks.reload().await;

    // Host check + HTTP; the push service is never polled.
    assert_eq!(checks.check_now(web).await, 2);
    // Agent hosts have no polled host check, only their services.
    assert_eq!(checks.check_now(srv).await, 1);
    assert_eq!(checks.check_now(off).await, 0, "disabled");
    // A TCP host check with no TCP probe in this build: skipped, counted.
    assert_eq!(checks.check_now(ssh).await, 1);

    until("results stored", || async {
        Ok(stored(&db, web, "").await?.is_some() && stored(&db, web, "Home page").await?.is_some())
    })
    .await?;
    assert_eq!(
        stored(&db, web, "").await?.ok_or_else(|| anyhow!("none"))?["state"],
        "UP"
    );
    let s = stored(&db, web, "Home page")
        .await?
        .ok_or_else(|| anyhow!("none"))?;
    assert_eq!(s["state"], "CRITICAL");
    assert_eq!(s["state_type"], "soft", "first failure of three");

    let ran = ping.seen();
    assert_eq!(ran.len(), 1);
    assert_eq!(ran[0].target.as_deref(), Some("10.20.0.10"));
    assert_eq!((ran[0].interval, ran[0].max_attempts), (60, 3), "defaults");
    let ran = web_probe.seen();
    assert!(
        ran.iter()
            .any(|s| s.id == sentinel_server::scheduler::CheckId::Service(http))
    );
    assert!(ran.iter().all(|s| s.params["path"] == "/"));
    until("no-probe counted", || async { Ok(checks.stats().no_probe == 1) }).await?;
    let stats = checks.stats();
    assert_eq!(stats.checks, 4, "web host + HTTP, srv HTTP, ssh host");
    assert!(stats.started >= 3);
    db.drop_db().await?;
    Ok(())
}

#[tokio::test]
async fn changes_reach_the_scheduler_within_seconds() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let web = host(&db, "web-01", "icmp").await?;
    let ping = Fake::new(ServiceState::Ok, Duration::ZERO);
    let mut probes = Probes::default();
    probes.register(ProbeKind::Icmp, Arc::new(Handle(ping.clone())));
    let settings = settings(&db)?;
    let (_ingest, checks) = start(&db, &settings, probes);
    checks.reload().await;
    assert_eq!(checks.check_now(web).await, 1);
    until("first run", || async { Ok(ping.seen().len() == 1) }).await?;

    // A new setting and a new service, picked up by the periodic reload
    // (every 200 ms here, 5 s in production) without calling reload().
    let hosts = Hosts::new(db.store.clone());
    hosts
        .set_setting(
            &Scope::All,
            web,
            "check.interval_seconds",
            &json!(30),
            &Actor::system("test"),
            &Origin::default(),
        )
        .await?;
    service(&db, web, "Ping 2", "icmp").await?;
    until("reload", || async { Ok(checks.stats().checks == 2) }).await?;
    until("host idle", || async { Ok(checks.stats().running == 0) }).await?;
    assert_eq!(checks.check_now(web).await, 2);
    until("second run", || async { Ok(ping.seen().len() == 3) }).await?;
    assert!(ping.seen()[1..].iter().all(|s| s.interval == 30));

    // Paused: nothing left to check.
    hosts
        .set_state(
            &Scope::All,
            web,
            Watch::Paused,
            "",
            &Actor::system("test"),
            &Origin::default(),
        )
        .await?;
    until("paused", || async { Ok(checks.stats().checks == 0) }).await?;
    assert_eq!(checks.check_now(web).await, 0);
    db.drop_db().await?;
    Ok(())
}

#[tokio::test]
async fn a_restart_continues_from_stored_results() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    // Domain checks run every 12 hours. These last ran 12 hours ago, bar
    // two seconds, so they are due two seconds after the start...
    let web = host(&db, "web-01", "icmp").await?;
    let mut due = Vec::new();
    for n in 0..5 {
        due.push(service(&db, web, &format!("Domain {n}"), "domain").await?);
    }
    // ...this one an hour ago, and this one failed an hour ago, so its
    // hourly retry is due.
    service(&db, web, "Fresh", "domain").await?;
    due.push(service(&db, web, "Retry", "domain").await?);
    service(&db, web, "New", "domain").await?;
    sqlx::query(
        "INSERT INTO check_status (host_id, service, state, state_type, output, last_check, status)
         SELECT host_id, name,
                CASE name WHEN 'Retry' THEN 'UNKNOWN' ELSE 'OK' END,
                CASE name WHEN 'Retry' THEN 'soft' ELSE 'hard' END, '',
                now() - CASE WHEN name IN ('Fresh', 'Retry') THEN interval '3598 seconds'
                             ELSE interval '43198 seconds' END, '{}'::jsonb
         FROM services WHERE host_id = $1 AND name <> 'New'
         UNION ALL SELECT id, '', 'UP', 'hard', '', now() - interval '20 seconds', '{}'::jsonb
         FROM hosts WHERE id = $1",
    )
    .bind(web)
    .execute(db.store.pool())
    .await?;
    let mut conn = db.store.pool().acquire().await?;
    let last = services::last_results(&mut conn, &[web]).await?;
    drop(conn);
    assert_eq!(last.len(), 8, "all but the new one, and the host check");
    let own = last
        .iter()
        .find(|r| r.service_id.is_none())
        .ok_or_else(|| anyhow!("no host check"))?;
    assert!((20_000..30_000).contains(&own.ago_ms), "{own:?}");
    assert_eq!(last.iter().filter(|r| r.retrying).count(), 1);

    let probe = Fake::new(ServiceState::Ok, Duration::ZERO);
    let mut probes = Probes::default();
    probes.register(ProbeKind::Domain, Arc::new(Handle(probe.clone())));
    let settings = settings(&db)?;
    let (_ingest, _checks) = start(&db, &settings, probes);
    until("the due ones", || async {
        let ran = probe.seen();
        Ok(due
            .iter()
            .all(|id| ran.iter().any(|s| s.id == CheckId::Service(*id))))
    })
    .await?;
    assert!(probe.seen().iter().all(|s| s.service != "Fresh"));
    db.drop_db().await?;
    Ok(())
}

#[tokio::test]
async fn each_protocol_has_its_own_limit() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let web = host(&db, "web-01", "none").await?;
    for n in 0..6 {
        service(&db, web, &format!("Page {n}"), "http").await?;
    }
    let slow = Fake::new(ServiceState::Ok, Duration::from_millis(300));
    let mut probes = Probes::default();
    probes.register(ProbeKind::Http, Arc::new(Handle(slow.clone())));
    let settings = settings(&db)?;
    let def = SettingDef::find("scheduler.concurrency_http").ok_or_else(|| anyhow!("no setting"))?;
    settings
        .set(def, &json!(2), &Actor::system("test"), &Origin::default())
        .await?;
    let (_ingest, checks) = start(&db, &settings, probes);
    checks.reload().await;
    assert_eq!(checks.check_now(web).await, 6);
    until("all ran", || async { Ok(slow.seen().len() == 6) }).await?;
    assert_eq!(slow.most.load(Ordering::SeqCst), 2, "never more than the limit");
    // The last pair waited for two rounds: that wait is poll lag.
    let stats = checks.stats();
    assert!(stats.lag_max_ms >= 500, "{stats:?}");
    assert!(stats.lag_p50_ms <= stats.lag_max_ms);
    db.drop_db().await?;
    Ok(())
}

#[tokio::test]
async fn the_real_tcp_probe_checks_a_local_port() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let port = listener.local_addr()?.port();
    tokio::spawn(async move {
        while let Ok((mut s, _)) = listener.accept().await {
            use tokio::io::AsyncWriteExt;
            let _ = s.write_all(b"SSH-2.0-OpenSSH_9.9\r\n").await;
        }
    });
    let id = {
        let mut conn = db.store.pool().acquire().await?;
        let links = json!([]);
        let h = hosts::insert(
            &mut conn,
            1,
            &HostFields {
                kind: "device",
                name: "lab-01",
                dns_name: None,
                address: Some("127.0.0.1/32".parse()?),
                addresses: &[],
                check_mode: "none",
                check_port: None,
                check_target: "address",
                notes: "",
                links: &links,
            },
        )
        .await?;
        services::insert(
            &mut conn,
            h,
            "SSH",
            "tcp",
            &json!({"port": port, "expect": "SSH-2.0"}),
        )
        .await?;
        services::insert(&mut conn, h, "Telnet", "tcp", &json!({"port": 1})).await?;
        h
    };
    let settings = settings(&db)?;
    let (_ingest, checks) = start(&db, &settings, sentinel_server::probes::all(settings.key_ring()));
    checks.reload().await;
    assert_eq!(checks.check_now(id).await, 2);
    until("both stored", || async {
        Ok(stored(&db, id, "SSH").await?.is_some() && stored(&db, id, "Telnet").await?.is_some())
    })
    .await?;
    let ssh = stored(&db, id, "SSH").await?.ok_or_else(|| anyhow!("none"))?;
    assert_eq!(ssh["state"], "OK", "{ssh}");
    assert!(
        ssh["output"]
            .as_str()
            .is_some_and(|o| o.starts_with(&format!("OK: Port {port} answered in")))
    );
    let telnet = stored(&db, id, "Telnet").await?.ok_or_else(|| anyhow!("none"))?;
    assert_eq!(telnet["state"], "CRITICAL", "{telnet}");
    // The connect time is stored as a metric.
    until("metric written", || async {
        let n: (i64,) = sqlx::query_as(
            "SELECT count(*) FROM metrics m JOIN series s ON s.id = m.series_id
             WHERE s.host_id = $1 AND s.service = 'SSH' AND s.metric = 'connect_time'",
        )
        .bind(id)
        .fetch_one(db.store.pool())
        .await?;
        Ok(n.0 == 1)
    })
    .await?;
    db.drop_db().await?;
    Ok(())
}

#[tokio::test]
async fn the_real_http_probe_checks_a_local_site() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let port = listener.local_addr()?.port();
    tokio::spawn(async move {
        while let Ok((mut s, _)) = listener.accept().await {
            tokio::spawn(async move {
                use tokio::io::{AsyncReadExt, AsyncWriteExt};
                let mut buf = [0_u8; 2048];
                let _ = s.read(&mut buf).await;
                let body = r#"{"status":"up"}"#;
                let _ = s
                    .write_all(
                        format!(
                            "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                            body.len()
                        )
                        .as_bytes(),
                    )
                    .await;
            });
        }
    });
    let url = format!("http://127.0.0.1:{port}/health");
    let id = {
        let mut conn = db.store.pool().acquire().await?;
        let links = json!([]);
        let h = hosts::insert(
            &mut conn,
            1,
            &HostFields {
                kind: "device",
                name: "web-01",
                dns_name: None,
                address: Some("127.0.0.1/32".parse()?),
                addresses: &[],
                check_mode: "none",
                check_port: None,
                check_target: "address",
                notes: "",
                links: &links,
            },
        )
        .await?;
        services::insert(
            &mut conn,
            h,
            "Health",
            "http",
            &json!({"url": url, "json_path": "status", "json_equals": "up"}),
        )
        .await?;
        services::insert(
            &mut conn,
            h,
            "Home page",
            "http",
            &json!({"url": url, "keyword": "Welcome"}),
        )
        .await?;
        h
    };
    let settings = settings(&db)?;
    let (_ingest, checks) = start(&db, &settings, sentinel_server::probes::all(settings.key_ring()));
    checks.reload().await;
    assert_eq!(checks.check_now(id).await, 2);
    until("both stored", || async {
        Ok(stored(&db, id, "Health").await?.is_some() && stored(&db, id, "Home page").await?.is_some())
    })
    .await?;
    let health = stored(&db, id, "Health").await?.ok_or_else(|| anyhow!("none"))?;
    assert_eq!(health["state"], "OK", "{health}");
    assert!(
        health["output"]
            .as_str()
            .is_some_and(|o| o.starts_with("OK: HTTP 200 in"))
    );
    let home = stored(&db, id, "Home page")
        .await?
        .ok_or_else(|| anyhow!("none"))?;
    assert_eq!(home["state"], "CRITICAL", "{home}");
    assert!(
        home["output"]
            .as_str()
            .is_some_and(|o| o.ends_with("but \"Welcome\" was not on the page.")),
        "{home}"
    );
    until("metrics written", || async {
        let n: (i64,) = sqlx::query_as(
            "SELECT count(DISTINCT s.metric) FROM metrics m JOIN series s ON s.id = m.series_id
             WHERE s.host_id = $1 AND s.service = 'Health'",
        )
        .bind(id)
        .fetch_one(db.store.pool())
        .await?;
        Ok(n.0 == 3)
    })
    .await?;
    db.drop_db().await?;
    Ok(())
}

#[tokio::test]
async fn the_real_certificate_probe_reads_a_local_certificate() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    // A self-signed certificate: not trusted, but readable.
    let cert = rcgen::generate_simple_self_signed(vec!["127.0.0.1".to_owned()])?;
    let der = rustls::pki_types::CertificateDer::from(cert.cert.der().to_vec());
    let key = rustls::pki_types::PrivateKeyDer::try_from(cert.signing_key.serialize_der())
        .map_err(|e| anyhow!(e))?;
    let config =
        rustls::ServerConfig::builder_with_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
            .with_safe_default_protocol_versions()?
            .with_no_client_auth()
            .with_single_cert(vec![der], key)?;
    let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(config));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let port = listener.local_addr()?.port();
    tokio::spawn(async move {
        while let Ok((s, _)) = listener.accept().await {
            let acceptor = acceptor.clone();
            tokio::spawn(async move {
                let _ = acceptor.accept(s).await;
            });
        }
    });
    let id = {
        let mut conn = db.store.pool().acquire().await?;
        let links = json!([]);
        let h = hosts::insert(
            &mut conn,
            1,
            &HostFields {
                kind: "device",
                name: "ups-01",
                dns_name: None,
                address: Some("127.0.0.1/32".parse()?),
                addresses: &[],
                check_mode: "none",
                check_port: None,
                check_target: "address",
                notes: "",
                links: &links,
            },
        )
        .await?;
        services::insert(&mut conn, h, "Certificate", "tls", &json!({"port": port})).await?;
        services::insert(
            &mut conn,
            h,
            "Certificate expiry",
            "tls",
            &json!({"port": port, "check_chain": false}),
        )
        .await?;
        h
    };
    let settings = settings(&db)?;
    let (_ingest, checks) = start(&db, &settings, sentinel_server::probes::all(settings.key_ring()));
    checks.reload().await;
    assert_eq!(checks.check_now(id).await, 2);
    until("both stored", || async {
        Ok(stored(&db, id, "Certificate").await?.is_some()
            && stored(&db, id, "Certificate expiry").await?.is_some())
    })
    .await?;
    let strict = stored(&db, id, "Certificate")
        .await?
        .ok_or_else(|| anyhow!("none"))?;
    assert_eq!(strict["state"], "CRITICAL", "{strict}");
    assert!(
        strict["output"]
            .as_str()
            .is_some_and(|o| o.contains("not signed by a trusted authority")),
        "{strict}"
    );
    let relaxed = stored(&db, id, "Certificate expiry")
        .await?
        .ok_or_else(|| anyhow!("none"))?;
    assert_eq!(relaxed["state"], "OK", "{relaxed}");
    assert!(
        relaxed["output"]
            .as_str()
            .is_some_and(|o| o.starts_with("OK: Certificate for 127.0.0.1 expires in")
                && o.ends_with("(trust not checked).")),
        "{relaxed}"
    );
    db.drop_db().await?;
    Ok(())
}

#[tokio::test]
async fn website_checks_sign_in_with_sealed_secrets() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    // HTTPS (self-signed) that wants "monitor" / "s3cret-pw".
    let cert = rcgen::generate_simple_self_signed(vec!["127.0.0.1".to_owned()])?;
    let der = rustls::pki_types::CertificateDer::from(cert.cert.der().to_vec());
    let key = rustls::pki_types::PrivateKeyDer::try_from(cert.signing_key.serialize_der())
        .map_err(|e| anyhow!(e))?;
    let config =
        rustls::ServerConfig::builder_with_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
            .with_safe_default_protocol_versions()?
            .with_no_client_auth()
            .with_single_cert(vec![der], key)?;
    let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(config));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let port = listener.local_addr()?.port();
    tokio::spawn(async move {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        while let Ok((s, _)) = listener.accept().await {
            let acceptor = acceptor.clone();
            tokio::spawn(async move {
                let Ok(mut tls) = acceptor.accept(s).await else {
                    return;
                };
                let mut buf = [0_u8; 4096];
                let n = tls.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                // base64("monitor:s3cret-pw")
                let reply = if req.contains("authorization: Basic bW9uaXRvcjpzM2NyZXQtcHc=") {
                    "HTTP/1.1 200 OK\r\ncontent-length: 7\r\nconnection: close\r\n\r\nWelcome"
                } else {
                    "HTTP/1.1 401 Unauthorized\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
                };
                let _ = tls.write_all(reply.as_bytes()).await;
                let _ = tls.shutdown().await;
            });
        }
    });
    let settings = settings(&db)?;
    let keys = settings.key_ring();
    let params = json!({"url": format!("https://127.0.0.1:{port}/"), "tls_verify": false,
        "auth": "basic", "username": "monitor"});
    let id = {
        let mut conn = db.store.pool().acquire().await?;
        let links = json!([]);
        let h = hosts::insert(
            &mut conn,
            1,
            &HostFields {
                kind: "device",
                name: "portal-01",
                dns_name: None,
                address: Some("127.0.0.1/32".parse()?),
                addresses: &[],
                check_mode: "none",
                check_port: None,
                check_target: "address",
                notes: "",
                links: &links,
            },
        )
        .await?;
        for (name, password) in [("Portal", "s3cret-pw"), ("Portal (old password)", "wrong")] {
            let s = services::insert(&mut conn, h, name, "http", &params).await?;
            let sealed = keys.seal_str(&sentinel_server::probes::secret_context(s, "password"), password)?;
            services::set_secrets(&mut conn, s, &json!({"password": sealed})).await?;
        }
        // Sealed for another service: does not open here.
        let s = services::insert(&mut conn, h, "Portal (copied secret)", "http", &params).await?;
        let sealed = keys.seal_str(
            &sentinel_server::probes::secret_context(s + 100, "password"),
            "s3cret-pw",
        )?;
        services::set_secrets(&mut conn, s, &json!({"password": sealed})).await?;
        h
    };
    let (_ingest, checks) = start(&db, &settings, sentinel_server::probes::all(settings.key_ring()));
    checks.reload().await;
    assert_eq!(checks.check_now(id).await, 3);
    until("all stored", || async {
        Ok(stored(&db, id, "Portal").await?.is_some()
            && stored(&db, id, "Portal (old password)").await?.is_some()
            && stored(&db, id, "Portal (copied secret)").await?.is_some())
    })
    .await?;
    let ok = stored(&db, id, "Portal").await?.ok_or_else(|| anyhow!("none"))?;
    assert_eq!(ok["state"], "OK", "{ok}");
    let wrong = stored(&db, id, "Portal (old password)")
        .await?
        .ok_or_else(|| anyhow!("none"))?;
    assert_eq!(wrong["state"], "CRITICAL", "{wrong}");
    assert!(
        wrong["output"]
            .as_str()
            .is_some_and(|o| o.starts_with("CRITICAL: HTTP 401")),
        "{wrong}"
    );
    let copied = stored(&db, id, "Portal (copied secret)")
        .await?
        .ok_or_else(|| anyhow!("none"))?;
    assert_eq!(copied["state"], "UNKNOWN", "{copied}");
    assert_eq!(
        copied["output"],
        "UNKNOWN: The password could not be opened: enter it again."
    );
    db.drop_db().await?;
    Ok(())
}

/// A one-record DNS server: answers every A query with 10.20.0.10.
async fn tiny_dns() -> Result<std::net::SocketAddr> {
    let socket = tokio::net::UdpSocket::bind("127.0.0.1:0").await?;
    let addr = socket.local_addr()?;
    tokio::spawn(async move {
        let mut buf = [0_u8; 512];
        while let Ok((len, from)) = socket.recv_from(&mut buf).await {
            if len < 12 {
                continue;
            }
            // The question ends after the name's zero byte, type and class.
            let Some(zero) = buf[12..len].iter().position(|b| *b == 0) else {
                continue;
            };
            let q_end = 12 + zero + 1 + 4;
            if q_end > len {
                continue;
            }
            let mut reply = Vec::with_capacity(q_end + 16);
            reply.extend_from_slice(&buf[0..2]); // id
            reply.extend_from_slice(&[0x85, 0x80, 0, 1, 0, 1, 0, 0, 0, 0]); // answer, AA, RD, RA; 1 question, 1 answer
            reply.extend_from_slice(&buf[12..q_end]);
            reply.extend_from_slice(&[0xC0, 0x0C, 0, 1, 0, 1, 0, 0, 0x0E, 0x10, 0, 4, 10, 20, 0, 10]);
            let _ = socket.send_to(&reply, from).await;
        }
    });
    Ok(addr)
}

#[tokio::test]
async fn the_real_dns_probe_asks_a_chosen_server() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let dns = tiny_dns().await?;
    let id = {
        let mut conn = db.store.pool().acquire().await?;
        let links = json!([]);
        let h = hosts::insert(
            &mut conn,
            1,
            &HostFields {
                kind: "device",
                name: "dns-01",
                dns_name: Some("www.example.org"),
                address: Some("10.20.0.2/32".parse()?),
                addresses: &[],
                check_mode: "none",
                check_port: None,
                check_target: "dns_name",
                notes: "",
                links: &links,
            },
        )
        .await?;
        services::insert(
            &mut conn,
            h,
            "DNS www",
            "dns",
            &json!({"server": dns.to_string(), "expect": ["10.20.0.10"]}),
        )
        .await?;
        services::insert(
            &mut conn,
            h,
            "DNS moved",
            "dns",
            &json!({"server": dns.to_string(), "expect": ["10.20.0.99"]}),
        )
        .await?;
        h
    };
    let settings = settings(&db)?;
    let (_ingest, checks) = start(&db, &settings, sentinel_server::probes::all(settings.key_ring()));
    checks.reload().await;
    assert_eq!(checks.check_now(id).await, 2);
    until("both stored", || async {
        Ok(stored(&db, id, "DNS www").await?.is_some() && stored(&db, id, "DNS moved").await?.is_some())
    })
    .await?;
    let ok = stored(&db, id, "DNS www").await?.ok_or_else(|| anyhow!("none"))?;
    assert_eq!(ok["state"], "OK", "{ok}");
    assert!(
        ok["output"]
            .as_str()
            .is_some_and(|o| o.starts_with("OK: www.example.org A: 10.20.0.10 (")),
        "{ok}"
    );
    let moved = stored(&db, id, "DNS moved")
        .await?
        .ok_or_else(|| anyhow!("none"))?;
    assert_eq!(moved["state"], "CRITICAL", "{moved}");
    assert!(
        moved["output"]
            .as_str()
            .is_some_and(|o| o.ends_with("but 10.20.0.99 was not in the answer.")),
        "{moved}"
    );
    db.drop_db().await?;
    Ok(())
}

#[tokio::test]
async fn many_changes_at_once_share_reloads() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    for i in 0..20 {
        host(&db, &format!("web-{i:02}"), "none").await?;
    }
    let settings = settings(&db)?;
    let ingest = Ingest::start(db.store.clone(), IngestConfig::default());
    // No periodic reload during the test.
    let checks = Scheduler::start(
        db.store.clone(),
        settings,
        ingest,
        Probes::default(),
        SchedulerConfig {
            reload_every: Duration::from_secs(3600),
            ..SchedulerConfig::default()
        },
    );
    checks.reload().await;
    let before = checks.stats().reloads;
    // 50 changes asking at once (a script adding services) all get their
    // answer, from far fewer than 50 reloads.
    let waits: Vec<_> = (0..50)
        .map(|_| {
            let c = checks.clone();
            tokio::spawn(async move { c.reload().await })
        })
        .collect();
    for w in waits {
        w.await?;
    }
    let used = checks.stats().reloads - before;
    assert!((1..50).contains(&used), "{used} reloads for 50 changes");
    Ok(())
}
