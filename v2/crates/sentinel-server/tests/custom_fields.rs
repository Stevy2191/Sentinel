//! Custom fields and their reminders (phase 3, I3) against a test database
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

/// The host's reminder: name, settings and id; null when there is none.
async fn reminder(db: &TestDb, host: i64) -> Result<Value> {
    Ok(sqlx::query_scalar(
        "SELECT coalesce((SELECT jsonb_build_object('id', id, 'name', name, 'params', params)
                          FROM services WHERE host_id = $1 AND kind = 'date'), 'null')",
    )
    .bind(host)
    .fetch_one(db.store.pool())
    .await?)
}

#[tokio::test]
async fn fields_and_what_hosts_have_in_them() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let host = c
        .ok(
            "POST",
            "/api/v2/hosts",
            Some(json!({"folder_id": 1, "name": "core-sw-01", "address": "10.20.0.2"})),
        )
        .await?["id"]
        .as_i64()
        .unwrap_or_default();
    let list = c.ok("GET", "/api/v2/custom-fields", None).await?;
    assert_eq!(list[3]["name"], "Warranty ends");
    assert_eq!((&list[3]["hosts"], &list[3]["filled"]), (&json!(1), &json!(0)));
    let (tag, warranty) = (list[0]["id"].clone(), list[3]["id"].clone());

    // A list of choices; one is renamed, and one in use cannot go.
    let place = json!({"name": "Room", "holds": "choice", "shown_on": "all",
                       "choices": [{"name": "Closet"}, {"name": "Data center"}]});
    let r = c
        .send("POST", "/api/v2/custom-fields", Some(place.clone()))
        .await?;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
    let room = r.body["id"].clone();
    let r = c.send("POST", "/api/v2/custom-fields", Some(place)).await?;
    assert_eq!(r.status, StatusCode::CONFLICT);
    let on_host = format!("/api/v2/hosts/{host}/custom-fields");
    let set = |id: &Value, v: Value| Some(json!({"values": {id.to_string(): v}}));
    c.ok("PUT", &on_host, set(&room, json!("Closet"))).await?;
    let saved = c.ok("PUT", &on_host, set(&tag, json!(" A-0117 "))).await?;
    assert_eq!(saved[0]["value"], "A-0117");
    assert_eq!(saved[4]["value"], "Closet", "the others stay");
    let field = format!("/api/v2/custom-fields/{room}");
    let with = |choices: Value| {
        Some(json!({"name": "Room", "holds": "choice", "shown_on": "all", "choices": choices}))
    };
    let r = c
        .send("PUT", &field, with(json!([{"name": "Data center"}])))
        .await?;
    assert_eq!(r.status, StatusCode::CONFLICT);
    assert!(r.body.to_string().contains("Closet is still filled in on 1 host"));
    // Two swap their names.
    let swap = json!([{"name": "Data center", "was": "Closet"}, {"name": "Closet", "was": "Data center"}]);
    c.ok("PUT", &field, with(swap)).await?;
    assert_eq!(c.ok("GET", &on_host, None).await?[4]["value"], "Data center");
    let r = c.send("PUT", &on_host, set(&room, json!("Attic"))).await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        r.body["error"]["fields"][format!("values.{room}")].is_string(),
        "{}",
        r.body
    );

    // Found by what is filled in, and in the CSV file.
    let found = c.ok("GET", "/api/v2/status/hosts?search=a-0117", None).await?;
    assert_eq!(found["items"][0]["name"], "core-sw-01");

    // Deleting a field takes the values along.
    let r = c.send("DELETE", &field, None).await?;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    assert_eq!(
        c.ok("GET", &on_host, None).await?.as_array().map(Vec::len),
        Some(4)
    );

    // A website has no warranty.
    let site = c
        .ok(
            "POST",
            "/api/v2/hosts",
            Some(json!({"folder_id": 1, "name": "example.org", "kind": "website",
                        "dns_name": "example.org", "check_mode": "none"})),
        )
        .await?["id"]
        .clone();
    let r = c
        .send(
            "PUT",
            &format!("/api/v2/hosts/{site}/custom-fields"),
            set(&warranty, json!("2027-03-01")),
        )
        .await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    Ok(())
}

