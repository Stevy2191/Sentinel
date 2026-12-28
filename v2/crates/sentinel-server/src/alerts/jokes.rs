//! The funny last line of an alert, when an administrator turned it on
//! (`alerts.jokes`; owner, 2026-12-28). The facts come first and stay as they
//! are. There is none on a Disaster, in a text message, which costs money by
//! its length, or for a program that reads a webhook.

use sentinel_store::alerts::{Media, Problem};

use super::message::Event;
use crate::agents::silence::STOPPED;

const CPU: &[&str] = &[
    "Somewhere a fan is giving everything it has.",
    "It is not stuck. It is thinking very hard.",
    "At least the server room is warm.",
];
const MEMORY: &[&str] = &[
    "It remembers everything except how to let go.",
    "Someone left a browser tab open, probably.",
];
const DISK: &[&str] = &[
    "Time to have the talk about those \"temporary\" files.",
    "The log files would like a bigger apartment.",
    "final_v2_really_final.zip has a lot of brothers.",
];
const STOPPED_AGENT: &[&str] = &["It didn't say goodbye.", "The watcher has left the tower."];
const DOWN: &[&str] = &[
    "Have you tried turning it on?",
    "Somebody check behind the desk. The vacuum cleaner needed that outlet.",
    "It was fine a minute ago. They all say that.",
];
const ANY: &[&str] = &[
    "It wasn't DNS. Probably.",
    "The Eye has seen it. Now you have too.",
    "Nobody changed anything, of course.",
];
const RESOLVED: &[&str] = &[
    "Nobody touched anything. Sure.",
    "You may go back to your coffee.",
    "It fixed itself. Let's not ask questions.",
];

/// The line for a message, if there is one. The same problem gets the same one
/// on every channel.
pub fn line(p: &Problem, event: Event<'_>, to: &Media) -> Option<&'static str> {
    if p.severity == "disaster" || matches!(to.channel_kind.as_str(), "sms" | "webhook") {
        return None;
    }
    let lines = match event {
        Event::Opened => about(p),
        Event::Resolved(_) => RESOLVED,
        _ => return None,
    };
    let which = usize::try_from(p.id).unwrap_or(0) % lines.len().max(1);
    lines.get(which).copied()
}

fn about(p: &Problem) -> &'static [&'static str] {
    if p.output.starts_with(STOPPED) {
        return STOPPED_AGENT;
    }
    let what = format!("{} {}", p.service, p.trigger).to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| what.contains(w));
    match () {
        () if what.trim().is_empty() => DOWN,
        () if has(&["cpu"]) => CPU,
        () if has(&["memory"]) => MEMORY,
        () if has(&["storage", "disk"]) => DISK,
        () => ANY,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_fits_the_problem_and_knows_when_to_be_quiet() {
        let mut to = Media {
            channel_kind: "ntfy".to_owned(),
            ..Media::default()
        };
        let mut p = Problem {
            severity: "high".to_owned(),
            ..Problem::default()
        };
        let has = |p: &Problem, all: &[&str]| line(p, Event::Opened, &to).is_some_and(|l| all.contains(&l));
        assert!(has(&p, DOWN));
        for (service, all) in [
            ("CPU", CPU),
            ("Storage /srv", DISK),
            ("Memory", MEMORY),
            ("Fan 2", ANY),
        ] {
            p.service = service.to_owned();
            assert!(has(&p, all), "{service}");
        }
        p.output = format!("{STOPPED} No report for 2 min.");
        assert!(has(&p, STOPPED_AGENT));
        assert!(line(&p, Event::Resolved(60), &to).is_some());
        assert_eq!(line(&p, Event::StillOpen(60), &to), None);
        assert_eq!(line(&p, Event::Worse, &to), None);
        to.channel_kind = "sms".to_owned();
        assert_eq!(line(&p, Event::Opened, &to), None);
        to.channel_kind = "ntfy".to_owned();
        p.severity = "disaster".to_owned();
        assert_eq!(line(&p, Event::Opened, &to), None);
    }
}
