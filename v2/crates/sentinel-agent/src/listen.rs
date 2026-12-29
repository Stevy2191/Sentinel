//! The request that waits at the server, so that "Check now" and changed
//! settings arrive within seconds although the agent opens no port. It has a
//! thread of its own; the engine does what comes.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use sentinel_core::agent::messages::{Answer, HOLD_SECONDS, Outcome, Refusal, ToDo, Wait};

use crate::engine::{LONGEST_RETRY, retry_soon};
use crate::identity::Identity;
use crate::link::{Carry, ask_for};

/// On top of the time that the server may take.
const EXTRA: Duration = Duration::from_secs(15);
/// Between two requests at least, whatever answers.
const PAUSE: Duration = Duration::from_secs(1);
/// The shortest that a request is made to wait, for a proxy's sake.
const SHORTEST: u32 = 5;

/// What the engine hears between its own tasks.
#[derive(Debug)]
pub enum Event {
    /// Someone stops the agent, or the whole system.
    Stop { system: bool },
    /// From the listener with this number; an older one does not count.
    Heard(u64, Heard),
    /// What came of the instruction with this number, which took a while.
    Finished(u64, Outcome),
}

#[derive(Debug)]
pub enum Heard {
    ToDo(ToDo),
    /// The server does not trust this agent any more, or not this key. The
    /// listener has ended.
    Refused,
}

/// A thread with a waiting request. Dropped, it ends after its answer.
#[derive(Debug)]
pub struct Listener {
    pub number: u64,
    stop: Arc<AtomicBool>,
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Listener {
    pub fn start<C: Carry + Send + 'static>(
        number: u64,
        way: C,
        me: Identity,
        settings: u64,
        events: Sender<Event>,
    ) -> std::io::Result<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let mut line = Line {
            way,
            me,
            asks: Wait {
                settings,
                seconds: HOLD_SECONDS,
            },
            failures: 0,
        };
        std::thread::Builder::new()
            .name("listener".into())
            .spawn(move || {
                while !stopped.load(Ordering::Relaxed) {
                    let began = Instant::now();
                    let (heard, pause) = line.ask(began);
                    let refused = matches!(heard, Some(Heard::Refused));
                    if let Some(heard) = heard
                        && events.send(Event::Heard(number, heard)).is_err()
                    {
                        return;
                    }
                    if refused {
                        return;
                    }
                    std::thread::sleep(pause.max(PAUSE.saturating_sub(began.elapsed())));
                }
            })?;
        Ok(Self { number, stop })
    }
}

struct Line<C> {
    way: C,
    me: Identity,
    asks: Wait,
    /// In a row.
    failures: u32,
}

impl<C: Carry> Line<C> {
    /// Asks once. Returns what the engine should know, and how long to wait
    /// before the next time.
    fn ask(&mut self, began: Instant) -> (Option<Heard>, Duration) {
        let patience = Duration::from_secs(self.asks.seconds.into()) + EXTRA;
        let answer = match ask_for(&self.way, &mut self.me, &self.asks, patience) {
            Ok(answer) => answer,
            Err(e) => {
                // The engine says in the log when the server is away.
                tracing::debug!("the waiting request ended: {e}");
                self.failures = self.failures.saturating_add(1);
                let waited = began.elapsed().as_secs();
                return (None, self.failed(waited));
            }
        };
        self.failures = 0;
        match answer {
            Answer::Ok(to_do) => {
                if let Some(settings) = &to_do.settings {
                    self.asks.settings = settings.version;
                }
                let heard = (to_do != ToDo::default()).then_some(Heard::ToDo(to_do));
                (heard, Duration::ZERO)
            }
            Answer::Later { seconds } => (None, Duration::from_secs(seconds.into())),
            Answer::Refused {
                reason: Refusal::OldNumber,
                last_number,
            } => {
                self.me.above(last_number.unwrap_or(0));
                (None, PAUSE)
            }
            Answer::Refused {
                reason: Refusal::Unreadable | Refusal::Unknown,
                ..
            }
            | Answer::Unknown => (None, LONGEST_RETRY),
            Answer::Refused { .. } | Answer::Waiting { .. } => (Some(Heard::Refused), Duration::ZERO),
        }
    }

