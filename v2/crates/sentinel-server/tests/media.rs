//! Media servers (later plan, L2), against a test database (they skip
//! without one; see `scripts/test-db.sh`) and a server that says what a
//! real Silo said once (`sentinel-media/recorded`).

use std::net::SocketAddr;
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::{Arc, PoisonError, RwLock};
use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{HeaderMap, Request, StatusCode, Uri, header};
use http_body_util::BodyExt;
use secrecy::SecretString;
use sentinel_server::accounts::breach::BreachChecker;
use sentinel_server::accounts::password::Hasher;
use sentinel_server::accounts::{Accounts, NewAccount};
use sentinel_server::api::security::default_trusted_proxies;
use sentinel_server::ingest::{Ingest, IngestConfig, Judge, Verdict};
use sentinel_server::media::MediaCollector;
use sentinel_server::scheduler::{
    CheckId, CheckSpec, CollectFuture, Collected, Collector, ProbeKind, Probes, Scheduler, SchedulerConfig,
};
use sentinel_server::secrets::{KeyRing, SecretKey};
use sentinel_server::settings::Settings;
use sentinel_server::{AppState, app};
use sentinel_state::ServiceState;
use sentinel_store::audit::{Actor, Origin};
use sentinel_store::testing::TestDb;
use serde_json::{Value, json};
use tower::ServiceExt;

const PASSWORD: &str = "correct horse battery staple";
const KEY: &str = "sk_test_only";
const LIMIT: Duration = Duration::from_secs(20);

/// A Silo that says what a real one said.
#[derive(Clone)]
struct Silo {
    /// It answers everything with this status, unless it is 200.
    status: Arc<AtomicU16>,
    /// Its health.
    health: Arc<RwLock<String>>,
    url: String,
}

impl Silo {
    async fn new() -> Result<Self> {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let silo = Self {
            status: Arc::new(AtomicU16::new(200)),
            health: Arc::new(RwLock::new(
                include_str!("../../sentinel-media/recorded/silo/status.json").to_owned(),
            )),
            url: format!("http://{}", listener.local_addr()?),
        };
        let me = silo.clone();
        let answers = axum::Router::new().fallback(move |uri: Uri, headers: HeaderMap| {
            let me = me.clone();
            async move { me.answer(uri.path(), &headers) }
        });
        tokio::spawn(async move { axum::serve(listener, answers).await });
        Ok(silo)
    }

    fn answer(&self, path: &str, headers: &HeaderMap) -> (StatusCode, String) {
        let set = StatusCode::from_u16(self.status.load(Ordering::Relaxed)).unwrap_or(StatusCode::OK);
        if set != StatusCode::OK {
            return (set, String::new());
        }
        if !headers
            .values()
            .any(|v| v.to_str().is_ok_and(|v| v.contains(KEY)))
        {
            return (StatusCode::UNAUTHORIZED, String::new());
        }
        let has = |end: &str| path.ends_with(end);
        let body = match path {
            // A key that can only read may not see this.
            _ if has("/admin/stats") => return (StatusCode::FORBIDDEN, String::new()),
            _ if has("/server/status") || has("/admin/status") => {
                self.health.read().unwrap_or_else(PoisonError::into_inner).clone()
            }
            _ if has("/info") => include_str!("../../sentinel-media/recorded/silo/info.json").to_owned(),
            _ if has("/resources") => {
                include_str!("../../sentinel-media/recorded/silo/resources.json").to_owned()
            }
            _ if has("/sessions") => {
                include_str!("../../sentinel-media/recorded/silo/sessions.json").to_owned()
            }
            _ if has("/playback-history") => {
                include_str!("../../sentinel-media/recorded/silo/history.json").to_owned()
            }
            _ if has("/timeseries") => {
                include_str!("../../sentinel-media/recorded/silo/timeseries.json").to_owned()
            }
            _ if has("/nodes/summary") => {
                include_str!("../../sentinel-media/recorded/silo/nodes.json").to_owned()
            }
            _ if has("/insights/library") => {
                include_str!("../../sentinel-media/recorded/silo/library.json").to_owned()
            }
            _ if has("/insights/problems") => {
                include_str!("../../sentinel-media/recorded/silo/problems.json").to_owned()
            }
            _ if has("/users") => include_str!("../../sentinel-media/recorded/silo/users.json").to_owned(),
            _ => return (StatusCode::NOT_FOUND, String::new()),
        };
        (StatusCode::OK, body)
    }

