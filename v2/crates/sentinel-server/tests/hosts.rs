//! HTTP tests for hosts (task C2), against
//! a test database (they skip without one; see `scripts/test-db.sh`).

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
        let state = AppState {
            store,
            settings,
            accounts,
            web_dir: None,
            trusted_proxies: default_trusted_proxies().into(),
            checks: None,
            push: sentinel_server::push::PushIntake::default(),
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

    async fn folder(&mut self, parent: i64, body: Value) -> Result<i64> {
        let mut body = body;
        body["parent_id"] = json!(parent);
        let b = self.ok("POST", "/api/v2/folders", Some(body)).await?;
        b["id"].as_i64().ok_or_else(|| anyhow!("no id"))
    }

    async fn host(&mut self, body: Value) -> Result<i64> {
        let r = self.send("POST", "/api/v2/hosts", Some(body)).await?;
        assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
        r.body["id"].as_i64().ok_or_else(|| anyhow!("no id"))
    }

    async fn names(&mut self, query: &str) -> Result<Vec<String>> {
        let b = self.ok("GET", &format!("/api/v2/hosts{query}"), None).await?;
        Ok(b.as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|h| h["name"].as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default())
    }
}

#[tokio::test]
async fn hosts_live_in_folders() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let hq = c
        .folder(1, json!({"name": "HQ", "site": {"networks": ["10.20.0.0/16"]}}))
        .await?;
    let room = c.folder(hq, json!({"name": "Server room"})).await?;
    let annex = c.folder(1, json!({"name": "Annex"})).await?;

    let sw = c
        .host(json!({
            "folder_id": room,
            "name": "core-sw-01",
            "address": "10.20.1.2",
            "addresses": ["10.20.255.2", "2001:db8::2"],
            "dns_name": "Core-SW-01.example.org.",
            "notes": "**Stack of two.** <script>alert(1)</script>",
            "links": [{"url": "https://example.org/runbooks/core"}]
        }))
        .await?;
    let h = c.ok("GET", &format!("/api/v2/hosts/{sw}"), None).await?;
    assert_eq!(h["folder_path"], json!(["HQ", "Server room"]));
    assert_eq!(h["site_id"], json!(hq));
    assert_eq!(h["dns_name"], "core-sw-01.example.org");
    assert_eq!(h["addresses"], json!(["10.20.255.2", "2001:db8::2"]));
    assert_eq!(h["check_mode"], "icmp");
    assert_eq!(h["check_target"], "address");
    assert_eq!(h["state"], "enabled");
    assert_eq!(h["links"][0]["title"], "example.org");
    let html = h["notes_html"].as_str().unwrap_or_default();
    assert!(html.contains("<strong>Stack of two.</strong>"), "{html}");
    assert!(!html.contains("<script"), "{html}");

    assert_eq!(h["kind"], "device", "unless it says otherwise");

    // A website: no host check, only a DNS name.
    let www = c
        .host(json!({
            "folder_id": annex,
            "name": "www",
            "kind": "website",
            "dns_name": "www.example.org",
            "check_mode": "none"
        }))
        .await?;
    let path = format!("/api/v2/hosts/{www}");
    assert_eq!(c.ok("GET", &path, None).await?["kind"], "website");
    // A change that does not mention the kind keeps it; a clone has it too.
    let mut body = json!({"name": "www", "dns_name": "www.example.org", "check_mode": "none"});
    assert_eq!(c.ok("PUT", &path, Some(body.clone())).await?["kind"], "website");
    body["kind"] = json!("domain");
    assert_eq!(c.ok("PUT", &path, Some(body.clone())).await?["kind"], "domain");
    let copy = c
        .send(
            "POST",
            &format!("{path}/clone"),
            Some(json!({"name": "www-2", "dns_name": "www2.example.org"})),
        )
        .await?;
    assert_eq!(copy.body["kind"], "domain", "{}", copy.body);
    let copy = format!("/api/v2/hosts/{}", copy.body["id"]);
    assert_eq!(
        c.send("DELETE", &copy, None).await?.status,
        StatusCode::NO_CONTENT
    );
    body["kind"] = json!("toaster");
    let r = c.send("PUT", &path, Some(body)).await?;
    assert!(r.status.is_client_error(), "{}", r.body);
    c.host(json!({
        "folder_id": hq,
        "name": "db-01",
        "address": "10.20.2.10",
        "check_mode": "tcp",
        "check_port": 5432
    }))
    .await?;

    // Mistakes are named per field; names are unique in any case.
    let r = c
        .send(
            "POST",
            "/api/v2/hosts",
            Some(json!({"name": "x", "check_mode": "tcp", "address": "10.20.2.11"})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.body);
    assert!(r.body["error"]["fields"]["check_port"].is_string(), "{}", r.body);
    let r = c
        .send("POST", "/api/v2/hosts", Some(json!({"name": "y"})))
        .await?;
    assert!(r.body["error"]["fields"]["address"].is_string(), "{}", r.body);
    let r = c
        .send(
            "POST",
            "/api/v2/hosts",
            Some(json!({"name": "CORE-SW-01", "check_mode": "none"})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.body);
    let r = c
        .send(
            "POST",
            "/api/v2/hosts",
            Some(json!({"name": "z", "folder_id": 999, "check_mode": "none"})),
        )
        .await?;
    assert!(r.body["error"]["fields"]["folder_id"].is_string(), "{}", r.body);

    // Listing: by folder (with or without subfolders), text and state.
    assert_eq!(c.names("").await?, ["core-sw-01", "db-01", "www"]);
    assert_eq!(
        c.names(&format!("?folder_id={hq}")).await?,
        ["core-sw-01", "db-01"]
    );
    assert_eq!(
        c.names(&format!("?folder_id={hq}&subfolders=false")).await?,
        ["db-01"]
    );
    assert_eq!(c.names("?q=2001:db8").await?, ["core-sw-01"]);
    assert_eq!(c.names("?q=EXAMPLE.ORG").await?, ["core-sw-01", "www"]);
    let r = c.send("GET", "/api/v2/hosts?state=asleep", None).await?;
    assert_eq!(r.status, StatusCode::BAD_REQUEST, "{}", r.body);

    // A folder with hosts cannot be deleted; moving the host out frees it.
    let r = c.send("DELETE", &format!("/api/v2/folders/{room}"), None).await?;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.body);
    let moved = c
        .ok(
            "POST",
            &format!("/api/v2/hosts/{sw}/move"),
            Some(json!({"folder_id": annex})),
        )
        .await?;
    assert_eq!(moved["folder_path"], json!(["Annex"]));
    assert_eq!(moved["site_id"], Value::Null);
    c.ok("DELETE", &format!("/api/v2/folders/{room}"), None).await?;

    // Update replaces the fields.
    let upd = c
        .ok(
            "PUT",
            &format!("/api/v2/hosts/{sw}"),
            Some(json!({"name": "core-sw-01", "dns_name": "core-sw-01.example.org", "check_target": "dns_name"})),
        )
        .await?;
    assert_eq!(upd["address"], Value::Null);
    assert_eq!(upd["check_target"], "dns_name");

    // Every change is in the audit trail.
    let changes: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM config_changes WHERE object_type = 'host' AND object_id = $1",
    )
    .bind(sw.to_string())
    .fetch_one(db.store.pool())
    .await?;
    assert_eq!(changes, 3);

    c.ok("DELETE", &format!("/api/v2/hosts/{sw}"), None).await?;
    let r = c.send("GET", &format!("/api/v2/hosts/{sw}"), None).await?;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    Ok(())
}

