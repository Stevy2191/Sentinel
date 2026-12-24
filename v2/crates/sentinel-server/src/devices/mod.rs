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

pub mod iftable;
pub mod look;
pub mod port_poll;
pub mod ports;
pub mod traffic;
pub mod values;

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use sentinel_snmp::{Device, Hello, Limits, Login, Snmp, SnmpError};
use sentinel_state::ServiceState;
use sentinel_store::metrics::Kind;
use sentinel_store::{Store, StoreError, credentials as saved, snmp_devices};
use serde_json::Value;

use crate::ingest::{CheckResult, Measured, Verdict};
use crate::probes::ParamErrors;
use crate::scheduler::{CheckSpec, CollectFuture, Collected, Collector, DeviceSpec};
use crate::secrets::KeyRing;
use port_poll::Ports;
use values::{Reading, Values};

/// The part that is whether SNMP answers.
pub const ANSWERS: &str = "answers";
/// What that check is called unless someone names it otherwise.
pub const ANSWERS_NAME: &str = "SNMP answers";

/// The part that is one port: `instance` is its id.
pub const PORT: &str = "port";

/// "Last worked" and "last failed" of a credential are written this often at
/// most: many devices use the same one.
const NOTE_EVERY: Duration = Duration::from_secs(60);
/// A quiet device that has accepted a credential is asked with only that one,
/// except every so many polls.
const TRY_ALL_EVERY: u32 = 10;
/// What a device is is read again this often, and when it says that it is
/// another.
const LOOK_EVERY: Duration = Duration::from_secs(4 * 3600);

/// Checks the settings of an `snmp` check.
pub fn check_params(params: &Value) -> Result<(), ParamErrors> {
    let known = params.as_object().is_some_and(|p| p.len() == 1) && part(params) == ANSWERS;
    if known {
        Ok(())
    } else {
        Err(ParamErrors::from([(
            "part".to_owned(),
            "Choose what to read.".to_owned(),
        )]))
    }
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
        let opened = match opened {
            Ok((_, mut reading, hello)) => {
                self.look(spec.host_id, &mut reading, &hello, at).await;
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
        let results = judge(&device, opened)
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
        match known.poll(&self.store, host, at, device, hello, &watched).await {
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
            Ok(found) => look::keep(&self.store, host, &found, at)
                .await
                .map_err(|e| e.to_string()),
            Err(e) => Err(e.to_string()),
        };
        match kept {
            Ok(()) => {
                if let Some(k) = lock(&self.known).get_mut(&host) {
                    k.looked = Some((Instant::now(), hello.clone()));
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
        let credential = async {
            let mut conn = self.store.pool().acquire().await?;
            snmp_devices::credential(&mut conn, host).await
        };
        let known = Known {
            // Without it all are tried: slower, not wrong.
            credential: credential.await.unwrap_or_default(),
            quiet: 0,
            looked: None,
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
            let limits = Limits {
                retries,
                deadline: left.min(Limits::default().deadline),
                ..Limits::default()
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
        limits: Limits,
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

/// What a poll means for one check.
struct Finding {
    service: String,
    state: ServiceState,
    output: String,
    values: Vec<Measured>,
}

/// The findings for all checks of a device. Whether it answers comes first,
/// so that the others find its problem when they look for their cause.
fn judge(device: &DeviceSpec, got: Result<Hello, Why>) -> Vec<Finding> {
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
        let output = match &got {
            Ok(_) => "This version of Sentinel does not know what to read for this check.",
            Err(_) => "Not known: the device does not answer over SNMP.",
        };
        out.push(Finding {
            service: c.name.clone(),
            state: ServiceState::Unknown,
            output: output.to_owned(),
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
                    looked: None,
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
        };
        let device = DeviceSpec {
            checks: vec![check("Interface 1", "port"), check(ANSWERS_NAME, ANSWERS)],
            ..DeviceSpec::default()
        };
        let got = judge(&device, Err("No answer.".to_owned()));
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
        for bad in [
            json!({}),
            json!({"part": "x"}),
            json!({"part": "answers", "x": 1}),
            json!(3),
        ] {
            assert!(check_params(&bad).is_err(), "{bad}");
        }
    }
}
