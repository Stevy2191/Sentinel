//! Retired hosts (phase 3, I2) against a test database
//! (they skip without one; see `scripts/test-db.sh`).

use std::net::SocketAddr;
use std::sync::Arc;

use anyhow::Result;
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

const DAY: i64 = 86_400;

impl Client {
    async fn host(&mut self, name: &str) -> Result<i64> {
        let body = json!({"folder_id": 1, "name": name, "address": "10.20.0.2"});
        let made = self.ok("POST", "/api/v2/hosts", Some(body)).await?;
        Ok(made["id"].as_i64().unwrap_or_default())
    }

    /// The names on the list, in order.
    async fn names(&mut self) -> Result<Vec<String>> {
        let list = self.ok("GET", "/api/v2/hosts/retired", None).await?;
        let items = list["items"].as_array().cloned().unwrap_or_default();
        Ok(items
            .iter()
            .filter_map(|h| h["name"].as_str().map(str::to_owned))
            .collect())
    }
}

/// The host check says this since `ago` seconds.
async fn is(db: &TestDb, host: i64, state: &str, ago: i64) -> Result<()> {
    sqlx::query(
        "INSERT INTO check_status (host_id, service, state, state_type, output, last_check, status)
         VALUES ($1, '', $2, 'hard', '', now(),
                 jsonb_build_object('last_change', extract(epoch FROM now())::bigint - $3))
         ON CONFLICT (host_id, service) DO UPDATE
         SET state = $2, last_check = now(), status = EXCLUDED.status",
    )
    .bind(host)
    .bind(state)
    .bind(ago)
    .execute(db.store.pool())
    .await?;
    Ok(())
}

async fn downtime(db: &TestDb, host: i64, from_ago: i64, to_ago: i64) -> Result<()> {
    sqlx::query(
        "WITH d AS (INSERT INTO downtimes (starts_at, ends_at, reason, author)
                    VALUES (now() - make_interval(secs => $2), now() - make_interval(secs => $3), 'Moving', 'noc')
                    RETURNING id, starts_at, ends_at)
         INSERT INTO downtime_hosts (downtime_id, host_id, starts_at, ends_at)
         SELECT id, $1, starts_at, ends_at FROM d",
    )
    .bind(host)
    .bind(from_ago as f64)
    .bind(to_ago as f64)
    .execute(db.store.pool())
    .await?;
    Ok(())
}

#[tokio::test]
async fn only_hosts_that_are_likely_gone_are_offered() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let gone = c.host("old-sw-07").await?;
    is(&db, gone, "UP", 200 * DAY).await?;
    is(&db, gone, "DOWN", 51 * DAY).await?;
    let never_up = c.host("test-vm-02").await?;
    is(&db, never_up, "DOWN", 34 * DAY).await?;
    for (name, state, days) in [
        ("not-long-enough", "DOWN", 29),
        ("up", "UP", 300),
        ("cut-off", "UNREACHABLE", 300),
    ] {
        let id = c.host(name).await?;
        is(&db, id, state, days * DAY).await?;
    }
    // Planned time does not count: neither now nor before.
    let planned = c.host("in-downtime").await?;
    is(&db, planned, "DOWN", 60 * DAY).await?;
    downtime(&db, planned, DAY, -DAY).await?;
    let was_planned = c.host("was-in-downtime").await?;
    is(&db, was_planned, "DOWN", 45 * DAY).await?;
    downtime(&db, was_planned, 50 * DAY, 20 * DAY).await?;
    // Behind something that is down, though it still says so itself.
    let behind = c.host("behind").await?;
    is(&db, behind, "DOWN", 60 * DAY).await?;
    sqlx::query("INSERT INTO host_parents (host_id, parent_id) VALUES ($1, $2)")
        .bind(behind)
        .bind(gone)
        .execute(db.store.pool())
        .await?;
    // Nobody looked for a while: Sentinel may have been off.
    let unseen = c.host("not-checked").await?;
    is(&db, unseen, "DOWN", 60 * DAY).await?;
    sqlx::query("UPDATE check_status SET last_check = now() - interval '3 days' WHERE host_id = $1")
        .bind(unseen)
        .execute(db.store.pool())
        .await?;
    let paused = c.host("paused").await?;
    c.ok(
        "POST",
        &format!("/api/v2/hosts/{paused}/state"),
        Some(json!({"state": "paused"})),
    )
    .await?;
    is(&db, paused, "DOWN", 60 * DAY).await?;

    sqlx::query("UPDATE hosts SET created_at = now() - interval '100 days' WHERE id = $1")
        .bind(gone)
        .execute(db.store.pool())
        .await?;
    assert_eq!(c.names().await?, ["old-sw-07", "test-vm-02"]);
    let list = c.ok("GET", "/api/v2/hosts/retired", None).await?;
    assert_eq!(list["days"], 30);
    let up = list["items"][0]["up_seconds"].as_i64().unwrap_or_default();
    assert!((48 * DAY..=50 * DAY).contains(&up), "{list}");
    assert_eq!(list["items"][1]["up_seconds"], Value::Null);

    // The days are a setting.
    let days = |n: i64| Some(json!({"changes": {"hosts.retired_after_days": n}}));
    c.ok("PUT", "/api/v2/settings", days(40)).await?;
    assert_eq!(c.names().await?, ["old-sw-07"]);
    let r = c.send("PUT", "/api/v2/settings", days(1)).await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    Ok(())
}

#[tokio::test]
async fn a_person_keeps_or_removes_them() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let (a, b, up) = (c.host("a").await?, c.host("b").await?, c.host("up").await?);
    is(&db, a, "DOWN", 50 * DAY).await?;
    is(&db, b, "DOWN", 40 * DAY).await?;
    is(&db, up, "UP", 40 * DAY).await?;
    let ids = |ids: &[i64]| Some(json!({ "host_ids": ids }));

    // All or none: one that came back stops it.
    let r = c
        .send("POST", "/api/v2/hosts/retired/remove", ids(&[a, up]))
        .await?;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.body);
    assert_eq!(c.names().await?, ["a", "b"]);
    let r = c.send("POST", "/api/v2/hosts/retired/remove", ids(&[])).await?;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);

    // Kept for this outage only.
    c.ok("POST", "/api/v2/hosts/retired/keep", ids(&[b])).await?;
    assert_eq!(c.names().await?, ["a"]);
    sqlx::query("UPDATE hosts SET kept_at = now() - interval '45 days' WHERE id = $1")
        .bind(b)
        .execute(db.store.pool())
        .await?;
    assert_eq!(c.names().await?, ["a", "b"], "down again since");

    c.ok("POST", "/api/v2/hosts/retired/remove", ids(&[b, a, a]))
        .await?;
    assert_eq!(c.names().await?, [""; 0]);
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM hosts WHERE id = ANY($1)")
        .bind(vec![a, b])
        .fetch_one(db.store.pool())
        .await?;
    assert_eq!(left, 0);
    let deleted: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM config_changes WHERE object_type = 'host' AND action = 'delete'",
    )
    .fetch_one(db.store.pool())
    .await?;
    assert_eq!(deleted, 2);
    Ok(())
}