#[tokio::test]
async fn pausing_keeps_a_record_of_paused_time() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let id = c.host(json!({"name": "ahv-01", "address": "10.20.3.1"})).await?;
    let state = |s: &str, note: &str| Some(json!({"state": s, "note": note}));

    let h = c
        .ok(
            "POST",
            &format!("/api/v2/hosts/{id}/state"),
            state("paused", "Firmware upgrade"),
        )
        .await?;
    assert_eq!(h["state"], "paused");
    assert_eq!(h["state_note"], "Firmware upgrade");
    assert_eq!(c.names("?state=paused").await?, ["ahv-01"]);
    // The same state again only changes the note; no second period.
    c.ok(
        "POST",
        &format!("/api/v2/hosts/{id}/state"),
        state("paused", "Firmware upgrade, part 2"),
    )
    .await?;
    let p = c.ok("GET", &format!("/api/v2/hosts/{id}/pauses"), None).await?;
    assert_eq!(p.as_array().map(Vec::len), Some(1), "{p}");
    assert_eq!(p[0]["ended_at"], Value::Null);
    assert_eq!(p[0]["note"], "Firmware upgrade, part 2");

    // Disabling ends the paused period; enabling clears the note.
    c.ok(
        "POST",
        &format!("/api/v2/hosts/{id}/state"),
        state("disabled", "Decommissioning"),
    )
    .await?;
    let h = c
        .ok(
            "POST",
            &format!("/api/v2/hosts/{id}/state"),
            state("enabled", "ignored"),
        )
        .await?;
    assert_eq!(h["state"], "enabled");
    assert_eq!(h["state_note"], "");
    c.ok("POST", &format!("/api/v2/hosts/{id}/state"), state("paused", ""))
        .await?;
    c.ok("POST", &format!("/api/v2/hosts/{id}/state"), state("enabled", ""))
        .await?;
    let p = c.ok("GET", &format!("/api/v2/hosts/{id}/pauses"), None).await?;
    assert_eq!(p.as_array().map(Vec::len), Some(2), "{p}");
    assert!(
        p.as_array()
            .is_some_and(|a| a.iter().all(|x| x["ended_at"].is_string())),
        "{p}"
    );

    let r = c
        .send(
            "POST",
            &format!("/api/v2/hosts/{id}/state"),
            state("paused", &"x".repeat(501)),
        )
        .await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.body);
    Ok(())
}

