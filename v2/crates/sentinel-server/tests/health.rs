//! Self-monitoring (task D10): the "sentinel" host with its default
//! triggers, the sampler's metrics and `GET /api/v2/system/health`,
//! against a test database (they skip without one; see
//! `scripts/test-db.sh`).

use std::net::SocketAddr;
use std::sync::Arc;

use anyhow::{Result, anyhow};
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use secrecy::SecretString;
use sentinel_server::accounts::breach::BreachChecker;
use sentinel_server::accounts::password::Hasher;
use sentinel_server::accounts::{Accounts, NewAccount};
use sentinel_server::api::security::default_trusted_proxies;
use sentinel_server::health::{self, Previous};
use sentinel_server::secrets::{KeyRing, SecretKey};
use sentinel_server::settings::Settings;
use sentinel_server::{AppState, app};
use sentinel_store::audit::{Actor, Origin};
use sentinel_store::testing::TestDb;
use serde_json::{Value, json};
use tower::ServiceExt;

const PASSWORD: &str = "correct horse battery staple";

struct Reply {
    status: StatusCode,
    body: Value,
}

/// A signed-in client.
struct Client {
    state: AppState,
    cookie: String,
}

impl Client {
    async fn new(db: &TestDb) -> Result<Self> {
        let store = db.store.clone();
        let settings = Settings::new(store.clone(), Arc::new(KeyRing::new(SecretKey::generate()?)));
        let accounts = Accounts::with(
            store.clone(),
            settings.clone(),
            Hasher::with_params(1024, 1)?,
            BreachChecker::with_api("http://127.0.0.1:1"),
        );
        let push = sentinel_server::push::PushIntake::default();
        let state = AppState {
            store,
            settings,
            accounts,
            web_dir: None,
            trusted_proxies: default_trusted_proxies().into(),
            checks: None,
            push,
            live: sentinel_server::live::Live::default(),
            snmp: sentinel_snmp::Snmp::default(),
            tools: sentinel_server::tools::Tools::default(),
        };
        let pw = SecretString::from(PASSWORD);
        state
            .accounts
            .create_local(
                &NewAccount {
                    username: "noc",
                    display_name: "",
                    email: None,
                    password: &pw,
                    must_change_password: false,
                },
                &Actor::system("test"),
                &Origin::default(),
            )
            .await?;
        // New accounts are Viewers; these tests change things.
        sqlx::query("UPDATE user_roles SET role_id = 1")
            .execute(state.store.pool())
            .await?;
        let mut client = Self {
            state,
            cookie: String::new(),
        };
        let r = client
            .send(
                "POST",
                "/api/v2/auth/sign-in",
                Some(json!({"username": "noc", "password": PASSWORD})),
            )
            .await?;
        assert_eq!(r.status, StatusCode::OK, "{}", r.body);
        sqlx::query("UPDATE sessions SET mfa_pending = false, mfa_at = now() WHERE mfa_pending")
            .execute(client.state.store.pool())
            .await?;
        Ok(client)
    }

    async fn send(&mut self, method: &str, path: &str, body: Option<Value>) -> Result<Reply> {
        let mut b = Request::builder()
            .method(method)
            .uri(path)
            .header(header::HOST, "monitor.example.org");
        if !self.cookie.is_empty() {
            b = b.header(header::COOKIE, &self.cookie);
        }
        let mut req = match body {
            Some(v) => b
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(v.to_string()))?,
            None => b.body(Body::empty())?,
        };
        let addr: SocketAddr = "10.20.1.50:40000".parse()?;
        req.extensions_mut().insert(ConnectInfo(addr));
        let res = app(self.state.clone()).oneshot(req).await?;
        let status = res.status();
        if let Some(c) = res
            .headers()
            .get(header::SET_COOKIE)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.split(';').next())
        {
            c.clone_into(&mut self.cookie);
        }
        let bytes = res.into_body().collect().await?.to_bytes();
        let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        Ok(Reply { status, body })
    }

    async fn ok(&mut self, method: &str, path: &str, body: Option<Value>) -> Result<Value> {
        let r = self.send(method, path, body).await?;
        assert!(r.status.is_success(), "{method} {path}: {} {}", r.status, r.body);
        Ok(r.body)
    }
}

