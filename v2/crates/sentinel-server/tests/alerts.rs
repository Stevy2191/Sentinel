//! Alerts (phase 2, D1 and D3 to D5): who is told, how often, what stops it,
//! and what happens to each message, against a test database (they skip
//! without one; see `scripts/test-db.sh`).

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use anyhow::Result;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use secrecy::SecretString;
use sentinel_server::accounts::breach::BreachChecker;
use sentinel_server::accounts::password::Hasher;
use sentinel_server::accounts::{Accounts, NewAccount};
use sentinel_server::alerts::{self, deliver};
use sentinel_server::api::security::default_trusted_proxies;
use sentinel_server::ingest::{CheckResult, Judge, Verdict, rfc3339};
use sentinel_server::mail::{Email, Mailer};
use sentinel_server::secrets::{KeyRing, SecretKey};
use sentinel_server::settings::Settings;
use sentinel_server::{AppState, app};
use sentinel_state::HostState;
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

const MIN: i64 = 60;

/// A test server with people, hosts and a mail server that keeps
/// everything.
struct World {
    db: TestDb,
    c: Client,
    mailer: Mailer,
    outbox: Arc<Mutex<Vec<Email>>>,
    now: i64,
}

impl World {
    async fn new(db: TestDb) -> Result<Self> {
        let mut c = Client::new(&db).await?;
        sqlx::query("UPDATE users SET email = 'noc@example.org', display_name = 'Alex'")
            .execute(db.store.pool())
            .await?;
        // Each message by itself, unless a test is about that.
        c.ok(
            "PUT",
            "/api/v2/settings",
            Some(json!({"changes": {"alerts.digest_seconds": 0, "alerts.storm_messages": 1000}})),
        )
        .await?;
        let (mailer, outbox) = Mailer::capture();
        Ok(Self {
            db,
            c,
            mailer,
            outbox,
            now: sentinel_server::health::now(),
        })
    }

    async fn person(&self, name: &str, folder: Option<i64>) -> Result<i64> {
        let user = self
            .c
            .state
            .accounts
            .create_local(
                &NewAccount {
                    username: name,
                    display_name: "",
                    email: Some(&format!("{name}@example.org")),
                    password: &SecretString::from(PASSWORD),
                    must_change_password: false,
                },
                &Actor::system("test"),
                &Origin::default(),
            )
            .await?
            .0
            .id;
        if let Some(f) = folder {
            sqlx::query("INSERT INTO user_scopes (user_id, folder_id) VALUES ($1, $2)")
                .bind(user)
                .bind(f)
                .execute(self.db.store.pool())
                .await?;
        }
        Ok(user)
    }

    async fn host(&mut self, name: &str, folder: i64) -> Result<i64> {
        let body = json!({"folder_id": folder, "name": name, "check_mode": "icmp", "address": "10.20.1.5"});
        Ok(id(&self.c.ok("POST", "/api/v2/hosts", Some(body)).await?))
    }

    async fn result(&self, host_id: i64, state: HostState) -> Result<()> {
        let r = CheckResult {
            host_id,
            service: String::new(),
            at: self.now,
            verdict: Verdict::Host(state),
            output: "No answer".to_owned(),
            values: vec![],
            passive: true,
        };
        Judge::default()
            .result(&self.db.store, &r)
            .await?
            .map_err(|s| anyhow::anyhow!("{s:?}"))?;
        Ok(())
    }

    /// Later: works out what is due, sends it, and returns what arrived as
    /// `address: subject`, sorted.
    async fn later(&mut self, seconds: i64) -> Result<Vec<String>> {
        self.now += seconds;
        let s = &self.c.state;
        alerts::tick(&s.store, &s.settings, &self.mailer, self.now).await?;
        deliver::send_due(&s.store, &s.settings, &self.mailer).await?;
        let mut got: Vec<String> = std::mem::take(&mut *self.outbox.lock().expect("no panic"))
            .into_iter()
            .map(|e| format!("{}: {}", e.to, e.subject))
            .collect();
        got.sort();
        Ok(got)
    }

    async fn problem(&self) -> Result<i64> {
        Ok(sqlx::query_scalar("SELECT max(id) FROM problems")
            .fetch_one(self.db.store.pool())
            .await?)
    }

    async fn act(&mut self, action: Value) -> Result<()> {
        let mut body = action;
        body["ids"] = json!([self.problem().await?]);
        self.c.ok("POST", "/api/v2/problems/actions", Some(body)).await?;
        Ok(())
    }
}

const NOBODY: [&str; 0] = [];

