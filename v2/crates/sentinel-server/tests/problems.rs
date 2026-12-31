//! Working on problems (phase 2, B1 to B4): the timeline the database
//! writes, `/api/v2/problems` with its filters, what people do with
//! problems, and notes on hosts and services, against a test database (they
//! skip without one; see `scripts/test-db.sh`).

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
use sentinel_store::problems::{self, ProblemKey};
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

const T0: i64 = 1_797_000_000;

async fn open(db: &TestDb, host: i64, service: &str, trigger: &str, severity: &str) -> Result<i64> {
    let mut conn = db.store.pool().acquire().await?;
    let key = ProblemKey {
        host_id: host,
        service,
        trigger,
    };
    Ok(
        problems::open(&mut conn, &key, severity, "It broke", T0, true, false)
            .await?
            .0,
    )
}

async fn host(c: &mut Client, name: &str, folder: i64) -> Result<i64> {
    let h = c
        .ok(
            "POST",
            "/api/v2/hosts",
            Some(json!({"folder_id": folder, "name": name, "check_mode": "none"})),
        )
        .await?;
    Ok(h["id"].as_i64().unwrap_or_default())
}

/// The kinds in a problem's timeline.
async fn timeline(c: &mut Client, id: i64) -> Result<Vec<String>> {
    let e = c
        .ok("GET", &format!("/api/v2/problems/{id}/events"), None)
        .await?;
    Ok(e.as_array()
        .into_iter()
        .flatten()
        .filter_map(|x| x["kind"].as_str().map(str::to_owned))
        .collect())
}

async fn ids(c: &mut Client, query: &str) -> Result<Vec<i64>> {
    let p = c.ok("GET", &format!("/api/v2/problems?{query}"), None).await?;
    let ids: Vec<i64> = p["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|x| x["id"].as_i64())
        .collect();
    assert_eq!(p["total"], ids.len(), "{p}");
    Ok(ids)
}

async fn act(c: &mut Client, body: Value) -> Result<Value> {
    c.ok("POST", "/api/v2/problems/actions", Some(body)).await
}

#[tokio::test]
async fn people_work_on_problems() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let sw = host(&mut c, "core-sw-01", 1).await?;
    let nas = host(&mut c, "nas-01", 1).await?;
    let ping = open(&db, sw, "Ping", "", "high").await?;
    let disk = open(&db, nas, "", "Disk full", "warning").await?;

    // Worst first; each filter by itself.
    assert_eq!(ids(&mut c, "").await?, [ping, disk]);
    assert_eq!(ids(&mut c, "dir=desc").await?, [disk, ping]);
    assert_eq!(ids(&mut c, "severity=warning,average").await?, [disk]);
    assert_eq!(ids(&mut c, "q=NAS").await?, [disk]);
    assert_eq!(ids(&mut c, "q=disk").await?, [disk]);
    assert_eq!(ids(&mut c, &format!("host_id={sw}")).await?, [ping]);
    assert_eq!(ids(&mut c, "state=closed").await?, [0_i64; 0]);
    assert_eq!(ids(&mut c, "acked=true").await?, [0_i64; 0]);
    for wrong in ["severity=bad", "state=bad", "sort=bad", "limit=0", "tag=x"] {
        let r = c.send("GET", &format!("/api/v2/problems?{wrong}"), None).await?;
        assert_eq!(r.status, StatusCode::BAD_REQUEST, "{wrong}");
    }
    let page = c.ok("GET", "/api/v2/problems?severity=high", None).await?;
    assert_eq!(page["severities"], json!({"high": 1, "warning": 1}), "{page}");
    assert_eq!(page["items"][0]["fired_7d"], 1, "{page}");

    // Two at once, and one that is not there.
    let done = act(
        &mut c,
        json!({"ids": [ping, disk, 999_999], "action": "acknowledge", "note": "On it", "sticky": false}),
    )
    .await?;
    assert_eq!(done["changed"], json!([ping, disk]));
    assert_eq!(done["skipped"][0]["id"], 999_999);
    assert_eq!(ids(&mut c, "acked=false").await?, [0_i64; 0]);
    let p = c.ok("GET", &format!("/api/v2/problems/{ping}"), None).await?;
    assert_eq!(p["acknowledged"]["by"], "noc", "{p}");
    assert_eq!(p["acknowledged"]["sticky"], false, "{p}");

    // A new state ends that acknowledgement and a severity set by hand.
    act(
        &mut c,
        json!({"ids": [ping], "action": "severity", "severity": "average", "note": "Spare link is up"}),
    )
    .await?;
    let p = c.ok("GET", &format!("/api/v2/problems/{ping}"), None).await?;
    assert_eq!(
        (&p["severity"], &p["check_severity"]),
        (&json!("average"), &json!("high"))
    );
    let mut conn = db.store.pool().acquire().await?;
    let key = ProblemKey {
        host_id: sw,
        service: "Ping",
        trigger: "",
    };
    problems::update(&mut conn, &key, "disaster", "Worse", T0 + 60, true, false).await?;
    problems::state_changed(&mut conn, &key).await?;
    let p = c.ok("GET", &format!("/api/v2/problems/{ping}"), None).await?;
    assert_eq!(p["severity"], "disaster", "{p}");
    assert_eq!(p["acknowledged"], Value::Null, "{p}");
    // The other one's acknowledgement is not touched.
    assert_eq!(ids(&mut c, "acked=true").await?, [disk]);

    // Suppressed until a time; a ticket.
    let until = json!({"ids": [disk], "action": "suppress", "until": "2020-01-01T00:00:00Z"});
    let r = c.send("POST", "/api/v2/problems/actions", Some(until)).await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.body);
    let soon = sentinel_server::ingest::rfc3339(
        i64::try_from(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_secs(),
        )? + 3600,
    );
    act(
        &mut c,
        json!({"ids": [disk], "action": "suppress", "until": soon}),
    )
    .await?;
    assert_eq!(ids(&mut c, "suppressed=true").await?, [disk]);
    act(&mut c, json!({"ids": [disk], "action": "unsuppress"})).await?;
    assert_eq!(ids(&mut c, "suppressed=true").await?, [0_i64; 0]);
    act(
        &mut c,
        json!({"ids": [disk], "action": "ticket", "ticket": "#42", "url": "https://desk.example.org/42"}),
    )
    .await?;
    assert_eq!(ids(&mut c, "q=%2342").await?, [disk]);

    // A check's problem closes by itself, never by hand.
    let done = act(&mut c, json!({"ids": [ping], "action": "close"})).await?;
    assert_eq!(done["changed"], json!([]));
    problems::close(&mut conn, &key, T0 + 600, "OK again").await?;
    assert_eq!(ids(&mut c, "state=closed").await?, [ping]);
    assert_eq!(ids(&mut c, "state=all").await?, [disk, ping]);
    let done = act(&mut c, json!({"ids": [ping], "action": "acknowledge"})).await?;
    assert_eq!(done["skipped"][0]["reason"], "It is already closed.");
    act(
        &mut c,
        json!({"ids": [ping], "action": "comment", "note": "Bad cable"}),
    )
    .await?;
    assert_eq!(
        timeline(&mut c, ping).await?,
        [
            "opened",
            "severity",
            "closed",
            "acknowledged",
            "severity",
            "unacknowledged",
            "comment"
        ]
    );
    let audited: i64 = sqlx::query_scalar("SELECT count(*) FROM audit_log WHERE action LIKE 'problem.%'")
        .fetch_one(db.store.pool())
        .await?;
    assert_eq!(audited, 6);
    let r = c.send("GET", "/api/v2/problems.csv?state=all", None).await?;
    assert_eq!(r.status, StatusCode::OK);

    // A viewer sees them and cannot touch them; someone limited to another
    // folder does not even see them.
    sqlx::query("UPDATE user_roles SET role_id = (SELECT id FROM roles WHERE name = 'Viewer')")
        .execute(db.store.pool())
        .await?;
    assert_eq!(ids(&mut c, "").await?, [disk]);
    let ack = json!({"ids": [disk], "action": "unacknowledge"});
    let r = c.send("POST", "/api/v2/problems/actions", Some(ack)).await?;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    sqlx::query("INSERT INTO folders (parent_id, name) VALUES (1, 'Annex')")
        .execute(db.store.pool())
        .await?;
    sqlx::query(
        "INSERT INTO user_scopes (user_id, folder_id)
         SELECT u.id, f.id FROM users u, folders f WHERE f.name = 'Annex'",
    )
    .execute(db.store.pool())
    .await?;
    assert_eq!(ids(&mut c, "state=all").await?, [0_i64; 0]);
    for path in [
        format!("/api/v2/problems/{disk}"),
        format!("/api/v2/problems/{disk}/events"),
    ] {
        assert_eq!(c.send("GET", &path, None).await?.status, StatusCode::NOT_FOUND);
    }
    drop(conn);
    Ok(db.drop_db().await?)
}