#[tokio::test]
async fn sentinel_monitors_itself() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let id = health::system_host(&db.store)
        .await?
        .ok_or_else(|| anyhow!("no host"))?;
    // Asking again finds the same host.
    assert_eq!(health::system_host(&db.store).await?, Some(id));
    let host = c.ok("GET", &format!("/api/v2/hosts/{id}"), None).await?;
    assert_eq!(host["name"], "sentinel", "{host}");
    let triggers = c.ok("GET", &format!("/api/v2/hosts/{id}/triggers"), None).await?;
    assert_eq!(
        triggers.as_array().map(Vec::len),
        Some(health::DEFAULT_TRIGGERS.len()),
        "{triggers}"
    );

    // A server from before the machine's own triggers gets the same ones.
    let of_host = "SELECT name, expression, recovery, severity FROM triggers WHERE host_id = $1 ORDER BY id";
    type Row = (String, String, String, String);
    let fresh: Vec<Row> = sqlx::query_as(of_host)
        .bind(id)
        .fetch_all(db.store.pool())
        .await?;
    sqlx::query("DELETE FROM triggers WHERE name LIKE 'Server %'")
        .execute(db.store.pool())
        .await?;
    for _ in 0..2 {
        for sql in [
            include_str!("../../../migrations/0030_server_machine.sql"),
            include_str!("../../../migrations/0064_server_cpu.sql"),
        ] {
            sqlx::raw_sql(sql).execute(db.store.pool()).await?;
        }
    }
    let upgraded: Vec<Row> = sqlx::query_as(of_host)
        .bind(id)
        .fetch_all(db.store.pool())
        .await?;
    assert_eq!(upgraded, fresh);

    let ingest = sentinel_server::ingest::Ingest::start(
        db.store.clone(),
        sentinel_server::ingest::IngestConfig::default(),
    );
    let mut prev = Previous::default();
    let now = 1_800_000_000;
    let first = health::sample(&db.store, id, None, Some(&ingest), &mut prev, now).await?;
    let names: Vec<&str> = first.iter().map(|(n, _)| *n).collect();
    for want in [
        "db_size_bytes",
        "db_cache_hit_pct",
        "ingest_queue_pct",
        "results_per_minute",
    ] {
        assert!(names.contains(&want), "{names:?}");
    }
    let size = first
        .iter()
        .find(|(n, _)| *n == "db_size_bytes")
        .map_or(0.0, |(_, v)| *v);
    assert!(size > 1_000_000.0, "{size}");
    health::sample(&db.store, id, None, Some(&ingest), &mut prev, now + 60).await?;

    // The machine itself, on the systems the server runs on.
    #[cfg(target_os = "linux")]
    for want in ["load_1m", "memory_pct", "disk_used_pct", "disk_free_bytes"] {
        assert!(names.contains(&want), "{names:?}");
    }

    // The triggers can read what was recorded.
    let checked = c
        .ok(
            "POST",
            &format!("/api/v2/hosts/{id}/triggers/check"),
            Some(json!({"expression": "last(db_size_bytes) > 0 and last(ingest_queue_pct) < 80"})),
        )
        .await?;
    assert_eq!(checked["metrics"][0]["service"], "", "{checked}");
    assert_eq!(checked["metrics"][1]["service"], "", "{checked}");

    // Each part is a service on the host, judged with every sample.
    let mut judge = sentinel_server::ingest::Judge::default();
    health::report(&db.store, id, None, Some(&ingest), &mut judge, now).await?;
    let row = c
        .ok("GET", &format!("/api/v2/status/hosts?host_id={id}"), None)
        .await?;
    let row = &row["items"][0];
    assert_eq!(row["state"], "up", "{row}");
    assert_eq!(row["is_sentinel"], true, "{row}");
    assert_eq!(row["services"]["total"], 5, "{row}");
    // No scheduler in this test: "off", which is not a clean bill of health.
    assert!(
        row["output"]
            .as_str()
            .is_some_and(|o| o.contains("Scheduler is off")),
        "{row}"
    );
    let own = c.ok("GET", &format!("/api/v2/hosts/{id}/services"), None).await?;
    let part = |name: &str| -> Value {
        own.as_array()
            .and_then(|a| a.iter().find(|s| s["name"] == name))
            .cloned()
            .unwrap_or_default()
    };
    assert_eq!(part("Result intake")["status"]["state"], "OK", "{own}");
    assert_eq!(part("Scheduler")["status"]["state"], "UNKNOWN", "{own}");
    // One bad result is not a problem yet, three are.
    assert_eq!(part("Scheduler")["status"]["state_type"], "soft", "{own}");
    for n in 1..3 {
        health::report(&db.store, id, None, Some(&ingest), &mut judge, now + n * 60).await?;
    }
    let open: i64 =
        sqlx::query_scalar("SELECT count(*) FROM problems WHERE service = 'Scheduler' AND closed_at IS NULL")
            .fetch_one(db.store.pool())
            .await?;
    assert_eq!(open, 1);

    // When the reports stop, the services say so.
    let quiet = now + 120 + 181;
    assert!(judge.sweep_stale(&db.store, quiet).await? >= 4);

    // A paused part is left alone, and a renamed one keeps reporting.
    let paused = part("Database")["id"].clone();
    c.ok(
        "POST",
        &format!("/api/v2/services/{paused}/state"),
        Some(json!({"state": "paused"})),
    )
    .await?;
    let intake = part("Result intake");
    let path = format!("/api/v2/services/{}", intake["id"]);
    c.ok(
        "PUT",
        &path,
        Some(json!({"name": "Queue", "params": intake["params"]})),
    )
    .await?;
    let r = c
        .send(
            "PUT",
            &path,
            Some(json!({"name": "Queue", "params": {"part": "database"}})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.body);
    health::report(&db.store, id, None, Some(&ingest), &mut judge, quiet + 60).await?;
    let own = c.ok("GET", &format!("/api/v2/hosts/{id}/services"), None).await?;
    for s in own.as_array().into_iter().flatten() {
        match s["name"].as_str() {
            Some("Queue") => assert_eq!(s["status"]["state"], "OK", "{own}"),
            Some("Database") => assert_eq!(s["status"], Value::Null, "{own}"),
            _ => {}
        }
    }

    // Only Sentinel's own host has these checks.
    let r = c
        .send(
            "POST",
            "/api/v2/hosts",
            Some(json!({"folder_id": 1, "name": "other", "check_mode": "self"})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.body);
    let r = c
        .send(
            "POST",
            &format!("/api/v2/hosts/{id}/services"),
            Some(json!({"name": "More", "kind": "self", "params": {"part": "database"}})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.body);
    let copy = c
        .ok(
            "POST",
            &format!("/api/v2/hosts/{id}/clone"),
            Some(json!({"name": "copy"})),
        )
        .await?;
    assert_eq!(copy["check_mode"], "none", "{copy}");

    // System health: needs Manage settings (the test user is an admin).
    let h = c.ok("GET", "/api/v2/system/health", None).await?;
    assert_eq!(h["host_id"], id, "{h}");
    assert_eq!(h["monitored"]["triggers"], 8, "{h}");
    #[cfg(target_os = "linux")]
    assert!(h["machine"]["disk"]["total_bytes"].as_u64() > Some(0), "{h}");
    let past = c.ok("GET", "/api/v2/system/health/history", None).await?;
    let drawn: Vec<&str> = past["series"]
        .as_array()
        .map(|a| a.iter().filter_map(|s| s["metric"].as_str()).collect())
        .unwrap_or_default();
    #[cfg(target_os = "linux")]
    assert!(
        drawn.contains(&"memory_pct") && drawn.contains(&"disk_used_pct"),
        "{past}"
    );
    let parts: Vec<&str> = h["components"]
        .as_array()
        .map(|a| a.iter().filter_map(|x| x["part"].as_str()).collect())
        .unwrap_or_default();
    assert_eq!(
        parts,
        [
            "Scheduler",
            "Result intake",
            "Trigger evaluator",
            "Database",
            "Backup"
        ],
        "{h}"
    );
    assert_eq!(h["components"][0]["state"], "off", "{h}");
    assert_eq!(
        h["components"][3]["state"].as_str().map(|s| s != "down"),
        Some(true),
        "{h}"
    );
    assert!(
        h["storage"]["database_bytes"].as_i64().unwrap_or_default() > 1_000_000,
        "{h}"
    );

    sqlx::query("UPDATE user_roles SET role_id = (SELECT id FROM roles WHERE name = 'Viewer')")
        .execute(db.store.pool())
        .await?;
    for path in ["/api/v2/system/health", "/api/v2/system/health/history"] {
        let denied = c.send("GET", path, None).await?;
        assert_eq!(denied.status, StatusCode::FORBIDDEN, "{}", denied.body);
    }

    // Removed: not brought back.
    sqlx::query("DELETE FROM hosts WHERE id = $1")
        .bind(id)
        .execute(db.store.pool())
        .await?;
    assert_eq!(health::system_host(&db.store).await?, None);
    Ok(())
}

#[tokio::test]
async fn a_heartbeat_goes_out() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let router = axum::Router::new()
        .route("/ping/s3cret", axum::routing::get(|| async { "OK" }))
        .fallback(|| async { StatusCode::NOT_FOUND });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let url = format!("http://{}", listener.local_addr()?);
    tokio::spawn(async move { axum::serve(listener, router).await });

    let (health, beat) = ("/api/v2/system/health", "/api/v2/system/heartbeat");
    assert_eq!(c.ok("GET", health, None).await?["heartbeat"]["state"], "off");
    let r = c.send("POST", beat, None).await?;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.body);
    let set = |v: Value| Some(json!({"changes": {"heartbeat.url": v}}));
    let r = c
        .send("PUT", "/api/v2/settings", set(json!("not an address")))
        .await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.body);

    c.ok(
        "PUT",
        "/api/v2/settings",
        set(json!(format!("{url}/ping/s3cret"))),
    )
    .await?;
    assert_eq!(c.ok("GET", health, None).await?["heartbeat"]["state"], "waiting");
    let sent = c.ok("POST", beat, None).await?;
    assert_eq!(sent["state"], "ok", "{sent}");
    assert!(sent["last_sent"].is_string());

    c.ok(
        "PUT",
        "/api/v2/settings",
        set(json!(format!("{url}/gone/s3cret"))),
    )
    .await?;
    let r = c.send("POST", beat, None).await?;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.body);
    let h = c.ok("GET", health, None).await?;
    assert_eq!(h["heartbeat"]["state"], "failing", "{h}");
    assert!(!h.to_string().contains("s3cret") && !r.body.to_string().contains("s3cret"));
    let settings = c.ok("GET", "/api/v2/settings", None).await?;
    assert!(!settings.to_string().contains("s3cret"), "{settings}");
    c.ok("PUT", "/api/v2/settings", set(Value::Null)).await?;
    assert_eq!(c.ok("GET", health, None).await?["heartbeat"]["state"], "off");
    Ok(db.drop_db().await?)
}

