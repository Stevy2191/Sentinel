//! HTTP tests for the network tools (phase 4, F3), against a test database
//! (they skip without one; see `scripts/test-db.sh`). They ask this computer
//! only.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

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
use sentinel_store::roles;
use sentinel_store::testing::TestDb;
use serde_json::{Value, json};
use tower::ServiceExt;

const PASSWORD: &str = "correct horse battery staple";

struct Reply {
    status: StatusCode,
    body: Value,
}

/// Gives a user a role and scope.
async fn grant(state: &AppState, user: i64, role: i64, scope: &[i64]) -> Result<()> {
    let mut conn = state.store.pool().acquire().await?;
    roles::set_user_access(&mut conn, user, &[role], scope).await?;
    Ok(())
}

/// A signed-in user.
struct Client {
    state: AppState,
    cookie: String,
}

impl Client {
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

    async fn id(&mut self, method: &str, path: &str, body: Value) -> Result<i64> {
        let r = self.send(method, path, Some(body)).await?;
        assert_eq!(r.status, StatusCode::CREATED, "{path}: {}", r.body);
        r.body["id"].as_i64().ok_or_else(|| anyhow!("no id"))
    }
}

fn state(db: &TestDb) -> Result<AppState> {
    let store = db.store.clone();
    let settings = Settings::new(store.clone(), Arc::new(KeyRing::new(SecretKey::generate()?)));
    let accounts = Accounts::with(
        store.clone(),
        settings.clone(),
        Hasher::with_params(1024, 1)?,
        BreachChecker::with_api("http://127.0.0.1:1"),
    );
    Ok(AppState {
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
    })
}

/// Makes a local account (a Viewer) and returns its id.
async fn account(state: &AppState, username: &str) -> Result<i64> {
    let pw = SecretString::from(PASSWORD);
    let user = state
        .accounts
        .create_local(
            &NewAccount {
                username,
                display_name: "",
                email: None,
                password: &pw,
                must_change_password: false,
            },
            &Actor::system("test"),
            &Origin::default(),
        )
        .await?;
    Ok(user.0.id)
}

