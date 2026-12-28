//! Updating agents (phase 5, C4). The image has a release of the agent beside
//! the web interface; an agent whose program is another one can be told to get
//! it. One goes first, and the others follow when that one came back. Developer
//! notes: `v2/docs/dev/agent.md`.
//!
//! What goes on is kept in memory: after a restart of the server, agents that
//! were not told yet are simply still behind.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use sentinel_core::agent::messages::{MAX_JOB_SECONDS, Outcome, What};
use sentinel_core::agent::release::Release;
use sentinel_store::agents::{self as store, Agent};
use sentinel_store::audit::{Actor, Origin};
use sentinel_store::{Store, StoreError};
use serde_json::json;

use super::calls::{CallError, Calls};

/// An agent has this long to come back with its new program: its updater goes
/// back to the old one after 5 minutes, and dpkg may be busy before that.
const PATIENCE: Duration = Duration::from_secs(900);
const LOOK: Duration = Duration::from_secs(3);
/// After the first: the time between two, so that a site's line and this server
/// do not have them all at once.
const BETWEEN: Duration = Duration::from_secs(2);
const LIST: &str = "agent/release.txt";
const SIGNATURE: &str = "agent/release.sig";

/// How an agent stands to the release that this server has.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Update {
    /// It is the same.
    Current,
    /// It can be updated from here.
    Available,
    /// It is another, and somebody has to run the install command.
    ByHand,
    /// It is being updated, or waits for its turn.
    Going,
    /// The last try did not work.
    Failed,
}

/// The release that this server hands out.
#[derive(Debug, Clone)]
pub struct Ours {
    release: Release,
    signed: bool,
}

impl Ours {
    /// Nothing where the server has no packages, as in development.
    pub async fn read(web: Option<&Path>) -> Option<Self> {
        let web = web?;
        let text = tokio::fs::read(web.join(LIST)).await.ok()?;
        Some(Self {
            release: Release::read(&text)?,
            signed: tokio::fs::try_exists(web.join(SIGNATURE)).await.unwrap_or(false),
        })
    }

    /// The program that this agent would have.
    fn program(&self, agent: &Agent) -> Option<String> {
        let arch = match agent.arch.as_str() {
            "x86_64" => "amd64",
            "aarch64" => "arm64",
            _ => return None,
        };
        let name = match agent.os.as_str() {
            "linux" => format!("linux-{arch}/sentinel-agent"),
            "windows" => format!("windows-{arch}/sentinel-agent.exe"),
            _ => return None,
        };
        let sum = self.release.sha256(&name)?;
        Some(sum.iter().map(|b| format!("{b:02x}")).collect())
    }

    /// How an agent stands, apart from what goes on.
    pub fn compare(&self, agent: &Agent) -> Option<Update> {
        let wanted = self.program(agent)?;
        if agent.program.as_ref() == Some(&wanted) {
            return Some(Update::Current);
        }
        // Windows gets its own updater later.
        let alone = self.signed && agent.program.is_some() && agent.os == "linux";
        Some(match (alone, agent.update_failed.is_empty()) {
            (false, _) => Update::ByHand,
            (true, false) => Update::Failed,
            (true, true) => Update::Available,
        })
    }
}

