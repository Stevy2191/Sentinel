//! Scans of address ranges (phase 4, E), against a test database (they skip
//! without one; see `scripts/test-db.sh`) and a network that is made up:
//! nothing here sends a packet to a real one.

use std::collections::BTreeMap;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;

use anyhow::Result;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Request, StatusCode, header};
use axum::response::{Html, Redirect};
use axum::routing::get;
use http_body_util::BodyExt;
use secrecy::SecretString;
use sentinel_server::accounts::breach::BreachChecker;
use sentinel_server::accounts::password::Hasher;
use sentinel_server::accounts::{Accounts, NewAccount};
use sentinel_server::api::security::default_trusted_proxies;
use sentinel_server::discovery::Scanner;
use sentinel_server::discovery::probe::{Made, Task};
use sentinel_server::secrets::{KeyRing, SecretKey};
use sentinel_server::settings::Settings;
use sentinel_server::{AppState, app};
use sentinel_simdevice::{Access, Cell, Device, Serving, serve};
use sentinel_store::audit::{Actor, Origin};
use sentinel_store::discovery::{self as store, Row, Which};
use sentinel_store::testing::TestDb;
use serde_json::{Value, json};
use tokio::io::AsyncWriteExt;
use tokio::net::TcpListener;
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

const SCANS: &str = "/api/v2/discovery/scans";
const POLICIES: &str = "/api/v2/discovery/policies";

fn scan(name: &str, more: &Value) -> Value {
    let mut all = json!({"name": name, "ranges": ["10.20.0.0/28"], "policy_id": 1, "rate": 1000});
    if let (Some(a), Some(m)) = (all.as_object_mut(), more.as_object()) {
        a.extend(m.clone());
    }
    all
}

#[tokio::test]
async fn policies_and_scans_are_set_up() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;

    // Three are ready to use.
    let r = c.ok("GET", POLICIES, None).await?;
    let names: Vec<_> = r["policies"]
        .as_array()
        .expect("it is there")
        .iter()
        .map(|p| &p["name"])
        .collect();
    assert_eq!(names, ["Network devices", "Office", "Servers"]);
    assert_eq!(r["looks"][0], json!({"key": "snmp", "name": "SNMP", "port": 161}));

    let cameras = json!({"name": "Cameras", "look_for": ["http", "https"], "watch": ["https"]});
    let p = c.ok("POST", POLICIES, Some(cameras.clone())).await?;
    assert_eq!(
        p["look_for"],
        json!(["https", "http"]),
        "in the order they are shown"
    );
    for (body, field) in [
        (cameras, "name"),
        (json!({"name": "X", "look_for": [], "watch": []}), "look_for"),
        (
            json!({"name": "X", "look_for": ["telnet"], "watch": []}),
            "look_for",
        ),
        (
            json!({"name": "X", "look_for": ["ssh"], "watch": ["rdp"]}),
            "watch",
        ),
    ] {
        let r = c.send("POST", POLICIES, Some(body)).await?;
        assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.body);
        assert!(
            r.body["error"]["fields"][field].is_string(),
            "{field}: {}",
            r.body
        );
    }

    let v3 = json!({"name": "v3", "kind": "snmp_v3", "user": "sentinel", "auth": "sha256",
        "auth_password": "0123456789", "privacy": "none", "folders": [1]});
    let v3 = c.ok("POST", "/api/v2/credentials", Some(v3)).await?["id"].clone();
    let v2 = json!({"name": "old", "kind": "snmp_v2c", "community": "public-ro", "folders": [1]});
    let v2 = c.ok("POST", "/api/v2/credentials", Some(v2)).await?["id"].clone();

    let more = json!({"exclusions": ["10.20.0.8/29"], "policy_id": p["id"], "credential_ids": [v2, v3],
        "repeat": "weekly", "at_time": "02:00", "weekday": 1});
    let s = c.ok("POST", SCANS, Some(scan("Annex", &more))).await?;
    assert_eq!(
        (&s["addresses"], &s["policy"]["name"]),
        (&json!(7), &json!("Cameras")),
        "{s}"
    );
    assert_eq!(
        s["credentials"][0]["kind"], "snmp_v3",
        "the safer one is tried first"
    );
    assert!(s["next_at"].is_i64() && s["last_run"].is_null());
    let url = format!("{SCANS}/{}", s["id"]);

    for (more, field) in [
        (json!({"name": "ANNEX"}), "name"),
        (json!({"ranges": []}), "ranges"),
        (json!({"ranges": ["10.0.0.0/8"]}), "ranges"),
        (json!({"ranges": ["127.0.0.1"]}), "ranges"),
        (json!({"exclusions": ["here"]}), "exclusions"),
        (json!({"ranges": ["192.0.2.0/28"]}), "own_public"),
        (json!({"policy_id": 999}), "policy_id"),
        (json!({"credential_ids": [999]}), "credential_ids"),
        (json!({"folder_id": 999}), "folder_id"),
        (json!({"rate": 5000}), "rate"),
        (json!({"repeat": "daily"}), "at_time"),
        (json!({"repeat": "weekly", "at_time": "02:00"}), "weekday"),
        (json!({"repeat": "hours", "every_hours": 0}), "every_hours"),
    ] {
        let r = c.send("POST", SCANS, Some(scan("Another", &more))).await?;
        assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{more}: {}", r.body);
        assert!(
            r.body["error"]["fields"][field].is_string(),
            "{field}: {}",
            r.body
        );
    }
    // One's own addresses of the internet can be scanned.
    let own = json!({"ranges": ["192.0.2.0/28"], "own_public": true});
    let public = c.ok("POST", SCANS, Some(scan("Public", &own))).await?;
    c.ok("DELETE", &format!("{SCANS}/{}", public["id"]), None).await?;

    let in_use = c.send("DELETE", &format!("{POLICIES}/{}", p["id"]), None).await?;
    assert_eq!(in_use.status, StatusCode::CONFLICT, "{}", in_use.body);

    let s = c.ok("POST", &format!("{url}/run"), None).await?;
    assert_eq!(
        (&s["last_run"]["state"], &s["last_run"]["total"]),
        (&json!("waiting"), &json!(7))
    );
    assert_eq!(s["last_run"]["asked_by"], "noc");
    let twice = c.send("POST", &format!("{url}/run"), None).await?;
    assert_eq!(twice.status, StatusCode::CONFLICT);
    assert_eq!(
        c.ok("POST", &format!("{url}/stop"), None).await?["last_run"]["state"],
        "stopped"
    );
    let twice = c.send("POST", &format!("{url}/stop"), None).await?;
    assert_eq!(twice.status, StatusCode::CONFLICT);
    assert_eq!(
        c.ok("GET", &format!("{url}/runs"), None)
            .await?
            .as_array()
            .expect("it is there")
            .len(),
        1
    );

    let by_hand = scan("Annex offices", &json!({}));
    let s = c.ok("PUT", &url, Some(by_hand)).await?;
    assert_eq!(
        (&s["name"], &s["next_at"]),
        (&json!("Annex offices"), &Value::Null)
    );
    c.ok("DELETE", &url, None).await?;
    assert_eq!(
        c.send("PUT", &url, Some(scan("x", &json!({})))).await?.status,
        StatusCode::NOT_FOUND
    );
    c.ok("DELETE", &format!("{POLICIES}/{}", p["id"]), None).await?;
    let log = c.ok("GET", "/api/v2/audit?kind=organizing", None).await?;
    for action in [
        "scan.create",
        "scan.start",
        "scan.stop",
        "scan.update",
        "scan.delete",
        "detection_policy.delete",
    ] {
        assert!(log.to_string().contains(action), "{action}");
    }

    // Someone who only looks, or who has some sites.
    sqlx::query("UPDATE user_roles SET role_id = (SELECT id FROM roles WHERE name = 'Viewer')")
        .execute(db.store.pool())
        .await?;
    assert_eq!(c.send("GET", SCANS, None).await?.status, StatusCode::FORBIDDEN);
    assert_eq!(c.send("GET", POLICIES, None).await?.status, StatusCode::FORBIDDEN);
    assert_eq!(
        c.send("POST", &format!("{url}/run"), None).await?.status,
        StatusCode::FORBIDDEN
    );
    Ok(())
}

