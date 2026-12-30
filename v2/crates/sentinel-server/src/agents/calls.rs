//! What agents are asked to do (phase 5, B5). An agent keeps one request
//! waiting at the server; it is answered when there is something to do, when
//! the agent's settings changed, or after 50 seconds.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use sentinel_core::agent::files::MAX_PATHS;
use sentinel_core::agent::logs::{Log, MAX_LOGS};
use sentinel_core::agent::messages::{Answer, Instruction, Outcome, Settings, ToDo, Wait, What};
use sentinel_core::agent::programs::MAX_WATCHED;
use sentinel_store::{Store, StoreError, agents as store_agents};
use sha2::{Digest, Sha256};
use tokio::sync::{oneshot, watch};

use super::updates::Updates;
use crate::push::Windows;
use crate::rules::Evaluator;

/// Requests that wait, and results, that one agent may send in a minute.
const PER_MINUTE: u32 = 60;
/// Settings are read again this often, for all agents together, while one of
/// them waits.
const LOOK: Duration = Duration::from_secs(3);
/// An agent that waited this long ago is still there: it comes back at once.
const BETWEEN: Duration = Duration::from_secs(10);
/// An instruction that got no result is sent again after this long.
const AGAIN: Duration = Duration::from_secs(15);
/// The time for an instruction to arrive and its result to come back.
const WAY: Duration = Duration::from_secs(30);
/// Instructions that wait for one agent.
const MOST: usize = 10;

/// Why an agent was not asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum CallError {
    #[error("The host's agent is not connected.")]
    Away,
    #[error("The host's agent still has too much to do.")]
    Busy,
}

/// The requests of all agents. Cheap to clone.
#[derive(Clone, Default)]
pub struct Calls(Arc<Inner>);

#[derive(Default)]
struct Inner {
    /// By host.
    hosts: Mutex<HashMap<i64, Line>>,
    limits: Mutex<Option<Windows<i64>>>,
    /// Goes up when those that wait should look.
    changed: watch::Sender<u64>,
    known: tokio::sync::Mutex<Option<Arc<Known>>>,
    closing: AtomicBool,
    updates: Updates,
}

impl std::fmt::Debug for Calls {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Calls")
    }
}

/// What there is between the server and one host.
#[derive(Default)]
struct Line {
    /// Requests that wait: more than one when a connection broke and the
    /// agent came back. Only the newest counts.
    waiting: usize,
    newest: u64,
    /// When the last one ended.
    ended: Option<Instant>,
    jobs: Vec<Job>,
}

struct Job {
    instruction: Instruction,
    until: Instant,
    sent: Option<Instant>,
    /// Whoever wants to know what came of it.
    done: Option<oneshot::Sender<Outcome>>,
}

/// Who is trusted, and how each works.
struct Known {
    at: Instant,
    /// By agent.
    settings: HashMap<i64, Settings>,
    rules: Arc<Evaluator>,
}

impl Known {
    async fn load(store: &Store) -> Result<Self, StoreError> {
        let mut conn = store.pool().acquire().await?;
        let trusted = store_agents::trusted(&mut conn).await?;
        let eval = Evaluator::load(&mut conn).await?;
        let mut wanted: HashMap<i64, Wanted> = HashMap::new();
        for w in store_agents::watched(&mut conn).await? {
            let of = wanted.entry(w.host).or_default();
            match w.part.as_str() {
                super::programs::PART => of.programs.push(w.what),
                super::logs::PART => {
                    let params = serde_json::from_str(&w.what).unwrap_or_default();
                    of.logs
                        .extend(super::logs::Settings::parse(&params).map(super::logs::Settings::log));
                }
                _ => of.files.push(w.what),
            }
        }
        let settings = trusted
            .into_iter()
            .map(|(agent, host)| {
                let every = eval.value(host, "agent.report_interval_seconds");
                let every = every.and_then(|v| u32::try_from(v.as_u64()?).ok());
                (
                    agent,
                    settings(
                        every.unwrap_or(super::intake::REPORT_SECONDS),
                        wanted.remove(&host).unwrap_or_default(),
                    ),
                )
            })
            .collect();
        Ok(Self {
            at: Instant::now(),
            settings,
            rules: Arc::new(eval),
        })
    }
}

/// What people want checked on one host.
#[derive(Debug, Default)]
struct Wanted {
    files: Vec<String>,
    programs: Vec<String>,
    logs: Vec<Log>,
}

