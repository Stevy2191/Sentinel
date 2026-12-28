//! Services: which of them run, and which should but do not. What the system
//! says is in `systemd.rs` and `windows.rs`; nothing there needs an
//! administrator.

use std::io;
use std::time::{Duration, Instant};

use sentinel_core::agent::catalog;

use super::Word;

#[cfg(target_os = "linux")]
mod systemd;
#[cfg(target_os = "linux")]
use systemd::Source;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows::Source;

/// They are asked for less often than the CPU: the answer is long.
const EVERY: Duration = Duration::from_secs(25);
/// Which of them start by themselves seldom changes, and takes the system
/// more work to say.
const FILES_EVERY: Duration = Duration::from_secs(600);
/// More than this many is nothing for a person.
const MOST: usize = 300;
/// How many of those in trouble are named.
const NAMED: usize = 20;

/// One that starts by itself, or is in trouble.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Service {
    name: String,
    /// See `catalog::SERVICE_STATE`.
    state: String,
    trouble: bool,
}

/// What was found the last time.
#[derive(Debug, Default)]
pub struct Services {
    asked: Option<Instant>,
    source: Source,
    found: Vec<Word>,
}

impl Services {
    /// The next question goes to the system, however short ago the last was.
    pub fn hurry(&mut self) {
        self.asked = None;
    }

    /// How they are, no older than half a minute.
    pub fn read(&mut self, now: Instant) -> io::Result<Vec<Word>> {
        if self.asked.is_none_or(|at| now.duration_since(at) >= EVERY) {
            self.found.clear();
            self.asked = Some(now);
            self.found = words(self.source.read(now)?);
        }
        Ok(self.found.clone())
    }
}

/// A word for each, and one for all; nothing where there are no services.
fn words(mut all: Vec<Service>) -> Vec<Word> {
    if all.is_empty() {
        return Vec::new();
    }
    all.sort_unstable();
    all.dedup_by(|a, b| a.name == b.name);
    let trouble = all.iter().filter(|s| s.trouble);
    let trouble: Vec<String> = trouble.map(|s| format!("{} ({})", s.name, s.state)).collect();
    // Those in trouble are never the ones that are too many.
    all.sort_by_key(|s| !s.trouble);
    let word = |s: &Service| Word::of(catalog::SERVICE_STATE, &s.name, &s.state);
    let mut words: Vec<Word> = all.iter().take(MOST).map(word).collect();
    words.push(Word::of(catalog::SERVICES_TROUBLE, "", &named(&trouble)));
    words
}

fn named(trouble: &[String]) -> String {
    if trouble.is_empty() {
        return "none".to_owned();
    }
    let mut names = trouble
        .iter()
        .take(NAMED)
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join(", ");
    if let Some(more) = trouble.len().checked_sub(NAMED).filter(|n| *n > 0) {
        names.push_str(&format!(" and {more} more"));
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_has_a_word_and_all_have_one() {
        let service = |name: &str, state: &str, trouble| Service {
            name: name.to_owned(),
            state: state.to_owned(),
            trouble,
        };
        assert_eq!(words(Vec::new()), []);
        let all = words(vec![
            service("cron", "running", false),
            service("db", "stopped", true),
            service("backup", "failed, exit code 3", true),
        ]);
        let all: Vec<(&str, &str)> = all
            .iter()
            .map(|w| (w.instance.as_str(), w.text.as_str()))
            .collect();
        assert_eq!(
            all,
            [
                ("backup", "failed, exit code 3"),
                ("db", "stopped"),
                ("cron", "running"),
                ("", "backup (failed, exit code 3), db (stopped)"),
            ]
        );
    }

    #[test]
    fn many_in_trouble_are_counted() {
        assert_eq!(named(&[]), "none");
        let many: Vec<String> = (0..23).map(|n| n.to_string()).collect();
        assert!(named(&many).ends_with("18, 19 and 3 more"));
    }
}
