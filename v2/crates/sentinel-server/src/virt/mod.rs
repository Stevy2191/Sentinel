//! Hypervisors (phase 5, section G). One round of requests answers all the
//! checks of a cluster: its own, those of its nodes and those of its
//! machines, which are hosts like any other.
//!
//! Checks of the kind `virt` say with `part` what they are about.
//! [`ANSWERS`] is whether the cluster answers: that check has the address,
//! the certificate that a person accepted, and the token as a sealed secret.
//! It is on the host that stands for the cluster. The others are one value
//! each, and depend on it by themselves (view `service_links`). What is
//! worth watching is in the profile of the hypervisor
//! ([`sentinel_profiles`]). Developer notes: `v2/docs/dev/virtualization.md`.

pub mod round;
pub mod said;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use sentinel_state::ServiceState;
use sentinel_store::metrics::Kind;
use sentinel_store::virt::{self as store, Member};
use sentinel_store::{Store, StoreError, device_offers, services};
use sentinel_virt::{Address, App, Client, Fingerprint, Memory, Now, Slow, VirtError};
use serde_json::Value;
use sqlx::PgConnection;

use crate::devices::health::Sample;
use crate::devices::remember::{self, Offered, Remembered};
use crate::devices::values::{self, Reading, Values};
use crate::devices::{self, is_answers, profiles};
use crate::ingest::{CheckResult, Measured, Verdict};
use crate::media::checks::{self, Words};
use crate::probes::{self, ParamErrors};
use crate::rules::Check;
use crate::scheduler::{CheckSpec, CollectFuture, Collected, Collector, DeviceCheck, DeviceSpec};
use crate::secrets::KeyRing;

/// The part that is whether the cluster answers.
pub const ANSWERS: &str = devices::ANSWERS;
/// The secret of that check: the secret of the token.
pub const KEY: &str = crate::media::KEY;
/// The kind of storage that is a pool of disks.
pub const POOL: &str = "ZFS pool";

/// The check that says how often a cluster is asked, for all of them.
pub const ASKED: Check<'static> = Check {
    name: "",
    kind: device_offers::VIRT,
    port_role: None,
};

/// What changes slowly is asked this often.
const SLOW: Duration = Duration::from_secs(600);
/// No longer than this, or the checks would wait for it.
const SLOW_TAKES: Duration = Duration::from_secs(20);

const WORDS: Words = Words {
    uptime: &["virt_node_uptime"],
    unsure: "Not known: the hypervisor did not say it this time.",
    gone: "The hypervisor does not have this any more.",
};

/// The settings of the check that has the address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    /// Which hypervisor it is.
    pub app: App,
    /// Where it is, or one of its nodes.
    pub address: Address,
    /// Which token.
    pub token_id: String,
    /// Its certificate, if a person had to accept it.
    pub fingerprint: Option<Fingerprint>,
}

impl Settings {
    /// Reads and checks them.
    pub fn parse(params: &Value) -> Result<Self, ParamErrors> {
        let mut e = ParamErrors::new();
        probes::unknown_keys(params, &["part", "app", "url", "token_id", "fingerprint"], &mut e);
        let app = params.get("app").and_then(Value::as_str).and_then(App::parse);
        if app.is_none() {
            e.insert("app".to_owned(), "Choose a hypervisor.".to_owned());
        }
        let port = app.map_or(443, App::port);
        let address = match probes::text(params, "url", 2000, &mut e) {
            Some(url) => Address::parse(&url, port)
                .map_err(|why| e.insert("url".to_owned(), why))
                .ok(),
            None => {
                e.entry("url".to_owned())
                    .or_insert_with(|| "Enter the address of the hypervisor.".to_owned());
                None
            }
        };
        let token_id = probes::text(params, "token_id", 200, &mut e).map(|t| t.trim().to_owned());
        // `user@realm!name`, as Proxmox shows it.
        let whole = |t: &String| {
            let parts = t
                .split_once('!')
                .and_then(|(user, name)| Some((user.split_once('@')?, name)));
            parts.is_some_and(|((user, realm), name)| {
                !user.is_empty() && !realm.is_empty() && !name.is_empty()
            }) && t.chars().all(|c| c.is_ascii_graphic() && c != '=')
        };
        if !token_id.as_ref().is_some_and(whole) {
            e.entry("token_id".to_owned()).or_insert_with(|| {
                "Enter the whole ID of the token, such as sentinel@pve!monitoring.".to_owned()
            });
        }
        let fingerprint = probes::text(params, "fingerprint", 200, &mut e).map(|f| Fingerprint::parse(&f));
        if fingerprint == Some(None) {
            e.insert(
                "fingerprint".to_owned(),
                "That is not a SHA-256 fingerprint.".to_owned(),
            );
        }
        match (app, address, token_id) {
            (Some(app), Some(address), Some(token_id)) if e.is_empty() => Ok(Self {
                app,
                address,
                token_id,
                fingerprint: fingerprint.flatten(),
            }),
            _ => Err(e),
        }
    }