fn ip(last: u8) -> Ipv4Addr {
    Ipv4Addr::new(10, 20, 0, last)
}

/// A network that is made up.
#[derive(Default)]
struct Net {
    made: Made,
    devices: BTreeMap<u8, Serving>,
}

impl Net {
    /// A device that answers over SNMP to `community`.
    async fn device(&mut self, last: u8, recording: &str, community: &str) -> Result<Device> {
        let device = Device::from_text(recording)?;
        let s = serve(
            "127.0.0.1:0".parse()?,
            device.clone(),
            Access::community(community),
        )
        .await?;
        self.made.ports.insert((ip(last), 161), s.addr);
        self.made.pings.insert(ip(last));
        self.devices.insert(last, s);
        Ok(device)
    }

    async fn web(&mut self, last: u8, port: u16, pages: axum::Router) -> Result<()> {
        let l = TcpListener::bind("127.0.0.1:0").await?;
        self.made.ports.insert((ip(last), port), l.local_addr()?);
        tokio::spawn(async move { axum::serve(l, pages).await });
        Ok(())
    }

    /// Something that only says this.
    async fn says(&mut self, last: u8, port: u16, text: &'static str) -> Result<()> {
        let l = TcpListener::bind("127.0.0.1:0").await?;
        self.made.ports.insert((ip(last), port), l.local_addr()?);
        tokio::spawn(async move {
            while let Ok((mut s, _)) = l.accept().await {
                let _ = s.write_all(text.as_bytes()).await;
            }
        });
        Ok(())
    }

    /// Something that shows a certificate of its own for this name.
    async fn tls(&mut self, last: u8, port: u16, name: &str) -> Result<()> {
        let made = rcgen::generate_simple_self_signed(vec![name.to_owned()])?;
        let key = rustls::pki_types::PrivateKeyDer::try_from(made.signing_key.serialize_der())
            .map_err(anyhow::Error::msg)?;
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let config = rustls::ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()?
            .with_no_client_auth()
            .with_single_cert(vec![made.cert.der().clone()], key)?;
        let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(config));
        let l = TcpListener::bind("127.0.0.1:0").await?;
        self.made.ports.insert((ip(last), port), l.local_addr()?);
        tokio::spawn(async move {
            while let Ok((s, _)) = l.accept().await {
                let acceptor = acceptor.clone();
                tokio::spawn(async move { acceptor.accept(s).await.map(drop) });
            }
        });
        Ok(())
    }

    fn scanner(&self, c: &Client) -> Scanner {
        Scanner::new(
            c.state.store.clone(),
            c.state.settings.key_ring(),
            c.state.snmp.clone(),
            Some(self.made.clone()),
        )
    }
}

async fn found(db: &TestDb) -> Result<BTreeMap<String, Row>> {
    let mut conn = db.store.pool().acquire().await?;
    let all = store::found(&mut conn, &Which::default()).await?;
    Ok(all.into_iter().map(|r| (r.found.is.address.clone(), r)).collect())
}

/// Starts a scan, and lets it come to its end.
async fn run(c: &mut Client, net: &Net, id: &Value) -> Result<Value> {
    c.ok("POST", &format!("{SCANS}/{id}/run"), None).await?;
    net.scanner(c).round(1_800_000_000).await?;
    let all = c.ok("GET", &format!("{SCANS}/{id}/runs"), None).await?;
    assert_eq!(all[0]["state"], "done", "{all}");
    Ok(all[0].clone())
}

const SWITCH: &str = include_str!("../../sentinel-simdevice/devices/cisco.snmprec");
const UPS: &str = include_str!("../../sentinel-simdevice/devices/ups.snmprec");

fn names(r: &Row) -> Vec<&str> {
    let all = r.found.checks.as_array().into_iter().flatten();
    all.filter_map(|c| c["name"].as_str()).collect()
}

