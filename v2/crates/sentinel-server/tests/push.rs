//! HTTP tests for push checks (task D8): the URL token, pings with a
//! status, message and value, rate limits and token replacement, against a
//! test database (they skip without one; see `scripts/test-db.sh`).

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
        let push = sentinel_server::push::PushIntake::new(sentinel_server::ingest::Ingest::start(
            store.clone(),
            sentinel_server::ingest::IngestConfig::default(),
        ));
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

    /// A request without the session (a cron job).
    async fn anon(&mut self, method: &str, path: &str, body: Option<Value>) -> Result<Reply> {
        let cookie = std::mem::take(&mut self.cookie);
        let r = self.send(method, path, body).await;
        self.cookie = cookie;
        r
    }

    async fn ok(&mut self, method: &str, path: &str, body: Option<Value>) -> Result<Value> {
        let r = self.send(method, path, body).await?;
        assert!(r.status.is_success(), "{method} {path}: {} {}", r.status, r.body);
        Ok(r.body)
    }

    async fn host(&mut self, body: Value) -> Result<i64> {
        let r = self.send("POST", "/api/v2/hosts", Some(body)).await?;
        assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
        r.body["id"].as_i64().ok_or_else(|| anyhow!("no id"))
    }
}

async fn status(c: &Client, host: i64, svc: &str) -> Result<Value> {
    c.state
        .push
        .ingest
        .as_ref()
        .ok_or_else(|| anyhow!("no ingest"))?
        .flush()
        .await;
    let mut conn = c.state.store.pool().acquire().await?;
    Ok(sentinel_store::problems::status(&mut conn, host, svc)
        .await?
        .unwrap_or(Value::Null))
}

