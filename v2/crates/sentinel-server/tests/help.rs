//! Your own Help articles and runbooks (phase 2, F4), against a test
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

/// A tiny PNG's first bytes, in Base64.
const PICTURE: &str = "iVBORw0KGgoAAAANSUhEUg==";

#[tokio::test]
async fn articles_and_runbooks() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let all = "/api/v2/help/articles";
    let url = c
        .ok("POST", "/api/v2/help/images", Some(json!({"data": PICTURE})))
        .await?["url"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    assert_eq!(c.send("GET", &url, None).await?.status, StatusCode::OK);
    let svg = json!({"data": "PHN2ZyB4bWxucz0iIj48L3N2Zz4="});
    let r = c.send("POST", "/api/v2/help/images", Some(svg)).await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);

    let fiber =
        json!({"title": "Fiber is cut", "body": format!("Call them.\n\n![]({url})\n\n<script>x</script>")});
    let a = c.ok("POST", all, Some(fiber.clone())).await?;
    assert_eq!(a["slug"], "our-fiber-is-cut");
    let html = a["html"].as_str().unwrap_or_default();
    assert!(html.contains(&url) && !html.contains("<script"), "{html}");
    let r = c.send("POST", all, Some(fiber)).await?;
    assert!(r.body["error"]["fields"]["title"].is_string(), "{}", r.body);
    let r = c
        .send("POST", all, Some(json!({"title": "", "body": " "})))
        .await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    c.ok(
        "POST",
        all,
        Some(json!({"title": "Restart it", "body": "Turn it off and on."})),
    )
    .await?;
    // A new title keeps the address.
    let path = format!("{all}/our-fiber-is-cut");
    let new = json!({"title": "The fiber is cut", "body": "Call the provider."});
    assert_eq!(c.ok("PUT", &path, Some(new)).await?["slug"], "our-fiber-is-cut");
    assert_eq!(c.ok("GET", &path, None).await?["body"], "Call the provider.");
    assert_eq!(c.ok("GET", all, None).await?.as_array().map(Vec::len), Some(2));

    // Pictures that nothing shows go away after a day.
    sqlx::query("UPDATE help_images SET created_at = now() - INTERVAL '2 days'")
        .execute(db.store.pool())
        .await?;
    let restart = format!("{all}/our-restart-it");
    let shown = json!({"title": "Restart it", "body": format!("![]({url})")});
    c.ok("PUT", &restart, Some(shown)).await?;
    assert_eq!(c.send("GET", &url, None).await?.status, StatusCode::OK);
    let plain = json!({"title": "Restart it", "body": "Turn it off and on."});
    c.ok("PUT", &restart, Some(plain)).await?;
    assert_eq!(c.send("GET", &url, None).await?.status, StatusCode::NOT_FOUND);

    // The folder's runbook counts for its hosts; a service can have its own.
    let set = "/api/v2/folders/1/settings/help.runbook";
    let r = c.send("PUT", set, Some(json!({"value": "our-nothing"}))).await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.body);
    c.ok("PUT", set, Some(json!({"value": "our-fiber-is-cut"})))
        .await?;
    let host = id(&c
        .ok(
            "POST",
            "/api/v2/hosts",
            Some(json!({"folder_id": 1, "name": "core-sw-01", "check_mode": "icmp", "address": "10.20.1.5"})),
        )
        .await?);
    let service = id(&c
        .ok(
            "POST",
            &format!("/api/v2/hosts/{host}/services"),
            Some(json!({"name": "SSH", "kind": "tcp", "params": {"port": 22}})),
        )
        .await?);
    let problem: i64 = sqlx::query_scalar(
        "INSERT INTO problems (host_id, service, severity, output, opened_at, last_change_at)
         VALUES ($1, 'SSH', 'high', 'No answer', now(), now()) RETURNING id",
    )
    .bind(host)
    .fetch_one(db.store.pool())
    .await?;
    let of_service = format!("/api/v2/services/{service}/runbook");
    let of_problem = format!("/api/v2/problems/{problem}/runbook");
    let r = c.ok("GET", &of_problem, None).await?;
    assert_eq!(
        r,
        json!({"runbook": {"slug": "our-fiber-is-cut", "title": "The fiber is cut"}, "own": false})
    );
    c.ok("PUT", &of_service, Some(json!({"runbook": "our-restart-it"})))
        .await?;
    for path in [&of_problem, &of_service] {
        let r = c.ok("GET", path, None).await?;
        assert_eq!(
            (&r["runbook"]["title"], &r["own"]),
            (&json!("Restart it"), &json!(true))
        );
    }
    let r = c
        .send("PUT", &of_service, Some(json!({"runbook": "our-nothing"})))
        .await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);

    // One that is in use stays, and the answer says where.
    for (path, of) in [(&path, "the folder"), (&restart, "the service SSH on core-sw-01")] {
        let r = c.send("DELETE", path, None).await?;
        assert_eq!(r.status, StatusCode::CONFLICT);
        assert!(r.body.to_string().contains(of), "{}", r.body);
    }
    c.ok("PUT", &of_service, Some(json!({"runbook": null}))).await?;
    c.ok("DELETE", &restart, None).await?;
    let changes: i64 =
        sqlx::query_scalar("SELECT count(*) FROM config_changes WHERE object_type = 'help_article'")
            .fetch_one(db.store.pool())
            .await?;
    assert_eq!(changes, 6);

    // Everyone reads; only administrators write.
    sqlx::query("UPDATE user_roles SET role_id = (SELECT id FROM roles WHERE name = 'Viewer')")
        .execute(db.store.pool())
        .await?;
    c.ok("GET", all, None).await?;
    for (method, path, body) in [
        ("POST", all, json!({"title": "x", "body": "x"})),
        ("POST", "/api/v2/help/images", json!({"data": PICTURE})),
        ("PUT", path.as_str(), json!({"title": "x", "body": "x"})),
        ("PUT", of_service.as_str(), json!({"runbook": null})),
    ] {
        let r = c.send(method, path, Some(body)).await?;
        assert_eq!(r.status, StatusCode::FORBIDDEN, "{method} {path}");
    }
    c.cookie.clear();
    for path in [all, "/api/v2/help/images/1"] {
        assert_eq!(c.send("GET", path, None).await?.status, StatusCode::UNAUTHORIZED);
    }
    Ok(db.drop_db().await?)
}
