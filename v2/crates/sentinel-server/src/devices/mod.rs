//! Reading network devices over SNMP (phase 3, B3). One poll of a device
//! answers all its checks, so a switch is asked once and not once for each
//! port. The scheduler has one entry per device ([`CheckId::Device`]) and
//! runs [`SnmpCollector`] for it.
//!
//! Checks of the kind `snmp` say what of the device they are about with
//! `part`. [`ANSWERS`] is whether SNMP answers at all: the others depend on
//! it by themselves (view `service_links`), so a device that goes quiet is
//! one problem. Developer notes: `v2/docs/dev/devices.md`.
//!
//! [`CheckId::Device`]: crate::scheduler::CheckId::Device

pub mod health;
pub mod iftable;
pub mod ip_sla;
pub mod look;
pub mod neighbors;
mod parts;
pub mod port_check;
pub mod port_extras;
pub mod port_poll;
pub mod ports;
pub mod printer;
pub mod profiles;
pub mod qos;
pub mod roles;
pub mod single;
pub mod tables;
pub mod traffic;
pub mod trend;
pub mod tunnels;
pub mod uptime;
pub mod values;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use sentinel_profiles::format::{Limits, Recommend, State};
use sentinel_profiles::library::GENERIC;
use sentinel_snmp::{self as snmp, Device, Hello, Login, Snmp, SnmpError};
use sentinel_state::threshold::Memory;
use sentinel_state::{ServiceState, Timestamp};
use sentinel_store::audit::{Actor, Origin};
use sentinel_store::metrics::Kind;
use sentinel_store::snmp_devices::Uptime;
use sentinel_store::{
    Store, StoreError, credentials as saved, device_offers, interfaces, problems, snmp_devices,
};
use serde_json::{Value, json};

use crate::folders::resolve::InheritedDef;
use crate::ingest::{CheckResult, Measured, Verdict};
use crate::probes::ParamErrors;
use crate::rules::{self, Check, Evaluator};
use crate::scheduler::{CheckSpec, CollectFuture, Collected, Collector, DeviceSpec};
use crate::secrets::KeyRing;
use crate::services::{ServiceInput, ServiceKind, Services};
use health::{Health, Sample};
use port_check::{METRICS, PortNow};
use port_extras::Extras;
use port_poll::{Asked, Polled, Ports};
use trend::{Graph, Past};
use values::{Reading, Values};

/// The part that is whether SNMP answers.
pub const ANSWERS: &str = "answers";
/// What that check is called unless someone names it otherwise.
pub const ANSWERS_NAME: &str = "SNMP answers";

/// The part that is one port: `instance` is its id.
pub const PORT: &str = "port";

/// The part that is whether it started again.
pub const RESTART: &str = "restart";
/// What that check is called unless someone names it otherwise.
pub const RESTART_NAME: &str = "Restarted";
/// The part that is one value of its health: `metric` and `instance`.
pub const HEALTH: &str = "health";

/// What a value of its health usually is, in the settings of a check. The
/// first poll writes it down; without it the next one does.
pub const USUAL: &str = "usual";

/// "Last worked" and "last failed" of a credential are written this often at
/// most: many devices use the same one.
const NOTE_EVERY: Duration = Duration::from_secs(60);
/// A quiet device that has accepted a credential is asked with only that one,
/// except every so many polls.
const TRY_ALL_EVERY: u32 = 10;
/// What a device is is read again this often, and when it says that it is
/// another.
const LOOK_EVERY: Duration = Duration::from_secs(4 * 3600);

/// So many devices are asked for their MAC and ARP tables at once.
const TABLES_AT_ONCE: usize = 8;
/// One without such tables is asked again after so many full reads.
const NO_TABLES: u32 = 12;

/// Something is gone when so many polls in a row did not find it, though
/// everything was read. What a device offers is another after as many.
const SURE: u32 = 3;
/// How many of those that are gone are named.
const NAMED: usize = 5;

/// How much of what is written on a port goes into the name of its check.
const MOST_SAID: usize = 64;

/// Longer than any level waits, in seconds.
const LONG_AGO: i64 = 2 * 86_400;

/// The check that says how often a device is asked, for all of them.
pub const ASKED: Check<'static> = Check {
    name: ANSWERS_NAME,
    kind: "snmp",
    port_role: None,
};

/// Checks the settings of an `snmp` check.
pub fn check_params(params: &Value) -> Result<(), ParamErrors> {
    let has = |n: usize| params.as_object().is_some_and(|p| p.len() == n);
    let text = |key: &str| params.get(key).and_then(Value::as_str);
    let known = match part(params) {
        ANSWERS | RESTART => has(1),
        single::VALUE => return single::Settings::parse(params).map(drop),
        HEALTH => {
            let is_metric = |m: &str| {
                (1..=100).contains(&m.len())
                    && m.bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
            };
            let own = match params.get("levels") {
                None => Ok(false),
                Some(v) => own_levels(text("metric"), v).map(|()| true),
            };
            let own = own.map_err(|m| ParamErrors::from([("levels".to_owned(), m)]))?;
            let usual = params.get(USUAL);
            has(3 + usize::from(own) + usize::from(usual.is_some()))
                && usual.is_none_or(|u| u.as_str().is_some_and(|u| (1..=500).contains(&u.len())))
                && text("metric").is_some_and(is_metric)
                && text("instance").is_some_and(|i| i.len() <= 200)
        }
        PORT => {
            let own = params.get("levels");
            own.map_or(Ok(()), port_check::own_levels)
                .map_err(|m| ParamErrors::from([("levels".to_owned(), m)]))?;
            has(2 + usize::from(own.is_some())) && port_id(params).is_some()
        }
        _ => false,
    };
    if known {
        Ok(())
    } else {
        Err(ParamErrors::from([(
            "part".to_owned(),
            "Choose what to read.".to_owned(),
        )]))
    }
}

/// Checks levels that a check has of its own.
fn own_levels(metric: Option<&str>, levels: &Value) -> Result<(), String> {
    // Of a metric that has a setting they have to be possible too.
    if let Some(def) = metric.and_then(|m| InheritedDef::find(&rules::levels_key(m))) {
        return def
            .check(levels)
            .map(drop)
            .map_err(|m| format!("The levels: {m}."));
    }
    let limits: Limits =
        serde_json::from_value(levels.clone()).map_err(|_| "These are not levels.".to_owned())?;
    limits
        .wrong()
        .map_or(Ok(()), |w| Err(format!("The levels: {w}.")))
}

/// The metrics whose levels a check is judged by.
pub fn metrics(params: &Value) -> Vec<&str> {
    match part(params) {
        HEALTH => params.get("metric").and_then(Value::as_str).into_iter().collect(),
        PORT => METRICS.to_vec(),
        _ => Vec::new(),
    }
}