#[tokio::test]
async fn a_scan_finds_what_is_there() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let site = json!({"name": "HQ", "parent_id": 1, "site": {"networks": ["10.20.0.0/29"]}});
    let hq = c.ok("POST", "/api/v2/folders", Some(site)).await?["id"]
        .as_i64()
        .expect("it is there");
    let cred = |name: &str, folder: i64| json!({"name": name, "kind": "snmp_v2c", "community": name, "folders": [folder]});
    let here = c
        .ok("POST", "/api/v2/credentials", Some(cred("hq-ro", hq)))
        .await?["id"]
        .clone();
    let host = json!({"name": "dc-01", "folder_id": hq, "address": "10.20.0.3", "check": {"mode": "icmp"}});
    c.ok("POST", "/api/v2/hosts", Some(host)).await?;

    let mut net = Net::default();
    // A switch with an address in each of two networks.
    let switch = net.device(1, SWITCH, "hq-ro").await?;
    switch.set(
        "1.3.6.1.2.1.4.20.1.2.10.20.0.1",
        Cell::Fixed(sentinel_simdevice::Value::Integer(1)),
    )?;
    switch.set(
        "1.3.6.1.2.1.4.20.1.2.10.20.0.6",
        Cell::Fixed(sentinel_simdevice::Value::Integer(2)),
    )?;
    net.made.pings.insert(ip(6));
    net.made.names.insert(ip(1), "core-sw-01.example.org".to_owned());
    // A server that does not answer to a ping, with a page that wants a
    // sign-in, and one that leads elsewhere.
    net.says(2, 22, "SSH-2.0-OpenSSH_9.6 Ubuntu\r\n").await?;
    let page = || async { Html("<title>Intranet &amp; more</title>") };
    let pages = axum::Router::new()
        .route("/", get(|| async { Redirect::temporary("/start") }))
        .route("/start", get(page));
    net.web(2, 80, pages).await?;
    // A host already.
    net.made.pings.insert(ip(3));
    // Outside of the site, where the credential is not to go.
    let ups = net.device(9, UPS, "hq-ro").await?;
    let locked = axum::Router::new().route("/", get(|| async { StatusCode::UNAUTHORIZED }));
    net.web(9, 80, locked).await?;
    // Left out.
    net.made.pings.insert(ip(14));

    let more = json!({"credential_ids": [here], "exclusions": ["10.20.0.14"], "policy_id": 2});
    let id = c.ok("POST", SCANS, Some(scan("HQ", &more))).await?["id"].clone();
    let r = run(&mut c, &net, &id).await?;
    assert_eq!((&r["total"], &r["done"]), (&json!(13), &json!(13)));
    assert_eq!(
        (&r["answered"], &r["known"], &r["found"]),
        (&json!(4), &json!(1), &json!(3)),
        "{r}"
    );

    let all = found(&db).await?;
    assert_eq!(
        all.keys().collect::<Vec<_>>(),
        ["10.20.0.1", "10.20.0.2", "10.20.0.9"]
    );
    let sw = &all["10.20.0.1"];
    assert_eq!(
        sw.found.is.addresses.iter().collect::<Vec<_>>(),
        ["10.20.0.6"],
        "one device, one proposal"
    );
    assert_eq!(
        (sw.found.kind.as_str(), sw.found.folder_id),
        ("network", Some(hq))
    );
    assert_eq!(sw.found.facts["name"], "sim-cisco");
    assert_eq!(sw.found.dns.as_deref(), Some("core-sw-01.example.org"));
    assert_eq!(
        (sw.found.credential_id, &sw.found.via),
        (here.as_i64(), &vec!["ping".to_owned(), "snmp".to_owned()])
    );
    assert!(
        names(sw).starts_with(&["Ping", "SNMP answers", "Restarted"]),
        "{:?}",
        names(sw)
    );

    let server = &all["10.20.0.2"].found;
    assert_eq!(
        (server.via.as_slice(), server.services.as_slice()),
        (
            &["ports".to_owned()][..],
            &["http".to_owned(), "ssh".to_owned()][..]
        )
    );
    assert_eq!(
        (server.facts["ssh"].as_str(), server.facts["web"].as_str()),
        ("OpenSSH_9.6 Ubuntu", "Intranet & more")
    );
    assert_eq!(
        server.checks,
        json!([
            {"name": "Web page (HTTP)", "kind": "http", "params": {"url": "http://10.20.0.2/"}},
            {"name": "SSH", "kind": "tcp", "params": {"port": 22}},
        ])
    );

    // It was never asked: nobody may send it that community.
    let other = &all["10.20.0.9"].found;
    assert_eq!(
        (ups.requests(), other.profile.as_deref(), other.folder_id),
        (0, None, Some(1))
    );
    assert_eq!(
        other.checks[1],
        json!({"name": "Web page (HTTP)", "kind": "tcp", "params": {"port": 80}})
    );

    // Again: nothing is new, and what someone ignored stays so.
    sqlx::query(
        "UPDATE found_devices SET ignored_at = now(), ignored_by = 'noc' WHERE address = '10.20.0.1'",
    )
    .execute(db.store.pool())
    .await?;
    // It answers at its other address alone by now.
    net.made.pings.remove(&ip(1));
    let port = net.made.ports.remove(&(ip(1), 161)).expect("it is there");
    net.made.ports.insert((ip(6), 161), port);
    let r = run(&mut c, &net, &id).await?;
    assert_eq!((&r["answered"], &r["found"]), (&json!(3), &json!(0)));
    let all = found(&db).await?;
    assert_eq!(all.len(), 3);
    assert_eq!(all["10.20.0.1"].ignored_by, "noc");

    // One of them is a host under another address of its own.
    switch.set(
        "1.3.6.1.2.1.4.20.1.2.10.20.7.1",
        Cell::Fixed(sentinel_simdevice::Value::Integer(3)),
    )?;
    let host =
        json!({"name": "core-sw-01", "folder_id": hq, "address": "10.20.7.1", "check": {"mode": "icmp"}});
    c.ok("POST", "/api/v2/hosts", Some(host)).await?;
    let r = run(&mut c, &net, &id).await?;
    assert_eq!((&r["known"], &r["found"]), (&json!(2), &json!(0)), "{r}");
    assert_eq!(
        found(&db).await?.keys().collect::<Vec<_>>(),
        ["10.20.0.2", "10.20.0.9"]
    );
    Ok(())
}

#[tokio::test]
async fn a_run_goes_on_after_a_restart() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let mut net = Net::default();
    net.made
        .pings
        .extend([Ipv4Addr::new(10, 20, 0, 5), Ipv4Addr::new(10, 20, 1, 5)]);
    let more = json!({"ranges": ["10.20.0.0-10.20.1.255"]});
    let id = c.ok("POST", SCANS, Some(scan("HQ", &more))).await?["id"].clone();
    c.ok("POST", &format!("{SCANS}/{id}/run"), None).await?;
    // The server stopped after the first part.
    sqlx::query(
        "UPDATE scan_runs SET state = 'running', started_at = now(), position = 256, answered = 1, found = 1",
    )
    .execute(db.store.pool())
    .await?;
    // What it does was settled at the start.
    let less = scan("HQ", &json!({"ranges": ["10.20.0.0/30"]}));
    c.ok("PUT", &format!("{SCANS}/{id}"), Some(less)).await?;
    net.scanner(&c).round(1_800_000_000).await?;
    let r = c.ok("GET", &format!("{SCANS}/{id}/runs"), None).await?;
    assert_eq!(
        (&r[0]["state"], &r[0]["done"], &r[0]["found"]),
        (&json!("done"), &json!(512), &json!(2)),
        "{r}"
    );
    assert_eq!(found(&db).await?.keys().collect::<Vec<_>>(), ["10.20.1.5"]);

    // By itself, at its time. One that was missed by hours is left out.
    let nightly = scan(
        "HQ",
        &json!({"ranges": ["10.20.0.5"], "repeat": "daily", "at_time": "02:00"}),
    );
    let s = c.ok("PUT", &format!("{SCANS}/{id}"), Some(nightly)).await?;
    let due = s["next_at"].as_i64().expect("it is there");
    let runs = |r: &Value| r.as_array().map_or(0, Vec::len);
    net.scanner(&c).round(due - 1).await?;
    net.scanner(&c).round(due + 7200).await?;
    assert_eq!(runs(&c.ok("GET", &format!("{SCANS}/{id}/runs"), None).await?), 1);
    let s = c.ok("GET", SCANS, None).await?;
    assert_eq!(s[0]["next_at"], due + 86_400, "{s}");
    net.scanner(&c).round(due + 86_410).await?;
    let r = c.ok("GET", &format!("{SCANS}/{id}/runs"), None).await?;
    assert_eq!(
        (runs(&r), &r[0]["asked_by"], &r[0]["found"]),
        (2, &json!(""), &json!(1))
    );
    Ok(())
}