#[tokio::test]
async fn closing_by_hand_waits_for_the_trigger_to_be_false_once() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let h = host(&mut c, "nas-01", 1).await?;
    let trigger = |manual: bool| json!({"name": "Disk full", "expression": "last(disk_pct) > 90", "manual_close": manual});
    let t = c
        .ok(
            "POST",
            &format!("/api/v2/hosts/{h}/triggers"),
            Some(trigger(false)),
        )
        .await?;
    let series: i64 = sqlx::query_scalar(
        "INSERT INTO series (host_id, service, metric, kind) VALUES ($1, 'Disk', 'disk_pct', 'gauge') RETURNING id",
    )
    .bind(h)
    .fetch_one(db.store.pool())
    .await?;
    let run = async |at: i64, value: f64| -> Result<i64> {
        sqlx::query("INSERT INTO metrics (series_id, at, value) VALUES ($1, to_timestamp($2::bigint), $3)")
            .bind(series)
            .bind(at)
            .bind(value)
            .execute(db.store.pool())
            .await?;
        sentinel_server::triggers::evaluate_all(&db.store, at).await?;
        Ok(
            sqlx::query_scalar("SELECT count(*) FROM problems WHERE closed_at IS NULL")
                .fetch_one(db.store.pool())
                .await?,
        )
    };
    assert_eq!(run(T0, 95.0).await?, 1);
    let id = ids(&mut c, "").await?[0];
    let close = json!({"ids": [id], "action": "close", "note": "Known"});
    assert_eq!(act(&mut c, close.clone()).await?["changed"], json!([]));
    c.ok(
        "PUT",
        &format!("/api/v2/triggers/{}", t["id"]),
        Some(trigger(true)),
    )
    .await?;
    assert_eq!(act(&mut c, close).await?["changed"], json!([id]));
    let p = c.ok("GET", &format!("/api/v2/problems/{id}"), None).await?;
    assert_eq!(
        (&p["closed_by"], &p["close_note"]),
        (&json!("noc"), &json!("Known"))
    );
    // Still true: quiet. False once, then true: a new problem.
    assert_eq!(run(T0 + 60, 96.0).await?, 0);
    assert_eq!(run(T0 + 120, 50.0).await?, 0);
    assert_eq!(run(T0 + 180, 95.0).await?, 1);
    Ok(db.drop_db().await?)
}

#[tokio::test]
async fn notes_on_hosts_and_services() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let h = host(&mut c, "core-sw-01", 1).await?;
    let path = format!("/api/v2/hosts/{h}/comments");
    let n = c
        .ok(
            "POST",
            &path,
            Some(json!({"text": " Rack key is at the front desk "})),
        )
        .await?;
    assert_eq!(
        (&n["text"], &n["mine"]),
        (&json!("Rack key is at the front desk"), &json!(true))
    );
    let r = c.send("POST", &path, Some(json!({"text": " "}))).await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    let r = c
        .send("POST", &path, Some(json!({"text": "x", "service_id": 99})))
        .await?;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    assert_eq!(c.ok("GET", &path, None).await?.as_array().map(Vec::len), Some(1));
    c.ok("DELETE", &format!("/api/v2/comments/{}", n["id"]), None)
        .await?;
    assert_eq!(c.ok("GET", &path, None).await?, json!([]));
    Ok(db.drop_db().await?)
}

/// Problems from before the timeline get what is known of theirs.
#[tokio::test]
async fn old_problems_get_a_timeline() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let h = host(&mut c, "core-sw-01", 1).await?;
    let id = open(&db, h, "", "", "high").await?;
    let mut conn = db.store.pool().acquire().await?;
    problems::close_host(&mut conn, h, "Paused").await?;
    let before = timeline(&mut c, id).await?;
    sqlx::query("DELETE FROM problem_events")
        .execute(&mut *conn)
        .await?;
    let all = include_str!("../../../migrations/0031_problem_timeline.sql");
    let part = all
        .split_once("-- Problems from before.")
        .and_then(|(_, rest)| rest.split_once("CREATE FUNCTION"))
        .map(|(part, _)| part.to_owned())
        .unwrap_or_default();
    sqlx::raw_sql(sqlx::AssertSqlSafe(part))
        .execute(&mut *conn)
        .await?;
    assert_eq!(timeline(&mut c, id).await?, before);
    assert_eq!(before, ["opened", "closed"]);
    drop(conn);
    Ok(db.drop_db().await?)
}