#[tokio::test]
async fn the_team_is_told_until_someone_acknowledges() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut w = World::new(db).await?;
    w.person("bo", None).await?;
    let folders = "/api/v2/folders";
    let annex = id(&w
        .c
        .ok(
            "POST",
            folders,
            Some(json!({"parent_id": 1, "name": "Annex", "is_site": true})),
        )
        .await?);
    let hq = id(&w
        .c
        .ok(
            "POST",
            folders,
            Some(json!({"parent_id": 1, "name": "HQ", "is_site": true})),
        )
        .await?);
    // Sees only the annex, so hears nothing of HQ.
    w.person("cy", Some(annex)).await?;
    let off = w.person("dee", None).await?;
    sqlx::query("UPDATE users SET disabled = true WHERE id = $1")
        .bind(off)
        .execute(w.db.store.pool())
        .await?;
    let core = w.host("core-sw-01", hq).await?;
    w.result(core, HostState::Up).await?;
    assert_eq!(w.later(5).await?, NOBODY);

    w.result(core, HostState::Down).await?;
    let down = [
        "bo@example.org: [Sentinel] High: core-sw-01 is down",
        "noc@example.org: [Sentinel] High: core-sw-01 is down",
    ];
    assert_eq!(w.later(5).await?, down);
    assert_eq!(w.later(5).await?, NOBODY);
    assert_eq!(w.later(29 * MIN).await?, NOBODY);
    // Half an hour later, and it stays one entry in the timeline.
    let again = w.later(MIN).await?;
    assert_eq!(again.len(), 2);
    assert_eq!(
        again[0],
        "bo@example.org: [Sentinel] Still open after 30 minutes: core-sw-01 is down"
    );
    assert_eq!(w.later(30 * MIN).await?.len(), 2);
    let p = w.problem().await?;
    let path = format!("/api/v2/problems/{p}/events");
    let events = w.c.ok("GET", &path, None).await?;
    let told: Vec<&Value> = events
        .as_array()
        .into_iter()
        .flatten()
        .filter(|e| e["kind"] == "alert")
        .collect();
    assert_eq!(told.len(), 1, "{events}");
    assert_eq!(told[0]["detail"]["times"], 3);
    assert_eq!(
        told[0]["detail"]["people"][0],
        json!({"name": "Alex", "channels": ["Email"]})
    );

    // Alex takes it: the other one hears of it, and that is all.
    w.act(json!({"action": "acknowledge", "note": "Power is out"}))
        .await?;
    assert_eq!(
        w.later(5).await?,
        ["bo@example.org: [Sentinel] Alex is on it: core-sw-01 is down"]
    );
    assert_eq!(w.later(120 * MIN).await?, NOBODY);
    let alerts =
        w.c.ok("GET", &format!("/api/v2/problems/{p}/alerts"), None)
            .await?;
    assert_eq!(alerts["pause"], "acknowledged");
    assert_eq!(alerts["escalations"][0]["state"], "paused");
    // Given back, it goes on.
    w.act(json!({"action": "unacknowledge"})).await?;
    assert_eq!(w.later(5).await?.len(), 2);

    w.result(core, HostState::Up).await?;
    assert_eq!(
        w.later(5).await?,
        [
            "bo@example.org: [Sentinel] Resolved: core-sw-01 is down",
            "noc@example.org: [Sentinel] Resolved: core-sw-01 is down",
        ]
    );
    assert_eq!(w.later(120 * MIN).await?, NOBODY);
    let log =
        w.c.ok("GET", "/api/v2/delivery-log?q=core-sw&limit=3", None)
            .await?;
    assert_eq!(log["total"], 11, "{log}");
    assert_eq!(log["items"][0]["state"], "sent");
    assert_eq!(log["items"][0]["kind"], "recovery");
    let csv =
        w.c.send("GET", "/api/v2/delivery-log.csv?state=sent", None)
            .await?;
    assert_eq!(csv.status, StatusCode::OK);
    Ok(w.db.drop_db().await?)
}