/// The version stands for the content, so that nobody has to count.
fn settings(report_seconds: u32, mut wanted: Wanted) -> Settings {
    wanted.files.truncate(MAX_PATHS);
    wanted.programs.truncate(MAX_WATCHED);
    wanted.logs.truncate(MAX_LOGS);
    let mut settings = Settings {
        version: 0,
        report_seconds: report_seconds.clamp(10, 3_600),
        files: wanted.files,
        programs: wanted.programs,
        logs: wanted.logs,
    };
    let hash: [u8; 32] = Sha256::digest(serde_json::to_vec(&settings).unwrap_or_default()).into();
    let mut version = [0; 8];
    version.copy_from_slice(&hash[..8]);
    // An agent without settings says 0.
    settings.version = u64::from_le_bytes(version).max(1);
    settings
}

/// One request that waits, until dropped: also when its connection breaks.
struct Here<'a> {
    calls: &'a Calls,
    host: i64,
    number: u64,
}

impl Drop for Here<'_> {
    fn drop(&mut self) {
        if let Some(line) = self.calls.hosts().get_mut(&self.host) {
            line.waiting -= 1;
            line.ended = Some(Instant::now());
        }
    }
}

impl Here<'_> {
    fn is_newest(&self) -> bool {
        self.calls
            .hosts()
            .get(&self.host)
            .is_some_and(|line| line.newest == self.number)
    }
}

impl Calls {
    /// The updates of agents that go on.
    pub fn updates(&self) -> &Updates {
        &self.0.updates
    }

    /// Asks the agent of a host to do something, within so many seconds. What
    /// comes of it arrives in the receiver, or its other end is dropped when
    /// nothing came in time.
    pub fn ask(&self, host: i64, what: What, seconds: u32) -> Result<oneshot::Receiver<Outcome>, CallError> {
        let mut id = [0; 8];
        getrandom::fill(&mut id).map_err(|_| CallError::Busy)?;
        let now = Instant::now();
        let mut hosts = self.hosts();
        let line = hosts.get_mut(&host).ok_or(CallError::Away)?;
        if line.waiting == 0 && line.ended.is_none_or(|e| now.duration_since(e) > BETWEEN) {
            return Err(CallError::Away);
        }
        line.jobs.retain(|j| j.until > now);
        if line.jobs.len() >= MOST {
            return Err(CallError::Busy);
        }
        let (done, result) = oneshot::channel();
        line.jobs.push(Job {
            instruction: Instruction {
                id: u64::from_le_bytes(id),
                seconds,
                what,
            },
            until: now + Duration::from_secs(seconds.into()) + WAY,
            sent: None,
            done: Some(done),
        });
        drop(hosts);
        self.wake();
        Ok(result)
    }

    /// Takes what came of an instruction. One that nobody waits for any more
    /// is dropped.
    pub fn finish(&self, host: i64, id: u64, outcome: Outcome) {
        let mut hosts = self.hosts();
        let Some(line) = hosts.get_mut(&host) else {
            return;
        };
        if let Some(at) = line.jobs.iter().position(|j| j.instruction.id == id)
            && let Some(done) = line.jobs.remove(at).done
        {
            // No one listening is fine.
            let _ = done.send(outcome);
        }
    }

    /// The rules as they are now, or were a moment ago.
    pub(super) async fn rules(&self, store: &Store) -> Result<Arc<Evaluator>, StoreError> {
        Ok(Arc::clone(&self.known(store).await?.rules))
    }

    /// Someone's trust changed: those that wait look again at once.
    pub async fn trust_changed(&self) {
        *self.0.known.lock().await = None;
        self.wake();
    }

    /// The server stops: open requests would hold it.
    pub fn close(&self) {
        self.0.closing.store(true, Ordering::Relaxed);
        self.wake();
    }

    /// Seconds to wait, for an agent that asks too often.
    pub fn over(&self, agent: i64) -> Option<u32> {
        let mut limits = self.0.limits.lock().unwrap_or_else(PoisonError::into_inner);
        let limits = limits.get_or_insert_with(|| Windows::new(PER_MINUTE));
        limits.hit(&agent, Instant::now()).map(super::reports::seconds)
    }

    /// Answers a waiting request when there is something to say. The caller
    /// has made sure that the agent is trusted, and holds no connection to
    /// the database.
    pub async fn wait(
        &self,
        store: &Store,
        (agent, host): (i64, i64),
        asked: Wait,
    ) -> Result<Answer<ToDo>, StoreError> {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(asked.hold().into());
        let mut changed = self.0.changed.subscribe();
        let here = self.arrive(host);
        loop {
            changed.borrow_and_update();
            if self.0.closing.load(Ordering::Relaxed) {
                return Ok(Answer::Later { seconds: 5 });
            }
            if !here.is_newest() {
                return Ok(Answer::Ok(ToDo::default()));
            }
            let known = self.known(store).await?;
            let Some(settings) = known.settings.get(&agent) else {
                // The next one hears why.
                return Ok(Answer::Later { seconds: 1 });
            };
            let to_do = ToDo {
                settings: (settings.version != asked.settings).then(|| settings.clone()),
                instructions: self.due(host),
            };
            if to_do != ToDo::default() {
                return Ok(Answer::Ok(to_do));
            }
            tokio::select! {
                () = tokio::time::sleep_until(deadline) => return Ok(Answer::Ok(ToDo::default())),
                _ = changed.changed() => {}
                () = tokio::time::sleep(LOOK) => {}
            }
        }
    }

