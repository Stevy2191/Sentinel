//! Scheduled downtime (phase 2, C1): what it is for, who may plan it, that
//! nobody is told meanwhile and that they are told of what is still broken
//! afterwards, against a test database (they skip without one; see
//! `scripts/test-db.sh`).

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
use sentinel_server::ingest::{CheckResult, Judge, Verdict, rfc3339};
use sentinel_server::secrets::{KeyRing, SecretKey};
use sentinel_server::settings::Settings;
use sentinel_server::{AppState, app};
use sentinel_server::{downtime, triggers};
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

/// Another person: an Operator who sees only this folder.
async fn operator(c: &Client, folder: i64) -> Result<Client> {
    let pw = SecretString::from(PASSWORD);
    let user = c
        .state
        .accounts
        .create_local(
            &NewAccount {
                username: "annex",
                display_name: "",
                email: None,
                password: &pw,
                must_change_password: false,
            },
            &Actor::system("test"),
            &Origin::default(),
        )
        .await?;
    let pool = c.state.store.pool();
    sqlx::query("UPDATE user_roles SET role_id = 2 WHERE user_id = $1")
        .bind(user.0.id)
        .execute(pool)
        .await?;
    sqlx::query("INSERT INTO user_scopes (user_id, folder_id) VALUES ($1, $2)")
        .bind(user.0.id)
        .bind(folder)
        .execute(pool)
        .await?;
    let mut o = Client {
        state: c.state.clone(),
        cookie: String::new(),
    };
    let me = json!({"username": "annex", "password": PASSWORD});
    let r = o.send("POST", "/api/v2/auth/sign-in", Some(me)).await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    sqlx::query("UPDATE sessions SET mfa_pending = false, mfa_at = now() WHERE mfa_pending")
        .execute(pool)
        .await?;
    Ok(o)
}

fn id(v: &Value) -> i64 {
    v["id"].as_i64().unwrap_or_default()
}

fn now() -> i64 {
    sentinel_server::health::now()
}

async fn folder(c: &mut Client, parent: i64, name: &str) -> Result<i64> {
    let body = json!({"parent_id": parent, "name": name, "is_site": true});
    Ok(id(&c.ok("POST", "/api/v2/folders", Some(body)).await?))
}

async fn host(c: &mut Client, name: &str, folder: i64) -> Result<i64> {
    let body = json!({"folder_id": folder, "name": name, "check_mode": "icmp", "address": "10.20.1.5"});
    Ok(id(&c.ok("POST", "/api/v2/hosts", Some(body)).await?))
}

async fn plan(c: &mut Client, targets: Value, from: Option<i64>, until: i64) -> Result<Value> {
    let body = json!({"starts_at": from.map(rfc3339), "ends_at": rfc3339(until),
                      "reason": "Switch upgrade", "targets": targets});
    c.ok("POST", "/api/v2/downtimes", Some(body)).await
}

/// The names of the hosts (and services) a downtime is for.
async fn places(c: &mut Client, downtime: i64) -> Result<Vec<String>> {
    let v = c
        .ok("GET", &format!("/api/v2/downtimes/{downtime}/hosts"), None)
        .await?;
    Ok(v.as_array()
        .into_iter()
        .flatten()
        .map(|p| {
            let host = p["host"]["name"].as_str().unwrap_or_default();
            match p["service"].as_str().unwrap_or_default() {
                "" => host.to_owned(),
                s => format!("{host} / {s}"),
            }
        })
        .collect())
}

fn down(host_id: i64, at: i64) -> CheckResult {
    CheckResult {
        host_id,
        service: String::new(),
        at,
        verdict: Verdict::Host(HostState::Down),
        output: "No answer".to_owned(),
        values: vec![],
        passive: true,
    }
}