#[tokio::test]
async fn the_overview_counts_what_the_caller_sees() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let pool = db.store.pool().clone();
    sqlx::query("INSERT INTO folders (parent_id, name, is_site) VALUES (1, 'Annex', true)")
        .execute(&pool)
        .await?;
    let annex: i64 = sqlx::query_scalar("SELECT id FROM folders WHERE name = 'Annex'")
        .fetch_one(&pool)
        .await?;
    let sw = host(&mut c, "annex-dist-01", annex).await?;
    let nas = host(&mut c, "nas-01", 1).await?;
    host(&mut c, "new-01", 1).await?;
    // Both are checked and were added long ago; the switch was down for 6 of
    // the last 24 hours, and for 6 more a week ago.
    sqlx::query("UPDATE hosts SET check_mode = 'icmp', address = '10.20.0.2', created_at = now() - INTERVAL '90 days' WHERE id = ANY($1)")
        .bind([sw, nas])
        .execute(&pool)
        .await?;
    sqlx::query(
        "INSERT INTO problems (host_id, service, trigger, severity, output, opened_at, last_change_at, closed_at, times_fired)
         SELECT $1, s, '', sev, '', now() - o, now() - o, now() - c, n FROM (VALUES
            ('', 'disaster', INTERVAL '8 hours', INTERVAL '2 hours', 1),
            ('', 'disaster', INTERVAL '10 days', INTERVAL '9 days 18 hours', 1),
            ('Ping', 'warning', INTERVAL '3 days', NULL, 4)) AS v(s, sev, o, c, n)",
    )
    .bind(sw)
    .execute(&pool)
    .await?;
    // Two of these went out as one message.
    sqlx::query(
        "INSERT INTO notifications (created_at, finished_at, state, kind, batch_id, folder_id, recipient, channel_kind, channel, address, subject, body)
         SELECT now() - a, now() - a, st, k, b, $1, 'Alex', 'email', 'Email', 'alex@example.org', 'S', 'B' FROM (VALUES
            (INTERVAL '10 minutes', 'sent', 'problem', 900), (INTERVAL '10 minutes', 'sent', 'problem', 900),
            (INTERVAL '9 minutes', 'sent', 'repeat', NULL), (INTERVAL '9 minutes', 'sent', 'test', NULL),
            (INTERVAL '9 minutes', 'failed', 'problem', NULL), (INTERVAL '330 minutes', 'sent', 'problem', NULL)) AS v(a, st, k, b)",
    )
    .bind(annex)
    .execute(&pool)
    .await?;
    let o = c.ok("GET", "/api/v2/overview", None).await?;
    assert_eq!(o["hosts"], json!({"none": 1, "pending": 2}), "{o}");
    assert_eq!(
        (
            &o["trend"][23]["alerts"],
            &o["trend"][18]["alerts"],
            &o["trend"][10]["alerts"]
        ),
        (&json!(2), &json!(1), &json!(0)),
        "{o}"
    );
    let trend = o["trend"].as_array().cloned().unwrap_or_default();
    assert_eq!(trend.len(), 24);
    assert_eq!(trend[23]["problems"], json!({"warning": 1}), "{o}");
    assert_eq!(trend[18]["problems"], json!({"disaster": 1, "warning": 1}), "{o}");
    assert_eq!(o["noisiest"][0]["service"], "Ping", "{o}");
    assert_eq!(o["noisiest"][0]["times"], 4, "{o}");
    let sites = &o["availability"]["sites"];
    assert_eq!(
        (&sites[0]["name"], &sites[1]["name"]),
        (&json!("Annex"), &Value::Null)
    );
    let pct = |v: &Value| v.as_f64().unwrap_or_default();
    assert!((pct(&sites[0]["day_pct"]) - 75.0).abs() < 0.1, "{o}");
    assert!((pct(&sites[0]["month_pct"]) - 98.33).abs() < 0.1, "{o}");
    assert!((pct(&sites[1]["month_pct"]) - 100.0).abs() < 0.01, "{o}");

    // Two of those hours were planned: they count neither way (4 of 22).
    sqlx::query(
        "WITH d AS (INSERT INTO downtimes (reason, starts_at, ends_at, author)
                    VALUES ('Patching', now() - INTERVAL '4 hours', now() - INTERVAL '2 hours', 'noc') RETURNING id)
         INSERT INTO downtime_hosts (downtime_id, host_id, starts_at, ends_at)
         SELECT id, $1, now() - INTERVAL '4 hours', now() - INTERVAL '2 hours' FROM d",
    )
    .bind(sw)
    .execute(&pool)
    .await?;
    let o = c.ok("GET", "/api/v2/overview", None).await?;
    let day = pct(&o["availability"]["sites"][0]["day_pct"]);
    assert!((day - 81.82).abs() < 0.1, "{o}");
    // Nor are the problems in them on the chart; before and after they are.
    assert_eq!(o["trend"][20]["problems"], json!({}), "{o}");
    assert_eq!(
        o["trend"][18]["problems"],
        json!({"disaster": 1, "warning": 1}),
        "{o}"
    );
    assert_eq!(o["trend"][22]["problems"], json!({"warning": 1}), "{o}");

    let one = c
        .ok(
            "GET",
            &format!("/api/v2/overview?folder_id={annex}&hours=720"),
            None,
        )
        .await?;
    assert_eq!(one["hosts"], json!({"pending": 1}), "{one}");
    assert_eq!(one["trend"].as_array().map(Vec::len), Some(30));
    let r = c.send("GET", "/api/v2/overview?hours=5", None).await?;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);

    // Someone limited to a folder gets only its figures.
    sqlx::query("UPDATE user_roles SET role_id = (SELECT id FROM roles WHERE name = 'Viewer')")
        .execute(&pool)
        .await?;
    sqlx::query("INSERT INTO folders (parent_id, name) VALUES (1, 'Lab')")
        .execute(&pool)
        .await?;
    sqlx::query(
        "INSERT INTO user_scopes (user_id, folder_id)
         SELECT u.id, f.id FROM users u, folders f WHERE f.name = 'Lab'",
    )
    .execute(&pool)
    .await?;
    let none = c.ok("GET", "/api/v2/overview", None).await?;
    assert_eq!(
        (&none["hosts"], &none["noisiest"]),
        (&json!({}), &json!([])),
        "{none}"
    );
    assert_eq!(none["trend"][23]["alerts"], 0, "{none}");
    Ok(db.drop_db().await?)
}

#[tokio::test]
async fn surveillance_sums_up_every_site() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let pool = db.store.pool().clone();
    sqlx::query("INSERT INTO folders (parent_id, name, is_site) VALUES (1, 'Annex', true), (1, 'HQ', true)")
        .execute(&pool)
        .await?;
    let mut site = Vec::new();
    for name in ["Annex", "HQ"] {
        site.push(
            sqlx::query_scalar::<_, i64>("SELECT id FROM folders WHERE name = $1")
                .bind(name)
                .fetch_one(&pool)
                .await?,
        );
    }
    let sw = host(&mut c, "annex-sw-01", site[0]).await?;
    let ap = host(&mut c, "annex-ap-01", site[0]).await?;
    let db_1 = host(&mut c, "sql-01", site[1]).await?;
    let db_2 = host(&mut c, "sql-02", site[1]).await?;
    let lone = host(&mut c, "lone-01", 1).await?;
    sqlx::query("UPDATE hosts SET check_mode = 'icmp', address = '10.20.0.2'")
        .execute(&pool)
        .await?;
    sqlx::query(
        "INSERT INTO host_tags (host_id, group_id, choice_id, source)
         SELECT v.h, g.id, c.id, 'manual' FROM (VALUES
            ($1, 'category', 'network'), ($2, 'category', 'network'),
            ($3, 'category', 'servers'), ($4, 'category', 'hypervisors'),
            ($3, 'role', 'server'), ($4, 'role', 'hypervisor')) AS v(h, g, c)
         JOIN tag_groups g ON g.built_in = v.g
         JOIN tag_choices c ON c.group_id = g.id AND c.built_in = v.c
         ON CONFLICT (host_id, group_id) DO UPDATE SET choice_id = excluded.choice_id",
    )
    .bind(sw)
    .bind(ap)
    .bind(db_1)
    .bind(db_2)
    .execute(&pool)
    .await?;
    for (id, state) in [
        (sw, "DOWN"),
        (ap, "UP"),
        (db_1, "UP"),
        (db_2, "UP"),
        (lone, "UNREACHABLE"),
    ] {
        sqlx::query(
            "INSERT INTO check_status (host_id, service, state, state_type, output, status)
             VALUES ($1, '', $2, 'hard', '', '{}') ON CONFLICT (host_id, service) DO UPDATE SET state = $2",
        )
        .bind(id)
        .bind(state)
        .execute(&pool)
        .await?;
    }
    let s = c.ok("GET", "/api/v2/surveillance", None).await?;
    let cell = |v: &Value| {
        (
            v["name"].clone(),
            v["hosts"].clone(),
            v["bad"].clone(),
            v["state"].clone(),
        )
    };
    let expect = |n: Value, hosts: i64, bad: i64, state: &str| (n, json!(hosts), json!(bad), json!(state));
    assert_eq!(s["sites"].as_array().map(Vec::len), Some(3), "{s}");
    assert_eq!(s["sites"][0]["name"], "Annex", "{s}");
    assert_eq!(
        cell(&s["sites"][0]["cells"][0]),
        expect(json!("Network"), 2, 1, "critical"),
        "{s}"
    );
    assert_eq!(
        cell(&s["sites"][1]["cells"][0]),
        expect(json!("Servers"), 1, 0, "ok"),
        "{s}"
    );
    assert_eq!(
        cell(&s["sites"][1]["cells"][1]),
        expect(json!("Hypervisors"), 1, 0, "ok"),
        "{s}"
    );
    assert_eq!(s["sites"][2]["name"], Value::Null, "{s}");
    assert_eq!(
        cell(&s["sites"][2]["cells"][0]),
        expect(Value::Null, 1, 1, "unknown"),
        "{s}"
    );
    assert_eq!(cell(&s["servers"][0]), expect(json!("server"), 1, 0, "ok"), "{s}");
    assert_eq!(
        cell(&s["servers"][1]),
        expect(json!("hypervisor"), 1, 0, "ok"),
        "{s}"
    );

    // One host in downtime no longer counts; with the whole site in it, the
    // site says until when.
    for (id, hours, downtime) in [(sw, 2, false), (ap, 1, true)] {
        let ends = time_in(&pool, hours).await?;
        c.ok(
            "POST",
            "/api/v2/downtimes",
            Some(
                json!({"ends_at": ends, "reason": "Patching", "targets": [{"kind": "host", "host_id": id}]}),
            ),
        )
        .await?;
        let s = c.ok("GET", "/api/v2/surveillance", None).await?;
        let annex = &s["sites"][0];
        let state = if downtime { "downtime" } else { "ok" };
        assert_eq!(
            cell(&annex["cells"][0]),
            expect(json!("Network"), 2, 0, state),
            "{s}"
        );
        let until = if downtime { json!(ends) } else { Value::Null };
        assert_eq!(annex["downtime_until"], until, "{s}");
    }
    Ok(db.drop_db().await?)
}