/// The levels that a check has of its own for a metric.
pub fn own<'a>(params: &'a Value, metric: &str) -> Option<&'a Value> {
    let levels = params.get("levels")?;
    if part(params) == PORT {
        levels.get(metric)
    } else {
        Some(levels)
    }
}

/// The id of the port that a check is about.
pub fn port_id(params: &Value) -> Option<i64> {
    let id = params.get("instance").filter(|_| part(params) == PORT)?;
    id.as_str()?.parse().ok().filter(|id| *id > 0)
}

/// What a check of a port is called unless someone names it otherwise.
pub fn port_name(port: &str) -> String {
    format!("Interface {port}").chars().take(128).collect()
}

/// The same with what people wrote on the port: "Interface 0/26 (Camera)".
/// Not when that only repeats which port it is, as "Port 26" does.
pub fn full_port_name(p: &interfaces::Named) -> String {
    let bare = port_name(&p.name);
    let said = p.description.trim();
    let same = |other: &str| said.eq_ignore_ascii_case(other.trim());
    let number = said.rsplit(' ').next().unwrap_or_default();
    let factory = ["port", "interface", "ethernet"]
        .iter()
        .any(|w| same(&format!("{w} {number}")) && number.bytes().all(|b| b.is_ascii_digit() || b == b'/'));
    if said.is_empty() || factory || same(&p.name) || same(&p.long_name) {
        return bare;
    }
    let mut short: String = said.chars().take(MOST_SAID).collect();
    if short.len() < said.len() {
        short = format!("{}…", short.trim_end());
    }
    format!("{bare} ({short})").chars().take(128).collect()
}

/// A name of a port's check without what people wrote on the port, for
/// alert actions that name the check without it.
pub fn bare_port_name(name: &str) -> &str {
    name.split_once(" (")
        .filter(|(bare, rest)| bare.starts_with("Interface ") && rest.ends_with(')'))
        .map_or(name, |(bare, _)| bare)
}

/// The levels of a check by metric, without those that are left to the
/// device's profile: its own, or else what is set for it.
pub fn levels(eval: &Evaluator, host: i64, check: Check<'_>, params: &Value) -> BTreeMap<String, Limits> {
    let of = |metric: &str| match own(params, metric) {
        Some(own) => serde_json::from_value(own.clone()).ok(),
        None => eval.levels(host, check, metric),
    };
    metrics(params)
        .into_iter()
        .filter_map(|m| Some((m.to_owned(), of(m)?)))
        .collect()
}

/// The levels that a profile has for a metric, and its name.
pub fn profile_levels(profile: Option<&str>, metric: &str) -> Option<(String, Limits)> {
    let library = profiles::current();
    let profile = library.get(profile.unwrap_or(GENERIC))?;
    let mut checks = profile.checks.values().filter(|c| c.metric == metric);
    Some((profile.name.clone(), checks.find_map(|c| c.thresholds)?))
}

fn part(params: &Value) -> &str {
    params.get("part").and_then(Value::as_str).unwrap_or_default()
}

/// What is remembered of a device between polls. The credential is in the
/// database too, for after a restart.
#[derive(Debug, Clone, Default)]
struct Known {
    credential: Option<i64>,
    /// Polls without an answer in a row.
    quiet: u32,
    /// When what it is was read, and how it called itself then.
    looked: Option<(Instant, Hello)>,
    /// The id of its profile.
    profile: Option<String>,
    /// How long it has been up.
    up: Option<Uptime>,
}

struct Shared {
    store: Store,
    keys: Arc<KeyRing>,
    snmp: Snmp,
    known: Mutex<HashMap<i64, Known>>,
    /// Sign-ins that are ready, with what they were made from.
    logins: Mutex<HashMap<i64, (saved::Sealed, Login)>>,
    /// When something was last written about a credential: worked, failed.
    noted: Mutex<HashMap<(i64, bool), Instant>>,
    values: Values,
    ports: Mutex<HashMap<i64, Arc<tokio::sync::Mutex<Ports>>>>,
    health: Mutex<HashMap<i64, Arc<tokio::sync::Mutex<Health>>>>,
    extras: Mutex<HashMap<i64, Arc<tokio::sync::Mutex<Extras>>>>,
    /// For values someone chose.
    counters: Mutex<HashMap<i64, single::Counters>>,
    /// What is remembered of the checks of a host.
    checks: Mutex<HashMap<i64, Remembered>>,
    /// Checks that got another name, by the one they had, until the
    /// scheduler knows.
    renamed: Mutex<HashMap<i64, HashMap<String, String>>>,
    offered: Mutex<HashMap<i64, Offers>>,
    /// Held while the tables of a device are read, with how many full reads
    /// to leave out, as it has none.
    tables: Mutex<HashMap<i64, Arc<tokio::sync::Mutex<u32>>>>,
    tables_turn: Arc<tokio::sync::Semaphore>,
    /// The profiles that all of this was worked out with
    /// ([`profiles::generation`]).
    generation: AtomicU64,
}

/// What is remembered of the checks of a device, by their names.
#[derive(Debug, Default)]
struct Remembered {
    /// For their levels.
    levels: HashMap<String, Memory>,
    /// How many polls in a row did not find what they look at.
    missing: HashMap<String, u32>,
    /// What was before, for those that compare with it.
    past: HashMap<String, Past>,
}

impl Remembered {
    /// The same for a check that is called otherwise now.
    fn rename(&mut self, old: &str, new: &str) {
        let of = |key: &str| port_check::owner(key) == old;
        for key in self.levels.keys().filter(|k| of(k)).cloned().collect::<Vec<_>>() {
            if let Some(m) = self.levels.remove(&key) {
                self.levels.insert(key.replacen(old, new, 1), m);
            }
        }
        if let Some(n) = self.missing.remove(old) {
            self.missing.insert(new.to_owned(), n);
        }
        if let Some(p) = self.past.remove(old) {
            self.past.insert(new.to_owned(), p);
        }
    }
}

/// What a device offers, as it was written down.
#[derive(Debug, Default)]
struct Offers {
    there: BTreeSet<device_offers::Key>,
    /// What it offers since a few polls, and how many.
    other: Option<(BTreeSet<device_offers::Key>, u32)>,
}

/// Reads devices over SNMP.
#[derive(Clone)]
pub struct SnmpCollector(Arc<Shared>);

