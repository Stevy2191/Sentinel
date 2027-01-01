//! Hypervisors (phase 5, section G), against a test database (they skip
//! without one; see `scripts/test-db.sh`) and a made-up Proxmox cluster
//! (`sentinel-virt/made-up`) with two nodes that answer over TLS.

use std::collections::{BTreeMap, BTreeSet};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use anyhow::{Context, Result};
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{HeaderMap, Request, StatusCode, Uri, header};
use http_body_util::BodyExt;
use secrecy::SecretString;
use sentinel_server::accounts::breach::BreachChecker;
use sentinel_server::accounts::password::Hasher;
use sentinel_server::accounts::{Accounts, NewAccount};
use sentinel_server::api::security::default_trusted_proxies;
use sentinel_server::ingest::{Ingest, IngestConfig, Verdict};
use sentinel_server::scheduler::{
    CheckSpec, CollectFuture, Collected, Collector, ProbeKind, Probes, Scheduler, SchedulerConfig,
};
use sentinel_server::secrets::{KeyRing, SecretKey};
use sentinel_server::settings::Settings;
use sentinel_server::virt::VirtCollector;
use sentinel_server::{AppState, app};
use sentinel_state::ServiceState;
use sentinel_store::audit::{Actor, Origin};
use sentinel_store::testing::TestDb;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::net::{TcpListener, TcpStream};
use tokio_rustls::TlsAcceptor;
use tokio_rustls::rustls::ServerConfig;
use tokio_rustls::server::TlsStream;
use tower::ServiceExt;

const PASSWORD: &str = "correct horse battery staple";
const ID: &str = "sentinel@pve!monitoring";
const SECRET: &str = "0f0e0d0c-test-only";
const LIMIT: Duration = Duration::from_secs(20);

macro_rules! made_up {
    ($name:literal) => {
        include_str!(concat!("../../sentinel-virt/made-up/", $name, ".json"))
    };
}

/// A listener that speaks TLS, until it is switched off.
struct Tls {
    tcp: TcpListener,
    tls: TlsAcceptor,
    on: Arc<AtomicBool>,
}

impl axum::serve::Listener for Tls {
    type Io = TlsStream<TcpStream>;
    type Addr = SocketAddr;

    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        loop {
            let Ok((tcp, from)) = self.tcp.accept().await else {
                continue;
            };
            if !self.on.load(Ordering::Relaxed) {
                continue;
            }
            if let Ok(tls) = self.tls.accept(tcp).await {
                return (tls, from);
            }
        }
    }

    fn local_addr(&self) -> std::io::Result<Self::Addr> {
        self.tcp.local_addr()
    }
}

/// A certificate that nobody vouches for, and its fingerprint.
fn certificate(name: &str) -> Result<(TlsAcceptor, String)> {
    let made = rcgen::generate_simple_self_signed([name.to_owned()])?;
    let print: Vec<String> = Sha256::digest(made.cert.der())
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect();
    let key = tokio_rustls::rustls::pki_types::PrivateKeyDer::Pkcs8(made.signing_key.serialize_der().into());
    let provider = Arc::new(tokio_rustls::rustls::crypto::aws_lc_rs::default_provider());
    let config = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()?
        .with_no_client_auth()
        .with_single_cert(vec![made.cert.der().clone()], key)?;
    Ok((TlsAcceptor::from(Arc::new(config)), print.join(":")))
}

/// What the cluster says, by path; `None` is an error 501.
type Says = Arc<Mutex<BTreeMap<String, Value>>>;

/// A cluster of two nodes, at 127.0.0.1 and 127.0.0.2.
#[derive(Clone)]
struct Pve {
    says: Says,
    /// Whether the first node answers.
    first: Arc<AtomicBool>,
    /// Paths that were asked with a token, right or wrong.
    asked: Arc<Mutex<Vec<String>>>,
    url: String,
    print: String,
}

