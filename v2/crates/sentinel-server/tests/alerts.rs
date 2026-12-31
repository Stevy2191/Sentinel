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
use sentinel_notify::Outbound;
use sentinel_probes::names::ExactNames;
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
    out: Outbound,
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
            out: Outbound::new(ExactNames)?,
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
        deliver::send_due(&s.store, &s.settings, &self.mailer, &self.out).await?;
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
    // By a heading, either way around.
    let ids = |v: &Value| -> Vec<i64> {
        v["items"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|n| n["id"].as_i64())
            .collect()
    };
    let up = w.c.ok("GET", "/api/v2/delivery-log?sort=at", None).await?;
    let mut down = ids(&w
        .c
        .ok("GET", "/api/v2/delivery-log?sort=at&dir=desc", None)
        .await?);
    assert!(down.len() > 1);
    assert_eq!(up["total"], down.len(), "{up}");
    down.sort_unstable();
    let mut all = ids(&up);
    let times: Vec<&str> = up["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|n| n["at"].as_str())
        .collect();
    assert!(times.len() == all.len() && times.is_sorted(), "{times:?}");
    all.sort_unstable();
    assert_eq!(all, down);
    for key in ["problem", "action", "to", "state"] {
        let v =
            w.c.ok("GET", &format!("/api/v2/delivery-log?sort={key}"), None)
                .await?;
        assert_eq!(v["total"], down.len(), "{key}");
    }
    let r = w.c.send("GET", "/api/v2/delivery-log?sort=error", None).await?;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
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

/// A value that goes back and forth across a level is news only once.
#[tokio::test]
async fn it_got_worse_only_when_it_is_worse_than_what_people_heard() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut w = World::new(db).await?;
    let core = w.host("core-sw-01", 1).await?;
    w.result(core, HostState::Down).await?;
    assert_eq!(w.later(5).await?.len(), 1);
    // As a check does it, not a person.
    for (severity, told) in [
        ("warning", 0),
        ("high", 0),
        ("disaster", 1),
        ("high", 0),
        ("disaster", 0),
    ] {
        sqlx::query("UPDATE problems SET severity = $1, last_change_at = now()")
            .bind(severity)
            .execute(w.db.store.pool())
            .await?;
        let got = w.later(5).await?;
        assert_eq!(got.len(), told, "{severity}: {got:?}");
    }
    Ok(w.db.drop_db().await?)
}

