//! Issues #23 to #35 that the state engine owns, one named test each
//! (see the table in `v2/docs/plans/phase-1-core-model.md`). The others
//! are tested where they live: #24 and #30 in the problem store (D3), #25
//! in the scheduler (D4), #29 and #33 in hosts (C2), #34 in D3, #28, #32
//! and #35 in later phases.

use sentinel_state::machine::{Outcome, Problem, reset, stale};
use sentinel_state::threshold::{Levels, Memory, Sample};
use sentinel_state::{
    Config, Event, HostState, Input, ServiceState, Severity, Status, Thresholds, Timestamp, step,
};

fn hard_at_once() -> Config {
    Config {
        max_attempts: 1,
        ..Config::default()
    }
}

fn count<S>(events: &[Event<S>], f: impl Fn(&Event<S>) -> bool) -> usize {
    events.iter().filter(|e| f(e)).count()
}

/// Runs inputs in order and returns the last status and every event.
fn play<S: sentinel_state::state::Kind>(
    cfg: &Config,
    start: Status<S>,
    inputs: Vec<Input<S>>,
) -> (Status<S>, Vec<Event<S>>) {
    let mut st = start;
    let mut all = Vec::new();
    for i in inputs {
        let Outcome { status, events, .. } = step(cfg, &st, i);
        st = status;
        all.extend(events);
    }
    (st, all)
}

fn at(s: i64) -> Timestamp {
    Timestamp(s)
}

/// #23: a host that goes down during a downtime and is still down after
/// it gets its problem and, once the downtime ends, exactly one alert.
#[test]
fn issue_23_down_during_downtime_alerts_when_it_ends() {
    use ServiceState::{Critical, Ok};
    let (st, ev) = play(
        &hard_at_once(),
        Status::new(),
        vec![
            Input::new(at(0), Ok, "fine"),
            Input::new(at(60), Critical, "down").suppressed(),
            Input::new(at(120), Critical, "down").suppressed(),
            Input::new(at(180), Critical, "still down"),
            Input::new(at(240), Critical, "still down"),
        ],
    );
    assert_eq!(
        count(&ev, |e| matches!(e, Event::ProblemOpened { notify: false, .. })),
        1,
        "the problem opens during the downtime, quietly"
    );
    assert_eq!(
        count(&ev, |e| matches!(e, Event::Notify { .. })),
        1,
        "one alert once the downtime ends: {ev:?}"
    );
    assert!(st.problem.is_some_and(|p| p.announced && !p.held));
}

/// #23: a problem open before a downtime closes when the service
/// recovers during it (no stuck "down"), without a recovery alert going
/// out in the downtime.
#[test]
fn issue_23_recovery_during_downtime_closes_the_problem() {
    use ServiceState::{Critical, Ok};
    let (st, ev) = play(
        &hard_at_once(),
        Status::new(),
        vec![
            Input::new(at(0), Critical, "down"),
            Input::new(at(60), Ok, "back").suppressed(),
            Input::new(at(120), Ok, "back"),
        ],
    );
    assert!(st.problem.is_none());
    assert_eq!(
        count(&ev, |e| matches!(e, Event::ProblemClosed { notify: false, .. })),
        1
    );
    assert_eq!(count(&ev, |e| matches!(e, Event::Notify { .. })), 0);
}

/// #23: a problem that opens and closes inside a downtime tells nobody.
#[test]
fn issue_23_problem_inside_a_downtime_stays_silent() {
    use ServiceState::{Critical, Ok};
    let (_, ev) = play(
        &hard_at_once(),
        Status::new(),
        vec![
            Input::new(at(0), Ok, ""),
            Input::new(at(60), Critical, "").suppressed(),
            Input::new(at(120), Ok, "").suppressed(),
            Input::new(at(180), Ok, ""),
        ],
    );
    assert_eq!(count(&ev, |e| matches!(e, Event::ProblemOpened { .. })), 1);
    assert_eq!(
        count(&ev, |e| matches!(e, Event::ProblemClosed { notify: false, .. })),
        1
    );
    assert_eq!(
        count(&ev, |e| matches!(e, Event::Notify { .. })
            || matches!(e, Event::ProblemClosed { notify: true, .. })),
        0
    );
}

/// #23's fix: open problems are the truth. A stored status that says
/// "problem open" while the table has none (or the other way round) heals
/// on the next result.
#[test]
fn issue_23_problems_follow_the_table() {
    use ServiceState::{Critical, Ok};
    let cfg = hard_at_once();
    let (mut st, _) = play(&cfg, Status::new(), vec![Input::new(at(0), Critical, "down")]);
    // The table has no open problem (closed by hand): the next bad result
    // opens one again.
    st.problem = None;
    let o = step(&cfg, &st, Input::new(at(60), Critical, "down"));
    assert_eq!(count(&o.events, |e| matches!(e, Event::ProblemOpened { .. })), 1);
    // The table still has one while the status forgot it: OK closes it.
    let mut st = o.status;
    st.problem = Some(Problem {
        severity: Severity::High,
        opened_at: at(0),
        announced: true,
        held: false,
    });
    let o = step(&cfg, &st, Input::new(at(120), Ok, "back"));
    assert_eq!(
        count(&o.events, |e| matches!(
            e,
            Event::ProblemClosed { notify: true, .. }
        )),
        1
    );
}

