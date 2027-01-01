//! Media servers (later plan, L2). One round of requests answers all the
//! checks of a media server, as one poll does for a network device.
//!
//! Checks of the kind `media` say with `part` what they are about.
//! [`ANSWERS`] is whether it answers at all: that check has the address, and
//! the key as a sealed secret. The others are one value each, and depend on
//! it by themselves (view `service_links`). What is worth watching is in the
//! profile of the media server ([`sentinel_profiles`]). Developer notes:
//! `v2/docs/dev/media-servers.md`.

pub mod checks;

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use sentinel_media::{Address, Answer, App, Client, Is, MediaError, Server};
use sentinel_state::ServiceState;
use sentinel_store::metrics::Kind;
use sentinel_store::{Store, StoreError, device_offers};
use serde_json::Value;

use crate::devices::remember::{Offered, Remembered};
use crate::devices::values::{self, Reading, Values};
use crate::devices::{self, profiles};
use crate::ingest::{CheckResult, Measured, Verdict};
use crate::probes::{self, ParamErrors};
use crate::rules::Check;
use crate::scheduler::{CheckSpec, CollectFuture, Collected, Collector, DeviceSpec};
use crate::secrets::KeyRing;

/// The part that is whether the media server answers.
pub const ANSWERS: &str = devices::ANSWERS;
/// The secret of that check: the key.
pub const KEY: &str = "token";

/// The check that says how often a media server is asked, for all of them.
pub const ASKED: Check<'static> = Check {
    name: "",
    kind: device_offers::MEDIA,
    port_role: None,
};

/// What changes slowly is asked this often.
const SELDOM: Duration = Duration::from_secs(600);

/// The settings of the check that has the address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    /// Which media server it is.
    pub app: App,
    /// Where it is.
    pub address: Address,
    /// Check its certificate.
    pub tls_verify: bool,
}

impl Settings {
    /// Reads and checks them.
    pub fn parse(params: &Value) -> Result<Self, ParamErrors> {
        let mut e = ParamErrors::new();
        probes::unknown_keys(params, &["part", "app", "url", "tls_verify"], &mut e);
        let app = params.get("app").and_then(Value::as_str).and_then(App::parse);
        if app.is_none() {
            e.insert("app".to_owned(), "Choose a media server.".to_owned());
        }
        let address = match probes::text(params, "url", 2000, &mut e) {
            Some(url) => Address::parse(&url)
                .map_err(|why| e.insert("url".to_owned(), why))
                .ok(),
            None => {
                e.entry("url".to_owned())
                    .or_insert_with(|| "Enter the address of the media server.".to_owned());
                None
            }
        };
        let tls_verify = probes::flag(params, "tls_verify", true, &mut e);
        match (app, address) {
            (Some(app), Some(address)) if e.is_empty() => Ok(Self {
                app,
                address,
                tls_verify,
            }),
            _ => Err(e),
        }
    }

    /// With the key, ready to be asked.
    pub fn with(self, key: zeroize::Zeroizing<String>) -> Server {
        Server {
            app: self.app,
            address: self.address,
            tls_verify: self.tls_verify,
            key,
        }
    }
}

/// Whether these are the settings of the check that has the address.
pub fn is_answers(params: &Value) -> bool {
    params.get("part").and_then(Value::as_str) == Some(ANSWERS)
}

/// Checks the settings of a `media` check.
pub fn check_params(params: &Value) -> Result<(), ParamErrors> {
    if is_answers(params) {
        Settings::parse(params).map(drop)
    } else {
        devices::check_health(params)
    }
}

/// What a media server said, as it is kept.
pub fn readings(answer: &Answer) -> Vec<Reading> {
    let reading = |v: &sentinel_media::Value| {
        let instance = v.instance.as_str();
        let r = match &v.is {
            Is::Number(n) => Reading::gauge(v.metric, instance, v.unit, *n),
            Is::Word(w) => Reading::text(v.metric, instance, w),
        };
        let r = r.named(instance);
        if v.graph { r.graphed() } else { r }
    };
    answer.values.iter().map(reading).collect()
}

/// What is remembered of a media server between two rounds.
#[derive(Default)]
struct Known {
    /// Of its checks; `None` before the first round.
    checks: Option<Remembered>,
    /// What changes slowly, and when it was asked.
    seldom: Option<(Instant, Answer)>,
}