impl Pve {
    async fn new() -> Result<Self> {
        let one = TcpListener::bind("127.0.0.1:0").await?;
        let port = one.local_addr()?.port();
        let two = TcpListener::bind(("127.0.0.2", port)).await?;
        let ((tls_one, print), (tls_two, print_two)) = (certificate("pve-01")?, certificate("pve-02")?);
        let first = Arc::new(AtomicBool::new(true));
        let pve = Self {
            says: Arc::default(),
            first: first.clone(),
            asked: Arc::default(),
            url: format!("https://127.0.0.1:{port}"),
            print,
        };
        let now = jiff::Timestamp::now().as_second();
        let status = made_up!("status")
            .replace("10.20.0.11", "127.0.0.1")
            .replace("10.20.0.12", "127.0.0.2");
        for (path, text) in [
            ("version", made_up!("version")),
            ("access/permissions", made_up!("permissions")),
            ("cluster/resources", made_up!("resources")),
            ("cluster/status", &status),
            ("cluster/ha/status/current", made_up!("ha")),
            ("cluster/backup-info/not-backed-up", made_up!("not-backed-up")),
            ("nodes/pve-01/version", made_up!("version")),
            ("nodes/pve-02/version", made_up!("version")),
            ("nodes/pve-01/disks/zfs", made_up!("zfs")),
            ("nodes/pve-02/disks/zfs", made_up!("zfs")),
            ("nodes/pve-01/tasks/UPID:1/log", made_up!("log")),
            ("nodes/pve-01/qemu/101/config", made_up!("config-101")),
            ("nodes/pve-01/qemu/102/config", made_up!("config-102")),
            ("nodes/pve-02/qemu/103/config", made_up!("config-103")),
            ("nodes/pve-02/qemu/104/config", made_up!("config-104")),
            ("nodes/pve-02/lxc/201/config", made_up!("config-201")),
            ("nodes/pve-02/lxc/201/interfaces", made_up!("interfaces-201")),
            (
                "nodes/pve-01/qemu/101/agent/network-get-interfaces",
                made_up!("agent-101"),
            ),
            (
                "nodes/pve-01/qemu/102/agent/network-get-interfaces",
                made_up!("agent-102"),
            ),
        ] {
            let all: Value = serde_json::from_str(text)?;
            pve.say(path, all["data"].clone());
        }
        pve.say(
            "nodes/pve-01/certificates/info",
            json!([{"filename": "pve-ssl.pem", "fingerprint": pve.print}]),
        );
        pve.say(
            "nodes/pve-02/certificates/info",
            json!([{"filename": "pve-ssl.pem", "fingerprint": print_two}]),
        );
        pve.say("nodes/pve-02/tasks", json!([]));
        pve.say("nodes/pve-01/tasks", json!([
            {"upid": "UPID:1", "type": "vzdump", "starttime": now - 7300, "endtime": now - 7200, "user": "root@pam"},
        ]));
        for (tcp, tls, on) in [
            (one, tls_one, first),
            (two, tls_two, Arc::new(AtomicBool::new(true))),
        ] {
            let me = pve.clone();
            let answers = axum::Router::new().fallback(move |uri: Uri, headers: HeaderMap| {
                let me = me.clone();
                async move { me.answer(&uri, &headers) }
            });
            tokio::spawn(async move { axum::serve(Tls { tcp, tls, on }, answers).await });
        }
        Ok(pve)
    }

    fn say(&self, path: &str, what: Value) {
        let mut says = self.says.lock().unwrap_or_else(PoisonError::into_inner);
        says.insert(path.to_owned(), what);
    }

    /// Changes what it says of everything, a node or a machine for example.
    fn change(&self, of: &str, with: impl Fn(&mut Value)) {
        let mut says = self.says.lock().unwrap_or_else(PoisonError::into_inner);
        let all = says.get_mut("cluster/resources").and_then(Value::as_array_mut);
        for row in all.into_iter().flatten().filter(|r| r["id"] == of) {
            with(row);
        }
    }

    fn remove(&self, of: &str) {
        let mut says = self.says.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(all) = says.get_mut("cluster/resources").and_then(Value::as_array_mut) {
            all.retain(|r| r["id"] != of);
        }
    }