/// The time in some hours, as the API writes it.
async fn time_in(pool: &sqlx::PgPool, hours: i32) -> Result<String> {
    Ok(sqlx::query_scalar(
        r#"SELECT to_char((now() + make_interval(hours => $1)) AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"')"#,
    )
    .bind(hours)
    .fetch_one(pool)
    .await?)
}

#[tokio::test]
async fn a_deleted_hosts_problems_stay() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let pool = db.store.pool().clone();
    let site: i64 = sqlx::query_scalar(
        "INSERT INTO folders (parent_id, name, is_site) VALUES (1, 'Annex', true) RETURNING id",
    )
    .fetch_one(&pool)
    .await?;
    let closet: i64 =
        sqlx::query_scalar("INSERT INTO folders (parent_id, name) VALUES ($1, 'Closet') RETURNING id")
            .bind(site)
            .fetch_one(&pool)
            .await?;
    let sw = host(&mut c, "annex-dist-01", closet).await?;
    let quiet = host(&mut c, "quiet-01", closet).await?;
    let down = open(&db, sw, "", "", "high").await?;
    let ping = open(&db, sw, "Ping", "", "warning").await?;
    act(
        &mut c,
        json!({"ids": [ping], "action": "comment", "note": "Bad patch cable"}),
    )
    .await?;

    for id in [sw, quiet] {
        c.ok("DELETE", &format!("/api/v2/hosts/{id}"), None).await?;
    }
    // Nothing is open; the history has the old names, the place and what
    // people wrote.
    assert_eq!(ids(&mut c, "state=open").await?, [0_i64; 0]);
    let mut closed = ids(&mut c, "state=closed&q=annex-dist").await?;
    closed.sort_unstable();
    assert_eq!(closed, [down, ping]);
    let p = c.ok("GET", &format!("/api/v2/problems/{ping}"), None).await?;
    assert_eq!(
        (
            &p["host"]["name"],
            &p["host_deleted"],
            &p["service"],
            &p["site"]["name"],
            &p["close_note"]
        ),
        (
            &json!("annex-dist-01"),
            &json!(true),
            &json!("Ping"),
            &json!("Annex"),
            &json!("Host deleted")
        ),
        "{p}"
    );
    assert_eq!(timeline(&mut c, ping).await?, ["opened", "comment", "closed"]);
    // Written down later: the newest that says so counts.
    for (note, fixed) in [("New cable", true), ("Replaced it", true), ("Thanks", false)] {
        let comment = json!({"ids": [ping], "action": "comment", "note": note, "fixed": fixed});
        act(&mut c, comment).await?;
    }
    let p = c.ok("GET", &format!("/api/v2/problems/{ping}"), None).await?;
    assert_eq!(p["fix"], "Replaced it", "{p}");
    sqlx::query("UPDATE problems SET closed_at = closed_at - INTERVAL '1 minute' WHERE id = $1")
        .bind(ping)
        .execute(&pool)
        .await?;
    assert_eq!(
        ids(&mut c, "state=closed&sort=closed&dir=desc").await?,
        [down, ping]
    );
    assert_eq!(ids(&mut c, "state=closed&sort=closed").await?, [ping, down]);

    // Live figures do not know it; only the past 24 hours do.
    let o = c.ok("GET", "/api/v2/overview", None).await?;
    assert_eq!((&o["hosts"], &o["noisiest"]), (&json!({}), &json!([])), "{o}");
    assert_eq!(
        o["trend"][23]["problems"],
        json!({"high": 1, "warning": 1}),
        "{o}"
    );

    // A host without problems leaves nothing. A new one of the same name
    // starts fresh, and nothing new opens for one that is gone.
    let kept: Vec<i64> = sqlx::query_scalar("SELECT id FROM deleted_hosts")
        .fetch_all(&pool)
        .await?;
    assert_eq!(kept, [sw]);
    let new = host(&mut c, "annex-dist-01", closet).await?;
    assert_eq!(
        ids(&mut c, &format!("state=all&host_id={new}")).await?,
        [0_i64; 0]
    );
    let late = open(&db, sw, "", "", "high").await;
    assert!(late.is_err_and(|e| {
        e.downcast_ref::<sentinel_store::StoreError>()
            .is_some_and(sentinel_store::StoreError::foreign_key_violation)
    }));

    // Its folder goes too: the people of the folder above still see it, and
    // others never do.
    c.ok("DELETE", &format!("/api/v2/hosts/{new}"), None).await?;
    c.ok("DELETE", &format!("/api/v2/folders/{closet}"), None).await?;
    sqlx::query("UPDATE user_roles SET role_id = (SELECT id FROM roles WHERE name = 'Viewer')")
        .execute(&pool)
        .await?;
    sqlx::query("INSERT INTO user_scopes (user_id, folder_id) SELECT id, $1 FROM users")
        .bind(site)
        .execute(&pool)
        .await?;
    assert_eq!(ids(&mut c, "state=closed").await?.len(), 2);
    let lab: i64 = sqlx::query_scalar("INSERT INTO folders (parent_id, name) VALUES (1, 'Lab') RETURNING id")
        .fetch_one(&pool)
        .await?;
    sqlx::query("UPDATE user_scopes SET folder_id = $1")
        .bind(lab)
        .execute(&pool)
        .await?;
    assert_eq!(ids(&mut c, "state=closed").await?, [0_i64; 0]);
    let r = c.send("GET", &format!("/api/v2/problems/{ping}"), None).await?;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    Ok(db.drop_db().await?)
}