#[tokio::test]
async fn quiet_times_hold_messages_back() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut w = World::new(db).await?;
    let core = w.host("core-sw-01", 1).await?;
    w.result(core, HostState::Down).await?;
    assert_eq!(w.later(5).await?.len(), 1);

    // Suppressed, in downtime, or alerts off: no repeats, then at once.
    let until = rfc3339(sentinel_server::health::now() + 40 * MIN);
    w.act(json!({"action": "suppress", "until": until})).await?;
    assert_eq!(w.later(35 * MIN).await?, NOBODY);
    w.act(json!({"action": "unsuppress"})).await?;
    assert_eq!(w.later(5).await?.len(), 1);

    let alerts = format!("/api/v2/hosts/{core}/alerts");
    w.c.ok("PUT", &alerts, Some(json!({"on": false}))).await?;
    assert_eq!(w.later(35 * MIN).await?, NOBODY);
    w.c.ok("PUT", &alerts, Some(json!({"on": true}))).await?;
    assert_eq!(w.later(5).await?.len(), 1);

    // A problem that is over before its message went out needs none.
    w.result(core, HostState::Up).await?;
    assert_eq!(w.later(5).await?.len(), 1);
    w.now += 60;
    w.result(core, HostState::Down).await?;
    let s = w.c.state.clone();
    alerts::tick(&s.store, &s.settings, &w.mailer, w.now).await?;
    w.now += 1;
    w.result(core, HostState::Up).await?;
    assert_eq!(w.later(5).await?, NOBODY);
    let states: Vec<String> = sqlx::query_scalar("SELECT state FROM notifications ORDER BY id DESC LIMIT 1")
        .fetch_all(w.db.store.pool())
        .await?;
    assert_eq!(states, ["canceled"]);
    Ok(w.db.drop_db().await?)
}

#[tokio::test]
async fn actions_choose_problems_and_people() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut w = World::new(db).await?;
    let bo = w.person("bo", None).await?;
    let boss = w.person("boss", None).await?;
    let folder = id(&w
        .c
        .ok(
            "POST",
            "/api/v2/folders",
            Some(json!({"parent_id": 1, "name": "Lab"})),
        )
        .await?);
    let team = id(&w
        .c
        .ok(
            "POST",
            "/api/v2/user-groups",
            Some(json!({"name": "Network team", "members": [bo]})),
        )
        .await?);
    let lab = w.host("lab-sw-01", folder).await?;
    let core = w.host("core-sw-01", 1).await?;
    // Open before the action exists: nobody hears of it later on.
    let actions = "/api/v2/alert-actions";
    let list = w.c.ok("GET", actions, None).await?;
    let mut standard = list[0].clone();
    assert_eq!(standard["name"], "Tell the team");
    standard["enabled"] = json!(false);
    let standard_path = format!("{actions}/{}", id(&list[0]));
    w.c.ok("PUT", &standard_path, Some(standard)).await?;
    w.result(core, HostState::Down).await?;
    assert_eq!(w.later(5).await?, NOBODY);
    sqlx::query("UPDATE problems SET alert_from = alert_from - interval '1 minute'")
        .execute(w.db.store.pool())
        .await?;

    let action = json!({
        "name": "Lab",
        "conditions": [
            {"kind": "severity", "at_least": "high"},
            {"kind": "folder", "ids": [folder]},
            {"kind": "host", "ids": [core]},
            {"kind": "service", "names": ["Backup*"], "not": true},
        ],
        "combine": "A and (B or C) and D",
        "steps": [
            {"kind": "send", "to": [{"kind": "group", "id": team}]},
            {"kind": "send", "after_minutes": 10, "to": [{"kind": "user", "id": boss}],
             "repeat_minutes": 30, "repeat_times": 1},
        ],
    });
    let a = w.c.ok("POST", actions, Some(action.clone())).await?;
    assert_eq!(w.later(5).await?, NOBODY);
    w.result(lab, HostState::Down).await?;
    assert_eq!(
        w.later(5).await?,
        ["bo@example.org: [Sentinel] High: lab-sw-01 is down"]
    );
    assert_eq!(w.later(9 * MIN).await?, NOBODY);
    assert_eq!(
        w.later(MIN).await?,
        ["boss@example.org: [Sentinel] High: lab-sw-01 is down"]
    );
    assert_eq!(w.later(30 * MIN).await?.len(), 1);
    assert_eq!(w.later(300 * MIN).await?, NOBODY);
    // What an action uses stays.
    let r =
        w.c.send("DELETE", &format!("/api/v2/user-groups/{team}"), None)
            .await?;
    assert_eq!(r.status, StatusCode::CONFLICT);
    let busy = id(&w
        .c
        .ok(
            "POST",
            "/api/v2/folders",
            Some(json!({"parent_id": 1, "name": "Attic"})),
        )
        .await?);
    let mut b = action.clone();
    b["conditions"][1]["ids"] = json!([folder, busy]);
    w.c.ok("PUT", &format!("{actions}/{}", id(&a)), Some(b)).await?;
    let r =
        w.c.send("DELETE", &format!("/api/v2/folders/{busy}"), None)
            .await?;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.body);

    // What is refused, and where.
    for (field, change) in [
        ("name", json!({"name": ""})),
        ("combine", json!({"combine": "A and E"})),
        (
            "conditions",
            json!({"conditions": [{"kind": "folder", "ids": [9999]}], "combine": "all"}),
        ),
        ("steps", json!({"steps": []})),
        (
            "steps",
            json!({"steps": [{"kind": "send", "to": [{"kind": "user", "id": 9999}]}]}),
        ),
        (
            "steps",
            json!({"steps": [{"kind": "send", "to": [{"kind": "everyone"}], "repeat_minutes": 1}]}),
        ),
        ("updates", json!({"updates": ["everything"]})),
    ] {
        let mut body = action.clone();
        for (k, v) in change.as_object().into_iter().flatten() {
            body[k] = v.clone();
        }
        let r = w.c.send("POST", actions, Some(body)).await?;
        assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{field}: {}", r.body);
        assert!(
            r.body["error"]["fields"][field].is_string(),
            "{field}: {}",
            r.body
        );
    }
    let r =
        w.c.send(
            "POST",
            actions,
            Some(json!({"name": "x", "steps": [{"kind": "explode"}]})),
        )
        .await?;
    assert!(r.status.is_client_error());
    assert_eq!(
        w.c.send("DELETE", &standard_path, None).await?.status,
        StatusCode::CONFLICT
    );
    w.c.ok("DELETE", &format!("{actions}/{}", id(&a)), None).await?;
    w.result(lab, HostState::Up).await?;
    assert_eq!(w.later(5).await?, NOBODY);
    Ok(w.db.drop_db().await?)
}