    /// As the check has them.
    pub fn params(&self) -> Value {
        let mut all = serde_json::json!({
            "part": ANSWERS, "app": self.app.as_str(), "url": self.address.to_string(), "token_id": self.token_id,
        });
        if let Some(f) = self.fingerprint {
            all["fingerprint"] = Value::String(f.to_string());
        }
        all
    }
}

/// Whether a token that is kept for the one may go to the other: the same
/// address, and nobody who shows another certificate.
pub fn same_server(was: &Value, new: &Value) -> bool {
    match (Settings::parse(was), Settings::parse(new)) {
        (Ok(a), Ok(b)) => {
            a.address.server() == b.address.server()
                && a.fingerprint == b.fingerprint
                && a.token_id == b.token_id
        }
        _ => false,
    }
}

/// Checks the settings of a `virt` check.
pub fn check_params(params: &Value) -> Result<(), ParamErrors> {
    if is_answers(params) {
        Settings::parse(params).map(drop)
    } else {
        devices::check_health(params)
    }
}

/// Whether a check is about a machine, and not about a cluster or a node.
pub fn of_machine(params: &Value) -> bool {
    let metric = params.get("metric").and_then(Value::as_str);
    metric.is_some_and(|m| m.starts_with(said::OF_MACHINES))
}

/// Whether some cluster answers such a check of a host.
pub async fn answered(conn: &mut PgConnection, host: i64, params: &Value) -> Result<bool, StoreError> {
    let machine = of_machine(params);
    if store::members(conn)
        .await?
        .iter()
        .any(|m| m.host_id == host && m.machine == machine)
    {
        return Ok(true);
    }
    let all = services::for_host(conn, host).await?;
    Ok(!machine
        && all
            .iter()
            .any(|s| s.kind == device_offers::VIRT && is_answers(&s.params)))
}

/// The checks that a cluster answers: those of its host, and of the hosts
/// that are its nodes and machines.
pub fn checks_of(cluster: i64, members: &[Member], all: &BTreeMap<i64, Vec<DeviceCheck>>) -> DeviceSpec {
    let of = |host: i64, machine: bool| {
        let checks = all.get(&host).into_iter().flatten();
        checks.filter(move |c| of_machine(&c.params) == machine).cloned()
    };
    let mut others: BTreeMap<i64, Vec<DeviceCheck>> = BTreeMap::new();
    for m in members
        .iter()
        .filter(|m| m.cluster_id == cluster && (m.machine || m.host_id != cluster))
    {
        let checks: Vec<DeviceCheck> = of(m.host_id, m.machine).collect();
        if !checks.is_empty() {
            others.entry(m.host_id).or_default().extend(checks);
        }
    }
    DeviceSpec {
        checks: of(cluster, false).collect(),
        others,
        ..DeviceSpec::default()
    }
}

/// Why a host does not answer, when its machine was switched off on purpose
/// or deleted: that is no outage.
pub async fn off(conn: &mut PgConnection, host: i64) -> Result<Option<String>, StoreError> {
    Ok(store::off(conn, host).await?.map(|o| {
        let app = App::parse(&o.app).map_or("the hypervisor", App::name);
        match o.why {
            _ if o.gone => format!("Its machine was deleted in {app}."),
            Some(why) => format!("{}.", said::off_words(&why, o.by.as_deref(), app)),
            None => format!("It is off in {app}."),
        }
    }))
}

/// What is remembered of a cluster between two rounds.
#[derive(Default)]
struct Mem {
    /// With the certificates that it believes.
    client: Option<(BTreeSet<Fingerprint>, Client)>,
    asked: Memory,
    /// What changes slowly, and when it was asked.
    slow: Option<(Instant, Slow)>,
    /// How many rounds in a row did not have a machine.
    missing: HashMap<i64, u32>,
    /// Of the checks of hosts.
    checks: HashMap<i64, Remembered>,
}