/// A website has no check of its own: its web page tells whether it was up.
#[tokio::test]
async fn availability_counts_websites() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let pool = db.store.pool().clone();
    let site = host(&mut c, "www.example.org", 1).await?;
    // Nothing on this one is checked.
    host(&mut c, "new-01", 1).await?;
    for (name, kind) in [("Web page", "http"), ("Certificate", "tls")] {
        sqlx::query("INSERT INTO services (host_id, name, kind) VALUES ($1, $2, $3)")
            .bind(site)
            .bind(name)
            .bind(kind)
            .execute(&pool)
            .await?;
    }
    sqlx::query("UPDATE hosts SET created_at = now() - INTERVAL '90 days'")
        .execute(&pool)
        .await?;
    // The page was slow for 6 hours, then gone for 6; its certificate runs
    // out soon, all day.
    sqlx::query(
        "INSERT INTO problems (host_id, service, severity, output, opened_at, last_change_at, closed_at)
         VALUES ($1, 'Web page', 'high', '', now() - INTERVAL '14 hours', now(), now() - INTERVAL '2 hours'),
                ($1, 'Certificate', 'high', '', now() - INTERVAL '2 days', now(), NULL)",
    )
    .bind(site)
    .execute(&pool)
    .await?;
    sqlx::query(
        "INSERT INTO state_changes (host_id, service, at, state, state_type, output)
         SELECT $1, 'Web page', now() - a, s, t, '' FROM (VALUES
            (INTERVAL '14 hours', 'WARNING', 'hard'), (INTERVAL '9 hours', 'CRITICAL', 'soft'),
            (INTERVAL '8 hours', 'CRITICAL', 'hard'), (INTERVAL '2 hours', 'OK', 'hard')) AS v(a, s, t)",
    )
    .bind(site)
    .execute(&pool)
    .await?;
    let group = |o: &Value| o["availability"]["sites"][0].clone();
    let day = |o: &Value| group(o)["day_pct"].as_f64().unwrap_or_default();
    let o = c.ok("GET", "/api/v2/overview", None).await?;
    assert_eq!(group(&o)["hosts"], 1, "{o}");
    assert!((day(&o) - 75.0).abs() < 0.1, "{o}");

    // Three of those hours were planned, for the page only (3 of 21).
    sqlx::query(
        "WITH d AS (INSERT INTO downtimes (reason, starts_at, ends_at, author)
                    VALUES ('Move', now() - INTERVAL '5 hours', now() - INTERVAL '2 hours', 'noc') RETURNING id)
         INSERT INTO downtime_hosts (downtime_id, host_id, service, starts_at, ends_at)
         SELECT id, $1, 'Web page', now() - INTERVAL '5 hours', now() - INTERVAL '2 hours' FROM d",
    )
    .bind(site)
    .execute(&pool)
    .await?;
    let o = c.ok("GET", "/api/v2/overview", None).await?;
    assert!((day(&o) - 85.71).abs() < 0.1, "{o}");

    // Something else was the cause: the website itself was not down.
    let other = open(&db, site, "Certificate", "x", "high").await?;
    sqlx::query("UPDATE problems SET root_id = $1 WHERE service = 'Web page'")
        .bind(other)
        .execute(&pool)
        .await?;
    let o = c.ok("GET", "/api/v2/overview", None).await?;
    assert!((day(&o) - 100.0).abs() < 0.01, "{o}");
    Ok(db.drop_db().await?)
}

/// (state, hours ago it began, hours ago it ended).
type Hours = (String, i64, i64);

/// The last day in the Hosts list, and that it agrees with the Overview.
#[tokio::test]
async fn hosts_say_when_they_were_up() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let pool = db.store.pool().clone();
    let nas = host(&mut c, "nas-01", 1).await?;
    let behind = host(&mut c, "annex-fs-01", 1).await?;
    let fresh = host(&mut c, "new-01", 1).await?;
    let site = host(&mut c, "www.example.org", 1).await?;
    let cert = host(&mut c, "cert.example.org", 1).await?;
    let off = host(&mut c, "old-01", 1).await?;
    for (h, name, kind) in [(site, "Web page", "http"), (cert, "Certificate", "tls")] {
        sqlx::query("INSERT INTO services (host_id, name, kind) VALUES ($1, $2, $3)")
            .bind(h)
            .bind(name)
            .bind(kind)
            .execute(&pool)
            .await?;
    }
    sqlx::query("UPDATE hosts SET check_mode = 'icmp', address = '10.20.0.2' WHERE id = ANY($1)")
        .bind([nas, behind, fresh, off])
        .execute(&pool)
        .await?;
    sqlx::query("UPDATE hosts SET created_at = now() - CASE id WHEN $1 THEN INTERVAL '6 hours' ELSE INTERVAL '90 days' END")
        .bind(fresh)
        .execute(&pool)
        .await?;
    sqlx::query("UPDATE hosts SET state = 'disabled' WHERE id = $1")
        .bind(off)
        .execute(&pool)
        .await?;
    // The NAS: down before the day began until 23 hours ago, down for 2 hours
    // of which the last was planned, and paused for the 2 hours after that.
    // The website is down now.
    sqlx::query(
        "INSERT INTO problems (host_id, service, severity, output, opened_at, last_change_at, closed_at)
         VALUES ($1, '', 'high', '', now() - INTERVAL '30 hours', now(), now() - INTERVAL '23 hours'),
                ($1, '', 'high', '', now() - INTERVAL '10 hours', now(), now() - INTERVAL '8 hours'),
                ($2, 'Web page', 'high', '', now() - INTERVAL '6 hours', now(), NULL),
                ($3, 'Certificate', 'high', '', now() - INTERVAL '6 hours', now(), NULL)",
    )
    .bind(nas)
    .bind(site)
    .bind(cert)
    .execute(&pool)
    .await?;
    sqlx::query(
        "WITH d AS (INSERT INTO downtimes (reason, starts_at, ends_at, author)
                    VALUES ('Disks', now() - INTERVAL '9 hours', now() - INTERVAL '8 hours', 'noc') RETURNING id)
         INSERT INTO downtime_hosts (downtime_id, host_id, starts_at, ends_at)
         SELECT id, $1, now() - INTERVAL '9 hours', now() - INTERVAL '8 hours' FROM d",
    )
    .bind(nas)
    .execute(&pool)
    .await?;
    sqlx::query(
        "INSERT INTO host_pauses (host_id, started_at, ended_at) VALUES
            ($1, now() - INTERVAL '8 hours', now() - INTERVAL '6 hours'), ($2, now() - INTERVAL '1 hour', NULL)",
    )
    .bind(nas)
    .bind(fresh)
    .execute(&pool)
    .await?;
    sqlx::query(
        "INSERT INTO state_changes (host_id, service, at, state, state_type, output) VALUES
            ($1, '', now() - INTERVAL '50 hours', 'UP', 'hard', ''), ($1, '', now() - INTERVAL '4 hours', 'UNREACHABLE', 'hard', ''),
            ($1, '', now() - INTERVAL '3 hours', 'UP', 'hard', '')",
    )
    .bind(behind)
    .execute(&pool)
    .await?;

    let list = c.ok("GET", "/api/v2/status/hosts?day=true", None).await?;
    // Its stretches and the percentage.
    let day = |id: i64| -> Option<(Vec<Hours>, f64)> {
        let row = list["items"].as_array()?.iter().find(|h| h["id"] == id)?;
        let to = row["day"]["to"].as_i64()?;
        let ago = |v: &Value| v.as_i64().map(|at| (to - at + 1_800).div_euclid(3_600));
        let stretches = row["day"]["stretches"]
            .as_array()?
            .iter()
            .map(|s| Some((s["state"].as_str()?.to_owned(), ago(&s["from"])?, ago(&s["to"])?)))
            .collect::<Option<_>>()?;
        Some((
            stretches,
            (row["day"]["up_pct"].as_f64()? * 100.0).round() / 100.0,
        ))
    };
    let s = |state: &str, from: i64, to: i64| (state.to_owned(), from, to);
    // Watched for 21 hours, down for 2 of them.
    assert_eq!(
        day(nas),
        Some((
            vec![
                s("down", 24, 23),
                s("down", 10, 9),
                s("planned", 9, 8),
                s("paused", 8, 6)
            ],
            90.48
        ))
    );
    assert_eq!(day(behind), Some((vec![s("unreachable", 4, 3)], 100.0)));
    assert_eq!(
        day(fresh),
        Some((vec![s("unwatched", 24, 6), s("paused", 1, 0)], 100.0))
    );
    assert_eq!(day(site), Some((vec![s("down", 6, 0)], 75.0)));
    // A certificate that runs out does not tell whether anything is up.
    assert_eq!(day(cert), None);
    assert_eq!(day(off), None);

    // The page is slow since 3 hours ago: that is not down.
    sqlx::query(
        "INSERT INTO state_changes (host_id, service, at, state, state_type, output) VALUES
            ($1, 'Web page', now() - INTERVAL '6 hours', 'CRITICAL', 'hard', ''), ($1, 'Web page', now() - INTERVAL '3 hours', 'WARNING', 'hard', '')",
    )
    .bind(site)
    .execute(&pool)
    .await?;
    let list = c
        .ok(
            "GET",
            &format!("/api/v2/status/hosts?day=true&host_id={site}"),
            None,
        )
        .await?;
    let pct = list["items"][0]["day"]["up_pct"].as_f64().unwrap_or_default();
    assert!((pct - 87.5).abs() < 0.1, "{list}");

    // The Overview says the same of all of them together: 21 + 24 + 5 + 24
    // + 24 hours watched, 2 + 3 down.
    let o = c.ok("GET", "/api/v2/overview", None).await?;
    let pct = o["availability"]["sites"][0]["day_pct"]
        .as_f64()
        .unwrap_or_default();
    assert!((pct - 100.0 * (1.0 - 5.0 / 98.0)).abs() < 0.1, "{o}");

    // Nobody asked: no answer.
    let list = c.ok("GET", "/api/v2/status/hosts", None).await?;
    assert_eq!(list["items"][0]["day"], Value::Null);
    Ok(db.drop_db().await?)
}