#[tokio::test]
async fn people_choose_how_they_are_reached() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut w = World::new(db).await?;
    let mine = w.c.ok("GET", "/api/v2/media", None).await?;
    assert_eq!(mine[0]["address"], Value::Null);
    assert_eq!(mine[0]["send_to"], "noc@example.org");
    assert_eq!(mine[0]["time_period"], "Always");
    let (first, email) = (id(&mine[0]), mine[0]["channel_id"].clone());
    let path = format!("/api/v2/media/{first}");
    // Email is not set up on this server.
    assert_eq!(
        w.c.send("POST", &format!("{path}/test"), None).await?.status,
        StatusCode::CONFLICT
    );
    for (field, body) in [
        (
            "address",
            json!({"channel_id": email, "address": "a@example.org, b@example.org"}),
        ),
        (
            "address",
            json!({"channel_id": email, "address": "Alex <a@example.org>"}),
        ),
        (
            "min_severity",
            json!({"channel_id": email, "min_severity": "bad"}),
        ),
        ("channel_id", json!({"channel_id": 9999})),
        (
            "time_period_id",
            json!({"channel_id": email, "time_period_id": 9999}),
        ),
    ] {
        let r = w.c.send("POST", "/api/v2/media", Some(body)).await?;
        assert!(
            r.body["error"]["fields"][field].is_string(),
            "{field}: {}",
            r.body
        );
    }
    // Only disasters at one address, everything at the other but not now.
    let never = id(&w
        .c
        .ok("POST", "/api/v2/time-periods", Some(json!({"name": "Never"})))
        .await?);
    w.c.ok(
        "PUT",
        &path,
        Some(json!({"channel_id": email, "time_period_id": never})),
    )
    .await?;
    let phone = json!({"channel_id": email, "address": "phone@example.org", "min_severity": "disaster"});
    w.c.ok("POST", "/api/v2/media", Some(phone)).await?;
    let r =
        w.c.send("DELETE", &format!("/api/v2/time-periods/{never}"), None)
            .await?;
    assert_eq!(r.status, StatusCode::CONFLICT);

    let core = w.host("core-sw-01", 1).await?;
    w.result(core, HostState::Down).await?;
    // A host that is down is high, which is not for the phone, and nobody
    // else is awake.
    assert_eq!(w.later(5).await?, NOBODY);
    // It gets worse: told at once, not half an hour later.
    w.act(json!({"action": "severity", "severity": "disaster", "note": "The spare is gone"}))
        .await?;
    assert_eq!(
        w.later(5).await?,
        ["phone@example.org: [Sentinel] Disaster: core-sw-01 is down"]
    );
    assert_eq!(w.later(5).await?, NOBODY);
    // Less severe, it is no longer for the phone.
    w.act(json!({"action": "severity", "severity": "high", "note": "Found one"}))
        .await?;
    assert_eq!(w.later(60 * MIN).await?, NOBODY);

    // Another person's media need users.manage.
    let bo = w.person("bo", None).await?;
    let theirs = w.c.ok("GET", &format!("/api/v2/users/{bo}/media"), None).await?;
    assert_eq!(theirs[0]["send_to"], "bo@example.org");
    let r =
        w.c.send("DELETE", &format!("/api/v2/media/{}", id(&theirs[0])), None)
            .await?;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    sqlx::query("UPDATE user_roles SET role_id = (SELECT id FROM roles WHERE name = 'Viewer')")
        .execute(w.db.store.pool())
        .await?;
    for path in [
        format!("/api/v2/users/{bo}/media"),
        "/api/v2/alert-actions".to_owned(),
        "/api/v2/delivery-log".to_owned(),
    ] {
        assert_eq!(
            w.c.send("GET", &path, None).await?.status,
            StatusCode::FORBIDDEN,
            "{path}"
        );
    }
    w.c.ok("GET", "/api/v2/media", None).await?;
    Ok(w.db.drop_db().await?)
}