    fn answer(
        &self,
        uri: &Uri,
        headers: &HeaderMap,
    ) -> (StatusCode, [(&'static str, &'static str); 1], String) {
        let close = [("connection", "close")];
        let path = uri.path().trim_start_matches("/api2/json/").replace("%3A", ":");
        self.asked
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(path.clone());
        let token = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok());
        if token != Some(format!("PVEAPIToken={ID}={SECRET}").as_str()) {
            return (StatusCode::UNAUTHORIZED, close, String::new());
        }
        // Tasks that stop a machine are a question of their own.
        let query = uri.query().unwrap_or_default();
        let path = match query.split('&').find_map(|p| p.strip_prefix("vmid=")) {
            Some(id) => format!("{path}/of/{id}"),
            None => path,
        };
        match self
            .says
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&path)
        {
            Some(v) => (StatusCode::OK, close, json!({ "data": v }).to_string()),
            None if path.contains("/of/") => (StatusCode::OK, close, json!({"data": []}).to_string()),
            None => (StatusCode::NOT_IMPLEMENTED, close, String::new()),
        }
    }

    fn entered(&self) -> Value {
        json!({"app": "proxmox", "url": self.url, "token_id": ID, "token": SECRET, "fingerprint": self.print})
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

/// A signed-in administrator beside a cluster.
struct Lab {
    db: TestDb,
    state: AppState,
    cookie: String,
    pve: Pve,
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
            pve: Pve::new().await?,
        };
        let sign_in = json!({"username": "noc", "password": PASSWORD});
        lab.ok("POST", "/auth/sign-in", sign_in).await?;
        sqlx::query("UPDATE sessions SET mfa_pending = false, mfa_at = now() WHERE mfa_pending")
            .execute(lab.state.store.pool())
            .await?;
        Ok(Some(lab))
    }

    async fn send(&mut self, method: &str, path: &str, body: Value) -> Result<(StatusCode, Value)> {
        let mut b = Request::builder()
            .method(method)
            .uri(format!("/api/v2{path}"))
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

    async fn get(&mut self, path: &str) -> Result<Value> {
        self.ok("GET", path, Value::Null).await
    }

    async fn host(&mut self, name: &str, address: &str) -> Result<i64> {
        let host =
            json!({"folder_id": 1, "kind": "device", "name": name, "address": address, "check_mode": "icmp"});
        self.ok("POST", "/hosts", host).await?["id"]
            .as_i64()
            .context("no id")
    }

    /// Adds the cluster; the id of its host.
    async fn added(&mut self) -> Result<i64> {
        let mut body = self.pve.entered();
        body["folder_id"] = json!(1);
        let made = self.ok("POST", "/virtualization", body).await?;
        made["host"]["id"].as_i64().context("no host")
    }

    async fn services(&mut self, host: i64) -> Result<BTreeSet<String>> {
        let all = self.get(&format!("/hosts/{host}/services")).await?;
        let all = all.as_array().context("no list")?;
        Ok(all
            .iter()
            .filter_map(|s| s["name"].as_str().map(str::to_owned))
            .collect())
    }

    async fn machine(&mut self, name: &str) -> Result<Value> {
        let all = self.get("/virtualization/machines").await?;
        let one = all.as_array().into_iter().flatten().find(|m| m["name"] == name);
        one.cloned().with_context(|| format!("no {name}"))
    }

    async fn host_named(&mut self, name: &str) -> Result<i64> {
        let id = sqlx::query_scalar("SELECT id FROM hosts WHERE name = $1").bind(name);
        Ok(id.fetch_one(self.state.store.pool()).await?)
    }

    /// The entry of the cluster in the schedule: one for all its checks.
    async fn spec(&self, host: i64) -> Result<CheckSpec> {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let mut probes = Probes::default();
        probes.collect(ProbeKind::Virt, Arc::new(Caught(tx)));
        let ingest = Ingest::start(self.db.store.clone(), IngestConfig::default());
        let scheduler = Scheduler::start(
            self.db.store.clone(),
            self.state.settings.clone(),
            ingest,
            probes,
            SchedulerConfig::default(),
        );
        scheduler.reload().await;
        scheduler.check_now(host).await;
        let spec = tokio::time::timeout(LIMIT, rx.recv()).await?;
        spec.context("no entry")
    }

    fn collector(&self) -> VirtCollector {
        VirtCollector::new(self.db.store.clone(), self.state.settings.key_ring())
    }

    async fn parents(&self, host: i64) -> Result<Vec<(i64, String)>> {
        let all = sqlx::query_as("SELECT parent_id, source FROM host_parents WHERE host_id = $1").bind(host);
        Ok(all.fetch_all(self.state.store.pool()).await?)
    }
}