struct Shared {
    store: Store,
    keys: Arc<KeyRing>,
    offered: Offered,
    values: Values,
    known: Mutex<HashMap<i64, Arc<tokio::sync::Mutex<Mem>>>>,
}

/// Asks hypervisors.
#[derive(Clone)]
pub struct VirtCollector(Arc<Shared>);

impl VirtCollector {
    /// Over this database; `keys` opens the tokens.
    pub fn new(store: Store, keys: Arc<KeyRing>) -> Self {
        Self(Arc::new(Shared {
            store,
            keys,
            offered: Offered::new(device_offers::VIRT),
            values: Values::default(),
            known: Mutex::default(),
        }))
    }
}

impl Collector for VirtCollector {
    fn collect(&self, spec: &CheckSpec, _timeout: Duration) -> CollectFuture {
        let (shared, spec) = (self.0.clone(), spec.clone());
        Box::pin(async move { shared.round(&spec).await })
    }
}

/// Now (Unix seconds).
pub fn now_seconds() -> i64 {
    jiff::Timestamp::now().as_second()
}

fn result(host_id: i64, service: &str, at: i64, verdict: Verdict, output: String) -> CheckResult {
    CheckResult {
        host_id,
        service: service.to_owned(),
        at,
        verdict,
        output,
        values: Vec::new(),
        passive: false,
    }
}

/// The same for every other check of a cluster.
fn unknown(spec: &CheckSpec, device: &DeviceSpec, at: i64) -> Vec<CheckResult> {
    let own = device.checks.iter().map(|c| (spec.host_id, c));
    let others = device
        .others
        .iter()
        .flat_map(|(h, all)| all.iter().map(|c| (*h, c)));
    own.chain(others)
        .map(|(host, c)| {
            let why = "Not known: the hypervisor could not be read.".to_owned();
            result(host, &c.name, at, Verdict::Service(ServiceState::Unknown), why)
        })
        .collect()
}

impl Shared {
    async fn round(&self, spec: &CheckSpec) -> Collected {
        let (host, at) = (spec.host_id, now_seconds());
        let device = spec.device.clone().unwrap_or_default();
        let mem = {
            let mut all = self.known.lock().unwrap_or_else(PoisonError::into_inner);
            all.entry(host).or_default().clone()
        };
        let mut mem = mem.lock().await;
        let (settings, now) = match self.ask(spec, &mut mem, at).await {
            Ok(got) => got,
            Err(why) => {
                let said = result(
                    host,
                    &spec.service,
                    at,
                    Verdict::Service(ServiceState::Critical),
                    why,
                );
                return Collected {
                    ok: false,
                    results: std::iter::once(said).chain(unknown(spec, &device, at)).collect(),
                };
            }
        };
        let mut said = result(
            host,
            &spec.service,
            at,
            Verdict::Service(ServiceState::Ok),
            answers(
                settings.app,
                &settings.address,
                version(mem.slow.as_ref().map(|s| &s.1)),
                &now.0,
            ),
        );
        said.values.push(Measured {
            metric: "response_time".to_owned(),
            instance: String::new(),
            kind: Kind::Gauge,
            unit: "ms".to_owned(),
            value: Some(sentinel_probes::millis(now.0.time)),
            text: None,
        });
        let mut results = vec![said];
        match self.judge(host, settings.app, &device, now, &mut mem, at).await {
            Ok(more) => results.extend(more),
            Err(e) => tracing::warn!(error = %e, host_id = host, "keeping what a hypervisor said failed"),
        }
        Collected { ok: true, results }
    }