#[tokio::test]
async fn failed_messages_are_tried_again() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut w = World::new(db).await?;
    let core = w.host("core-sw-01", 1).await?;
    // Nothing is set up: the timeline says why nobody was told.
    w.mailer = Mailer::default();
    w.result(core, HostState::Down).await?;
    assert_eq!(w.later(5).await?, NOBODY);
    let p = w.problem().await?;
    let last: Value = sqlx::query_scalar("SELECT detail FROM problem_events WHERE kind = 'alert'")
        .fetch_one(w.db.store.pool())
        .await?;
    assert_eq!(
        (&last["people"], &last["reason"]),
        (&json!([]), &json!("Email is not set up."))
    );

    // A mail server that is not there.
    for (key, value) in [
        ("smtp.host", "127.0.0.1"),
        ("smtp.from", "sentinel@example.org"),
        ("smtp.security", "none"),
    ] {
        sqlx::query("INSERT INTO settings (key, value) VALUES ($1, to_jsonb($2::text))")
            .bind(key)
            .bind(value)
            .execute(w.db.store.pool())
            .await?;
    }
    sqlx::query("INSERT INTO settings (key, value) VALUES ('smtp.port', '1')")
        .execute(w.db.store.pool())
        .await?;
    w.later(30 * MIN).await?;
    for tries in 1..=4_i32 {
        let (state, attempts): (String, i32) = sqlx::query_as("SELECT state, attempts FROM notifications")
            .fetch_one(w.db.store.pool())
            .await?;
        assert_eq!(
            (state.as_str(), attempts),
            (if tries < 4 { "queued" } else { "failed" }, tries)
        );
        // Not before its time.
        let s = &w.c.state;
        assert_eq!(deliver::send_due(&s.store, &s.settings, &w.mailer).await?, 0);
        sqlx::query("UPDATE notifications SET due_at = now()")
            .execute(w.db.store.pool())
            .await?;
        deliver::send_due(&s.store, &s.settings, &w.mailer).await?;
    }
    let events =
        w.c.ok("GET", &format!("/api/v2/problems/{p}/events"), None)
            .await?;
    let failed = events
        .as_array()
        .into_iter()
        .flatten()
        .filter(|e| e["kind"] == "alert_failed")
        .count();
    assert_eq!(failed, 1, "{events}");
    let log = w.c.ok("GET", "/api/v2/delivery-log?state=failed", None).await?;
    assert!(
        log["items"][0]["answer"]
            .as_str()
            .is_some_and(|a| a.contains("did not accept")),
        "{log}"
    );

    // A server that stopped while sending: the claim runs out.
    sqlx::query(
        "UPDATE notifications SET state = 'sending', attempts = 1, due_at = now() - interval '1 second'",
    )
    .execute(w.db.store.pool())
    .await?;
    let (mailer, outbox) = Mailer::capture();
    let s = &w.c.state;
    assert_eq!(deliver::send_due(&s.store, &s.settings, &mailer).await?, 1);
    let sent = std::mem::take(&mut *outbox.lock().expect("no panic"));
    assert!(sent[0].body.contains("Host: core-sw-01"), "{}", sent[0].body);
    Ok(w.db.drop_db().await?)
}