struct Shared {
    store: Store,
    keys: Arc<KeyRing>,
    client: Result<Client, MediaError>,
    offered: Offered,
    values: Values,
    known: Mutex<HashMap<i64, Arc<tokio::sync::Mutex<Known>>>>,
}

/// Asks media servers.
#[derive(Clone)]
pub struct MediaCollector(Arc<Shared>);

impl MediaCollector {
    /// Over this database; `keys` opens the keys of media servers.
    pub fn new(store: Store, keys: Arc<KeyRing>) -> Self {
        Self(Arc::new(Shared {
            store,
            keys,
            client: Client::new(),
            offered: Offered::new(device_offers::MEDIA),
            values: Values::default(),
            known: Mutex::default(),
        }))
    }
}

impl Collector for MediaCollector {
    fn collect(&self, spec: &CheckSpec, _timeout: Duration) -> CollectFuture {
        let (shared, spec) = (self.0.clone(), spec.clone());
        Box::pin(async move { shared.round(&spec).await })
    }
}

impl Shared {
    async fn round(&self, spec: &CheckSpec) -> Collected {
        let host = spec.host_id;
        let at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
            .unwrap_or_default();
        let device = spec.device.clone().unwrap_or_default();
        let known = {
            let mut all = self.known.lock().unwrap_or_else(PoisonError::into_inner);
            all.entry(host).or_default().clone()
        };
        let mut known = known.lock().await;
        let asked = self.ask(spec, &mut known).await;
        let result = |service: &str, verdict, output, values| CheckResult {
            host_id: host,
            service: service.to_owned(),
            at,
            verdict,
            output,
            values,
            passive: false,
        };
        let (name, answer) = match asked {
            Ok(got) => got,
            Err(why) => {
                let said = result(
                    &spec.service,
                    Verdict::Service(ServiceState::Critical),
                    why,
                    Vec::new(),
                );
                let others = device.checks.iter().map(|c| {
                    let why = "Not known: the media server could not be read.".to_owned();
                    result(&c.name, Verdict::Service(ServiceState::Unknown), why, Vec::new())
                });
                return Collected {
                    ok: false,
                    results: std::iter::once(said).chain(others).collect(),
                };
            }
        };
        let time = Measured {
            metric: "response_time".to_owned(),
            instance: String::new(),
            kind: Kind::Gauge,
            unit: "ms".to_owned(),
            value: Some(sentinel_probes::millis(answer.time)),
            text: None,
        };
        let mut results = vec![result(
            &spec.service,
            Verdict::Service(ServiceState::Ok),
            answers(name, &answer),
            vec![time],
        )];
        match self.judge(host, &device, name, &answer, &mut known, at).await {
            Ok((judged, readings)) => {
                results.extend(
                    judged
                        .into_iter()
                        .map(|(name, verdict, output)| result(&name, verdict, output, Vec::new())),
                );
                results.extend(values::graphs(host, at, &readings));
            }
            Err(e) => tracing::warn!(error = %e, host_id = host, "keeping what a media server said failed"),
        }
        Collected { ok: true, results }
    }

    /// Asks it. In the answer is also what was asked a while ago.
    async fn ask(&self, spec: &CheckSpec, known: &mut Known) -> Result<(App, Answer), String> {
        let settings = Settings::parse(&spec.params)
            .map_err(|_| "Its settings are not right. Edit the service.".to_owned())?;
        let app = settings.app;
        let key = probes::open_secret(Some(&self.keys), spec, KEY)?;
        let client = self.client.as_ref().map_err(ToString::to_string)?;
        let server = settings.with(key);
        let due = known
            .seldom
            .as_ref()
            .is_none_or(|(when, _)| when.elapsed() >= SELDOM);
        let seldom = async {
            if due {
                Some(client.seldom(&server).await)
            } else {
                None
            }
        };
        let (now, seldom) = tokio::join!(client.now(&server), seldom);
        let mut answer = now.map_err(|e| refusal(app, &e))?;
        match seldom {
            // Better what is a little old, and it is asked again right away.
            Some(new) if !new.failed.is_empty() && known.seldom.is_some() => {
                answer.failed.extend(new.failed);
            }
            Some(new) => {
                answer.failed.extend(new.failed.iter().cloned());
                let when = if new.failed.is_empty() {
                    Instant::now()
                } else {
                    Instant::now().checked_sub(SELDOM).unwrap_or_else(Instant::now)
                };
                known.seldom = Some((when, new));
            }
            None => {}
        }
        if let Some((_, old)) = &known.seldom {
            answer.values.extend(old.values.iter().cloned());
        }
        Ok((app, answer))
    }