#[tokio::test]
async fn pings_record_status_message_and_value() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let h = c
        .host(json!({"folder_id": 1, "name": "backup-01", "address": "10.20.1.30"}))
        .await?;
    let bad = c
        .send(
            "POST",
            &format!("/api/v2/hosts/{h}/services"),
            Some(json!({"name": "Backup", "kind": "push", "params": {"period_seconds": 5}})),
        )
        .await?;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", bad.body);
    let made = c
        .ok(
            "POST",
            &format!("/api/v2/hosts/{h}/services"),
            Some(
                json!({"name": "Backup", "kind": "push", "params": {"period_seconds": 86400, "unit": "GB"}}),
            ),
        )
        .await?;
    let id = made["id"].as_i64().ok_or_else(|| anyhow!("no id"))?;
    let token = made["push"]["token"]
        .as_str()
        .ok_or_else(|| anyhow!("no token: {made}"))?
        .to_owned();
    let path = made["push"]["path"].as_str().unwrap_or_default().to_owned();
    assert_eq!(path, format!("/api/v2/push/{token}"));
    assert_eq!(made["push"]["last_ping"], Value::Null);

    // The token is shown once: never on read, never in the change history,
    // and only its hash is stored.
    let read = c.ok("GET", &format!("/api/v2/services/{id}"), None).await?;
    assert_eq!(read["push"], json!({"last_ping": null}), "{read}");
    let history: Vec<(Value,)> =
        sqlx::query_as("SELECT after FROM config_changes WHERE object_type = 'service' AND object_id = $1")
            .bind(id.to_string())
            .fetch_all(c.state.store.pool())
            .await?;
    assert!(!format!("{history:?}").contains(&token));
    let stored: (Vec<u8>,) = sqlx::query_as("SELECT push_token_hash FROM services WHERE id = $1")
        .bind(id)
        .fetch_one(c.state.store.pool())
        .await?;
    assert_eq!(stored.0.len(), 32);

    // A plain GET from cron, no sign-in.
    let r = c.anon("GET", &path, None).await?;
    assert_eq!(
        (r.status, r.body["recorded"].as_bool()),
        (StatusCode::OK, Some(true)),
        "{}",
        r.body
    );
    let s = status(&c, h, "Backup").await?;
    assert_eq!(
        (s["state"].as_str(), s["output"].as_str()),
        (Some("OK"), Some("OK: Ping received.")),
        "{s}"
    );
    let read = c.ok("GET", &format!("/api/v2/services/{id}"), None).await?;
    assert!(read["push"]["last_ping"].is_string(), "{read}");

    // A bad run reports in with an exit code and a message: HARD at once.
    let r = c
        .anon(
            "GET",
            &format!("{path}?status=2&msg=Disk%20full&value=12.5"),
            None,
        )
        .await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let s = status(&c, h, "Backup").await?;
    assert_eq!(
        (
            s["state"].as_str(),
            s["state_type"].as_str(),
            s["output"].as_str()
        ),
        (
            Some("CRITICAL"),
            Some("hard"),
            Some("CRITICAL: Disk full (value 12.5 GB).")
        ),
        "{s}"
    );
    // JSON works too.
    let r = c
        .anon(
            "POST",
            &path,
            Some(json!({"status": "ok", "message": "Backup finished", "value": 40})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(status(&c, h, "Backup").await?["state"], "OK");

    // Wrong fields and unknown tokens.
    let r = c.anon("GET", &format!("{path}?status=great"), None).await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.body);
    let r = c.anon("GET", "/api/v2/push/sntp_nope", None).await?;
    assert_eq!(r.status, StatusCode::NOT_FOUND);

    // Paused: answered, not recorded.
    c.ok(
        "POST",
        &format!("/api/v2/services/{id}/state"),
        Some(json!({"state": "paused"})),
    )
    .await?;
    let r = c.anon("GET", &path, None).await?;
    assert_eq!(
        (r.status, r.body["recorded"].as_bool()),
        (StatusCode::OK, Some(false)),
        "{}",
        r.body
    );
    c.ok(
        "POST",
        &format!("/api/v2/services/{id}/state"),
        Some(json!({"state": "enabled"})),
    )
    .await?;

    // A new token: the old URL stops working at once.
    let fresh = c
        .ok("POST", &format!("/api/v2/services/{id}/push-token"), None)
        .await?;
    let new_path = fresh["path"].as_str().unwrap_or_default().to_owned();
    assert_ne!(new_path, path);
    assert_eq!(c.anon("GET", &path, None).await?.status, StatusCode::NOT_FOUND);
    assert_eq!(c.anon("GET", &new_path, None).await?.status, StatusCode::OK);
    let tcp = c
        .ok(
            "POST",
            &format!("/api/v2/hosts/{h}/services"),
            Some(json!({"name": "SSH", "kind": "tcp", "params": {"port": 22}})),
        )
        .await?;
    assert!(tcp.get("push").is_none(), "{tcp}");
    let r = c
        .send(
            "POST",
            &format!("/api/v2/services/{}/push-token", tcp["id"]),
            None,
        )
        .await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    db.drop_db().await?;
    Ok(())
}

#[tokio::test]
async fn pings_and_guesses_are_rate_limited() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let h = c
        .host(json!({"folder_id": 1, "name": "cron-01", "address": "10.20.1.31"}))
        .await?;
    let made = c
        .ok(
            "POST",
            &format!("/api/v2/hosts/{h}/services"),
            Some(json!({"name": "Cron", "kind": "push"})),
        )
        .await?;
    let path = made["push"]["path"].as_str().unwrap_or_default().to_owned();
    for _ in 0..sentinel_server::push::PINGS_PER_MINUTE {
        assert_eq!(c.anon("GET", &path, None).await?.status, StatusCode::OK);
    }
    assert_eq!(
        c.anon("GET", &path, None).await?.status,
        StatusCode::TOO_MANY_REQUESTS
    );
    // Guessing tokens: blocked after a few, even for a real one.
    let fake = format!("/api/v2/push/sntp_{}", "A".repeat(43));
    for _ in 0..sentinel_server::push::MISSES_PER_MINUTE {
        assert_eq!(c.anon("GET", &fake, None).await?.status, StatusCode::NOT_FOUND);
    }
    assert_eq!(
        c.anon("GET", &fake, None).await?.status,
        StatusCode::TOO_MANY_REQUESTS
    );
    db.drop_db().await?;
    Ok(())
}