const INBOX: &str = "/api/v2/discovery/found";

#[tokio::test]
async fn from_neighbor_to_neighbor_within_the_ranges() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let cred = json!({"name": "ro", "kind": "snmp_v2c", "community": "ro", "folders": [1]});
    let ro = c.ok("POST", "/api/v2/credentials", Some(cred)).await?["id"].clone();
    let host =
        json!({"name": "core-sw-01", "folder_id": 1, "address": "10.20.0.1", "check": {"mode": "icmp"}});
    let core = c.ok("POST", "/api/v2/hosts", Some(host)).await?["id"].as_i64();
    // Our switch hears one device, and one that is out of bounds.
    for (key, address) in [("a", "10.20.0.2"), ("b", "10.99.0.2")] {
        sqlx::query(
            "INSERT INTO neighbors (host_id, protocol, kind, key, address, first_seen, last_seen)
             VALUES ($1, 'lldp', 'switch', $2, $3::TEXT::INET, now(), now())",
        )
        .bind(core)
        .bind(key)
        .bind(address)
        .execute(db.store.pool())
        .await?;
    }
    let mut net = Net::default();
    let next = net.device(2, SWITCH, "ro").await?;
    let mac = || Cell::Fixed(sentinel_simdevice::Value::from(&[2_u8, 0, 0, 0, 0, 9][..]));
    for known in ["10.20.0.1", "10.20.0.9", "10.99.0.3", "10.20.0.10"] {
        next.set(&format!("1.3.6.1.2.1.4.22.1.2.1.{known}"), mac())?;
    }
    // It answers, but no device knows it.
    net.made.pings.extend([ip(9), ip(12)]);
    for last in [2, 3] {
        net.made.pings.insert(Ipv4Addr::new(10, 99, 0, last));
    }
    let more = json!({"method": "neighbors", "credential_ids": [ro], "ranges": ["10.20.0.0/16"]});
    let id = c.ok("POST", SCANS, Some(scan("HQ", &more))).await?["id"].clone();
    let r = run(&mut c, &net, &id).await?;
    // .2, and from it .1 (a host), .9 and .10 (nobody there).
    assert_eq!(
        (&r["total"], &r["done"], &r["known"], &r["found"]),
        (&json!(4), &json!(4), &json!(1), &json!(2)),
        "{r}"
    );
    let all = found(&db).await?;
    let via: Vec<_> = all
        .iter()
        .map(|(a, r)| format!("{a} {}", r.found.via.join(" ")))
        .collect();
    assert_eq!(via, ["10.20.0.2 ping snmp lldp", "10.20.0.9 ping arp"]);
    Ok(())
}

/// A router is not found again at the address of each of its networks. An
/// address that two hosts say they have, or that is on a port that is down,
/// is nobody's.
#[tokio::test]
async fn a_routers_own_addresses_are_no_new_devices() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let mut net = Net::default();
    net.made.pings.extend((2..=5).map(ip));
    let id = c.ok("POST", SCANS, Some(scan("Nightly", &json!({})))).await?["id"].clone();
    run(&mut c, &net, &id).await?;
    let listed = async |c: &mut Client| -> Result<Vec<String>> {
        let all = c.ok("GET", INBOX, None).await?;
        let all = all.as_array().into_iter().flatten();
        let mut all: Vec<String> = all
            .map(|f| f["address"].as_str().unwrap_or("").to_owned())
            .collect();
        all.sort();
        Ok(all)
    };
    assert_eq!(listed(&mut c).await?.len(), 4);

    let mut hosts = Vec::new();
    for (name, address) in [("fw-hq-01", "10.30.0.1"), ("fw-annex-01", "10.30.0.2")] {
        let host = json!({"name": name, "folder_id": 1, "address": address, "check": {"mode": "icmp"}});
        let id = c.ok("POST", "/api/v2/hosts", Some(host)).await?["id"].as_i64();
        hosts.push(id.unwrap_or(0));
    }
    for (host, address, state) in [
        (hosts[0], "10.20.0.2/29", "up"),
        (hosts[0], "10.20.0.3/29", "up"),
        (hosts[1], "10.20.0.3/29", "up"),
        (hosts[1], "10.20.0.4/29", "down"),
    ] {
        sqlx::query(
            "WITH port AS (INSERT INTO interfaces (host_id, key, name, if_index, oper_status)
                 VALUES ($1, $2, $2, (SELECT count(*) + 1 FROM interfaces), $3) RETURNING id)
             INSERT INTO interface_addresses (host_id, address, interface_id, at)
             SELECT $1, $2::INET, id, now() FROM port",
        )
        .bind(host)
        .bind(address)
        .bind(state)
        .execute(db.store.pool())
        .await?;
    }
    assert_eq!(listed(&mut c).await?, ["10.20.0.3", "10.20.0.4", "10.20.0.5"]);
    let again = run(&mut c, &net, &id).await?;
    assert_eq!(again["known"], 1, "{again}");
    Ok(db.drop_db().await?)
}