/// Signs in, with the second step just passed.
async fn sign_in(state: &AppState, username: &str) -> Result<Client> {
    let mut c = Client {
        state: state.clone(),
        cookie: String::new(),
    };
    let r = c
        .send(
            "POST",
            "/api/v2/auth/sign-in",
            Some(json!({"username": username, "password": PASSWORD})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    sqlx::query("UPDATE sessions SET mfa_pending = false, mfa_at = now() WHERE mfa_pending")
        .execute(state.store.pool())
        .await?;
    Ok(c)
}

/// An administrator (`noc`), signed in.
async fn admin(state: &AppState) -> Result<Client> {
    let id = account(state, "noc").await?;
    sqlx::query("UPDATE user_roles SET role_id = 1 WHERE user_id = $1")
        .bind(id)
        .execute(state.store.pool())
        .await?;
    sign_in(state, "noc").await
}

/// HQ and Annex sites with a host each: (hq, annex, hq_host, annex_host).
async fn sites(c: &mut Client) -> Result<(i64, i64, i64, i64)> {
    let hq = c
        .id(
            "POST",
            "/api/v2/folders",
            json!({"parent_id": 1, "name": "HQ", "site": {}}),
        )
        .await?;
    let annex = c
        .id(
            "POST",
            "/api/v2/folders",
            json!({"parent_id": 1, "name": "Annex", "site": {}}),
        )
        .await?;
    let hq_host = c
        .id(
            "POST",
            "/api/v2/hosts",
            json!({"folder_id": hq, "name": "core-sw-01", "address": "10.20.0.2"}),
        )
        .await?;
    let annex_host = c
        .id(
            "POST",
            "/api/v2/hosts",
            json!({"folder_id": annex, "name": "annex-sw-01", "address": "10.20.8.2"}),
        )
        .await?;
    Ok((hq, annex, hq_host, annex_host))
}

/// Starts a tool; returns the id of the run.
async fn run(c: &mut Client, tool: &str, target: &str, options: Value) -> Result<i64> {
    c.id(
        "POST",
        "/api/v2/tools/runs",
        json!({"tool": tool, "target": target, "options": options}),
    )
    .await
}

/// The run once it is over.
async fn over(c: &mut Client, id: i64) -> Result<Value> {
    for _ in 0..200 {
        let r = c.send("GET", &format!("/api/v2/tools/runs/{id}"), None).await?;
        assert_eq!(r.status, StatusCode::OK, "{}", r.body);
        if r.body["run"]["status"] != "running" {
            return Ok(r.body);
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    Err(anyhow!("run {id} does not end"))
}

/// Why a run was refused, by field.
async fn refused(c: &mut Client, tool: &str, target: &str, options: Value) -> Result<Value> {
    let ask = json!({"tool": tool, "target": target, "options": options});
    let r = c.send("POST", "/api/v2/tools/runs", Some(ask)).await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{target}: {}", r.body);
    Ok(r.body["error"]["fields"].clone())
}

#[tokio::test]
async fn runs_go_on_live_and_are_kept() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let state = state(&db)?;
    let mut c = admin(&state).await?;
    let host = c
        .id(
            "POST",
            "/api/v2/hosts",
            json!({"folder_id": 1, "name": "This server", "address": "127.0.0.1"}),
        )
        .await?;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let open = listener.local_addr()?.port();

    let ports = run(&mut c, "ports", "this server", json!({"ports": open.to_string()})).await?;
    let r = over(&mut c, ports).await?;
    assert_eq!(r["run"]["status"], "done", "{r}");
    assert_eq!(r["run"]["host"], json!({"id": host, "name": "This server"}));
    assert_eq!(r["run"]["address"], "127.0.0.1");
    assert_eq!(r["run"]["from"], Value::Null);
    assert_eq!(r["run"]["summary"], format!("1 of 1 open: {open}"));
    assert_eq!(r["found"]["ports"][0]["state"], "open");

    let path = run(&mut c, "traceroute", "127.0.0.1", json!({"with": "udp"})).await?;
    let r = over(&mut c, path).await?;
    assert_eq!(
        (&r["found"]["kind"], &r["found"]["reached"]),
        (&json!("path"), &json!(true)),
        "{r}"
    );
    assert_eq!(r["hosts"]["127.0.0.1"]["id"], host);

    let mtr = run(
        &mut c,
        "mtr",
        "127.0.0.1",
        json!({"count": 100, "every_ms": 200, "with": "udp"}),
    )
    .await?;
    tokio::time::sleep(Duration::from_millis(700)).await;
    let r = c
        .send("GET", &format!("/api/v2/tools/runs/{mtr}"), None)
        .await?
        .body;
    assert_eq!(r["run"]["status"], "running");
    assert!(r["found"]["rounds"].as_i64() > Some(0), "{r}");
    let r = c
        .send("POST", &format!("/api/v2/tools/runs/{mtr}/stop"), None)
        .await?;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    let r = over(&mut c, mtr).await?;
    assert_eq!(r["run"]["status"], "stopped");
    assert!(
        r["found"]["rounds"].as_i64() > Some(0) && r["found"]["rounds"].as_i64() < Some(100),
        "{r}"
    );

    let tls = run(&mut c, "certificate", "127.0.0.1", json!({"port": open})).await?;
    drop(listener);
    let r = over(&mut c, tls).await?;
    assert_eq!(r["run"]["status"], "failed", "{r}");
    assert!(r["run"]["error"].is_string());

    let list = c.send("GET", "/api/v2/tools/runs", None).await?.body;
    let ids: Vec<i64> = list["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|r| r["id"].as_i64())
        .collect();
    assert_eq!((ids, &list["more"]), (vec![tls, mtr, path, ports], &json!(false)));
    let list = c
        .send("GET", "/api/v2/tools/runs?tool=mtr&q=127.0", None)
        .await?
        .body;
    assert_eq!(list["items"].as_array().map(Vec::len), Some(1));
    let list = c
        .send("GET", &format!("/api/v2/tools/runs?before={path}"), None)
        .await?
        .body;
    assert_eq!(list["items"][0]["id"], ports);

    // The buttons on the page of a host are runs, too.
    let r = c
        .send("POST", &format!("/api/v2/hosts/{host}/tools/traceroute"), None)
        .await?;
    assert_eq!(
        (r.status, &r.body["reached"]),
        (StatusCode::OK, &json!(true)),
        "{}",
        r.body
    );
    let list = c
        .send("GET", "/api/v2/tools/runs?tool=traceroute", None)
        .await?
        .body;
    assert_eq!(list["items"].as_array().map(Vec::len), Some(2));

    let audited: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM audit_log WHERE action LIKE 'tools.%' AND outcome = 'success' AND target_type = 'host'",
    )
    .fetch_one(state.store.pool())
    .await?;
    assert_eq!(audited, 5);
    Ok(())
}

#[tokio::test]
async fn only_allowed_targets_are_asked() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let state = state(&db)?;
    let mut c = admin(&state).await?;
    let (hq, _, _, _) = sites(&mut c).await?;

    // Never, whoever asks.
    for target in [
        "169.254.169.254",
        "::ffff:169.254.169.254",
        "0.0.0.0",
        "224.0.0.1",
        "fe80::1",
    ] {
        let why = refused(&mut c, "ping", target, json!({})).await?;
        assert!(
            why["target"].as_str().is_some_and(|w| w.contains("never ask")),
            "{target}: {why}"
        );
    }
    let why = refused(&mut c, "dns", "example.org", json!({"server": "169.254.169.254"})).await?;
    assert!(why["server"].is_string(), "{why}");
    let why = refused(&mut c, "ping", "127.0.0.1", json!({})).await?;
    assert!(
        why["target"]
            .as_str()
            .is_some_and(|w| w.contains("Sentinel server itself"))
    );
    for (target, options) in [
        ("", json!({})),
        ("two words", json!({})),
        ("10.20.0.2", json!({"count": 0})),
    ] {
        refused(&mut c, "ping", target, options).await?;
    }

    // Ports of what is no host: only what an administrator allows.
    let ports = json!({"ports": "9"});
    let why = refused(&mut c, "ports", "192.0.2.9", ports.clone()).await?;
    assert!(
        why["target"].as_str().is_some_and(|w| w.contains("Settings")),
        "{why}"
    );
    let r = c
        .send(
            "PUT",
            "/api/v2/settings",
            Some(json!({"changes": {"tools.targets": "192.0.2.0/24 *.example.org"}})),
        )
        .await?;
    assert!(r.status.is_success(), "{}", r.body);
    let id = run(&mut c, "ports", "192.0.2.9", ports.clone()).await?;
    c.send("POST", &format!("/api/v2/tools/runs/{id}/stop"), None)
        .await?;
    let r = c
        .send(
            "PUT",
            "/api/v2/settings",
            Some(json!({"changes": {"tools.targets": "0.0.0.0/0"}})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.body);

    // Someone of one site asks the hosts of that site.
    let user = account(&state, "hq-tech").await?;
    let operator: i64 = sqlx::query_scalar("SELECT id FROM roles WHERE name = 'Operator'")
        .fetch_one(state.store.pool())
        .await?;
    grant(&state, user, operator, &[hq]).await?;
    let mut hq_tech = sign_in(&state, "hq-tech").await?;
    let id = run(&mut hq_tech, "ports", "core-sw-01", ports.clone()).await?;
    // The same words for a host elsewhere and for no host at all.
    let elsewhere = refused(&mut hq_tech, "ping", "10.20.8.2", json!({})).await?;
    assert_eq!(
        elsewhere,
        refused(&mut hq_tech, "ping", "10.20.8.3", json!({})).await?
    );
    refused(&mut hq_tech, "ports", "192.0.2.9", ports).await?;
    // They see their own runs, and the administrator all.
    let list = hq_tech.send("GET", "/api/v2/tools/runs", None).await?.body;
    assert_eq!(list["items"].as_array().map(Vec::len), Some(1));
    let theirs = run(&mut c, "ping", "10.20.0.2", json!({"count": 100})).await?;
    for (method, end) in [("GET", ""), ("POST", "/stop")] {
        let r = hq_tech
            .send(method, &format!("/api/v2/tools/runs/{theirs}{end}"), None)
            .await?;
        assert_eq!(r.status, StatusCode::NOT_FOUND);
    }
    let r = c.send("GET", &format!("/api/v2/tools/runs/{id}"), None).await?;
    assert_eq!(
        (&r.body["run"]["by"], &r.body["run"]["mine"]),
        (&json!("hq-tech"), &json!(false))
    );

    // Three at once for each person.
    for _ in 0..2 {
        run(&mut c, "ping", "10.20.0.2", json!({"count": 100})).await?;
    }
    let ask = json!({"tool": "ping", "target": "10.20.0.2"});
    let r = c.send("POST", "/api/v2/tools/runs", Some(ask.clone())).await?;
    assert_eq!(r.status, StatusCode::SERVICE_UNAVAILABLE, "{}", r.body);

    // Viewers have no tools, but may look up a maker.
    account(&state, "viewer").await?;
    let mut viewer = sign_in(&state, "viewer").await?;
    let r = viewer.send("POST", "/api/v2/tools/runs", Some(ask)).await?;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    let r = viewer.send("GET", "/api/v2/tools/runs", None).await?;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    let r = viewer
        .send("GET", "/api/v2/tools/makers?q=00:06:5b:10:20:02", None)
        .await?;
    assert_eq!(r.body[0]["maker"], "Dell Inc.");

    let denied: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM audit_log WHERE action LIKE 'tools.%' AND outcome = 'denied'",
    )
    .fetch_one(state.store.pool())
    .await?;
    assert!(denied >= 10, "{denied}");

    // What ran when Sentinel stopped.
    let mut conn = state.store.pool().acquire().await?;
    assert!(sentinel_store::tool_runs::interrupted(&mut conn).await? >= 3);
    sqlx::query("UPDATE tool_runs SET started_at = now() - interval '91 days'")
        .execute(&mut *conn)
        .await?;
    assert!(sentinel_store::tool_runs::purge(&mut conn).await? > 3);
    Ok(())
}