    /// Keeps what was read, and says what it means for the checks.
    async fn judge(
        &self,
        host: i64,
        device: &DeviceSpec,
        app: App,
        answer: &Answer,
        known: &mut Known,
        at: i64,
    ) -> Result<(Vec<checks::Judged>, Vec<Reading>), StoreError> {
        let mut readings = readings(answer);
        let samples = checks::samples(&profiles::current(), app, &readings);
        let watched: HashSet<(String, String)> = device
            .checks
            .iter()
            .filter_map(|c| devices::wants(&c.params))
            .collect();
        for r in &mut readings {
            r.graph |= r.measured.value.is_some()
                && watched.contains(&(r.measured.metric.clone(), r.measured.instance.clone()));
        }
        self.values.keep(&self.store, host, at, &readings).await?;
        // A part that did not come says nothing about what there is.
        let whole = answer.failed.is_empty();
        if whole && let Some(news) = self.offered.news(&self.store, host, &samples).await? {
            let mut tx = self.store.pool().begin().await?;
            news.write(&mut tx, at).await?;
            tx.commit().await?;
            self.offered.written(news);
        }
        let mem = match &mut known.checks {
            Some(mem) => mem,
            none => none.insert(Remembered::read(&self.store, host, at).await?),
        };
        checks::before(&self.store, host, device, &samples, mem, at).await?;
        Ok((
            checks::judge(&checks::MEDIA, device, &samples, whole, mem, at),
            readings,
        ))
    }
}

/// What the check says when it answers.
pub fn answers(app: App, answer: &Answer) -> String {
    let version = answer.values.iter().find_map(|v| match &v.is {
        Is::Word(w) if v.metric == "media_version" => Some(format!(" {w}")),
        _ => None,
    });
    let mut said = format!(
        "{}{} answers in {:.0} ms.",
        app.name(),
        version.unwrap_or_default(),
        sentinel_probes::millis(answer.time)
    );
    if !answer.failed.is_empty() {
        let parts: Vec<&str> = answer.failed.iter().map(|(part, _)| *part).collect();
        said.push_str(&format!(" It did not say: {}.", parts.join(", ")));
    }
    said
}

/// Why it could not be read, and what helps.
pub fn refusal(app: App, e: &MediaError) -> String {
    let name = app.name();
    match e {
        MediaError::Refused => {
            format!("{name} answers, but it refused the key. Make a new key and enter it here.")
        }
        MediaError::Forbidden => match app {
            App::Silo => format!(
                "{name} answers, but the key may not read how it is. It needs the permission {}.",
                sentinel_media::silo::PERMISSION
            ),
        },
        MediaError::Missing => format!("Something answers there, but it is not {name}."),
        e => format!("{name}: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn settings_are_checked() {
        let ok = json!({"part": "answers", "app": "silo", "url": "https://media.example.org/"});
        let s = Settings::parse(&ok).unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!((s.app, s.tls_verify), (App::Silo, true));
        let wrong =
            |v: Value| -> Vec<String> { check_params(&v).err().unwrap_or_default().into_keys().collect() };
        assert_eq!(wrong(json!({"part": "answers"})), ["app", "url"]);
        assert_eq!(
            wrong(json!({"part": "answers", "app": "tape", "url": "x", "key": "y"})),
            ["app", "key", "url"]
        );
        assert_eq!(
            wrong(json!({"part": "answers", "app": "silo", "url": "http://203.0.113.5"})),
            ["url"]
        );
        assert!(wrong(devices::health_params("media_cpu_pct", "")).is_empty());
        // Only one value each, and no ports or restarts of a device.
        assert_eq!(wrong(json!({"part": "restart"})), ["part"]);
    }

    #[test]
    fn it_says_what_did_not_come() {
        let mut a = Answer {
            time: Duration::from_millis(12),
            ..Answer::default()
        };
        assert_eq!(answers(App::Silo, &a), "Silo answers in 12 ms.");
        a.failed.push(("its nodes", MediaError::Status(500)));
        assert_eq!(
            answers(App::Silo, &a),
            "Silo answers in 12 ms. It did not say: its nodes."
        );
    }
}