#[tokio::test]
async fn found_devices_are_added_or_ignored() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let site = json!({"name": "HQ", "parent_id": 1, "site": {"networks": ["10.20.0.0/29"]}});
    let hq = c.ok("POST", "/api/v2/folders", Some(site)).await?["id"].clone();
    let cred = json!({"name": "ro", "kind": "snmp_v2c", "community": "ro", "folders": [1]});
    let ro = c.ok("POST", "/api/v2/credentials", Some(cred)).await?["id"].clone();
    let mut net = Net::default();
    let switch = net.device(1, SWITCH, "ro").await?;
    let one = || Cell::Fixed(sentinel_simdevice::Value::Integer(1));
    switch.set("1.3.6.1.2.1.4.20.1.2.10.20.0.1", one())?;
    switch.set("1.3.6.1.2.1.4.20.1.2.10.30.0.1", one())?;
    net.says(2, 22, "SSH-2.0-dropbear_2022.83\r\n").await?;
    net.made.names.insert(ip(2), "srv-01.example.org".to_owned());
    net.made.pings.extend([ip(9), ip(10)]);
    let more = json!({"credential_ids": [ro]});
    let id = c.ok("POST", SCANS, Some(scan("Nightly", &more))).await?["id"].clone();
    run(&mut c, &net, &id).await?;

    let all = c.ok("GET", INBOX, None).await?;
    let by = |all: &Value, a: &str| {
        let list = all.as_array().into_iter().flatten();
        list.into_iter()
            .find(|f| f["address"] == a)
            .cloned()
            .unwrap_or_default()
    };
    let (sw, srv) = (by(&all, "10.20.0.1"), by(&all, "10.20.0.2"));
    assert_eq!(
        (&sw["name"], &sw["kind"]),
        (&json!("sim-cisco"), &json!("network")),
        "{sw}"
    );
    assert_eq!(
        (&sw["folder"]["name"], &sw["scan"]["name"]),
        (&json!("HQ"), &json!("Nightly"))
    );
    assert_eq!(sw["checks"][1]["name"], "SNMP answers");
    assert_eq!(
        (&srv["name"], &srv["ssh"]),
        (&json!("srv-01"), &json!("dropbear_2022.83")),
        "{srv}"
    );
    assert_eq!(srv["services"], json!(["SSH"]));
    let quiet = by(&all, "10.20.0.9");
    assert_eq!(
        (&quiet["name"], &quiet["folder"]["id"]),
        (&json!("10.20.0.9"), &json!(1))
    );

    // What was chosen for a host is part of adding it: all of it or nothing.
    let groups = c.ok("GET", "/api/v2/tags/groups", None).await?;
    let role = groups
        .as_array()
        .into_iter()
        .flatten()
        .find(|g| g["built_in"] == "role")
        .cloned()
        .unwrap_or_default();
    let core = json!({"name": "core-sw-01", "folder_id": hq, "address": "10.20.0.6"});
    let core = c.ok("POST", "/api/v2/hosts", Some(core)).await?["id"].clone();
    let tag = json!({"group_id": role["id"], "choice_id": role["choices"][0]["id"]});
    for (part, says) in [
        (
            json!({"settings": {"check.interval_seconds": 1}}),
            "check.interval",
        ),
        (json!({"settings": {"no.such": 1}}), "no.such"),
        (
            json!({"tags": [{"group_id": role["id"], "choice_id": 0}]}),
            "choice",
        ),
        (json!({"labels": {"bad key": "x"}}), "key"),
        (json!({"parents": [999]}), "not found"),
    ] {
        let mut one = part;
        one["id"] = sw["id"].clone();
        let r = c
            .ok("POST", &format!("{INBOX}/add"), Some(json!({"devices": [one]})))
            .await?;
        assert_eq!(r["added"], json!([]), "{r}");
        let why = r["failed"][0]["error"].as_str().unwrap_or_default();
        assert!(why.to_lowercase().contains(says), "{says}: {r}");
    }

    // Added with what was proposed, with more, or with less.
    let wish = json!({"devices": [
        {"id": sw["id"], "tags": [tag], "labels": {"rack": "A1"},
         "settings": {"check.interval_seconds": 300}, "parents": [core]},
        {"id": srv["id"], "name": "backup-01", "folder_id": 1},
        {"id": quiet["id"], "name": "sim-cisco"},
        {"id": 999},
    ]});
    let r = c.ok("POST", &format!("{INBOX}/add"), Some(wish)).await?;
    assert_eq!(r["added"].as_array().map(Vec::len), Some(2), "{r}");
    assert_eq!(r["failed"][0]["id"], quiet["id"]);
    assert!(
        r["failed"][0]["error"]
            .as_str()
            .is_some_and(|e| e.contains("name")),
        "{r}"
    );
    let read = |id: &Value| format!("/api/v2/hosts/{id}");
    let (sw, srv) = (&r["added"][0]["host"]["id"], &r["added"][1]["host"]["id"]);
    let h = c.ok("GET", &read(sw), None).await?;
    assert_eq!(
        (&h["folder_id"], &h["kind"], &h["addresses"]),
        (&hq, &json!("network"), &json!(["10.30.0.1"]))
    );
    let s = c.ok("GET", &format!("{}/services", read(sw)), None).await?;
    assert!(s.to_string().contains("Restarted"), "{s}");
    let has = |list: &Value, key: &str, value: &Value| {
        let mut all = list.as_array().into_iter().flatten();
        all.any(|x| x[key] == *value)
    };
    let of = |what: &str| format!("{}/{what}", read(sw));
    let t = c.ok("GET", &of("tags"), None).await?;
    assert!(has(&t, "choice_id", &role["choices"][0]["id"]), "{t}");
    let l = c.ok("GET", &of("labels"), None).await?;
    assert!(has(&l, "value", &json!("A1")), "{l}");
    let set = c.ok("GET", &of("settings"), None).await?;
    let every = set
        .as_array()
        .into_iter()
        .flatten()
        .find(|x| x["key"] == "check.interval_seconds")
        .cloned()
        .unwrap_or_default();
    assert_eq!(
        (&every["value"], &every["set_here"]),
        (&json!(300), &json!(true)),
        "{set}"
    );
    let near = c.ok("GET", &of("relatives"), None).await?;
    assert_eq!(near["parents"][0]["id"], core, "{near}");
    let h = c.ok("GET", &read(srv), None).await?;
    assert_eq!(
        (&h["name"], &h["check_mode"], &h["check_port"]),
        (&json!("backup-01"), &json!("tcp"), &json!(22)),
        "{h}"
    );
    assert_eq!(h["dns_name"], "srv-01.example.org");

    // Ignored, with a reason, and it stays so.
    let why = json!({"ids": [quiet["id"], 999], "why": " Test bench "});
    assert_eq!(
        c.ok("POST", &format!("{INBOX}/ignore"), Some(why)).await?["changed"],
        1
    );
    run(&mut c, &net, &id).await?;
    let left = c.ok("GET", INBOX, None).await?;
    assert_eq!(left.as_array().map(Vec::len), Some(1), "{left}");
    let gone = c.ok("GET", &format!("{INBOX}?ignored=true"), None).await?;
    let is = &gone[0]["ignored"];
    assert_eq!((&is["by"], &is["why"]), (&json!("noc"), &json!("Test bench")));
    let back = json!({"ids": [quiet["id"]]});
    assert_eq!(
        c.ok("POST", &format!("{INBOX}/restore"), Some(back)).await?["changed"],
        1
    );

    // Taken off the list, it is back after the next scan. An ignored one stays ignored.
    let remove = format!("{INBOX}/remove");
    let ids = json!({"ids": [quiet["id"], 999]});
    assert_eq!(c.ok("POST", &remove, Some(ids)).await?["changed"], 1);
    let left = c.ok("GET", INBOX, None).await?;
    assert_eq!(by(&left, "10.20.0.9"), Value::Null, "{left}");
    run(&mut c, &net, &id).await?;
    let left = c.ok("GET", INBOX, None).await?;
    let quiet = by(&left, "10.20.0.9");
    assert!(quiet["id"].is_i64(), "{left}");
    let ids = json!({"ids": [quiet["id"]]});
    c.ok("POST", &format!("{INBOX}/ignore"), Some(ids.clone()))
        .await?;
    assert_eq!(c.ok("POST", &remove, Some(ids.clone())).await?["changed"], 0);
    let ignored = c.ok("GET", &format!("{INBOX}?ignored=true"), None).await?;
    assert_eq!(ignored[0]["id"], quiet["id"], "{ignored}");
    c.ok("POST", &format!("{INBOX}/restore"), Some(ids)).await?;

    // Who has HQ alone sees and adds nothing elsewhere.
    sqlx::query("DELETE FROM found_devices WHERE address = '10.20.0.10'")
        .execute(db.store.pool())
        .await?;
    let none = json!({"devices": []});
    assert_eq!(
        c.send("POST", &format!("{INBOX}/add"), Some(none)).await?.status,
        StatusCode::BAD_REQUEST
    );
    sqlx::query(
        "WITH r AS (INSERT INTO roles (name) VALUES ('Site admin') RETURNING id),
              g AS (INSERT INTO role_grants (role_id, permissions, everywhere)
                    SELECT id, '{inventory.edit}', true FROM r)
         UPDATE user_roles SET role_id = (SELECT id FROM r)",
    )
    .execute(db.store.pool())
    .await?;
    sqlx::query("INSERT INTO user_scopes (user_id, folder_id) SELECT id, $1 FROM users")
        .bind(hq.as_i64())
        .execute(db.store.pool())
        .await?;
    assert_eq!(c.ok("GET", INBOX, None).await?, json!([]));
    let wish = json!({"devices": [{"id": quiet["id"], "folder_id": hq}]});
    let r = c.ok("POST", &format!("{INBOX}/add"), Some(wish)).await?;
    assert_eq!(r["added"], json!([]), "{r}");
    assert_eq!(c.send("GET", SCANS, None).await?.status, StatusCode::FORBIDDEN);
    Ok(())
}

