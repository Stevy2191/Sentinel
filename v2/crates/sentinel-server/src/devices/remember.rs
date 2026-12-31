//! What is remembered of the checks of a host between two readings, over SNMP
//! or from its agent (phase 5, D2): how long a level was passed, what is
//! missing, and what there was to watch the last time.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Mutex, MutexGuard, PoisonError};

use sentinel_profiles::format::Recommend;
use sentinel_state::threshold::Memory;
use sentinel_state::{ServiceState, Timestamp};
use sentinel_store::services::{self, Service};
use sentinel_store::{Store, StoreError, device_offers, problems};
use sqlx::PgConnection;

use super::health::Sample;
use super::port_check;
use super::port_hour::Hour;
use super::trend::Past;

/// Something is gone when so many polls in a row did not find it, though
/// everything was read. What a device offers is another after as many.
pub const SURE: u32 = 3;
/// How many of those that are gone are named.
const NAMED: usize = 5;
/// Longer than any level waits, in seconds.
const LONG_AGO: i64 = 2 * 86_400;

/// Of the checks of a host, by their names.
#[derive(Debug, Default)]
pub struct Remembered {
    /// For their levels.
    pub levels: HashMap<String, Memory>,
    /// How many polls in a row did not find what they look at.
    pub missing: HashMap<String, u32>,
    /// What was before, for those that compare with it.
    pub past: HashMap<String, Past>,
    /// The last hour of the ports.
    pub hours: HashMap<String, Hour>,
}

impl Remembered {
    /// After a start: a check that was in trouble is so still, without
    /// waiting out its minutes again.
    pub async fn read(store: &Store, host: i64, at: i64) -> Result<Self, StoreError> {
        let mut conn = store.pool().acquire().await?;
        let gone = device_offers::gone(&mut conn, host).await?;
        let kept = problems::troubled(&mut conn, host).await?;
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
        Ok(Self {
            levels: memory.collect(),
            missing: gone.into_iter().map(|g| (g.name, SURE)).collect(),
            past: HashMap::new(),
            hours: HashMap::new(),
        })
    }

    /// The same for a check that is called otherwise now.
    pub fn rename(&mut self, old: &str, new: &str) {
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
        if let Some(h) = self.hours.remove(old) {
            self.hours.insert(new.to_owned(), h);
        }
    }
}

/// Notes that a check did not find what it looks at. Whether that is sure by
/// now.
pub fn missed(missing: &mut HashMap<String, u32>, name: &str) -> bool {
    let times = missing.entry(name.to_owned()).or_default();
    *times = times.saturating_add(1).min(SURE);
    *times >= SURE
}

/// The checks whose things are gone, in words: the first few by name.
pub fn named(mut gone: Vec<&str>) -> String {
    gone.sort_unstable();
    let more = gone.len().saturating_sub(NAMED);
    let mut names = gone[..gone.len() - more].join(", ");
    if more > 0 {
        names.push_str(&format!(" and {more} more"));
    }
    names
}

type Keys = BTreeSet<device_offers::Key>;

/// What a host offers, as it was written down.
#[derive(Debug, Default)]
struct Offers {
    there: Keys,
    /// What it offers since a few polls, and how many.
    other: Option<(Keys, u32)>,
}

/// What all hosts offer to be watched by one kind of check.
#[derive(Debug)]
pub struct Offered {
    kind: &'static str,
    hosts: Mutex<HashMap<i64, Offers>>,
}

/// What a host offers now, which is not what was written down.
#[derive(Debug)]
pub struct News {
    host: i64,
    kind: &'static str,
    /// To be written.
    pub offers: Vec<device_offers::Offered>,
}

impl News {
    /// Writes it down. Returns those that a check of another kind watches
    /// already: they are no news, and need no second check.
    pub async fn write(
        &self,
        tx: &mut PgConnection,
        at: i64,
    ) -> Result<BTreeSet<device_offers::Key>, StoreError> {
        device_offers::sync(tx, self.host, self.kind, &self.offers, at).await?;
        let there = services::for_host(tx, self.host).await?;
        let twice: BTreeSet<_> = self
            .offers
            .iter()
            .filter(|o| there.iter().any(|s| s.kind != self.kind && watches(s, o)))
            .map(|o| (o.metric.clone(), o.instance.clone()))
            .collect();
        device_offers::not_new(tx, self.host, self.kind, &twice).await?;
        Ok(twice)
    }
}

/// Whether a check that is there looks at the same as an offer of another
/// kind: by what it reads, or because it has the name.
fn watches(check: &Service, offer: &device_offers::Offered) -> bool {
    if check.name.to_lowercase() == offer.name.to_lowercase() {
        return true;
    }
    match super::wants(&check.params) {
        Some((metric, instance)) => metric == offer.metric && place(&instance) == place(&offer.instance),
        None => super::part(&check.params) == super::RESTART && offer.metric == "uptime",
    }
}

/// Windows says `C:\ Label:System  Serial Number 1a2b3c4d` over SNMP, and an
/// agent `C:`.
fn place(instance: &str) -> String {
    let mut letters = instance.chars();
    match (letters.next(), letters.next()) {
        (Some(drive), Some(':')) if drive.is_ascii_alphabetic() => format!("{}:", drive.to_ascii_uppercase()),
        _ => instance.to_owned(),
    }
}

impl Offered {
    /// For checks of this kind.
    pub fn new(kind: &'static str) -> Self {
        Self {
            kind,
            hosts: Mutex::default(),
        }
    }

    fn hosts(&self) -> MutexGuard<'_, HashMap<i64, Offers>> {
        self.hosts.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// What to write down, when a host offers another thing for a few polls:
    /// one answer without a part says little.
    pub async fn news(
        &self,
        store: &Store,
        host: i64,
        samples: &[Sample],
    ) -> Result<Option<News>, StoreError> {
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
        let known = self.hosts().contains_key(&host);
        let mut sure = false;
        if !known {
            let mut conn = store.pool().acquire().await?;
            let there = device_offers::there(&mut conn, host, self.kind).await?;
            // Its names may be others in this version of Sentinel.
            sure = there.is_empty() || there.iter().eq(now.keys());
            self.hosts().insert(host, Offers { there, other: None });
        }
        if !sure {
            let mut all = self.hosts();
            let o = all.entry(host).or_default();
            if o.there.iter().eq(now.keys()) {
                o.other = None;
                return Ok(None);
            }
            let polls = match o.other.take() {
                Some((other, n)) if other.iter().eq(now.keys()) => n + 1,
                _ => 1,
            };
            o.other = Some((now.keys().cloned().collect(), polls));
            if polls < SURE {
                return Ok(None);
            }
        }
        Ok(Some(News {
            host,
            kind: self.kind,
            offers: now.into_values().collect(),
        }))
    }

    /// What the host offered is not written down any more.
    pub fn forget(&self, host: i64) {
        self.hosts().remove(&host);
    }

    /// It is written down now.
    pub fn written(&self, news: News) {
        let there = news.offers.into_iter().map(|o| (o.metric, o.instance));
        let written = Offers {
            there: there.collect(),
            other: None,
        };
        self.hosts().insert(news.host, written);
    }
}
