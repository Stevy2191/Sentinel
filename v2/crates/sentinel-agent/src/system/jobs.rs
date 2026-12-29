//! Jobs that run by a plan: the timers of systemd, and how what they start
//! went the last time. Cron keeps no result, so it has nothing to ask.

use std::io::{self, Read, Write};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use sentinel_core::agent::catalog;

use super::{Word, float, services};
use crate::dbus::{Property, Systemd, Unit};
use crate::sample::Point;

const TIMER: &str = ".timer";
const PATIENCE: Duration = Duration::from_secs(10);
/// None runs more often than it matters here.
const EVERY: Duration = Duration::from_secs(55);
/// Timers that are looked at. Each takes some questions.
const MOST: usize = 100;

#[derive(Debug, Clone, PartialEq, Eq)]
struct Job {
    name: String,
    /// See `catalog::JOB_STATE`.
    state: String,
    /// When it began the last time (microseconds since 1970).
    began: Option<u64>,
}

/// What was found the last time.
#[derive(Debug, Default)]
pub struct Jobs {
    asked: Option<Instant>,
    found: Vec<Job>,
}

impl Jobs {
    /// The next question goes to the system, however short ago the last was.
    pub fn hurry(&mut self) {
        self.asked = None;
    }

    pub fn read(&mut self, now: Instant) -> io::Result<(Vec<Word>, Vec<Point>)> {
        if self.asked.is_none_or(|at| now.duration_since(at) >= EVERY) {
            self.found.clear();
            self.asked = Some(now);
            self.found = match Systemd::connect(PATIENCE) {
                Ok(mut systemd) => ask(&mut systemd)?,
                // Without a bus there is nobody to ask, as in a container.
                Err(e) if e.kind() == io::ErrorKind::NotFound => Vec::new(),
                Err(e) => return Err(e),
            };
        }
        let clock = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
        Ok(said(&self.found, clock))
    }
}

fn said(jobs: &[Job], clock: Duration) -> (Vec<Word>, Vec<Point>) {
    let word = |j: &Job| Word::of(catalog::JOB_STATE, &j.name, &j.state);
    let age = |j: &Job| {
        let age = clock.saturating_sub(Duration::from_micros(j.began?)).as_secs();
        Some(Point::of(catalog::JOB_AGE, &j.name, float(age)))
    };
    (
        jobs.iter().map(word).collect(),
        jobs.iter().filter_map(age).collect(),
    )
}

fn ask<S: Read + Write>(systemd: &mut Systemd<S>) -> io::Result<Vec<Job>> {
    let mut timers = systemd.units(&[], &["*.timer"])?;
    timers.sort_by(|a, b| a.name.cmp(&b.name));
    timers.truncate(MOST);
    let mut told = Vec::new();
    for timer in timers {
        // It may be gone since the list was made.
        let Some(starts) = property(systemd, &timer, "Unit")? else {
            continue;
        };
        let began = property(systemd, &timer, "LastTriggerUSec")?;
        let (Property::Text(starts), Some(Property::Number(began))) = (starts, began) else {
            continue;
        };
        let began = u64::try_from(began).ok().filter(|n| *n > 0);
        told.push((timer, starts, began));
    }
    if told.is_empty() {
        return Ok(Vec::new());
    }
    let names: Vec<&str> = told.iter().map(|t| t.1.as_str()).collect();
    let started = systemd.units(&[], &names)?;
    let mut jobs = Vec::new();
    for (timer, starts, began) in told {
        let unit = started.iter().find(|u| u.name == starts);
        let state = state(systemd, &timer, unit, began.is_some())?;
        let name = timer.name.strip_suffix(TIMER).unwrap_or(&timer.name);
        jobs.push(Job {
            name: name.to_owned(),
            state,
            began,
        });
    }
    Ok(jobs)
}

fn property<S: Read + Write>(
    systemd: &mut Systemd<S>,
    timer: &Unit,
    name: &str,
) -> io::Result<Option<Property>> {
    match systemd.of_unit(timer, "Timer", name) {
        Ok(p) => Ok(Some(p)),
        Err(e) if e.kind() == io::ErrorKind::Unsupported => Ok(None),
        Err(e) => Err(e),
    }
}

/// How the last run went. What it starts comes before the timer itself: a job
/// that failed did so, also when nobody plans the next one.
fn state<S: Read + Write>(
    systemd: &mut Systemd<S>,
    timer: &Unit,
    unit: Option<&Unit>,
    ran: bool,
) -> io::Result<String> {
    let word = match (unit, unit.map(|u| u.active.as_str())) {
        (Some(unit), Some("failed")) => match services::why(systemd, unit) {
            Err(e) if e.kind() == io::ErrorKind::Unsupported => "failed",
            why => return why,
        },
        _ if timer.active == "failed" => "failed",
        _ if timer.active != "active" => "turned off",
        // One that stays after its work is done is `active` too.
        (Some(unit), Some("activating" | "active" | "reloading")) if unit.sub != "exited" => "running",
        _ if ran => "worked",
        _ => "not run yet",
    };
    Ok(word.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dbus::tests::{bus, list, says, word};

    fn row(name: &'static str, active: &'static str, sub: &'static str) -> [&'static str; 9] {
        [name, "What it is", "loaded", active, sub, "", "/u", "", "/"]
    }

    fn time(n: u64) -> Vec<u8> {
        let mut body = vec![1, b't', 0, 0, 0, 0, 0, 0];
        body.extend(n.to_le_bytes());
        says(2, &body)
    }

    #[test]
    fn each_timer_says_how_its_job_went() -> io::Result<()> {
        let timers = list(&[
            &row("backup.timer", "active", "waiting"),
            &row("clean.timer", "active", "running"),
            &row("gone.timer", "active", "waiting"),
            &row("new.timer", "active", "waiting"),
            &row("old.timer", "inactive", "dead"),
            &row("sync.timer", "active", "waiting"),
        ]);
        let services = list(&[
            &row("clean.service", "activating", "start"),
            &row("copy.service", "failed", "failed"),
            &row("sync.service", "inactive", "dead"),
        ]);
        let mut systemd = bus(&[
            timers,
            word("copy.service"),
            time(5_000_000),
            word("clean.service"),
            time(99_000_000),
            says(3, b""),
            word("new.service"),
            time(0),
            word("old.service"),
            time(1_000_000),
            word("sync.service"),
            time(98_000_000),
            services,
            // Why the copy failed.
            word("timeout"),
        ])?;
        let (words, points) = said(&ask(&mut systemd)?, Duration::from_secs(100));
        let words: Vec<(&str, &str)> = words
            .iter()
            .map(|w| (w.instance.as_str(), w.text.as_str()))
            .collect();
        assert_eq!(
            words,
            [
                ("backup", "failed, it took too long"),
                ("clean", "running"),
                ("new", "not run yet"),
                ("old", "turned off"),
                ("sync", "worked"),
            ]
        );
        let ages: Vec<(&str, f64)> = points.iter().map(|p| (p.instance.as_str(), p.value)).collect();
        assert_eq!(
            ages,
            [("backup", 95.0), ("clean", 1.0), ("old", 99.0), ("sync", 2.0)]
        );
        Ok(())
    }
}