#[tokio::test]
async fn the_overview_counts_planned_work_apart() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let pool = db.store.pool().clone();
    let sw = host(&mut c, "annex-dist-01", 1).await?;
    let behind = host(&mut c, "annex-fs-01", 1).await?;
    let nas = host(&mut c, "nas-01", 1).await?;
    sqlx::query("UPDATE hosts SET check_mode = 'icmp', address = '10.20.0.2' WHERE id = ANY($1)")
        .bind([sw, behind, nas])
        .execute(&pool)
        .await?;
    sqlx::query("INSERT INTO host_parents (host_id, parent_id) VALUES ($1, $2)")
        .bind(behind)
        .bind(sw)
        .execute(&pool)
        .await?;
    // Two websites without a host check: one well, one not.
    let good = host(&mut c, "www.example.org", 1).await?;
    let bad = host(&mut c, "shop.example.org", 1).await?;
    for h in [sw, behind, good, bad] {
        c.ok(
            "POST",
            &format!("/api/v2/hosts/{h}/services"),
            Some(json!({"name": "Web", "kind": "tcp", "params": {"port": 443}})),
        )
        .await?;
    }
    sqlx::query(
        "INSERT INTO check_status (host_id, service, state, state_type, output, last_check, status)
         SELECT h, s, st, 'hard', '', now(), '{}' FROM unnest($1::bigint[], $2::text[], $3::text[]) AS v(h, s, st)
         ON CONFLICT (host_id, service) DO UPDATE SET state = excluded.state",
    )
    .bind([sw, sw, behind, behind, nas, good, bad])
    .bind(["", "Web", "", "Web", "", "Web", "Web"])
    .bind(["DOWN", "CRITICAL", "UNREACHABLE", "UNKNOWN", "UP", "OK", "CRITICAL"])
    .execute(&pool)
    .await?;
    let cause = open(&db, sw, "", "", "high").await?;
    // Another host's problem that the switch causes.
    let symptom = open(&db, nas, "Backup", "", "warning").await?;
    sqlx::query("UPDATE problems SET root_id = nullif($1, id), opened_at = now() WHERE id IN ($1, $2)")
        .bind(cause)
        .bind(symptom)
        .execute(&pool)
        .await?;

    // An outage nobody planned.
    let o = c.ok("GET", "/api/v2/overview", None).await?;
    assert_eq!(
        o["hosts"],
        json!({"down": 1, "unreachable": 1, "up": 1, "ok": 1, "trouble": 1}),
        "{o}"
    );
    assert_eq!(
        o["services"],
        json!({"critical": 2, "unknown": 1, "ok": 1}),
        "{o}"
    );
    assert_eq!(
        o["trend"][23]["problems"],
        json!({"high": 1, "warning": 1}),
        "{o}"
    );

    // The same during planned work on the switch: what is behind it is only
    // affected, and the website is still in trouble.
    sqlx::query(
        "WITH d AS (INSERT INTO downtimes (reason, starts_at, ends_at, author)
                    VALUES ('Switch swap', now() - INTERVAL '1 minute', now() + INTERVAL '1 hour', 'noc') RETURNING id)
         INSERT INTO downtime_hosts (downtime_id, host_id, starts_at, ends_at)
         SELECT id, $1, now() - INTERVAL '1 minute', now() + INTERVAL '1 hour' FROM d",
    )
    .bind(sw)
    .execute(&pool)
    .await?;
    let o = c.ok("GET", "/api/v2/overview", None).await?;
    assert_eq!(
        o["hosts"],
        json!({"downtime": 1, "affected": 1, "up": 1, "ok": 1, "trouble": 1}),
        "{o}"
    );
    assert_eq!(
        o["services"],
        json!({"downtime": 1, "affected": 1, "critical": 1, "ok": 1}),
        "{o}"
    );
    assert_eq!(o["trend"][23]["problems"], json!({}), "{o}");

    // Only the website's service is in downtime: the website is well.
    sqlx::query(
        "INSERT INTO downtime_hosts (downtime_id, host_id, service, starts_at, ends_at)
         SELECT id, $1, 'Web', starts_at, ends_at FROM downtimes",
    )
    .bind(bad)
    .execute(&pool)
    .await?;
    let o = c.ok("GET", "/api/v2/overview", None).await?;
    assert_eq!(
        o["hosts"],
        json!({"downtime": 1, "affected": 1, "up": 1, "ok": 2}),
        "{o}"
    );
    assert_eq!(
        o["services"],
        json!({"downtime": 2, "affected": 1, "ok": 1}),
        "{o}"
    );
    Ok(db.drop_db().await?)
}

