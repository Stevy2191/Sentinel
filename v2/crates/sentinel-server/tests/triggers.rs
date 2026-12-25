//! HTTP tests for triggers (task D9b): adding, checking, editing and
//! removing them, and the evaluator opening and closing problems from
//! stored metrics, against a test database (they skip without one; see
//! `scripts/test-db.sh`).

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
use sentinel_server::triggers::{Decision, evaluate_all, evaluate_one};
use sentinel_server::{AppState, app};
use sentinel_store::audit::{Actor, Origin};
use sentinel_store::metrics::{self, Kind, Point, SeriesKey};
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

    async fn host(&mut self, body: Value) -> Result<i64> {
        let r = self.send("POST", "/api/v2/hosts", Some(body)).await?;
        assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
        r.body["id"].as_i64().ok_or_else(|| anyhow!("no id"))
    }
}

/// Records `values` for a metric, one a minute ending at `end`.
async fn record(db: &TestDb, host: i64, service: &str, metric: &str, end: i64, values: &[f64]) -> Result<()> {
    let mut conn = db.store.pool().acquire().await?;
    let id = metrics::series(
        &mut conn,
        &SeriesKey {
            host_id: host,
            service,
            metric,
            instance: "",
            kind: Kind::Gauge,
            unit: "%",
        },
    )
    .await?;
    let n = i64::try_from(values.len())?;
    let points: Vec<Point> = values
        .iter()
        .enumerate()
        .map(|(i, v)| Point {
            series_id: id,
            at: end - (n - 1 - i64::try_from(i).unwrap_or(0)) * 60,
            value: Some(*v),
            text: None,
        })
        .collect();
    metrics::insert(&mut conn, &points).await?;
    Ok(())
}

/// The open problem of a trigger: (severity, output), or None.
async fn open(db: &TestDb, host: i64, name: &str) -> Result<Option<(String, String)>> {
    Ok(sqlx::query_as::<_, (String, String)>(
        "SELECT severity, output FROM problems WHERE host_id = $1 AND trigger = $2 AND closed_at IS NULL",
    )
    .bind(host)
    .bind(name)
    .fetch_optional(db.store.pool())
    .await?)
}

async fn last_close(db: &TestDb, host: i64, name: &str) -> Result<String> {
    Ok(sqlx::query_scalar::<_, String>(
        "SELECT close_note FROM problems WHERE host_id = $1 AND trigger = $2 AND closed_at IS NOT NULL \
         ORDER BY id DESC LIMIT 1",
    )
    .bind(host)
    .bind(name)
    .fetch_optional(db.store.pool())
    .await?
    .unwrap_or_default())
}

async fn trigger(db: &TestDb, id: i64) -> Result<sentinel_store::triggers::Trigger> {
    let mut conn = db.store.pool().acquire().await?;
    sentinel_store::triggers::get(&mut conn, id, false)
        .await?
        .ok_or_else(|| anyhow!("no trigger {id}"))
}

#[tokio::test]
async fn triggers_are_checked_and_kept() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let h = c
        .host(json!({"folder_id": 1, "name": "app-01", "address": "10.20.1.40"}))
        .await?;
    let other = c
        .host(json!({"folder_id": 1, "name": "core-sw-01", "address": "10.20.0.1"}))
        .await?;
    let now = 1_800_000_000;
    record(&db, h, "", "cpu_util", now, &[50.0]).await?;
    record(&db, other, "", "cpu_util", now, &[10.0]).await?;

    // Mistakes say where they are.
    let bad = c
        .send(
            "POST",
            &format!("/api/v2/hosts/{h}/triggers"),
            Some(json!({"name": "CPU", "expression": "avg(cpu_util, 15m) >", "severity": "loud", "service": "Nope"})),
        )
        .await?;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", bad.body);
    let text = bad.body.to_string();
    assert!(text.contains("at character"), "{text}");
    assert!(text.contains("severity") && text.contains("service"), "{text}");

    let checked = c
        .ok(
            "POST",
            &format!("/api/v2/hosts/{h}/triggers/check"),
            Some(json!({"expression": "last(cpu_util) > 90 and last(/core-sw-01/cpu_util) > 1 or last(disk) > 1"})),
        )
        .await?;
    assert_eq!(checked["ok"], true, "{checked}");
    assert_eq!(checked["metrics"][0]["service"], "", "{checked}");
    assert_eq!(checked["metrics"][1]["service"], "", "{checked}");
    assert_eq!(checked["metrics"][2]["service"], Value::Null, "{checked}");
    let wrong = c
        .ok(
            "POST",
            &format!("/api/v2/hosts/{h}/triggers/check"),
            Some(json!({"expression": "last(cpu_util) >> 1"})),
        )
        .await?;
    assert_eq!(wrong["ok"], false);
    assert_eq!(wrong["error"]["at"], 16, "{wrong}");

    let made = c
        .send(
            "POST",
            &format!("/api/v2/hosts/{h}/triggers"),
            Some(json!({"name": "CPU busy", "expression": "last(cpu_util) > 90", "severity": "high"})),
        )
        .await?;
    assert_eq!(made.status, StatusCode::CREATED, "{}", made.body);
    let id = made.body["id"].as_i64().ok_or_else(|| anyhow!("no id"))?;
    assert_eq!(made.body["recovery"], Value::Null);
    assert_eq!(made.body["status"], Value::Null);
    let dup = c
        .send(
            "POST",
            &format!("/api/v2/hosts/{h}/triggers"),
            Some(json!({"name": "cpu BUSY", "expression": "last(cpu_util) > 1"})),
        )
        .await?;
    assert_eq!(dup.status, StatusCode::CONFLICT, "{}", dup.body);

    let list = c.ok("GET", &format!("/api/v2/hosts/{h}/triggers"), None).await?;
    assert_eq!(list.as_array().map(Vec::len), Some(1), "{list}");
    let changes: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM config_changes WHERE object_type = 'trigger' AND object_id = $1",
    )
    .bind(id.to_string())
    .fetch_one(db.store.pool())
    .await?;
    assert_eq!(changes, 1);

    let removed = c.send("DELETE", &format!("/api/v2/triggers/{id}"), None).await?;
    assert_eq!(removed.status, StatusCode::NO_CONTENT);
    let gone = c.send("GET", &format!("/api/v2/triggers/{id}"), None).await?;
    assert_eq!(gone.status, StatusCode::NOT_FOUND);
    Ok(())
}

