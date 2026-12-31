//! Updates that wait on a host. On Linux (phase 5, F1): what its own package
//! manager would install, from the lists that the host already has. Nothing is
//! installed, and it works without root. Only for Arch it downloads lists of
//! its own: to renew those of the host without updating it would break it.
//!
//! `sentinel-agent look-for-updates` looks, in a service of its own, because a
//! package manager needs more memory than the agent may use. It writes down
//! what it found, and the agent reports that. On Windows (F2) the agent starts
//! the same command itself, and that asks Windows Update.

#![allow(
    clippy::disallowed_types,
    reason = "it asks the package manager of the system with fixed words, see clippy.toml"
)]

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::Context;
use sentinel_core::agent::catalog;
use serde::{Deserialize, Serialize};

use crate::files::write_private;
use crate::sample::Point;
use crate::system::Word;

#[cfg(target_os = "linux")]
#[path = "packages/linux.rs"]
mod os;
#[cfg(windows)]
#[path = "packages/windows.rs"]
mod os;

use os::{NOBODY, found_file, look_here, since_start};

/// What is read of a package manager: thousands of packages.
const MOST: u64 = 8 << 20;
/// The agent looks this often whether something else was found.
const EVERY: Duration = Duration::from_secs(25);
/// What was found longer ago says nothing about now: the service looks each hour.
const OLD: u64 = 26 * 3600;
/// Characters of the names together; Sentinel keeps 500 of a word.
const NAMES: usize = 460;

/// What one look found.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Found {
    /// When that was (seconds since 1970).
    at: u64,
    /// The start of the system that it was in.
    boot: String,
    /// When the host itself asked for new updates, as far as that shows.
    looked: Option<u64>,
    /// Why nothing is known.
    failed: Option<String>,
    waiting: Vec<Update>,
    /// The system does not say which of them are for security.
    #[serde(default)]
    unmarked: bool,
    /// When something was last installed, and what could not be.
    #[serde(default)]
    installed: Option<u64>,
    #[serde(default)]
    not_installed: Option<String>,
    /// Why it has to start again.
    restart: Option<String>,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Update {
    name: String,
    version: String,
    security: bool,
    /// When it was seen first (seconds since 1970).
    since: u64,
}

impl Update {
    fn of(name: &str, version: &str, security: bool) -> Self {
        Self {
            name: name.to_owned(),
            version: version.to_owned(),
            security,
            since: 0,
        }
    }
}

/// Looks once, and writes it down.
pub fn look() -> anyhow::Result<()> {
    // Nothing is told of a system whose updates cannot be read.
    look_here().map_or(Ok(()), write)
}

fn write(mut found: Found) -> anyhow::Result<()> {
    let file = found_file();
    known_since(&mut found, &read(&file).unwrap_or_default());
    let text = serde_json::to_vec(&found)?;
    write_private(&file, &text).with_context(|| format!("{} cannot be written", file.display()))
}

/// An update keeps the time when it was first seen, also when a newer one of
/// the same package takes its place: the hole is as old as before.
fn known_since(found: &mut Found, before: &Found) {
    if found.failed.is_some() {
        // For the next time; `failed` says that they are not to be told.
        found.waiting.clone_from(&before.waiting);
        return;
    }
    let old: BTreeMap<&str, &Update> = before.waiting.iter().map(|u| (u.name.as_str(), u)).collect();
    for update in &mut found.waiting {
        update.since = match old.get(update.name.as_str()) {
            Some(old) if old.security || !update.security => old.since,
            _ => found.at,
        };
    }
}

fn read(file: &Path) -> Option<Found> {
    serde_json::from_slice(&fs::read(file).ok()?).ok()
}

fn clock() -> u64 {
    seconds(SystemTime::now())
}