#[tokio::test]
async fn several_hosts_from_a_list() -> Result<()> {
    const SEVERAL: &str = "/api/v2/hosts/several";
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let site = json!({"name": "HQ", "parent_id": 1, "site": {"networks": ["10.20.0.0/24"]}});
    let hq = c.ok("POST", "/api/v2/folders", Some(site)).await?["id"].clone();
    let site = json!({"name": "Annex", "parent_id": 1, "site": {"networks": []}});
    let annex = c.ok("POST", "/api/v2/folders", Some(site)).await?["id"].clone();
    let old = json!({"name": "core-sw-01", "address": "10.20.0.1", "folder_id": annex});
    let old = c.ok("POST", "/api/v2/hosts", Some(old)).await?["id"].clone();

    // Read: where each goes, and what is there already.
    let text = "name,address,site,labels\nsw-9,10.20.0.1,,\nCORE-SW-01,10.20.0.7,annex,role:core\n\
                ,10.20.0.8,All hosts / HQ,\nx,10.20.0.9,Nowhere,\nsrv-01,srv-01.example.org,,";
    let all = c
        .ok("POST", &format!("{SEVERAL}/read"), Some(json!({"text": text})))
        .await?;
    assert_eq!(
        (&all[0]["host"]["id"], &all[0]["folder"]["id"]),
        (&old, &hq),
        "{all}"
    );
    assert_eq!(
        (&all[1]["host"]["id"], &all[1]["folder"]["id"], &all[1]["labels"]),
        (&old, &annex, &json!({"role": "core"}))
    );
    assert_eq!(all[3]["error"], "There is no site or folder Nowhere.");
    assert_eq!(
        (&all[4]["dns_name"], &all[4]["folder"], &all[4]["host"]),
        (&json!("srv-01.example.org"), &Value::Null, &Value::Null)
    );
    let empty = c
        .send("POST", &format!("{SEVERAL}/read"), Some(json!({"text": " "})))
        .await?;
    assert_eq!(empty.status, StatusCode::UNPROCESSABLE_ENTITY);

    // Look: a name that leads nowhere, and what cannot be tried.
    let ask = json!({"address": "nope.invalid", "folder_id": 1});
    let r = c.ok("POST", &format!("{SEVERAL}/look"), Some(ask)).await?;
    assert_eq!(r["result"], "unknown", "{r}");
    for wrong in [
        json!({"address": "10.20.0.1 x", "folder_id": 1}),
        json!({"address": "nope.invalid", "folder_id": 1, "credential_ids": [99]}),
        json!({"address": "nope.invalid", "folder_id": 1, "policy_id": 99}),
    ] {
        let r = c.send("POST", &format!("{SEVERAL}/look"), Some(wrong)).await?;
        assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    }
    // Whom somebody looked at is in the audit log: it can send credentials.
    let ask = json!({"address": "127.0.0.1", "folder_id": 1});
    c.ok("POST", &format!("{SEVERAL}/look"), Some(ask)).await?;
    let to: String =
        sqlx::query_scalar("SELECT detail->>'to' FROM audit_log WHERE action = 'credential.detect'")
            .fetch_one(db.store.pool())
            .await?;
    assert_eq!(to, "127.0.0.1");

    // A dry run says what would happen and keeps nothing.
    let ping = json!([{"name": "Ping", "kind": "icmp", "params": {}}]);
    let host = |name: &str, last: u8, folder: &Value| {
        json!({"name": name, "address": format!("10.20.0.{last}"), "folder_id": folder,
               "services": ping, "labels": {"rack": "B2"}})
    };
    let mut hosts = vec![
        host("a", 11, &hq),
        host("A", 12, &hq),
        host("core-sw-01", 13, &hq),
        host("d", 14, &json!(99)),
    ];
    hosts.extend([host("e", 15, &hq), host("f", 16, &hq)]);
    hosts[4]["labels"] = json!({"not a key": "x"});
    // Sentinel adds the check of whether SNMP answers under this name.
    let cpu = json!({"part": "health", "metric": "cpu", "instance": ""});
    hosts[5]["services"] = json!([{"name": "SNMP answers", "kind": "snmp", "params": cpu}]);
    let add = |dry: bool| json!({"dry_run": dry, "hosts": hosts});
    let count = "SELECT count(*) FROM hosts";
    for dry in [true, false] {
        let r = c.ok("POST", &format!("{SEVERAL}/add"), Some(add(dry))).await?;
        assert_eq!(
            (&r[0]["services"], &r[0]["error"], r[0]["host"].is_null()),
            (&json!(1), &Value::Null, dry),
            "{r}"
        );
        for n in 1..6 {
            assert!(r[n]["error"].is_string() && r[n]["host"].is_null(), "{n}: {r}");
        }
        let n: i64 = sqlx::query_scalar(count).fetch_one(db.store.pool()).await?;
        assert_eq!(n, if dry { 1 } else { 2 });
        if !dry {
            let labels = c
                .ok(
                    "GET",
                    &format!("/api/v2/hosts/{}/labels", r[0]["host"]["id"]),
                    None,
                )
                .await?;
            assert_eq!(labels[0]["value"], "B2", "{labels}");
        }
    }
    let audit: i64 = sqlx::query_scalar("SELECT count(*) FROM audit_log WHERE action LIKE 'labels.%'")
        .fetch_one(db.store.pool())
        .await?;
    assert_eq!(audit, 1);

    sqlx::query("UPDATE user_roles SET role_id = (SELECT id FROM roles WHERE name = 'Viewer')")
        .execute(db.store.pool())
        .await?;
    for (path, body) in [
        ("read", json!({"text": "x"})),
        ("look", json!({"address": "nope.invalid", "folder_id": 1})),
        ("add", add(true)),
    ] {
        let r = c.send("POST", &format!("{SEVERAL}/{path}"), Some(body)).await?;
        assert_eq!(r.status, StatusCode::FORBIDDEN);
    }
    Ok(())
}

