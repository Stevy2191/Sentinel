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
pub mod look;
pub mod neighbors;
pub mod port_poll;
pub mod ports;
pub mod roles;
pub mod traffic;
pub mod uptime;
pub mod values;

use std::collections::{HashMap, HashSet};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use sentinel_profiles::format::Limits;
use sentinel_profiles::library::GENERIC;
use sentinel_snmp::{self as snmp, Device, Hello, Login, Snmp, SnmpError};
use sentinel_state::threshold::Memory;
use sentinel_state::{ServiceState, Timestamp};
use sentinel_store::metrics::Kind;
use sentinel_store::snmp_devices::Uptime;
use sentinel_store::{Store, StoreError, credentials as saved, problems, snmp_devices};
use serde_json::Value;

use crate::folders::resolve::InheritedDef;
use crate::ingest::{CheckResult, Measured, Verdict};
use crate::probes::ParamErrors;
use crate::rules::{self, Check, Evaluator};
use crate::scheduler::{CheckSpec, CollectFuture, Collected, Collector, DeviceSpec};
use crate::secrets::KeyRing;
use health::{Health, Sample};
use port_poll::{Asked, Ports};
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

/// "Last worked" and "last failed" of a credential are written this often at
/// most: many devices use the same one.
const NOTE_EVERY: Duration = Duration::from_secs(60);
/// A quiet device that has accepted a credential is asked with only that one,
/// except every so many polls.
const TRY_ALL_EVERY: u32 = 10;
/// What a device is is read again this often, and when it says that it is
/// another.
const LOOK_EVERY: Duration = Duration::from_secs(4 * 3600);

/// Longer than any level waits, in seconds.
const LONG_AGO: i64 = 2 * 86_400;

/// The check that says how often a device is asked, for all of them.
pub const ASKED: Check<'static> = Check {
    name: ANSWERS_NAME,
    kind: "snmp",
};