#[tokio::test]
async fn triggers_open_and_close_problems() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let h = c
        .host(json!({"folder_id": 1, "name": "app-02", "address": "10.20.1.41"}))
        .await?;
    let t0 = 1_800_000_000;
    record(&db, h, "", "cpu_util", t0, &[95.0, 96.0, 97.0]).await?;
    let made = c
        .ok(
            "POST",
            &format!("/api/v2/hosts/{h}/triggers"),
            Some(json!({
                "name": "CPU busy",
                "expression": "avg(cpu_util, 3m) > 90",
                "recovery": "avg(cpu_util, 3m) < 70",
                "severity": "high"
            })),
        )
        .await?;
    let id = made["id"].as_i64().ok_or_else(|| anyhow!("no id"))?;

    // Fires: a problem opens with what it saw.
    assert_eq!(
        evaluate_one(&db.store, &trigger(&db, id).await?, t0).await?,
        Decision::Opened
    );
    let (sev, out) = open(&db, h, "CPU busy")
        .await?
        .ok_or_else(|| anyhow!("not open"))?;
    assert_eq!(sev, "high");
    assert_eq!(out, "CPU busy: avg(cpu_util, 3m) = 96");
    let view = c.ok("GET", &format!("/api/v2/triggers/{id}"), None).await?;
    assert_eq!(view["status"]["firing"], true, "{view}");
    assert_eq!(view["status"]["calls"][0]["value"], 96.0, "{view}");

    // Between the two thresholds it stays open (hysteresis).
    record(&db, h, "", "cpu_util", t0 + 180, &[80.0, 80.0, 80.0]).await?;
    assert_eq!(
        evaluate_one(&db.store, &trigger(&db, id).await?, t0 + 180).await?,
        Decision::Same
    );
    assert!(open(&db, h, "CPU busy").await?.is_some());

    // Below the recovery threshold it closes.
    record(&db, h, "", "cpu_util", t0 + 360, &[50.0, 50.0, 50.0]).await?;
    assert_eq!(
        evaluate_one(&db.store, &trigger(&db, id).await?, t0 + 360).await?,
        Decision::Closed
    );
    assert!(open(&db, h, "CPU busy").await?.is_none());
    assert!(
        last_close(&db, h, "CPU busy")
            .await?
            .starts_with("Recovered: avg(cpu_util, 3m) = 50")
    );

    // No data: unknown, nothing changes.
    assert_eq!(
        evaluate_one(&db.store, &trigger(&db, id).await?, t0 + 7200).await?,
        Decision::Unknown
    );
    let view = c.ok("GET", &format!("/api/v2/triggers/{id}"), None).await?;
    assert_eq!(view["status"]["unknown"], true, "{view}");
    assert!(
        view["status"]["output"]
            .as_str()
            .unwrap_or_default()
            .contains("no data"),
        "{view}"
    );

    // Fires again; a rename keeps the problem, an edit closes it.
    record(&db, h, "", "cpu_util", t0 + 7200, &[99.0, 99.0, 99.0]).await?;
    assert_eq!(evaluate_all(&db.store, t0 + 7200).await?, 1);
    let mut body = json!({
        "name": "CPU very busy",
        "expression": "avg(cpu_util, 3m) > 90",
        "recovery": "avg(cpu_util, 3m) < 70",
        "severity": "high"
    });
    c.ok("PUT", &format!("/api/v2/triggers/{id}"), Some(body.clone()))
        .await?;
    assert!(open(&db, h, "CPU busy").await?.is_none());
    assert!(open(&db, h, "CPU very busy").await?.is_some());
    body["expression"] = json!("avg(cpu_util, 3m) > 95");
    let edited = c
        .ok("PUT", &format!("/api/v2/triggers/{id}"), Some(body.clone()))
        .await?;
    assert_eq!(edited["status"], Value::Null, "{edited}");
    assert!(open(&db, h, "CPU very busy").await?.is_none());
    assert_eq!(last_close(&db, h, "CPU very busy").await?, "Trigger changed");

    // Removing it closes its problem.
    assert_eq!(evaluate_all(&db.store, t0 + 7200).await?, 1);
    c.ok("DELETE", &format!("/api/v2/triggers/{id}"), None).await.ok();
    assert!(open(&db, h, "CPU very busy").await?.is_none());
    assert_eq!(last_close(&db, h, "CPU very busy").await?, "Trigger removed");
    Ok(())
}

