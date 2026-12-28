//! The state machine: soft and hard states, flapping, stale detection,
//! suppression (downtime) and when a problem opens, changes and closes.
//!
//! One machine serves services ([`ServiceState`](crate::ServiceState)) and
//! hosts ([`HostState`](crate::HostState)) through [`Kind`].
//!
//! Rules (from Nagios, see `v2/docs/dev/state-engine.md`):
//!
//! - A bad result after a good state is SOFT, attempt 1. Each further bad
//!   result adds an attempt; at `max_attempts` the state turns HARD. Soft
//!   states are retried every `retry_interval` seconds.
//! - Only HARD states open, change and close problems. A soft problem that
//!   recovers never opens one.
//! - The problem follows the hard state on every result, so a stored
//!   status that disagrees with the problems table heals on the next result
//!   once the caller passes the table's truth in `Status::problem`.
//! - While suppressed (downtime) or flapping, states and problems still
//!   change, but nobody is told; when that ends and the problem is still
//!   open, one [`Event::Notify`] tells them (#23).
//! - Results older than the last one are ignored, and a stale verdict is
//!   dropped if a result arrived after it was worked out (#31).

use serde::{Deserialize, Serialize};

use crate::state::{Kind, Severity, SeverityMap, StateType};
use crate::threshold;

/// Seconds since the Unix epoch, UTC.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Timestamp(pub i64);

/// Flap detection.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct FlapConfig {
    /// Detect flapping at all.
    pub enabled: bool,
    /// How many recent results to look at (at least 3).
    pub window: u8,
    /// Flapping starts when more than this percentage of consecutive
    /// results changed state ...
    pub start_percent: u8,
    /// ... and stops when fewer than this did.
    pub stop_percent: u8,
}

impl Default for FlapConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            window: 21,
            start_percent: 30,
            stop_percent: 20,
        }
    }
}

/// How one service or host is checked and judged.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Config {
    /// Bad results in a row before a state is HARD (1 = at once).
    pub max_attempts: u8,
    /// Seconds between checks.
    pub check_interval: u32,
    /// Seconds between checks while a bad state is SOFT.
    pub retry_interval: u32,
    /// No result for this many check intervals is stale.
    pub stale_after_intervals: u32,
    /// Flap detection.
    pub flap: FlapConfig,
    /// Severity of each bad state.
    pub severity: SeverityMap,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            max_attempts: 3,
            check_interval: 60,
            retry_interval: 60,
            stale_after_intervals: 3,
            flap: FlapConfig::default(),
            severity: SeverityMap::default(),
        }
    }
}

/// A check result to judge.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Input<S> {
    /// When the check ran.
    pub at: Timestamp,
    /// What it found. PENDING (such as a rate's first sample) changes
    /// nothing but the output.
    pub state: S,
    /// What it said, for people.
    pub output: String,
    /// In a downtime: change states and problems, tell nobody.
    #[serde(default)]
    pub suppressed: bool,
    /// Only valid while the status's last result is still this one (a
    /// stale verdict from [`stale`]); dropped otherwise.
    #[serde(default)]
    pub based_on: Option<Option<Timestamp>>,
}

impl<S> Input<S> {
    /// A result at `at`.
    pub fn new(at: Timestamp, state: S, output: impl Into<String>) -> Self {
        Self {
            at,
            state,
            output: output.into(),
            suppressed: false,
            based_on: None,
        }
    }

    /// The same, in a downtime.
    #[must_use]
    pub fn suppressed(mut self) -> Self {
        self.suppressed = true;
        self
    }
}

/// The open problem, as far as the engine knows. The caller loads it from
/// the problems table (the truth) before each step.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Problem {
    /// Its severity now.
    pub severity: Severity,
    /// When it opened.
    pub opened_at: Timestamp,
    /// People were told it opened (so they hear when it closes).
    pub announced: bool,
    /// Its latest state has not been told yet (downtime or flapping).
    pub held: bool,
}

/// Everything the engine keeps about one service or host. Stored in its
/// own table, never in the configuration row (#33).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Status<S> {
    /// The state now.
    pub state: S,
    /// Soft or hard.
    pub state_type: StateType,
    /// The last hard state (the one problems follow).
    pub hard_state: S,
    /// Bad results in a row (1 to `max_attempts`).
    pub attempt: u8,
    /// The last check output.
    pub output: String,
    /// When the last result ran.
    pub last_check: Option<Timestamp>,
    /// When the state last changed.
    pub last_change: Option<Timestamp>,
    /// When the hard state last changed.
    pub last_hard_change: Option<Timestamp>,
    /// Recent states, oldest first, for flap detection.
    pub history: Vec<S>,
    /// Flapping now.
    pub flapping: bool,
    /// The open problem, if any.
    pub problem: Option<Problem>,
    /// What thresholds remember between samples.
    #[serde(default)]
    pub thresholds: threshold::Memory,
}