#[tokio::test]
async fn a_deleted_host_ends_its_alerts() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut w = World::new(db).await?;
    let core = w.host("core-sw-01", 1).await?;
    w.result(core, HostState::Down).await?;
    assert_eq!(w.later(5).await?.len(), 1);
    let id = w.problem().await?;
    w.c.ok("DELETE", &format!("/api/v2/hosts/{core}"), None).await?;
    assert_eq!(
        w.later(5).await?,
        ["noc@example.org: [Sentinel] Resolved: core-sw-01 is down"]
    );
    assert_eq!(w.later(120 * MIN).await?, NOBODY);
    // Who was told is still there.
    let e =
        w.c.ok("GET", &format!("/api/v2/problems/{id}/events"), None)
            .await?;
    let told = e
        .as_array()
        .into_iter()
        .flatten()
        .filter(|x| x["kind"] == "alert");
    assert_eq!(told.count(), 2, "{e}");
    Ok(w.db.drop_db().await?)
}

#[tokio::test]
async fn administrators_change_what_alerts_say() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut w = World::new(db).await?;
    let all = "/api/v2/alert-templates";
    let list = w.c.ok("GET", all, None).await?;
    assert_eq!(list["standard"].as_array().map(Vec::len), Some(6), "{list}");
    assert_eq!(list["changed"], json!([]));

    let text = json!({"subject": "{HOST.NAME}!", "body": "It said: {ITEM.VALUE}\nOn {SERVICE.NAME}\n<b>{HOST.IP}</b>"});
    let shown =
        w.c.ok("POST", &format!("{all}/problem/preview"), Some(text.clone()))
            .await?;
    assert_eq!(shown["subject"], "core-sw-01!", "{shown}");
    assert_eq!(
        shown["text"],
        "It said: No answer in 5 seconds\nOn Uplink\n<b>10.20.0.1</b>"
    );
    let html = shown["html"].as_str().unwrap_or_default();
    assert!(
        html.contains("&lt;b&gt;10.20.0.1&lt;/b&gt;") && !html.contains("<b>"),
        "{html}"
    );

    // Mistakes are named; nobody else's business is changed.
    for (field, subject, body) in [
        ("subject", " ", "x"),
        ("subject", "a\nb", "x"),
        ("subject", "{HOST.NMAE}", "x"),
        ("body", "x", ""),
        ("body", "x", "{NOPE}"),
    ] {
        let r =
            w.c.send(
                "PUT",
                &format!("{all}/problem"),
                Some(json!({"subject": subject, "body": body})),
            )
            .await?;
        assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{subject}");
        assert!(r.body["error"]["fields"][field].is_string(), "{}", r.body);
    }
    for path in ["nothing", "nothing/preview"] {
        let method = if path == "nothing" { "PUT" } else { "POST" };
        let r =
            w.c.send(method, &format!("{all}/{path}"), Some(text.clone()))
                .await?;
        assert_eq!(r.status, StatusCode::NOT_FOUND, "{path}");
    }

    // For every channel, then for email only: the channel's own wins.
    w.c.ok("PUT", &format!("{all}/problem"), Some(text)).await?;
    let channel = w.c.ok("GET", "/api/v2/alert-channels", None).await?[0]["id"].clone();
    let own = json!({"channel_id": channel, "subject": "Email: {EVENT.NAME}", "body": "{ITEM.VALUE}"});
    w.c.ok("PUT", &format!("{all}/problem"), Some(own.clone()))
        .await?;
    w.c.ok("PUT", &format!("{all}/problem"), Some(own)).await?;
    let list = w.c.ok("GET", all, None).await?;
    assert_eq!(list["changed"].as_array().map(Vec::len), Some(2), "{list}");
    w.c.ok(
        "PUT",
        "/api/v2/settings",
        Some(json!({"changes": {"general.external_url": "https://monitor.example.org"}})),
    )
    .await?;
    let core = w.host("core-sw-01", 1).await?;
    w.result(core, HostState::Down).await?;
    let s = w.c.state.clone();
    alerts::tick(&s.store, &s.settings, &w.mailer, w.now + 5).await?;
    deliver::send_due(&s.store, &s.settings, &w.mailer).await?;
    let sent = std::mem::take(&mut *w.outbox.lock().expect("no panic"));
    assert_eq!(sent[0].subject, "Email: core-sw-01 is down");
    let link = format!("https://monitor.example.org/problems/{}", w.problem().await?);
    assert!(
        sent[0].body.starts_with(&format!(
            "No answer\n\nOpen the problem: {link}\n\n--\nSent by Sentinel"
        )),
        "{}",
        sent[0].body
    );
    let html = sent[0].html.clone().unwrap_or_default();
    assert!(html.contains(&format!("href=\"{link}\"")), "{html}");
    let macros: Value = sqlx::query_scalar("SELECT macros FROM notifications")
        .fetch_one(w.db.store.pool())
        .await?;
    assert_eq!(macros["HOST.IP"], "10.20.1.5", "{macros}");

    // Back to the one for every channel, and to Sentinel's own.
    w.c.ok("DELETE", &format!("{all}/problem?channel_id={channel}"), None)
        .await?;
    w.c.ok("DELETE", &format!("{all}/problem"), None).await?;
    let list = w.c.ok("GET", all, None).await?;
    assert_eq!(list["changed"], json!([]));
    let changes: i64 =
        sqlx::query_scalar("SELECT count(*) FROM config_changes WHERE object_type = 'alert_template'")
            .fetch_one(w.db.store.pool())
            .await?;
    assert_eq!(changes, 4, "one that changes nothing is not a change");

    sqlx::query("UPDATE user_roles SET role_id = (SELECT id FROM roles WHERE name = 'Viewer')")
        .execute(w.db.store.pool())
        .await?;
    assert_eq!(w.c.send("GET", all, None).await?.status, StatusCode::FORBIDDEN);
    Ok(w.db.drop_db().await?)
}

