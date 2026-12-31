//! Finding devices (phase 4, E): scans look at ranges of addresses that
//! people gave them, and nowhere else. What they find waits in the inbox;
//! nothing is monitored until someone says so.
//! Developer notes: `v2/docs/dev/discovery.md`.

use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::net::{IpAddr, Ipv4Addr};
use std::sync::Arc;
use std::time::Duration;

use ipnet::IpNet;
use jiff::civil::Time;
use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan as _};
use sentinel_snmp::Snmp;
use sentinel_store::certificates::{self, Certificate};
use sentinel_store::discovery::{self as store, Found, Policy, Run, Scan, ScanFields, Tally, Which};
use sentinel_store::{Store, StoreError, credentials as saved, folders};
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use tokio::sync::{Notify, Semaphore};
use tokio::task::JoinSet;

use crate::access::Scope;
use crate::credentials::{self, Allowed, At, Use};
use crate::mail::Mailer;
use crate::secrets::KeyRing;
use crate::settings::Settings;
use crate::triggers::now;

pub mod auto;
pub mod inbox;
pub mod policy;
pub mod probe;
pub mod ranges;
pub mod same;

use probe::{Eyes, Keys, Made, Nearby, Task};
use ranges::{Ranges, Wrong};

/// How often to look for something to do.
const EVERY: Duration = Duration::from_secs(10);
/// How often to look whether someone stopped the run.
const STOP_EVERY: Duration = Duration::from_secs(2);
/// Addresses between two notes of how far a run is. After a restart it goes
/// on there.
const BLOCK: usize = 256;
/// Addresses that are tried at the same time, and devices looked at.
const TRIED: usize = 128;
const LOOKED: usize = 64;
/// A run that is later than this (seconds) waits for its next turn: at night
/// is not in the morning.
const TOO_LATE: i64 = 3600;
/// Packets a second to an address that a person asks about.
const ONE_RATE: u32 = 100;
/// The top folder.
const TOP: i64 = 1;
/// Kinds of credentials in the order they are tried.
const SAFEST: &str = "snmp_v3";

/// Something was asked for.
static ASKED: Notify = Notify::const_new();

/// Someone started a scan: do not wait for the next round.
pub fn wake() {
    ASKED.notify_one();
}

/// What a run does, as it was at its start: changes to its scan count from
/// the next one on.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Plan {
    /// Go from neighbor to neighbor, and not over every address.
    #[serde(default)]
    pub neighbors: bool,
    /// Which addresses.
    pub ranges: Vec<String>,
    /// Which not.
    pub exclusions: Vec<String>,
    /// Packets a second.
    pub rate: i32,
    /// What to try.
    pub credential_ids: Vec<i64>,
    /// What to look for.
    pub look_for: Vec<String>,
    /// What of that gets a check.
    pub watch: Vec<String>,
    /// Where devices go that are in no site.
    pub folder_id: Option<i64>,
    /// Look for certificates too.
    #[serde(default)]
    pub certificates: bool,
}

fn count(n: u32) -> i32 {
    i32::try_from(n).unwrap_or(i32::MAX)
}

/// What a block of addresses came to.
#[derive(Debug, Default)]
struct Block {
    /// So many are hosts already.
    known: i32,
    found: Vec<Found>,
    certificates: Vec<Certificate>,
    /// Whom the devices in it know.
    nearby: Nearby,
}