    fn says(&self, status: u16) {
        self.status.store(status, Ordering::Relaxed);
    }
}

/// Takes what the scheduler wants to know, and says nothing.
struct Caught(tokio::sync::mpsc::UnboundedSender<CheckSpec>);

impl Collector for Caught {
    fn collect(&self, spec: &CheckSpec, _: Duration) -> CollectFuture {
        let _ = self.0.send(spec.clone());
        Box::pin(async {
            Collected {
                ok: true,
                results: Vec::new(),
            }
        })
    }
}

/// A signed-in administrator, with a host for a media server.
struct Lab {
    db: TestDb,
    state: AppState,
    cookie: String,
    host: i64,
    silo: Silo,
}

impl Lab {
    async fn new() -> Result<Option<Self>> {
        let Some(db) = TestDb::migrated().await? else {
            return Ok(None);
        };
        let store = db.store.clone();
        let settings = Settings::new(store.clone(), Arc::new(KeyRing::new(SecretKey::generate()?)));
        let accounts = Accounts::with(
            store.clone(),
            settings.clone(),
            Hasher::with_params(1024, 1)?,
            BreachChecker::with_api("http://127.0.0.1:1"),
        );
        let state = AppState {
            store,
            settings,
            accounts,
            web_dir: None,
            trusted_proxies: default_trusted_proxies().into(),
            checks: None,
            push: sentinel_server::push::PushIntake::default(),
            live: sentinel_server::live::Live::default(),
            snmp: sentinel_snmp::Snmp::default(),
            tools: sentinel_server::tools::Tools::default(),
        };
        let pw = SecretString::from(PASSWORD);
        let account = NewAccount {
            username: "noc",
            display_name: "",
            email: None,
            password: &pw,
            must_change_password: false,
        };
        state
            .accounts
            .create_local(&account, &Actor::system("test"), &Origin::default())
            .await?;
        sqlx::query("UPDATE user_roles SET role_id = 1")
            .execute(state.store.pool())
            .await?;
        let mut lab = Self {
            db,
            state,
            cookie: String::new(),
            host: 0,
            silo: Silo::new().await?,
        };
        let sign_in = json!({"username": "noc", "password": PASSWORD});
        lab.ok("POST", "/api/v2/auth/sign-in", sign_in).await?;
        sqlx::query("UPDATE sessions SET mfa_pending = false, mfa_at = now() WHERE mfa_pending")
            .execute(lab.state.store.pool())
            .await?;
        let host = json!({"folder_id": 1, "kind": "device", "name": "media-01", "check_mode": "none"});
        let host = lab.ok("POST", "/api/v2/hosts", host).await?;
        lab.host = host["id"].as_i64().context("no id")?;
        Ok(Some(lab))
    }

    async fn send(&mut self, method: &str, path: &str, body: Value) -> Result<(StatusCode, Value)> {
        let mut b = Request::builder()
            .method(method)
            .uri(path)
            .header(header::HOST, "monitor.example.org")
            .header(header::CONTENT_TYPE, "application/json");
        if !self.cookie.is_empty() {
            b = b.header(header::COOKIE, &self.cookie);
        }
        let body = if body.is_null() {
            String::new()
        } else {
            body.to_string()
        };
        let mut req = b.body(Body::from(body))?;
        let addr: SocketAddr = "10.20.1.50:40000".parse()?;
        req.extensions_mut().insert(ConnectInfo(addr));
        let res = app(self.state.clone()).oneshot(req).await?;
        let status = res.status();
        let cookie = res.headers().get(header::SET_COOKIE);
        if let Some(c) = cookie.and_then(|v| v.to_str().ok()?.split(';').next()) {
            c.clone_into(&mut self.cookie);
        }
        let bytes = res.into_body().collect().await?.to_bytes();
        Ok((status, serde_json::from_slice(&bytes).unwrap_or(Value::Null)))
    }