/// A funny last line comes only when somebody turned it on.
#[tokio::test]
async fn jokes_come_last_and_only_when_wanted() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut w = World::new(db).await?;
    let core = w.host("core-sw-01", 1).await?;
    let mut last = Vec::new();
    for on in [false, true] {
        let set = json!({"changes": {"alerts.jokes": on}});
        w.c.ok("PUT", "/api/v2/settings", Some(set)).await?;
        w.result(core, HostState::Down).await?;
        w.later(5).await?;
        let body: String = sqlx::query_scalar("SELECT body FROM notifications ORDER BY id DESC LIMIT 1")
            .fetch_one(w.db.store.pool())
            .await?;
        last.push(body.trim().lines().last().unwrap_or_default().to_owned());
        w.result(core, HostState::Up).await?;
        w.later(5).await?;
    }
    assert!(last[0].starts_with("Since: "), "{last:?}");
    assert!(
        !last[1].contains(": ") && last[1].ends_with(['.', '?']),
        "{last:?}"
    );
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
        assert_eq!(
            deliver::send_due(&s.store, &s.settings, &w.mailer, &w.out).await?,
            0
        );
        sqlx::query("UPDATE notifications SET due_at = now()")
            .execute(w.db.store.pool())
            .await?;
        deliver::send_due(&s.store, &s.settings, &w.mailer, &w.out).await?;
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
    assert_eq!(
        deliver::send_due(&s.store, &s.settings, &mailer, &w.out).await?,
        1
    );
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
    deliver::send_due(&s.store, &s.settings, &w.mailer, &w.out).await?;
    let sent = std::mem::take(&mut *w.outbox.lock().expect("no panic"));
    assert_eq!(sent[0].subject, "Email: core-sw-01 is down");
    let link = format!("https://monitor.example.org/problems/{}", w.problem().await?);
    assert!(
        sent[0].body.starts_with(&format!(
            "No answer\n\nOpen the problem: {link}\n\nAcknowledge: https://"
        )) && sent[0].body.contains("\n\n--\nSent by Sentinel"),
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

/// The exit test of phase 2 (H1); its third part is
/// `a_flood_arrives_as_a_few_messages`.
#[tokio::test]
async fn a_pulled_uplink_is_one_alert_and_goes_up_after_ten_minutes() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut w = World::new(db).await?;
    let boss = w.person("boss", None).await?;
    let noc: i64 = sqlx::query_scalar("SELECT id FROM users WHERE username = 'noc'")
        .fetch_one(w.db.store.pool())
        .await?;
    let id_of_first = id(&w.c.ok("GET", "/api/v2/alert-actions", None).await?[0]);
    w.c.ok(
        "PUT",
        &format!("/api/v2/alert-actions/{id_of_first}"),
        Some(json!({
            "name": "Tell the team",
            "conditions": [{"kind": "severity", "at_least": "high"}],
            "steps": [
                {"kind": "send", "to": [{"kind": "user", "id": noc}]},
                {"kind": "send", "after_minutes": 10, "to": [{"kind": "user", "id": boss}]},
            ],
        })),
    )
    .await?;

    let core = w.host("core-sw-01", 1).await?;
    w.result(core, HostState::Up).await?;
    let mut children = Vec::new();
    for n in 1..=40 {
        let child = w.host(&format!("access-sw-{n:02}"), 1).await?;
        let body = json!({"parents": [core]});
        w.c.ok("PUT", &format!("/api/v2/hosts/{child}/relatives"), Some(body))
            .await?;
        w.result(child, HostState::Up).await?;
        children.push(child);
    }
    assert_eq!(w.later(5).await?, NOBODY);

    // The uplink is pulled. Some of the switches behind it are found down
    // before the core is.
    w.now += 60;
    for child in &children[..20] {
        w.result(*child, HostState::Down).await?;
    }
    assert_eq!(w.later(1).await?, NOBODY, "nobody hears of a switch behind it");
    w.result(core, HostState::Down).await?;
    for child in &children[20..] {
        w.result(*child, HostState::Down).await?;
    }
    let s = w.c.state.clone();
    alerts::tick(&s.store, &s.settings, &w.mailer, w.now + 5).await?;
    deliver::send_due(&s.store, &s.settings, &w.mailer, &w.out).await?;
    let sent = std::mem::take(&mut *w.outbox.lock().expect("no panic"));
    let subjects: Vec<_> = sent.iter().map(|e| (e.to.as_str(), e.subject.as_str())).collect();
    assert_eq!(
        subjects,
        [("noc@example.org", "[Sentinel] High: core-sw-01 is down")]
    );
    assert!(
        sent[0]
            .body
            .contains("40 other hosts cannot be reached because of it: access-sw-01, access-sw-02, "),
        "{}",
        sent[0].body
    );
    assert!(
        sent[0].body.contains(" access-sw-10 and 30 more."),
        "{}",
        sent[0].body
    );

    // Nobody acknowledges it.
    assert_eq!(w.later(9 * MIN).await?, NOBODY);
    assert_eq!(
        w.later(MIN + 5).await?,
        ["boss@example.org: [Sentinel] High: core-sw-01 is down"]
    );

    // Plugged in again: both hear that it is over, and of nothing else.
    w.result(core, HostState::Up).await?;
    for child in &children {
        w.result(*child, HostState::Up).await?;
    }
    assert_eq!(
        w.later(5).await?,
        [
            "boss@example.org: [Sentinel] Resolved: core-sw-01 is down",
            "noc@example.org: [Sentinel] Resolved: core-sw-01 is down",
        ]
    );
    assert_eq!(w.later(120 * MIN).await?, NOBODY);
    Ok(w.db.drop_db().await?)
}

/// The token of the link to acknowledge in an email.
fn ack_token(body: &str) -> Option<String> {
    let at = body.find("https://monitor.example.org/acknowledge#token=")?;
    let link = body[at..].split_whitespace().next()?;
    link.split_once("token=").map(|(_, t)| t.to_owned())
}