impl<S: Kind> Default for Status<S> {
    fn default() -> Self {
        Self::new()
    }
}

impl<S: Kind> Status<S> {
    /// Not checked yet.
    pub fn new() -> Self {
        Self {
            state: S::PENDING,
            state_type: StateType::Hard,
            hard_state: S::PENDING,
            attempt: 1,
            output: String::new(),
            last_check: None,
            last_change: None,
            last_hard_change: None,
            history: Vec::new(),
            flapping: false,
            problem: None,
            thresholds: threshold::Memory::default(),
        }
    }
}

/// What happened in a step.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Event<S> {
    /// The state or its type changed.
    StateChanged {
        /// Before.
        from: S,
        /// After.
        to: S,
        /// Soft or hard now.
        state_type: StateType,
    },
    /// Open a problem.
    ProblemOpened {
        /// Its severity.
        severity: Severity,
        /// Why.
        output: String,
        /// Tell people now.
        notify: bool,
    },
    /// The open problem's hard state or severity changed.
    ProblemUpdated {
        /// Its severity now.
        severity: Severity,
        /// Why.
        output: String,
        /// Tell people now.
        notify: bool,
    },
    /// Close the problem.
    ProblemClosed {
        /// Why.
        output: String,
        /// Tell people it recovered (only if they heard it opened).
        notify: bool,
    },
    /// A held notification can go out now: the downtime or flapping ended
    /// and the problem is still open.
    Notify {
        /// Its severity.
        severity: Severity,
        /// The latest output.
        output: String,
    },
    /// Started flapping; notifications are held.
    FlappingStarted {
        /// Percentage of state changes in the window.
        percent: u8,
    },
    /// Stopped flapping.
    FlappingStopped {
        /// Percentage of state changes in the window.
        percent: u8,
    },
    /// The result was not used.
    Ignored {
        /// Why.
        reason: String,
    },
}

/// The result of a step.
#[derive(Debug, Clone, PartialEq)]
pub struct Outcome<S> {
    /// The new status, to store.
    pub status: Status<S>,
    /// What happened, in order.
    pub events: Vec<Event<S>>,
    /// Seconds until the next check (the retry interval while soft).
    pub next_check_in: u32,
}

fn next_in<S: Kind>(cfg: &Config, status: &Status<S>) -> u32 {
    if status.state_type == StateType::Soft && !status.state.is_ok() {
        cfg.retry_interval
    } else {
        cfg.check_interval
    }
}

fn flap_percent<S: Kind>(history: &[S]) -> u8 {
    let pairs = history.len().saturating_sub(1);
    if pairs == 0 {
        return 0;
    }
    let changes = history.windows(2).filter(|w| w[0] != w[1]).count();
    u8::try_from(changes * 100 / pairs).unwrap_or(100)
}

