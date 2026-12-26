//! Wall jacks and the list they come from (phase 4, F2), against a test database (they skip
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
use sentinel_store::stations::{self, OnPort, Whole};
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

async fn host(c: &mut Client, folder: i64, name: &str, address: &str) -> Result<i64> {
    let host = json!({"name": name, "folder_id": folder, "address": address, "check": {"mode": "icmp"}});
    let made = c.ok("POST", "/api/v2/hosts", Some(host)).await?;
    Ok(made["id"].as_i64().unwrap_or(0))
}

/// Ports `0/1` to `0/3` of a switch.
async fn with_ports(db: &TestDb, host: i64) -> Result<Vec<i64>> {
    Ok(sqlx::query_scalar(
        "INSERT INTO interfaces (host_id, key, name, if_index, kind)
         SELECT $1, '0/' || n, '0/' || n, n, 'physical' FROM generate_series(1, 3) n RETURNING id",
    )
    .bind(host)
    .fetch_all(db.store.pool())
    .await?)
}

/// `switch port room jack` of all that is written down.
async fn all(c: &mut Client) -> Result<Vec<String>> {
    let all = c.ok("GET", "/api/v2/wall-jacks", None).await?;
    let text = |v: &Value| v.as_str().unwrap_or("?").to_owned();
    Ok(all
        .as_array()
        .into_iter()
        .flatten()
        .map(|j| {
            [
                text(&j["host"]["name"]),
                text(&j["port"]["name"]),
                text(&j["room"]),
                text(&j["jack"]),
            ]
            .join(" ")
        })
        .collect())
}

#[tokio::test]
async fn a_list_of_wall_jacks() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let core = host(&mut c, 1, "core-sw-01.example.org", "10.20.0.2").await?;
    let annex = host(&mut c, 1, "annex-acc-01", "10.20.8.2").await?;
    host(&mut c, 1, "nas-01", "10.20.10.5").await?;
    let on_core = with_ports(&db, core).await?;
    with_ports(&db, annex).await?;

    let text = "Switch,Port,Room,Jack\ncore-sw-01,0/1,118,1A-01\n10.20.0.2,port 2,,1A-02\ncore-sw-01,3,,\n\
                annex-acc-01,0/9,214,2B-09\nannex-acc-01,0/1,214,2B-01\nold-switch,1,1,1\nnas-01,1,1,1\n\
                CORE-SW-01.example.org,0/2,119,1A-03\n";
    let read = c
        .ok("POST", "/api/v2/wall-jacks/read", Some(json!({"text": text})))
        .await?;
    assert_eq!(
        [
            &read["new"],
            &read["changed"],
            &read["same"],
            &read["missing"],
            &read["wrong"]
        ],
        [3, 0, 0, 0, 4]
    );
    let wrong: Vec<_> = read["lines"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|l| l["error"].as_str())
        .collect();
    assert_eq!(
        wrong,
        [
            "This switch has no port 0/9.",
            "There is no host old-switch in Sentinel.",
            "Sentinel does not know the ports of nas-01.",
            "0/2 is on line 3 already."
        ]
    );
    // Reading saves nothing.
    assert_eq!(all(&mut c).await?, Vec::<String>::new());
    c.ok("POST", "/api/v2/wall-jacks", Some(json!({"text": text})))
        .await?;
    let first = [
        "annex-acc-01 0/1 214 2B-01",
        "core-sw-01.example.org 0/1 118 1A-01",
        "core-sw-01.example.org 0/2  1A-02",
    ];
    assert_eq!(all(&mut c).await?, first);

    // The next list has less of the core, and nothing of the annex.
    let next = "core-sw-01\t0/1\t118\t1A-77\ncore-sw-01\t0/2\t\t";
    let read = c
        .ok("POST", "/api/v2/wall-jacks/read", Some(json!({"text": next})))
        .await?;
    assert_eq!(
        [&read["new"], &read["changed"], &read["same"], &read["missing"]],
        [0, 1, 0, 1]
    );
    assert_eq!(read["lines"][0]["was"]["jack"], "1A-01");
    let done = c
        .ok(
            "POST",
            "/api/v2/wall-jacks",
            Some(json!({"text": next, "complete": true})),
        )
        .await?;
    assert_eq!(done, json!({"new": 0, "changed": 1, "forgotten": 1}));
    assert_eq!(
        all(&mut c).await?,
        [
            "annex-acc-01 0/1 214 2B-01",
            "core-sw-01.example.org 0/1 118 1A-77"
        ]
    );

    // One port by hand, and forgotten again.
    let path = format!("/api/v2/wall-jacks/{}", on_core[2]);
    c.ok("PUT", &path, Some(json!({"room": " Lobby ", "jack": ""})))
        .await?;
    assert!(
        all(&mut c)
            .await?
            .contains(&"core-sw-01.example.org 0/3 Lobby ".to_owned())
    );
    c.ok("PUT", &path, Some(json!({"room": "", "jack": ""}))).await?;
    assert_eq!(all(&mut c).await?.len(), 2);
    let r = c
        .send("PUT", &path, Some(json!({"room": "x".repeat(101), "jack": ""})))
        .await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    let r = c
        .send(
            "PUT",
            "/api/v2/wall-jacks/999999",
            Some(json!({"room": "1", "jack": ""})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    let r = c
        .send("POST", "/api/v2/wall-jacks/read", Some(json!({"text": "a,b,c"})))
        .await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    let logged: Vec<String> =
        sqlx::query_scalar("SELECT action FROM config_changes WHERE object_type = 'wall_jacks' ORDER BY id")
            .fetch_all(db.store.pool())
            .await?;
    assert_eq!(logged.len(), 4, "{logged:?}");
    drop(c);
    Ok(db.drop_db().await?)
}

/// A room or a jack finds what is plugged in there, and says it when nothing
/// is.
#[tokio::test]
async fn a_device_by_its_wall_jack() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let core = host(&mut c, 1, "core-sw-01", "10.20.0.2").await?;
    let ports = with_ports(&db, core).await?;
    let list =
        "core-sw-01,0/1,Room 118,1A-01\ncore-sw-01,0/2,Room 118,1A-02\ncore-sw-01,0/3,Room 1180,1A-01b";
    c.ok("POST", "/api/v2/wall-jacks", Some(json!({"text": list})))
        .await?;
    let pc = "02:00:00:00:00:01";
    let mut tx = db.store.pool().begin().await?;
    let on = [OnPort {
        interface_id: ports[0],
        vlan: 20,
        mac: pc.to_owned(),
    }];
    let now = jiff::Timestamp::now().as_second();
    stations::sync_macs(&mut tx, core, &on, &Whole::All, now).await?;
    tx.commit().await?;

    let found = c.ok("GET", "/api/v2/find?q=1a-01", None).await?;
    assert_eq!(found["devices"][0]["mac"], pc);
    assert_eq!(
        found["devices"][0]["place"]["jack"],
        json!({"room": "Room 118", "jack": "1A-01"})
    );
    let jacks: Vec<_> = found["jacks"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|j| j["jack"].as_str())
        .collect();
    assert_eq!(jacks, ["1A-01", "1A-01b"]);
    let found = c.ok("GET", "/api/v2/find?q=room%20118%201a-02", None).await?;
    assert_eq!(found["devices"], json!([]));
    assert_eq!(found["jacks"][0]["port"]["name"], "0/2");
    // A sign that means something to the database.
    let found = c.ok("GET", "/api/v2/find?q=1a%25", None).await?;
    assert_eq!(found["jacks"], json!([]));
    let about = c.ok("GET", &format!("/api/v2/find/{pc}"), None).await?;
    assert_eq!(about["been"][0]["jack"]["jack"], "1A-01");
    drop(c);
    Ok(db.drop_db().await?)
}