    /// A request that broke while it waited may have been cut by a proxy with
    /// less patience: the next one is shorter.
    fn failed(&mut self, waited: u64) -> Duration {
        if waited >= u64::from(SHORTEST) {
            self.asks.seconds = (self.asks.seconds / 2).max(SHORTEST);
            return PAUSE;
        }
        retry_soon(self.failures)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::identity::TOKEN;
    use crate::link::LinkError;
    use sentinel_core::agent::frame::{KeyPair, Unverified, seal_answer};
    use sentinel_core::agent::messages::{Instruction, Settings, What};
    use sentinel_core::agent::token::InstallToken;
    use std::cell::RefCell;

    type Outcome<T = ()> = Result<T, Box<dyn std::error::Error>>;

    /// Gives these answers, and keeps what was asked.
    struct Server {
        key: KeyPair,
        answers: RefCell<Vec<Answer<ToDo>>>,
        asked: RefCell<Vec<(Wait, u64)>>,
    }

    impl Carry for &Server {
        fn carry(&self, frame: Vec<u8>, _: Duration) -> Result<Vec<u8>, LinkError> {
            let frame = Unverified::parse(&frame).map_err(LinkError::Answer)?;
            let frame = frame.verify(&self.key.public()).map_err(LinkError::Answer)?;
            let wait = frame.read().map_err(LinkError::Answer)?;
            self.asked.borrow_mut().push((wait, frame.header().number));
            let answer = self.answers.borrow_mut().remove(0);
            seal_answer::<Wait>(&self.key, frame.header(), 0, &answer).map_err(LinkError::Answer)
        }
    }

    #[test]
    fn it_hears_what_there_is_to_do() -> Outcome {
        let refused = |reason, last_number| Answer::Refused { reason, last_number };
        let above = 9_000_000_000_000;
        let server = Server {
            key: KeyPair::generate()?,
            answers: RefCell::new(vec![
                Answer::Ok(ToDo {
                    settings: Some(Settings {
                        version: 77,
                        report_seconds: 60,
                        files: Vec::new(),
                        programs: Vec::new(),
                        logs: Vec::new(),
                    }),
                    instructions: vec![Instruction {
                        id: 1,
                        seconds: 30,
                        what: What::CheckNow,
                    }],
                }),
                Answer::Ok(ToDo::default()),
                refused(Refusal::OldNumber, Some(above)),
                Answer::Later { seconds: 7 },
                refused(Refusal::Revoked, None),
            ]),
            asked: RefCell::default(),
        };
        let dir = tempfile::tempdir()?;
        std::fs::write(
            dir.path().join(TOKEN),
            &*InstallToken::generate(server.key.public())?.text(),
        )?;
        let mut line = Line {
            way: &server,
            me: Identity::open(dir.path())?,
            asks: Wait {
                settings: 0,
                seconds: HOLD_SECONDS,
            },
            failures: 0,
        };
        let mut next = || line.ask(Instant::now());
        assert!(matches!(next(), (Some(Heard::ToDo(t)), _) if t.instructions.len() == 1));
        assert!(matches!(next(), (None, Duration::ZERO)));
        next();
        assert_eq!(next().1, Duration::from_secs(7));
        assert!(matches!(next(), (Some(Heard::Refused), _)));
        let asked = server.asked.borrow();
        assert_eq!(asked[0].0.settings, 0);
        assert_eq!(asked[1].0.settings, 77);
        assert!(asked[3].1 > above);

        // A proxy cuts it off, again and again.
        let mut held = Vec::new();
        for _ in 0..5 {
            assert_eq!(line.failed(30), PAUSE);
            held.push(line.asks.seconds);
        }
        assert_eq!(held, [25, 12, 6, 5, 5]);
        Ok(())
    }
}