#[tokio::test]
async fn the_link_in_a_message_acknowledges_once() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut w = World::new(db).await?;
    w.c.ok(
        "PUT",
        "/api/v2/settings",
        Some(json!({"changes": {"general.external_url": "https://monitor.example.org"}})),
    )
    .await?;
    let bo = w.person("bo", None).await?;
    let core = w.host("core-sw-01", 1).await?;
    let mail = async |w: &mut World, seconds: i64| -> Result<Vec<Email>> {
        w.now += seconds;
        let s = &w.c.state;
        alerts::tick(&s.store, &s.settings, &w.mailer, w.now).await?;
        deliver::send_due(&s.store, &s.settings, &w.mailer, &w.out).await?;
        Ok(std::mem::take(&mut *w.outbox.lock().expect("no panic")))
    };
    w.result(core, HostState::Down).await?;
    let sent = mail(&mut w, 5).await?;
    // Bo is a Viewer, who may not acknowledge.
    let find = |to: &str| sent.iter().find(|e| e.to == to).map(|e| e.body.clone());
    assert_eq!(ack_token(&find("bo@example.org").unwrap_or_default()), None);
    let token = ack_token(&find("noc@example.org").unwrap_or_default()).unwrap_or_default();
    let html = sent.iter().filter_map(|e| e.html.as_deref());
    assert!(html.into_iter().any(|h| h.contains(">Acknowledge</a>")));
    let kept: String = sqlx::query_scalar("SELECT string_agg(n::text, '') FROM notifications n")
        .fetch_one(w.db.store.pool())
        .await?;
    assert!(!kept.contains("acknowledge#"), "links are not kept");

    // Nobody needs to be signed in. Looking changes nothing.
    let cookie = std::mem::take(&mut w.c.cookie);
    let (path, look) = ("/api/v2/acknowledge", "/api/v2/acknowledge/check");
    let body = Some(json!({"token": token}));
    for _ in 0..2 {
        let v = w.c.ok("POST", look, body.clone()).await?;
        assert_eq!((&v["person"], &v["open"]), (&json!("Alex"), &json!(1)), "{v}");
        assert_eq!(v["problems"][0]["name"], "core-sw-01 is down");
    }
    // One wrong character, or no token at all.
    let first = if token.starts_with('A') { "B" } else { "A" };
    let forged = format!("{first}{}", token.get(1..).unwrap_or_default());
    for bad in [forged.as_str(), "", "x"] {
        let r = w.c.send("POST", path, Some(json!({"token": bad}))).await?;
        assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{bad}");
    }
    // Someone who was turned off meanwhile.
    let turn = async |w: &World, off: bool| {
        sqlx::query("UPDATE users SET disabled = $1 WHERE username = 'noc'")
            .bind(off)
            .execute(w.db.store.pool())
            .await
    };
    turn(&w, true).await?;
    let r = w.c.send("POST", path, body.clone()).await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    turn(&w, false).await?;

    let v = w.c.ok("POST", path, body.clone()).await?;
    assert_eq!(v["open"], 0, "{v}");
    assert_eq!(v["problems"][0]["state"], "acknowledged");
    for p in [path, look] {
        let r = w.c.send("POST", p, body.clone()).await?;
        assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "it works once");
        assert!(r.body["error"]["fields"]["token"].is_string(), "{}", r.body);
    }
    w.c.cookie = cookie;
    let (by, via): (String, String) = sqlx::query_as(
        "SELECT actor_name, detail->>'via' FROM audit_log WHERE action = 'problem.acknowledge'",
    )
    .fetch_one(w.db.store.pool())
    .await?;
    assert_eq!((by.as_str(), via.as_str()), ("noc", "the link in an alert"));

    // The message that someone is on it has no link, and nobody is told
    // again.
    let sent = mail(&mut w, 5).await?;
    assert!(sent.iter().all(|e| ack_token(&e.body).is_none()), "{sent:?}");
    assert!(mail(&mut w, 120 * MIN).await?.is_empty());

    // Several in one message are acknowledged together; those someone took
    // meanwhile stay theirs.
    w.c.ok(
        "PUT",
        "/api/v2/settings",
        Some(json!({"changes": {"alerts.digest_seconds": 1}})),
    )
    .await?;
    sqlx::query("UPDATE notifications SET finished_at = finished_at - INTERVAL '1 minute'")
        .execute(w.db.store.pool())
        .await?;
    for name in ["edge-01", "edge-02", "edge-03"] {
        let id = w.host(name, 1).await?;
        w.result(id, HostState::Down).await?;
    }
    let sent = mail(&mut w, 5).await?;
    let all = sent
        .iter()
        .find(|e| e.to == "noc@example.org")
        .map(|e| e.body.clone())
        .unwrap_or_default();
    assert!(all.contains("Acknowledge all 3: https://"), "{all}");
    sqlx::query(
        "UPDATE problems SET acked_at = now(), acked_by = 'Bo', acked_by_id = $1
         WHERE id = (SELECT max(id) FROM problems)",
    )
    .bind(bo)
    .execute(w.db.store.pool())
    .await?;
    let body = Some(json!({"token": ack_token(&all)}));
    let v = w.c.ok("POST", look, body.clone()).await?;
    assert_eq!((&v["open"], &v["total"]), (&json!(2), &json!(3)), "{v}");
    assert_eq!(v["problems"][2]["acked_by"], "Bo", "{v}");

    // 0 hours: no links, and those out there stop working.
    let hours = |n: i64| Some(json!({"changes": {"alerts.ack_link_hours": n}}));
    w.c.ok("PUT", "/api/v2/settings", hours(0)).await?;
    let r = w.c.send("POST", path, body.clone()).await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    w.c.ok("PUT", "/api/v2/settings", hours(24)).await?;
    w.c.ok("POST", path, body).await?;
    let mine: i64 =
        sqlx::query_scalar("SELECT count(*) FROM problems WHERE acked_by = 'Alex' OR acked_by = 'noc'")
            .fetch_one(w.db.store.pool())
            .await?;
    assert_eq!(mine, 3);
    Ok(w.db.drop_db().await?)
}