impl SnmpCollector {
    /// Over this database; `keys` opens the credentials.
    pub fn new(store: Store, keys: Arc<KeyRing>, snmp: Snmp) -> Self {
        Self(Arc::new(Shared {
            store,
            keys,
            snmp,
            known: Mutex::default(),
            logins: Mutex::default(),
            noted: Mutex::default(),
            values: Values::default(),
            ports: Mutex::default(),
            health: Mutex::default(),
            extras: Mutex::default(),
            counters: Mutex::default(),
            checks: Mutex::default(),
            renamed: Mutex::default(),
            offered: Mutex::default(),
            tables: Mutex::default(),
            tables_turn: Arc::new(tokio::sync::Semaphore::new(TABLES_AT_ONCE)),
            generation: AtomicU64::new(profiles::generation()),
        }))
    }
}

impl SnmpCollector {
    /// Makes time go by for the ports of a device, for tests that cannot
    /// wait for a minute.
    #[doc(hidden)]
    pub async fn pass(&self, host: i64, time: Duration) {
        let ports = lock(&self.0.ports).entry(host).or_default().clone();
        ports.lock().await.pass(time);
    }

    /// Waits until the tables of a device were read, for tests.
    #[doc(hidden)]
    pub async fn tables_read(&self, host: i64) {
        let slot = lock(&self.0.tables).get(&host).cloned();
        if let Some(slot) = slot {
            drop(slot.lock().await);
        }
    }
}

impl Collector for SnmpCollector {
    fn collect(&self, spec: &CheckSpec, timeout: Duration) -> CollectFuture {
        let (shared, spec) = (self.0.clone(), spec.clone());
        Box::pin(async move { shared.poll(&spec, timeout).await })
    }
}

/// Which credentials to try, in order. The one the device accepted last comes
/// first. While the device is quiet it is the only one: a dead device costs
/// one wait instead of one for each. Now and then all are tried, as the
/// community may have been changed.
fn order(usable: &[i64], known: &Known) -> Vec<i64> {
    let Some(first) = known.credential.filter(|c| usable.contains(c)) else {
        return usable.to_vec();
    };
    if known.quiet % TRY_ALL_EVERY != 1 {
        return vec![first];
    }
    let rest = usable.iter().copied().filter(|c| *c != first);
    std::iter::once(first).chain(rest).collect()
}

/// Why a device could not be read, in words.
type Why = String;

impl Shared {
    async fn poll(self: &Arc<Self>, spec: &CheckSpec, timeout: Duration) -> Collected {
        let at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
            .unwrap_or_default();
        let mut device = spec.device.clone().unwrap_or_default();
        self.with_new_names(spec.host_id, &mut device);
        self.with_new_profiles();
        let known = self.known(spec.host_id).await;
        let opened = self.open(spec, &device, &known, timeout).await;
        if let Ok(mut all) = self.known.lock() {
            let k = all.entry(spec.host_id).or_default();
            match &opened {
                Ok((credential, ..)) => {
                    k.credential = Some(*credential);
                    k.quiet = 0;
                }
                Err(_) => k.quiet = k.quiet.saturating_add(1),
            }
        }
        let ok = opened.is_ok();
        let mut readings: Vec<Reading> = Vec::new();
        let mut samples: Samples = Ok(Vec::new());
        let mut ports = Ok(HashMap::new());
        let mut single = Ok(HashMap::new());
        let opened = match opened {
            Ok((_, mut reading, hello)) => {
                self.uptime(spec.host_id, &hello, at).await;
                self.look(spec.host_id, &mut reading, &hello, at).await;
                let watched: HashSet<(String, String)> =
                    device.checks.iter().filter_map(|c| wants(&c.params)).collect();
                match self.health(spec.host_id, &mut reading, &mut readings).await {
                    (all, Ok(())) => {
                        if let Err(e) = self.offer(spec.host_id, &all, at).await {
                            tracing::warn!(error = %e, host_id = spec.host_id, "keeping what a device offers failed");
                        }
                        samples = Ok(all);
                    }
                    (all, Err(e)) => {
                        tracing::debug!(error = %e, host_id = spec.host_id, "the health of a device was read in part");
                        samples = Err((all, e.to_string()));
                    }
                }
                let (Ok(all) | Err((all, _))) = &samples;
                readings
                    .extend(all.iter().filter_map(|s| {
                        s.reading(watched.contains(&(s.metric.clone(), s.instance.clone())))
                    }));
                single = self.single(spec.host_id, &device, &mut reading).await;
                ports = match self.ports(spec.host_id, &device, &mut reading, &hello, at).await {
                    Ok(polled) => {
                        readings.extend(polled.readings);
                        if polled.all {
                            self.watch(spec.host_id, &device.watch).await;
                            self.read_tables(spec.host_id, &reading, at);
                            if let Err(e) = self.name_ports(spec.host_id).await {
                                tracing::warn!(error = %e, host_id = spec.host_id, "naming the checks of ports failed");
                            }
                            self.with_new_names(spec.host_id, &mut device);
                        }
                        Ok(polled.now)
                    }
                    Err(e) => {
                        tracing::warn!(error = %e, host_id = spec.host_id, "reading the ports of a device failed");
                        Err(e.to_string())
                    }
                };
                Ok(hello)
            }
            Err(e) => Err(e),
        };
        if !readings.is_empty()
            && let Err(e) = self.values.keep(&self.store, spec.host_id, at, &readings).await
        {
            tracing::warn!(error = %e, host_id = spec.host_id, "keeping the values of a device failed");
        }
        let up = lock(&self.known).get(&spec.host_id).and_then(|k| k.up.clone());
        self.recall(spec.host_id, at).await;
        self.usual(spec.host_id, &device, &samples).await;
        self.before(spec.host_id, &device, &samples, &ports, at).await;
        let findings = {
            let mut checks = lock(&self.checks);
            let mem = checks.entry(spec.host_id).or_default();
            let there = |name: &str| device.checks.iter().any(|c| c.name == name);
            mem.levels.retain(|key, _| there(port_check::owner(key)));
            mem.missing.retain(|name, _| there(name));
            mem.past.retain(|name, _| there(name));
            let read = Read {
                samples: &samples,
                ports: &ports,
                single: &single,
                up: up.as_ref(),
                lost: &self.lost(spec.host_id),
            };
            judge(&device, opened, &read, at, mem)
        };
        let results = findings
            .into_iter()
            .map(|f| CheckResult {
                host_id: spec.host_id,
                service: f.service,
                at,
                verdict: f.verdict,
                output: f.output,
                values: f.values,
                passive: false,
            })
            .chain(values::graphs(spec.host_id, at, &readings))
            .collect();
        Collected { ok, results }
    }

