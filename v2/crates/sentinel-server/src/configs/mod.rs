//! Copies of the configurations of network devices (phase 4, G2 to G4):
//! every night and on demand, over SSH. [`plan`] says which devices, [`kept`]
//! how a copy is stored, [`session`] signs in, [`rules`] what it must have, [`told`] who hears of
//! it. Developer notes: `v2/docs/dev/config-backup.md`; user-facing:
//! `v2/help/config-backup.md`.

pub mod kept;
pub mod plan;
pub mod rules;
pub mod session;
pub mod told;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use jiff::civil::Time;
use jiff::tz::TimeZone;
use sentinel_store::device_configs as store;
use sentinel_store::{Store, StoreError};
use tokio::sync::Notify;
use tokio::task::JoinSet;
use zeroize::Zeroizing;

use crate::backups::last_due;
use crate::ingest::Judge;
use crate::secrets::{KeyRing, SecretsError};
use crate::triggers::now;
use plan::{Plan, Plans};
use session::{NO_SYSTEM, Task, With, signed_in};

/// Devices that are read at the same time.
const AT_ONCE: usize = 8;
/// The nightly copies begin at this time, in the time zone of All hosts: an
/// hour before Sentinel backs itself up, so that they are in that backup.
const NIGHTLY: Time = Time::constant(1, 0, 0, 0);
/// Devices that are due are looked for this often.
const EVERY: Duration = Duration::from_secs(20);

/// Somebody asked for a copy, or changed a rule.
static WAKE: Notify = Notify::const_new();

/// Looks for work at once.
pub fn wake() {
    WAKE.notify_one();
}