fn seconds(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

/// What the last look found, for the agent.
#[derive(Debug, Default)]
pub struct Packages {
    #[cfg(windows)]
    looks: os::Looks,
    read: Option<Instant>,
    found: Option<Found>,
}

impl Packages {
    pub fn read(&mut self, now: Instant) -> (Vec<Word>, Vec<Point>) {
        #[cfg(windows)]
        self.looks.keep(now);
        if self.read.is_none_or(|at| now.duration_since(at) >= EVERY) {
            self.read = Some(now);
            self.found = read(&found_file());
        }
        let found = self.found.as_ref();
        let now = clock();
        found
            .map(|f| said(f, now, since_start(f, now)))
            .unwrap_or_default()
    }
}

fn said(found: &Found, now: u64, since_start: bool) -> (Vec<Word>, Vec<Point>) {
    let word = |metric, text: &str| Word::of(metric, "", text);
    #[allow(clippy::cast_precision_loss, reason = "seconds and packages")]
    let point = |metric, n: u64| Point::of(metric, "", n as f64);
    if now.saturating_sub(found.at) > OLD {
        return (vec![word(catalog::UPDATES_STATE, NOBODY)], Vec::new());
    }
    let mut words = Vec::new();
    // What was before the last start says nothing about it.
    if since_start {
        let restart = found.restart.as_ref().map(|why| format!("yes, {why}"));
        words.push(word(catalog::RESTART_NEEDED, restart.as_deref().unwrap_or("no")));
    }
    let mut points = Vec::new();
    if let Some(looked) = found.looked {
        points.push(point(catalog::UPDATES_LOOKED_AGE, now.saturating_sub(looked)));
    }
    if let Some(installed) = found.installed {
        points.push(point(
            catalog::UPDATES_INSTALLED_AGE,
            now.saturating_sub(installed),
        ));
    }
    if let Some(failed) = &found.not_installed {
        words.push(word(catalog::UPDATES_NOT_INSTALLED, failed));
    }
    if let Some(why) = &found.failed {
        words.push(word(catalog::UPDATES_STATE, &format!("failed, {why}")));
        return (words, points);
    }
    words.push(word(catalog::UPDATES_STATE, "looked"));
    let security: Vec<&Update> = found.waiting.iter().filter(|u| u.security).collect();
    points.push(point(catalog::UPDATES_WAITING, found.waiting.len() as u64));
    if !found.unmarked {
        points.push(point(catalog::UPDATES_SECURITY, security.len() as u64));
    }
    if let Some(oldest) = security.iter().map(|u| u.since).min() {
        points.push(point(catalog::UPDATES_SECURITY_AGE, now.saturating_sub(oldest)));
    }
    words.push(word(catalog::UPDATES_NAMES, &names(&found.waiting)));
    (words, points)
}

/// `openssl 3.5.4 (security), bash 5.3 and 12 more`, or `none`.
fn names(waiting: &[Update]) -> String {
    let mut sorted: Vec<&Update> = waiting.iter().collect();
    sorted.sort_by_key(|u| !u.security);
    let mut text = String::new();
    for (n, u) in sorted.iter().enumerate() {
        let mark = if u.security { " (security)" } else { "" };
        let one = format!("{} {}", u.name, u.version);
        let one = format!("{}{mark}", one.trim_end());
        if text.chars().count() + one.chars().count() + 20 > NAMES {
            return format!("{text} and {} more", sorted.len() - n);
        }
        if n > 0 {
            text.push_str(", ");
        }
        text.push_str(&one);
    }
    if text.is_empty() { "none".to_owned() } else { text }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hole_is_as_old_as_when_it_was_first_seen() {
        let look = |at, waiting: &[Update]| Found {
            at,
            waiting: waiting.to_vec(),
            ..Found::default()
        };
        let plain = Update::of("bash", "1", false);
        let safe = |version| Update::of("openssl", version, true);
        let mut first = look(100, &[plain.clone(), safe("2")]);
        known_since(&mut first, &Found::default());
        let mut second = look(200, &[Update::of("bash", "1", true), safe("3")]);
        known_since(&mut second, &first);
        let since: Vec<u64> = second.waiting.iter().map(|u| u.since).collect();
        assert_eq!(since, [200, 100], "bash was no hole before");
        let mut failed = look(300, &[]);
        failed.failed = Some("no lists".to_owned());
        known_since(&mut failed, &second);
        assert_eq!(failed.waiting, second.waiting);
    }

    #[test]
    fn it_never_says_none_without_having_looked() {
        let mut found = Found {
            at: 1_000,
            boot: "a".to_owned(),
            looked: Some(400),
            waiting: vec![Update::of("bash", "2", false), Update::of("openssl", "3", true)],
            restart: Some("the system says so".to_owned()),
            ..Found::default()
        };
        let texts = |f: &Found, now, here| -> Vec<String> {
            said(f, now, here).0.into_iter().map(|w| w.text).collect()
        };
        assert_eq!(
            texts(&found, 1_100, true),
            [
                "yes, the system says so",
                "looked",
                "openssl 3 (security), bash 2"
            ]
        );
        let points = said(&found, 1_100, true).1;
        let numbers: Vec<f64> = points.iter().map(|p| p.value).collect();
        assert_eq!(numbers, [700.0, 2.0, 1.0, 1_100.0]);
        assert_eq!(texts(&found, 1_100, false).len(), 2, "it did start again");
        assert_eq!(said(&found, 1_000 + OLD + 1, true).1, []);
        found.waiting.pop();
        found.unmarked = true;
        assert_eq!(said(&found, 1_100, true).1.len(), 2, "never 0 for security");
        found.failed = Some("dnf: no cache".to_owned());
        assert_eq!(texts(&found, 1_100, false), ["failed, dnf: no cache"]);

        assert_eq!(names(&[]), "none");
        let many: Vec<Update> = (0..90)
            .map(|n| Update::of(&format!("package-{n}"), "1.0", false))
            .collect();
        let text = names(&many);
        assert!(text.ends_with(" more") && text.chars().count() <= NAMES, "{text}");
    }
}