    /// Asks it all. What changes slowly is in `mem` after that.
    async fn ask(
        &self,
        spec: &CheckSpec,
        mem: &mut Mem,
        at: i64,
    ) -> Result<(Settings, (Now, Vec<store::MachineNow>)), String> {
        let settings = Settings::parse(&spec.params)
            .map_err(|_| "Its settings are not right. Edit the service.".to_owned())?;
        let secret = probes::open_secret(Some(&self.keys), spec, KEY)?;
        let failed = |e: StoreError| {
            tracing::warn!(error = %e, host_id = spec.host_id, "reading what is known of a cluster failed");
            "Sentinel could not read its own database.".to_owned()
        };
        let mut conn = self.store.pool().acquire().await.map_err(|e| failed(e.into()))?;
        let ways = store::ways_in(&mut conn, spec.host_id).await.map_err(failed)?;
        let before = store::before(&mut conn, spec.host_id).await.map_err(failed)?;
        drop(conn);
        let (cluster, certs) = round::reached(&settings, secret, &ways);
        let client = match &mem.client {
            Some((with, client)) if *with == certs => client.clone(),
            _ => {
                let client = Client::new(certs.clone()).map_err(|e| e.to_string())?;
                mem.client = Some((certs, client.clone()));
                client
            }
        };
        let now = client
            .now(&cluster)
            .await
            .map_err(|e| refusal(settings.app, &e))?;
        let due = mem.slow.as_ref().is_none_or(|(when, _)| when.elapsed() >= SLOW);
        if due {
            let many = mem.slow.as_ref().map_or(0, |(_, s)| s.identities.len());
            let asked =
                tokio::time::timeout(SLOW_TAKES, client.slow(&cluster, &now, &mut mem.asked, at)).await;
            let old = mem.slow.take();
            mem.slow = match asked {
                Ok(new) => {
                    // A large cluster says who its machines are in parts.
                    let more = new.identities.len() > many && new.identities.len() < now.machines.len();
                    let when = if more { long_ago() } else { Instant::now() };
                    Some((when, round::newer(old.map(|(_, s)| s), new)))
                }
                Err(_) => old.map(|(_, s)| (Instant::now(), s)),
            };
        }
        let slow = mem.slow.as_ref().map(|(_, s)| s);
        let machines = round::machines(&client, &cluster, &now, slow, &before, at).await;
        Ok((settings, (now, machines)))
    }

    /// Keeps what was read, and says what it means for the checks.
    async fn judge(
        &self,
        host: i64,
        app: App,
        device: &DeviceSpec,
        (now, machines): (Now, Vec<store::MachineNow>),
        mem: &mut Mem,
        at: i64,
    ) -> Result<Vec<CheckResult>, StoreError> {
        let mut tx = self.store.pool().begin().await?;
        let before = store::before(&mut tx, host).await?;
        let gone = gone(&before, &machines, &mut mem.missing);
        let brought = round::Brought {
            app,
            now: &now,
            slow: mem.slow.as_ref().map(|(_, s)| s),
            machines: &machines,
            gone: &gone,
            itself: now.single(),
        };
        if !round::keep(&mut tx, host, &brought, at).await? {
            return Ok(Vec::new());
        }
        let Some(known) = round::known(&mut tx, host).await? else {
            return Ok(Vec::new());
        };
        tx.commit().await?;
        crate::connections::parents::by_hypervisor(&self.store).await?;

        let hosts: BTreeSet<i64> = device.others.keys().copied().chain([host]).collect();
        let watched = said::Watched {
            nodes: asking(device, "virt_node_state"),
            backups: asking(device, "virt_vm_backup"),
        };
        let mut all = said::all(&known, &watched, app.name(), at);
        // Linked to none any more: its checks have to hear of it.
        for h in &hosts {
            all.entry(*h).or_default();
        }
        let offline: BTreeSet<i64> = known
            .nodes
            .iter()
            .filter(|n| !n.online)
            .filter_map(|n| n.host_id)
            .collect();
        let whole = now.failed.is_empty() && mem.slow.is_some();
        let library = profiles::current();
        let mut out = Vec::new();
        for (h, said) in all {
            let samples = said::samples(&library, app.as_str(), &said);
            let readings = said.into_iter().map(|s| s.reading).collect();
            let spec = DeviceSpec {
                checks: if h == host {
                    device.checks.clone()
                } else {
                    device.others.get(&h).cloned().unwrap_or_default()
                },
                ..DeviceSpec::default()
            };
            let whole = whole && !offline.contains(&h);
            out.extend(self.of_host(h, &spec, &samples, readings, whole, mem, at).await?);
        }
        mem.checks.retain(|h, _| hosts.contains(h));
        Ok(out)
    }

