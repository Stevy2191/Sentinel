//! People's own device profiles (phase 3, C6), against a test database (they skip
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
use sentinel_simdevice::{Access, Cell, Device, serve};
use sentinel_store::audit::{Actor, Origin};
use sentinel_store::snmp_devices::{self, SnmpDevice};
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

const URL: &str = "/api/v2/device-profiles";

const DOOR: &str = r#"
format: 1
id: door-controller
name: Door controller
about: The doors of HQ.
extends: generic
match:
  - object_id: 1.3.6.1.4.1.32473.9
checks:
  # The battery behind the panel.
  battery:
    name: Battery
    metric: door_battery
    unit: V
    recommend: watch
    snmp: { value: 1.3.6.1.4.1.32473.9.1.0, scale: 0.1 }
    thresholds: { low: { warning: 12, critical: 11 } }
"#;

const DOOR_TWO: &str = r"
format: 1
id: door-controller-two
name: Door controller with two doors
extends: door-controller
match:
  - object_id: 1.3.6.1.4.1.32473.9.2
";

/// The profiles are one for the whole program, so this is one test.
#[tokio::test]
async fn own_profiles_are_looked_at_tried_and_used() -> Result<()> {
    use sentinel_simdevice::Value as V;
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let sim = Device::from_text(include_str!(
        "../../sentinel-simdevice/devices/edgeswitch.snmprec"
    ))?;
    let sim = serve("127.0.0.1:0".parse()?, sim, Access::community("site-ro")).await?;
    let battery = "1.3.6.1.4.1.32473.9.1.0";
    sim.device.set(battery, Cell::Fixed(V::Integer(115)))?;
    let door = c
        .ok(
            "POST",
            "/api/v2/hosts",
            Some(
                json!({"name": "door-01", "folder_id": 1, "address": "10.20.0.7", "check": {"mode": "icmp"}}),
            ),
        )
        .await?["id"]
        .as_i64()
        .unwrap_or_default();
    let site = json!({"name": "site", "kind": "snmp_v2c", "community": "site-ro", "folders": [1]});
    let credential = c.ok("POST", "/api/v2/credentials", Some(site)).await?["id"]
        .as_i64()
        .unwrap_or_default();
    c.ok(
        "PUT",
        &format!("/api/v2/hosts/{door}/settings/snmp.port"),
        Some(json!({"value": sim.addr.port()})),
    )
    .await?;
    let try_it = json!({"host_id": door, "source": DOOR});
    let r = c
        .send("POST", &format!("{URL}/test"), Some(try_it.clone()))
        .await?;
    assert_eq!(r.status, StatusCode::CONFLICT, "it never answered: {}", r.body);
    let mut conn = db.store.pool().acquire().await?;
    sqlx::query("UPDATE hosts SET address = '127.0.0.1' WHERE id = $1")
        .bind(door)
        .execute(&mut *conn)
        .await?;
    snmp_devices::answered(&mut conn, door, credential).await?;
    let known = SnmpDevice {
        profile: Some("generic".to_owned()),
        object_id: Some("1.3.6.1.4.1.32473.9.2.1".to_owned()),
        description: Some("Door controller 3000".to_owned()),
        looked_at: Some(1),
        ..SnmpDevice::default()
    };
    snmp_devices::looked(&mut conn, door, &known).await?;

    // What it would do, and what it gets from the device. Nothing is saved.
    let preview = format!("{URL}/preview");
    let p = c.ok("POST", &preview, Some(json!({"source": DOOR}))).await?;
    assert_eq!(
        (&p["id"], &p["replaces"], &p["hosts_total"]),
        (&json!("door-controller"), &json!(false), &json!(1)),
        "{p:#}"
    );
    assert_eq!(p["hosts"][0]["name"], "door-01");
    assert_eq!(p["hosts"][0]["profile"]["name"], "Any SNMP device");
    let own: Vec<&Value> = p["checks"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|c| c["id"] == "battery")
        .collect();
    assert_eq!(
        (&own[0]["thresholds"]["low"]["critical"], &own[0]["reads"]),
        (&json!(11.0), &json!([battery]))
    );
    let r = c.ok("POST", &format!("{URL}/test"), Some(try_it)).await?;
    assert_eq!(r["ok"], true, "{r:#}");
    let got = r["values"].as_array().into_iter().flatten();
    let got: Vec<(&Value, &Value)> = got
        .filter(|v| v["name"] == "Battery")
        .map(|v| (&v["value"], &v["state"]))
        .collect();
    assert_eq!(got, [(&json!(11.5), &json!("warning"))]);
    let find =
        |all: &Value, id: &str| -> Option<Value> { all.as_array()?.iter().find(|p| p["id"] == id).cloned() };
    assert_eq!(find(&c.ok("GET", URL, None).await?, "door-controller"), None);

    // A mistake is named; an id is for ever; those that ship stay.
    let bad = DOOR.replace("recommend: watch", "recommend: always");
    let r = c.send("POST", &preview, Some(json!({"source": bad}))).await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    let why = r.body["error"]["fields"]["source"].to_string();
    assert!(why.contains("always"), "{why}");
    let own = format!("{URL}/door-controller");
    for (path, source) in [
        (format!("{URL}/another"), DOOR.to_owned()),
        (
            format!("{URL}/fortigate"),
            DOOR.replace("id: door-controller", "id: fortigate"),
        ),
        (format!("{URL}/door-controller-two"), DOOR_TWO.to_owned()),
    ] {
        let r = c.send("PUT", &path, Some(json!({"source": source}))).await?;
        assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{path}: {}", r.body);
    }

    // Hidden: it is there, and no device gets it.
    c.ok("PUT", &own, Some(json!({"source": DOOR, "hidden": true})))
        .await?;
    let object = "1.3.6.1.4.1.32473.9.2.1".parse().map_err(anyhow::Error::msg)?;
    let picked = || {
        let all = sentinel_server::devices::profiles::current();
        all.pick(Some(&object), "", &[]).map(|p| p.profile.id.clone())
    };
    assert_eq!(picked().as_deref(), Some("generic"));
    let before = sentinel_server::devices::profiles::generation();
    c.ok("PUT", &own, Some(json!({"source": DOOR}))).await?;
    assert_eq!(picked().as_deref(), Some("door-controller"));
    assert!(sentinel_server::devices::profiles::generation() > before);
    let detail = c.ok("GET", &own, None).await?;
    assert_eq!(
        (&detail["source"], &detail["own"], &detail["saved_by"]),
        (&json!(DOOR), &json!(true), &json!("noc")),
        "with its comments"
    );
    let two = format!("{URL}/door-controller-two");
    c.ok("PUT", &two, Some(json!({"source": DOOR_TWO}))).await?;
    assert_eq!(picked().as_deref(), Some("door-controller-two"));

    // What another one builds on is not broken by a change, nor deleted.
    let r = c.send("DELETE", &own, None).await?;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.body);
    let r = c.send("DELETE", &format!("{URL}/fortigate"), None).await?;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.body);
    let ship = c.ok("GET", &format!("{URL}/fortigate"), None).await?;
    assert_eq!(ship["own"], false);
    assert!(
        ship["source"]
            .as_str()
            .is_some_and(|s| s.contains("id: fortigate"))
    );

    // One that does not work any more after an update is shown, not used.
    sqlx::query("UPDATE device_profiles SET source = replace(source, 'format: 1', 'format: 9') WHERE id = 'door-controller'")
        .execute(&mut *conn)
        .await?;
    let all = c.ok("GET", URL, None).await?;
    for id in ["door-controller", "door-controller-two"] {
        let p = find(&all, id).unwrap_or_default();
        assert!(p["problem"].is_string(), "{p:#}");
    }
    c.ok("DELETE", &two, None).await?;
    c.ok("DELETE", &own, None).await?;
    assert_eq!(picked().as_deref(), Some("generic"));

    // People who may not change settings only look.
    sqlx::query("UPDATE user_roles SET role_id = 3")
        .execute(&mut *conn)
        .await?;
    c.ok("GET", URL, None).await?;
    for (method, path, body) in [
        ("POST", preview.clone(), json!({"source": DOOR})),
        ("PUT", own.clone(), json!({"source": DOOR})),
        (
            "POST",
            format!("{URL}/test"),
            json!({"host_id": door, "id": "generic"}),
        ),
    ] {
        let r = c.send(method, &path, Some(body)).await?;
        assert_eq!(r.status, StatusCode::FORBIDDEN, "{path}");
    }
    drop(conn);
    Ok(db.drop_db().await?)
}