    /// What it means when something is not listed any more, by metric.
    fn lost(&self, host: i64) -> HashMap<String, ServiceState> {
        let profile = lock(&self.known).get(&host).and_then(|k| k.profile.clone());
        let library = profiles::current();
        let profile = library.get(profile.as_deref().unwrap_or(GENERIC));
        let checks = profile.into_iter().flat_map(|p| p.checks.values());
        checks
            .filter_map(|c| match c.lost? {
                State::Critical => Some((c.metric.clone(), ServiceState::Critical)),
                _ => Some((c.metric.clone(), ServiceState::Warning)),
            })
            .collect()
    }

    /// Writes down what is usual, for checks that do not know yet.
    async fn usual(&self, host: i64, device: &DeviceSpec, samples: &Samples) {
        let (Ok(all) | Err((all, _))) = samples;
        for c in device.checks.iter().filter(|c| c.params.get(USUAL).is_none()) {
            let Some(want) = wants(&c.params) else { continue };
            let found = all
                .iter()
                .find(|s| (&s.metric, &s.instance) == (&want.0, &want.1));
            let Some((State::Ok, now)) = found.filter(|s| s.usual).and_then(|s| s.word.as_ref()) else {
                continue;
            };
            let written = async {
                let mut conn = self.store.pool().acquire().await?;
                sentinel_store::services::set_usual(&mut conn, host, &c.name, now).await
            };
            if let Err(e) = written.await {
                tracing::warn!(error = %e, host_id = host, "keeping what is usual failed");
            }
        }
    }

    /// Reads what was before, for checks that compare with it.
    async fn before(
        &self,
        host: i64,
        device: &DeviceSpec,
        samples: &Samples,
        ports: &Result<HashMap<i64, Option<PortNow>>, Why>,
        at: i64,
    ) {
        let (Ok(all) | Err((all, _))) = samples;
        let mut due: Vec<(&str, Limits, Graph, Past, bool)> = Vec::new();
        {
            let checks = lock(&self.checks);
            let mem = checks.get(&host);
            for c in &device.checks {
                let (limits, graph) = if let Some((metric, instance)) = wants(&c.params) {
                    let own = c.levels.get(&metric).copied();
                    let found = all
                        .iter()
                        .find(|s| (&s.metric, &s.instance) == (&metric, &instance));
                    let Some(s) = found else { continue };
                    let graph = Graph {
                        metrics: vec![metric],
                        instance,
                        factor: 1.0,
                    };
                    (s.levels(own), graph)
                } else if let Some(id) = port_id(&c.params) {
                    let now = ports.as_ref().ok().and_then(|p| p.get(&id)?.as_ref());
                    let Some(bps) = now.and_then(|n| n.seen.speed_bps).filter(|b| *b > 0) else {
                        continue;
                    };
                    let graph = Graph {
                        metrics: vec!["port.in".to_owned(), "port.out".to_owned()],
                        instance: id.to_string(),
                        #[expect(clippy::cast_precision_loss, reason = "speeds are far below 2^52")]
                        factor: 100.0 / bps as f64,
                    };
                    (c.levels.get(port_check::USED).copied().unwrap_or_default(), graph)
                } else {
                    continue;
                };
                let past = mem.and_then(|m| m.past.get(&c.name)).cloned().unwrap_or_default();
                if past.due(&limits, at) {
                    let bad = mem
                        .and_then(|m| m.levels.get(&c.name))
                        .and_then(|m| m.level_state);
                    due.push((&c.name, limits, graph, past, bad == Some(ServiceState::Warning)));
                }
            }
        }
        if due.is_empty() {
            return;
        }
        let read = async {
            let mut conn = self.store.pool().acquire().await?;
            for (_, limits, graph, past, bad) in &mut due {
                past.read(&mut conn, host, graph, limits, at, *bad).await?;
            }
            Ok::<_, StoreError>(())
        };
        if let Err(e) = read.await {
            tracing::warn!(error = %e, host_id = host, "reading what values were before failed");
            return;
        }
        let mut checks = lock(&self.checks);
        let mem = checks.entry(host).or_default();
        mem.past.extend(
            due.into_iter()
                .map(|(name, _, _, past, _)| (name.to_owned(), past)),
        );
    }

    /// Before the first poll after a start: a check that was in trouble is
    /// so still, without waiting out its minutes again.
    async fn recall(&self, host: i64, at: i64) {
        if lock(&self.checks).contains_key(&host) {
            return;
        }
        let kept = async {
            let mut conn = self.store.pool().acquire().await?;
            let gone = device_offers::gone(&mut conn, host).await?;
            Ok::<_, StoreError>((problems::troubled(&mut conn, host).await?, gone))
        };
        let (kept, gone) = match kept.await {
            Ok(kept) => kept,
            Err(e) => {
                tracing::warn!(error = %e, host_id = host, "reading how checks were failed");
                return;
            }
        };
        let state = |word: &str| match word {
            "WARNING" => Some(ServiceState::Warning),
            "CRITICAL" => Some(ServiceState::Critical),
            _ => None,
        };
        let memory = kept.into_iter().filter_map(|(name, word)| {
            let memory = Memory {
                level_state: Some(state(&word)?),
                breach_since: Some(Timestamp(at - LONG_AGO)),
                ..Memory::default()
            };
            Some((name, memory))
        });
        let remembered = Remembered {
            levels: memory.collect(),
            missing: gone.into_iter().map(|g| (g.name, SURE)).collect(),
            past: HashMap::new(),
        };
        lock(&self.checks).entry(host).or_insert(remembered);
    }

    /// Writes down what the device offers, when that is another thing for a
    /// few polls: one answer without a part says little.
    async fn offer(&self, host: i64, samples: &[Sample], at: i64) -> Result<(), StoreError> {
        let mut now: BTreeMap<device_offers::Key, device_offers::Offered> = BTreeMap::new();
        for s in samples {
            let key = (s.metric.clone(), s.instance.clone());
            now.entry(key).or_insert_with(|| device_offers::Offered {
                metric: s.metric.clone(),
                instance: s.instance.clone(),
                name: s.name.clone(),
                recommend: match s.recommend {
                    Recommend::Watch => "watch",
                    Recommend::Graph => "graph",
                    Recommend::Offer => "offer",
                },
            });
        }
        let keys: BTreeSet<_> = now.keys().cloned().collect();
        let known = lock(&self.offered).contains_key(&host);
        let mut sure = false;
        if !known {
            let mut conn = self.store.pool().acquire().await?;
            let there = device_offers::there(&mut conn, host).await?;
            // Its names may be others in this version of Sentinel.
            sure = there.is_empty() || there == keys;
            lock(&self.offered).insert(host, Offers { there, other: None });
        }
        if !sure {
            let mut all = lock(&self.offered);
            let o = all.entry(host).or_default();
            if o.there == keys {
                o.other = None;
                return Ok(());
            }
            let polls = match o.other.take() {
                Some((other, n)) if other == keys => n + 1,
                _ => 1,
            };
            o.other = Some((keys.clone(), polls));
            if polls < SURE {
                return Ok(());
            }
        }
        let offered: Vec<_> = now.into_values().collect();
        let mut tx = self.store.pool().begin().await?;
        device_offers::sync(&mut tx, host, &offered, at).await?;
        tx.commit().await?;
        let written = Offers {
            there: keys,
            other: None,
        };
        lock(&self.offered).insert(host, written);
        Ok(())
    }