/// (announced, held) of the open problems of a host, by trigger.
async fn told(db: &TestDb, host: i64) -> Result<Vec<(String, bool, bool)>> {
    Ok(sqlx::query_as(
        "SELECT trigger, announced, held FROM problems WHERE host_id = $1 AND closed_at IS NULL ORDER BY trigger",
    )
    .bind(host)
    .fetch_all(db.store.pool())
    .await?)
}

#[tokio::test]
async fn nobody_is_told_until_it_ends() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let sw = host(&mut c, "core-sw-01", 1).await?;
    let nas = host(&mut c, "nas-01", 1).await?;
    let t0 = now();
    let end = t0 + 3_600;
    let d = plan(&mut c, json!([{"kind": "host", "host_id": sw}]), None, end).await?;
    assert_eq!(d["state"], "active", "{d}");
    assert_eq!(d["targets"][0]["name"], "core-sw-01");
    assert_eq!((&d["hosts"], &d["can_change"]), (&json!(1), &json!(true)));

    // Both go down; only one is told. A trigger's problem waits as well.
    let mut j = Judge::default();
    for h in [sw, nas] {
        j.result(&db.store, &down(h, t0 + 60))
            .await?
            .map_err(|s| anyhow::anyhow!("{s:?}"))?;
    }
    let trigger = c
        .ok(
            "POST",
            &format!("/api/v2/hosts/{sw}/triggers"),
            Some(json!({"name": "Quiet", "expression": "nodata(cpu_util, 5m)", "severity": "high"})),
        )
        .await?;
    assert!(trigger["id"].is_i64(), "{trigger}");
    triggers::evaluate_all(&db.store, t0 + 60).await?;
    let held = vec![(String::new(), false, true), ("Quiet".to_owned(), false, true)];
    assert_eq!(told(&db, sw).await?, held);
    assert_eq!(told(&db, nas).await?, vec![(String::new(), true, false)]);

    // The list says so, and can leave them out.
    let p = c.ok("GET", "/api/v2/problems?in_downtime=true", None).await?;
    assert_eq!(p["total"], 2, "{p}");
    assert_eq!(p["items"][0]["downtime"]["id"], d["id"]);
    assert_eq!(p["items"][0]["downtime"]["until"], rfc3339(end));
    assert_eq!(p["items"][0]["opened_in_downtime"], true);
    let p = c.ok("GET", "/api/v2/problems?in_downtime=false", None).await?;
    assert_eq!(p["total"], 1, "{p}");
    assert_eq!(p["items"][0]["host"]["name"], "nas-01");
    assert_eq!(p["items"][0]["downtime"], Value::Null);
    let h = c.ok("GET", "/api/v2/status/hosts?q=core-sw", None).await?;
    assert_eq!(h["items"][0]["in_downtime"], true, "{h}");

    // Nothing changes while it goes on, and when it ends people are told.
    triggers::evaluate_all(&db.store, t0 + 90).await?;
    assert_eq!(downtime::tick(&db.store, t0, t0 + 120).await?, 0);
    assert_eq!(told(&db, sw).await?, held);
    // Only the host: with it down, the trigger's problem is a symptom.
    assert_eq!(downtime::tick(&db.store, end - 5, end).await?, 1);
    assert_eq!(
        told(&db, sw).await?,
        vec![(String::new(), true, false), ("Quiet".to_owned(), false, true)]
    );
    assert_eq!(downtime::tick(&db.store, end, end + 15).await?, 0);

    // Ending one early tells people at once.
    plan(&mut c, json!([{"kind": "host", "host_id": nas}]), None, end).await?;
    assert_eq!(
        told(&db, nas).await?,
        vec![(String::new(), true, false)],
        "known already"
    );
    db.drop_db().await?;
    Ok(())
}