    #[expect(clippy::too_many_arguments, reason = "all of it is about one host")]
    async fn of_host(
        &self,
        host: i64,
        device: &DeviceSpec,
        samples: &[Sample],
        mut readings: Vec<Reading>,
        whole: bool,
        mem: &mut Mem,
        at: i64,
    ) -> Result<Vec<CheckResult>, StoreError> {
        let watched: BTreeSet<(String, String)> = device
            .checks
            .iter()
            .filter_map(|c| devices::wants(&c.params))
            .collect();
        for r in &mut readings {
            r.graph |= r.measured.value.is_some()
                && watched.contains(&(r.measured.metric.clone(), r.measured.instance.clone()));
        }
        self.values.keep(&self.store, host, at, &readings).await?;
        if whole && let Some(news) = self.offered.news(&self.store, host, samples).await? {
            let mut tx = self.store.pool().begin().await?;
            news.write(&mut tx, at).await?;
            round::no_news(&mut tx, host, &news.offers).await?;
            tx.commit().await?;
            self.offered.written(news);
        }
        if device.checks.is_empty() {
            return Ok(Vec::new());
        }
        let known = match mem.checks.entry(host) {
            std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
            std::collections::hash_map::Entry::Vacant(e) => {
                e.insert(Remembered::read(&self.store, host, at).await?)
            }
        };
        checks::before(&self.store, host, device, samples, known, at).await?;
        let judged = checks::judge(&WORDS, device, samples, whole, known, at);
        let mut out: Vec<CheckResult> = judged
            .into_iter()
            .map(|(name, verdict, output)| result(host, &name, at, verdict, output))
            .collect();
        out.extend(values::graphs(host, at, &readings));
        Ok(out)
    }
}

/// The hosts besides the one of the cluster that have a check of this metric.
fn asking(device: &DeviceSpec, metric: &str) -> HashSet<i64> {
    let has = |c: &DeviceCheck| devices::wants(&c.params).is_some_and(|(m, _)| m == metric);
    let hosts = device.others.iter().filter(|(_, all)| all.iter().any(has));
    hosts.map(|(h, _)| *h).collect()
}

fn long_ago() -> Instant {
    Instant::now().checked_sub(SLOW).unwrap_or_else(Instant::now)
}

/// The machines that are gone for sure: several rounds in a row did not have
/// them. Not all at once: then the token may not see them any more.
fn gone(
    before: &HashMap<i64, store::Before>,
    now: &[store::MachineNow],
    missing: &mut HashMap<i64, u32>,
) -> Vec<i64> {
    let there: BTreeSet<i64> = now.iter().map(|m| m.vmid).collect();
    missing.retain(|id, _| !there.contains(id));
    if there.is_empty() {
        return Vec::new();
    }
    for id in before.keys().filter(|id| !there.contains(id)) {
        let times = missing.entry(*id).or_default();
        *times = times.saturating_add(1);
    }
    missing
        .iter()
        .filter(|(_, n)| **n >= remember::SURE)
        .map(|(id, _)| *id)
        .collect()
}

/// The version that most is known of.
fn version(slow: Option<&Slow>) -> Option<&str> {
    slow?.nodes.values().find_map(|n| n.version.as_deref())
}

/// What the check says when it answers.
pub fn answers(app: App, entered: &Address, version: Option<&str>, now: &Now) -> String {
    let mut said = format!(
        "{}{} answers in {:.0} ms.",
        app.name(),
        version.map(|v| format!(" {v}")).unwrap_or_default(),
        sentinel_probes::millis(now.time)
    );
    if now.from != *entered {
        said.push_str(&format!(
            " {} did not, so {} was asked.",
            entered.host(),
            now.from.host()
        ));
    }
    if !now.failed.is_empty() {
        let parts: Vec<&str> = now.failed.iter().map(|(part, _)| *part).collect();
        said.push_str(&format!(" It did not say: {}.", parts.join(", ")));
    }
    said
}