#[tokio::test]
async fn host_overrides_beat_folder_settings() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let hq = c.folder(1, json!({"name": "HQ", "site": {}})).await?;
    c.ok(
        "PUT",
        &format!("/api/v2/folders/{hq}/settings/check.interval_seconds"),
        Some(json!({"value": 120})),
    )
    .await?;
    let id = c
        .host(json!({"folder_id": hq, "name": "ups-01", "address": "10.20.4.1"}))
        .await?;
    let setting = |all: &Value, key: &str| {
        all.as_array()
            .and_then(|a| a.iter().find(|s| s["key"] == key).cloned())
    };
    let all = c.ok("GET", &format!("/api/v2/hosts/{id}/settings"), None).await?;
    let s = setting(&all, "check.interval_seconds").ok_or_else(|| anyhow!("missing"))?;
    assert_eq!(s["value"], 120);
    assert_eq!(
        s["source"],
        json!({"kind": "folder", "folder_id": hq, "folder_name": "HQ"})
    );
    assert_eq!(s["set_here"], false);

    c.ok(
        "PUT",
        &format!("/api/v2/hosts/{id}/settings/check.interval_seconds"),
        Some(json!({"value": 30})),
    )
    .await?;
    let all = c.ok("GET", &format!("/api/v2/hosts/{id}/settings"), None).await?;
    let s = setting(&all, "check.interval_seconds").ok_or_else(|| anyhow!("missing"))?;
    assert_eq!(s["value"], 30);
    assert_eq!(s["source"], json!({"kind": "host"}));
    assert_eq!(s["set_here"], true);
    let tz = setting(&all, "time_zone").ok_or_else(|| anyhow!("missing"))?;
    assert_eq!(tz["source"], json!({"kind": "global"}));

    let r = c
        .send(
            "PUT",
            &format!("/api/v2/hosts/{id}/settings/time_zone"),
            Some(json!({"value": "Mars/Olympus"})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.body);
    let r = c
        .send(
            "PUT",
            &format!("/api/v2/hosts/{id}/settings/nope"),
            Some(json!({"value": 1})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::NOT_FOUND, "{}", r.body);

    c.ok(
        "DELETE",
        &format!("/api/v2/hosts/{id}/settings/check.interval_seconds"),
        None,
    )
    .await?;
    let all = c.ok("GET", &format!("/api/v2/hosts/{id}/settings"), None).await?;
    let s = setting(&all, "check.interval_seconds").ok_or_else(|| anyhow!("missing"))?;
    assert_eq!(s["value"], 120);
    Ok(())
}

#[tokio::test]
async fn check_now_queues_the_hosts_checks() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let sw = c
        .host(json!({"folder_id": 1, "name": "core-sw-01", "address": "10.20.1.2"}))
        .await?;
    // No scheduler (a command, or this test): 503, not a silent no-op.
    let r = c
        .send("POST", &format!("/api/v2/hosts/{sw}/check-now"), None)
        .await?;
    assert_eq!(r.status, StatusCode::SERVICE_UNAVAILABLE, "{}", r.body);

    let ingest = sentinel_server::ingest::Ingest::start(
        c.state.store.clone(),
        sentinel_server::ingest::IngestConfig::default(),
    );
    let checks = sentinel_server::scheduler::Scheduler::start(
        c.state.store.clone(),
        c.state.settings.clone(),
        ingest,
        sentinel_server::scheduler::Probes::default(),
        sentinel_server::scheduler::SchedulerConfig::default(),
    );
    checks.reload().await;
    c.state.checks = Some(checks);
    let r = c
        .send("POST", &format!("/api/v2/hosts/{sw}/check-now"), None)
        .await?;
    assert_eq!(r.status, StatusCode::ACCEPTED, "{}", r.body);
    assert_eq!(r.body["queued"], 1);
    let r = c.send("POST", "/api/v2/hosts/999999/check-now", None).await?;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    db.drop_db().await?;
    Ok(())
}
