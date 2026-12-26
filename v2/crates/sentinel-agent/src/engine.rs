//! The agent's work: samples, a report, and what the server says to it, until
//! someone stops it.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use sentinel_core::agent::messages::{Answer, Enroll, Own, Refusal, Report, Settings};

use crate::budget::{Budget, Verdict};
use crate::identity::Identity;
use crate::link::{Carry, LinkError, ask};
use crate::sample::Sampler;
use crate::usage::{self, Usage};
use crate::{machine, sentinel_version};

/// Between two samples.
const SAMPLE: Duration = Duration::from_secs(10);
/// Between two looks at what the agent uses itself.
const LOOK: Duration = Duration::from_secs(60);
/// After the first failure, and at most.
const RETRY: Duration = Duration::from_secs(5);
const LONGEST_RETRY: Duration = Duration::from_secs(60);
/// When only a person can help.
const HELPLESS: Duration = Duration::from_secs(3_600);

/// Why the agent ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    Stopped,
    /// It wants to be started again.
    Restart,
}

/// How the agent stands with its server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Standing {
    /// It has not said hello since it started, or has a new key.
    New,
    /// A person must approve it.
    Waiting,
    Trusted,
    Revoked,
}

pub struct Engine<C> {
    way: C,
    me: Identity,
    state: PathBuf,
    standing: Standing,
    settings: Settings,
    /// In a row.
    failures: u32,
    sampler: Sampler,
    budget: Budget,
    used: Option<(Instant, Usage)>,
    own: Own,
}

impl<C: Carry> Engine<C> {
    pub fn new(way: C, me: Identity, state: PathBuf) -> Self {
        Self {
            way,
            me,
            state,
            standing: Standing::New,
            settings: Settings {
                version: 0,
                report_seconds: 30,
            },
            failures: 0,
            sampler: Sampler::default(),
            budget: Budget::default(),
            used: None,
            own: Own {
                cpu_percent: 0.0,
                memory_bytes: 0,
                waiting: 0,
            },
        }
    }

    /// Works until it hears that it must stop, or that nobody is left to say
    /// so.
    pub fn run(mut self, stop: &Receiver<()>) -> End {
        let start = Instant::now();
        let (mut sample, mut look, mut talk) = (start, start, start);
        loop {
            let now = Instant::now();
            if now >= sample {
                self.sampler.take(now);
                sample = now + self.budget.every(SAMPLE);
            }
            if now >= look {
                if self.look(now) == Verdict::Restart {
                    return End::Restart;
                }
                look = now + LOOK;
            }
            if now >= talk {
                // From the start of this one, so that reports keep their beat.
                talk = now + self.talk(now);
            }
            let next = sample.min(look).min(talk);
            match stop.recv_timeout(next.saturating_duration_since(Instant::now())) {
                Err(RecvTimeoutError::Timeout) => {}
                Ok(()) | Err(RecvTimeoutError::Disconnected) => return End::Stopped,
            }
        }
    }

    /// Looks at what the agent uses itself.
    fn look(&mut self, now: Instant) -> Verdict {
        let usage = match usage::own() {
            Ok(usage) => usage,
            Err(e) => {
                tracing::warn!(error = %e, "the agent cannot see what it uses itself");
                return Verdict::Fine;
            }
        };
        self.own.memory_bytes = usage.memory_bytes;
        let Some((then, before)) = self.used.replace((now, usage)) else {
            return Verdict::Fine;
        };
        let worked = usage.cpu.saturating_sub(before.cpu).as_secs_f64();
        self.own.cpu_percent = 100.0 * worked / now.duration_since(then).as_secs_f64().max(1.0);
        let verdict = self.budget.look(self.own.cpu_percent, usage.memory_bytes);
        let (cpu, mb) = (self.own.cpu_percent, usage.memory_bytes / (1024 * 1024));
        match verdict {
            Verdict::Fine => {}
            Verdict::Slower => tracing::warn!("the agent used {cpu:.1} % CPU and now looks less often"),
            Verdict::Faster => tracing::info!("the agent looks more often again"),
            Verdict::Restart => tracing::warn!("the agent used {mb} MB of memory and starts again"),
        }
        verdict
    }

    /// Says one thing to the server. Returns when to speak again.
    fn talk(&mut self, now: Instant) -> Duration {
        let said = match self.standing {
            Standing::Trusted => self.report(now),
            Standing::New | Standing::Waiting | Standing::Revoked => self.enroll(),
        };
        match said {
            Ok(next) => {
                if self.failures > 0 {
                    tracing::info!("the server can be reached again");
                }
                self.failures = 0;
                next
            }
            Err(e) => {
                // Once, and not every minute of a long outage.
                if self.failures == 0 {
                    tracing::warn!("{e}; the agent keeps trying");
                }
                self.failures = self.failures.saturating_add(1);
                retry(self.failures, chance())
            }
        }
    }

