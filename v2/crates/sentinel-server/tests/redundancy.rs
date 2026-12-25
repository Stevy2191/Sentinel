//! Internet lines and redundancy of a site (phase 3, F), against a test database (they skip
//! without one; see `scripts/test-db.sh`).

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

/// Two sites, and a firewall at HQ with the ports wan1 and wan2.
struct Place {
    hq: i64,
    annex: i64,
    fw: i64,
    ports: Vec<i64>,
}

/// From now on the person only works in one site.
async fn limit_to(db: &TestDb, site: i64) -> Result<()> {
    for sql in [
        "WITH r AS (INSERT INTO roles (name) VALUES ('Site admin') RETURNING id),
              g AS (INSERT INTO role_grants (role_id, permissions, everywhere)
                    SELECT id, '{inventory.edit}', true FROM r)
         UPDATE user_roles SET role_id = (SELECT id FROM r)",
        "INSERT INTO user_scopes (user_id, folder_id) SELECT id, $1 FROM users",
    ] {
        let q = sqlx::query(sql);
        let q = if sql.contains("$1") { q.bind(site) } else { q };
        q.execute(db.store.pool()).await?;
    }
    Ok(())
}

async fn place(c: &mut Client, db: &TestDb) -> Result<Place> {
    let mut sites = Vec::new();
    for name in ["HQ", "Annex"] {
        let site = json!({"name": name, "parent_id": 1, "site": {}});
        sites.push(
            c.ok("POST", "/api/v2/folders", Some(site)).await?["id"]
                .as_i64()
                .unwrap_or(0),
        );
    }
    let host =
        json!({"name": "fw-hq-01", "folder_id": sites[0], "address": "10.20.0.1", "check": {"mode": "icmp"}});
    let fw = c.ok("POST", "/api/v2/hosts", Some(host)).await?["id"]
        .as_i64()
        .unwrap_or(0);
    let ports = sqlx::query_scalar(
        "INSERT INTO interfaces (host_id, key, name, if_index, speed_bps, admin_status, oper_status)
         SELECT $1, n, n, i, 1000000000, 'up', 'up' FROM (VALUES ('wan1', 1), ('wan2', 2)) v (n, i) RETURNING id",
    )
    .bind(fw)
    .fetch_all(db.store.pool())
    .await?;
    Ok(Place {
        hq: sites[0],
        annex: sites[1],
        fw,
        ports,
    })
}

#[tokio::test]
async fn circuits_say_how_their_port_is() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let p = place(&mut c, &db).await?;
    let url = format!("/api/v2/folders/{}/circuits", p.hq);
    let cable = json!({"name": "Cable", "provider": "Provider B", "reference": "0000-B", "phone": "555-0101",
        "used_for": "backup", "port_id": p.ports[1], "down_bps": 500_000_000, "up_bps": 50_000_000});
    let r = c.send("POST", &url, Some(cable.clone())).await?;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
    let id = r.body["id"].as_i64().unwrap_or(0);
    let fiber = json!({"name": "Fiber", "used_for": "primary", "port_id": p.ports[0]});
    assert_eq!(
        c.send("POST", &url, Some(fiber)).await?.status,
        StatusCode::CREATED
    );
    c.ok(
        "POST",
        &url,
        Some(json!({"name": "Radio", "used_for": "primary"})),
    )
    .await
    .ok();

    // Traffic, and one port that is down.
    let set = |sql: &'static str| sqlx::query(sql).execute(db.store.pool());
    set(
        "INSERT INTO device_values (host_id, metric, instance, kind, value, at)
         SELECT host_id, m, id::TEXT, 'gauge', v, now() FROM interfaces,
         (VALUES ('port.in', 100000000.0), ('port.out', 25000000.0)) t (m, v)",
    )
    .await?;
    set("UPDATE interfaces SET oper_status = 'down' WHERE name = 'wan1'").await?;
    let all = c.ok("GET", &url, None).await?;
    let short = |all: &Value| -> Vec<Value> {
        let row = |c: &Value| {
            json!([
                c["name"],
                c["state"],
                c["speed_bps"],
                c["in_bps"],
                c["load_pct"],
                c["port"]["host_name"]
            ])
        };
        all.as_array().into_iter().flatten().map(row).collect()
    };
    assert_eq!(
        short(&all),
        [
            json!(["Fiber", "down", 1_000_000_000, null, null, "fw-hq-01"]),
            json!(["Radio", "unknown", null, null, null, null]),
            // 20 % toward the site, 50 % away from it.
            json!(["Cable", "up", 500_000_000, 1e8, 50.0, "fw-hq-01"]),
        ]
    );

    // Its device does not answer: nobody knows.
    sqlx::query(
        "INSERT INTO check_status (host_id, service, state, state_type, output, status)
         VALUES ($1, '', 'DOWN', 'hard', '', '{}')",
    )
    .bind(p.fw)
    .execute(db.store.pool())
    .await?;
    let all = c.ok("GET", &url, None).await?;
    assert_eq!(short(&all)[0][1], "unknown");

    // What is not right.
    for (body, field) in [
        (json!({"name": " ", "used_for": "primary"}), "name"),
        (json!({"name": "X", "used_for": "spare"}), "used_for"),
        (
            json!({"name": "X", "used_for": "primary", "up_bps": 5}),
            "down_bps",
        ),
        (
            json!({"name": "X", "used_for": "primary", "port_id": 999}),
            "port_id",
        ),
    ] {
        let r = c.send("POST", &url, Some(body)).await?;
        assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.body);
        assert!(r.body["error"]["fields"][field].is_string(), "{}", r.body);
    }
    let twice = c
        .send(
            "POST",
            &url,
            Some(json!({"name": "cable", "used_for": "primary"})),
        )
        .await?;
    assert_eq!(twice.status, StatusCode::CONFLICT);
    let folder = c.send("GET", "/api/v2/folders/1/circuits", None).await?;
    assert_eq!(folder.status, StatusCode::CONFLICT, "the top is no site");

    // A person of the Annex sees a link of theirs, but not the device at HQ,
    // and does not lose the port by changing something else.
    let link = json!({"name": "Link to HQ", "used_for": "primary", "port_id": p.ports[1]});
    let annex = format!("/api/v2/folders/{}/circuits", p.annex);
    let made = c.send("POST", &annex, Some(link)).await?.body["id"]
        .as_i64()
        .unwrap_or(0);
    limit_to(&db, p.annex).await?;
    let one = &c.ok("GET", &annex, None).await?[0];
    assert_eq!(
        (&one["port"], &one["port_hidden"]),
        (&Value::Null, &json!(true)),
        "{one}"
    );
    assert_eq!(c.send("GET", &url, None).await?.status, StatusCode::NOT_FOUND);
    let own = format!("/api/v2/circuits/{id}");
    assert_eq!(c.send("DELETE", &own, None).await?.status, StatusCode::NOT_FOUND);
    let link = json!({"name": "Link", "used_for": "primary"});
    let now = c
        .ok("PUT", &format!("/api/v2/circuits/{made}"), Some(link))
        .await?;
    assert_eq!(
        (&now["name"], &now["port_hidden"]),
        (&json!("Link"), &json!(true))
    );
    let elsewhere = json!({"name": "Link", "used_for": "primary", "port_id": p.ports[0]});
    let r = c
        .send("PUT", &format!("/api/v2/circuits/{made}"), Some(elsewhere))
        .await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    Ok(db.drop_db().await?)
}