    /// Notices when the device started again.
    async fn uptime(&self, host: i64, hello: &Hello, at: i64) {
        let told = {
            let mut all = lock(&self.known);
            let Some(k) = all.get_mut(&host) else { return };
            let Some(told) = uptime::tell(k.up.as_ref(), hello, at) else {
                k.up = None;
                return;
            };
            if told.again {
                // It may run another version now.
                k.looked = None;
            }
            // What is written down is what the next one is compared with,
            // so that both see the same.
            if told.write {
                k.up = Some(told.now.clone());
            }
            told
        };
        if !told.write {
            return;
        }
        let written = async {
            let mut conn = self.store.pool().acquire().await?;
            snmp_devices::set_uptime(&mut conn, host, &told.now).await
        };
        if let Err(e) = written.await {
            tracing::warn!(error = %e, host_id = host, "keeping the uptime of a device failed");
        }
    }

    /// When someone changed a profile, everything that was worked out from
    /// the old ones is dropped, and each device is looked at again.
    fn with_new_profiles(&self) {
        let now = profiles::generation();
        if self.generation.swap(now, Ordering::Relaxed) == now {
            return;
        }
        lock(&self.health).clear();
        for k in lock(&self.known).values_mut() {
            k.looked = None;
        }
    }

    /// Reads how the device is, as its profile says.
    async fn health(
        &self,
        host: i64,
        device: &mut Device,
        notes: &mut Vec<Reading>,
    ) -> (Vec<Sample>, Result<(), SnmpError>) {
        let profile = lock(&self.known).get(&host).and_then(|k| k.profile.clone());
        let library = profiles::current();
        let profile = profile.and_then(|p| library.get(&p));
        let Some(profile) = profile.or_else(|| library.get(GENERIC)) else {
            return (Vec::new(), Ok(()));
        };
        let health = lock(&self.health).entry(host).or_default().clone();
        let mut health = health.lock().await;
        let read = health.read(device, profile).await;
        notes.append(&mut health.notes);
        read
    }

    /// Reads the values that someone chose.
    async fn single(
        &self,
        host: i64,
        spec: &DeviceSpec,
        device: &mut Device,
    ) -> Result<HashMap<String, single::Got>, Why> {
        let checks: Vec<(String, single::Settings)> = spec
            .checks
            .iter()
            .filter(|c| part(&c.params) == single::VALUE)
            .filter_map(|c| Some((c.name.clone(), single::Settings::parse(&c.params).ok()?)))
            .collect();
        let mut counters = lock(&self.counters).remove(&host).unwrap_or_default();
        let got = single::read(device, &checks, &mut counters).await;
        if !counters.is_empty() {
            lock(&self.counters).insert(host, counters);
        }
        got.map_err(|e| e.to_string())
    }

    /// Reads the ports.
    async fn ports(
        &self,
        host: i64,
        spec: &DeviceSpec,
        device: &mut Device,
        hello: &Hello,
        at: i64,
    ) -> Result<Polled, port_poll::PortError> {
        let known = lock(&self.ports).entry(host).or_default().clone();
        let mut known = known.lock().await;
        let watched = spec.checks.iter().filter_map(|c| port_id(&c.params)).collect();
        let profile = lock(&self.known).get(&host).and_then(|k| k.profile.clone());
        let role = profile.and_then(|p| profiles::current().get(&p)?.facts.role.clone());
        let gateway = role.is_some_and(|r| r == "firewall" || r == "router");
        let asked = Asked { watched, gateway };
        let mut polled = known.poll(&self.store, host, at, device, hello, &asked).await?;
        let extras = lock(&self.extras).entry(host).or_default().clone();
        let mut extras = extras.lock().await;
        if polled.all {
            // Not worth losing the ports for.
            match extras
                .read(device, hello.object_id.as_ref(), &known.places())
                .await
            {
                Ok(readings) => polled.readings.extend(readings),
                Err(e) => tracing::debug!(error = %e, host_id = host, "optics and PoE were not read"),
            }
        }
        for (id, now) in &mut polled.now {
            if let Some(now) = now {
                now.trouble = extras.trouble(*id);
            }
        }
        Ok(polled)
    }

    /// Reads the MAC and ARP tables, after this poll and next to those that
    /// follow: they can take minutes.
    fn read_tables(self: &Arc<Self>, host: i64, device: &Device, at: i64) {
        let slot = lock(&self.tables).entry(host).or_default().clone();
        // Still at it since the last time.
        let Ok(mut leave_out) = slot.try_lock_owned() else {
            return;
        };
        if *leave_out > 0 {
            *leave_out -= 1;
            return;
        }
        let (to, login) = device.again();
        let shared = Arc::clone(self);
        tokio::spawn(async move {
            let Ok(_turn) = shared.tables_turn.acquire().await else {
                return;
            };
            let snmp = shared.snmp.clone();
            match tables::read(&shared.store, host, &tables::Ask { snmp, to, login }, at).await {
                Ok(true) => {}
                Ok(false) => *leave_out = NO_TABLES,
                Err(e) => tracing::debug!(error = %e, host_id = host, "the MAC or ARP table was not read"),
            }
        });
    }

    /// Gives a check to ports that are for something that matters. None is
    /// ever taken away: a port that is for something else now may be one
    /// that lost its neighbor.
    async fn watch(&self, host: i64, roles: &[String]) {
        let ports = async {
            let mut conn = self.store.pool().acquire().await?;
            interfaces::unwatched(&mut conn, host, roles).await
        };
        let ports = match ports.await {
            Ok(ports) => ports,
            Err(e) => {
                tracing::warn!(error = %e, host_id = host, "finding ports to watch failed");
                return;
            }
        };
        let services = Services::new(self.store.clone(), Arc::clone(&self.keys));
        for port in ports {
            let (id, name) = (port.id, full_port_name(&port));
            let input = ServiceInput {
                name: name.clone(),
                kind: ServiceKind::Snmp,
                params: json!({"part": PORT, "instance": id.to_string()}),
                secrets: Default::default(),
            };
            let (actor, origin) = (Actor::system("ports"), Origin::default());
            let added = async {
                let mut tx = self.store.pool().begin().await?;
                services.create_in(&mut tx, host, &input, &actor, &origin).await?;
                interfaces::set_check_name(&mut tx, id, &name).await?;
                tx.commit().await.map_err(crate::services::ServiceError::from)
            };
            // Someone has another check with this name: it stays as it is.
            if let Err(e) = added.await {
                tracing::debug!(error = %e, host_id = host, port = id, "a port got no check");
            }
        }
    }