/// Under the totals are the names of what is in trouble, and whether
/// somebody is on it.
#[tokio::test]
async fn the_overview_names_what_is_in_trouble() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let pool = db.store.pool().clone();
    let nas = host(&mut c, "nas-01", 1).await?;
    let app = host(&mut c, "app-01", 1).await?;
    let site = host(&mut c, "www.example.org", 1).await?;
    host(&mut c, "fine-01", 1).await?;
    sqlx::query("UPDATE hosts SET check_mode = 'icmp', address = '10.20.0.2' WHERE id <> $1")
        .bind(site)
        .execute(&pool)
        .await?;
    for (host, service, state) in [
        (nas, "", "DOWN"),
        (nas, "Ping", "CRITICAL"),
        (nas, "SMART", "UNKNOWN"),
        (app, "", "UP"),
        (app, "CPU", "WARNING"),
        (app, "Disk", "CRITICAL"),
        (app, "SSH", "OK"),
        (site, "Web page", "WARNING"),
    ] {
        if !service.is_empty() {
            sqlx::query("INSERT INTO services (host_id, name, kind) VALUES ($1, $2, 'icmp')")
                .bind(host)
                .bind(service)
                .execute(&pool)
                .await?;
        }
        sqlx::query(
            "INSERT INTO check_status (host_id, service, state, state_type, output, last_check, status)
             VALUES ($1, $2, $3, 'hard', '', now(), '{}')
             ON CONFLICT (host_id, service) DO UPDATE SET state = $3",
        )
        .bind(host)
        .bind(service)
        .bind(state)
        .execute(&pool)
        .await?;
    }
    let o = c.ok("GET", "/api/v2/overview", None).await?;
    let t = &o["trouble"];
    let brief = |list: &Value| -> Vec<String> {
        list["items"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|i| {
                format!(
                    "{} {} {}/{}",
                    i["host"]["name"].as_str().unwrap_or_default(),
                    i["state"].as_str().unwrap_or_default(),
                    i["acknowledged"],
                    i["checks"]
                )
            })
            .collect()
    };
    assert_eq!(
        brief(&t["hosts"]),
        ["nas-01 down 0/1", "www.example.org warning 0/1"],
        "{o}"
    );
    assert_eq!(
        brief(&t["services"]),
        [
            "nas-01 down 0/2",
            "app-01 critical 0/2",
            "www.example.org warning 0/1"
        ],
        "{o}"
    );
    assert_eq!(t["outside"], json!({"items": [], "total": 0}));

    // Somebody is on the NAS, which covers what is on it, and on one of two.
    let down = open(&db, nas, "", "", "high").await?;
    let disk = open(&db, app, "Disk", "", "high").await?;
    open(&db, app, "CPU", "", "warning").await?;
    act(
        &mut c,
        json!({"ids": [down, disk], "action": "acknowledge", "note": ""}),
    )
    .await?;
    let o = c.ok("GET", "/api/v2/overview", None).await?;
    let t = &o["trouble"];
    assert_eq!(
        brief(&t["hosts"]),
        ["nas-01 down 1/1", "www.example.org warning 0/1"],
        "{o}"
    );
    assert_eq!(
        brief(&t["services"])[..2],
        ["nas-01 down 2/2", "app-01 critical 1/2"],
        "{o}"
    );
    // While it is being confirmed, everything still counts as it was before.
    sqlx::query("UPDATE check_status SET state_type = 'soft', status = CASE service WHEN '' THEN $1 ELSE $2 END WHERE host_id = $3")
        .bind(json!({"hard_state": "UP", "last_change": 200, "last_hard_change": 100}))
        .bind(json!({"hard_state": "OK", "last_change": 200, "last_hard_change": 100}))
        .bind(nas)
        .execute(&pool)
        .await?;
    let soft = c.ok("GET", "/api/v2/overview", None).await?;
    assert_eq!(
        soft["hosts"],
        json!({"up": 2, "pending": 1, "trouble": 1}),
        "{soft}"
    );
    assert_eq!(
        soft["services"],
        json!({"ok": 3, "warning": 2, "critical": 1}),
        "{soft}"
    );
    assert_eq!(brief(&soft["trouble"]["hosts"]), ["www.example.org warning 0/1"]);
    let boxes = c.ok("GET", "/api/v2/overview/boxes?hosts=names", None).await?;
    assert!(!boxes.to_string().contains("nas-01"), "{boxes}");
    let board = c.ok("GET", "/api/v2/surveillance", None).await?;
    assert_eq!(board["sites"][0]["cells"][0]["bad"], 2, "{board}");
    sqlx::query("UPDATE check_status SET state_type = 'hard', status = '{}' WHERE host_id = $1")
        .bind(nas)
        .execute(&pool)
        .await?;
    // A second problem on the same check that nobody took.
    open(&db, app, "Disk", "Fills up", "warning").await?;
    let o = c.ok("GET", "/api/v2/overview", None).await?;
    assert_eq!(brief(&o["trouble"]["services"])[1], "app-01 critical 0/2", "{o}");

    // Planned work is no trouble.
    sqlx::query(
        "WITH d AS (INSERT INTO downtimes (reason, starts_at, ends_at, author)
                    VALUES ('Patching', now() - INTERVAL '1 hour', now() + INTERVAL '1 hour', 'noc') RETURNING id)
         INSERT INTO downtime_hosts (downtime_id, host_id, starts_at, ends_at)
         SELECT id, $1, now() - INTERVAL '1 hour', now() + INTERVAL '1 hour' FROM d",
    )
    .bind(nas)
    .execute(&pool)
    .await?;
    let o = c.ok("GET", "/api/v2/overview", None).await?;
    assert_eq!(o["trouble"]["hosts"]["total"], 1, "{o}");
    assert_eq!(o["trouble"]["services"]["total"], 2, "{o}");
    Ok(db.drop_db().await?)
}