/// Something went wrong with a run. The text is shown to people.
#[derive(Debug, thiserror::Error)]
pub enum ScanError {
    /// It cannot be done.
    #[error("{0}")]
    Not(String),
    /// Database failure.
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl From<sqlx::Error> for ScanError {
    fn from(e: sqlx::Error) -> Self {
        Self::Store(e.into())
    }
}

/// When a scan runs next by itself, after `now`.
pub fn next_time(f: &ScanFields, now: i64, zone: &TimeZone) -> Option<i64> {
    let repeat = f.repeat.as_deref()?;
    if repeat == "hours" {
        return Some(now + i64::from(f.every_hours?) * 3600);
    }
    let at: Time = f.at_time.as_deref()?.parse().ok()?;
    let today = Timestamp::from_second(now)
        .ok()?
        .to_zoned_datetime(zone.clone())
        .date();
    // Eight days: today may be the day, and the time over.
    (0..=7_i64)
        .filter_map(|n| today.checked_add(n.days()).ok())
        .filter(|d| repeat == "daily" || Some(i32::from(d.weekday().to_monday_one_offset())) == f.weekday)
        .filter_map(|d| d.to_datetime(at).to_zoned_datetime(zone.clone()).ok())
        .map(|z| z.timestamp().as_second())
        .find(|t| *t > now)
}

/// The time zone schedules are in: that of the top folder.
pub async fn zone(conn: &mut PgConnection) -> Result<TimeZone, StoreError> {
    let name = folders::top_time_zone(conn).await?;
    Ok(TimeZone::get(&name).unwrap_or(TimeZone::UTC))
}

/// Asks for a run of a scan. `None` when one waits or goes on already.
pub async fn queue(
    conn: &mut PgConnection,
    scan: &Scan,
    policies: &[Policy],
    asked_by: &str,
) -> Result<Option<i64>, ScanError> {
    let f = &scan.fields;
    let Some(p) = policies.iter().find(|p| p.id == f.policy_id) else {
        return Err(ScanError::Not("Its detection policy is gone.".to_owned()));
    };
    let ranges = Ranges::read(&f.ranges, &f.exclusions).map_err(|e| match e {
        Wrong::Ranges(why) | Wrong::Exclusions(why) => ScanError::Not(why),
    })?;
    let neighbors = f.method == "neighbors";
    let plan = Plan {
        neighbors,
        ranges: f.ranges.clone(),
        exclusions: f.exclusions.clone(),
        rate: f.rate,
        credential_ids: f.credential_ids.clone(),
        look_for: p.look_for.clone(),
        watch: p.watch.clone(),
        folder_id: f.folder_id,
        certificates: f.certificates,
    };
    let plan = serde_json::to_value(&plan).map_err(|e| ScanError::Not(e.to_string()))?;
    // How many neighbors there are shows on the way.
    let total = if neighbors { 0 } else { count(ranges.len()) };
    Ok(store::queue(conn, scan.id, &plan, total, asked_by, now()).await?)
}

/// Runs scans, one after the other.
#[derive(Debug, Clone)]
pub struct Scanner {
    store: Store,
    keys: Arc<KeyRing>,
    snmp: Snmp,
    made: Option<Arc<Made>>,
    mail: Option<(Settings, Mailer)>,
}

/// Runs scans from now on.
pub fn spawn(scanner: Scanner) {
    tokio::spawn(async move {
        let mut purged = 0;
        loop {
            if let Err(e) = scanner.round(now()).await {
                tracing::warn!(error = %e, "scanning for devices failed");
            }
            if now() - purged >= 3600 {
                purged = now();
                if let Err(e) = scanner.purge(purged).await {
                    tracing::warn!(error = %e, "forgetting old scans failed");
                }
            }
            tokio::select! {
                () = tokio::time::sleep(EVERY) => {}
                () = ASKED.notified() => {}
            }
        }
    });
}

/// The networks of the sites, and what may be tried where.
struct Around {
    sites: Vec<(i64, IpNet)>,
    folder: i64,
    keys: HashMap<i64, Arc<Keys>>,
}

impl Around {
    /// Where a device at this address belongs: the site with the smallest
    /// network that it is in.
    fn folder(&self, a: Ipv4Addr) -> i64 {
        self.sites
            .iter()
            .filter(|(_, n)| n.contains(&IpAddr::V4(a)))
            .max_by_key(|(id, n)| (n.prefix_len(), std::cmp::Reverse(*id)))
            .map_or(self.folder, |(id, _)| *id)
    }
}

impl Scanner {
    /// `made`: a network that tests make up.
    pub fn new(store: Store, keys: Arc<KeyRing>, snmp: Snmp, made: Option<Made>) -> Self {
        Self {
            store,
            keys,
            snmp,
            made: made.map(Arc::new),
            mail: None,
        }
    }

    /// Lets it send emails about hosts that rules added.
    #[must_use]
    pub fn telling(mut self, settings: Settings, mailer: Mailer) -> Self {
        self.mail = Some((settings, mailer));
        self
    }

    async fn purge(&self, at: i64) -> Result<(), StoreError> {
        let mut conn = self.store.pool().acquire().await?;
        store::purge(&mut conn, at).await?;
        certificates::purge(&mut conn, at).await?;
        sentinel_store::auto_add::purge(&mut conn, at).await
    }

