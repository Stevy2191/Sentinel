//! Configurations of network devices (phase 4, G2 to G4): what of one is
//! kept, whether it changed, which lines changed, what in it is secret, and
//! whether it meets a rule. Pure: no network, no database.
//!
//! Developer notes: `v2/docs/dev/config-backup.md`.

mod diff;
mod rule;
mod secrets;
mod section;

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

pub use diff::{Diff, DiffLine, Hunk, LineKind, diff};
pub use rule::{Found, Outcome, Rule, RuleError};
pub use secrets::HIDDEN;

/// Which way a configuration is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Dialect {
    /// Cisco IOS and IOS-XE: what belongs together is indented.
    Cisco,
    /// Fortinet: `config`, `edit`, `next`, `end`.
    Fortinet,
    /// Ubiquiti EdgeSwitch: a section goes on until `exit`.
    EdgeSwitch,
}

/// A configuration, read line by line once.
#[derive(Debug, Clone)]
pub struct Config {
    lines: Vec<Line>,
}

/// One line.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Line {
    /// As the device wrote it.
    raw: String,
    /// With its secrets hidden.
    shown: String,
    /// What decides whether it changed: without what the device writes in
    /// another way each time.
    key: String,
    /// The section it is in.
    section: Option<String>,
}

impl Config {
    /// Reads one.
    pub fn read(dialect: Dialect, text: &str) -> Self {
        let raw: Vec<&str> = text.lines().map(str::trim_end).collect();
        let sections = section::of(dialect, &raw);
        let hidden = secrets::hide(dialect, &raw, &sections);
        // A line that heads others may hold a secret itself, and the name of a
        // section is shown to everybody, also in alerts.
        let secret: HashMap<&str, &str> = raw
            .iter()
            .zip(&hidden)
            .filter(|(raw, h)| **raw != h.shown)
            .map(|(raw, h)| (*raw, h.shown.as_str()))
            .collect();
        let sections: Vec<Option<String>> = sections
            .into_iter()
            .map(|s| s.map(|s| secret.get(s.as_str()).map_or(s, |shown| (*shown).to_owned())))
            .collect();
        let lines = raw
            .iter()
            .zip(sections)
            .zip(hidden)
            .map(|((raw, section), h)| Line {
                raw: (*raw).to_owned(),
                key: if h.rewritten {
                    h.shown.clone()
                } else {
                    (*raw).to_owned()
                },
                shown: h.shown,
                section,
            })
            .collect();
        Self { lines }
    }

    /// How many lines it has.
    pub fn len(&self) -> usize {
        self.lines.len()
    }

    /// Whether there is nothing in it.
    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    /// For people who may see the device: without its secrets.
    pub fn shown(&self) -> String {
        join(self.lines.iter().map(|l| l.shown.as_str()))
    }

    /// Whether both say the same.
    pub fn same(&self, other: &Self) -> bool {
        self.len() == other.len() && self.lines.iter().zip(&other.lines).all(|(a, b)| a.key == b.key)
    }
}

fn join<'a>(lines: impl Iterator<Item = &'a str>) -> String {
    lines.fold(String::new(), |mut all, l| {
        if !all.is_empty() {
            all.push('\n');
        }
        all.push_str(l);
        all
    })
}

/// What is kept of what a device sent: the configuration, without the lines
/// around it and those that are different each time it is read.
pub fn clean(dialect: Dialect, sent: &str) -> String {
    let mut lines = sent
        .lines()
        .map(str::trim_end)
        .filter(|l| !passing(dialect, l))
        .skip_while(|l| l.is_empty())
        .collect::<Vec<_>>();
    while lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    join(lines.into_iter())
}

/// Lines that say when, not what.
fn passing(dialect: Dialect, line: &str) -> bool {
    let starts = |all: &[&str]| all.iter().any(|s| line.starts_with(s));
    match dialect {
        Dialect::Cisco => starts(&[
            "Building configuration",
            "Current configuration :",
            "! Last configuration change",
            "! NVRAM config last updated",
            "! No configuration change since",
            "ntp clock-period ",
        ]),
        // It counts how often the configuration was saved.
        Dialect::Fortinet => starts(&["#conf_file_ver="]),
        Dialect::EdgeSwitch => starts(&["!System Up Time", "!Current SNTP Synchronized Time"]),
    }
}