/// What a stand-in for other systems got: path, `Authorization` and body.
type Got = Arc<Mutex<Vec<(String, String, String)>>>;

/// Answers 503 to `/busy`, 200 to anything else.
async fn other_system() -> Result<(String, Got)> {
    let got = Got::default();
    let keep = got.clone();
    let router = axum::Router::new().fallback(move |req: Request<Body>| {
        let keep = keep.clone();
        async move {
            let path = req.uri().path().to_owned();
            let auth = req
                .headers()
                .get(header::AUTHORIZATION)
                .and_then(|v| v.to_str().ok())
                .unwrap_or_default()
                .to_owned();
            let body = req
                .into_body()
                .collect()
                .await
                .map(|b| b.to_bytes())
                .unwrap_or_default();
            let busy = path == "/busy";
            keep.lock()
                .expect("no panic")
                .push((path, auth, String::from_utf8_lossy(&body).into_owned()));
            if busy {
                (
                    StatusCode::SERVICE_UNAVAILABLE,
                    [(header::RETRY_AFTER, "300")],
                    "busy",
                )
            } else {
                (StatusCode::OK, [(header::RETRY_AFTER, "0")], "ok")
            }
        }
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let url = format!("http://{}", listener.local_addr()?);
    tokio::spawn(async move { axum::serve(listener, router).await });
    Ok((url, got))
}

fn take(got: &Got) -> Vec<(String, String, String)> {
    std::mem::take(&mut *got.lock().expect("no panic"))
}

#[tokio::test]
async fn channels_keep_their_secrets() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut w = World::new(db).await?;
    let channels = "/api/v2/alert-channels";
    for (field, body) in [
        ("kind", json!({"kind": "pigeon", "name": "x"})),
        ("kind", json!({"kind": "email", "name": "x"})),
        ("name", json!({"kind": "ntfy", "name": " "})),
        ("name", json!({"kind": "ntfy", "name": "EMAIL", "settings": {}})),
        ("url", json!({"kind": "teams", "name": "x"})),
        (
            "url",
            json!({"kind": "teams", "name": "x", "settings": {"url": "http://hooks.example.org/a"}}),
        ),
        (
            "settings",
            json!({"kind": "webex", "name": "x", "settings": {"token": "t", "colour": "red"}}),
        ),
        (
            "template",
            json!({"kind": "webhook", "name": "x",
                   "settings": {"url": "https://a.example.org", "template": "{"}}),
        ),
        (
            "address",
            json!({"kind": "ntfy", "name": "x", "address": "no/topic"}),
        ),
        (
            "address",
            json!({"kind": "teams", "name": "x", "address": "a", "settings": {"url": "https://a.example.org"}}),
        ),
    ] {
        let r = w.c.send("POST", channels, Some(body)).await?;
        assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{field}: {}", r.body);
        assert!(
            r.body["error"]["fields"][field].is_string(),
            "{field}: {}",
            r.body
        );
    }

    let hook = json!({
        "kind": "webhook", "name": "Chat bot",
        "settings": {"url": "https://bot.example.org/in/s3cret-path",
                     "headers": [{"name": "Authorization", "value": "Bearer s3cret-token"}]},
    });
    let made = w.c.ok("POST", channels, Some(hook)).await?;
    let path = format!("{channels}/{}", id(&made));
    assert_eq!(made["secrets_set"], json!(["headers", "url"]));
    assert_eq!(made["header_names"], json!(["Authorization"]));
    assert_eq!(made["server"], "https://bot.example.org");
    let kept = json!({"kind": "webhook", "name": "Bot", "settings": {
        "method": "PUT", "headers": [{"name": "Authorization"}]}});
    w.c.ok("PUT", &path, Some(kept)).await?;
    // The token cannot be sent elsewhere without knowing it.
    let away = json!({"kind": "webhook", "name": "Bot", "settings": {
        "url": "https://evil.example.net", "headers": [{"name": "Authorization"}]}});
    let r = w.c.send("PUT", &path, Some(away)).await?;
    assert!(r.body["error"]["fields"]["headers"].is_string(), "{}", r.body);
    let all = [
        w.c.ok("GET", &path, None).await?,
        w.c.ok("GET", channels, None).await?,
        w.c.ok("GET", "/api/v2/audit?limit=50", None).await?,
    ];
    for v in &all {
        assert!(!v.to_string().contains("s3cret"), "{v}");
    }
    assert!(all[2].to_string().contains("alert_channel"), "{}", all[2]);
    let plain: Vec<u8> = sqlx::query_scalar("SELECT secrets FROM alert_channels WHERE kind = 'webhook'")
        .fetch_one(w.db.store.pool())
        .await?;
    assert!(!String::from_utf8_lossy(&plain).contains("s3cret"));

    // Email stays, and has its settings elsewhere.
    let email = all[1]
        .as_array()
        .into_iter()
        .flatten()
        .find(|c| c["kind"] == "email")
        .cloned()
        .unwrap_or_default();
    assert_eq!(
        (&email["personal"], &email["shared"]),
        (&json!(true), &json!(false))
    );
    let r =
        w.c.send("DELETE", &format!("{channels}/{}", id(&email)), None)
            .await?;
    assert_eq!(r.status, StatusCode::CONFLICT);
    // Nobody can have a webhook as media.
    let mine = json!({"channel_id": id(&made), "address": "x"});
    let r = w.c.send("POST", "/api/v2/media", Some(mine)).await?;
    assert!(r.body["error"]["fields"]["channel_id"].is_string(), "{}", r.body);

    // Changes need settings.manage.
    w.c.ok("DELETE", &path, None).await?;
    assert_eq!(w.c.send("GET", &path, None).await?.status, StatusCode::NOT_FOUND);
    sqlx::query("UPDATE user_roles SET role_id = (SELECT id FROM roles WHERE name = 'Viewer')")
        .execute(w.db.store.pool())
        .await?;
    let ntfy = json!({"kind": "ntfy", "name": "Phones"});
    let r = w.c.send("POST", channels, Some(ntfy)).await?;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    w.c.ok("GET", channels, None).await?;
    Ok(w.db.drop_db().await?)
}

#[tokio::test]
async fn messages_go_out_by_every_channel() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut w = World::new(db).await?;
    let (url, got) = other_system().await?;
    sqlx::query(
        "INSERT INTO settings (key, value) VALUES ('general.external_url', '\"https://monitor.example.org\"')",
    )
    .execute(w.db.store.pool())
    .await?;
    let channels = "/api/v2/alert-channels";
    let hook = id(&w
        .c
        .ok(
            "POST",
            channels,
            Some(json!({"kind": "webhook", "name": "Chat bot", "settings": {
                "url": format!("{url}/hook"),
                "template": r#"{"text": "{HOST.NAME} {EVENT.KIND} {EVENT.SEVERITY} {EVENT.URL}"}"#,
                "headers": [{"name": "Authorization", "value": "Bearer one"}]}})),
        )
        .await?);
    let ntfy = id(&w
        .c
        .ok(
            "POST",
            channels,
            Some(json!({"kind": "ntfy", "name": "Phones", "settings": {"url": url, "token": "tk_two"}})),
        )
        .await?);
    let sms = id(&w
        .c
        .ok(
            "POST",
            channels,
            Some(json!({"kind": "sms", "name": "Text", "settings": {"gateway": "sms.example.org"}})),
        )
        .await?);
    for (channel, address) in [(ntfy, "alex-phone"), (sms, "555 123 4567")] {
        let m = json!({"channel_id": channel, "address": address});
        w.c.ok("POST", "/api/v2/media", Some(m)).await?;
    }
    let bad = json!({"channel_id": sms, "address": "call me"});
    let r = w.c.send("POST", "/api/v2/media", Some(bad)).await?;
    assert!(r.body["error"]["fields"]["address"].is_string(), "{}", r.body);

    // An action also tells the webhook itself; ntfy has no topic of its own.
    let actions = "/api/v2/alert-actions";
    let mut team = w.c.ok("GET", actions, None).await?[0].clone();
    let team_path = format!("{actions}/{}", id(&team));
    team["steps"][0]["to"] = json!([{"kind": "everyone"}, {"kind": "channel", "id": ntfy}]);
    let r = w.c.send("PUT", &team_path, Some(team.clone())).await?;
    assert!(r.body["error"]["fields"]["steps"].is_string(), "{}", r.body);
    team["steps"][0]["to"] = json!([{"kind": "everyone"}, {"kind": "channel", "id": hook}]);
    w.c.ok("PUT", &team_path, Some(team)).await?;
    let r = w.c.send("DELETE", &format!("{channels}/{hook}"), None).await?;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.body);

    let core = w.host("core-sw-01", 1).await?;
    w.result(core, HostState::Down).await?;
    // Email, and the text message by the same mail server.
    assert_eq!(
        w.later(5).await?,
        [
            "5551234567@sms.example.org: ",
            "noc@example.org: [Sentinel] High: core-sw-01 is down",
        ]
    );
    let p = w.problem().await?;
    let mut sent = take(&got);
    sent.sort();
    assert_eq!(sent.len(), 2, "{sent:?}");
    let text = |v: &(String, String, String)| serde_json::from_str::<Value>(&v.2).unwrap_or_default();
    let phone = text(&sent[0]);
    assert_eq!(sent[0].1, "Bearer tk_two");
    assert_eq!(phone["topic"], "alex-phone", "{phone}");
    assert_eq!(phone["title"], "[Sentinel] High: core-sw-01 is down");
    assert!(!phone["message"].to_string().contains("Sent by"), "{phone}");
    assert_eq!(
        (sent[1].0.as_str(), sent[1].1.as_str(), &text(&sent[1])["text"]),
        (
            "/hook",
            "Bearer one",
            &json!(format!(
                "core-sw-01 problem high https://monitor.example.org/problems/{p}"
            ))
        )
    );
    let events =
        w.c.ok("GET", &format!("/api/v2/problems/{p}/events"), None)
            .await?;
    assert!(
        events
            .to_string()
            .contains(r#"{"channels":[],"name":"Chat bot"}"#),
        "{events}"
    );
    // The webhook hears the rest too.
    w.act(json!({"action": "acknowledge"})).await?;
    assert_eq!(w.later(5).await?, NOBODY);
    let sent = take(&got);
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(sent[0].2.contains("core-sw-01 acknowledged"), "{sent:?}");
    w.result(core, HostState::Up).await?;
    w.later(5).await?;
    let sent = take(&got);
    assert_eq!(sent.len(), 2);
    assert!(
        sent.iter().any(|s| s.2.contains("core-sw-01 recovery")),
        "{sent:?}"
    );
    let list = w.c.ok("GET", channels, None).await?;
    let hooks = list
        .as_array()
        .into_iter()
        .flatten()
        .find(|c| c["id"] == hook)
        .cloned()
        .unwrap_or_default();
    assert_eq!((&hooks["sent"], &hooks["failed"]), (&json!(3), &json!(0)));

    // Busy: tried again when it said, not before. Turned off: a test goes
    // out all the same.
    let path = format!("{channels}/{hook}");
    let busy = json!({"kind": "webhook", "name": "Chat bot", "enabled": false,
                      "settings": {"url": format!("{url}/busy")}});
    w.c.ok("PUT", &path, Some(busy)).await?;
    w.c.ok("POST", &format!("{path}/test"), Some(json!({}))).await?;
    w.later(5).await?;
    let sent = take(&got);
    assert_eq!(sent.len(), 1, "{sent:?}");
    // The headers were left out of the last change, so they were kept.
    assert_eq!(sent[0].1, "Bearer one");
    let wait: i64 = sqlx::query_scalar(
        "SELECT extract(epoch FROM due_at - now())::BIGINT FROM notifications WHERE kind = 'test' AND state = 'queued'",
    )
    .fetch_one(w.db.store.pool())
    .await?;
    assert!((250..=300).contains(&wait), "{wait}");
    // Not twice in half a minute, and a personal channel needs an address.
    let r = w.c.send("POST", &format!("{path}/test"), Some(json!({}))).await?;
    assert_eq!(r.status, StatusCode::CONFLICT);
    let r =
        w.c.send("POST", &format!("{channels}/{ntfy}/test"), Some(json!({})))
            .await?;
    assert!(r.body["error"]["fields"]["to"].is_string(), "{}", r.body);

    // Deleted with a message under way: that one fails, for good.
    sqlx::query("UPDATE notifications SET due_at = now() WHERE state = 'queued'")
        .execute(w.db.store.pool())
        .await?;
    sqlx::query("DELETE FROM alert_channels WHERE id = $1")
        .bind(hook)
        .execute(w.db.store.pool())
        .await?;
    w.later(5).await?;
    let log = w.c.ok("GET", "/api/v2/delivery-log?state=failed", None).await?;
    assert_eq!(log["items"][0]["answer"], "The channel was deleted.", "{log}");
    Ok(w.db.drop_db().await?)
}

