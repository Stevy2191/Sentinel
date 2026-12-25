//! Changes that wait for review (phase 2, F3), against a test
//! database (they skip without one; see `scripts/test-db.sh`).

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
#[derive(Clone)]
struct Client {
    state: AppState,
    cookie: String,
    /// An API token instead of the cookie.
    token: Option<String>,
    review: bool,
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
            token: None,
            review: false,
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
        if let Some(t) = &self.token {
            b = b.header(header::AUTHORIZATION, format!("Bearer {t}"));
        } else if !self.cookie.is_empty() {
            b = b.header(header::COOKIE, &self.cookie);
        }
        if self.review {
            b = b.header("x-sentinel-review", "1");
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

impl Client {
    /// Leaves a change for review; its id.
    async fn leave(&mut self, method: &str, path: &str, body: Option<Value>) -> Result<i64> {
        let was = std::mem::replace(&mut self.review, true);
        let r = self.send(method, path, body).await?;
        self.review = was;
        assert_eq!(r.status, StatusCode::ACCEPTED, "{method} {path}: {}", r.body);
        Ok(r.body["held"].as_i64().unwrap_or_default())
    }

    async fn preview(&mut self) -> Result<Value> {
        self.ok("POST", "/api/v2/pending-changes/preview", Some(json!({})))
            .await
    }

    async fn activate(&mut self, ids: &[i64], based_on: &Value) -> Result<Reply> {
        let body = json!({ "ids": ids, "based_on": based_on });
        self.send("POST", "/api/v2/pending-changes/activate", Some(body))
            .await
    }
}

fn id(v: &Value) -> i64 {
    v["id"].as_i64().unwrap_or_default()
}

fn rule(seconds: i64) -> Value {
    json!({ "settings": { "check.interval_seconds": seconds } })
}

const RULES: &str = "/api/v2/rule-sets/checking.intervals/rules";

/// Changes are left, looked at, and activated together.
#[tokio::test]
async fn changes_wait_and_are_activated_together() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let hq = id(&c
        .ok(
            "POST",
            "/api/v2/folders",
            Some(json!({ "parent_id": 1, "name": "HQ" })),
        )
        .await?);
    let host = id(&c
        .ok(
            "POST",
            "/api/v2/hosts",
            Some(json!({ "name": "core-sw-01", "folder_id": 1, "address": "10.20.0.1" })),
        )
        .await?);

    // One that is wrong is refused at once, and does not wait.
    c.review = true;
    let r = c.send("POST", RULES, Some(rule(-1))).await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.body);
    c.review = false;

    let first = c.leave("POST", RULES, Some(rule(300))).await?;
    let second = c
        .leave(
            "POST",
            "/api/v2/hosts/bulk/apply",
            Some(json!({ "host_ids": [host], "folder_id": hq, "preview_id": "" })),
        )
        .await?;
    assert_eq!(c.ok("GET", RULES, None).await?, json!([]), "nothing is made yet");
    let list = c.ok("GET", "/api/v2/pending-changes", None).await?;
    assert_eq!(list.as_array().map(Vec::len), Some(2), "{list}");
    assert_eq!(list[0]["by"], "noc");
    assert_eq!(list[0]["mine"], true);

    let plan = c.preview().await?;
    assert_eq!(
        plan["changes"][0]["entries"][0]["action"], "rule.create",
        "{plan}"
    );
    let bulk = &plan["changes"][1]["entries"];
    assert!(bulk.to_string().contains("core-sw-01"), "{bulk}");
    assert_eq!(plan["hosts_changed"], 1);
    assert_eq!(plan["hosts"][0]["name"], "core-sw-01");
    assert_eq!(
        plan["hosts"][0]["settings"],
        json!([{ "key": "check.interval_seconds", "before": 60, "after": 300 }])
    );
    // Looking twice says the same.
    assert_eq!(c.preview().await?["based_on"], plan["based_on"]);
    assert_eq!(
        c.ok("GET", RULES, None).await?,
        json!([]),
        "looking changes nothing"
    );