/// Why nothing came of it.
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    /// It cannot be opened, such as after a lost secret key.
    #[error("The copy cannot be opened: {0}")]
    Secrets(#[from] SecretsError),
    /// It cannot be unpacked.
    #[error("The copy cannot be read: {0}")]
    Io(#[from] std::io::Error),
    /// It is of a system that this version does not know.
    #[error("This version of Sentinel cannot read the copy.")]
    Unknown,
    /// Database failure.
    #[error(transparent)]
    Store(StoreError),
}

/// Copies one device.
async fn copy(
    store_: &Store,
    keys: &Arc<KeyRing>,
    plans: &Plans,
    due: &Due,
) -> Result<Result<Option<i64>, String>, ConfigError> {
    let Some(system) = due.plan.system else {
        return Ok(Err(NO_SYSTEM.to_owned()));
    };
    let mut task = Task::Config(Zeroizing::default());
    let done = signed_in(store_, keys, plans, due.host, &due.plan, due.with, &mut task).await?;
    if let (Ok(_), Task::Config(sent)) = (&done, task) {
        let mut conn = store_.pool().acquire().await.map_err(StoreError::from)?;
        kept::keep(&mut conn, keys, due.host, system, sent).await?;
    }
    Ok(done)
}

/// Copies one device and writes down how it went.
async fn one(store_: Store, keys: Arc<KeyRing>, plans: Arc<Plans>, due: Due) -> Result<(), ConfigError> {
    let done = copy(&store_, &keys, &plans, &due).await;
    let mut conn = store_.pool().acquire().await.map_err(StoreError::from)?;
    match done {
        Ok(Ok(credential)) => store::worked(&mut conn, due.host, credential).await?,
        Ok(Err(why)) => store::failed(&mut conn, due.host, &why, due.nightly).await?,
        Err(e) => {
            store::failed(&mut conn, due.host, &e.to_string(), due.nightly).await?;
            return Err(e);
        }
    }
    Ok(())
}

/// A device to copy now.
struct Due {
    host: i64,
    plan: Plan,
    /// The sign-ins to use.
    with: With,
    /// It is its turn this night: if that fails, the night counts.
    nightly: bool,
}

/// Copies what is due, a few devices at a time.
pub struct Copier {
    store: Store,
    keys: Arc<KeyRing>,
    running: HashSet<i64>,
    tasks: JoinSet<i64>,
    /// Read again at every look for work, not after every device.
    plans: Option<Arc<Plans>>,
    judge: Judge,
    told: told::Told,
    /// Only what somebody asks for.
    asked_only: bool,
}

impl Copier {
    /// One that has nothing to do yet.
    pub fn new(store: Store, keys: Arc<KeyRing>) -> Self {
        Self {
            store,
            keys,
            running: HashSet::new(),
            tasks: JoinSet::new(),
            plans: None,
            judge: Judge::default(),
            told: told::Told::default(),
            asked_only: false,
        }
    }

    async fn due(&self, plans: &Plans, at: i64) -> Result<Vec<Due>, StoreError> {
        let mut conn = self.store.pool().acquire().await?;
        let zone = sentinel_store::folders::top_time_zone(&mut conn).await?;
        let night = last_due(at, NIGHTLY, &TimeZone::get(&zone).unwrap_or(TimeZone::UTC));
        let rows = store::copies(&mut conn, None).await?;
        let mut rows: HashMap<i64, _> = rows.into_iter().map(|r| (r.host_id, r)).collect();
        let mut due: Vec<(bool, Due)> = Vec::new();
        for h in store::hosts(&mut conn).await?.into_iter().filter(|h| h.enabled) {
            if self.running.contains(&h.id) {
                continue;
            }
            let plan = plans.of(h.id);
            let row = rows.remove(&h.id).unwrap_or_default();
            let own = row.own_credential_id.filter(|_| row.asked_at.is_some());
            if !plan.on || plan.system.is_none() || (plan.credentials.is_empty() && own.is_none()) {
                continue;
            }
            let nightly = row.tried_at.is_some_and(|t| t < night);
            // `running`: it fell over in the middle.
            // Not where only a rule vouches for the device: a password would go to
            // whatever computer says that it is a switch.
            let by_itself = !h.unmet && (row.tried_at.is_none() || nightly || row.running);
            if row.asked_at.is_some() || (by_itself && !self.asked_only) {
                let of = Due {
                    host: h.id,
                    plan,
                    with: own.map_or(With::Shared(row.credential_id), With::Own),
                    // Nobody's own sign-in counts for the night.
                    nightly: nightly && own.is_none(),
                };
                due.push((row.asked_at.is_none(), of));
            }
        }
        // First those that somebody waits for.
        due.sort_by_key(|(quiet, d)| (*quiet, d.host));
        Ok(due.into_iter().map(|(_, d)| d).collect())
    }

    /// Starts as many as may run, and tells about what is done.
    async fn round(&mut self, at: i64) -> Result<(), ConfigError> {
        let plans = match self.plans.take() {
            Some(p) => p,
            None => {
                let mut conn = self.store.pool().acquire().await.map_err(StoreError::from)?;
                Arc::new(Plans::load(&mut conn).await?)
            }
        };
        self.plans = Some(plans.clone());
        for due in self.due(&plans, at).await? {
            if self.tasks.len() >= AT_ONCE {
                break;
            }
            let mut conn = self.store.pool().acquire().await.map_err(StoreError::from)?;
            if !store::begins(&mut conn, due.host, due.with.own()).await? {
                continue;
            }
            drop(conn);
            let host = due.host;
            self.running.insert(host);
            let (store_, keys, plans) = (self.store.clone(), self.keys.clone(), plans.clone());
            self.tasks.spawn(async move {
                if let Err(e) = one(store_, keys, plans, due).await {
                    tracing::warn!(host, error = %e, "copying a configuration failed");
                }
                host
            });
        }
        rules::check_all(&self.store, &self.keys).await?;
        told::tell(&self.store, &plans, &mut self.judge, &mut self.told, at).await?;
        Ok(())
    }

    /// Waits until one is done. None when nothing runs.
    async fn next(&mut self) -> Option<()> {
        match self.tasks.join_next().await? {
            Ok(host) => {
                self.running.remove(&host);
            }
            Err(e) => {
                // It fell over: nobody knows which, so all others go on and
                // it is freed when they are done.
                tracing::warn!(error = %e, "copying a configuration ended early");
                if self.tasks.is_empty() {
                    self.running.clear();
                }
            }
        }
        Some(())
    }

    /// Copies everything that is due.
    pub async fn all(&mut self, at: i64) -> Result<(), ConfigError> {
        self.plans = None;
        loop {
            self.round(at).await?;
            if self.next().await.is_none() {
                return Ok(());
            }
        }
    }
}

/// Copies devices from now on; with `asked_only` just those that somebody
/// asks for.
pub fn spawn(store_: Store, keys: Arc<KeyRing>, asked_only: bool) {
    tokio::spawn(async move {
        let again = async { store::interrupted(&mut *store_.pool().acquire().await?).await };
        if let Err(e) = again.await {
            tracing::warn!(error = %e, "looking for interrupted copies failed");
        }
        let mut copier = Copier::new(store_, keys);
        copier.asked_only = asked_only;
        let mut every = tokio::time::interval(EVERY);
        every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                _ = every.tick() => copier.plans = None,
                () = WAKE.notified() => copier.plans = None,
                Some(()) = copier.next() => {}
            }
            if let Err(e) = copier.round(now()).await {
                tracing::warn!(error = %e, "copying configurations failed");
            }
        }
    });
}