    /// Checks are asked for by the names they have now.
    fn with_new_names(&self, host: i64, device: &mut Arc<DeviceSpec>) {
        let mut all = lock(&self.renamed);
        let Some(renamed) = all.get_mut(&host) else { return };
        renamed.retain(|old, _| device.checks.iter().any(|c| c.name == *old));
        if renamed.is_empty() {
            all.remove(&host);
            return;
        }
        for c in &mut Arc::make_mut(device).checks {
            if let Some(new) = renamed.get(&c.name) {
                c.name.clone_from(new);
            }
        }
    }

    /// Gives the checks of ports the names that people wrote on the ports,
    /// and follows them. A name that someone typed stays.
    async fn name_ports(&self, host: i64) -> Result<(), StoreError> {
        let mut conn = self.store.pool().acquire().await?;
        let ports = interfaces::with_check(&mut conn, host).await?;
        drop(conn);
        let services = Services::new(self.store.clone(), Arc::clone(&self.keys));
        let (actor, origin) = (Actor::system("ports"), Origin::default());
        for p in ports {
            let Some((id, old)) = &p.check else { continue };
            let ours = p.check_name.clone().unwrap_or_else(|| port_name(&p.name));
            let new = full_port_name(&p);
            if *old != ours || *old == new {
                continue;
            }
            match services.rename(*id, old, &new, &actor, &origin).await {
                Ok(true) => {}
                Ok(false) => continue,
                // Someone has another check with this name.
                Err(e) => {
                    tracing::debug!(error = %e, host_id = host, port = p.id, "the check of a port keeps its name");
                    continue;
                }
            }
            let mut conn = self.store.pool().acquire().await?;
            interfaces::set_check_name(&mut conn, p.id, &new).await?;
            drop(conn);
            lock(&self.renamed)
                .entry(host)
                .or_default()
                .insert(old.clone(), new.clone());
            if let Some(mem) = lock(&self.checks).get_mut(&host) {
                mem.rename(old, &new);
            }
        }
        Ok(())
    }

    /// Reads what the device is, when it is time.
    async fn look(&self, host: i64, device: &mut Device, hello: &Hello, at: i64) {
        let due = lock(&self.known)
            .get(&host)
            .and_then(|k| k.looked.as_ref())
            .is_none_or(|(when, then)| {
                when.elapsed() >= LOOK_EVERY
                    || (&then.object_id, &then.description, &then.name)
                        != (&hello.object_id, &hello.description, &hello.name)
            });
        if !due {
            return;
        }
        let kept = match look::look(device, &profiles::current(), true).await {
            Ok(found) => {
                let kept = look::keep(&self.store, host, &found, at).await;
                kept.map(|()| found.profile).map_err(|e| e.to_string())
            }
            Err(e) => Err(e.to_string()),
        };
        match kept {
            Ok(profile) => {
                if let Some(k) = lock(&self.known).get_mut(&host) {
                    k.looked = Some((Instant::now(), hello.clone()));
                    k.profile = Some(profile);
                }
            }
            // The next poll tries again.
            Err(e) => tracing::warn!(error = %e, host_id = host, "reading what a device is failed"),
        }
    }

    async fn known(&self, host: i64) -> Known {
        if let Some(k) = lock(&self.known).get(&host) {
            return k.clone();
        }
        let kept = async {
            let mut conn = self.store.pool().acquire().await?;
            let credential = snmp_devices::credential(&mut conn, host).await?;
            Ok::<_, StoreError>((credential, snmp_devices::uptime(&mut conn, host).await?))
        };
        // Without it all are tried: slower, not wrong.
        let (credential, up) = kept.await.unwrap_or_default();
        let known = Known {
            credential,
            up,
            quiet: 0,
            looked: None,
            profile: None,
        };
        lock(&self.known).insert(host, known.clone());
        known
    }

    /// Finds a credential the device accepts. Returns it with the device,
    /// ready for the rest of the poll.
    async fn open(
        &self,
        spec: &CheckSpec,
        device: &DeviceSpec,
        known: &Known,
        timeout: Duration,
    ) -> Result<(i64, Device, Hello), Why> {
        let target = spec
            .target
            .as_deref()
            .ok_or("The host has no address or DNS name.")?;
        if device.credentials.is_empty() {
            return Err(
                "No SNMP credential is set for this host, or none that may be used on it.".to_owned(),
            );
        }
        let started = Instant::now();
        let address = sentinel_probes::resolve(target, Duration::from_secs(5).min(timeout / 2))
            .await
            .map_err(|e| format!("{e}."))?;
        let to = SocketAddr::new(address, device.port);
        let order = order(&device.credentials, known);
        let logins = self
            .logins(&order)
            .await
            .map_err(|e| format!("The credentials could not be read: {e}"))?;
        // Asking twice is for a lost message, not for a device that has
        // been quiet for a while, nor for finding the right credential.
        let retries = u32::from(known.quiet == 0 && order.len() == 1);
        let mut failed: Option<SnmpError> = None;
        for id in &order {
            let Some(login) = logins.get(id) else { continue };
            let left = timeout.saturating_sub(started.elapsed() + Duration::from_secs(1));
            let limits = snmp::Limits {
                retries,
                deadline: left.min(snmp::Limits::default().deadline),
                ..snmp::Limits::default()
            };
            let got = match login {
                Ok(login) => self.greet(to, login, limits).await,
                Err(e) => Err(e.clone()),
            };
            match got {
                Ok((device, hello)) => {
                    self.note(*id, spec.host_id, None, known.credential != Some(*id))
                        .await;
                    return Ok((*id, device, hello));
                }
                Err(e) => {
                    self.note(*id, spec.host_id, Some(&e), false).await;
                    // What a device said beats the silence that a wrong
                    // community gets.
                    if failed.as_ref().is_none_or(|f| !f.answered()) {
                        failed = Some(e);
                    }
                }
            }
        }
        Err(failed.map_or_else(
            || "The credentials of this host are gone.".to_owned(),
            |e| e.to_string(),
        ))
    }