#[tokio::test]
async fn a_date_reminds() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let new = json!({"folder_id": 1, "name": "ups-01", "address": "10.20.0.9",
                     "services": [{"name": "warranty ends", "kind": "icmp"}]});
    let host = c.ok("POST", "/api/v2/hosts", Some(new)).await?["id"]
        .as_i64()
        .unwrap_or_default();
    let list = c.ok("GET", "/api/v2/custom-fields", None).await?;
    let id = list[3]["id"].clone();
    let on_host = format!("/api/v2/hosts/{host}/custom-fields");
    let set = |v: Value| Some(json!({"values": {id.to_string(): v}}));
    c.ok("PUT", &on_host, set(json!("2027-03-01"))).await?;
    let made = reminder(&db, host).await?;
    // Another service has the name.
    assert_eq!(made["name"], "Warranty ends (custom field)");
    assert_eq!(
        made["params"],
        json!({"field_id": id, "date": "2027-03-01", "warn_days": 60, "high_days": 14})
    );

    // People leave it alone: it follows the field.
    let service = format!("/api/v2/services/{}", made["id"]);
    let r = c.send("DELETE", &service, None).await?;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.body);
    let r = c
        .send("PUT", &service, Some(json!({"name": "Mine", "params": {}})))
        .await?;
    assert_eq!(r.status, StatusCode::CONFLICT);
    let by_hand = json!({"name": "Mine", "kind": "date", "params": {"date": "2027-03-01"}});
    let r = c
        .send("POST", &format!("/api/v2/hosts/{host}/services"), Some(by_hand))
        .await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);

    // The date and the field change; the service stays the same one.
    c.ok("PUT", &on_host, set(json!("2028-03-01"))).await?;
    let field = format!("/api/v2/custom-fields/{id}");
    let body = |name: &str, shown: &str, warn: Value, high: Value| {
        Some(json!({"name": name, "holds": "date", "shown_on": shown, "warn_days": warn, "high_days": high}))
    };
    c.ok(
        "PUT",
        &field,
        body("Support ends", "devices", json!(90), json!(30)),
    )
    .await?;
    let now = reminder(&db, host).await?;
    assert_eq!((&now["id"], &now["name"]), (&made["id"], &json!("Support ends")));
    assert_eq!(now["params"]["date"], "2028-03-01");
    assert_eq!(now["params"]["warn_days"], 90);

    // A clone is another device.
    let copy = c
        .ok(
            "POST",
            &format!("/api/v2/hosts/{host}/clone"),
            Some(json!({"name": "ups-02", "address": "10.20.0.10"})),
        )
        .await?;
    let copy = copy["id"].as_i64().unwrap_or_default();
    assert_eq!(reminder(&db, copy).await?, Value::Null);

    // It goes when the host is no device, the field reminds no more, or
    // the date is emptied, and comes back.
    let kind = |k: &str| Some(json!({"name": "ups-01", "address": "10.20.0.9", "kind": k}));
    let path = format!("/api/v2/hosts/{host}");
    c.ok("PUT", &path, kind("port")).await?;
    assert_eq!(reminder(&db, host).await?, Value::Null);
    c.ok("PUT", &path, kind("device")).await?;
    assert_eq!(reminder(&db, host).await?["name"], "Support ends");
    c.ok(
        "PUT",
        &field,
        body("Support ends", "devices", Value::Null, Value::Null),
    )
    .await?;
    assert_eq!(reminder(&db, host).await?, Value::Null);
    c.ok(
        "PUT",
        &field,
        body("Support ends", "devices", json!(60), json!(14)),
    )
    .await?;
    assert_eq!(reminder(&db, host).await?["name"], "Support ends");
    c.ok("PUT", &on_host, set(Value::Null)).await?;
    assert_eq!(reminder(&db, host).await?, Value::Null);
    Ok(())
}