#[tokio::test]
async fn an_action_is_tried_on_a_past_problem() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut w = World::new(db).await?;
    let bo = w.person("bo", None).await?;
    w.c.ok(
        "PUT",
        "/api/v2/settings",
        Some(json!({"changes": {"smtp.host": "mail.example.org", "smtp.from": "sentinel@example.org"}})),
    )
    .await?;
    let core = w.host("core-sw-01", 1).await?;
    // Down for two hours, acknowledged after 70 minutes, and in downtime for
    // the first five.
    sqlx::query(
        "WITH p AS (
             INSERT INTO problems (host_id, service, severity, output, opened_at, last_change_at, announced,
                                   acked_at, acked_by, closed_at)
             VALUES ($1, '', 'high', 'No answer', now() - INTERVAL '180 min', now(), true,
                     now() - INTERVAL '110 min', 'Alex', now() - INTERVAL '60 min')),
         d AS (INSERT INTO downtimes (reason, starts_at, ends_at, author)
               VALUES ('Patching', now() - INTERVAL '4 hours', now() - INTERVAL '175 min', 'noc') RETURNING id)
         INSERT INTO downtime_hosts (downtime_id, host_id, starts_at, ends_at)
         SELECT id, $1, now() - INTERVAL '4 hours', now() - INTERVAL '175 min' FROM d",
    )
    .bind(core)
    .execute(w.db.store.pool())
    .await?;
    let problem = w.problem().await?;
    let action = json!({
        "name": "Escalate",
        "conditions": [{"kind": "severity", "at_least": "high"}],
        "steps": [
            {"kind": "send", "to": [{"kind": "user", "id": bo}], "repeat_minutes": 30},
            {"kind": "send", "after_minutes": 60, "to": [{"kind": "everyone"}]},
            {"kind": "send", "after_minutes": 90, "to": [{"kind": "everyone"}]},
        ],
    });
    let path = "/api/v2/alert-actions/replay";
    let body = json!({"problem_id": problem, "action": action});
    let r = w.c.ok("POST", path, Some(body.clone())).await?;
    let got: Vec<(i64, &str, i64, usize)> = r["entries"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|e| {
            (
                (e["after_seconds"].as_i64().unwrap_or_default() + 30) / MIN,
                e["kind"].as_str().unwrap_or_default(),
                e["step"].as_i64().unwrap_or_default(),
                e["people"].as_array().map_or(0, Vec::len),
            )
        })
        .collect();
    assert_eq!(
        got,
        [
            (0, "wait", 1, 0),
            (5, "problem", 1, 1),
            (35, "repeat", 1, 1),
            (60, "problem", 2, 2),
            (65, "repeat", 1, 1),
            (120, "recovery", 0, 2),
        ],
        "{r}"
    );
    assert_eq!(r["entries"][0]["reason"], "It is in downtime.");
    assert_eq!(r["entries"][1]["people"][0]["name"], "bo");

    // Not for this one; nothing was saved or queued; and what does not
    // exist is said.
    let mut other = body.clone();
    other["action"]["conditions"][0]["at_least"] = json!("disaster");
    let r = w.c.ok("POST", path, Some(other)).await?;
    assert_eq!(r["matches"], false, "{r}");
    let left: i64 = sqlx::query_scalar(
        "SELECT (SELECT count(*) FROM notifications) + (SELECT count(*) FROM alert_escalations)
                + (SELECT count(*) FROM alert_actions WHERE name = 'Escalate')",
    )
    .fetch_one(w.db.store.pool())
    .await?;
    assert_eq!(left, 0);
    let mut other = body.clone();
    other["problem_id"] = json!(999_999);
    assert_eq!(
        w.c.send("POST", path, Some(other)).await?.status,
        StatusCode::NOT_FOUND
    );
    let mut other = body;
    other["action"]["steps"] = json!([]);
    assert_eq!(
        w.c.send("POST", path, Some(other)).await?.status,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    Ok(w.db.drop_db().await?)
}

