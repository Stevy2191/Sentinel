//! HTTP tests for services, the checks on a host (task D5b), against a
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

    async fn host(&mut self, body: Value) -> Result<i64> {
        let r = self.send("POST", "/api/v2/hosts", Some(body)).await?;
        assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
        r.body["id"].as_i64().ok_or_else(|| anyhow!("no id"))
    }
}

async fn problem(c: &Client, host: i64, service: &str) -> Result<i64> {
    let mut conn = c.state.store.pool().acquire().await?;
    let key = sentinel_store::problems::ProblemKey {
        host_id: host,
        service,
        trigger: "",
    };
    let (id, _) =
        sentinel_store::problems::open(&mut conn, &key, "high", "down", 1_797_000_000, false, false).await?;
    sentinel_store::problems::save_status(
        &mut conn,
        host,
        service,
        &sentinel_store::problems::StatusRow {
            state: "CRITICAL",
            state_type: "hard",
            output: "CRITICAL: Connection refused on port 22.",
            last_check: Some(1_797_000_000),
            status: &json!({}),
        },
    )
    .await?;
    Ok(id)
}

async fn closed_note(c: &Client, id: i64) -> Result<Option<String>> {
    let row: (Option<String>,) = sqlx::query_as(
        "SELECT CASE WHEN closed_at IS NULL THEN NULL ELSE close_note END FROM problems WHERE id = $1",
    )
    .bind(id)
    .fetch_one(c.state.store.pool())
    .await?;
    Ok(row.0)
}

