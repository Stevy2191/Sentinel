//! Webhooks out (phase 2, D11), against a test database (they skip without
//! one; see `scripts/test-db.sh`) and a stand-in for the other system.

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use anyhow::Result;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use secrecy::SecretString;
use sentinel_notify::Outbound;
use sentinel_notify::signed::Target;
use sentinel_probes::names::ExactNames;
use sentinel_server::accounts::breach::BreachChecker;
use sentinel_server::accounts::password::Hasher;
use sentinel_server::accounts::{Accounts, NewAccount};
use sentinel_server::api::security::default_trusted_proxies;
use sentinel_server::ingest::{CheckResult, Judge, Verdict};
use sentinel_server::secrets::{KeyRing, SecretKey};
use sentinel_server::settings::Settings;
use sentinel_server::webhooks;
use sentinel_server::{AppState, app};
use sentinel_state::HostState;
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

fn id(v: &Value) -> i64 {
    v["id"].as_i64().unwrap_or_default()
}

/// What the stand-in got: path, headers and body.
type Got = Arc<Mutex<Vec<(String, axum::http::HeaderMap, String)>>>;

/// Answers with the status in the path (`/503`), 200 otherwise.
async fn other_system() -> Result<(String, Got)> {
    let got = Got::default();
    let keep = got.clone();
    let router = axum::Router::new().fallback(move |req: Request<Body>| {
        let keep = keep.clone();
        async move {
            let (parts, body) = req.into_parts();
            let bytes = body.collect().await.map(|b| b.to_bytes()).unwrap_or_default();
            let path = parts.uri.path().to_owned();
            let status = path.trim_start_matches('/').parse().unwrap_or(200);
            let text = String::from_utf8_lossy(&bytes).into_owned();
            keep.lock().expect("no panic").push((path, parts.headers, text));
            StatusCode::from_u16(status).unwrap_or(StatusCode::OK)
        }
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let url = format!("http://{}", listener.local_addr()?);
    tokio::spawn(async move { axum::serve(listener, router).await });
    Ok((url, got))
}

fn take(got: &Got) -> Vec<(String, axum::http::HeaderMap, String)> {
    std::mem::take(&mut *got.lock().expect("no panic"))
}

/// The types of the events that arrived, in order.
fn types(got: &Got) -> Result<Vec<String>> {
    take(got)
        .iter()
        .map(|(_, _, b)| {
            Ok(serde_json::from_str::<Value>(b)?["type"]
                .as_str()
                .unwrap_or_default()
                .to_owned())
        })
        .collect()
}

async fn judge(db: &TestDb, host_id: i64, at: i64, state: HostState) -> Result<()> {
    let r = CheckResult {
        host_id,
        service: String::new(),
        at,
        verdict: Verdict::Host(state),
        output: "No answer".to_owned(),
        values: vec![],
        // One bad result is enough.
        passive: true,
    };
    Judge::default()
        .result(&db.store, &r)
        .await?
        .map_err(|s| anyhow::anyhow!("{s:?}"))?;
    Ok(())
}

async fn send(c: &Client) -> Result<usize> {
    let out = Outbound::new(ExactNames)?;
    Ok(webhooks::send_due(&c.state.store, &c.state.settings, &out).await?)
}

/// Lets what waits be due, as if time went by.
async fn later(db: &TestDb) -> Result<()> {
    sqlx::query("UPDATE webhook_deliveries SET due_at = now() WHERE state = 'queued'")
        .execute(db.store.pool())
        .await?;
    sqlx::query("UPDATE webhooks SET paused_until = NULL")
        .execute(db.store.pool())
        .await?;
    Ok(())
}

const HOOKS: &str = "/api/v2/webhooks";
const T0: i64 = 1_797_000_000;

#[tokio::test]
async fn events_arrive_signed_and_in_order() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let (url, got) = other_system().await?;
    let input = json!({
        "name": "Automation", "url": format!("{url}/in/s3cret"),
        "headers": [{"name": "Authorization", "value": "Bearer s3cret"}],
        "events": ["change.created", "problem.opened", "problem.severity", "problem.acknowledged", "problem.closed"],
        "min_severity": "high",
    });
    let made = c.ok("POST", HOOKS, Some(input)).await?;
    let key = made["key"].as_str().unwrap_or_default().to_owned();
    let path = format!("{HOOKS}/{}", id(&made["webhook"]));
    let body = json!({"folder_id": 1, "name": "core-sw-01", "check_mode": "icmp", "address": "10.20.1.5"});
    let host = id(&c.ok("POST", "/api/v2/hosts", Some(body)).await?);
    judge(&db, host, T0, HostState::Up).await?;
    judge(&db, host, T0 + 60, HostState::Down).await?;
    let problem: i64 = sqlx::query_scalar("SELECT id FROM problems WHERE closed_at IS NULL")
        .fetch_one(db.store.pool())
        .await?;
    let ack = json!({"ids": [problem], "action": "acknowledge", "note": "On it"});
    c.ok("POST", "/api/v2/problems/actions", Some(ack)).await?;
    send(&c).await?;

    let all = take(&got);
    let bodies: Vec<Value> = all
        .iter()
        .map(|g| serde_json::from_str(&g.2))
        .collect::<Result<_, _>>()?;
    let kinds: Vec<&str> = bodies.iter().filter_map(|b| b["type"].as_str()).collect();
    assert!(kinds.contains(&"change.created"), "{kinds:?}");
    assert_eq!(
        kinds[kinds.len() - 2..],
        ["problem.opened", "problem.acknowledged"]
    );
    let new = bodies
        .iter()
        .find(|b| b["data"]["object"]["type"] == "host")
        .cloned()
        .unwrap_or_default();
    assert_eq!(new["data"]["object"]["name"], "core-sw-01", "{new}");
    assert_eq!(new["data"]["by"], json!({"kind": "user", "name": "noc"}));
    let opened = &bodies[bodies.len() - 2]["data"];
    assert_eq!(opened["problem"]["id"], problem, "{opened}");
    assert_eq!(opened["problem"]["host"]["name"], "core-sw-01");
    assert_eq!(opened["text"], "No answer");
    let acked = &bodies[bodies.len() - 1]["data"];
    assert_eq!((&acked["by"], &acked["text"]), (&json!("noc"), &json!("On it")));

    // Anyone with the key can check where it came from.
    let (_, headers, text) = &all[0];
    let get = |n: &str| headers.get(n).and_then(|v| v.to_str().ok()).unwrap_or_default();
    assert_eq!(get("authorization"), "Bearer s3cret");
    let check = Target {
        url: url.clone().into(),
        headers: vec![],
        key: key.clone().into(),
    };
    let signature = check.sign(get("webhook-id"), get("webhook-timestamp").parse()?, text)?;
    assert_eq!(get("webhook-signature"), signature);

    // Less severe than it asked for, but it knows this problem.
    sqlx::query("UPDATE problems SET own_severity = 'warning' WHERE id = $1")
        .bind(problem)
        .execute(db.store.pool())
        .await?;
    judge(&db, host, T0 + 120, HostState::Up).await?;
    send(&c).await?;
    assert_eq!(types(&got)?, ["problem.closed"]);

    // The secrets are nowhere to be seen.
    let seen = [
        c.ok("GET", HOOKS, None).await?,
        c.ok("GET", &path, None).await?,
        c.ok("GET", &format!("{path}/deliveries"), None).await?,
        c.ok("GET", "/api/v2/audit?limit=50", None).await?,
    ];
    for v in &seen {
        assert!(
            !v.to_string().contains("s3cret") && !v.to_string().contains(&key),
            "{v}"
        );
    }
    assert_eq!(seen[1]["header_names"], json!(["Authorization"]));
    assert_eq!(seen[2][0]["state"], "sent", "{}", seen[2]);

    // A new key counts at once.
    let new = c.ok("POST", &format!("{path}/key"), None).await?;
    assert_ne!(new["key"], json!(key));
    c.ok("POST", &format!("{path}/test"), None).await?;
    send(&c).await?;
    let test = take(&got);
    let get = |n: &str| test[0].1.get(n).and_then(|v| v.to_str().ok()).unwrap_or_default();
    let check = Target {
        key: new["key"].as_str().unwrap_or_default().to_owned().into(),
        ..check
    };
    let signature = check.sign(get("webhook-id"), get("webhook-timestamp").parse()?, &test[0].2)?;
    assert_eq!(get("webhook-signature"), signature);
    Ok(db.drop_db().await?)
}

#[tokio::test]
async fn failures_wait_and_try_again() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let (url, got) = other_system().await?;
    let hook =
        |path: &str| json!({"name": "Hook", "url": format!("{url}{path}"), "events": ["change.created"]});
    let made = c.ok("POST", HOOKS, Some(hook("/503"))).await?;
    let path = format!("{HOOKS}/{}", id(&made["webhook"]));
    let log = format!("{path}/deliveries");
    let group = |n: &str| json!({"name": n, "description": ""});
    for n in ["One", "Two"] {
        c.ok("POST", "/api/v2/host-groups", Some(group(n))).await?;
    }
    // Its own making was the first event. Nobody there: the others wait
    // without a try of their own.
    assert_eq!(send(&c).await?, 1);
    let l = c.ok("GET", &log, None).await?;
    assert_eq!(l.as_array().map(Vec::len), Some(3), "{l}");
    assert_eq!((&l[2]["attempts"], &l[2]["status"]), (&json!(1), &json!(503)));
    assert_eq!((&l[0]["attempts"], &l[0]["state"]), (&json!(0), &json!("queued")));
    assert!(c.ok("GET", &path, None).await?["paused_until"].is_string());
    assert_eq!(send(&c).await?, 0);
    let first = take(&got);

    // Back again: all of it, in order, and the first with the same id and
    // the same body.
    c.ok("PUT", &path, Some(hook("/ok"))).await?;
    later(&db).await?;
    assert_eq!(send(&c).await?, 3);
    let again = take(&got);
    assert_eq!(first[0].1.get("webhook-id"), again[0].1.get("webhook-id"));
    assert_eq!(first[0].2, again[0].2);
    assert!(c.ok("GET", &path, None).await?["last_error"].is_null());

    // It says no: no second try, but someone can ask for one.
    c.ok("PUT", &path, Some(hook("/404"))).await?;
    c.ok("POST", "/api/v2/host-groups", Some(group("Three"))).await?;
    assert_eq!(send(&c).await?, 1);
    let l = c.ok("GET", &format!("{log}?failed=true"), None).await?;
    assert_eq!(l.as_array().map(Vec::len), Some(1), "{l}");
    let failed = id(&l[0]);
    c.ok("PUT", &path, Some(hook("/ok"))).await?;
    c.ok("POST", &format!("{log}/{failed}/resend"), None).await?;
    assert_eq!(send(&c).await?, 1);
    let r = c.send("POST", &format!("{log}/999999/resend"), None).await?;
    assert_eq!(r.status, StatusCode::CONFLICT);

    // What cannot be sent for a day is given up.
    c.ok("PUT", &path, Some(hook("/503"))).await?;
    c.ok("POST", "/api/v2/host-groups", Some(group("Four"))).await?;
    assert_eq!(send(&c).await?, 1);
    sqlx::query("UPDATE webhook_deliveries SET give_up_at = now()")
        .execute(db.store.pool())
        .await?;
    later(&db).await?;
    assert_eq!(send(&c).await?, 0);
    let l = c.ok("GET", &log, None).await?;
    assert_eq!((&l[0]["state"], &l[0]["status"]), (&json!("failed"), &json!(503)));

    // Turned off, it gets nothing and forgets what waited.
    c.ok("POST", "/api/v2/host-groups", Some(group("Five"))).await?;
    let mut off = hook("/ok");
    off["enabled"] = json!(false);
    c.ok("PUT", &path, Some(off)).await?;
    c.ok("POST", "/api/v2/host-groups", Some(group("Six"))).await?;
    take(&got);
    assert_eq!(send(&c).await?, 0);
    let l = c.ok("GET", &log, None).await?;
    assert_eq!(l[0]["state"], "canceled", "{l}");
    c.ok("DELETE", &path, None).await?;
    Ok(db.drop_db().await?)
}