/// Judges one result.
pub fn step<S: Kind>(cfg: &Config, status: &Status<S>, input: Input<S>) -> Outcome<S> {
    let mut s = status.clone();
    let mut events = Vec::new();
    let ignore = |reason: &str| Outcome {
        status: status.clone(),
        events: vec![Event::Ignored {
            reason: reason.to_owned(),
        }],
        next_check_in: next_in(cfg, status),
    };
    if let Some(basis) = input.based_on
        && basis != status.last_check
    {
        return ignore("A newer result arrived after this verdict was worked out.");
    }
    if status.last_check.is_some_and(|last| input.at < last) {
        return ignore("Older than the last result.");
    }
    s.last_check = Some(input.at);
    s.output.clone_from(&input.output);
    if input.state == S::PENDING {
        return Outcome {
            next_check_in: next_in(cfg, &s),
            status: s,
            events,
        };
    }

    // Soft and hard.
    let prev = status.state;
    let prev_type = status.state_type;
    let max = cfg.max_attempts.max(1);
    let prev_good = prev.is_ok() || prev == S::PENDING;
    if input.state.is_ok() {
        s.state_type = StateType::Hard;
        s.attempt = 1;
    } else if prev_good {
        s.attempt = 1;
        s.state_type = if max <= 1 {
            StateType::Hard
        } else {
            StateType::Soft
        };
    } else if prev_type == StateType::Soft {
        s.attempt = status.attempt.saturating_add(1).min(max);
        s.state_type = if s.attempt >= max {
            StateType::Hard
        } else {
            StateType::Soft
        };
    } else {
        s.state_type = StateType::Hard;
        s.attempt = max;
    }
    s.state = input.state;
    if s.state != prev {
        s.last_change = Some(input.at);
    }
    if s.state != prev || s.state_type != prev_type {
        events.push(Event::StateChanged {
            from: prev,
            to: s.state,
            state_type: s.state_type,
        });
    }
    let hard_before = status.hard_state;
    if s.state_type == StateType::Hard {
        s.hard_state = s.state;
        if s.hard_state != hard_before {
            s.last_hard_change = Some(input.at);
        }
    }

    // Flapping.
    let window = usize::from(cfg.flap.window.max(3));
    s.history.push(s.state);
    if s.history.len() > window {
        let extra = s.history.len() - window;
        s.history.drain(..extra);
    }
    if cfg.flap.enabled && s.history.len() >= window {
        let percent = flap_percent(&s.history);
        if !s.flapping && percent > cfg.flap.start_percent {
            s.flapping = true;
            events.push(Event::FlappingStarted { percent });
        } else if s.flapping && percent < cfg.flap.stop_percent {
            s.flapping = false;
            events.push(Event::FlappingStopped { percent });
        }
    } else if !cfg.flap.enabled && s.flapping {
        s.flapping = false;
        events.push(Event::FlappingStopped { percent: 0 });
    }

    // Problems follow the hard state.
    let quiet = input.suppressed || s.flapping;
    if s.state_type == StateType::Hard {
        let severity = s.hard_state.severity(&cfg.severity);
        match (s.problem, severity) {
            (None, Some(severity)) => {
                s.problem = Some(Problem {
                    severity,
                    opened_at: input.at,
                    announced: !quiet,
                    held: quiet,
                });
                events.push(Event::ProblemOpened {
                    severity,
                    output: input.output.clone(),
                    notify: !quiet,
                });
            }
            (Some(mut p), Some(severity)) if severity != p.severity || s.hard_state != hard_before => {
                p.severity = severity;
                if quiet {
                    p.held = true;
                } else {
                    p.held = false;
                    p.announced = true;
                }
                s.problem = Some(p);
                events.push(Event::ProblemUpdated {
                    severity,
                    output: input.output.clone(),
                    notify: !quiet,
                });
            }
            (Some(p), None) if s.hard_state.is_ok() => {
                s.problem = None;
                events.push(Event::ProblemClosed {
                    output: input.output.clone(),
                    notify: p.announced && !quiet,
                });
            }
            // Unreachable keeps an open problem as it is; nothing else to do.
            _ => {}
        }
    }
    if let Some(mut p) = s.problem
        && p.held
        && !quiet
    {
        p.held = false;
        p.announced = true;
        s.problem = Some(p);
        events.push(Event::Notify {
            severity: p.severity,
            output: input.output,
        });
    }
    Outcome {
        next_check_in: next_in(cfg, &s),
        status: s,
        events,
    }
}

/// A stale verdict: when no result has come for `stale_after_intervals`
/// check intervals, an input in `state` (UNKNOWN for services, DOWN for a
/// heartbeat host check) saying since when. `None` while fresh or never
/// checked. The verdict is dropped by [`step`] if a result arrives first.
pub fn stale<S: Kind>(cfg: &Config, status: &Status<S>, now: Timestamp, state: S) -> Option<Input<S>> {
    let last = status.last_check?;
    let limit = i64::from(cfg.check_interval) * i64::from(cfg.stale_after_intervals.max(1));
    let quiet_for = now.0 - last.0;
    if quiet_for < limit {
        return None;
    }
    Some(Input {
        at: now,
        state,
        output: format!(
            "No data for {} (expected every {}).",
            duration(quiet_for),
            duration(i64::from(cfg.check_interval))
        ),
        suppressed: false,
        based_on: Some(Some(last)),
    })
}

/// Back to PENDING, closing any open problem without telling anyone: for a
/// host or service that is paused, disabled or whose check changed (#30).
pub fn reset<S: Kind>(status: &Status<S>, note: &str) -> Outcome<S> {
    let mut events = Vec::new();
    if status.problem.is_some() {
        events.push(Event::ProblemClosed {
            output: note.to_owned(),
            notify: false,
        });
    }
    if status.state != S::PENDING {
        events.push(Event::StateChanged {
            from: status.state,
            to: S::PENDING,
            state_type: StateType::Hard,
        });
    }
    Outcome {
        status: Status {
            output: note.to_owned(),
            last_check: status.last_check,
            ..Status::new()
        },
        events,
        next_check_in: 0,
    }
}

