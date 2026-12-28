//! HTTP tests for first-run setup (task B5), against a test database
//! (they skip without one; see `scripts/test-db.sh`).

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
use sentinel_server::accounts::totp::{code_at, now_unix, step_of};
use sentinel_server::accounts::{Accounts, NewAccount};
use sentinel_server::api::security::default_trusted_proxies;
use sentinel_server::secrets::{KeyRing, SecretKey};
use sentinel_server::settings::{SettingDef, Settings};
use sentinel_server::setup::Setup;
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
    /// A client with no session, on a fresh database.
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
        Ok(Self {
            state,
            cookie: String::new(),
        })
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

    async fn step(&mut self) -> Result<Value> {
        Ok(self.ok("GET", "/api/v2/setup", None).await?["step"].clone())
    }
}

fn def(key: &str) -> Result<&'static SettingDef> {
    SettingDef::find(key).ok_or_else(|| anyhow!("no {key}"))
}

fn admin(code: &str) -> Value {
    json!({
        "code": code,
        "username": "alex",
        "display_name": "Alex Morgan",
        "email": "alex@example.org",
        "password": PASSWORD
    })
}

fn base32_decode(text: &str) -> Vec<u8> {
    let alphabet = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
    let mut out = Vec::new();
    let (mut buffer, mut bits) = (0u32, 0);
    for c in text.bytes() {
        let v = alphabet.iter().position(|&a| a == c).unwrap_or(0);
        buffer = (buffer << 5) | u32::try_from(v).unwrap_or(0);
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push(u8::try_from((buffer >> bits) & 0xff).unwrap_or(0));
        }
    }
    out
}

#[tokio::test]
async fn setup_creates_the_first_admin_with_a_second_step() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    assert_eq!(c.step().await?, "account");
    let code = Setup::new(db.store.clone())
        .new_code()
        .await?
        .ok_or_else(|| anyhow!("no code"))?;

    // Without the right code nobody can claim the server.
    let r = c
        .send("POST", "/api/v2/setup/account", Some(admin("AAAA-AAAA")))
        .await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.body);
    assert!(r.body["error"]["fields"]["code"].is_string(), "{}", r.body);
    let mut weak = admin(&code);
    weak["password"] = json!("short");
    let r = c.send("POST", "/api/v2/setup/account", Some(weak)).await?;
    assert!(r.body["error"]["fields"]["password"].is_string(), "{}", r.body);
    assert_eq!(c.step().await?, "account");

    // Dashes and case do not matter.
    let typed = code.replace('-', "").to_lowercase();
    let r = c
        .send("POST", "/api/v2/setup/account", Some(admin(&typed)))
        .await?;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
    assert_eq!(r.body["next"], "mfa_setup");
    assert_eq!(r.body["user"]["username"], "alex");
    assert_eq!(c.step().await?, "continue");

    // Setup is closed to everyone else, even with the code.
    let mut other = Client {
        state: c.state.clone(),
        cookie: String::new(),
    };
    let r = other
        .send("POST", "/api/v2/setup/account", Some(admin(&code)))
        .await?;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.body);
    assert_eq!(Setup::new(db.store.clone()).new_code().await?, None);

    // The steps after the account need the second step first.
    let r = c.send("POST", "/api/v2/setup/basics", Some(json!({}))).await?;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED, "{}", r.body);
    let setup = c.ok("POST", "/api/v2/auth/mfa/authenticator", None).await?;
    let secret = base32_decode(setup["secret"].as_str().unwrap_or_default());
    let now = format!("{:06}", code_at(&secret, step_of(now_unix())));
    let done = c
        .ok(
            "POST",
            "/api/v2/auth/mfa/authenticator/confirm",
            Some(json!({"code": now})),
        )
        .await?;
    assert_eq!(done["recovery_codes"].as_array().map(Vec::len), Some(10));

    // Step 2: server basics.
    let r = c
        .send(
            "POST",
            "/api/v2/setup/basics",
            Some(json!({"time_zone": "Mars/Olympus"})),
        )
        .await?;
    assert!(r.body["error"]["fields"]["time_zone"].is_string(), "{}", r.body);
    let r = c
        .send("POST", "/api/v2/setup/basics", Some(json!({"server_name": " "})))
        .await?;
    assert!(r.body["error"]["fields"]["server_name"].is_string(), "{}", r.body);
    let r = c
        .send(
            "POST",
            "/api/v2/setup/basics",
            Some(json!({"external_url": "monitor"})),
        )
        .await?;
    assert!(
        r.body["error"]["fields"]["external_url"].is_string(),
        "{}",
        r.body
    );
    c.ok(
        "POST",
        "/api/v2/setup/basics",
        Some(json!({
            "server_name": "Sentinel HQ",
            "external_url": "https://monitor.example.org/",
            "time_zone": "America/Chicago"
        })),
    )
    .await?;
    let s = &c.state.settings;
    assert_eq!(s.get(def("general.server_name")?).await?, json!("Sentinel HQ"));
    assert_eq!(
        s.get(def("general.external_url")?).await?,
        json!("https://monitor.example.org")
    );
    let folder = c.ok("GET", "/api/v2/folders/1/settings", None).await?;
    let tz = folder
        .as_array()
        .and_then(|a| a.iter().find(|x| x["key"] == "time_zone").cloned())
        .ok_or_else(|| anyhow!("no time zone"))?;
    assert_eq!(tz["value"], "America/Chicago");

    // Steps 3 and 4 are skipped; finishing closes setup.
    c.ok("POST", "/api/v2/setup/finish", None).await?;
    assert_eq!(c.step().await?, "done");
    let r = c.send("POST", "/api/v2/setup/finish", None).await?;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.body);

    let actions: Vec<String> = sqlx::query_scalar(
        "SELECT action || ':' || outcome FROM audit_log WHERE action LIKE 'setup.%' ORDER BY id",
    )
    .fetch_all(db.store.pool())
    .await?;
    assert_eq!(
        actions,
        [
            "setup.admin_create:denied",
            "setup.admin_create:success",
            "setup.finish:success"
        ]
    );
    Ok(())
}

