//! Time periods and user groups (phase 2, A3 and A4) against a test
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
use sentinel_store::time_periods as store;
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

fn at(s: &str) -> i64 {
    s.parse::<jiff::Timestamp>().expect("a time").as_second()
}

#[tokio::test]
async fn time_periods() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    // The top folder's time zone counts unless a period has its own.
    sqlx::query(
        "INSERT INTO folder_settings (folder_id, key, value) VALUES (1, 'time_zone', '\"America/Chicago\"')
                 ON CONFLICT (folder_id, key) DO UPDATE SET value = EXCLUDED.value",
    )
    .execute(db.store.pool())
    .await?;
    let list = c.ok("GET", "/api/v2/time-periods", None).await?;
    let id = |i: usize| list[i]["id"].as_i64().unwrap_or_default();
    let (always, business, after) = (id(0), id(1), id(2));
    assert_eq!(list[0]["now"], true);
    assert_eq!(list[2]["outside_of"], business);
    let mut conn = db.store.pool().acquire().await?;
    // Wednesday, July 1, 2026: 8 AM in Chicago is 13:00 UTC.
    for (when, open) in [
        ("2026-07-01T12:59:59Z", false),
        ("2026-07-01T13:00:00Z", true),
        ("2026-07-01T21:59:59Z", true),
        ("2026-07-01T22:00:00Z", false),
        ("2026-07-04T15:00:00Z", false),
        // Winter time: 8 AM is 14:00 UTC.
        ("2026-12-02T13:30:00Z", false),
        ("2026-12-02T14:00:00Z", true),
    ] {
        let t = at(when);
        assert!(store::contains(&mut conn, always, t).await?, "{when}");
        assert_eq!(store::contains(&mut conn, business, t).await?, open, "{when}");
        assert_eq!(store::contains(&mut conn, after, t).await?, !open, "{when}");
    }

    // Nights in another zone, with holidays.
    let night = json!({
        "name": "Nights", "time_zone": "UTC",
        "hours": [{"days": ["fri", "mon", "mon"], "from": "22:00", "to": "06:00"}],
        "dates": [
            {"name": "New year", "first": "2026-12-30", "last": "2027-01-02", "every_year": true},
            {"name": "Inventory", "first": "2026-07-07", "from": "10:00", "to": "12:00"},
        ],
    });
    let p = c.ok("POST", "/api/v2/time-periods", Some(night.clone())).await?;
    let nights = p["id"].as_i64().unwrap_or_default();
    assert_eq!(p["hours"][0]["days"], json!(["mon", "fri"]));
    assert_eq!(p["dates"][1]["last"], "2026-07-07");
    for (when, open) in [
        ("2026-07-03T22:00:00Z", true), // Friday
        ("2026-07-04T05:59:00Z", true), // into Saturday
        ("2026-07-04T06:00:00Z", false),
        ("2026-07-04T23:00:00Z", false),
        ("2026-07-07T03:00:00Z", true), // Monday night runs into the special day
        ("2026-07-07T11:00:00Z", true),
        ("2026-07-07T12:00:00Z", false),
        ("2027-01-01T23:00:00Z", false), // a Friday, but the new year
        ("2029-01-01T23:00:00Z", false), // a Monday, every year
        ("2029-01-05T23:00:00Z", true),
    ] {
        assert_eq!(
            store::contains(&mut conn, nights, at(when)).await?,
            open,
            "{when}"
        );
    }

    // What is refused.
    for (field, body) in [
        ("name", json!({"name": " "})),
        (
            "hours",
            json!({"name": "a", "hours": [{"days": [], "from": "08:00", "to": "09:00"}]}),
        ),
        (
            "hours",
            json!({"name": "a", "hours": [{"days": ["mon"], "from": "8", "to": "09:00"}]}),
        ),
        (
            "dates",
            json!({"name": "a", "dates": [{"name": "x", "first": "2026-02-30"}]}),
        ),
        (
            "dates",
            json!({"name": "a", "dates": [{"name": "x", "first": "2026-02-02", "last": "2026-02-01"}]}),
        ),
        (
            "dates",
            json!({"name": "a", "dates": [{"name": "x", "first": "2026-02-02", "from": "08:00"}]}),
        ),
        ("time_zone", json!({"name": "a", "time_zone": "Mars/Base"})),
        ("outside_of", json!({"name": "a", "outside_of": after})),
        ("outside_of", json!({"name": "a", "outside_of": 9999})),
    ] {
        let r = c.send("POST", "/api/v2/time-periods", Some(body.clone())).await?;
        assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        assert!(r.body["error"]["fields"][field].is_string(), "{body}: {}", r.body);
    }
    // No circles: business hours cannot become the outside of nights while
    // after hours is the outside of it.
    let path = |id: i64| format!("/api/v2/time-periods/{id}");
    let r = c
        .send(
            "PUT",
            &path(business),
            Some(json!({"name": "Business hours", "outside_of": nights})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    let taken = c
        .send("POST", "/api/v2/time-periods", Some(json!({"name": "ALWAYS"})))
        .await?;
    assert_eq!(taken.status, StatusCode::CONFLICT);
    assert_eq!(
        c.send("PUT", &path(always), Some(night.clone())).await?.status,
        StatusCode::CONFLICT
    );
    assert_eq!(
        c.send("DELETE", &path(after), None).await?.status,
        StatusCode::CONFLICT
    );
    // In use by another period.
    let day = c
        .ok(
            "POST",
            "/api/v2/time-periods",
            Some(json!({"name": "Days", "outside_of": nights})),
        )
        .await?;
    assert_eq!(
        c.send("DELETE", &path(nights), None).await?.status,
        StatusCode::CONFLICT
    );
    c.ok("DELETE", &path(day["id"].as_i64().unwrap_or_default()), None)
        .await?;
    c.ok("DELETE", &path(nights), None).await?;
    assert_eq!(
        c.send("DELETE", &path(nights), None).await?.status,
        StatusCode::NOT_FOUND
    );
    let log: i64 = sqlx::query_scalar("SELECT count(*) FROM audit_log WHERE action LIKE 'time_period.%'")
        .fetch_one(&mut *conn)
        .await?;
    assert_eq!(log, 4);

    // Everyone reads them; changing them needs settings.manage.
    sqlx::query("UPDATE user_roles SET role_id = (SELECT id FROM roles WHERE name = 'Viewer')")
        .execute(&mut *conn)
        .await?;
    c.ok("GET", "/api/v2/time-periods", None).await?;
    assert_eq!(
        c.send("POST", "/api/v2/time-periods", Some(night)).await?.status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        c.send("GET", "/api/v2/user-groups", None).await?.status,
        StatusCode::FORBIDDEN
    );
    drop(conn);
    Ok(db.drop_db().await?)
}

#[tokio::test]
async fn user_groups() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let me: i64 = sqlx::query_scalar("SELECT id FROM users")
        .fetch_one(db.store.pool())
        .await?;
    let g = c
        .ok(
            "POST",
            "/api/v2/user-groups",
            Some(json!({"name": " Network team ", "members": [me, me]})),
        )
        .await?;
    assert_eq!(g["name"], "Network team");
    assert_eq!(
        g["members"],
        json!([{"id": me, "name": "noc", "disabled": false}])
    );
    let path = format!("/api/v2/user-groups/{}", g["id"]);
    let r = c
        .send(
            "PUT",
            &path,
            Some(json!({"name": "Network team", "members": [me, 9999]})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    let r = c
        .send(
            "POST",
            "/api/v2/user-groups",
            Some(json!({"name": "network TEAM"})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::CONFLICT);
    // The refused change left the group alone.
    assert_eq!(c.ok("GET", "/api/v2/user-groups", None).await?, json!([g]));
    let empty = c.ok("PUT", &path, Some(json!({"name": "Network"}))).await?;
    assert_eq!(empty["members"], json!([]));
    c.ok("DELETE", &path, None).await?;
    assert_eq!(c.send("DELETE", &path, None).await?.status, StatusCode::NOT_FOUND);
    Ok(db.drop_db().await?)
}