#[tokio::test]
async fn one_device_that_a_person_asks_about() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let cred = json!({"name": "ro", "kind": "snmp_v2c", "community": "ro", "folders": [1]});
    let ro = c.ok("POST", "/api/v2/credentials", Some(cred)).await?["id"]
        .as_i64()
        .unwrap_or_default();
    let mut net = Net::default();
    let device = net.device(1, UPS, "ro").await?;
    // It answers over SNMP and to nothing else.
    net.made.pings.clear();
    let task = Task {
        look_for: vec!["snmp".to_owned()],
        watch: vec!["snmp".to_owned()],
        nearby: false,
    };
    let scanner = net.scanner(&c);
    let ups = scanner.one(ip(1), 1, &[ro], &task).await?.expect("a UPS");
    assert_eq!((ups.kind.as_str(), ups.via), ("ups", vec!["snmp".to_owned()]));
    assert_eq!(scanner.one(ip(1), 1, &[], &task).await?, None);
    assert_eq!(scanner.one(ip(2), 1, &[ro], &task).await?, None);
    // With nothing to read it is there still, and it says why.
    device.quirks(|q| q.refuse.clear());
    device.change(|tree| tree.clear());
    let bare = scanner.one(ip(1), 1, &[ro], &task).await?.expect("something");
    assert_eq!((bare.credential_id, bare.profile), (None, None));
    assert_eq!((bare.services, bare.checks), (Vec::new(), json!([])));
    assert!(bare.facts["snmp"].starts_with("The device answers, but gives no data."));
    Ok(())
}

const RULES: &str = "/api/v2/discovery/auto-add";

#[tokio::test]
async fn rules_add_what_they_match() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let annex = json!({"name": "Annex", "parent_id": 1});
    let annex = c.ok("POST", "/api/v2/folders", Some(annex)).await?["id"].clone();
    let cred = json!({"name": "ro", "kind": "snmp_v2c", "community": "ro", "folders": [1]});
    let ro = c.ok("POST", "/api/v2/credentials", Some(cred)).await?["id"].clone();
    let me = c.ok("GET", "/api/v2/auth/me", None).await?["user"]["id"].clone();
    let mut net = Net::default();
    net.device(1, SWITCH, "ro").await?;
    net.made.pings.extend([ip(2), ip(3), ip(4), ip(5)]);
    for n in 2..=4 {
        net.made.names.insert(ip(n), format!("cam-{n:02}.example.org"));
    }
    let id = c
        .ok(
            "POST",
            SCANS,
            Some(scan("Nightly", &json!({"credential_ids": [ro]}))),
        )
        .await?["id"]
        .clone();
    run(&mut c, &net, &id).await?;

    // What is wrong with one is said beside it, and nothing is matched by
    // one that asks for nothing.
    let rule = |more: Value| {
        let mut all = json!({"name": "Cameras", "enabled": true, "name_like": "cam-*", "daily_limit": 2});
        if let (Some(a), Some(m)) = (all.as_object_mut(), more.as_object()) {
            a.extend(m.clone());
        }
        all
    };
    for (more, field) in [
        (json!({"name": " "}), "name"),
        (json!({"name_like": ""}), "ranges"),
        (json!({"name_like": "**"}), "name_like"),
        (json!({"ranges": ["10.0.0.0/8"]}), "ranges"),
        (json!({"folder_id": 999}), "folder_id"),
        (json!({"daily_limit": 0}), "daily_limit"),
        (json!({"tell": 999}), "tell"),
        (json!({"tell": me}), "tell"),
    ] {
        let r = c.send("POST", RULES, Some(rule(more.clone()))).await?;
        assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{more}: {}", r.body);
        assert!(
            r.body["error"]["fields"][field].is_string(),
            "{field}: {}",
            r.body
        );
    }
    let r = c
        .ok("POST", &format!("{RULES}/matches"), Some(rule(json!({}))))
        .await?;
    assert_eq!(r.as_array().map(Vec::len), Some(3), "{r}");
    sqlx::query("UPDATE users SET email = 'noc@example.org'")
        .execute(db.store.pool())
        .await?;
    let cams = c
        .ok("POST", RULES, Some(rule(json!({"tell": me, "folder_id": annex}))))
        .await?;
    assert_eq!(
        (&cams["added"], &cams["folder"]["name"]),
        (&json!(0), &json!("Annex"))
    );
    let twice = c.send("POST", RULES, Some(rule(json!({})))).await?;
    assert_eq!(twice.status, StatusCode::UNPROCESSABLE_ENTITY);
    let cisco = json!({"name": "Switches", "name_like": "", "maker": "cisco", "ranges": ["10.20.0.0/28"]});
    let cisco = c.ok("POST", RULES, Some(rule(cisco))).await?;
    let off = json!({"name": "All", "name_like": "", "ranges": ["10.20.0.0/28"], "enabled": false});
    c.ok("POST", RULES, Some(rule(off))).await?;

    // The next scan adds them, up to the limit.
    let (mailer, outbox) = sentinel_server::mail::Mailer::capture();
    c.ok("POST", &format!("{SCANS}/{id}/run"), None).await?;
    let scanner = net.scanner(&c).telling(c.state.settings.clone(), mailer);
    scanner.round(1_800_000_000).await?;
    let list = c.ok("GET", "/api/v2/discovery/added", None).await?;
    assert_eq!(list.as_array().map(Vec::len), Some(3), "{list}");
    let host = |name: &str| {
        let all = list.as_array().into_iter().flatten();
        all.into_iter()
            .find(|a| a["host"] == name)
            .cloned()
            .unwrap_or_default()
    };
    assert_eq!(host("sim-cisco")["rule"], "Switches", "{list}");
    let cam = host("cam-02");
    let h = c
        .ok("GET", &format!("/api/v2/hosts/{}", cam["host_id"]), None)
        .await?;
    assert_eq!((&h["folder_id"], &h["address"]), (&annex, &json!("10.20.0.2")));
    let s = c
        .ok(
            "GET",
            &format!("/api/v2/hosts/{}/services", host("sim-cisco")["host_id"]),
            None,
        )
        .await?;
    assert!(s.to_string().contains("Restarted"), "{s}");
    let left = c.ok("GET", INBOX, None).await?;
    let by = |a: &str| {
        let all = left.as_array().into_iter().flatten();
        all.into_iter()
            .find(|f| f["address"] == a)
            .cloned()
            .unwrap_or_default()
    };
    assert_eq!(left.as_array().map(Vec::len), Some(2), "{left}");
    assert!(
        by("10.20.0.4")["not_added"]
            .as_str()
            .is_some_and(|w| w.contains("limit of 2")),
        "{left}"
    );
    assert!(by("10.20.0.5")["not_added"].is_null(), "no rule matches it");
    {
        let sent = outbox.lock().expect("a list");
        assert_eq!(sent.len(), 1, "only who asked for it");
        assert_eq!(sent[0].to, "noc@example.org");
        assert!(sent[0].body.contains("cam-03 (10.20.0.3)"), "{}", sent[0].body);
    }
    let log = c.ok("GET", "/api/v2/audit?kind=hosts", None).await?;
    assert!(log.to_string().contains("rule “Cameras”"), "{log}");

    // What someone deletes does not come back by itself, and what someone
    // ignores is not added.
    c.ok("DELETE", &format!("/api/v2/hosts/{}", cam["host_id"]), None)
        .await?;
    let why = json!({"ids": [by("10.20.0.4")["id"]], "why": ""});
    c.ok("POST", &format!("{INBOX}/ignore"), Some(why)).await?;
    let url = format!("{RULES}/{}", cams["id"]);
    let more = c
        .ok("PUT", &url, Some(rule(json!({"daily_limit": 50, "tell": null}))))
        .await?;
    assert_eq!((&more["added"], &more["tell"]), (&json!(2), &Value::Null));
    run(&mut c, &net, &id).await?;
    let left = c.ok("GET", INBOX, None).await?;
    let back = left
        .as_array()
        .into_iter()
        .flatten()
        .find(|f| f["address"] == "10.20.0.2");
    assert!(
        back.is_some_and(|f| f["not_added"].as_str().is_some_and(|w| w.contains("deleted"))),
        "{left}"
    );
    let list = c.ok("GET", "/api/v2/discovery/added", None).await?;
    assert_eq!(list.as_array().map(Vec::len), Some(3), "{list}");

    for r in [&cams, &cisco] {
        c.ok("DELETE", &format!("{RULES}/{}", r["id"]), None).await?;
    }
    assert_eq!(c.ok("GET", RULES, None).await?.as_array().map(Vec::len), Some(1));
    let log = c.ok("GET", "/api/v2/audit?kind=organizing", None).await?;
    assert!(log.to_string().contains("auto_add_rule.delete"));
    sqlx::query("UPDATE user_roles SET role_id = (SELECT id FROM roles WHERE name = 'Viewer')")
        .execute(db.store.pool())
        .await?;
    assert_eq!(c.send("GET", RULES, None).await?.status, StatusCode::FORBIDDEN);
    Ok(())
}