#[tokio::test]
async fn services_are_added_checked_and_edited() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let h = c
        .host(json!({"folder_id": 1, "name": "mail-01", "address": "10.20.1.25"}))
        .await?;

    // Settings are checked by the probe, field by field.
    let r = c
        .send(
            "POST",
            &format!("/api/v2/hosts/{h}/services"),
            Some(json!({"name": "SMTP", "kind": "tcp", "params": {"port": 70000, "colour": "red"}})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.body);
    let fields = r.body["error"]["fields"]
        .as_object()
        .map(|f| f.keys().cloned().collect::<Vec<_>>())
        .unwrap_or_default();
    assert_eq!(fields, vec!["params.colour", "params.port"], "{}", r.body);

    let smtp = c
        .ok(
            "POST",
            &format!("/api/v2/hosts/{h}/services"),
            Some(json!({"name": " SMTP ", "kind": "tcp", "params": {"port": 25, "expect": "ESMTP"}})),
        )
        .await?;
    assert_eq!(smtp["name"], "SMTP");
    assert_eq!(smtp["state"], "enabled");
    assert_eq!(smtp["status"], Value::Null, "pending until it runs");
    let id = smtp["id"].as_i64().ok_or_else(|| anyhow!("no id"))?;
    c.ok(
        "POST",
        &format!("/api/v2/hosts/{h}/services"),
        Some(json!({"name": "Ping", "kind": "icmp"})),
    )
    .await?;
    // One name per host, any case.
    let r = c
        .send(
            "POST",
            &format!("/api/v2/hosts/{h}/services"),
            Some(json!({"name": "smtp", "kind": "icmp"})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::CONFLICT);

    let list = c.ok("GET", &format!("/api/v2/hosts/{h}/services"), None).await?;
    let names: Vec<&str> = list
        .as_array()
        .map(|a| a.iter().filter_map(|s| s["name"].as_str()).collect())
        .unwrap_or_default();
    assert_eq!(names, vec!["Ping", "SMTP"]);

    // A rename keeps the service's results and problems.
    let p = problem(&c, h, "SMTP").await?;
    let renamed = c
        .ok(
            "PUT",
            &format!("/api/v2/services/{id}"),
            Some(json!({"name": "Mail (SMTP)", "params": {"port": 587}})),
        )
        .await?;
    assert_eq!(renamed["params"], json!({"port": 587}));
    assert_eq!(renamed["status"]["state"], "CRITICAL", "{renamed}");
    let svc: (String,) = sqlx::query_as("SELECT service FROM problems WHERE id = $1")
        .bind(p)
        .fetch_one(c.state.store.pool())
        .await?;
    assert_eq!(svc.0, "Mail (SMTP)");
    // The kind cannot change; unknown services are 404.
    let r = c
        .send("PUT", "/api/v2/services/999999", Some(json!({"name": "x"})))
        .await?;
    assert_eq!(r.status, StatusCode::NOT_FOUND);

    // Changes are in the change history, without the latest result.
    let row: (Value,) = sqlx::query_as(
        "SELECT after FROM config_changes WHERE object_type = 'service' AND object_id = $1 ORDER BY id DESC LIMIT 1",
    )
    .bind(id.to_string())
    .fetch_one(c.state.store.pool())
    .await?;
    assert_eq!(row.0["name"], "Mail (SMTP)");
    assert!(row.0.get("status").is_none());
    db.drop_db().await?;
    Ok(())
}

#[tokio::test]
async fn pausing_or_removing_a_service_closes_its_problems() -> Result<()> {
    // #30 for services.
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let h = c
        .host(json!({"folder_id": 1, "name": "srv-01", "address": "10.20.1.30"}))
        .await?;
    let ssh = c
        .ok(
            "POST",
            &format!("/api/v2/hosts/{h}/services"),
            Some(json!({"name": "SSH", "kind": "tcp", "params": {"port": 22}})),
        )
        .await?;
    let ssh = ssh["id"].as_i64().ok_or_else(|| anyhow!("no id"))?;
    let web = c
        .ok(
            "POST",
            &format!("/api/v2/hosts/{h}/services"),
            Some(json!({"name": "Web", "kind": "tcp", "params": {"port": 443}})),
        )
        .await?;
    let web = web["id"].as_i64().ok_or_else(|| anyhow!("no id"))?;
    let p_ssh = problem(&c, h, "SSH").await?;
    let p_web = problem(&c, h, "Web").await?;

    let paused = c
        .ok(
            "POST",
            &format!("/api/v2/services/{ssh}/state"),
            Some(json!({"state": "paused", "note": "rebuild"})),
        )
        .await?;
    assert_eq!(
        (paused["state"].as_str(), paused["state_note"].as_str()),
        (Some("paused"), Some("rebuild"))
    );
    assert_eq!(paused["status"], Value::Null, "result dropped");
    assert_eq!(
        closed_note(&c, p_ssh).await?.as_deref(),
        Some("Service paused: rebuild")
    );
    assert_eq!(closed_note(&c, p_web).await?, None, "other services untouched");

    let enabled = c
        .ok(
            "POST",
            &format!("/api/v2/services/{ssh}/state"),
            Some(json!({"state": "enabled", "note": "x"})),
        )
        .await?;
    assert_eq!(enabled["state_note"], "", "the note goes when enabled");

    let r = c.send("DELETE", &format!("/api/v2/services/{web}"), None).await?;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    assert_eq!(closed_note(&c, p_web).await?.as_deref(), Some("Service removed"));
    let r = c.send("GET", &format!("/api/v2/services/{web}"), None).await?;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    // A new service with the old name starts clean.
    let again = c
        .ok(
            "POST",
            &format!("/api/v2/hosts/{h}/services"),
            Some(json!({"name": "Web", "kind": "icmp"})),
        )
        .await?;
    assert_eq!(again["status"], Value::Null);
    db.drop_db().await?;
    Ok(())
}

#[tokio::test]
async fn viewers_read_but_do_not_change_services() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let h = c
        .host(json!({"folder_id": 1, "name": "web-01", "address": "10.20.1.80"}))
        .await?;
    let s = c
        .ok(
            "POST",
            &format!("/api/v2/hosts/{h}/services"),
            Some(json!({"name": "Ping", "kind": "icmp"})),
        )
        .await?;
    let s = s["id"].as_i64().ok_or_else(|| anyhow!("no id"))?;
    // Make the signed-in account a Viewer.
    sqlx::query("UPDATE user_roles SET role_id = 3")
        .execute(c.state.store.pool())
        .await?;
    c.ok("GET", &format!("/api/v2/hosts/{h}/services"), None).await?;
    c.ok("GET", &format!("/api/v2/services/{s}"), None).await?;
    for (method, path, body) in [
        (
            "POST",
            format!("/api/v2/hosts/{h}/services"),
            Some(json!({"name": "SSH", "kind": "tcp", "params": {"port": 22}})),
        ),
        (
            "PUT",
            format!("/api/v2/services/{s}"),
            Some(json!({"name": "Ping 2"})),
        ),
        (
            "POST",
            format!("/api/v2/services/{s}/state"),
            Some(json!({"state": "paused"})),
        ),
        ("DELETE", format!("/api/v2/services/{s}"), None),
    ] {
        let r = c.send(method, &path, body).await?;
        assert_eq!(r.status, StatusCode::FORBIDDEN, "{method} {path}");
    }
    db.drop_db().await?;
    Ok(())
}