    fn enroll(&mut self) -> Result<Duration, LinkError> {
        let hello = Enroll {
            token: self.me.token.as_ref().map(|t| t.to_string()),
            version: sentinel_version().to_owned(),
            machine: machine::this(&self.state),
        };
        Ok(match ask(&self.way, &mut self.me, &hello)? {
            Answer::Ok(enrolled) => {
                tracing::info!("the server trusts this agent");
                self.standing = Standing::Trusted;
                self.settings = enrolled.settings;
                self.me.trusted();
                Duration::ZERO
            }
            other => self.not_taken(&other),
        })
    }

    fn report(&mut self, now: Instant) -> Result<Duration, LinkError> {
        let report = Report {
            at: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX)),
            values: self.sampler.values(),
            minute: self.sampler.minute(now),
            agent: self.own,
        };
        Ok(match ask(&self.way, &mut self.me, &report)? {
            Answer::Ok(_) => Duration::from_secs(self.settings.report_seconds.into()),
            other => self.not_taken(&other),
        })
    }

    /// What follows when the server did not take a message.
    fn not_taken<T>(&mut self, answer: &Answer<T>) -> Duration {
        let soon = Duration::from_secs(1);
        let seconds = |s: u32| Duration::from_secs(s.into());
        match answer {
            Answer::Ok(_) => Duration::ZERO,
            Answer::Waiting { seconds: s } => {
                if self.standing != Standing::Waiting {
                    tracing::info!("this agent waits for approval on the Agents page in Sentinel");
                }
                self.standing = Standing::Waiting;
                seconds(*s)
            }
            Answer::Later { seconds: s } => seconds(*s),
            Answer::Unknown => LONGEST_RETRY,
            Answer::Refused { reason, last_number } => match reason {
                Refusal::OldNumber => {
                    self.me.above(last_number.unwrap_or(0));
                    soon
                }
                Refusal::NotEnrolled => {
                    self.standing = Standing::New;
                    soon
                }
                Refusal::NewKey => match self.me.renew() {
                    Ok(()) => {
                        tracing::warn!(
                            "the server asked for a new key; a person has to approve this agent again"
                        );
                        self.standing = Standing::New;
                        soon
                    }
                    Err(e) => {
                        tracing::error!(error = %e, "a new key could not be made");
                        LONGEST_RETRY
                    }
                },
                Refusal::Revoked => {
                    if self.standing != Standing::Revoked {
                        tracing::error!(
                            "this agent was revoked in Sentinel; remove it, or install it again with a new token"
                        );
                    }
                    self.standing = Standing::Revoked;
                    HELPLESS
                }
                Refusal::Unreadable | Refusal::Unknown => {
                    tracing::warn!(?reason, "the server did not take a message");
                    LONGEST_RETRY
                }
            },
        }
    }
}

/// How long to wait after so many failures. Not the same for every agent, so
/// that they do not all come at once when the server is back.
fn retry(failures: u32, chance: f64) -> Duration {
    let wait = RETRY * 2u32.pow(failures.saturating_sub(1).min(8));
    wait.min(LONGEST_RETRY).mul_f64(0.75 + chance / 2.0)
}