fn of<'a>(got: &'a Collected, host: i64, name: &str) -> (&'a Verdict, &'a str) {
    let r = got
        .results
        .iter()
        .find(|r| r.host_id == host && r.service == name);
    let r = r.unwrap_or_else(|| panic!("no {name} of {host} in {got:#?}"));
    (&r.verdict, r.output.trim_end_matches('.'))
}

const OK: Verdict = Verdict::Service(ServiceState::Ok);
const WARNING: Verdict = Verdict::Service(ServiceState::Warning);
const CRITICAL: Verdict = Verdict::Service(ServiceState::Critical);
const UNKNOWN: Verdict = Verdict::Service(ServiceState::Unknown);

#[tokio::test]
async fn a_cluster_is_looked_at_before_it_is_added() -> Result<()> {
    let Some(mut lab) = Lab::new().await? else {
        return Ok(());
    };
    // One has the name and the address of a machine, one only the name.
    lab.host("DC01", "10.20.1.10").await?;
    lab.host("print", "10.20.9.9").await?;
    let path = "/virtualization/test";
    let mut body = lab.pve.entered();
    body["fingerprint"] = Value::Null;
    let got = lab.ok("POST", path, body.clone()).await?;
    assert_eq!(
        (&got["ok"], &got["certificate"]["fingerprint"]),
        (&json!(false), &json!(lab.pve.print))
    );
    let asked = lab
        .pve
        .asked
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    assert!(
        asked.is_empty(),
        "the token was sent to somebody unknown: {asked:?}"
    );

    body["fingerprint"] = json!(lab.pve.print);
    let got = lab.ok("POST", path, body.clone()).await?;
    assert_eq!(
        (&got["ok"], &got["name"], &got["single"]),
        (&json!(true), &json!("lab"), &json!(false)),
        "{got}"
    );
    assert_eq!(
        (&got["nodes"], &got["machines"], &got["version"]),
        (&json!(2), &json!(5), &json!("9.1.4"))
    );
    assert_eq!(
        (&got["here"], &got["same"], &got["fresh"]),
        (&json!(1), &json!(1), &json!(5)),
        "{got}"
    );
    assert_eq!(got["can_change"], false);
    assert!(!got.to_string().contains(SECRET));
    // Nothing of it stays.
    let clusters = lab.get("/virtualization").await?;
    assert_eq!(clusters, json!([]));
    let hosts: i64 = sqlx::query_scalar("SELECT count(*) FROM hosts WHERE check_mode <> 'self'")
        .fetch_one(lab.state.store.pool())
        .await?;
    assert_eq!(hosts, 2);

    // What went wrong is said in words that help.
    let mut wrong = body.clone();
    wrong["token"] = json!("another");
    let got = lab.ok("POST", path, wrong).await?;
    assert!(
        got["message"]
            .as_str()
            .unwrap_or_default()
            .contains("refused the token"),
        "{got}"
    );
    lab.pve.say(
        "access/permissions",
        json!({"/": {"Sys.Audit": 1, "VM.Audit": 1, "Datastore.Audit": 1, "VM.PowerMgmt": 1}}),
    );
    let got = lab.ok("POST", path, body.clone()).await?;
    assert_eq!(got["can_change"], true);
    lab.pve.say("access/permissions", json!({"/": {"VM.Audit": 1}}));
    let got = lab.ok("POST", path, body.clone()).await?;
    assert!(
        got["message"].as_str().unwrap_or_default().contains("PVEAuditor"),
        "{got}"
    );
    body["url"] = json!("http://127.0.0.1:1");
    let (status, got) = lab.send("POST", path, body).await?;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{got}");
    Ok(())
}

