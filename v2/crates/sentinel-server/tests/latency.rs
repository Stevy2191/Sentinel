//! The Latency page (phase 4, F5), against a test database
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
    async fn new(db: &TestDb, name: &str, role: i32) -> Result<Self> {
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
                    username: name,
                    display_name: "",
                    email: None,
                    password: &pw,
                    must_change_password: false,
                },
                &Actor::system("test"),
                &Origin::default(),
            )
            .await?;
        sqlx::query(
            "UPDATE user_roles SET role_id = $2 WHERE user_id = (SELECT id FROM users WHERE username = $1)",
        )
        .bind(name)
        .bind(role)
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
                Some(json!({"username": name, "password": PASSWORD})),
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

/// A host and a latency check on it.
async fn target(c: &mut Client, host: &str, params: Value) -> Result<(i64, i64)> {
    let body = json!({"folder_id": 1, "name": host, "address": "10.20.0.1"});
    let host = c.ok("POST", "/api/v2/hosts", Some(body)).await?["id"]
        .as_i64()
        .unwrap_or_default();
    let body = json!({"name": "ISP gateway", "kind": "latency", "params": params});
    let id = c
        .ok("POST", &format!("/api/v2/hosts/{host}/services"), Some(body))
        .await?["id"]
        .as_i64()
        .unwrap_or_default();
    Ok((host, id))
}

#[tokio::test]
async fn minutes_become_a_band() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db, "noc", 1).await?;
    let site = c
        .ok(
            "POST",
            "/api/v2/folders",
            Some(json!({"parent_id": 1, "name": "HQ", "site": {}})),
        )
        .await?["id"]
        .as_i64()
        .unwrap_or_default();
    let circuit = c
        .ok(
            "POST",
            &format!("/api/v2/folders/{site}/circuits"),
            Some(json!({"name": "Fiber A", "used_for": "primary"})),
        )
        .await?["id"]
        .clone();
    let all = c.ok("GET", "/api/v2/circuits", None).await?;
    assert_eq!(
        all,
        json!([{"id": circuit, "name": "Fiber A", "site": "HQ", "host_id": null}])
    );

    let (host, id) = target(
        &mut c,
        "fw-hq-01",
        json!({"target": "198.51.100.1", "circuit": circuit, "warn_loss_pct": 5}),
    )
    .await?;
    let list = c.ok("GET", "/api/v2/latency", None).await?;
    let t = &list["targets"][0];
    assert_eq!(
        (&t["id"], &t["now"], &t["points"]),
        (&json!(id), &Value::Null, &json!([]))
    );
    assert_eq!(
        (&t["address"], &t["circuit"]),
        (&json!("198.51.100.1"), &json!("Fiber A, HQ"))
    );
    assert_eq!(
        t["limits"],
        json!({"warn_rtt_ms": 100, "crit_rtt_ms": 500, "warn_loss_pct": 5, "crit_loss_pct": 50})
    );

    // Two minutes; nothing came back in the second.
    sqlx::query(
        "WITH s AS (INSERT INTO series (host_id, service, metric, instance, kind, unit)
                    SELECT $1, 'ISP gateway', m, '', 'gauge', '' FROM unnest(ARRAY['loss', 'rtt_min', 'rtt_median', 'rtt_max', 'jitter']) m
                    RETURNING id, metric)
         INSERT INTO metrics (series_id, at, value)
         SELECT id, date_trunc('minute', now()) - INTERVAL '2 minutes',
                CASE metric WHEN 'loss' THEN 5 WHEN 'rtt_min' THEN 4 WHEN 'rtt_median' THEN 4.5 WHEN 'rtt_max' THEN 20 ELSE 1 END FROM s
         UNION ALL SELECT id, date_trunc('minute', now()) - INTERVAL '1 minute', 100 FROM s WHERE metric = 'loss'",
    )
    .bind(host)
    .execute(c.state.store.pool())
    .await?;
    let list = c.ok("GET", "/api/v2/latency?hours=1", None).await?;
    let t = &list["targets"][0];
    assert_eq!(list["step"], json!(60));
    let without_time = |p: &Value| {
        let mut p = p.clone();
        if let Some(o) = p.as_object_mut() {
            o.remove("at");
        }
        p
    };
    let broken = json!({"best": null, "typical": null, "worst": null, "jitter": null, "lost": 100.0});
    assert_eq!(
        t["points"]
            .as_array()
            .map(|p| p.iter().map(without_time).collect::<Vec<_>>()),
        Some(vec![
            json!({"best": 4.0, "typical": 4.5, "worst": 20.0, "jitter": 1.0, "lost": 5.0}),
            broken.clone()
        ])
    );
    assert_eq!(without_time(&t["now"]), broken);

    // Longer times come from the averages.
    let to = t["points"][1]["at"].as_i64().unwrap_or_default() + 120;
    for (span, step) in [(86_400, 300), (30 * 86_400, 3600), (365 * 86_400, 86_400)] {
        let one = c
            .ok(
                "GET",
                &format!("/api/v2/latency/{id}?from={}&to={to}", to - span),
                None,
            )
            .await?;
        assert_eq!(one["step"], json!(step));
        let points = one["targets"][0]["points"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        assert!(
            points.iter().any(|p| p["best"] == json!(4.0)),
            "{step}: {points:?}"
        );
    }
    let r = c
        .send("GET", &format!("/api/v2/latency/{id}?from=5&to=5"), None)
        .await?;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    let r = c.send("GET", "/api/v2/latency/999?from=5&to=6", None).await?;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    Ok(())
}

#[tokio::test]
async fn others_do_not_see_it() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db, "noc", 1).await?;
    let (_, id) = target(&mut c, "fw-hq-01", json!({})).await?;
    // No address of its own: the host's.
    let list = c.ok("GET", "/api/v2/latency", None).await?;
    assert_eq!(list["targets"][0]["address"], json!("10.20.0.1"));

    let mut viewer = Client::new(&db, "sam", 3).await?;
    let site = c
        .ok(
            "POST",
            "/api/v2/folders",
            Some(json!({"parent_id": 1, "name": "Annex", "site": {}})),
        )
        .await?["id"]
        .as_i64()
        .unwrap_or_default();
    sqlx::query(
        "INSERT INTO user_scopes (user_id, folder_id) SELECT id, $1 FROM users WHERE username = 'sam'",
    )
    .bind(site)
    .execute(c.state.store.pool())
    .await?;
    let list = viewer.ok("GET", "/api/v2/latency", None).await?;
    assert_eq!(list["targets"], json!([]));
    let r = viewer
        .send("GET", &format!("/api/v2/latency/{id}?from=5&to=6"), None)
        .await?;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    Ok(())
}