#[tokio::test]
async fn website_sign_in_secrets_are_sealed_and_never_shown() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let h = c
        .host(json!({"folder_id": 1, "name": "web-01", "address": "10.20.1.80"}))
        .await?;
    let path = format!("/api/v2/hosts/{h}/services");
    let basic = json!({"url": "https://portal.example.org/", "auth": "basic", "username": "monitor"});
    let fields = |r: &Reply| {
        r.body["error"]["fields"]
            .as_object()
            .map(|f| f.keys().cloned().collect::<Vec<_>>())
            .unwrap_or_default()
    };

    // Basic sign-in needs the password.
    let r = c
        .send(
            "POST",
            &path,
            Some(json!({"name": "Portal", "kind": "http", "params": basic})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.body);
    assert_eq!(fields(&r), vec!["secrets.password"]);
    // Not over http://, not for other kinds, only known fields.
    let r = c
        .send(
            "POST",
            &path,
            Some(json!({"name": "Plain", "kind": "http",
                "params": {"url": "http://portal.example.org/", "auth": "bearer"},
                "secrets": {"token": "t", "pin": "1"}})),
        )
        .await?;
    assert_eq!(fields(&r), vec!["params.url", "secrets.pin"], "{}", r.body);
    let r = c
        .send(
            "POST",
            &path,
            Some(json!({"name": "SSH", "kind": "tcp", "params": {"port": 22}, "secrets": {"password": "x"}})),
        )
        .await?;
    assert_eq!(fields(&r), vec!["secrets"], "{}", r.body);

    let svc = c
        .ok(
            "POST",
            &path,
            Some(json!({"name": "Portal", "kind": "http", "params": basic,
                "secrets": {"password": "s3cret-pw"}})),
        )
        .await?;
    let id = svc["id"].as_i64().ok_or_else(|| anyhow!("no id"))?;
    assert_eq!(svc["secrets_set"], json!(["password"]));
    assert!(!svc.to_string().contains("s3cret-pw"));

    // Stored sealed, for this service's password only.
    let stored: (Value,) = sqlx::query_as("SELECT secrets FROM services WHERE id = $1")
        .bind(id)
        .fetch_one(c.state.store.pool())
        .await?;
    let sealed = stored.0["password"].as_str().unwrap_or_default().to_owned();
    assert!(!sealed.is_empty() && !sealed.contains("s3cret"));
    let keys = c.state.settings.key_ring();
    use secrecy::ExposeSecret;
    let opened = keys.open_str(&sentinel_server::probes::secret_context(id, "password"), &sealed)?;
    assert_eq!(opened.expose_secret(), "s3cret-pw");
    assert!(
        keys.open_str(
            &sentinel_server::probes::secret_context(id + 1, "password"),
            &sealed
        )
        .is_err(),
        "a sealed value copied to another service does not open"
    );
    assert!(
        keys.open_str(&sentinel_server::probes::secret_context(id, "token"), &sealed)
            .is_err()
    );

    // Reading never shows it; the history says it was set, not what.
    let read = c.ok("GET", &format!("/api/v2/services/{id}"), None).await?;
    assert_eq!(read["secrets_set"], json!(["password"]));
    let history: Vec<(Option<Value>,)> =
        sqlx::query_as("SELECT after FROM config_changes WHERE object_type = 'service' AND object_id = $1")
            .bind(id.to_string())
            .fetch_all(c.state.store.pool())
            .await?;
    let all = format!("{history:?}");
    assert!(!all.contains("s3cret") && !all.contains(&sealed), "{all}");
    assert!(all.contains("secrets_changed"), "{all}");

    // Editing without mentioning secrets keeps them.
    let kept = c
        .ok(
            "PUT",
            &format!("/api/v2/services/{id}"),
            Some(json!({"name": "Portal (HTTPS)", "params": basic})),
        )
        .await?;
    assert_eq!(kept["secrets_set"], json!(["password"]));
    // But not for another server: it would be sent there.
    let path = format!("/api/v2/services/{id}");
    let moved =
        |auth: &str| json!({"url": "https://other.example.org/", "auth": auth, "username": "monitor"});
    for url in [
        "https://other.example.org/",
        "https://portal.example.org:8443/",
        "/login",
    ] {
        let mut params = basic.clone();
        params["url"] = json!(url);
        let body = json!({"name": "Portal (HTTPS)", "params": params});
        let r = c.send("PUT", &path, Some(body)).await?;
        assert_eq!(fields(&r), vec!["secrets.password"], "{url}: {}", r.body);
    }
    // Nor by turning the sign-in off on the way.
    let mut plain = moved("none");
    plain.as_object_mut().map(|o| o.remove("username"));
    let r = c
        .ok(
            "PUT",
            &path,
            Some(json!({"name": "Portal (HTTPS)", "params": plain})),
        )
        .await?;
    assert_eq!(r["secrets_set"], json!([]));
    let r = c
        .send(
            "PUT",
            &path,
            Some(json!({"name": "Portal (HTTPS)", "params": moved("basic")})),
        )
        .await?;
    assert_eq!(fields(&r), vec!["secrets.password"], "{}", r.body);
    c.ok(
        "PUT",
        &path,
        Some(json!({"name": "Portal (HTTPS)", "params": basic, "secrets": {"password": "s3cret-pw"}})),
    )
    .await?;
    // Switching to a token needs one; null removes the password.
    let bearer = json!({"url": "https://portal.example.org/", "auth": "bearer"});
    let r = c
        .send(
            "PUT",
            &format!("/api/v2/services/{id}"),
            Some(json!({"name": "Portal (HTTPS)", "params": bearer})),
        )
        .await?;
    assert_eq!(fields(&r), vec!["secrets.token"], "{}", r.body);
    let switched = c
        .ok(
            "PUT",
            &format!("/api/v2/services/{id}"),
            Some(json!({"name": "Portal (HTTPS)", "params": bearer,
                "secrets": {"token": "tok-123", "password": null}})),
        )
        .await?;
    assert_eq!(switched["secrets_set"], json!(["token"]));

    // A client certificate needs its own key.
    let key = rcgen::KeyPair::generate()?;
    let cert = rcgen::CertificateParams::new(vec!["sentinel.example.org".to_owned()])?.self_signed(&key)?;
    let other = rcgen::KeyPair::generate()?;
    let mtls = json!({"url": "https://portal.example.org/", "client_cert": cert.pem()});
    let r = c
        .send(
            "PUT",
            &format!("/api/v2/services/{id}"),
            Some(json!({"name": "Portal (HTTPS)", "params": mtls, "secrets": {"client_key": other.serialize_pem()}})),
        )
        .await?;
    assert_eq!(fields(&r), vec!["secrets.client_key"], "{}", r.body);
    let done = c
        .ok(
            "PUT",
            &format!("/api/v2/services/{id}"),
            Some(json!({"name": "Portal (HTTPS)", "params": mtls, "secrets": {"client_key": key.serialize_pem()}})),
        )
        .await?;
    assert_eq!(done["secrets_set"], json!(["client_key", "token"]));
    // The stored key is checked again when only the certificate changes.
    let cert2 = rcgen::CertificateParams::new(vec!["x.example.org".to_owned()])?.self_signed(&other)?;
    let r = c
        .send(
            "PUT",
            &format!("/api/v2/services/{id}"),
            Some(json!({"name": "Portal (HTTPS)", "params": {"url": "https://portal.example.org/", "client_cert": cert2.pem()}})),
        )
        .await?;
    assert_eq!(fields(&r), vec!["secrets.client_key"], "{}", r.body);
    db.drop_db().await?;
    Ok(())
}