    // Something else changed meanwhile: look again.
    c.ok(
        "PUT",
        &format!("/api/v2/folders/{hq}"),
        Some(json!({ "name": "Main site" })),
    )
    .await?;
    let r = c.activate(&[first, second], &plan["based_on"]).await?;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.body);
    assert_eq!(c.ok("GET", RULES, None).await?, json!([]));

    let plan = c.preview().await?;
    let r = c.activate(&[first, second], &plan["based_on"]).await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(c.ok("GET", RULES, None).await?.as_array().map(Vec::len), Some(1));
    let h = c.ok("GET", &format!("/api/v2/hosts/{host}"), None).await?;
    assert_eq!(h["folder_id"], hq, "{h}");
    assert_eq!(c.ok("GET", "/api/v2/pending-changes", None).await?, json!([]));
    let r = c.activate(&[first], &plan["based_on"]).await?;
    assert_eq!(r.status, StatusCode::NOT_FOUND, "decided already");

    let log = c.ok("GET", "/api/v2/audit?search=pending_change", None).await?;
    let said: Vec<_> = log
        .as_array()
        .into_iter()
        .flatten()
        .map(|e| &e["action"])
        .collect();
    assert_eq!(
        said,
        [
            "pending_change.activate",
            "pending_change.add",
            "pending_change.add"
        ]
    );
    let (kept,): (i64,) = sqlx::query_as("SELECT count(op) FROM pending_changes")
        .fetch_one(db.store.pool())
        .await?;
    assert_eq!(kept, 0, "what was decided is forgotten");
    assert_eq!(db.store.verify_audit_chain().await?, None);
    db.drop_db().await?;
    Ok(())
}

/// All or none: one that cannot be done stops the rest, until it is
/// discarded.
#[tokio::test]
async fn one_that_cannot_be_done_stops_all() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let folder = json!({ "parent_id": 1, "name": "HQ" });
    let a = c.leave("POST", "/api/v2/folders", Some(folder.clone())).await?;
    let b = c.leave("POST", "/api/v2/folders", Some(folder)).await?;
    let plan = c.preview().await?;
    assert_eq!(plan["changes"][0]["why"], Value::Null);
    assert!(plan["changes"][1]["why"].is_string(), "{plan}");
    assert_eq!(plan["changes"][1]["entries"], json!([]));
    let r = c.activate(&[a, b], &plan["based_on"]).await?;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.body);
    let folders = c.ok("GET", "/api/v2/folders", None).await?;
    assert_eq!(folders.as_array().map(Vec::len), Some(1), "{folders}");
    c.ok("DELETE", &format!("/api/v2/pending-changes/{b}"), None)
        .await?;
    let plan = c.preview().await?;
    let r = c.activate(&[a], &plan["based_on"]).await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    db.drop_db().await?;
    Ok(())
}