#[tokio::test]
async fn nothing_is_added_twice() -> Result<()> {
    let Some(mut lab) = Lab::new().await? else {
        return Ok(());
    };
    let dc = lab.host("DC01", "10.20.1.10").await?;
    let print = lab.host("print", "10.20.9.9").await?;
    let old_node = lab.host("pve-02", "127.0.0.2").await?;
    let cluster = lab.added().await?;
    let node = lab.host_named("pve-01").await?;

    // The cluster, its new node, and the node that was there.
    let own = lab.services(cluster).await?;
    for name in [
        "Proxmox answers",
        "Quorum",
        "Nodes online",
        "High availability",
        "Backups",
        "Storage backup-nas",
    ] {
        assert!(own.contains(name), "{name} in {own:?}");
    }
    assert!(!own.contains("Machines without a backup job"));
    let new = lab.services(node).await?;
    assert!(
        new.contains("Node online") && new.contains("Node CPU") && new.contains("ZFS pool rpool"),
        "{new:?}"
    );
    let old = lab.services(old_node).await?;
    assert!(
        old.contains("Node online") && !old.contains("Node CPU"),
        "{old:?}"
    );
    // A machine that was there keeps what it had, and gets nothing.
    assert!(lab.services(dc).await?.is_empty());

    let (status, got) = {
        let mut body = lab.pve.entered();
        body["folder_id"] = json!(1);
        lab.send("POST", "/virtualization", body).await?
    };
    assert_eq!(status, StatusCode::CONFLICT, "{got}");

    let clusters = lab.get("/virtualization").await?;
    let c = &clusters[0];
    assert_eq!(
        (&c["name"], &c["quorum"], &c["not_backed_up"]),
        (&json!("lab"), &json!(true), &json!(1)),
        "{c}"
    );
    assert_eq!(
        (&c["nodes"][0]["running"], &c["nodes"][0]["machines"]),
        (&json!(2), &json!(2))
    );
    assert!(!clusters.to_string().contains(SECRET));

    assert_eq!(lab.machine("dc01").await?["host"]["id"], dc);
    let maybe = lab.machine("print").await?;
    assert_eq!(
        (&maybe["host"], &maybe["same"]["id"], &maybe["same"]["by"]),
        (&Value::Null, &json!(print), &json!("name"))
    );
    // The matched machine is reached through its node.
    assert_eq!(lab.parents(dc).await?, [(node, "hypervisor".to_owned())]);

    // No, it is another one; and now it is new.
    let id = maybe["id"].as_i64().context("no id")?;
    let path = format!("/virtualization/machines/{id}/same");
    lab.ok("POST", &path, json!({"host_id": print, "same": false}))
        .await?;
    assert_eq!(lab.machine("print").await?["same"], Value::Null);
    // And back: with yes it is that host.
    lab.ok("POST", &path, json!({"host_id": print, "same": true}))
        .await?;
    assert_eq!(lab.machine("print").await?["host"]["id"], print);
    let (status, _) = lab
        .send("POST", &path, json!({"host_id": dc, "same": true}))
        .await?;
    assert_eq!(status, StatusCode::CONFLICT, "one machine for each host");

    // Two to add, one that nobody wants.
    let (files, dns) = (lab.machine("files01").await?, lab.machine("dns01").await?);
    let add = json!({"ids": [files["id"], dns["id"], 999_999], "folder_id": 1, "checks": ["running", "ping", "load", "backup"]});
    let got = lab.ok("POST", "/virtualization/machines/add", add).await?;
    assert_eq!(
        (
            got["added"].as_array().map(Vec::len),
            got["failed"].as_array().map(Vec::len)
        ),
        (Some(2), Some(1)),
        "{got}"
    );
    let dns = lab.host_named("dns01").await?;
    let names = lab.services(dns).await?;
    let all: Vec<&str> = names.iter().map(String::as_str).collect();
    assert_eq!(
        all,
        [
            "Backup",
            "Machine CPU",
            "Machine disk",
            "Machine memory",
            "Machine running"
        ]
    );
    let host = lab.get(&format!("/hosts/{dns}")).await?;
    assert_eq!(
        (&host["address"], &host["check_mode"]),
        (&json!("10.20.1.53"), &json!("icmp"))
    );
    assert_eq!(lab.parents(dns).await?, [(old_node, "hypervisor".to_owned())]);
    let old = lab.machine("lab-old").await?;
    lab.ok(
        "POST",
        "/virtualization/machines/ignore",
        json!({"ids": [old["id"]]}),
    )
    .await?;
    assert_eq!(lab.machine("lab-old").await?["ignored"], true);

    let page = lab.get(&format!("/hosts/{dns}/virtualization")).await?;
    assert_eq!(
        (&page["machine"]["node"], &page["machine"]["node_host"]["id"]),
        (&json!("pve-02"), &json!(old_node))
    );
    let page = lab.get(&format!("/hosts/{old_node}/virtualization")).await?;
    assert_eq!(
        page["node"]["machines"].as_array().map(Vec::len),
        Some(3),
        "{page}"
    );

    // Without the check that has the address, all of it goes; the hosts stay.
    let all = lab.get(&format!("/hosts/{cluster}/services")).await?;
    let answers = all
        .as_array()
        .into_iter()
        .flatten()
        .find(|s| s["name"] == "Proxmox answers");
    let id = &answers.context("no check")?["id"];
    lab.ok("DELETE", &format!("/services/{id}"), Value::Null).await?;
    assert!(lab.services(dns).await?.is_empty() && lab.services(node).await?.is_empty());
    assert_eq!(lab.get("/virtualization/machines").await?, json!([]));
    lab.get(&format!("/hosts/{dns}")).await?;
    Ok(())
}

