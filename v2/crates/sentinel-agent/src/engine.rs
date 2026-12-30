//! The agent's work: samples, a report, and what the server says to it, until
//! someone stops it.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use sentinel_core::agent::files::check_path;
use sentinel_core::agent::messages::{
    Answer, Done, Enroll, Instruction, Late, Leave, Machine, Outcome, Own, Pace, Refusal, Report, Settings,
    ToDo, What, Why,
};

use crate::backlog::Backlog;
use crate::budget::{Budget, Verdict};
use crate::identity::Identity;
use crate::link::{Carry, LinkError, ask, ask_for};
use crate::listen::{Event, Heard, Listener};
use crate::sample::Sampler;
use crate::status::{self, Note, Standing};
use crate::update;
use crate::usage::{self, Usage};
use crate::{clock, machine, sentinel_version, watched};

/// Between two samples.
const SAMPLE: Duration = Duration::from_secs(10);
/// Between two looks at what the agent uses itself.
const LOOK: Duration = Duration::from_secs(60);
/// After the first failure, and at most.
const RETRY: Duration = Duration::from_secs(5);
pub(crate) const LONGEST_RETRY: Duration = Duration::from_secs(60);
/// How long a goodbye may take: the system waits for the agent.
const GOODBYE: Duration = Duration::from_secs(3);
/// When only a person can help.
const HELPLESS: Duration = Duration::from_secs(3_600);

/// Instructions that it remembers, to do nothing twice.
const REMEMBERED: usize = 100;

/// Files that it looks at at the same time because somebody asks.
const LOOKS: usize = 3;

/// Why the agent ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    Stopped,
    /// It wants to be started again.
    Restart,
}

/// Gets a new release of the agent and has it installed.
pub type Bring = Arc<dyn Fn() -> anyhow::Result<()> + Send + Sync>;

pub struct Engine<C> {
    way: C,
    me: Identity,
    state: PathBuf,
    standing: Standing,
    /// Why it waits for approval.
    reason: Option<String>,
    settings: Settings,
    listener: Option<Listener>,
    /// How many listeners there were.
    listeners: u64,
    /// What came of the last instructions.
    did: VecDeque<Done>,
    /// How it updates itself, where it can, and the instruction to do so that
    /// it follows right now.
    bring: Option<Bring>,
    bringing: Option<u64>,
    /// The instructions to look at a file that it follows right now.
    looking: Vec<u64>,
    /// The last minute, until it was sent, and how long the system was up.
    fresh: Option<(Report, Duration)>,
    backlog: Backlog,
    /// When the next part of the backlog may go, and how much.
    late: Option<(Instant, u32)>,
    /// In a row.
    failures: u32,
    /// What went wrong the last time, and when the server last answered.
    problem: Option<String>,
    answered: Option<i64>,
    /// What `sentinel-agent status` reads.
    note: Option<Note>,
    sampler: Sampler,
    budget: Budget,
    used: Option<(Instant, Usage)>,
    own: Own,
}