    async fn ok(&mut self, method: &str, path: &str, body: Value) -> Result<Value> {
        let (status, body) = self.send(method, path, body).await?;
        assert!(status.is_success(), "{method} {path}: {status} {body}");
        Ok(body)
    }

    /// The media server's own check, and one for everything worth watching.
    async fn added(&mut self) -> Result<i64> {
        let test = json!({"app": "silo", "url": self.silo.url, "token": KEY});
        let found = self.ok("POST", "/api/v2/media/test", test).await?;
        let path = format!("/api/v2/hosts/{}/services", self.host);
        let mut first = None;
        for offer in found["offers"].as_array().context("no offers")? {
            if offer["recommend"] != "watch" {
                continue;
            }
            let mut add = json!({"kind": "media", "name": offer["name"], "params": offer["params"]});
            if first.is_none() {
                add["secrets"] = json!({"token": KEY});
            }
            let made = self.ok("POST", &path, add).await?;
            first = first.or(made["id"].as_i64());
        }
        first.ok_or_else(|| anyhow!("nothing was added"))
    }

    /// The entry of the media server in the schedule: one for all its checks.
    async fn spec(&self) -> Result<CheckSpec> {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let mut probes = Probes::default();
        probes.collect(ProbeKind::Media, Arc::new(Caught(tx)));
        let ingest = Ingest::start(self.db.store.clone(), IngestConfig::default());
        let config = SchedulerConfig::default();
        let scheduler = Scheduler::start(
            self.db.store.clone(),
            self.state.settings.clone(),
            ingest,
            probes,
            config,
        );
        scheduler.reload().await;
        let asked = scheduler.check_now(self.host).await;
        assert!(asked <= 1, "one round for all checks, and not {asked}");
        let spec = tokio::time::timeout(LIMIT, rx.recv()).await?;
        spec.context("no entry")
    }

    fn collector(&self) -> MediaCollector {
        MediaCollector::new(self.db.store.clone(), self.state.settings.key_ring())
    }
}

fn of<'a>(got: &'a Collected, name: &str) -> (&'a Verdict, &'a str) {
    let r = got.results.iter().find(|r| r.service == name);
    let r = r.unwrap_or_else(|| panic!("no {name} in {got:?}"));
    (&r.verdict, &r.output)
}

#[tokio::test]
async fn a_media_server_is_tried_before_it_is_added() -> Result<()> {
    let Some(mut lab) = Lab::new().await? else {
        return Ok(());
    };
    let path = "/api/v2/media/test";
    let test = json!({"app": "silo", "url": format!("{}/", lab.silo.url), "token": KEY});
    let got = lab.ok("POST", path, test.clone()).await?;
    assert_eq!(
        (&got["ok"], &got["read_only"]),
        (&json!(true), &json!(true)),
        "{got}"
    );
    assert_eq!((&got["in_the_open"], &got["missing"]), (&json!(true), &json!([])));
    assert_eq!(got["offers"][0]["name"], "Silo answers");
    assert_eq!(got["offers"][0]["params"]["url"], json!(lab.silo.url));
    let watch: Vec<&str> = got["offers"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|o| o["recommend"] == "watch")
        .filter_map(|o| o["name"].as_str())
        .collect();
    for name in [
        "Database and Redis",
        "Media server CPU",
        "Space Converting",
        "Errors",
    ] {
        assert!(watch.contains(&name), "{name} in {watch:?}");
    }
    assert!(!got.to_string().contains(KEY));

    // What went wrong is said in words that help.
    let mut wrong = test.clone();
    wrong["token"] = json!("another");
    let got = lab.ok("POST", path, wrong).await?;
    assert_eq!(got["ok"], false);
    assert!(
        got["message"]
            .as_str()
            .unwrap_or_default()
            .contains("refused the key"),
        "{got}"
    );
    lab.silo.says(403);
    let got = lab.ok("POST", path, test.clone()).await?;
    assert!(
        got["message"]
            .as_str()
            .unwrap_or_default()
            .contains("admin:monitor:read"),
        "{got}"
    );

    // A key does not cross the internet in the open.
    let mut open = test;
    open["url"] = json!("http://203.0.113.5");
    open["token"] = json!(" ");
    let (status, got) = lab.send("POST", path, open).await?;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{got}");
    assert!(
        got["error"]["fields"]["url"].is_string() && got["error"]["fields"]["token"].is_string(),
        "{got}"
    );
    Ok(lab.db.drop_db().await?)
}