    fn arrive(&self, host: i64) -> Here<'_> {
        let mut hosts = self.hosts();
        let line = hosts.entry(host).or_default();
        line.waiting += 1;
        line.newest += 1;
        let number = line.newest;
        let others = line.waiting > 1;
        drop(hosts);
        if others {
            self.wake();
        }
        Here {
            calls: self,
            host,
            number,
        }
    }

    /// What to send now.
    fn due(&self, host: i64) -> Vec<Instruction> {
        let now = Instant::now();
        let mut hosts = self.hosts();
        let Some(line) = hosts.get_mut(&host) else {
            return Vec::new();
        };
        line.jobs.retain(|j| j.until > now);
        let mut due = Vec::new();
        for job in &mut line.jobs {
            if job.sent.is_none_or(|sent| now.duration_since(sent) >= AGAIN) {
                job.sent = Some(now);
                due.push(job.instruction.clone());
            }
        }
        due
    }

    /// One reading for all that wait.
    async fn known(&self, store: &Store) -> Result<Arc<Known>, StoreError> {
        let mut known = self.0.known.lock().await;
        if let Some(known) = known.as_ref().filter(|k| k.at.elapsed() < LOOK) {
            return Ok(known.clone());
        }
        let new = Arc::new(Known::load(store).await?);
        *known = Some(new.clone());
        Ok(new)
    }

    fn wake(&self) {
        self.0.changed.send_modify(|n| *n = n.wrapping_add(1));
    }

    fn hosts(&self) -> MutexGuard<'_, HashMap<i64, Line>> {
        self.0.hosts.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_have_a_version_of_their_own() {
        let settings = |seconds, files: &[&str]| {
            let files = files.iter().map(|f| (*f).to_owned()).collect();
            super::settings(
                seconds,
                Wanted {
                    files,
                    ..Wanted::default()
                },
            )
        };
        let counts = super::settings(
            30,
            Wanted {
                programs: vec!["nginx".to_owned()],
                ..Wanted::default()
            },
        );
        assert_ne!(settings(30, &[]).version, counts.version);
        assert_eq!(settings(30, &[]), settings(30, &[]));
        assert_ne!(settings(30, &[]).version, settings(60, &[]).version);
        assert_ne!(settings(30, &[]).version, settings(30, &["/srv"]).version);
        assert_eq!(settings(1, &[]).report_seconds, 10);
        assert_eq!(settings(30, &["/a"; MAX_PATHS + 1]).files.len(), MAX_PATHS);
    }

    #[test]
    fn an_instruction_goes_out_once_and_its_result_comes_back() {
        let calls = Calls::default();
        assert_eq!(calls.ask(7, What::CheckNow, 30).err(), Some(CallError::Away));
        let here = calls.arrive(7);
        let mut result = calls.ask(7, What::CheckNow, 30).expect("it is there");
        assert_eq!(calls.ask(8, What::CheckNow, 30).err(), Some(CallError::Away));
        let sent = calls.due(7);
        assert_eq!(sent.len(), 1);
        assert!(calls.due(7).is_empty(), "sent a moment ago");
        drop(here);

        // Another host's agent cannot answer for this one.
        let done = Outcome::Done { text: String::new() };
        calls.finish(8, sent[0].id, done.clone());
        assert!(result.try_recv().is_err());
        calls.finish(7, sent[0].id, done.clone());
        assert_eq!(result.try_recv(), Ok(done));

        // Between two requests it is still there.
        for _ in 0..MOST {
            assert!(calls.ask(7, What::CheckNow, 30).is_ok());
        }
        assert_eq!(calls.ask(7, What::CheckNow, 30).err(), Some(CallError::Busy));
    }

    #[test]
    fn only_the_newest_request_of_an_agent_counts() {
        let calls = Calls::default();
        let old = calls.arrive(7);
        let new = calls.arrive(7);
        assert!(!old.is_newest() && new.is_newest());
        drop(old);
        assert!(new.is_newest());
    }
}