impl<C: Carry> Engine<C> {
    pub fn new(way: C, me: Identity, backlog: Backlog, state: PathBuf) -> Self {
        Self {
            way,
            me,
            state,
            standing: Standing::New,
            reason: None,
            settings: Settings {
                version: 0,
                report_seconds: 30,
                files: Vec::new(),
                programs: Vec::new(),
                logs: Vec::new(),
            },
            listener: None,
            listeners: 0,
            did: VecDeque::new(),
            bring: None,
            bringing: None,
            looking: Vec::new(),
            fresh: None,
            backlog,
            late: None,
            failures: 0,
            problem: None,
            answered: None,
            note: None,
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

    /// Containers are reported when an administrator turned that on.
    pub fn with_docker(self, on: bool) -> Self {
        Self {
            sampler: Sampler::new(on),
            ..self
        }
    }

    /// Log files are searched in these folders, and nowhere else.
    pub fn with_logs(self, folders: &[PathBuf]) -> Self {
        self.sampler.allow_logs(folders, &self.state);
        self
    }

    /// Scripts in this folder are run, and their lines are checks.
    pub fn with_scripts(self, folder: PathBuf) -> Self {
        self.sampler.scripts_within(folder);
        self
    }

    /// It updates itself this way when the server asks for it.
    pub fn with_updates(self, bring: Bring) -> Self {
        Self {
            bring: Some(bring),
            ..self
        }
    }

    /// Works until it hears that it must stop. `events` is the way into
    /// `inbox`, for its listener.
    pub fn run(mut self, inbox: &Receiver<Event>, events: &Sender<Event>) -> End
    where
        C: Clone + Send + 'static,
    {
        let start = Instant::now();
        let (mut sample, mut look, mut talk) = (start, start, start);
        loop {
            let now = Instant::now();
            if now >= sample {
                self.sampler.take(now);
                self.minute(now);
                sample = now + self.budget.every(SAMPLE);
            }
            if now >= look {
                if self.look(now) == Verdict::Restart {
                    self.put_away();
                    return End::Restart;
                }
                look = now + LOOK;
            }
            if now >= talk {
                // From the start of this one, so that reports keep their beat.
                talk = now + self.talk(now);
            }
            self.write_note(false);
            self.keep_listening(events);
            // After the report, so that the host is seen as up first.
            if let Some((when, most)) = self.late
                && now >= when
            {
                self.late = None;
                self.catch_up(now, most);
            }
            let next = sample.min(look).min(talk);
            let next = self.late.map_or(next, |(when, _)| next.min(when));
            match inbox.recv_timeout(next.saturating_duration_since(Instant::now())) {
                Err(RecvTimeoutError::Timeout) => {}
                Ok(Event::Heard(number, heard)) => {
                    if self.listener.as_ref().is_some_and(|l| l.number == number) {
                        talk = self.hear(heard, talk, events);
                    }
                }
                Ok(Event::Finished(id, outcome)) => {
                    self.bringing = self.bringing.filter(|b| *b != id);
                    self.looking.retain(|l| *l != id);
                    self.say(Done { id, outcome });
                }
                Ok(Event::Stop { system }) => {
                    self.put_away();
                    self.leave(system);
                    self.write_note(true);
                    return End::Stopped;
                }
                Err(RecvTimeoutError::Disconnected) => {
                    self.put_away();
                    return End::Stopped;
                }
            }
        }
    }

    /// Leaves word of how it stands, when that changed or some time passed.
    fn write_note(&mut self, stopped: bool) {
        let note = Note {
            at: clock::now(),
            stopped,
            standing: self.standing,
            reason: self.reason.clone(),
            answered: self.answered,
            problem: self.problem.clone(),
            waiting: u32::try_from(self.backlog.len()).unwrap_or(u32::MAX),
        };
        let same = self.note.as_ref().is_some_and(|last| {
            (last.stopped, last.standing, &last.reason, &last.problem)
                == (note.stopped, note.standing, &note.reason, &note.problem)
                && (0..status::EVERY / 2).contains(&(note.at - last.at))
        });
        if same {
            return;
        }
        // It works without, as on a full disk.
        if let Err(e) = note.write(&self.state)
            && self.note.is_none()
        {
            tracing::warn!(error = %e, "the agent cannot write down how it stands");
        }
        self.note = Some(note);
    }

    /// Says goodbye, when the server listens. Nobody waits long for it.
    fn leave(&mut self, system: bool) {
        if self.standing != Standing::Trusted || self.failures > 0 {
            return;
        }
        let why = if system { Why::Shutdown } else { Why::Stopped };
        if let Err(e) = ask_for(&self.way, &mut self.me, &Leave { why }, GOODBYE) {
            tracing::info!("the server does not know that the agent stops: {e}");
        }
    }

    /// A trusted agent has a request waiting at the server; another has not.
    fn keep_listening(&mut self, events: &Sender<Event>)
    where
        C: Clone + Send + 'static,
    {
        if self.standing != Standing::Trusted {
            self.listener = None;
        } else if self.listener.is_none() {
            self.listeners += 1;
            let (way, me) = (self.way.clone(), self.me.twin());
            let settings = self.settings.version;
            match Listener::start(self.listeners, way, me, settings, events.clone()) {
                Ok(listener) => self.listener = Some(listener),
                // Tried again after the next event.
                Err(e) => tracing::warn!(error = %e, "the agent cannot listen for instructions"),
            }
        }
    }

    /// Does what the listener brings. Returns when to speak next, which was
    /// going to be at `talk`.
    fn hear(&mut self, heard: Heard, talk: Instant, events: &Sender<Event>) -> Instant {
        let now = Instant::now();
        let to_do = match heard {
            Heard::ToDo(to_do) => to_do,
            Heard::Refused => {
                self.listener = None;
                // The answer to a report says what is wrong.
                return now + self.talk(now);
            }
        };
        let ToDo {
            settings,
            instructions,
        } = to_do;
        let mut talk = talk;
        if let Some(settings) = settings {
            let every = Duration::from_secs(settings.report_seconds.into());
            tracing::info!(
                "the server changed the settings: a report every {} s",
                every.as_secs()
            );
            self.sampler.watch(&settings);
            self.settings = settings;
            // While the server is away, the next attempt stays when it is.
            if self.failures == 0 {
                talk = now + every;
            }
        }
        for instruction in instructions {
            talk = self.follow(&instruction, talk, events);
        }
        talk
    }

    /// Does one thing, unless it was done before, and says what came of it.
    fn follow(&mut self, instruction: &Instruction, talk: Instant, events: &Sender<Event>) -> Instant {
        let now = Instant::now();
        let mut talk = talk;
        let known = self.did.iter().find(|d| d.id == instruction.id).cloned();
        if known.is_none() && instruction.what == What::Update {
            self.update(instruction.id, events);
            return talk;
        }
        if let (None, What::LookAt { path }) = (&known, &instruction.what) {
            self.look_at(instruction.id, path, events);
            return talk;
        }
        let done = known.unwrap_or_else(|| {
            let outcome = match instruction.what {
                What::CheckNow => {
                    self.sampler.take_extra(now);
                    talk = now + self.talk(now);
                    Outcome::Done { text: String::new() }
                }
                What::Programs => self.programs(),
                What::Update | What::LookAt { .. } | What::Unknown => Outcome::Cannot,
            };
            Done {
                id: instruction.id,
                outcome,
            }
        });
        if self.failures > 0 {
            // The report did not arrive. The server asks again.
            return talk;
        }
        self.say(done);
        talk
    }

    /// Starts to get a new release. It takes a while, and the reports go on.
    fn update(&mut self, id: u64, events: &Sender<Event>) {
        // The server asks again until it has a result.
        if self.bringing == Some(id) {
            return;
        }
        let outcome = match (&self.bring, self.bringing) {
            (None, _) => Outcome::Cannot,
            (Some(_), Some(_)) => Outcome::Failed {
                why: "it is being updated already".to_owned(),
            },
            (Some(bring), None) => {
                let (bring, events) = (bring.clone(), events.clone());
                let work = move || {
                    let outcome = match bring() {
                        Ok(()) => Outcome::Done { text: String::new() },
                        Err(e) => Outcome::Failed {
                            why: format!("{e:#}"),
                        },
                    };
                    let _ = events.send(Event::Finished(id, outcome));
                };
                match std::thread::Builder::new().name("update".into()).spawn(work) {
                    Ok(_) => {
                        tracing::info!("the server has a new release of the agent; getting it");
                        self.bringing = Some(id);
                        return;
                    }
                    Err(e) => Outcome::Failed { why: e.to_string() },
                }
            }
        };
        self.say(Done { id, outcome });
    }

    /// Starts to look at a file or folder. A disk may take long to answer.
    fn look_at(&mut self, id: u64, path: &str, events: &Sender<Event>) {
        if self.looking.contains(&id) {
            return;
        }
        let failed = |why: String| Done {
            id,
            outcome: Outcome::Failed { why },
        };
        if let Err(e) = check_path(path) {
            self.say(failed(e.to_string()));
            return;
        }
        if self.looking.len() >= LOOKS {
            self.say(failed(
                "it still waits for a disk that does not answer".to_owned(),
            ));
            return;
        }
        let (path, events) = (path.to_owned(), events.clone());
        let work = move || {
            let text = serde_json::to_string(&watched::look(&path)).unwrap_or_default();
            let _ = events.send(Event::Finished(id, Outcome::Done { text }));
        };
        match std::thread::Builder::new().name("look".into()).spawn(work) {
            Ok(_) => self.looking.push(id),
            Err(e) => self.say(failed(e.to_string())),
        }
    }

    /// What runs now. That is read in a moment, so nothing waits for it.
    fn programs(&mut self) -> Outcome {
        match self.sampler.running() {
            Some(all) if !all.is_empty() => Outcome::Done {
                text: serde_json::to_string(&all).unwrap_or_default(),
            },
            _ => Outcome::Failed {
                why: "the system does not show its programs to the agent".to_owned(),
            },
        }
    }

    /// Tells the server what came of an instruction, and remembers it.
    fn say(&mut self, done: Done) {
        if let Outcome::Failed { why } = &done.outcome {
            tracing::warn!("an instruction did not work: {why}");
        }
        if !self.did.contains(&done) {
            self.did.truncate(REMEMBERED - 1);
            self.did.push_front(done.clone());
        }
        // Lost on the way: the server asks again, and it is not done twice.
        if let Err(e) = ask(&self.way, &mut self.me, &done) {
            tracing::info!("the result of an instruction could not be sent: {e}");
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
                self.problem = None;
                self.answered = Some(clock::now());
                next
            }
            Err(e) => {
                // Once, and not every minute of a long outage.
                if self.failures == 0 {
                    tracing::warn!("{e}; the agent keeps trying");
                }
                self.failures = self.failures.saturating_add(1);
                self.problem = Some(e.to_string());
                retry(self.failures, chance())
            }
        }
    }

    fn enroll(&mut self) -> Result<Duration, LinkError> {
        let hello = Enroll {
            token: self.me.token.as_ref().map(|t| t.to_string()),
            version: sentinel_version().to_owned(),
            copied: self.me.copied,
            program: update::own_program(),
            update_failed: update::last_failure(),
            machine: Machine {
                address: self.way.own_address(),
                ..machine::this()
            },
        };
        Ok(match ask(&self.way, &mut self.me, &hello)? {
            Answer::Ok(enrolled) => {
                tracing::info!("the server trusts this agent");
                self.standing = Standing::Trusted;
                self.sampler.watch(&enrolled.settings);
                self.settings = enrolled.settings;
                self.me.forget_token();
                self.me.settled();
                Duration::ZERO
            }
            other => self.not_taken(&other),
        })
    }

    /// Whether the server would want to have what is measured now. Of an
    /// agent that waits for approval it takes nothing, also not later.
    fn counts(&self) -> bool {
        match self.standing {
            Standing::Trusted => true,
            // It was trusted before it started again.
            Standing::New => self.me.token.is_none(),
            Standing::Waiting | Standing::Revoked => false,
        }
    }

    /// Makes the averages when a minute is over. The minute before goes to
    /// disk when it could not be sent until now.
    fn minute(&mut self, now: Instant) {
        let minute = self.sampler.minute(now);
        if minute.is_empty() || !self.counts() {
            return;
        }
        self.put_away();
        let report = Report {
            at: clock::now(),
            values: Vec::new(),
            minute,
            agent: self.own,
        };
        self.fresh = Some((report, clock::up()));
    }

    /// Writes down what was not sent.
    fn put_away(&mut self) {
        if let Some((report, up)) = self.fresh.take() {
            self.backlog.keep(&report, up);
        }
    }

    fn report(&mut self, now: Instant) -> Result<Duration, LinkError> {
        self.own.waiting = u32::try_from(self.backlog.len()).unwrap_or(u32::MAX);
        let fresh = self.fresh.as_ref();
        let report = Report {
            at: clock::now(),
            values: self.sampler.values(),
            minute: fresh.map_or_else(Vec::new, |(report, _)| report.minute.clone()),
            agent: self.own,
        };
        Ok(match ask(&self.way, &mut self.me, &report)? {
            Answer::Ok(taken) => {
                self.fresh = None;
                self.pace(now, taken.late);
                Duration::from_secs(self.settings.report_seconds.into())
            }
            other => self.not_taken(&other),
        })
    }

    /// The server says how fast the backlog may come.
    fn pace(&mut self, now: Instant, late: Pace) {
        let sooner = self.late.is_none();
        if sooner && late.reports > 0 && !self.backlog.is_empty() {
            self.late = Some((now + Duration::from_secs(late.seconds.into()), late.reports));
        }
    }

    /// Sends a part of the backlog. What was not taken waits for the answer
    /// to the next report.
    fn catch_up(&mut self, now: Instant, most: u32) {
        if self.standing != Standing::Trusted {
            return;
        }
        let mut part = self.backlog.oldest(most, clock::now(), clock::up());
        let reports = std::mem::take(&mut part.reports);
        if reports.is_empty() {
            self.backlog.sent(&part);
            return;
        }
        match ask(&self.way, &mut self.me, &Late { reports }) {
            Ok(Answer::Ok(taken)) => {
                self.backlog.sent(&part);
                if self.backlog.is_empty() {
                    tracing::info!("the server has all that was kept for it");
                }
                self.pace(now, taken.late);
            }
            Ok(other) => {
                // It will not be better the next time, and would block the rest.
                if matches!(
                    other,
                    Answer::Refused {
                        reason: Refusal::Unreadable,
                        ..
                    }
                ) {
                    self.backlog.sent(&part);
                }
                self.not_taken(&other);
            }
            // Of our own making, for the same reason.
            Err(e @ LinkError::Message(_)) => {
                tracing::warn!("{e}");
                self.backlog.sent(&part);
            }
            Err(e) => tracing::info!("what was kept could not be sent: {e}"),
        }
    }

    /// Makes a new key, and asks to be let in with it.
    fn new_key(&mut self, why: &str) -> Duration {
        match self.me.renew() {
            Ok(()) => {
                tracing::warn!("{why}");
                self.standing = Standing::New;
                Duration::from_secs(1)
            }
            Err(e) => {
                tracing::error!(error = %e, "a new key could not be made");
                LONGEST_RETRY
            }
        }
    }

    /// What follows when the server did not take a message.
    fn not_taken<T>(&mut self, answer: &Answer<T>) -> Duration {
        let soon = Duration::from_secs(1);
        let seconds = |s: u32| Duration::from_secs(s.into());
        match answer {
            Answer::Ok(_) => Duration::ZERO,
            Answer::Waiting { seconds: s, reason } => {
                if self.standing != Standing::Waiting {
                    tracing::info!("this agent waits for approval on the Agents page in Sentinel");
                }
                self.standing = Standing::Waiting;
                self.reason.clone_from(reason);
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
                Refusal::NewKey => {
                    self.new_key("the server asked for a new key; a person has to approve this agent again")
                }
                // Somebody installed it again: this token was not judged yet.
                Refusal::Revoked if self.standing == Standing::New && self.me.token.is_some() => {
                    self.new_key("this agent was turned away before; it asks again with its new token")
                }
                Refusal::Revoked => {
                    // Or a restart would look like a new installation.
                    self.me.forget_token();
                    if self.standing != Standing::Revoked {
                        tracing::error!(
                            "this agent was removed in Sentinel; uninstall it, or install it again with a new token"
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

/// The same, for the listener.
pub(crate) fn retry_soon(failures: u32) -> Duration {
    retry(failures, chance())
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
    use sentinel_core::agent::messages::{Ask, Enrolled, Noted, Pace, Taken};
    use sentinel_core::agent::token::InstallToken;
    use std::cell::RefCell;

    type Tested<T = ()> = Result<T, Box<dyn std::error::Error>>;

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
        /// The times of late reports that it took.
        late: RefCell<Vec<i64>>,
        /// What came of instructions.
        done: RefCell<Vec<Done>>,
    }

    impl Carry for &Server {
        fn carry(&self, frame: Vec<u8>, _: Duration) -> Result<Vec<u8>, LinkError> {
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
                        files: Vec::new(),
                        programs: Vec::new(),
                        logs: Vec::new(),
                    },
                };
                seal_answer::<Enroll>(&key, asked, 0, &answer(does, ok))
            } else {
                let late = Pace {
                    reports: 2,
                    seconds: 30,
                };
                let taken = answer(does, Taken { late });
                if asked.kind == Done::KIND {
                    let done = frame.read::<Done>().map_err(LinkError::Answer)?;
                    self.done.borrow_mut().push(done);
                    seal_answer::<Done>(&key, asked, 0, &answer(does, Noted {}))
                } else if asked.kind == Leave::KIND {
                    seal_answer::<Leave>(&key, asked, 0, &answer(does, Noted {}))
                } else if asked.kind == Late::KIND {
                    let late = frame.read::<Late>().map_err(LinkError::Answer)?;
                    if matches!(does, Does::Take) {
                        self.late.borrow_mut().extend(late.reports.iter().map(|r| r.at));
                    }
                    seal_answer::<Late>(&key, asked, 0, &taken)
                } else {
                    seal_answer::<Report>(&key, asked, 0, &taken)
                }
            };
            sealed.map_err(LinkError::Answer)
        }
    }

    fn answer<T>(does: Does, ok: T) -> Answer<T> {
        match does {
            Does::Wait => Answer::Waiting {
                seconds: 60,
                reason: Some("same_name".to_owned()),
            },
            Does::Refuse(reason, last_number) => Answer::Refused { reason, last_number },
            _ => Answer::Ok(ok),
        }
    }

    /// Lets the agent speak once for each of these; what it does after each.
    fn talks(does: &[Does]) -> Tested<(Vec<Duration>, Vec<Came>, Vec<Standing>)> {
        let dir = tempfile::tempdir()?;
        let server = Server {
            key: KeyPair::generate()?,
            does: RefCell::new(does.to_vec()),
            came: RefCell::default(),
            late: RefCell::default(),
            done: RefCell::default(),
        };
        let token = InstallToken::generate(server.key.public())?;
        std::fs::write(dir.path().join(TOKEN), &*token.text())?;
        let me = Identity::open(dir.path())?;
        let mut engine = Engine::new(&server, me, Backlog::open(dir.path())?, dir.path().into());
        let mut next = Vec::new();
        let mut standing = Vec::new();
        for _ in does {
            next.push(engine.talk(Instant::now()));
            standing.push(engine.standing);
            assert_eq!(
                dir.path().join(TOKEN).exists(),
                !standing
                    .iter()
                    .any(|s| matches!(s, Standing::Trusted | Standing::Revoked)),
                "the token goes when the agent is trusted or turned away, and not before"
            );
        }
        drop(engine);
        Ok((next, server.came.into_inner(), standing))
    }

    #[test]
    fn it_enrolls_and_reports() -> Tested {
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
    fn a_new_key_is_made_when_asked() -> Tested {
        let new_key = Does::Refuse(Refusal::NewKey, None);
        let (_, came, standing) = talks(&[Does::Take, new_key, Does::Wait])?;
        assert_eq!(came[0].1, came[1].1);
        assert_ne!(came[1].1, came[2].1);
        assert_eq!(standing[2], Standing::Waiting);
        Ok(())
    }

    #[test]
    fn a_revoked_agent_gives_up_for_an_hour() -> Tested {
        let revoked = Does::Refuse(Refusal::Revoked, None);
        let (next, _, standing) = talks(&[Does::Take, revoked, revoked])?;
        assert_eq!((next[1], next[2]), (HELPLESS, HELPLESS));
        assert_eq!(standing[2], Standing::Revoked);
        Ok(())
    }

    #[test]
    fn a_new_token_brings_a_revoked_agent_back() -> Tested {
        let revoked = Does::Refuse(Refusal::Revoked, None);
        let (next, came, standing) = talks(&[revoked, Does::Take])?;
        assert_eq!(next[0], Duration::from_secs(1));
        assert_ne!(came[0].1, came[1].1, "the old key never works again");
        assert_eq!(standing[1], Standing::Trusted);
        Ok(())
    }

    #[test]
    fn a_rejected_agent_does_not_ask_again() -> Tested {
        let revoked = Does::Refuse(Refusal::Revoked, None);
        let (next, came, standing) = talks(&[Does::Wait, revoked, revoked])?;
        assert_eq!((next[1], next[2]), (HELPLESS, HELPLESS));
        assert!(came.iter().all(|c| c.1 == came[0].1));
        assert_eq!(standing[2], Standing::Revoked);
        Ok(())
    }

    #[test]
    fn a_clock_that_went_back_is_no_problem() -> Tested {
        let ahead = u64::MAX / 4;
        let old = Does::Refuse(Refusal::OldNumber, Some(ahead));
        let (_, came, standing) = talks(&[Does::Take, old, Does::Take])?;
        assert_eq!((came[2].2, standing[2]), (ahead + 1, Standing::Trusted));
        Ok(())
    }

    #[test]
    fn nobody_else_can_answer() -> Tested {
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
    fn it_stops_when_told() -> Tested {
        let dir = tempfile::tempdir()?;
        let server = KeyPair::generate()?.public();
        std::fs::write(dir.path().join(TOKEN), &*InstallToken::generate(server)?.text())?;
        let (events, inbox) = std::sync::mpsc::channel();
        events.send(Event::Stop { system: false })?;
        // Nobody listens there.
        let engine = Engine::new(
            crate::link::Https::new("https://127.0.0.1:9", None),
            Identity::open(dir.path())?,
            Backlog::open(dir.path())?,
            dir.path().into(),
        );
        assert_eq!(engine.run(&inbox, &events), End::Stopped);
        Ok(())
    }

    /// A minute with something in it.
    fn a_minute(engine: &mut Engine<&Server>, at: i64) {
        engine.put_away();
        let report = Report {
            at,
            values: Vec::new(),
            minute: Vec::new(),
            agent: engine.own,
        };
        engine.fresh = Some((report, clock::up()));
    }

    #[test]
    fn what_was_kept_goes_after_the_newest() -> Tested {
        let dir = tempfile::tempdir()?;
        let server = Server {
            key: KeyPair::generate()?,
            does: RefCell::new(vec![Does::Take, Does::NotAnswer]),
            came: RefCell::default(),
            late: RefCell::default(),
            done: RefCell::default(),
        };
        let token = InstallToken::generate(server.key.public())?;
        std::fs::write(dir.path().join(TOKEN), &*token.text())?;
        let state = || dir.path().to_path_buf();
        let start = Instant::now();
        let mut engine = Engine::new(
            &server,
            Identity::open(&state())?,
            Backlog::open(&state())?,
            state(),
        );
        engine.talk(start);
        for n in 1..=4 {
            a_minute(&mut engine, n);
        }
        engine.talk(start);
        assert_eq!((engine.backlog.len(), engine.fresh.is_some()), (3, true));
        // Stopped before the server is back; nothing is lost.
        engine.put_away();
        drop(engine);
        let mut engine = Engine::new(
            &server,
            Identity::open(&state())?,
            Backlog::open(&state())?,
            state(),
        );
        assert_eq!(engine.backlog.len(), 4);
        assert!(engine.counts(), "it was trusted before");

        // Hello, the newest, and then two at a time, when the server says.
        *server.does.borrow_mut() = vec![Does::Take; 3];
        engine.talk(start);
        assert!(engine.late.is_none());
        engine.talk(start);
        assert_eq!(engine.late, Some((start + Duration::from_secs(30), 2)));
        engine.late = None;
        engine.catch_up(start, 2);
        assert_eq!(*server.late.borrow(), [1, 2]);

        // It is busy: nothing is lost, and the next report asks again.
        *server.does.borrow_mut() = vec![Does::NotAnswer, Does::Take, Does::Take];
        engine.late = None;
        engine.catch_up(start, 2);
        assert_eq!((engine.backlog.len(), engine.late), (2, None));
        engine.talk(start);
        assert!(engine.late.is_some());
        engine.late = None;
        engine.catch_up(start, 2);
        assert_eq!(*server.late.borrow(), [1, 2, 3, 4]);
        assert!(engine.backlog.is_empty() && engine.late.is_none());
        Ok(())
    }

    #[test]
    fn nothing_is_kept_before_it_is_trusted() -> Tested {
        let (_, _, standing) = talks(&[Does::Wait])?;
        assert_eq!(standing, [Standing::Waiting]);
        let dir = tempfile::tempdir()?;
        let server = KeyPair::generate()?.public();
        std::fs::write(dir.path().join(TOKEN), &*InstallToken::generate(server)?.text())?;
        let me = Identity::open(dir.path())?;
        let way = crate::link::Https::new("https://127.0.0.1:9", None);
        let engine = Engine::new(way, me, Backlog::open(dir.path())?, dir.path().into());
        assert!(!engine.counts());
        Ok(())
    }

    #[test]
    fn it_does_what_the_server_asks_once() -> Tested {
        let dir = tempfile::tempdir()?;
        let server = Server {
            key: KeyPair::generate()?,
            does: RefCell::new(vec![Does::Take; 9]),
            came: RefCell::default(),
            late: RefCell::default(),
            done: RefCell::default(),
        };
        let token = InstallToken::generate(server.key.public())?;
        std::fs::write(dir.path().join(TOKEN), &*token.text())?;
        let me = Identity::open(dir.path())?;
        let mut engine = Engine::new(&server, me, Backlog::open(dir.path())?, dir.path().into());
        engine.talk(Instant::now());
        let asks = |id, what| {
            Heard::ToDo(ToDo {
                settings: None,
                instructions: vec![Instruction {
                    id,
                    seconds: 30,
                    what,
                }],
            })
        };
        let kinds = || -> Vec<u8> { server.came.borrow().iter().map(|c| c.0).collect() };
        let far = Instant::now() + Duration::from_secs(3_000);
        let (events, inbox) = std::sync::mpsc::channel();

        // A report at once, and then every 45 seconds as before.
        let talk = engine.hear(asks(1, What::CheckNow), far, &events);
        assert!(talk < far);
        assert_eq!(kinds(), [Enroll::KIND, Report::KIND, Done::KIND]);
        // The result was lost, and the server asks again.
        assert_eq!(engine.hear(asks(1, What::CheckNow), far, &events), far);
        engine.hear(asks(2, What::Unknown), far, &events);
        assert_eq!(kinds()[3..], [Done::KIND, Done::KIND]);
        let done = server.done.borrow().clone();
        assert_eq!(done[0], done[1]);
        assert_eq!(done[2].outcome, Outcome::Cannot);

        // An update takes a while: the result comes later, and asking again
        // does not start another.
        let times = Arc::new(std::sync::atomic::AtomicU32::new(0));
        let count = times.clone();
        engine.bring = Some(Arc::new(move || {
            count.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            anyhow::bail!("no signed release")
        }));
        for _ in 0..2 {
            assert_eq!(engine.hear(asks(3, What::Update), far, &events), far);
        }
        let Event::Finished(id, outcome) = inbox.recv_timeout(Duration::from_secs(10))? else {
            return Err("something else happened".into());
        };
        engine.bringing = None;
        let why = "no signed release".to_owned();
        assert_eq!((id, &outcome), (3, &Outcome::Failed { why }));
        engine.say(Done { id, outcome });
        assert_eq!(times.load(std::sync::atomic::Ordering::Relaxed), 1);
        assert_eq!(server.done.borrow().last().map(|d| d.id), Some(3));

        // It looks at a file, also while an update goes on; but only at what a
        // server may ask for.
        engine.bringing = Some(3);
        let note = dir.path().join("note");
        std::fs::write(&note, "x")?;
        let at = note.to_string_lossy().into_owned();
        engine.hear(asks(4, What::LookAt { path: at }), far, &events);
        let Event::Finished(id, Outcome::Done { text }) = inbox.recv_timeout(Duration::from_secs(10))? else {
            return Err("it did not look".into());
        };
        let found: sentinel_core::agent::files::Found = serde_json::from_str(&text)?;
        assert_eq!((id, found.files), (4, 1));
        // What runs: at least this test.
        engine.hear(asks(6, What::Programs), far, &events);
        let last = server.done.borrow().last().cloned();
        let Some(Outcome::Done { text }) = last.map(|d| d.outcome) else {
            return Err("it did not say what runs".into());
        };
        let all: Vec<sentinel_core::agent::programs::Running> = serde_json::from_str(&text)?;
        assert!(all.iter().any(|p| p.count > 0 && p.memory > 0));
        let path = "//files/share".to_owned();
        engine.hear(asks(5, What::LookAt { path }), far, &events);
        let last = server.done.borrow().last().cloned();
        assert!(matches!(
            last,
            Some(Done {
                id: 5,
                outcome: Outcome::Failed { .. }
            })
        ));
        engine.bringing = None;

        // New settings: the next report is not an hour away any more.
        let settings = Settings {
            version: 5,
            report_seconds: 10,
            files: Vec::new(),
            programs: Vec::new(),
            logs: Vec::new(),
        };
        let new = Heard::ToDo(ToDo {
            settings: Some(settings.clone()),
            instructions: Vec::new(),
        });
        assert!(engine.hear(new, far, &events) < Instant::now() + Duration::from_secs(11));
        assert_eq!(engine.settings, settings);

        // Not trusted any more: it asks why at once.
        *server.does.borrow_mut() = vec![Does::Refuse(Refusal::Revoked, None)];
        engine.hear(Heard::Refused, far, &events);
        assert_eq!(engine.standing, Standing::Revoked);

        // A goodbye only from an agent that is trusted.
        engine.leave(true);
        engine.standing = Standing::Trusted;
        *server.does.borrow_mut() = vec![Does::Take];
        engine.leave(true);
        assert_eq!(kinds().last(), Some(&Leave::KIND));
        Ok(())
    }
}