#[tokio::test]
async fn one_round_answers_for_all() -> Result<()> {
    let Some(mut lab) = Lab::new().await? else {
        return Ok(());
    };
    let cluster = lab.added().await?;
    let mut ids = Vec::new();
    for name in ["dc01", "files01", "print", "dns01"] {
        ids.push(lab.machine(name).await?["id"].clone());
    }
    let add = json!({"ids": ids, "folder_id": 1, "checks": ["running", "backup", "load"]});
    lab.ok("POST", "/virtualization/machines/add", add).await?;
    let (one, two) = (lab.host_named("pve-01").await?, lab.host_named("pve-02").await?);
    let (dc, files) = (lab.host_named("dc01").await?, lab.host_named("files01").await?);
    let (print, dns) = (lab.host_named("print").await?, lab.host_named("dns01").await?);
    let mut spec = lab.spec(cluster).await?;
    let others = spec.device.as_ref().map(|d| d.others.len());
    assert_eq!(others, Some(6));
    // Any host of the cluster asks the same.
    assert_eq!(lab.spec(dns).await?.host_id, cluster);
    let collector = lab.collector();
    let round = async |spec: &CheckSpec| collector.collect(spec, LIMIT).await;

    let got = round(&spec).await;
    assert!(got.ok);
    assert_eq!(of(&got, cluster, "Proxmox answers").0, &OK);
    assert!(
        of(&got, cluster, "Proxmox answers")
            .1
            .starts_with("Proxmox 9.1.4 answers in ")
    );
    assert_eq!(
        of(&got, cluster, "Nodes online"),
        (&OK, "2 of 2 nodes are online")
    );
    assert_eq!(
        of(&got, one, "ZFS pool rpool"),
        (&OK, "rpool: All its disks are fine")
    );
    assert_eq!(of(&got, dc, "Machine running"), (&OK, "It runs on pve-01"));
    assert_eq!(
        of(&got, dc, "Backup"),
        (&OK, "The last backup was in the last 24 hours")
    );
    assert_eq!(of(&got, files, "Backup"), (&WARNING, "The last backup failed"));
    // That one is told by the machine, not by the cluster as well.
    assert_eq!(of(&got, cluster, "Backups"), (&OK, "No backup failed"));

    // A person switches one off, another stops, a third moves.
    let off = |v: &mut Value| v["status"] = json!("stopped");
    lab.pve.change("qemu/101", off);
    lab.pve.change("qemu/103", off);
    lab.pve.change("lxc/201", |v| v["node"] = json!("pve-01"));
    lab.pve.say(
        "nodes/pve-01/tasks/of/101",
        json!([{"type": "qmshutdown", "status": "OK", "user": "noc@pam"}]),
    );
    let got = round(&spec).await;
    assert_eq!(
        of(&got, dc, "Machine running"),
        (&OK, "noc@pam switched it off in Proxmox")
    );
    assert_eq!(of(&got, print, "Machine running").0, &CRITICAL);
    assert_eq!(of(&got, dns, "Machine running"), (&OK, "It runs on pve-01"));
    assert_eq!(lab.parents(dns).await?, [(one, "hypervisor".to_owned())]);
    let moves = lab.get(&format!("/hosts/{dns}/virtualization")).await?["machine"]["moves"].clone();
    assert_eq!(
        (&moves[0]["from"], &moves[0]["to"]),
        (&json!("pve-02"), &json!("pve-01"))
    );
    // Nobody is asked again, and it stays the answer.
    lab.pve.say("nodes/pve-01/tasks/of/101", json!([]));
    let got = round(&spec).await;
    assert_eq!(of(&got, dc, "Machine running").0, &OK);

    // A node fails, and with it a storage that only it reaches.
    lab.pve.change("node/pve-02", |v| v["status"] = json!("offline"));
    let got = round(&spec).await;
    assert_eq!(of(&got, two, "Node online").0, &CRITICAL);
    // Its own host tells it; one problem is enough.
    assert_eq!(of(&got, cluster, "Nodes online").0, &OK);
    assert_eq!(of(&got, print, "Machine running").0, &UNKNOWN);
    assert_eq!(of(&got, two, "ZFS pool rpool").0, &UNKNOWN);
    lab.pve.change("node/pve-02", |v| v["status"] = json!("online"));

    // The node that was entered does not answer: the other one does, with
    // its own certificate.
    lab.pve.first.store(false, Ordering::Relaxed);
    let got = round(&spec).await;
    let (verdict, output) = of(&got, cluster, "Proxmox answers");
    assert_eq!(verdict, &OK, "{output}");
    assert!(
        output.contains("127.0.0.1 did not, so 127.0.0.2 was asked"),
        "{output}"
    );
    lab.pve.first.store(true, Ordering::Relaxed);

    // One is deleted: that takes some rounds to be sure.
    lab.pve.remove("qemu/102");
    let got = round(&spec).await;
    assert_ne!(of(&got, files, "Machine running").0, &Verdict::Gone);
    for _ in 0..4 {
        round(&spec).await;
    }
    assert_ne!(lab.machine("files01").await?["gone_at"], Value::Null);
    let last = round(&spec).await;
    assert_eq!(of(&last, files, "Machine running").0, &Verdict::Gone);

    // The token was deleted: one problem, and all others are not known.
    spec.params["token_id"] = json!("other@pve!monitoring");
    let got = round(&spec).await;
    assert!(!got.ok);
    assert_eq!(of(&got, cluster, "Proxmox answers").0, &CRITICAL);
    assert_eq!(
        (of(&got, dc, "Machine running").0, of(&got, one, "Node online").0),
        (&UNKNOWN, &UNKNOWN)
    );
    Ok(())
}