/// Why it could not be read, and what helps.
pub fn refusal(app: App, e: &VirtError) -> String {
    let name = app.name();
    match e {
        VirtError::Refused => {
            format!("{name} answers, but it refused the token. Make a new one and enter it here.")
        }
        VirtError::Forbidden => match app {
            App::Proxmox => format!(
                "{name} answers, but the token may not read the cluster. Give its user the role {} on /.",
                sentinel_virt::proxmox::ROLE
            ),
        },
        VirtError::Certificate(c) => format!(
            "{name} shows a certificate that nobody accepted yet, so the token was not sent. Edit the service to compare it. Its fingerprint: {}",
            c.fingerprint
        ),
        VirtError::Missing => format!("Something answers there, but it is not {name}."),
        e => format!("{name}: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn params() -> Value {
        json!({"part": "answers", "app": "proxmox", "url": "https://pve-01.example.org", "token_id": "sentinel@pve!monitoring"})
    }

    #[test]
    fn settings_are_checked() {
        let s = Settings::parse(&params()).unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(s.address.to_string(), "https://pve-01.example.org:8006");
        assert_eq!(Settings::parse(&s.params()), Ok(s));
        let wrong = |key: &str, v: Value| -> Vec<String> {
            let mut p = params();
            p[key] = v;
            check_params(&p).err().unwrap_or_default().into_keys().collect()
        };
        assert!(wrong("app", json!("proxmox")).is_empty());
        assert_eq!(wrong("app", json!("abacus")), ["app"]);
        assert_eq!(wrong("url", json!("http://pve-01.example.org")), ["url"]);
        assert_eq!(wrong("fingerprint", json!("7C:1E")), ["fingerprint"]);
        assert_eq!(wrong("secret", json!("x")), ["secret"]);
        for id in ["", "sentinel@pve", "sentinel!monitoring", "a@pve!x=secret"] {
            assert_eq!(wrong("token_id", json!(id)), ["token_id"], "{id}");
        }
        assert!(check_params(&devices::health_params("virt_quorum", "")).is_ok());
    }

    #[test]
    fn a_token_stays_with_the_certificate_it_was_entered_for() {
        let same = |key: &str, v: Value| {
            let mut p = params();
            p[key] = v;
            same_server(&params(), &p)
        };
        assert!(same("url", json!("https://pve-01.example.org:8006/")));
        assert!(!same("url", json!("https://pve-02.example.org")));
        assert!(!same("token_id", json!("other@pve!monitoring")));
        assert!(!same("fingerprint", json!("AB".repeat(32))));
    }

    #[test]
    fn a_cluster_answers_for_its_members() {
        let check = |metric: &str| DeviceCheck {
            name: metric.to_owned(),
            params: devices::health_params(metric, ""),
            levels: BTreeMap::new(),
        };
        // 1 is a cluster, 2 one of its nodes, 3 a machine on it that is itself
        // a node of its own, 4 a machine of nobody.
        let member = |host_id, cluster_id, machine| Member {
            host_id,
            cluster_id,
            machine,
        };
        let members = [member(2, 1, false), member(3, 1, true), member(3, 3, false)];
        let all = BTreeMap::from([
            (1, vec![check("virt_quorum")]),
            (2, vec![check("virt_node_state")]),
            (3, vec![check("virt_vm_state"), check("virt_node_cpu_pct")]),
            (4, vec![check("virt_vm_state")]),
        ]);
        let names = |checks: &[DeviceCheck]| checks.iter().map(|c| c.name.clone()).collect::<Vec<_>>();
        let first = checks_of(1, &members, &all);
        assert_eq!(names(&first.checks), ["virt_quorum"]);
        let others: Vec<(i64, Vec<String>)> = first.others.iter().map(|(h, c)| (*h, names(c))).collect();
        assert_eq!(
            others,
            [
                (2, vec!["virt_node_state".to_owned()]),
                (3, vec!["virt_vm_state".to_owned()])
            ]
        );
        let inner = checks_of(3, &members, &all);
        assert_eq!(
            (names(&inner.checks), inner.others.len()),
            (vec!["virt_node_cpu_pct".to_owned()], 0)
        );
    }

    #[test]
    fn a_machine_is_gone_when_it_is_missing_for_a_while() {
        let was = store::Before {
            status: "running".to_owned(),
            ran_at: None,
            off_why: None,
            off_by: None,
        };
        let before = HashMap::from([(101, was.clone()), (102, was)]);
        let one = [store::MachineNow {
            vmid: 101,
            ..store::MachineNow::default()
        }];
        let mut missing = HashMap::new();
        for _ in 0..5 {
            assert!(gone(&before, &[], &mut missing).is_empty(), "the token sees none");
        }
        assert!(gone(&before, &one, &mut missing).is_empty());
        assert!(gone(&before, &one, &mut missing).is_empty());
        assert_eq!(gone(&before, &one, &mut missing), [102]);
    }
}