/// From 0 to 1.
fn chance() -> f64 {
    let mut byte = [0];
    // Without random numbers all agents wait as long; no reason to stop.
    let _ = getrandom::fill(&mut byte);
    f64::from(byte[0]) / 255.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::identity::TOKEN;
    use sentinel_core::agent::frame::{KeyPair, PublicKey, Unverified, seal_answer};
    use sentinel_core::agent::messages::{Ask, Enrolled, Pace, Taken};
    use sentinel_core::agent::token::InstallToken;
    use std::cell::RefCell;

    type Outcome<T = ()> = Result<T, Box<dyn std::error::Error>>;

    /// What the server does with the next message.
    #[derive(Clone, Copy)]
    enum Does {
        Take,
        Wait,
        Refuse(Refusal, Option<u64>),
        /// Someone in between makes up an answer.
        Fake,
        NotAnswer,
    }

    /// Kind, sender and number of a message.
    type Came = (u8, PublicKey, u64);

    struct Server {
        key: KeyPair,
        does: RefCell<Vec<Does>>,
        came: RefCell<Vec<Came>>,
    }

    impl Carry for &Server {
        fn carry(&self, frame: Vec<u8>) -> Result<Vec<u8>, LinkError> {
            let does = self.does.borrow_mut().remove(0);
            let frame = Unverified::parse(&frame).map_err(LinkError::Answer)?;
            let frame = frame.verify(&self.key.public()).map_err(LinkError::Answer)?;
            let asked = frame.header();
            self.came
                .borrow_mut()
                .push((asked.kind, asked.sender, asked.number));
            let key = match does {
                Does::Fake => KeyPair::generate().map_err(|_| LinkError::Status(0))?,
                Does::NotAnswer => return Err(LinkError::Status(502)),
                _ => KeyPair::from_secret(&self.key.secret()),
            };
            let sealed = if asked.kind == Enroll::KIND {
                let ok = Enrolled {
                    settings: Settings {
                        version: 1,
                        report_seconds: 45,
                    },
                };
                seal_answer::<Enroll>(&key, asked, 0, &answer(does, ok))
            } else {
                let late = Pace {
                    reports: 0,
                    seconds: 60,
                };
                seal_answer::<Report>(&key, asked, 0, &answer(does, Taken { late }))
            };
            sealed.map_err(LinkError::Answer)
        }
    }

    fn answer<T>(does: Does, ok: T) -> Answer<T> {
        match does {
            Does::Wait => Answer::Waiting { seconds: 60 },
            Does::Refuse(reason, last_number) => Answer::Refused { reason, last_number },
            _ => Answer::Ok(ok),
        }
    }

    /// Lets the agent speak once for each of these; what it does after each.
    fn talks(does: &[Does]) -> Outcome<(Vec<Duration>, Vec<Came>, Vec<Standing>)> {
        let dir = tempfile::tempdir()?;
        let server = Server {
            key: KeyPair::generate()?,
            does: RefCell::new(does.to_vec()),
            came: RefCell::default(),
        };
        let token = InstallToken::generate(server.key.public())?;
        std::fs::write(dir.path().join(TOKEN), &*token.text())?;
        let me = Identity::open(dir.path())?;
        let mut engine = Engine::new(&server, me, dir.path().into());
        let mut next = Vec::new();
        let mut standing = Vec::new();
        for _ in does {
            next.push(engine.talk(Instant::now()));
            standing.push(engine.standing);
            assert_eq!(
                dir.path().join(TOKEN).exists(),
                !standing.contains(&Standing::Trusted),
                "the token goes when the agent is trusted, and not before"
            );
        }
        drop(engine);
        Ok((next, server.came.into_inner(), standing))
    }

    #[test]
    fn it_enrolls_and_reports() -> Outcome {
        let (next, came, _) = talks(&[Does::Wait, Does::Take, Does::Take])?;
        let kinds: Vec<u8> = came.iter().map(|c| c.0).collect();
        assert_eq!(kinds, [Enroll::KIND, Enroll::KIND, Report::KIND]);
        // The server says how often.
        let seconds: Vec<u64> = next.iter().map(Duration::as_secs).collect();
        assert_eq!(seconds, [60, 0, 45]);
        assert!(came.is_sorted_by(|a, b| a.2 < b.2));
        Ok(())
    }

    #[test]
    fn a_new_key_is_made_when_asked() -> Outcome {
        let new_key = Does::Refuse(Refusal::NewKey, None);
        let (_, came, standing) = talks(&[Does::Take, new_key, Does::Wait])?;
        assert_eq!(came[0].1, came[1].1);
        assert_ne!(came[1].1, came[2].1);
        assert_eq!(standing[2], Standing::Waiting);
        Ok(())
    }

    #[test]
    fn a_revoked_agent_gives_up_for_an_hour() -> Outcome {
        let revoked = Does::Refuse(Refusal::Revoked, None);
        let (next, _, standing) = talks(&[Does::Take, revoked, revoked])?;
        assert_eq!((next[1], next[2]), (HELPLESS, HELPLESS));
        assert_eq!(standing[2], Standing::Revoked);
        Ok(())
    }

    #[test]
    fn a_clock_that_went_back_is_no_problem() -> Outcome {
        let ahead = u64::MAX / 4;
        let old = Does::Refuse(Refusal::OldNumber, Some(ahead));
        let (_, came, standing) = talks(&[Does::Take, old, Does::Take])?;
        assert_eq!((came[2].2, standing[2]), (ahead + 1, Standing::Trusted));
        Ok(())
    }

    #[test]
    fn nobody_else_can_answer() -> Outcome {
        // It is not trusted because someone in between says so.
        let (next, _, standing) = talks(&[Does::Fake, Does::NotAnswer, Does::Take])?;
        assert_eq!(
            standing,
            [Standing::New, Standing::New, Standing::Trusted],
            "{next:?}"
        );
        assert!(next[0] >= Duration::from_secs(3) && next[1] > next[0]);
        Ok(())
    }

    #[test]
    fn agents_do_not_all_come_back_at_once() {
        assert_eq!(retry(1, 0.5), RETRY);
        assert_eq!(retry(900, 0.0), Duration::from_secs(45));
        assert_eq!(retry(900, 1.0), Duration::from_secs(75));
    }

    #[test]
    fn it_stops_when_told() -> Outcome {
        let dir = tempfile::tempdir()?;
        let server = Server {
            key: KeyPair::generate()?,
            does: RefCell::new(vec![Does::Wait]),
            came: RefCell::default(),
        };
        let token = InstallToken::generate(server.key.public())?;
        std::fs::write(dir.path().join(TOKEN), &*token.text())?;
        let (stop, stopped) = std::sync::mpsc::channel();
        stop.send(())?;
        let engine = Engine::new(&server, Identity::open(dir.path())?, dir.path().into());
        assert_eq!(engine.run(&stopped), End::Stopped);
        Ok(())
    }
}