/// Checks the settings of an `snmp` check.
pub fn check_params(params: &Value) -> Result<(), ParamErrors> {
    let has = |n: usize| params.as_object().is_some_and(|p| p.len() == n);
    let text = |key: &str| params.get(key).and_then(Value::as_str);
    let known = match part(params) {
        ANSWERS | RESTART => has(1),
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
            has(3 + usize::from(own))
                && text("metric").is_some_and(is_metric)
                && text("instance").is_some_and(|i| i.len() <= 200)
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

/// The metric whose levels a check is judged by.
pub fn metric(params: &Value) -> Option<&str> {
    (part(params) == HEALTH).then(|| params.get("metric")?.as_str())?
}

/// The levels of a check, unless they are left to the device's profile: its
/// own, or else what is set for it.
pub fn levels(eval: &Evaluator, host: i64, check: Check<'_>, params: &Value) -> Option<Limits> {
    let metric = metric(params)?;
    match params.get("levels") {
        Some(own) => serde_json::from_value(own.clone()).ok(),
        None => eval.levels(host, check, metric),
    }
}

/// The levels that a profile has for a metric, and its name.
pub fn profile_levels(profile: Option<&str>, metric: Option<&str>) -> Option<(String, Limits)> {
    let profile = look::PROFILES.get(profile.unwrap_or(GENERIC))?;
    let mut checks = profile
        .checks
        .values()
        .filter(|c| Some(c.metric.as_str()) == metric);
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
    /// What the levels of a check remember, by host and name.
    levels: Mutex<HashMap<i64, HashMap<String, Memory>>>,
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
            levels: Mutex::default(),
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
    async fn poll(&self, spec: &CheckSpec, timeout: Duration) -> Collected {
        let at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
            .unwrap_or_default();
        let device = spec.device.clone().unwrap_or_default();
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
        let opened = match opened {
            Ok((_, mut reading, hello)) => {
                self.uptime(spec.host_id, &hello, at).await;
                self.look(spec.host_id, &mut reading, &hello, at).await;
                let watched: HashSet<(String, String)> =
                    device.checks.iter().filter_map(|c| wants(&c.params)).collect();
                match self.health(spec.host_id, &mut reading).await {
                    (all, Ok(())) => samples = Ok(all),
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
                readings.extend(self.ports(spec.host_id, &device, &mut reading, &hello, at).await);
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
        let findings = {
            let mut levels = lock(&self.levels);
            let levels = levels.entry(spec.host_id).or_default();
            levels.retain(|name, _| device.checks.iter().any(|c| c.name == *name));
            judge(&device, opened, &samples, up.as_ref(), at, levels)
        };
        let results = findings
            .into_iter()
            .map(|f| CheckResult {
                host_id: spec.host_id,
                service: f.service,
                at,
                verdict: Verdict::Service(f.state),
                output: f.output,
                values: f.values,
                passive: false,
            })
            .chain(values::graphs(spec.host_id, at, &readings))
            .collect();
        Collected { ok, results }
    }

    /// Before the first poll after a start: a check that was in trouble is
    /// so still, without waiting out its minutes again.
    async fn recall(&self, host: i64, at: i64) {
        if lock(&self.levels).contains_key(&host) {
            return;
        }
        let kept = async {
            let mut conn = self.store.pool().acquire().await?;
            problems::troubled(&mut conn, host).await
        };
        let kept = match kept.await {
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
        lock(&self.levels).entry(host).or_insert(memory.collect());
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

    /// Reads how the device is, as its profile says.
    async fn health(&self, host: i64, device: &mut Device) -> (Vec<Sample>, Result<(), SnmpError>) {
        let profile = lock(&self.known).get(&host).and_then(|k| k.profile.clone());
        let profile = profile.and_then(|p| look::PROFILES.get(&p));
        let Some(profile) = profile.or_else(|| look::PROFILES.get(GENERIC)) else {
            return (Vec::new(), Ok(()));
        };
        let health = lock(&self.health).entry(host).or_default().clone();
        let mut health = health.lock().await;
        health.read(device, profile).await
    }

    /// Reads the ports.
    async fn ports(
        &self,
        host: i64,
        spec: &DeviceSpec,
        device: &mut Device,
        hello: &Hello,
        at: i64,
    ) -> Vec<Reading> {
        let known = lock(&self.ports).entry(host).or_default().clone();
        let mut known = known.lock().await;
        let watched = spec
            .checks
            .iter()
            .filter(|c| part(&c.params) == PORT)
            .filter_map(|c| c.params.get("instance")?.as_str()?.parse().ok())
            .collect();
        let profile = lock(&self.known).get(&host).and_then(|k| k.profile.clone());
        let role = profile.and_then(|p| look::PROFILES.get(&p)?.facts.role.clone());
        let gateway = role.is_some_and(|r| r == "firewall" || r == "router");
        match known
            .poll(&self.store, host, at, device, hello, &Asked { watched, gateway })
            .await
        {
            Ok(readings) => readings,
            Err(e) => {
                tracing::warn!(error = %e, host_id = host, "reading the ports of a device failed");
                Vec::new()
            }
        }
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
        let kept = match look::look(device, &look::PROFILES).await {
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
fn wants(params: &Value) -> Option<(String, String)> {
    let text = |key: &str| Some(params.get(key)?.as_str()?.to_owned());
    (part(params) == HEALTH).then(|| Some((text("metric")?, text("instance")?)))?
}

/// What a poll means for one check.
struct Finding {
    service: String,
    state: ServiceState,
    output: String,
    values: Vec<Measured>,
}

/// The findings for all checks of a device. Whether it answers comes first,
/// so that the others find its problem when they look for their cause.
fn judge(
    device: &DeviceSpec,
    got: Result<Hello, Why>,
    samples: &Samples,
    up: Option<&Uptime>,
    at: i64,
    levels: &mut HashMap<String, Memory>,
) -> Vec<Finding> {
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
            state,
            output,
            values,
        });
    }
    for c in others {
        let unknown = |text: &str| (ServiceState::Unknown, text.to_owned());
        let (state, output) = match (&got, wants(&c.params)) {
            (Err(_), _) => unknown("Not known: the device does not answer over SNMP."),
            (Ok(_), None) if part(&c.params) == RESTART => uptime::judge(up, at),
            (Ok(_), None) => unknown("This version of Sentinel does not know what to read for this check."),
            (Ok(_), Some(want)) => {
                let (Ok(all) | Err((all, _))) = samples;
                let sample = all
                    .iter()
                    .find(|s| (&s.metric, &s.instance) == (&want.0, &want.1));
                match (sample, samples) {
                    (Some(s), _) => s.judge(at, c.levels, levels.entry(c.name.clone()).or_default()),
                    (None, Ok(_)) => unknown("The device does not have this any more."),
                    (None, Err((_, why))) => (ServiceState::Unknown, format!("It could not be read: {why}")),
                }
            }
        };
        out.push(Finding {
            service: c.name.clone(),
            state,
            output,
            values: Vec::new(),
        });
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
            levels: None,
        };
        let device = DeviceSpec {
            checks: vec![check("Interface 1", "port"), check(ANSWERS_NAME, ANSWERS)],
            ..DeviceSpec::default()
        };
        let got = judge(
            &device,
            Err("No answer.".to_owned()),
            &Ok(Vec::new()),
            None,
            0,
            &mut HashMap::new(),
        );
        assert_eq!(got[0].service, ANSWERS_NAME);
        assert_eq!(
            (got[0].state, got[0].output.as_str()),
            (ServiceState::Critical, "No answer.")
        );
        assert_eq!(got[1].state, ServiceState::Unknown);
    }

    #[test]
    fn settings() {
        assert!(check_params(&json!({"part": "answers"})).is_ok());
        assert!(check_params(&json!({"part": "health", "metric": "cpu_pct", "instance": ""})).is_ok());
        for levels in [json!({}), json!({"high": {"warning": 70}, "for_minutes": 5})] {
            let params = json!({"part": "health", "metric": "cpu_pct", "instance": "", "levels": levels});
            assert!(check_params(&params).is_ok(), "{params}");
        }
        for bad in [
            json!({}),
            json!({"part": "x"}),
            json!({"part": "answers", "x": 1}),
            json!({"part": "health", "metric": "cpu_pct"}),
            json!({"part": "health", "metric": "CPU load", "instance": ""}),
            json!({"part": "health", "metric": "cpu_pct", "instance": "", "levels": {"high": {"warning": 120}}}),
            json!({"part": "health", "metric": "cpu_pct", "instance": "", "levels": null}),
            json!({"part": "health", "metric": "voltage", "instance": "", "levels": {"high": {}}}),
            json!({"part": "answers", "levels": {}}),
            json!(3),
        ] {
            assert!(check_params(&bad).is_err(), "{bad}");
        }
    }
}