    /// Starts what is due, and does everything that waits.
    pub async fn round(&self, at: i64) -> Result<(), StoreError> {
        self.schedule(at).await?;
        loop {
            let mut conn = self.store.pool().acquire().await?;
            let Some(run) = store::take_run(&mut conn, now()).await? else {
                return Ok(());
            };
            drop(conn);
            let failed = match self.run(&run).await {
                Ok(()) => {
                    // Not after one that someone stopped.
                    let mut conn = self.store.pool().acquire().await?;
                    let whole = store::goes_on(&mut conn, run.id).await?;
                    drop(conn);
                    if whole {
                        self.add_matches(&run).await?;
                    }
                    None
                }
                Err(ScanError::Not(why)) => Some(why),
                // The database: it goes on where it was, later.
                Err(ScanError::Store(e)) => return Err(e),
            };
            let mut conn = self.store.pool().acquire().await?;
            store::end(&mut conn, run.id, failed.as_deref(), now()).await?;
            drop(conn);
            self.schedule(now()).await?;
        }
    }

    async fn schedule(&self, at: i64) -> Result<(), StoreError> {
        let mut conn = self.store.pool().acquire().await?;
        let due: Vec<Scan> = store::scans(&mut conn, None)
            .await?
            .into_iter()
            .filter(|s| s.next_at.is_some_and(|n| n <= at))
            .collect();
        if due.is_empty() {
            return Ok(());
        }
        let zone = zone(&mut conn).await?;
        let policies = store::policies(&mut conn).await?;
        for s in due {
            let late = at - s.next_at.unwrap_or(at);
            store::next(&mut conn, s.id, next_time(&s.fields, at, &zone)).await?;
            if late > TOO_LATE && s.fields.repeat.as_deref() != Some("hours") {
                continue;
            }
            match queue(&mut conn, &s, &policies, "").await {
                Ok(_) => {}
                Err(ScanError::Store(e)) => return Err(e),
                Err(e) => tracing::warn!(scan = s.id, error = %e, "a scan could not start"),
            }
        }
        Ok(())
    }

    /// What may be tried on the devices of a folder: the credentials of the
    /// scan that may be used there, SNMPv3 first. Nothing goes to a place
    /// that a credential is not meant for.
    async fn keys_of(&self, conn: &mut PgConnection, folder: i64, ids: &[i64]) -> Result<Keys, StoreError> {
        let mut may: Vec<_> = credentials::choices(conn, &Scope::All, At::Folder(folder), Use::Snmp)
            .await?
            .into_iter()
            .filter(|c| c.allowed == Allowed::Yes)
            .filter_map(|c| Some((c.kind != SAFEST, ids.iter().position(|i| *i == c.id)?, c.id)))
            .collect();
        may.sort_unstable();
        let sealed = saved::sealed(conn, &may.iter().map(|(_, _, id)| *id).collect::<Vec<_>>()).await?;
        let logins = may
            .iter()
            .filter_map(|(_, _, id)| {
                let c = sealed.iter().find(|c| c.id == *id)?;
                let login = credentials::login_of(&self.keys, c);
                if let Err(e) = &login {
                    tracing::warn!(credential = id, error = %e, "a credential cannot be used for a scan");
                }
                Some((*id, login.ok()?))
            })
            .collect();
        let set = folders::chain_settings(conn, folder).await?;
        let port = set.iter().find(|s| s.key == "snmp.port");
        let port = port
            .and_then(|s| u16::try_from(s.value.as_u64()?).ok())
            .filter(|p| *p > 0);
        Ok(Keys {
            logins,
            port: port.unwrap_or(161),
        })
    }

    /// Looks at one address for a person who wants to add it (E6), with
    /// these credentials. `None` when nothing answers.
    pub async fn one(
        &self,
        a: Ipv4Addr,
        folder: i64,
        ids: &[i64],
        task: &Task,
    ) -> Result<Option<Found>, ScanError> {
        let mut conn = self.store.pool().acquire().await?;
        let keys = self.keys_of(&mut conn, folder, ids).await?;
        drop(conn);
        let eyes = Eyes::new(self.snmp.clone(), ONE_RATE, self.made.clone()).map_err(ScanError::Not)?;
        let alive = eyes.alive(a, &task.look_for).await;
        let mut via = alive.map_err(|e| ScanError::Not(e.to_string()))?;
        // A person says that it is there: it may answer over SNMP alone.
        let silent = via.is_none();
        let via = via.take().unwrap_or("ports");
        let (mut found, _) = eyes.look(a, via, task, &keys).await;
        if silent {
            found.via.retain(|v| v != "ports");
        }
        Ok(Some(found).filter(|f| !silent || !f.services.is_empty() || !f.via.is_empty()))
    }