#[tokio::test]
async fn everybody_sees_the_build_and_few_the_updates() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let (about, check) = ("/api/v2/system/about", "/api/v2/system/updates/check");
    let a = c.ok("GET", about, None).await?;
    assert!(
        a["postgres"].as_str().is_some_and(|v| v.starts_with("16.")),
        "{a}"
    );
    assert!(a["timescale"].as_str().is_some_and(|v| !v.is_empty()), "{a}");
    assert_eq!(a["updates"]["look"], true, "{a}");
    assert!(
        a["updates"]["checked_at"].is_null() && a["updates"]["newer"].is_null(),
        "{a}"
    );
    let off = json!({"changes": {"updates.look": false}});
    c.ok("PUT", "/api/v2/settings", Some(off)).await?;
    assert_eq!(c.ok("GET", about, None).await?["updates"]["look"], false);
    // Tests run a build of somebody's own: there is nothing to compare.
    assert!(a["build"].is_null(), "{a}");
    assert_eq!(c.send("POST", check, None).await?.status, StatusCode::CONFLICT);

    // A Viewer is not told that this server is behind on fixes.
    sqlx::query("UPDATE user_roles SET role_id = (SELECT id FROM roles WHERE name = 'Viewer')")
        .execute(c.state.store.pool())
        .await?;
    let a = c.ok("GET", about, None).await?;
    assert!(a["updates"].is_null() && a["uptime_seconds"].is_u64(), "{a}");
    assert_eq!(c.send("POST", check, None).await?.status, StatusCode::FORBIDDEN);
    Ok(db.drop_db().await?)
}