/// "45 s", "12 min", "3 h 5 min", "2 d 4 h".
pub fn duration(seconds: i64) -> String {
    let s = seconds.max(0);
    match s {
        0..60 => format!("{s} s"),
        60..3600 => format!("{} min", s / 60),
        3600..86_400 if s % 3600 / 60 == 0 => format!("{} h", s / 3600),
        3600..86_400 => format!("{} h {} min", s / 3600, s % 3600 / 60),
        _ if s % 86_400 / 3600 == 0 => format!("{} d", s / 86_400),
        _ => format!("{} d {} h", s / 86_400, s % 86_400 / 3600),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{HostState, ServiceState};
    use ServiceState::{Critical, Ok, Pending, Unknown, Warning};

    fn run(cfg: &Config, states: &[ServiceState]) -> (Status<ServiceState>, Vec<Event<ServiceState>>) {
        let mut st = Status::new();
        let mut all = Vec::new();
        for (i, s) in states.iter().enumerate() {
            let o = step(
                cfg,
                &st,
                Input::new(Timestamp(i64::try_from(i).unwrap_or(0) * 60), *s, s.word()),
            );
            st = o.status;
            all.extend(o.events);
        }
        (st, all)
    }

    fn opened(events: &[Event<ServiceState>]) -> usize {
        events
            .iter()
            .filter(|e| matches!(e, Event::ProblemOpened { .. }))
            .count()
    }

    fn closed(events: &[Event<ServiceState>]) -> usize {
        events
            .iter()
            .filter(|e| matches!(e, Event::ProblemClosed { .. }))
            .count()
    }

    #[test]
    fn soft_then_hard_after_max_attempts() {
        let cfg = Config {
            retry_interval: 20,
            ..Config::default()
        };
        let mut st = Status::new();
        let mut kinds = Vec::new();
        for (i, s) in [Ok, Critical, Critical, Critical, Critical]
            .into_iter()
            .enumerate()
        {
            let o = step(
                &cfg,
                &st,
                Input::new(Timestamp(i64::try_from(i).unwrap_or(0)), s, ""),
            );
            kinds.push((
                o.status.state_type,
                o.status.attempt,
                o.next_check_in,
                opened(&o.events),
            ));
            st = o.status;
        }
        assert_eq!(
            kinds,
            vec![
                (StateType::Hard, 1, 60, 0),
                (StateType::Soft, 1, 20, 0),
                (StateType::Soft, 2, 20, 0),
                (StateType::Hard, 3, 60, 1),
                (StateType::Hard, 3, 60, 0),
            ]
        );
        assert_eq!(st.hard_state, Critical);
    }

    #[test]
    fn a_soft_problem_that_recovers_never_opens() {
        let (st, ev) = run(&Config::default(), &[Ok, Critical, Critical, Ok, Ok]);
        assert_eq!(opened(&ev), 0);
        assert_eq!(closed(&ev), 0);
        assert_eq!((st.state, st.state_type), (Ok, StateType::Hard));
    }

    #[test]
    fn max_attempts_one_is_hard_at_once() {
        let cfg = Config {
            max_attempts: 1,
            ..Config::default()
        };
        let (_, ev) = run(&cfg, &[Ok, Warning, Critical, Ok]);
        assert_eq!(opened(&ev), 1);
        assert_eq!(
            ev.iter()
                .filter(|e| matches!(
                    e,
                    Event::ProblemUpdated {
                        severity: Severity::High,
                        ..
                    }
                ))
                .count(),
            1,
            "WARNING to CRITICAL raises the severity"
        );
        assert_eq!(closed(&ev), 1);
    }

    #[test]
    fn soft_states_can_change_between_bad_states() {
        let (st, ev) = run(&Config::default(), &[Ok, Warning, Critical, Unknown]);
        assert_eq!(
            (st.state, st.state_type, st.attempt),
            (Unknown, StateType::Hard, 3)
        );
        assert_eq!(
            ev.iter().find_map(|e| match e {
                Event::ProblemOpened { severity, .. } => Some(*severity),
                _ => None,
            }),
            Some(Severity::Average)
        );
    }

    #[test]
    fn pending_results_change_nothing_but_output() {
        let (st, ev) = run(&Config::default(), &[Ok, Pending]);
        assert_eq!(st.state, Ok);
        assert_eq!(st.output, "PENDING");
        assert!(
            ev.iter()
                .all(|e| !matches!(e, Event::StateChanged { to: Pending, .. }))
        );
    }

    #[test]
    fn flapping_holds_notifications_then_releases_them() {
        let cfg = Config {
            max_attempts: 1,
            ..Config::default()
        };
        let mut states = vec![Ok; 10];
        for i in 0..12 {
            states.push(if i % 2 == 0 { Critical } else { Ok });
        }
        let (st, ev) = run(&cfg, &states);
        assert!(st.flapping);
        let started = ev
            .iter()
            .position(|e| matches!(e, Event::FlappingStarted { .. }))
            .unwrap_or(usize::MAX);
        assert!(started < ev.len());
        assert!(
            ev[started..].iter().all(|e| !matches!(
                e,
                Event::ProblemOpened { notify: true, .. } | Event::ProblemClosed { notify: true, .. }
            )),
            "{ev:?}"
        );
        // Settles CRITICAL: flapping stops and the held problem is told.
        let mut st = st;
        let mut later = Vec::new();
        for i in 0..21 {
            let o = step(
                &cfg,
                &st,
                Input::new(Timestamp(10_000 + i * 60), Critical, "down"),
            );
            st = o.status;
            later.extend(o.events);
        }
        assert!(!st.flapping);
        assert!(later.iter().any(|e| matches!(e, Event::FlappingStopped { .. })));
        assert_eq!(
            later.iter().filter(|e| matches!(e, Event::Notify { .. })).count(),
            1
        );
    }

    #[test]
    fn stale_after_three_intervals() {
        let cfg = Config::default();
        let o = step(&cfg, &Status::new(), Input::new(Timestamp(1000), Ok, "fine"));
        assert_eq!(stale(&cfg, &o.status, Timestamp(1170), Unknown), None);
        let verdict = stale(&cfg, &o.status, Timestamp(1720), Unknown);
        assert_eq!(
            verdict.as_ref().map(|v| v.output.as_str()),
            Some("No data for 12 min (expected every 1 min).")
        );
        assert_eq!(
            stale(&cfg, &Status::<ServiceState>::new(), Timestamp(9999), Unknown),
            None
        );
    }

    #[test]
    fn hosts_unreachable_stay_quiet() {
        let cfg = Config {
            max_attempts: 1,
            ..Config::default()
        };
        let mut st = Status::new();
        let mut ev = Vec::new();
        for (t, s) in [
            (0, HostState::Up),
            (60, HostState::Unreachable),
            (120, HostState::Up),
        ] {
            let o = step(&cfg, &st, Input::new(Timestamp(t), s, ""));
            st = o.status;
            ev.extend(o.events);
        }
        assert!(
            !ev.iter()
                .any(|e| matches!(e, Event::ProblemOpened { .. } | Event::ProblemClosed { .. }))
        );
        let o = step(&cfg, &st, Input::new(Timestamp(180), HostState::Down, "no reply"));
        assert!(o.events.iter().any(|e| matches!(
            e,
            Event::ProblemOpened {
                severity: Severity::High,
                ..
            }
        )));
    }

    #[test]
    fn reset_closes_quietly() {
        let cfg = Config {
            max_attempts: 1,
            ..Config::default()
        };
        let (st, _) = run(&cfg, &[Critical]);
        assert!(st.problem.is_some());
        let o = reset(&st, "Paused: patching");
        assert_eq!(o.status.state, Pending);
        assert!(o.status.problem.is_none());
        assert!(o.events.contains(&Event::ProblemClosed {
            output: "Paused: patching".to_owned(),
            notify: false
        }));
    }

    #[test]
    fn durations_read_plainly() {
        assert_eq!(duration(45), "45 s");
        assert_eq!(duration(720), "12 min");
        assert_eq!(duration(3600), "1 h");
        assert_eq!(duration(3900 + 3600), "2 h 5 min");
        assert_eq!(duration(2 * 86_400 + 4 * 3600), "2 d 4 h");
        assert_eq!(duration(-5), "0 s");
    }

    #[test]
    fn status_round_trips_as_json() {
        let (st, _) = run(&Config::default(), &[Ok, Critical, Critical, Critical]);
        let json = serde_json::to_string(&st).unwrap_or_default();
        let back: Option<Status<ServiceState>> = serde_json::from_str(&json).ok();
        assert_eq!(back, Some(st));
    }
}