/// #27: certificate and domain expiry warnings re-arm after a renewal.
#[test]
fn issue_27_expiry_warnings_rearm_after_renewal() {
    let days_left = Thresholds {
        lower: Some(Levels {
            warn: Some(14.0),
            crit: Some(5.0),
            ..Levels::default()
        }),
        unit: " days".to_owned(),
        label: " left".to_owned(),
        ..Thresholds::default()
    };
    let cfg = hard_at_once();
    let mut st = Status::<ServiceState>::new();
    let mut mem = Memory::default();
    let mut opened = Vec::new();
    // Alerts at 4 days, renewed to 90, then 85 days later it is due again.
    for (t, days) in [(0, 20.0), (1, 4.0), (2, 90.0), (3, 30.0), (4, 13.0), (5, 4.0)] {
        let (state, output) = days_left.evaluate(
            Sample {
                at: at(t * 86_400),
                value: days,
                total: None,
            },
            &mut mem,
        );
        let o = step(&cfg, &st, Input::new(at(t * 86_400), state, output));
        st = o.status;
        for e in o.events {
            if let Event::ProblemOpened {
                output, notify: true, ..
            } = e
            {
                opened.push(output);
            }
        }
    }
    assert_eq!(
        opened,
        vec![
            "4 days left, CRIT at 5 days or less".to_owned(),
            "13 days left, WARN at 14 days or less".to_owned()
        ],
        "a second warning after the renewal"
    );
}

/// #31: a heartbeat that arrives while the "offline" sweep is being
/// worked out wins: no false offline, so no lost recovery.
#[test]
fn issue_31_no_false_offline_after_a_late_heartbeat() {
    let cfg = hard_at_once();
    let (st, _) = play(
        &cfg,
        Status::new(),
        vec![Input::new(at(0), HostState::Up, "heartbeat")],
    );
    // The sweep sees the old status and decides "offline" ...
    let verdict = stale(&cfg, &st, at(600), HostState::Down);
    assert!(verdict.is_some());
    // ... but a heartbeat lands first.
    let (st, _) = play(&cfg, st, vec![Input::new(at(590), HostState::Up, "heartbeat")]);
    let o = step(
        &cfg,
        &st,
        verdict.unwrap_or_else(|| Input::new(at(0), HostState::Up, "")),
    );
    assert!(
        matches!(o.events.as_slice(), [Event::Ignored { .. }]),
        "{:?}",
        o.events
    );
    assert_eq!(o.status.state, HostState::Up);
}

/// #31: offline then back gives exactly one problem and one recovery,
/// even when two "I'm back" results (heartbeat and metrics) arrive at once.
#[test]
fn issue_31_one_problem_and_one_recovery() {
    let cfg = hard_at_once();
    let (st, ev1) = play(
        &cfg,
        Status::new(),
        vec![Input::new(at(0), HostState::Up, "heartbeat")],
    );
    let verdict = stale(&cfg, &st, at(600), HostState::Down);
    let (st, ev2) = play(&cfg, st, verdict.into_iter().collect());
    let (st, ev3) = play(
        &cfg,
        st,
        vec![
            Input::new(at(700), HostState::Up, "heartbeat"),
            Input::new(at(700), HostState::Up, "metrics"),
            Input::new(at(650), HostState::Up, "a late, older post"),
        ],
    );
    let all: Vec<_> = ev1.into_iter().chain(ev2).chain(ev3).collect();
    assert_eq!(count(&all, |e| matches!(e, Event::ProblemOpened { .. })), 1);
    assert_eq!(
        count(&all, |e| matches!(e, Event::ProblemClosed { notify: true, .. })),
        1
    );
    assert_eq!(count(&all, |e| matches!(e, Event::Ignored { .. })), 1);
    assert_eq!(st.state, HostState::Up);
}

/// #30 (engine part): pausing closes the open problem quietly; the store
/// side (D3) closes the row and records the paused period.
#[test]
fn issue_30_pausing_closes_the_problem_quietly() {
    let (st, _) = play(
        &hard_at_once(),
        Status::new(),
        vec![Input::new(at(0), ServiceState::Critical, "down")],
    );
    let o = reset(&st, "Paused: maintenance");
    assert_eq!(
        count(&o.events, |e| matches!(
            e,
            Event::ProblemClosed { notify: false, .. }
        )),
        1
    );
    assert!(o.status.problem.is_none());
    assert_eq!(o.status.state, ServiceState::Pending);
}