#[tokio::test]
async fn a_host_and_its_services_are_added_together_or_not_at_all() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let r = c
        .send(
            "POST",
            "/api/v2/hosts",
            Some(json!({
                "name": "core-sw-01", "address": "10.20.0.2",
                "services": [
                    {"name": "SSH", "kind": "tcp", "params": {"port": 22}},
                    {"name": "Port", "kind": "tcp", "params": {"port": 0}},
                    {"name": "ssh", "kind": "icmp", "params": {}},
                    {"name": "", "kind": "icmp", "params": {}},
                ],
            })),
        )
        .await?;
    assert_eq!(r.status, 422, "{}", r.body);
    let fields = &r.body["error"]["fields"];
    assert!(fields["services.0.params.port"].is_null(), "{fields}");
    for wrong in ["services.1.params.port", "services.2.name", "services.3.name"] {
        assert!(fields[wrong].is_string(), "{wrong}: {fields}");
    }
    // The refused host is not there: its name is free.
    let made = c
        .ok(
            "POST",
            "/api/v2/hosts",
            Some(json!({
                "name": "core-sw-01", "address": "10.20.0.2",
                "services": [
                    {"name": "SSH", "kind": "tcp", "params": {"port": 22}},
                    {"name": "Backup", "kind": "push", "params": {}},
                ],
            })),
        )
        .await?;
    assert_eq!(made["name"], "core-sw-01");
    assert_eq!(made["services"].as_array().map(Vec::len), Some(2));
    assert!(made["services"][1]["push"]["path"].is_string(), "{made}");
    let id = made["id"].as_i64().ok_or_else(|| anyhow!("no id"))?;
    let list = c.ok("GET", &format!("/api/v2/hosts/{id}/services"), None).await?;
    assert_eq!(list.as_array().map(Vec::len), Some(2));
    // Both are in the change history, and the address is not.
    let changes = c.ok("GET", &format!("/api/v2/hosts/{id}/changes"), None).await?;
    assert_eq!(changes["total"], 3, "{changes}");
    assert!(!changes.to_string().contains("sntp_"));

    let many: Vec<Value> = (0..=sentinel_server::hosts::MAX_NEW_SERVICES)
        .map(|n| json!({"name": format!("Port {n}"), "kind": "tcp", "params": {"port": 22}}))
        .collect();
    let r = c
        .send(
            "POST",
            "/api/v2/hosts",
            Some(json!({"name": "ahv-01", "address": "10.20.0.3", "services": many})),
        )
        .await?;
    assert_eq!(r.status, 422, "{}", r.body);
    Ok(())
}