#[tokio::test]
async fn it_follows_folders_tags_and_services() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let annex = folder(&mut c, 1, "Annex").await?;
    let sw = host(&mut c, "annex-sw-01", annex).await?;
    let nas = host(&mut c, "nas-01", 1).await?;
    let svc = c
        .ok(
            "POST",
            &format!("/api/v2/hosts/{nas}/services"),
            Some(json!({"name": "Web", "kind": "tcp", "params": {"port": 443}})),
        )
        .await?;
    let t0 = now();
    let d = plan(
        &mut c,
        json!([{"kind": "folder", "folder_id": annex}, {"kind": "service", "service_id": id(&svc)}]),
        None,
        t0 + 3_600,
    )
    .await?;
    let d = id(&d);
    assert_eq!(places(&mut c, d).await?, ["annex-sw-01", "nas-01 / Web"]);
    let s = c.ok("GET", "/api/v2/status/services", None).await?;
    assert_eq!(s["items"][0]["in_downtime"], true, "{s}");
    let h = c.ok("GET", "/api/v2/status/hosts?q=nas", None).await?;
    assert_eq!(h["items"][0]["in_downtime"], false, "only its service: {h}");

    // A host that moves in is covered from then on, one that leaves until
    // then; a renamed service stays.
    for (host, to) in [(nas, annex), (sw, 1)] {
        sqlx::query("UPDATE hosts SET folder_id = $2 WHERE id = $1")
            .bind(host)
            .bind(to)
            .execute(db.store.pool())
            .await?;
    }
    downtime::tick(&db.store, t0, t0 + 60).await?;
    let spans: Vec<(String, String, i64, i64)> = sqlx::query_as(
        "SELECT h.name, d.service, extract(epoch FROM d.starts_at)::bigint - $1, extract(epoch FROM d.ends_at)::bigint - $1
         FROM downtime_hosts d JOIN hosts h ON h.id = d.host_id ORDER BY h.name, d.service",
    )
    .bind(t0)
    .fetch_all(db.store.pool())
    .await?;
    let near = |v: i64, want: i64| (v - want).abs() <= 5;
    assert_eq!(spans.len(), 3, "{spans:?}");
    assert!(near(spans[0].2, 0) && near(spans[0].3, 60), "{spans:?}");
    assert!(near(spans[1].2, 60) && near(spans[1].3, 3_600), "{spans:?}");
    assert_eq!(spans[2].1, "Web");

    // Changing what it is for and when.
    let body = json!({"targets": [{"kind": "host", "host_id": sw}], "ends_at": rfc3339(t0 + 7_200)});
    let v = c
        .ok("PATCH", &format!("/api/v2/downtimes/{d}"), Some(body))
        .await?;
    assert_eq!(v["ends_at"], rfc3339(t0 + 7_200));
    assert_eq!(v["targets"].as_array().map(Vec::len), Some(1));
    let r = c
        .send(
            "PATCH",
            &format!("/api/v2/downtimes/{d}"),
            Some(json!({"starts_at": rfc3339(t0 + 60)})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.body);
    db.drop_db().await?;
    Ok(())
}