#[tokio::test]
async fn a_node_alone_is_its_own_host() -> Result<()> {
    let Some(mut lab) = Lab::new().await? else {
        return Ok(());
    };
    for of in [
        "node/pve-02",
        "qemu/103",
        "qemu/104",
        "lxc/201",
        "storage/pve-02/local",
        "storage/pve-02/local-zfs",
        "storage/pve-02/backup-nas",
    ] {
        lab.pve.remove(of);
    }
    lab.pve.say("cluster/status", json!([{"id": "node/pve-01", "type": "node", "name": "pve-01", "ip": "127.0.0.1", "online": 1, "local": 1}]));
    // Only its name is the same: a person has to say.
    let host = lab.host("pve-01.example.org", "10.20.7.7").await?;
    let got = lab.ok("POST", "/virtualization/test", lab.pve.entered()).await?;
    assert_eq!(
        (&got["single"], &got["node_same"]["id"]),
        (&json!(true), &json!(host)),
        "{got}"
    );
    let mut body = lab.pve.entered();
    body["folder_id"] = json!(1);
    body["host_id"] = json!(host);
    let made = lab.ok("POST", "/virtualization", body).await?;
    assert_eq!(made["host"]["id"], host);
    assert_eq!(made["nodes"], json!([]));
    let names = lab.services(host).await?;
    assert!(
        names.contains("Proxmox answers") && names.contains("ZFS pool rpool"),
        "{names:?}"
    );
    // Neither of a cluster, nor twice what an agent there would say.
    for name in ["Quorum", "Nodes online", "Node online", "Node CPU"] {
        assert!(!names.contains(name), "{name} in {names:?}");
    }
    let clusters = lab.get("/virtualization").await?;
    assert_eq!(
        (&clusters[0]["single"], &clusters[0]["nodes"][0]["host"]["id"]),
        (&json!(true), &json!(host))
    );
    let spec = lab.spec(host).await?;
    let got = lab.collector().collect(&spec, LIMIT).await;
    assert_eq!(of(&got, host, "ZFS pool rpool").0, &OK);
    Ok(())
}