#[tokio::test]
async fn one_round_answers_every_check() -> Result<()> {
    let Some(mut lab) = Lab::new().await? else {
        return Ok(());
    };
    let first = lab.added().await?;
    let spec = lab.spec().await?;
    assert_eq!(spec.id, CheckId::Service(first));
    let silo = lab.collector();
    let mut judge = Judge::default();
    let got = silo.collect(&spec, LIMIT).await;
    assert!(got.ok, "{got:?}");
    let ok = Verdict::Service(ServiceState::Ok);
    assert!(of(&got, "Silo answers").1.starts_with("Silo "));
    assert_eq!(of(&got, "Database and Redis").0, &ok);
    assert_eq!(of(&got, "Space Converting").0, &ok);
    judge.results(&lab.db.store, &got.results).await?;
    let kept: i64 =
        sqlx::query_scalar("SELECT count(*) FROM device_offers WHERE kind = 'media' AND host_id = $1")
            .bind(lab.host)
            .fetch_one(lab.db.store.pool())
            .await?;
    assert!(kept > 8, "{kept} offers");
    let path = format!("/api/v2/hosts/{}/media", lab.host);
    let page = lab.ok("GET", &path, Value::Null).await?;
    assert_eq!(
        (&page["name"], &page["service_id"]),
        (&json!("Silo"), &json!(first))
    );
    assert!(page["read_at"].is_i64(), "{page}");
    assert_eq!(page["disks"][0]["name"], "Converting", "{page}");

    // A part of it stopped.
    {
        let mut health = lab.silo.health.write().unwrap_or_else(PoisonError::into_inner);
        let mut v: Value = serde_json::from_str(&health)?;
        v["health"]["redis"]["ok"] = json!(false);
        *health = v.to_string();
    }
    let got = silo.collect(&spec, LIMIT).await;
    assert_eq!(
        of(&got, "Database and Redis"),
        (
            &Verdict::Service(ServiceState::Critical),
            "Redis does not answer."
        )
    );

    // A quiet media server is one problem, and the rest are its symptoms.
    lab.silo.says(502);
    for n in 1..=3 {
        let mut got = silo.collect(&spec, LIMIT).await;
        assert!(!got.ok);
        assert_eq!(
            of(&got, "Silo answers").0,
            &Verdict::Service(ServiceState::Critical)
        );
        assert_eq!(of(&got, "Errors").0, &Verdict::Service(ServiceState::Unknown));
        for r in &mut got.results {
            r.at += n * 60;
        }
        judge.results(&lab.db.store, &got.results).await?;
    }
    let causes: Vec<String> =
        sqlx::query_scalar("SELECT service FROM problems WHERE closed_at IS NULL AND root_id IS NULL")
            .fetch_all(lab.db.store.pool())
            .await?;
    assert_eq!(causes, ["Silo answers"]);
    Ok(lab.db.drop_db().await?)
}