#[tokio::test]
async fn planned_ended_and_canceled() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let sw = host(&mut c, "core-sw-01", 1).await?;
    let t0 = now();
    let on = json!([{"kind": "host", "host_id": sw}]);
    let later = id(&plan(&mut c, on.clone(), Some(t0 + 600), t0 + 900).await?);
    let active = id(&plan(&mut c, on.clone(), None, t0 + 300).await?);
    let states = |v: &Value| -> Vec<(i64, String)> {
        v["items"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|d| (id(d), d["state"].as_str().unwrap_or_default().to_owned()))
            .collect()
    };
    let v = c.ok("GET", "/api/v2/downtimes", None).await?;
    assert_eq!(
        states(&v),
        [(active, "active".to_owned()), (later, "upcoming".to_owned())]
    );

    // A problem held in it is told when it ends early.
    let mut j = Judge::default();
    j.result(&db.store, &down(sw, now()))
        .await?
        .map_err(|s| anyhow::anyhow!("{s:?}"))?;
    assert_eq!(told(&db, sw).await?, vec![(String::new(), false, true)]);
    let v = c
        .ok("POST", &format!("/api/v2/downtimes/{active}/end"), None)
        .await?;
    assert_eq!((&v["state"], &v["ended_by"]), (&json!("ended"), &json!("noc")));
    assert_eq!(told(&db, sw).await?, vec![(String::new(), true, false)]);
    let v = c
        .ok("POST", &format!("/api/v2/downtimes/{later}/end"), None)
        .await?;
    assert_eq!(v["state"], "canceled");
    let r = c
        .send("POST", &format!("/api/v2/downtimes/{later}/end"), None)
        .await?;
    assert_eq!(r.status, StatusCode::CONFLICT);
    let v = c
        .ok("GET", "/api/v2/downtimes?state=active,upcoming", None)
        .await?;
    assert_eq!(v["total"], 0, "{v}");
    let v = c
        .ok("GET", &format!("/api/v2/downtimes?host_id={sw}&q=upgrade"), None)
        .await?;
    assert_eq!(v["total"], 2, "{v}");

    let bad = json!({"ends_at": rfc3339(t0 - 60), "reason": " ", "targets": on});
    let r = c.send("POST", "/api/v2/downtimes", Some(bad)).await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.body);

    let log = c.ok("GET", "/api/v2/audit?kind=hosts", None).await?;
    let text = log.to_string();
    for a in ["downtime.create", "downtime.end"] {
        assert!(text.contains(a), "{a}: {text}");
    }
    db.drop_db().await?;
    Ok(())
}

#[tokio::test]
async fn people_limited_to_a_site_stay_in_it() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let annex = folder(&mut c, 1, "Annex").await?;
    let sw = host(&mut c, "annex-sw-01", annex).await?;
    let nas = host(&mut c, "nas-01", 1).await?;
    let mut o = operator(&c, annex).await?;
    let end = now() + 3_600;

    let own = plan(&mut o, json!([{"kind": "folder", "folder_id": annex}]), None, end).await?;
    assert_eq!(own["can_change"], true, "{own}");
    let post = |t: Value| json!({"ends_at": rfc3339(end), "reason": "Work", "targets": [t]});
    // Not there, for them.
    for t in [
        json!({"kind": "host", "host_id": nas}),
        json!({"kind": "folder", "folder_id": 1}),
    ] {
        let r = o.send("POST", "/api/v2/downtimes", Some(post(t))).await?;
        assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.body);
    }
    // A tag reaches every site.
    let role = json!({"kind": "tag", "group_id": 3, "choice_id": 1});
    let choice: i64 = sqlx::query_scalar("SELECT min(id) FROM tag_choices WHERE group_id = 3")
        .fetch_one(db.store.pool())
        .await?;
    let mut role = role;
    role["choice_id"] = json!(choice);
    let r = o
        .send("POST", "/api/v2/downtimes", Some(post(role.clone())))
        .await?;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.body);
    let tagged = c.ok("POST", "/api/v2/downtimes", Some(post(role))).await?;
    assert_eq!(tagged["targets"][0]["kind"], "tag", "{tagged}");

    // One for both: they see it and their own host, not the other's name.
    let both = plan(
        &mut c,
        json!([{"kind": "host", "host_id": sw}, {"kind": "host", "host_id": nas}]),
        None,
        end,
    )
    .await?;
    let path = format!("/api/v2/downtimes/{}", id(&both));
    let v = o.ok("GET", &path, None).await?;
    assert_eq!((&v["hosts"], &v["can_change"]), (&json!(1), &json!(false)), "{v}");
    assert!(!v.to_string().contains("nas-01"), "{v}");
    assert_eq!(places(&mut o, id(&both)).await?, ["annex-sw-01"]);
    let r = o.send("POST", &format!("{path}/end"), None).await?;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    let other = plan(&mut c, json!([{"kind": "host", "host_id": nas}]), None, end).await?;
    let path = format!("/api/v2/downtimes/{}", id(&other));
    let r = o.send("GET", &path, None).await?;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    db.drop_db().await?;
    Ok(())
}