    async fn run(&self, run: &Run) -> Result<(), ScanError> {
        let plan: Plan =
            serde_json::from_value(run.plan.clone()).map_err(|e| ScanError::Not(e.to_string()))?;
        let ranges = Ranges::read(&plan.ranges, &plan.exclusions).map_err(|e| match e {
            Wrong::Ranges(why) | Wrong::Exclusions(why) => ScanError::Not(why),
        })?;
        let rate = u32::try_from(plan.rate).unwrap_or(1);
        let eyes = Eyes::new(self.snmp.clone(), rate, self.made.clone()).map_err(ScanError::Not)?;
        let eyes = Arc::new(eyes);
        let plan = Arc::new(plan);
        if plan.neighbors {
            return self.crawl(run, &eyes, &plan, &ranges).await;
        }
        let mut position = u32::try_from(run.position).unwrap_or(0);
        while position < ranges.len() {
            let block = ranges.from(position, BLOCK);
            position += u32::try_from(block.len()).unwrap_or(u32::MAX);
            let block: BTreeMap<_, _> = block.into_iter().map(|a| (a, None)).collect();
            let far = (count(position), count(ranges.len()));
            if self.step(run, (&eyes, &plan), block, far).await?.is_none() {
                return Ok(());
            }
        }
        Ok(())
    }

    /// Looks at the addresses that our devices know, then at those that the
    /// new ones know, and so on, but never outside of the ranges.
    async fn crawl(
        &self,
        run: &Run,
        eyes: &Arc<Eyes>,
        plan: &Arc<Plan>,
        ranges: &Ranges,
    ) -> Result<(), ScanError> {
        let mut conn = self.store.pool().acquire().await?;
        // Whom devices know was not kept, so after a restart it begins anew.
        store::anew(&mut conn, run.id).await?;
        let mut nearby: Nearby = store::known_nearby(&mut conn)
            .await?
            .into_iter()
            .filter_map(|(a, via)| {
                let via = ["lldp", "cdp", "arp"].into_iter().find(|v| *v == via)?;
                Some((a.parse().ok()?, via))
            })
            .collect();
        drop(conn);
        let mut seen: BTreeSet<Ipv4Addr> = BTreeSet::new();
        let mut waiting: BTreeMap<Ipv4Addr, Option<&'static str>> = BTreeMap::new();
        let mut done = 0;
        loop {
            // What a device says of its neighbor beats that it has its address.
            nearby.sort_by_key(|(_, via)| *via == "arp");
            for (a, via) in nearby {
                if ranges.contains(a) && seen.insert(a) {
                    waiting.insert(a, Some(via));
                }
            }
            if waiting.is_empty() {
                return Ok(());
            }
            let rest = match waiting.keys().nth(BLOCK).copied() {
                Some(a) => waiting.split_off(&a),
                None => BTreeMap::new(),
            };
            let block = std::mem::replace(&mut waiting, rest);
            done += block.len();
            let far = [done, seen.len()].map(|n| i32::try_from(n).unwrap_or(i32::MAX));
            match self.step(run, (eyes, plan), block, (far[0], far[1])).await? {
                Some(more) => nearby = more,
                None => return Ok(()),
            }
        }
    }

    /// One block of addresses, unless someone stops the run: whom the
    /// devices in it know.
    async fn step(
        &self,
        run: &Run,
        (eyes, plan): (&Arc<Eyes>, &Arc<Plan>),
        block: BTreeMap<Ipv4Addr, Option<&'static str>>,
        far: (i32, i32),
    ) -> Result<Option<Nearby>, ScanError> {
        let mut block = tokio::select! {
            looked = self.block(eyes, plan, block) => looked?,
            stopped = self.stopped(run.id) => {
                stopped?;
                return Ok(None);
            }
        };
        let nearby = std::mem::take(&mut block.nearby);
        Ok(self.keep(run, far, block).await?.then_some(nearby))
    }

    /// Returns when someone stopped the run, or deleted its scan.
    async fn stopped(&self, run: i64) -> Result<(), StoreError> {
        loop {
            tokio::time::sleep(STOP_EVERY).await;
            let mut conn = self.store.pool().acquire().await?;
            if !store::goes_on(&mut conn, run).await? {
                return Ok(());
            }
        }
    }