/// "Whoever is on call" is one person of the group while on-call is on, and
/// the whole group whenever that person cannot be reached.
#[tokio::test]
async fn whoever_is_on_call_is_told() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut w = World::new(db).await?;
    let (bo, cy) = (w.person("bo", None).await?, w.person("cy", None).await?);
    let team = id(&w
        .c
        .ok(
            "POST",
            "/api/v2/user-groups",
            Some(json!({"name": "Network", "members": [bo, cy]})),
        )
        .await?);
    let step = json!({"kind": "send", "to": [{"kind": "on_call", "id": team}], "repeat_minutes": 30});
    w.c.ok(
        "PUT",
        "/api/v2/alert-actions/1",
        Some(json!({"name": "Tell the team", "steps": [step]})),
    )
    .await?;
    let core = w.host("core-sw-01", 1).await?;
    w.result(core, HostState::Up).await?;
    w.later(5).await?;

    // Turns of a day; the first began an hour ago, it is bo's.
    let path = format!("/api/v2/on-call/{team}");
    let start = rfc3339(w.now - 60 * MIN);
    let turns = json!({"people": [bo, cy], "every_days": 1, "starts_on": start[..10], "handover": start[11..16],
                       "time_zone": "UTC"});
    let r = w.c.ok("PUT", &path, Some(turns.clone())).await?;
    assert_eq!(r["plan"][0]["name"], "bo", "{r}");
    assert_eq!(r["plan"][1]["name"], "cy", "{r}");
    assert_eq!(r["plan"][0]["starts_at"], format!("{}:00Z", &start[..16]));
    for (field, bad) in [
        ("people", json!([])),
        ("people", json!([1])),
        ("every_days", json!(0)),
        ("starts_on", json!("soon")),
        ("handover", json!("25:00")),
        ("time_zone", json!("Mars/Base")),
    ] {
        let mut t = turns.clone();
        t[field] = bad;
        let r = w.c.send("PUT", &path, Some(t)).await?;
        assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{field}: {}", r.body);
        assert!(r.body["error"]["fields"][field].is_string(), "{}", r.body);
    }

    // Off: everyone in the group.
    let both = ["bo@example.org", "cy@example.org"];
    let who = |got: Vec<String>| -> Vec<String> {
        got.iter()
            .filter_map(|m| m.split_once(':').map(|(to, _)| to.to_owned()))
            .collect()
    };
    w.result(core, HostState::Down).await?;
    assert_eq!(who(w.later(5).await?), both);

    // On: the one on duty.
    w.c.ok(
        "PUT",
        "/api/v2/settings",
        Some(json!({"changes": {"on_call.enabled": true}})),
    )
    .await?;
    assert_eq!(w.c.ok("GET", "/api/v2/on-call", None).await?["enabled"], true);
    assert_eq!(who(w.later(30 * MIN).await?), ["bo@example.org"]);

    // Someone takes over, but nobody else at the same time.
    let covers = format!("{path}/covers");
    let cover = json!({"user_id": cy, "starts_at": rfc3339(w.now), "ends_at": rfc3339(w.now + 3 * 86_400)});
    let c = w.c.ok("POST", &covers, Some(cover.clone())).await?;
    let r = w.c.send("POST", &covers, Some(cover)).await?;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.body);
    assert_eq!(who(w.later(30 * MIN).await?), ["cy@example.org"]);
    let c = format!("/api/v2/on-call/covers/{}", c["cover_id"]);
    w.c.ok("DELETE", &c, None).await?;
    assert_eq!(who(w.later(30 * MIN).await?), ["bo@example.org"]);

    // Nobody can reach bo: the whole group, those who can be reached.
    sqlx::query("UPDATE user_media SET enabled = false WHERE user_id = $1")
        .bind(bo)
        .execute(w.db.store.pool())
        .await?;
    assert_eq!(who(w.later(30 * MIN).await?), ["cy@example.org"]);
    sqlx::query("UPDATE user_media SET enabled = true")
        .execute(w.db.store.pool())
        .await?;
    // Bo left the group.
    let group = format!("/api/v2/user-groups/{team}");
    let r = w.c.send("DELETE", &group, None).await?;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.body);
    w.c.ok("PUT", &group, Some(json!({"name": "Network", "members": [cy]})))
        .await?;
    let r = w.c.ok("GET", "/api/v2/on-call", None).await?;
    assert_eq!(r["rotations"][0]["plan"][0]["absent"], true, "{r}");
    assert_eq!(who(w.later(30 * MIN).await?), ["cy@example.org"]);

    // The next day is cy's turn; without turns it is everyone's.
    w.c.ok(
        "PUT",
        &group,
        Some(json!({"name": "Network", "members": [bo, cy]})),
    )
    .await?;
    assert_eq!(who(w.later(86_400).await?), ["cy@example.org"]);
    w.c.ok("DELETE", &path, None).await?;
    assert_eq!(who(w.later(30 * MIN).await?), both);
    Ok(())
}

/// Turns change at the same local time through daylight saving time.
#[tokio::test]
async fn turns_keep_their_hour() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let turns: Vec<(i64, String, String)> = sqlx::query_as(
        "SELECT t.user_id, (t.starts_at AT TIME ZONE 'UTC')::TEXT, (t.ends_at AT TIME ZONE 'UTC')::TEXT
         FROM on_call_turns(ROW(1, ARRAY[4, 5, 6]::BIGINT[], 7, '2026-10-19', '08:00', 'America/Chicago',
                                now())::on_call_rotations,
                            '2026-10-27 00:00+00', '2026-11-10 00:00+00') t",
    )
    .fetch_all(db.store.pool())
    .await?;
    let want = [
        (5, "2026-10-26 13:00:00", "2026-11-02 14:00:00"),
        (6, "2026-11-02 14:00:00", "2026-11-09 14:00:00"),
        (4, "2026-11-09 14:00:00", "2026-11-16 14:00:00"),
    ]
    .map(|(u, a, b)| (u, a.to_owned(), b.to_owned()));
    assert_eq!(turns, want);
    Ok(())
}