#[tokio::test]
async fn settings_are_checked() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let with = |k: &str, v: Value| {
        let mut b = json!({"name": "Hook", "url": "https://a.example.org/x", "events": ["problem.opened"]});
        b[k] = v;
        b
    };
    for (field, value) in [
        ("name", json!("")),
        ("url", json!("ftp://a.example.org")),
        ("url", json!(null)),
        ("events", json!([])),
        ("events", json!(["problem.opened", "problem.exploded"])),
        ("min_severity", json!("huge")),
        ("headers", json!([{"name": "webhook-id", "value": "x"}])),
        ("headers", json!([{"name": "Authorization"}])),
    ] {
        let r = c.send("POST", HOOKS, Some(with(field, value))).await?;
        assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{field}: {}", r.body);
        assert!(
            r.body["error"]["fields"][field].is_string(),
            "{field}: {}",
            r.body
        );
    }
    let auth = json!([{"name": "Authorization", "value": "Bearer abc"}]);
    let made = c.ok("POST", HOOKS, Some(with("headers", auth))).await?;
    let path = format!("{HOOKS}/{}", id(&made["webhook"]));
    // The address and the headers stay when they are left out, but a
    // header's value never goes to another server unseen.
    let kept = json!({"name": "Hook 2", "events": ["problem.closed"]});
    let r = c.ok("PUT", &path, Some(kept)).await?;
    assert_eq!(r["server"], "https://a.example.org", "{r}");
    assert_eq!(r["header_names"], json!(["Authorization"]));
    let away = json!({"name": "Hook", "url": "https://b.example.net", "events": ["problem.closed"]});
    let r = c.send("PUT", &path, Some(away)).await?;
    assert!(r.body["error"]["fields"]["headers"].is_string(), "{}", r.body);
    let r = c.send("GET", &format!("{HOOKS}/999"), None).await?;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    // Viewers have no business here.
    sqlx::query("UPDATE user_roles SET role_id = (SELECT id FROM roles WHERE name = 'Viewer')")
        .execute(db.store.pool())
        .await?;
    let r = c.send("GET", HOOKS, None).await?;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    // Nor has someone who manages settings but is limited to one site.
    for q in [
        "INSERT INTO role_grants (role_id, permissions, everywhere) SELECT id, '{settings.manage}', true FROM roles WHERE name = 'Viewer'",
        "INSERT INTO folders (parent_id, name) VALUES (1, 'Annex')",
    ] {
        sqlx::query(q).execute(db.store.pool()).await?;
    }
    c.ok("GET", HOOKS, None).await?;
    sqlx::query(
        "INSERT INTO user_scopes (user_id, folder_id)
         SELECT u.id, f.id FROM users u, folders f WHERE f.name = 'Annex'",
    )
    .execute(db.store.pool())
    .await?;
    for (method, path, body) in [
        ("GET", HOOKS.to_owned(), None),
        ("GET", path.clone(), None),
        ("GET", format!("{path}/deliveries"), None),
        ("POST", HOOKS.to_owned(), Some(with("name", json!("Mine")))),
        ("PUT", path.clone(), Some(with("name", json!("Mine")))),
        ("POST", format!("{path}/key"), Some(json!({}))),
        ("POST", format!("{path}/test"), Some(json!({}))),
        ("DELETE", path.clone(), None),
    ] {
        let r = c.send(method, &path, body).await?;
        assert_eq!(r.status, StatusCode::FORBIDDEN, "{method} {path}: {}", r.body);
    }
    Ok(db.drop_db().await?)
}