#[tokio::test]
async fn only_the_switches_of_a_persons_sites() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let mut sites = Vec::new();
    for name in ["HQ", "Annex"] {
        let site = json!({"name": name, "parent_id": 1, "site": {}});
        let made = c.ok("POST", "/api/v2/folders", Some(site)).await?;
        sites.push(made["id"].as_i64().unwrap_or(0));
    }
    let core = host(&mut c, sites[0], "core-sw-01", "10.20.0.2").await?;
    let annex = host(&mut c, sites[1], "annex-acc-01", "10.20.8.2").await?;
    let on_core = with_ports(&db, core).await?;
    with_ports(&db, annex).await?;
    let list = "core-sw-01,0/1,118,1A-01\nannex-acc-01,0/1,214,2B-01";
    c.ok("POST", "/api/v2/wall-jacks", Some(json!({"text": list})))
        .await?;

    // An administrator sees everything, whatever the sites.
    for sql in [
        "INSERT INTO roles (name) VALUES ('Site editor')",
        "INSERT INTO role_grants (role_id, permissions, everywhere) SELECT max(id), '{inventory.edit}', true FROM roles",
        "UPDATE user_roles SET role_id = (SELECT max(id) FROM roles)",
    ] {
        sqlx::query(sql).execute(db.store.pool()).await?;
    }
    sqlx::query("INSERT INTO user_scopes (user_id, folder_id) SELECT id, $1 FROM users")
        .bind(sites[1])
        .execute(db.store.pool())
        .await?;
    assert_eq!(all(&mut c).await?, ["annex-acc-01 0/1 214 2B-01"]);
    let found = c.ok("GET", "/api/v2/find?q=1A-01", None).await?;
    assert_eq!(found["jacks"], json!([]));
    let read = c
        .ok("POST", "/api/v2/wall-jacks/read", Some(json!({"text": list})))
        .await?;
    assert_eq!(
        read["lines"][0]["error"],
        "There is no host core-sw-01 in Sentinel."
    );
    let path = format!("/api/v2/wall-jacks/{}", on_core[0]);
    let r = c
        .send("PUT", &path, Some(json!({"room": "x", "jack": ""})))
        .await?;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    drop(c);
    Ok(db.drop_db().await?)
}