/// With "review every change" everything of the configuration waits. A
/// token cannot activate, and what a token left needs the second step.
#[tokio::test]
async fn every_change_can_wait() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let channel = json!({ "kind": "webhook", "name": "Desk", "settings": { "url": "https://desk.example.org/hook/sesame" } });
    c.ok(
        "PUT",
        "/api/v2/settings",
        Some(json!({ "changes": { "changes.review_all": true } })),
    )
    .await?;
    for (method, path, body) in [
        ("POST", RULES, rule(300)),
        ("POST", "/api/v2/folders", json!({ "parent_id": 1, "name": "HQ" })),
        (
            "PUT",
            "/api/v2/folders/1/settings/check.interval_seconds",
            json!({ "value": 120 }),
        ),
        ("POST", "/api/v2/tags/groups", json!({ "name": "Rack" })),
        ("POST", "/api/v2/host-groups", json!({ "name": "Core" })),
        ("POST", "/api/v2/alert-channels", channel),
        (
            "PUT",
            "/api/v2/alert-templates/problem",
            json!({ "subject": "Hello", "body": "It broke" }),
        ),
    ] {
        let r = c.send(method, path, Some(body)).await?;
        assert_eq!(r.status, StatusCode::ACCEPTED, "{method} {path}: {}", r.body);
    }
    // Hosts are added as ever.
    c.ok(
        "POST",
        "/api/v2/hosts",
        Some(json!({ "name": "core-sw-01", "folder_id": 1, "address": "10.20.0.1" })),
    )
    .await?;
    let plan = c.preview().await?;
    assert!(!plan.to_string().contains("sesame"), "secrets stay secret");
    let (sealed,): (String,) = sqlx::query_as("SELECT string_agg(op, ' ') FROM pending_changes")
        .fetch_one(db.store.pool())
        .await?;
    assert!(!sealed.contains("sesame"));

    let made = c
        .ok(
            "POST",
            "/api/v2/tokens",
            Some(json!({ "name": "script", "scope": "write" })),
        )
        .await?;
    let mut script = c.clone();
    script.token = made["token"].as_str().map(str::to_owned);
    let r = script
        .send(
            "POST",
            "/api/v2/folders",
            Some(json!({ "parent_id": 1, "name": "Annex" })),
        )
        .await?;
    assert_eq!(r.status, StatusCode::ACCEPTED, "{}", r.body);
    let plan = c.preview().await?;
    let ids: Vec<i64> = plan["changes"].as_array().into_iter().flatten().map(id).collect();
    assert_eq!(ids.len(), 8, "{plan}");
    assert!(
        plan["changes"]
            .as_array()
            .into_iter()
            .flatten()
            .all(|c| c["why"].is_null()),
        "{plan}"
    );
    let r = script.activate(&ids, &plan["based_on"]).await?;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "a token cannot activate");

    sqlx::query("UPDATE sessions SET mfa_at = now() - interval '1 hour'")
        .execute(db.store.pool())
        .await?;
    let r = c.activate(&ids[7..], &plan["based_on"]).await?;
    assert_eq!(r.body["error"]["code"], "mfa_step_up_required", "{}", r.body);
    sqlx::query("UPDATE sessions SET mfa_at = now()")
        .execute(db.store.pool())
        .await?;
    let r = c.activate(&ids, &plan["based_on"]).await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let channels = c.ok("GET", "/api/v2/alert-channels", None).await?;
    assert!(channels.to_string().contains("Desk"), "{channels}");

    // Somebody who may not change them sees nothing.
    c.leave("DELETE", "/api/v2/alert-templates/problem", None).await?;
    sqlx::query("UPDATE user_roles SET role_id = (SELECT id FROM roles WHERE name = 'Viewer')")
        .execute(db.store.pool())
        .await?;
    let r = c.preview().await?;
    assert!(
        r["changes"][0]["why"].is_string(),
        "their own, but not to activate: {r}"
    );
    sqlx::query("UPDATE pending_changes SET by_id = by_id + 1 WHERE state = 'waiting'")
        .execute(db.store.pool())
        .await?;
    assert_eq!(c.ok("GET", "/api/v2/pending-changes", None).await?, json!([]));
    db.drop_db().await?;
    Ok(())
}

/// A rule for some checks changes nothing of their host, and that is said.
#[tokio::test]
async fn a_rule_for_some_checks_says_which() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let host = json!({ "name": "core-sw-01", "folder_id": 1, "address": "10.20.0.1" });
    let host = id(&c.ok("POST", "/api/v2/hosts", Some(host)).await?);
    let path = format!("/api/v2/hosts/{host}/services");
    for (name, port) in [("Web page", 443), ("Mail", 25)] {
        let service = json!({ "name": name, "kind": "tcp", "params": { "port": port } });
        c.ok("POST", &path, Some(service)).await?;
    }
    let slower = json!({ "check_name": "^web", "check_types": ["tcp"], "settings": { "check.interval_seconds": 300 } });
    c.leave("POST", RULES, Some(slower)).await?;
    assert_eq!(
        c.preview().await?["hosts"][0]["settings"],
        json!([{ "check": "Web page", "key": "check.interval_seconds", "before": 60, "after": 300 }])
    );
    Ok(db.drop_db().await?)
}