    /// Asks who is there. An error is an answer too, unless it is about the
    /// sign-in.
    async fn greet(
        &self,
        to: SocketAddr,
        login: &Login,
        limits: snmp::Limits,
    ) -> Result<(Device, Hello), SnmpError> {
        let mut device = self.snmp.device(to, login, limits).await?;
        let hello = match device.hello().await {
            Err(e) if e.answered() && !e.sign_in() => Hello::default(),
            other => other?,
        };
        Ok((device, hello))
    }

    /// The sign-ins for these credentials. Those that did not change since
    /// the last time are at hand: making one takes a while.
    async fn logins(&self, ids: &[i64]) -> Result<HashMap<i64, Result<Login, SnmpError>>, StoreError> {
        let mut conn = self.store.pool().acquire().await?;
        let all = saved::sealed(&mut conn, ids).await?;
        drop(conn);
        let mut out = HashMap::with_capacity(all.len());
        for c in all {
            let ready = lock(&self.logins)
                .get(&c.id)
                .filter(|(from, _)| *from == c)
                .map(|(_, login)| login.clone());
            let id = c.id;
            let login = if let Some(login) = ready {
                Ok(login)
            } else {
                let made = crate::credentials::login_of(&self.keys, &c);
                if let Ok(login) = &made {
                    lock(&self.logins).insert(id, (c, login.clone()));
                }
                made
            };
            out.insert(id, login);
        }
        Ok(out)
    }