    /// Looks at some addresses, each with who told of it.
    async fn block(
        &self,
        eyes: &Arc<Eyes>,
        plan: &Arc<Plan>,
        block: BTreeMap<Ipv4Addr, Option<&'static str>>,
    ) -> Result<Block, ScanError> {
        let mut conn = self.store.pool().acquire().await?;
        let hosts = store::host_addresses(&mut conn).await?;
        let mut around = Around {
            sites: store::site_networks(&mut conn).await?,
            folder: plan.folder_id.unwrap_or(TOP),
            keys: HashMap::new(),
        };
        // Hosts are not looked at again, but their certificates are.
        let mut known_ones = Vec::new();
        if plan.certificates {
            let names: HashMap<String, String> =
                certificates::dns_names(&mut conn).await?.into_iter().collect();
            let hosts = block.keys().filter(|a| hosts.contains_key(&a.to_string()));
            known_ones.extend(hosts.map(|a| (*a, names.get(&a.to_string()).cloned())));
        }
        let all = block.len();
        let mut new = block;
        new.retain(|a, _| !hosts.contains_key(&a.to_string()));
        let known = i32::try_from(all - new.len()).unwrap_or(0);
        // A folder can be deleted while a scan goes on.
        if folders::get(&mut conn, around.folder).await?.is_none() {
            around.folder = TOP;
        }
        for a in new.keys() {
            let folder = around.folder(*a);
            if let Entry::Vacant(slot) = around.keys.entry(folder) {
                let keys = self.keys_of(&mut conn, folder, &plan.credential_ids).await?;
                slot.insert(Arc::new(keys));
            }
        }
        drop(conn);
        let (tried, looked) = (Arc::new(Semaphore::new(TRIED)), Arc::new(Semaphore::new(LOOKED)));
        let mut shown = JoinSet::new();
        for (a, name) in known_ones {
            let (eyes, looked) = (Arc::clone(eyes), Arc::clone(&looked));
            shown.spawn(async move {
                let _turn = looked.acquire().await.ok();
                eyes.certificates(a, name.as_deref()).await
            });
        }
        let mut tasks = JoinSet::new();
        let sweep = plan.certificates;
        let task = Arc::new(Task {
            look_for: plan.look_for.clone(),
            watch: plan.watch.clone(),
            nearby: plan.neighbors,
        });
        for (a, told) in new {
            let folder = around.folder(a);
            let keys = around.keys.get(&folder).cloned().unwrap_or_default();
            let (eyes, task) = (Arc::clone(eyes), Arc::clone(&task));
            let (tried, looked) = (Arc::clone(&tried), Arc::clone(&looked));
            tasks.spawn(async move {
                let turn = tried.acquire().await.ok();
                let Some(via) = eyes.alive(a, &task.look_for).await? else {
                    return Ok(None);
                };
                drop(turn);
                let _turn = looked.acquire().await.ok();
                let (mut found, nearby) = eyes.look(a, via, &task, &keys).await;
                found.via.extend(told.map(str::to_owned));
                found.folder_id = Some(folder);
                let certificates = if sweep {
                    eyes.certificates(a, found.dns.as_deref()).await
                } else {
                    Vec::new()
                };
                Ok(Some((a, found, nearby, certificates)))
            });
        }
        let mut nearby = Nearby::new();
        let mut certificates = Vec::new();
        let mut out: BTreeMap<Ipv4Addr, Found> = BTreeMap::new();
        while let Some(done) = tasks.join_next().await {
            match done {
                Ok(Ok(None)) => {}
                Ok(Ok(Some((a, found, knows, shows)))) => {
                    certificates.extend(shows);
                    out.insert(a, found);
                    nearby.extend(knows);
                }
                Ok(Err(e)) => {
                    let e: sentinel_probes::icmp::PingError = e;
                    return Err(ScanError::Not(e.to_string()));
                }
                // One that panics takes only its address with it.
                Err(e) => tracing::error!(error = %e, "looking at an address failed"),
            }
        }
        while let Some(done) = shown.join_next().await {
            match done {
                Ok(shows) => certificates.extend(shows),
                Err(e) => tracing::error!(error = %e, "looking for certificates failed"),
            }
        }
        Ok(Block {
            known,
            certificates,
            found: out.into_values().collect(),
            nearby,
        })
    }