/// Whether a text is a SHA-256 in hexadecimal.
pub(super) fn is_sha256(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// What goes on, by agent.
#[derive(Debug, Clone, Default)]
pub struct Updates(Arc<Mutex<HashMap<i64, Going>>>);

#[derive(Debug, Clone, PartialEq, Eq)]
enum Going {
    On,
    /// It did not even start, and why.
    Failed(String),
}

impl Updates {
    fn all(&self) -> MutexGuard<'_, HashMap<i64, Going>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn set(&self, agent: i64, going: Option<Going>) {
        match going {
            Some(going) => self.all().insert(agent, going),
            None => self.all().remove(&agent),
        };
    }

    /// How an agent stands, and why its update did not work.
    pub fn look(&self, ours: Option<&Ours>, agent: &Agent) -> (Option<Update>, Option<String>) {
        // One that is revoked or waits gets nothing.
        let ours = ours.filter(|_| agent.state == "trusted");
        let Some(stands) = ours.and_then(|o| o.compare(agent)) else {
            return (None, None);
        };
        match (stands, self.all().get(&agent.id)) {
            (Update::Current | Update::ByHand, _) => (Some(stands), None),
            (_, Some(Going::On)) => (Some(Update::Going), None),
            (_, Some(Going::Failed(why))) => (Some(Update::Failed), Some(why.clone())),
            (Update::Failed, None) => (Some(stands), Some(agent.update_failed.clone())),
            (_, None) => (Some(stands), None),
        }
    }

    /// Updates these agents in the background: the first alone, the others when
    /// it came back. Returns how many there are.
    pub async fn start(
        &self,
        store: &Store,
        calls: &Calls,
        ours: Ours,
        agents: Vec<Agent>,
        who: (&Actor, &Origin),
    ) -> Result<usize, StoreError> {
        let mut turn = Vec::new();
        let mut tx = store.pool().begin().await?;
        for agent in agents {
            let ready = matches!(ours.compare(&agent), Some(Update::Available | Update::Failed));
            let going = self.all().get(&agent.id) == Some(&Going::On);
            let Some(host) = agent
                .host_id
                .filter(|_| agent.state == "trusted" && ready && !going)
            else {
                continue;
            };
            let detail = json!({ "hosts": [host], "release": ours.release.number });
            super::log(&mut tx, who, "agent.update", &agent, detail).await?;
            store::update_begins(&mut tx, agent.id).await?;
            turn.push((agent, host));
        }
        tx.commit().await?;
        for (agent, _) in &turn {
            self.set(agent.id, Some(Going::On));
        }
        let count = turn.len();
        let (me, store, calls) = (self.clone(), store.clone(), calls.clone());
        tokio::spawn(async move { me.go(&store, &calls, &ours, turn).await });
        Ok(count)
    }

    async fn go(&self, store: &Store, calls: &Calls, ours: &Ours, turn: Vec<(Agent, i64)>) {
        let mut turn = turn.into_iter();
        // One that is away says nothing about the release: the next goes first.
        for (agent, host) in turn.by_ref() {
            match self.one(store, calls, ours, &agent, host).await {
                Came::Back => break,
                Came::Away => {}
                Came::Wrong => {
                    for (agent, _) in turn {
                        let why = "The update did not work on the first server, so this one was left alone.";
                        self.set(agent.id, Some(Going::Failed(why.to_owned())));
                    }
                    return;
                }
            }
        }
        for (agent, host) in turn {
            let (me, store, calls, ours) = (self.clone(), store.clone(), calls.clone(), ours.clone());
            tokio::spawn(async move { me.one(&store, &calls, &ours, &agent, host).await });
            tokio::time::sleep(BETWEEN).await;
        }
    }

    /// Updates one agent, and notes how that went.
    async fn one(&self, store: &Store, calls: &Calls, ours: &Ours, agent: &Agent, host: i64) -> Came {
        let wrong = |why: String| {
            tracing::warn!(agent = agent.id, host, why, "an agent was not updated");
            self.set(agent.id, Some(Going::Failed(why)));
        };
        let asked = match calls.ask(host, What::Update, MAX_JOB_SECONDS) {
            Ok(asked) => asked,
            Err(e @ (CallError::Away | CallError::Busy)) => {
                wrong(e.to_string());
                return Came::Away;
            }
        };
        match asked.await {
            Ok(Outcome::Done { .. }) => {}
            Ok(Outcome::Failed { why }) => {
                wrong(sentinel_probes::tcp::printable(why.as_bytes(), 500));
                return Came::Wrong;
            }
            Ok(Outcome::Cannot) => {
                wrong("This agent cannot update itself. Run the install command there once more.".to_owned());
                return Came::Away;
            }
            // It may have been stopped by its own update before it said so.
            Ok(Outcome::TooLong) | Err(_) => {}
        }
        let end = tokio::time::Instant::now() + PATIENCE;
        while tokio::time::Instant::now() < end {
            tokio::time::sleep(LOOK).await;
            let now = match load(store, agent.id).await {
                Ok(Some(now)) => now,
                Ok(None) => break,
                Err(e) => {
                    tracing::warn!(error = %e, "an agent's update could not be followed");
                    continue;
                }
            };
            match ours.compare(&now) {
                Some(Update::Current) => {
                    self.set(agent.id, None);
                    return Came::Back;
                }
                // It started again and says why it is still the old one.
                Some(Update::Failed) => {
                    wrong(now.update_failed);
                    return Came::Wrong;
                }
                _ => {}
            }
        }
        wrong("It did not come back with the new program.".to_owned());
        Came::Wrong
    }
}

enum Came {
    Back,
    /// It could not be asked.
    Away,
    Wrong,
}

async fn load(store: &Store, id: i64) -> Result<Option<Agent>, StoreError> {
    let mut conn = store.pool().acquire().await?;
    Ok(store::list(&mut conn, Some(id)).await?.pop())
}