    /// Writes down how a credential did. `new`: the device accepted another
    /// one before.
    async fn note(&self, credential: i64, host: i64, error: Option<&SnmpError>, new: bool) {
        let due = {
            let mut noted = lock(&self.noted);
            let key = (credential, error.is_none());
            let due = noted.get(&key).is_none_or(|t| t.elapsed() >= NOTE_EVERY);
            if due {
                noted.insert(key, Instant::now());
            }
            due
        };
        if !due && !new {
            return;
        }
        let written = async {
            let mut conn = self.store.pool().acquire().await?;
            match error {
                None if due => saved::worked(&mut conn, credential, host).await?,
                None => {}
                Some(e) => saved::failed(&mut conn, credential, host, &e.to_string()).await?,
            }
            if new {
                snmp_devices::answered(&mut conn, host, credential).await?;
            }
            Ok::<_, StoreError>(())
        };
        if let Err(e) = written.await {
            tracing::warn!(error = %e, "noting how a credential did failed");
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What was read of a device's health: all of it, or a part and why not
/// more.
type Samples = Result<Vec<Sample>, (Vec<Sample>, Why)>;

/// The metric and the instance that a check of its health is about.
pub fn wants(params: &Value) -> Option<(String, String)> {
    let text = |key: &str| Some(params.get(key)?.as_str()?.to_owned());
    (part(params) == HEALTH).then(|| Some((text("metric")?, text("instance")?)))?
}

/// What was read of a device.
struct Read<'a> {
    samples: &'a Samples,
    /// Those that a check looks at, by id.
    ports: &'a Result<HashMap<i64, Option<port_check::PortNow>>, Why>,
    single: &'a Result<HashMap<String, single::Got>, Why>,
    up: Option<&'a Uptime>,
    /// What it means when something is not listed any more, by metric.
    lost: &'a HashMap<String, ServiceState>,
}

/// What a poll means for one check.
struct Finding {
    service: String,
    verdict: Verdict,
    output: String,
    values: Vec<Measured>,
}

/// The findings for all checks of a device. Whether it answers comes first,
/// so that the others find its problem when they look for their cause.
fn judge(
    device: &DeviceSpec,
    got: Result<Hello, Why>,
    read: &Read<'_>,
    at: i64,
    mem: &mut Remembered,
) -> Vec<Finding> {
    let Remembered {
        levels,
        missing,
        past,
    } = mem;
    let samples = read.samples;
    let (answers, others): (Vec<_>, Vec<_>) = device.checks.iter().partition(|c| part(&c.params) == ANSWERS);
    let mut out = Vec::with_capacity(device.checks.len());
    for c in answers {
        let (state, output, values) = match &got {
            Ok(hello) => {
                let ms = sentinel_probes::millis(hello.time);
                let output = match &hello.name {
                    Some(name) => format!("{name} answers in {ms:.0} ms."),
                    None => format!("Answers in {ms:.0} ms."),
                };
                let time = Measured {
                    metric: "response_time".to_owned(),
                    instance: String::new(),
                    kind: Kind::Gauge,
                    unit: "ms".to_owned(),
                    value: Some(ms),
                    text: None,
                };
                (ServiceState::Ok, output, vec![time])
            }
            Err(why) => (ServiceState::Critical, why.clone(), Vec::new()),
        };
        out.push(Finding {
            service: c.name.clone(),
            verdict: Verdict::Service(state),
            output,
            values,
        });
    }
    let answers = out.len();
    let mut gone: Vec<&str> = Vec::new();
    for c in others {
        // `None` when this poll cannot say.
        let mut there = Some(true);
        let mut lost = None;
        let mut values = Vec::new();
        let unknown = |text: &str| (ServiceState::Unknown, text.to_owned());
        let (state, output) = match (&got, wants(&c.params)) {
            (Err(_), _) => {
                there = None;
                unknown("Not known: the device does not answer over SNMP.")
            }
            (Ok(_), None) if part(&c.params) == RESTART => uptime::judge(read.up, at),
            (Ok(_), None) if part(&c.params) == PORT => match read.ports {
                Ok(ports) => {
                    let now = port_id(&c.params).and_then(|id| ports.get(&id));
                    if now.is_some_and(Option::is_none) {
                        continue;
                    }
                    let now = now.and_then(Option::as_ref);
                    there = Some(now.is_some() || port_id(&c.params).is_none());
                    match port_check::judge(now, &c.name, at, &c.levels, levels, past.get_mut(&c.name)) {
                        Some(said) => said,
                        None => continue,
                    }
                }
                Err(why) => {
                    there = None;
                    (ServiceState::Unknown, format!("It could not be read: {why}"))
                }
            },
            (Ok(_), None) if part(&c.params) == single::VALUE => {
                match (read.single, single::Settings::parse(&c.params)) {
                    (Ok(all), Ok(s)) => {
                        let mem = levels.entry(c.name.clone()).or_default();
                        let Some((state, output, kept)) = single::judge(&s, all.get(&c.name), at, mem) else {
                            continue;
                        };
                        values = kept;
                        (state, output)
                    }
                    (Err(why), _) => (ServiceState::Unknown, format!("It could not be read: {why}")),
                    (_, Err(_)) => unknown("Its settings are not right. Edit the service."),
                }
            }
            (Ok(_), None) => unknown("This version of Sentinel does not know what to read for this check."),
            (Ok(_), Some(want)) => {
                let (Ok(all) | Err((all, _))) = samples;
                let sample = all
                    .iter()
                    .find(|s| (&s.metric, &s.instance) == (&want.0, &want.1));
                match (sample, samples) {
                    (Some(s), _) => {
                        let own = c.levels.get(&want.0).copied();
                        let (state, output) = s.judge(
                            at,
                            own,
                            c.params.get(USUAL).and_then(Value::as_str),
                            levels.entry(c.name.clone()).or_default(),
                            past.get_mut(&c.name),
                        );
                        (state, health::more(s, output, all))
                    }
                    (None, Ok(_)) => {
                        there = Some(false);
                        lost = read.lost.get(&want.0).copied();
                        match lost {
                            Some(state) => (state, "Lost: the device does not list it any more.".to_owned()),
                            None => unknown("The device does not have this any more."),
                        }
                    }
                    (None, Err((_, why))) => {
                        there = None;
                        (ServiceState::Unknown, format!("It could not be read: {why}"))
                    }
                }
            }
        };
        let mut verdict = Verdict::Service(state);
        match there {
            Some(true) => {
                missing.remove(&c.name);
            }
            Some(false) => {
                let polls = missing.entry(c.name.clone()).or_default();
                *polls = polls.saturating_add(1).min(SURE);
                if *polls < SURE {
                    continue;
                }
                if lost.is_none() {
                    verdict = Verdict::Gone;
                    gone.push(&c.name);
                }
            }
            // It is gone still, as far as we know.
            None if missing.get(&c.name).is_some_and(|n| *n >= SURE) => continue,
            None => {}
        }
        out.push(Finding {
            service: c.name.clone(),
            verdict,
            output,
            values,
        });
    }
    if !gone.is_empty() {
        gone.sort_unstable();
        let more = gone.len().saturating_sub(NAMED);
        let mut names = gone[..gone.len() - more].join(", ");
        if more > 0 {
            names.push_str(&format!(" and {more} more"));
        }
        for f in &mut out[..answers] {
            if f.verdict == Verdict::Service(ServiceState::Ok) {
                f.verdict = Verdict::Service(ServiceState::Warning);
                f.output = format!("{} Not there any more: {names}.", f.output);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::scheduler::DeviceCheck;

    #[test]
    fn a_quiet_device_is_asked_once() {
        let of = |credential, quiet| {
            order(
                &[3, 5, 9],
                &Known {
                    credential,
                    quiet,
                    ..Known::default()
                },
            )
        };
        assert_eq!(of(None, 0), [3, 5, 9]);
        assert_eq!(of(None, 7), [3, 5, 9]);
        assert_eq!(of(Some(5), 0), [5]);
        assert_eq!(of(Some(5), 1), [5, 3, 9], "the community may be new");
        assert_eq!(of(Some(5), 2), [5]);
        assert_eq!(of(Some(5), 11), [5, 3, 9]);
        assert_eq!(of(Some(4), 0), [3, 5, 9], "not for this host any more");
    }

    #[test]
    fn whether_it_answers_comes_first() {
        let check = |name: &str, part: &str| DeviceCheck {
            name: name.to_owned(),
            params: json!({ "part": part }),
            levels: BTreeMap::new(),
        };
        let device = DeviceSpec {
            checks: vec![check("Interface 1", "port"), check(ANSWERS_NAME, ANSWERS)],
            ..DeviceSpec::default()
        };
        let got = judge(
            &device,
            Err("No answer.".to_owned()),
            &Read {
                samples: &Ok(Vec::new()),
                ports: &Ok(HashMap::new()),
                single: &Ok(HashMap::new()),
                up: None,
                lost: &HashMap::new(),
            },
            0,
            &mut Remembered::default(),
        );
        assert_eq!(got[0].service, ANSWERS_NAME);
        assert_eq!(
            (got[0].verdict, got[0].output.as_str()),
            (Verdict::Service(ServiceState::Critical), "No answer.")
        );
        assert_eq!(got[1].verdict, Verdict::Service(ServiceState::Unknown));
    }

    #[test]
    fn ports_are_called_as_people_do() {
        let of = |description: &str| {
            full_port_name(&interfaces::Named {
                name: "0/26".to_owned(),
                long_name: "Slot: 0 Port: 26".to_owned(),
                description: description.to_owned(),
                ..interfaces::Named::default()
            })
        };
        assert_eq!(of("Kitchen camera"), "Interface 0/26 (Kitchen camera)");
        for bare in ["", " ", "0/26", "port 26", "Port 0/26", "Slot: 0 Port: 26"] {
            assert_eq!(of(bare), "Interface 0/26", "{bare:?}");
        }
        let long = of(&"ab ".repeat(100));
        assert!(long.ends_with("…)") && long.chars().count() <= 128, "{long}");
        assert_eq!(bare_port_name(&of("Camera (old)")), "Interface 0/26");
        assert_eq!(bare_port_name("Backup (NAS)"), "Backup (NAS)");
    }

    #[test]
    fn settings() {
        assert!(check_params(&json!({"part": "answers"})).is_ok());
        assert!(check_params(&json!({"part": "port", "instance": "7"})).is_ok());
        assert!(check_params(&json!({"part": "health", "metric": "cpu_pct", "instance": ""})).is_ok());
        let usual = json!({"part": "health", "metric": "default_route", "instance": "", "usual": "wan1"});
        assert!(check_params(&usual).is_ok());
        for levels in [json!({}), json!({"high": {"warning": 70}, "for_minutes": 5})] {
            let params = json!({"part": "health", "metric": "cpu_pct", "instance": "", "levels": levels});
            assert!(check_params(&params).is_ok(), "{params}");
        }
        for bad in [
            json!({}),
            json!({"part": "port", "instance": "0"}),
            json!({"part": "port", "instance": "7", "x": 1}),
            json!({"part": "port", "instance": "7", "levels": {"cpu_pct": {}}}),
            json!({"part": "x"}),
            json!({"part": "answers", "x": 1}),
            json!({"part": "health", "metric": "cpu_pct"}),
            json!({"part": "health", "metric": "CPU load", "instance": ""}),
            json!({"part": "health", "metric": "cpu_pct", "instance": "", "levels": {"high": {"warning": 120}}}),
            json!({"part": "health", "metric": "cpu_pct", "instance": "", "levels": null}),
            json!({"part": "health", "metric": "voltage", "instance": "", "levels": {"high": {}}}),
            json!({"part": "answers", "levels": {}}),
            json!({"part": "health", "metric": "default_route", "instance": "", "usual": ""}),
            json!(3),
        ] {
            assert!(check_params(&bad).is_err(), "{bad}");
        }
    }
}