const CERTIFICATES: &str = "/api/v2/discovery/certificates";

#[tokio::test]
async fn certificates_of_devices_and_hosts() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let host =
        json!({"name": "web-01", "folder_id": 1, "address": "10.20.0.1", "dns_name": "web-01.example.org"});
    let host = c.ok("POST", "/api/v2/hosts", Some(host)).await?["id"].clone();
    let mut net = Net::default();
    net.made.pings.extend([ip(1), ip(2), ip(3)]);
    net.tls(1, 443, "web-01.example.org").await?;
    net.tls(1, 8443, "other.example.org").await?;
    net.tls(2, 443, "printer.example.org").await?;
    // It answers there, but does not speak TLS.
    net.says(3, 443, "hello\n").await?;

    // Only a scan that is asked to looks for them.
    let plain = c.ok("POST", SCANS, Some(scan("Plain", &json!({})))).await?["id"].clone();
    run(&mut c, &net, &plain).await?;
    assert_eq!(c.ok("GET", CERTIFICATES, None).await?, json!([]));
    let s = c
        .ok(
            "POST",
            SCANS,
            Some(scan("Certificates", &json!({"certificates": true}))),
        )
        .await?;
    assert_eq!(s["certificates"], true);
    for _ in 0..2 {
        run(&mut c, &net, &s["id"]).await?;
    }
    let all = c.ok("GET", CERTIFICATES, None).await?;
    assert_eq!(all.as_array().map(Vec::len), Some(3), "{all}");
    let of = |all: &Value, a: &str, port: i64| {
        let list = all.as_array().into_iter().flatten();
        list.into_iter()
            .find(|x| x["address"] == a && x["port"] == port)
            .cloned()
            .unwrap_or_default()
    };
    let (web, other, printer) = (
        of(&all, "10.20.0.1", 443),
        of(&all, "10.20.0.1", 8443),
        of(&all, "10.20.0.2", 443),
    );
    assert_eq!(
        (&web["host"]["name"], &web["name"], &web["watched"]),
        (&json!("web-01"), &json!("web-01.example.org"), &json!(false)),
        "{web}"
    );
    assert_eq!(web["names"], json!(["web-01.example.org"]));
    assert!(web["problem"].is_string(), "it signed itself: {web}");
    assert!(printer["host"].is_null());

    let wish = json!({"ids": [web["id"], other["id"], printer["id"], 999]});
    let url = format!("{CERTIFICATES}/watch");
    let r = c.ok("POST", &url, Some(wish.clone())).await?;
    assert_eq!(
        (&r["added"], r["failed"].as_array().map(Vec::len)),
        (&json!(2), Some(2)),
        "{r}"
    );
    let r = c.ok("POST", &url, Some(wish)).await?;
    assert_eq!(r["added"], 0, "not twice: {r}");
    let services = c
        .ok("GET", &format!("/api/v2/hosts/{host}/services"), None)
        .await?;
    let made = services
        .as_array()
        .into_iter()
        .flatten()
        .find(|s| s["name"] == "Certificate (port 8443)");
    let params = &made.expect("it is there")["params"];
    assert_eq!(
        (&params["port"], &params["check_chain"]),
        (&json!(8443), &json!(false))
    );
    let all = c.ok("GET", CERTIFICATES, None).await?;
    assert_eq!(of(&all, "10.20.0.1", 8443)["watched"], true);

    sqlx::query("UPDATE user_roles SET role_id = (SELECT id FROM roles WHERE name = 'Viewer')")
        .execute(db.store.pool())
        .await?;
    assert_eq!(
        c.send("GET", CERTIFICATES, None).await?.status,
        StatusCode::FORBIDDEN
    );
    Ok(())
}
