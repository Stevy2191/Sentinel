//! Live updates: tells open browser tabs which hosts changed, so they load
//! what they show again. The database announces changes on the channel
//! `sentinel_live` (migration 0025), whoever makes them; one task listens,
//! gathers a second's worth and hands it to every open stream
//! (`api/live.rs`). Developer notes: `v2/docs/dev/live-and-lists.md`.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use sentinel_store::Store;
use sqlx::postgres::PgListener;
use tokio::sync::broadcast;
use tokio::time::{Instant, timeout_at};

const CHANNEL: &str = "sentinel_live";
/// Changes are gathered this long, so a site going down is one message.
const GATHER: Duration = Duration::from_secs(1);
/// More hosts than this in one go: "anything may have changed".
const MANY: usize = 500;
/// Open streams per user (tabs), and in all (#45).
const PER_USER: usize = 20;
const IN_ALL: usize = 1000;

/// What changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    /// Something on these hosts: a state, their settings, or the host
    /// itself is new or gone.
    Hosts(Arc<[i64]>),
    /// Possibly anything.
    All,
    /// The server is stopping.
    Closing,
}

#[derive(Debug)]
struct Inner {
    changes: broadcast::Sender<Change>,
    open: Mutex<HashMap<i64, usize>>,
}

/// Hands changes to open streams. Cheap to clone.
#[derive(Debug, Clone)]
pub struct Live(Arc<Inner>);

impl Default for Live {
    fn default() -> Self {
        Self(Arc::new(Inner {
            changes: broadcast::channel(64).0,
            open: Mutex::default(),
        }))
    }
}

/// One open stream; counts toward the limits until dropped.
#[derive(Debug)]
pub struct Subscription {
    live: Live,
    user_id: i64,
    /// Changes from now on.
    pub changes: broadcast::Receiver<Change>,
}

impl Drop for Subscription {
    fn drop(&mut self) {
        let mut open = self.live.0.open.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(n) = open.get_mut(&self.user_id) {
            *n -= 1;
            if *n == 0 {
                open.remove(&self.user_id);
            }
        }
    }
}

impl Live {
    /// A stream for this user, or `None` when they (or everyone together)
    /// have too many open.
    pub fn subscribe(&self, user_id: i64) -> Option<Subscription> {
        let mut open = self.0.open.lock().unwrap_or_else(PoisonError::into_inner);
        if open.values().sum::<usize>() >= IN_ALL {
            return None;
        }
        let mine = open.entry(user_id).or_default();
        if *mine >= PER_USER {
            return None;
        }
        *mine += 1;
        drop(open);
        Some(Subscription {
            live: self.clone(),
            user_id,
            changes: self.0.changes.subscribe(),
        })
    }

    /// Tells every open stream.
    pub fn send(&self, change: Change) {
        // No one listening is fine.
        let _ = self.0.changes.send(change);
    }

    /// Listens to the database until the process ends.
    pub fn listen(&self, store: &Store) {
        let live = self.clone();
        let store = store.clone();
        tokio::spawn(async move {
            loop {
                if let Err(e) = live.relay(&store).await {
                    tracing::warn!(error = %e, "live updates: listening to the database failed; trying again");
                }
                tokio::time::sleep(Duration::from_secs(5)).await;
            }
        });
    }

    async fn relay(&self, store: &Store) -> Result<(), sqlx::Error> {
        let mut listener = PgListener::connect_with(store.pool()).await?;
        listener.listen(CHANNEL).await?;
        // Whatever happened while nobody listened.
        self.send(Change::All);
        loop {
            let mut batch = Batch::default();
            batch.add(listener.try_recv().await?.as_ref().map(|n| n.payload()));
            let until = Instant::now() + GATHER;
            while let Ok(next) = timeout_at(until, listener.try_recv()).await {
                batch.add(next?.as_ref().map(|n| n.payload()));
            }
            self.send(batch.change());
        }
    }
}

/// A second's worth of notifications.
#[derive(Debug, Default)]
struct Batch {
    hosts: BTreeSet<i64>,
    all: bool,
}

impl Batch {
    /// `None` means the connection was lost, so some may be missing.
    fn add(&mut self, payload: Option<&str>) {
        match payload.map(str::parse) {
            Some(Ok(id)) if self.hosts.len() < MANY => {
                self.hosts.insert(id);
            }
            _ => self.all = true,
        }
    }

    fn change(self) -> Change {
        if self.all {
            Change::All
        } else {
            Change::Hosts(self.hosts.into_iter().collect())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_batch_names_hosts_once_until_there_are_too_many() {
        let mut b = Batch::default();
        for p in ["7", "3", "7"] {
            b.add(Some(p));
        }
        assert_eq!(b.change(), Change::Hosts(Arc::from([3, 7])));

        let mut b = Batch::default();
        for i in 0..=MANY {
            b.add(Some(&i.to_string()));
        }
        assert_eq!(b.change(), Change::All);

        let mut b = Batch::default();
        b.add(None);
        assert_eq!(b.change(), Change::All);
    }

    #[test]
    fn streams_are_limited_per_user_and_given_back() {
        let live = Live::default();
        let mut open: Vec<_> = (0..PER_USER).filter_map(|_| live.subscribe(1)).collect();
        assert_eq!(open.len(), PER_USER);
        assert!(live.subscribe(1).is_none());
        assert!(live.subscribe(2).is_some());
        open.pop();
        assert!(live.subscribe(1).is_some());
    }
}