#[tokio::test]
async fn overview_boxes_show_hosts_and_services_in_many_ways() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let pool = db.store.pool().clone();
    let annex: i64 = sqlx::query_scalar(
        "INSERT INTO folders (parent_id, name, is_site) VALUES (1, 'Annex', true) RETURNING id",
    )
    .fetch_one(&pool)
    .await?;
    let sw = host(&mut c, "annex-sw-01", annex).await?;
    let fs = host(&mut c, "fs-01", 1).await?;
    let web = host(&mut c, "www.example.org", 1).await?;
    sqlx::query("UPDATE hosts SET check_mode = 'icmp', address = '10.20.0.2' WHERE id <> $1")
        .bind(web)
        .execute(&pool)
        .await?;
    for (host, name, kind, params, state) in [
        (sw, "Ping", "icmp", json!({}), "CRITICAL"),
        (fs, "Ping", "icmp", json!({"warn_rtt_ms": 50}), "OK"),
        (
            fs,
            "Storage /data",
            "snmp",
            json!({"part": "health", "metric": "storage_pct", "instance": "/data"}),
            "OK",
        ),
        (
            web,
            "Web page",
            "http",
            json!({"url": "https://www.example.org/"}),
            "OK",
        ),
        (web, "Certificate", "tls", json!({}), "WARNING"),
    ] {
        sqlx::query("INSERT INTO services (host_id, name, kind, params) VALUES ($1, $2, $3, $4)")
            .bind(host)
            .bind(name)
            .bind(kind)
            .bind(params)
            .execute(&pool)
            .await?;
        sqlx::query(
            "INSERT INTO check_status (host_id, service, state, state_type, output, last_check, status)
             VALUES ($1, $2, $3, 'hard', 'What it said', now(), jsonb_build_object('last_change', extract(epoch FROM now())::bigint - 600))",
        )
        .bind(host)
        .bind(name)
        .bind(state)
        .execute(&pool)
        .await?;
    }
    for (host, state) in [(sw, "DOWN"), (fs, "UP")] {
        sqlx::query(
            "INSERT INTO check_status (host_id, service, state, state_type, output, last_check, status)
             VALUES ($1, '', $2, 'hard', '', now(), '{}')
             ON CONFLICT (host_id, service) DO UPDATE SET state = $2, state_type = 'hard'",
        )
        .bind(host)
        .bind(state)
        .execute(&pool)
        .await?;
    }
    // 40 of 50 ms, 45 of 85 percent (as its profile says), 20 of 30 days.
    for (host, service, metric, value) in [
        (fs, "Ping", "rtt_avg", 40.0),
        (fs, "Ping", "loss", 0.0),
        (web, "Certificate", "days_left", 20.0),
    ] {
        sqlx::query(
            "WITH s AS (INSERT INTO series (host_id, service, metric, kind, unit) VALUES ($1, $2, $3, 'gauge', '') RETURNING id)
             INSERT INTO metrics (series_id, at, value)
             SELECT id, now() - a * INTERVAL '1 minute', v FROM s, (VALUES (5, 1.0), (1, $4)) AS x(a, v)",
        )
        .bind(host)
        .bind(service)
        .bind(metric)
        .bind(value)
        .execute(&pool)
        .await?;
    }
    sqlx::query(
        "INSERT INTO device_values (host_id, metric, instance, kind, unit, value, at)
         VALUES ($1, 'storage_pct', '/data', 'gauge', '%', 45, now())",
    )
    .bind(fs)
    .execute(&pool)
    .await?;
    // The switch was down from 5 to 3 hours ago, and is since 90 minutes;
    // the certificate is a warning since longer than a day.
    sqlx::query("DELETE FROM state_changes").execute(&pool).await?;
    for (host, service, state, kind, ago) in [
        (sw, "", "DOWN", "hard", 300),
        (sw, "", "UP", "hard", 180),
        (sw, "", "DOWN", "soft", 100),
        (sw, "", "DOWN", "hard", 90),
        (web, "Certificate", "WARNING", "hard", 3000),
    ] {
        sqlx::query(
            "INSERT INTO state_changes (host_id, service, state, state_type, at, output)
             VALUES ($1, $2, $3, $4, now() - $5 * INTERVAL '1 minute', '')",
        )
        .bind(host)
        .bind(service)
        .bind(state)
        .bind(kind)
        .bind(ago)
        .execute(&pool)
        .await?;
    }

    let all = "/api/v2/overview/boxes?hosts=counts,names,day,week,limits,map&services=counts,names,day,week,limits,map";
    let b = c.ok("GET", all, None).await?;
    let (h, s) = (&b["hosts"], &b["services"]);
    // The totals are those of the Overview.
    let o = c.ok("GET", "/api/v2/overview", None).await?;
    assert_eq!(h["counts"]["states"], o["hosts"], "{b}");
    assert_eq!(s["counts"]["states"], o["services"], "{b}");
    assert_eq!(
        h["counts"]["states"],
        json!({"down": 1, "up": 1, "trouble": 1}),
        "{b}"
    );
    assert_eq!(
        h["counts"]["sites"],
        json!([{"id": annex, "name": "Annex", "states": {"down": 1}}, {"id": null, "name": null, "states": {"up": 1, "trouble": 1}}])
    );
    let kinds: Vec<_> = s["counts"]["kinds"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|k| k["name"].as_str())
        .collect();
    assert_eq!(kinds, ["Ping", "Certificates", "Storage", "Websites"], "{b}");
    // Names: the worst first, with what was said.
    assert_eq!(h["names"]["items"][0]["host"]["name"], "annex-sw-01", "{b}");
    assert_eq!(h["names"]["total"], 2, "{b}");
    assert_eq!(
        (
            &s["names"]["items"][1]["service"],
            &s["names"]["items"][1]["output"]
        ),
        (&json!("Certificate"), &json!("What it said")),
        "{b}"
    );
    // Closest to a limit; a host is there once.
    let near = |list: &Value| -> Vec<String> {
        let list = list["limits"].as_array().into_iter().flatten();
        list.map(|n| {
            format!(
                "{} {} {} of {}",
                n["service"], n["percent"], n["value"], n["limit"]
            )
        })
        .collect()
    };
    assert_eq!(
        near(s),
        [
            "\"Certificate\" 150.0 20.0 of 30.0",
            "\"Ping\" 80.0 40.0 of 50.0",
            "\"Storage /data\" 52.9 45.0 of 85.0"
        ],
        "{s}"
    );
    assert_eq!(near(h).len(), 2);
    // The heat map.
    assert_eq!(h["map"][0]["hosts"][0]["cells"], "c", "{b}");
    assert_eq!(h["map"][1]["hosts"][0]["cells"], "8", "{b}");
    assert_eq!(s["map"][1]["hosts"][0]["cells"], "85", "{b}");
    assert_eq!(s["map"][1]["hosts"][1]["cells"], "w0", "{b}");
    // When it was: half hours, the last one ends now.
    let at = |list: &Value, n: usize, what: &str| list[n][what].as_i64();
    let day = &h["day"];
    assert_eq!(day.as_array().map(Vec::len), Some(48));
    let down: Vec<usize> = (0..48).filter(|n| at(day, *n, "critical") == Some(1)).collect();
    assert!(
        [38, 39, 40, 41, 45, 46, 47].iter().all(|n| down.contains(n)),
        "{down:?}"
    );
    assert!(![36, 43].iter().any(|n| down.contains(n)), "{down:?}");
    assert_eq!(at(&s["day"], 0, "warning"), Some(1), "{b}");
    assert_eq!(h["week"].as_array().map(Vec::len), Some(168));
    assert_eq!(
        (at(&s["week"], 100, "warning"), at(&s["week"], 160, "warning")),
        (Some(0), Some(1))
    );

    // Planned work is no trouble, then either.
    sqlx::query(
        "WITH d AS (INSERT INTO downtimes (reason, starts_at, ends_at, author)
                    VALUES ('Patching', now() - INTERVAL '6 hours', now() - INTERVAL '2 hours', 'noc') RETURNING id)
         INSERT INTO downtime_hosts (downtime_id, host_id, starts_at, ends_at)
         SELECT id, $1, now() - INTERVAL '6 hours', now() - INTERVAL '2 hours' FROM d",
    )
    .bind(sw)
    .execute(&pool)
    .await?;
    let b = c.ok("GET", "/api/v2/overview/boxes?hosts=day", None).await?;
    assert_eq!(at(&b["hosts"]["day"], 39, "critical"), Some(0), "{b}");
    assert_eq!(at(&b["hosts"]["day"], 46, "critical"), Some(1), "{b}");
    assert_eq!(b["hosts"]["counts"], Value::Null, "only what was asked for");

    let one = format!("/api/v2/overview/boxes?hosts=counts,map&folder_id={annex}");
    let b = c.ok("GET", &one, None).await?;
    assert_eq!(b["hosts"]["counts"]["states"], json!({"down": 1}), "{b}");
    let r = c
        .send("GET", "/api/v2/overview/boxes?hosts=secrets", None)
        .await?;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    Ok(db.drop_db().await?)
}

#[tokio::test]
async fn people_put_overview_pages_together() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let pages = "/api/v2/overview/pages";
    let page = |name: &str, shared: bool| {
        json!({"name": name, "shared": shared, "boxes": [
            {"show": "hosts", "style": "ring", "x": 0, "y": 0, "w": 3, "h": 4},
            {"show": "note", "x": 3, "y": 0, "w": 9, "h": 2, "text": "Call the ISP first"}]})
    };
    assert_eq!(c.ok("GET", pages, None).await?, json!([]));
    let p = c.ok("POST", pages, Some(page(" My overview ", false))).await?;
    assert_eq!(
        (&p["name"], &p["mine"]),
        (&json!("My overview"), &json!(true)),
        "{p}"
    );
    assert_eq!(p["boxes"][1]["text"], "Call the ISP first", "{p}");
    let path = format!("{pages}/{}", p["id"]);

    for wrong in [
        page("my OVERVIEW", false),
        page("  ", false),
        json!({"name": "Wide", "boxes": [{"show": "hosts", "x": 6, "y": 0, "w": 7, "h": 4}]}),
        json!({"name": "Odd", "boxes": [{"show": "<b>", "x": 0, "y": 0, "w": 7, "h": 4}]}),
    ] {
        let r = c.send("POST", pages, Some(wrong)).await?;
        assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.body);
    }

    // Someone else's: only when shared, and never to change.
    let pool = db.store.pool().clone();
    let other: i64 = sqlx::query_scalar(
        "INSERT INTO users (username, display_name, password_hash, password_changed_at) VALUES ('sam', 'Sam', 'x', now()) RETURNING id",
    )
    .fetch_one(&pool)
    .await?;
    sqlx::query("UPDATE overview_pages SET user_id = $1")
        .bind(other)
        .execute(&pool)
        .await?;
    assert_eq!(c.ok("GET", pages, None).await?, json!([]));
    assert_eq!(
        c.send("PUT", &path, Some(page("Mine now", true))).await?.status,
        StatusCode::NOT_FOUND
    );
    sqlx::query("UPDATE overview_pages SET shared = true")
        .execute(&pool)
        .await?;
    let all = c.ok("GET", pages, None).await?;
    assert_eq!(
        (&all[0]["owner"], &all[0]["mine"]),
        (&json!("Sam"), &json!(false)),
        "{all}"
    );
    assert_eq!(c.send("DELETE", &path, None).await?.status, StatusCode::NOT_FOUND);

    let p = c.ok("POST", pages, Some(page("My overview", true))).await?;
    let path = format!("{pages}/{}", p["id"]);
    let p = c.ok("PUT", &path, Some(page("Front page", false))).await?;
    assert_eq!(
        (&p["name"], &p["shared"]),
        (&json!("Front page"), &json!(false)),
        "{p}"
    );
    for i in 1..20 {
        c.ok("POST", pages, Some(page(&format!("Page {i}"), false)))
            .await?;
    }
    let r = c.send("POST", pages, Some(page("One more", false))).await?;
    assert_eq!(r.status, StatusCode::CONFLICT);
    assert_eq!(
        c.send("DELETE", &path, None).await?.status,
        StatusCode::NO_CONTENT
    );
    Ok(db.drop_db().await?)
}
