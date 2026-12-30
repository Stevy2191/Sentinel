//! The network tools (phase 4, F3): ping, MTR, traceroute, DNS lookup, port
//! check and certificate check from this server, a few at a time; ping and
//! traceroute also from a device ([`device`]). While one
//! runs, what it found so far is here; at the end it goes to the database.
//! Developer notes: `v2/docs/dev/network-tools.md`.

pub mod device;
pub mod found;
pub mod job;
pub mod run;
pub mod targets;

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use sentinel_store::tool_runs::{self, NewRun};
use sentinel_store::{Store, StoreError};
use tokio::sync::oneshot;
use tokio::task::AbortHandle;

use device::Through;
use found::Found;
use job::Job;
use run::{Shared, Whom};

/// Runs at once, of one person and of everyone together.
const PER_USER: usize = 3;
const IN_ALL: usize = 10;
/// Starts of one person in a minute.
const PER_MINUTE: usize = 30;
/// No run takes longer.
const LONGEST: Duration = Duration::from_secs(180);

/// How a run ended.
#[derive(Debug, Clone, PartialEq)]
pub struct Ended {
    /// What it found.
    pub found: Found,
    /// Why it failed.
    pub error: Option<String>,
}

#[derive(Debug)]
struct Running {
    user_id: i64,
    found: Shared,
    task: AbortHandle,
    /// It is being written to the database.
    ending: bool,
    tell: Option<oneshot::Sender<Ended>>,
}

#[derive(Debug, Default)]
struct Inner {
    running: HashMap<i64, Running>,
    /// Being started: they count, but have no id yet.
    starting: HashMap<i64, usize>,
    starts: HashMap<i64, VecDeque<Instant>>,
}

/// The runs that go on. Cheap to clone.
#[derive(Debug, Clone, Default)]
pub struct Tools(Arc<Mutex<Inner>>);

/// Why a run cannot start now.
#[derive(Debug, thiserror::Error)]
pub enum CannotStart {
    /// Limits.
    #[error("{0}")]
    TooMany(&'static str),
    /// The database.
    #[error(transparent)]
    Store(#[from] StoreError),
}

/// A place among the runs that are being started.
struct Place {
    tools: Tools,
    user_id: i64,
}

impl Drop for Place {
    fn drop(&mut self) {
        let mut inner = self.tools.lock();
        if let Some(n) = inner.starting.get_mut(&self.user_id) {
            *n -= 1;
            if *n == 0 {
                inner.starting.remove(&self.user_id);
            }
        }
    }
}

impl Tools {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn place(&self, user_id: i64) -> Result<Place, CannotStart> {
        let mut inner = self.lock();
        let starting: usize = inner.starting.values().sum();
        let own = inner.running.values().filter(|r| r.user_id == user_id).count()
            + inner.starting.get(&user_id).copied().unwrap_or(0);
        if own >= PER_USER {
            return Err(CannotStart::TooMany(
                "You have 3 tools running. Wait for one to end, or stop it.",
            ));
        }
        if inner.running.len() + starting >= IN_ALL {
            return Err(CannotStart::TooMany(
                "Other tools are still running. Try again in a few seconds.",
            ));
        }
        let now = Instant::now();
        inner.starts.retain(|_, all| {
            all.retain(|t| now.duration_since(*t) < Duration::from_secs(60));
            !all.is_empty()
        });
        let starts = inner.starts.entry(user_id).or_default();
        if starts.len() >= PER_MINUTE {
            return Err(CannotStart::TooMany(
                "That is 30 runs in a minute. Wait a moment.",
            ));
        }
        starts.push_back(now);
        *inner.starting.entry(user_id).or_default() += 1;
        Ok(Place {
            tools: self.clone(),
            user_id,
        })
    }

    /// Starts a run, on this server or through a device; returns its id, and
    /// what tells of its end.
    ///
    /// # Errors
    /// When too many run, or the database fails.
    pub async fn start(
        &self,
        store: &Store,
        new: &NewRun<'_>,
        job: Job,
        whom: Whom,
        through: Option<Through>,
    ) -> Result<(i64, oneshot::Receiver<Ended>), CannotStart> {
        // Assistants, which are no users, share one place.
        let who = new.user_id.unwrap_or_default();
        let _place = self.place(who)?;
        let mut conn = store.pool().acquire().await.map_err(StoreError::from)?;
        let id = tool_runs::insert(&mut conn, new).await?;
        drop(conn);
        let found: Shared = Arc::new(Mutex::new(run::nothing(&job, &whom)));
        let (tell, told) = oneshot::channel();
        // Held until the run is in the list, so that it cannot end before.
        let mut inner = self.lock();
        let (tools, store, shared) = (self.clone(), store.clone(), Arc::clone(&found));
        let task = tokio::spawn(async move {
            let work = async {
                match through {
                    Some(device) => device.run(job, whom, shared).await,
                    None => run::run(job, whom, shared).await,
                }
            };
            let done = tokio::time::timeout(LONGEST, work).await;
            let error = match done {
                Ok(Ok(())) => None,
                Ok(Err(e)) => Some(e),
                Err(_) => Some("It took too long.".to_owned()),
            };
            let status = if error.is_some() { "failed" } else { "done" };
            tools.end(&store, id, status, error).await;
        });
        inner.running.insert(
            id,
            Running {
                user_id: who,
                found,
                task: task.abort_handle(),
                ending: false,
                tell: Some(tell),
            },
        );
        Ok((id, told))
    }

    /// What a run found so far; `None` when it is not running.
    pub fn found(&self, id: i64) -> Option<Found> {
        let found = Arc::clone(&self.lock().running.get(&id)?.found);
        let found = found.lock().unwrap_or_else(PoisonError::into_inner);
        Some(found.clone())
    }

    /// Stops a run and keeps what it found. Nothing happens when it is over.
    pub async fn stop(&self, store: &Store, id: i64) {
        self.end(store, id, "stopped", None).await;
    }

    async fn end(&self, store: &Store, id: i64, status: &str, error: Option<String>) {
        let (found, tell) = {
            let mut inner = self.lock();
            let Some(run) = inner.running.get_mut(&id).filter(|r| !r.ending) else {
                return;
            };
            run.ending = true;
            if status == "stopped" {
                run.task.abort();
            }
            let found = run.found.lock().unwrap_or_else(PoisonError::into_inner).clone();
            (found, run.tell.take())
        };
        if let Err(e) = keep(store, id, status, &found, error.as_deref()).await {
            tracing::error!(run = id, error = %e, "what a tool found was not saved");
        }
        self.lock().running.remove(&id);
        if let Some(tell) = tell {
            // Nobody may be waiting.
            let _ = tell.send(Ended { found, error });
        }
    }
}

async fn keep(
    store: &Store,
    id: i64,
    status: &str,
    found: &Found,
    error: Option<&str>,
) -> Result<(), StoreError> {
    let mut conn = store.pool().acquire().await?;
    let json = serde_json::to_value(found).unwrap_or_default();
    let summary = if error.is_some() {
        String::new()
    } else {
        found.summary()
    };
    tool_runs::finish(&mut conn, id, status, &json, &summary, error).await
}