#[tokio::test]
async fn the_key_stays_with_its_server() -> Result<()> {
    let Some(mut lab) = Lab::new().await? else {
        return Ok(());
    };
    let services = format!("/api/v2/hosts/{}/services", lab.host);
    let health = json!({"part": "health", "metric": "media_errors", "instance": ""});
    let errors = json!({"kind": "media", "name": "Errors", "params": health});
    let (status, got) = lab.send("POST", &services, errors).await?;
    assert_eq!(
        status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "the media server comes first: {got}"
    );
    let answers = json!({"part": "answers", "app": "silo", "url": lab.silo.url});
    let without = json!({"kind": "media", "name": "Silo answers", "params": answers});
    let (status, got) = lab.send("POST", &services, without).await?;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{got}");
    assert!(got["error"]["fields"]["secrets.token"].is_string(), "{got}");

    let id = lab.added().await?;
    let kinds = lab.ok("GET", "/api/v2/status/host-kinds", Value::Null).await?;
    assert_eq!(kinds[0]["name"], "Media server", "{kinds}");
    let path = format!("/api/v2/services/{id}");
    let read = lab.ok("GET", &path, Value::Null).await?;
    assert!(!read.to_string().contains(KEY), "{read}");
    let again = json!({"kind": "media", "name": "Another", "params": answers, "secrets": {"token": KEY}});
    let (status, _) = lab.send("POST", &services, again).await?;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "one for each host");

    // Another path of the same server, without the key; another server not.
    let to = |url: &str| {
        json!({"name": "Silo answers",
               "params": {"part": "answers", "app": "silo", "url": url, "tls_verify": true}})
    };
    let same = to(&format!("{}/silo", lab.silo.url));
    lab.ok("PUT", &path, same).await?;
    let (status, got) = lab
        .send("PUT", &path, to("https://elsewhere.example.org"))
        .await?;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(got["error"]["fields"]["secrets.token"].is_string(), "{got}");
    let mut moved = to("https://elsewhere.example.org");
    moved["secrets"] = json!({"token": "a new one"});
    lab.ok("PUT", &path, moved).await?;

    // It goes last.
    let (status, _) = lab.send("DELETE", &path, Value::Null).await?;
    assert_eq!(status, StatusCode::CONFLICT);
    Ok(lab.db.drop_db().await?)
}

#[tokio::test]
async fn who_watches_what_takes_a_permission() -> Result<()> {
    let Some(mut lab) = Lab::new().await? else {
        return Ok(());
    };
    let now = format!("/api/v2/hosts/{}/media/watching", lab.host);
    let last = format!("/api/v2/hosts/{}/media/watched?limit=5", lab.host);
    let (status, _) = lab.send("GET", &now, Value::Null).await?;
    assert_eq!(status, StatusCode::NOT_FOUND, "it has no media server yet");
    lab.added().await?;
    let got = lab.ok("GET", &now, Value::Null).await?;
    let stream = &got["streams"][0];
    assert_eq!(
        (&stream["who"], &stream["method"]),
        (&json!("Robin"), &json!("converted"))
    );
    let got = lab.ok("GET", &last, Value::Null).await?;
    assert_eq!(got["items"][0]["title"], "Example One", "{got}");
    assert!(!got.to_string().contains(KEY));

    // One that is down says so, and is no error of ours.
    lab.silo.says(401);
    let got = lab.ok("GET", &now, Value::Null).await?;
    assert!(got["streams"].is_null() && got["message"].is_string(), "{got}");
    lab.silo.says(200);

    // Someone who may only look sees how many, and not who.
    sqlx::query("UPDATE user_roles SET role_id = (SELECT id FROM roles WHERE name = 'Viewer')")
        .execute(lab.db.store.pool())
        .await?;
    for path in [&now, &last] {
        let (status, body) = lab.send("GET", path, Value::Null).await?;
        assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
        assert!(!body.to_string().contains("Robin"));
    }
    let page = format!("/api/v2/hosts/{}/media", lab.host);
    lab.ok("GET", &page, Value::Null).await?;
    Ok(())
}