#[tokio::test]
async fn a_flood_arrives_as_a_few_messages() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut w = World::new(db).await?;
    w.c.ok(
        "PUT",
        "/api/v2/settings",
        Some(
            json!({"changes": {"alerts.digest_seconds": 60, "alerts.storm_messages": 3, "smtp.host": "mail.example.org",
                                "smtp.from": "sentinel@example.org",
                                "general.external_url": "https://monitor.example.org"}}),
        ),
    )
    .await?;
    let pool = w.db.store.pool().clone();
    // 500 hosts go down in the same minute.
    let open = |from: i32, to: i32, severity: &'static str| {
        let pool = pool.clone();
        async move {
            sqlx::query(
                "WITH h AS (INSERT INTO hosts (folder_id, name, check_mode)
                            SELECT 1, 'sw-' || n, 'none' FROM generate_series($1, $2) AS n RETURNING id)
                 INSERT INTO problems (host_id, service, severity, output, opened_at, last_change_at, announced)
                 SELECT id, '', $3, 'No answer', now(), now(), true FROM h",
            )
            .bind(from)
            .bind(to)
            .bind(severity)
            .execute(&pool)
            .await
        }
    };
    // The address got its last message this many seconds longer ago.
    let ago = |seconds: i32| {
        let pool = pool.clone();
        async move {
            sqlx::query("UPDATE notifications SET finished_at = finished_at - make_interval(secs => $1)")
                .bind(f64::from(seconds))
                .execute(&pool)
                .await
        }
    };
    open(1, 500, "high").await?;
    let begun = std::time::Instant::now();
    assert_eq!(
        w.later(5).await?,
        ["noc@example.org: [Sentinel] 500 new problems (worst: High)"]
    );
    assert!(
        begun.elapsed().as_secs() < 60,
        "500 problems took {:?}",
        begun.elapsed()
    );
    let log = w.c.ok("GET", "/api/v2/delivery-log?q=sw-7", None).await?;
    assert_eq!(log["items"][0]["together"], 499, "{log}");
    let told: i64 = sqlx::query_scalar("SELECT count(*) FROM problem_events WHERE kind = 'alert'")
        .fetch_one(&pool)
        .await?;
    assert_eq!(told, 500);

    // The next ones wait a minute for each other.
    open(501, 501, "high").await?;
    assert_eq!(w.later(5).await?, NOBODY);
    open(502, 502, "high").await?;
    assert_eq!(w.later(5).await?, NOBODY);
    ago(60).await?;
    assert_eq!(
        w.later(5).await?,
        ["noc@example.org: [Sentinel] 2 new problems (worst: High)"]
    );
    // After three messages the wait is five minutes, but not for a
    // disaster, and what waits goes along.
    ago(60).await?;
    open(503, 503, "high").await?;
    assert_eq!(
        w.later(5).await?,
        ["noc@example.org: [Sentinel] High: sw-503 is down"]
    );
    ago(60).await?;
    open(504, 504, "high").await?;
    assert_eq!(w.later(5).await?, NOBODY);
    open(505, 505, "disaster").await?;
    assert_eq!(
        w.later(5).await?,
        ["noc@example.org: [Sentinel] 2 new problems (worst: Disaster)"]
    );
    // One that is over before its message went out is never heard of.
    open(506, 506, "high").await?;
    assert_eq!(w.later(5).await?, NOBODY);
    sqlx::query("UPDATE problems SET closed_at = now() WHERE id = (SELECT max(id) FROM problems)")
        .execute(&pool)
        .await?;
    ago(300).await?;
    assert_eq!(w.later(5).await?, NOBODY);
    // A test message goes out at once.
    let media = w.c.ok("GET", "/api/v2/media", None).await?;
    open(507, 507, "high").await?;
    assert_eq!(w.later(5).await?.len(), 1);
    w.c.ok("POST", &format!("/api/v2/media/{}/test", id(&media[0])), None)
        .await?;
    assert_eq!(w.later(5).await?, ["noc@example.org: [Sentinel] Test message"]);
    drop(pool);
    Ok(w.db.drop_db().await?)
}