#[tokio::test]
async fn wrong_codes_replace_the_code() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let code = Setup::new(db.store.clone())
        .new_code()
        .await?
        .ok_or_else(|| anyhow!("no code"))?;
    for _ in 0..5 {
        let r = c
            .send("POST", "/api/v2/setup/account", Some(admin("WRNG-CODE")))
            .await?;
        assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.body);
    }
    // The fifth wrong try replaced the code, so the old one is useless.
    let r = c
        .send("POST", "/api/v2/setup/account", Some(admin(&code)))
        .await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.body);
    // A fresh code (as `sentinel-server setup-code` prints) works.
    let fresh = Setup::new(db.store.clone())
        .new_code()
        .await?
        .ok_or_else(|| anyhow!("no code"))?;
    let r = c
        .send("POST", "/api/v2/setup/account", Some(admin(&fresh)))
        .await?;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
    Ok(())
}

#[tokio::test]
async fn only_the_setup_admin_finishes_and_existing_accounts_close_setup() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    // An account made another way (an older install) closes the account
    // step: no code is printed and /setup refuses.
    let pw = SecretString::from(PASSWORD);
    c.state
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
    assert_eq!(c.step().await?, "continue");
    assert_eq!(Setup::new(db.store.clone()).new_code().await?, None);
    let r = c
        .send("POST", "/api/v2/setup/account", Some(admin("AAAA-AAAA")))
        .await?;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.body);

    // That account is not the setup admin, so it cannot change setup.
    let r = c
        .send(
            "POST",
            "/api/v2/auth/sign-in",
            Some(json!({"username": "noc", "password": PASSWORD})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    sqlx::query("UPDATE sessions SET mfa_pending = false, mfa_at = now() WHERE mfa_pending")
        .execute(db.store.pool())
        .await?;
    let r = c.send("POST", "/api/v2/setup/finish", None).await?;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.body);
    Ok(())
}