#[tokio::test]
async fn the_tester_replays_recorded_data() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let h = c
        .host(json!({"folder_id": 1, "name": "app-03", "address": "10.20.1.42"}))
        .await?;
    let now = i64::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_secs(),
    )?;
    // An hour ago: 10 minutes at 95 %, then 50 %.
    let mut vals = vec![50.0; 10];
    vals.extend([95.0; 10]);
    vals.extend([50.0; 40]);
    record(&db, h, "", "cpu_util", now - 60, &vals).await?;

    let a = c
        .ok(
            "POST",
            &format!("/api/v2/hosts/{h}/triggers/test"),
            Some(
                json!({"expression": "avg(cpu_util, 3m) > 90", "recovery": "last(cpu_util) < 60", "days": 1}),
            ),
        )
        .await?;
    assert_eq!(a["times_fired"], 1, "{a}");
    assert!(a["periods"][0]["cleared"].is_string(), "{a}");
    assert_eq!(a["periods"][0]["cleared_with"], "last(cpu_util) = 50", "{a}");
    assert_eq!(a["metrics"][0]["service"], "", "{a}");
    assert_eq!(a["metrics"].as_array().map(Vec::len), Some(1), "{a}");
    assert!(a["unknown_seconds"].as_i64().unwrap_or_default() > 80_000, "{a}");

    let bad = c
        .send(
            "POST",
            &format!("/api/v2/hosts/{h}/triggers/test"),
            Some(json!({"expression": "avg(cpu_util) > 1", "days": 30})),
        )
        .await?;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", bad.body);
    let text = bad.body.to_string();
    assert!(text.contains("expression") && text.contains("days"), "{text}");
    Ok(())
}

#[tokio::test]
async fn triggers_let_go_of_a_host_check_that_was_taken_away() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let h = c
        .host(json!({"folder_id": 1, "name": "www", "address": "10.20.1.42"}))
        .await?;
    let t0 = 1_800_000_000;
    record(&db, h, "", "loss", t0, &[100.0]).await?;
    record(&db, h, "Web", "response_time", t0, &[9.0]).await?;
    let mut ids = Vec::new();
    for (name, expression) in [
        ("Losing replies", "last(loss) > 50"),
        ("Slow", "last(response_time) > 5"),
    ] {
        let made = c
            .ok(
                "POST",
                &format!("/api/v2/hosts/{h}/triggers"),
                Some(json!({"name": name, "expression": expression, "severity": "high"})),
            )
            .await?;
        let id = made["id"].as_i64().ok_or_else(|| anyhow!("no id"))?;
        assert_eq!(
            evaluate_one(&db.store, &trigger(&db, id).await?, t0).await?,
            Decision::Opened,
            "{name}"
        );
        ids.push(id);
    }

    c.ok(
        "PUT",
        &format!("/api/v2/hosts/{h}"),
        Some(json!({"name": "www", "address": "10.20.1.42", "check_mode": "none"})),
    )
    .await?;
    assert_eq!(open(&db, h, "Losing replies").await?, None);
    assert_eq!(last_close(&db, h, "Losing replies").await?, "Host check removed");
    assert!(open(&db, h, "Slow").await?.is_some(), "it reads a service");
    // The old values do not open it again.
    assert_eq!(
        evaluate_one(&db.store, &trigger(&db, ids[0]).await?, t0 + 60).await?,
        Decision::Unknown
    );
    assert_eq!(open(&db, h, "Losing replies").await?, None);
    db.drop_db().await?;
    Ok(())
}