    /// Notes what was found, one proposal for one device. `false` when the
    /// run was stopped.
    async fn keep(&self, run: &Run, far: (i32, i32), block: Block) -> Result<bool, StoreError> {
        let at = now();
        let Block {
            known,
            found: looked,
            certificates: shown,
            ..
        } = block;
        let mut tx = self.store.pool().begin().await?;
        for c in &shown {
            certificates::keep(&mut tx, c, run.scan_id, at).await?;
        }
        let mut tally = Tally {
            answered: i32::try_from(looked.len()).unwrap_or(i32::MAX),
            known,
            found: 0,
        };
        let addresses: Vec<String> = looked.iter().map(|f| f.is.address.clone()).collect();
        let macs = store::macs(&mut tx, &addresses).await?;
        for mut f in looked {
            f.is.mac = macs.get(&f.is.address).cloned();
            let hosts = store::hosts_like(&mut tx, &f.is, f.dns.as_deref()).await?;
            let which = Which {
                like: Some(&f.is),
                ..Which::default()
            };
            let mut rows = store::found(&mut tx, &which).await?;
            rows.retain(|r| same::device(&r.found.is, &f.is));
            if hosts.iter().any(|(_, h)| same::device(h, &f.is)) {
                tally.known += 1;
                store::forget(&mut tx, &rows.iter().map(|r| r.id).collect::<Vec<_>>()).await?;
                continue;
            }
            // What someone ignored stays so, whatever else is known of it.
            rows.sort_by_key(|r| (r.ignored_at.is_none(), r.first_seen, r.id));
            let mut rows = rows.into_iter();
            let Some(first) = rows.next() else {
                store::keep(&mut tx, None, &f, run.scan_id, at).await?;
                tally.found += 1;
                continue;
            };
            store::forget(&mut tx, &rows.map(|r| r.id).collect::<Vec<_>>()).await?;
            let both = run.started_at.is_some_and(|s| first.last_seen >= s);
            let f = same::merged(first.found, f, both);
            store::keep(&mut tx, Some(first.id), &f, run.scan_id, at).await?;
        }
        let goes_on = store::progress(&mut tx, run.id, far, tally).await?;
        if goes_on {
            tx.commit().await?;
        }
        Ok(goes_on)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fields(repeat: &str, at: &str, weekday: Option<i32>) -> ScanFields {
        ScanFields {
            name: "Offices".to_owned(),
            method: "every".to_owned(),
            ranges: vec!["10.20.0.0/24".to_owned()],
            exclusions: Vec::new(),
            credential_ids: Vec::new(),
            policy_id: 1,
            folder_id: None,
            rate: 200,
            repeat: Some(repeat.to_owned()),
            at_time: (!at.is_empty()).then(|| at.to_owned()),
            weekday,
            every_hours: at.is_empty().then_some(6),
            certificates: false,
        }
    }

    #[test]
    fn schedules_follow_the_clock_on_the_wall() {
        let zone = TimeZone::get("America/Chicago").expect("a time zone");
        let at = |t: &str| t.parse::<Timestamp>().expect("a time").as_second();
        let next = |f: &ScanFields, now: &str| {
            let t = next_time(f, at(now), &zone).expect("a time");
            Timestamp::from_second(t).expect("a time").to_string()
        };
        let nightly = fields("daily", "02:00", None);
        assert_eq!(next(&nightly, "2026-12-25T07:59:00Z"), "2026-12-25T08:00:00Z");
        assert_eq!(next(&nightly, "2026-12-25T08:00:00Z"), "2026-12-26T08:00:00Z");
        // Summer time: an hour earlier in UTC.
        assert_eq!(next(&nightly, "2026-07-01T12:00:00Z"), "2026-07-02T07:00:00Z");
        // 2026-12-25 is a Friday.
        let weekly = fields("weekly", "02:00", Some(5));
        assert_eq!(next(&weekly, "2026-12-25T07:00:00Z"), "2026-12-25T08:00:00Z");
        assert_eq!(next(&weekly, "2026-12-25T09:00:00Z"), "2027-01-01T08:00:00Z");
        assert_eq!(
            next(&fields("hours", "", None), "2026-12-25T07:00:00Z"),
            "2026-12-25T13:00:00Z"
        );
        let by_hand = ScanFields {
            repeat: None,
            ..fields("daily", "02:00", None)
        };
        assert_eq!(next_time(&by_hand, 0, &zone), None);
    }

    #[test]
    fn a_device_goes_to_the_site_of_its_network() {
        let net = |t: &str| t.parse::<IpNet>().expect("a network");
        let around = Around {
            sites: vec![(5, net("10.20.0.0/16")), (6, net("10.20.7.0/24"))],
            folder: 9,
            keys: HashMap::new(),
        };
        let of = |a: &str| around.folder(a.parse().expect("an address"));
        assert_eq!((of("10.20.1.1"), of("10.20.7.1"), of("10.30.0.1")), (5, 6, 9));
    }
}
