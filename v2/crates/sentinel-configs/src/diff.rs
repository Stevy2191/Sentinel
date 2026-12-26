//! What changed between two configurations.

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use serde::Serialize;
use similar::{Algorithm, ChangeTag, capture_diff_slices_deadline};
use utoipa::ToSchema;

use crate::Config;

/// Lines shown around a change.
const AROUND: usize = 2;
/// Two configurations with nothing in common are not worth more time.
const LONGEST: Duration = Duration::from_secs(3);

/// Whether a line is in both.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum LineKind {
    /// In both.
    Same,
    /// Only in the later one.
    Added,
    /// Only in the earlier one.
    Removed,
}

/// One line. Secrets are hidden.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct DiffLine {
    /// Whether it is in both.
    pub kind: LineKind,
    /// Its number in the earlier one.
    pub old: Option<usize>,
    /// Its number in the later one.
    pub new: Option<usize>,
    /// The text.
    pub text: String,
    /// It says the same as the line it replaces; the hidden secret is new.
    pub secret: bool,
}

/// A change with the lines around it, all in one section.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct Hunk {
    /// The section, such as `interface GigabitEthernet1/0/7`; none at the
    /// top level.
    pub section: Option<String>,
    /// Its lines.
    pub lines: Vec<DiffLine>,
}

/// What changed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Diff {
    /// The changes, from top to bottom.
    pub hunks: Vec<Hunk>,
    /// Lines that are new.
    pub added: usize,
    /// Lines that are gone.
    pub removed: usize,
}

impl Diff {
    /// The parts that changed, each once and without what is inside them:
    /// `config firewall policy`. None is the top level.
    pub fn sections(&self) -> Vec<Option<String>> {
        let mut seen = BTreeSet::new();
        self.hunks
            .iter()
            .map(|h| {
                h.section
                    .as_deref()
                    .map(|s| s.split(" > ").next().unwrap_or(s).to_owned())
            })
            .filter(|s| seen.insert(s.clone()))
            .collect()
    }
}

struct Row<'a> {
    line: DiffLine,
    section: Option<&'a str>,
}

/// Compares an earlier and a later one.
pub fn diff(old: &Config, new: &Config) -> Diff {
    let keys = |c: &'_ Config| c.lines.iter().map(|l| l.key.clone()).collect::<Vec<_>>();
    let (a, b) = (keys(old), keys(new));
    let ops = capture_diff_slices_deadline(Algorithm::Patience, &a, &b, Some(Instant::now() + LONGEST));
    let mut rows = Vec::with_capacity(new.len());
    for change in ops.iter().flat_map(|op| op.iter_changes(&a, &b)) {
        let (kind, line) = match (change.tag(), change.old_index(), change.new_index()) {
            (ChangeTag::Delete, Some(i), _) => (LineKind::Removed, &old.lines[i]),
            (ChangeTag::Insert, _, Some(i)) => (LineKind::Added, &new.lines[i]),
            (_, _, Some(i)) => (LineKind::Same, &new.lines[i]),
            _ => continue,
        };
        rows.push(Row {
            line: DiffLine {
                kind,
                old: change.old_index().map(|i| i + 1),
                new: change.new_index().map(|i| i + 1),
                text: line.shown.clone(),
                secret: false,
            },
            section: line.section.as_deref(),
        });
    }
    new_secrets(&mut rows);
    let count = |kind| rows.iter().filter(|r| r.line.kind == kind).count();
    Diff {
        added: count(LineKind::Added),
        removed: count(LineKind::Removed),
        hunks: hunks(&rows),
    }
}

/// Finds lines that look like the ones they replace.
fn new_secrets(rows: &mut [Row<'_>]) {
    let mut from = 0;
    while from < rows.len() {
        if rows[from].line.kind == LineKind::Same {
            from += 1;
            continue;
        }
        let to = (from..rows.len())
            .find(|i| rows[*i].line.kind == LineKind::Same)
            .unwrap_or(rows.len());
        let gone: BTreeSet<String> = rows[from..to]
            .iter()
            .filter(|r| r.line.kind == LineKind::Removed)
            .map(|r| r.line.text.clone())
            .collect();
        for r in &mut rows[from..to] {
            r.line.secret = r.line.kind == LineKind::Added && gone.contains(&r.line.text);
        }
        from = to;
    }
}

/// The rows near a change, cut where a section begins.
fn hunks(rows: &[Row<'_>]) -> Vec<Hunk> {
    let mut near = vec![false; rows.len()];
    for (i, _) in rows
        .iter()
        .enumerate()
        .filter(|(_, r)| r.line.kind != LineKind::Same)
    {
        let same = |j: &usize| rows[*j].section == rows[i].section;
        for j in (i.saturating_sub(AROUND)..=(i + AROUND).min(rows.len() - 1)).filter(same) {
            near[j] = true;
        }
    }
    let mut out: Vec<Hunk> = Vec::new();
    let mut last = None;
    for (i, row) in rows.iter().enumerate().filter(|(i, _)| near[*i]) {
        let goes_on = last == Some(i.wrapping_sub(1));
        last = Some(i);
        match out.last_mut() {
            Some(h) if goes_on && h.section.as_deref() == row.section => h.lines.push(row.line.clone()),
            _ => out.push(Hunk {
                section: row.section.map(str::to_owned),
                lines: vec![row.line.clone()],
            }),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Dialect, HIDDEN, clean};
    use sentinel_simdevice::ssh::configs::{CISCO_IOS, EDGESWITCH, FORTIGATE};

    fn of(dialect: Dialect, a: &str, b: &str) -> Diff {
        diff(&Config::read(dialect, a), &Config::read(dialect, b))
    }

    #[test]
    fn a_port_and_a_password() {
        let after = CISCO_IOS
            .replace(
                " description Spare\n switchport access vlan 99",
                " description Front desk phone\n switchport access vlan 20\n switchport voice vlan 60",
            )
            .replace(
                "enable secret 5 $1$made$upHashForTestsOnly0000",
                "enable secret 5 $1$made$upHashForTestsOnly9999",
            );
        let d = of(Dialect::Cisco, CISCO_IOS, &after);
        assert_eq!((d.added, d.removed), (4, 3));
        assert_eq!(
            d.sections(),
            [None, Some("interface GigabitEthernet1/0/5".to_owned())]
        );
        let secret = &d.hunks[0].lines[2..4];
        assert_eq!(secret[0].text, format!("enable secret 5 {HIDDEN}"));
        assert_eq!(
            (secret[0].kind, secret[1].kind),
            (LineKind::Removed, LineKind::Added)
        );
        assert!(!secret[0].secret && secret[1].secret);
        let port = &d.hunks[1];
        assert_eq!(port.lines[0].text, "interface GigabitEthernet1/0/5");
        assert!(port.lines.iter().all(|l| !l.secret));
        assert!(of(Dialect::Cisco, CISCO_IOS, CISCO_IOS).hunks.is_empty());
    }

    #[test]
    fn what_changes_by_itself_is_no_change() {
        let later = CISCO_IOS
            .replace("08:14:02 CST Thu Dec 24", "09:00:00 CST Fri Dec 25")
            .replace("22518901", "22518999")
            .replace("4312 bytes", "4313 bytes");
        assert_ne!(later, CISCO_IOS);
        assert_eq!(clean(Dialect::Cisco, &later), clean(Dialect::Cisco, CISCO_IOS));
        assert!(clean(Dialect::Cisco, CISCO_IOS).starts_with("!\n!\nversion 15.0"));
        let later = EDGESWITCH
            .replace("12 days 3 hrs", "13 days 3 hrs")
            .replace("14:02:11", "15:02:11");
        assert_eq!(
            clean(Dialect::EdgeSwitch, &later),
            clean(Dialect::EdgeSwitch, EDGESWITCH)
        );
        // A FortiGate encrypts its secrets anew each time it shows them.
        let again = FORTIGATE
            .replace("ENC madeUp", "ENC other")
            .replace(
                "KEY-----\nmadeUpForTestsOnly\n-----END ENC",
                "KEY-----\notherForTests\n-----END ENC",
            )
            .replace("ver=1234567890", "ver=1234567891");
        assert!(again.contains("otherForTests\n"));
        let read = |t: &str| Config::read(Dialect::Fortinet, &clean(Dialect::Fortinet, t));
        assert!(read(&again).same(&read(FORTIGATE)));
        assert!(diff(&read(FORTIGATE), &read(&again)).hunks.is_empty());
        let other = again.replace("set admintimeout 10", "set admintimeout 60");
        assert!(!read(&other).same(&read(FORTIGATE)));
        let d = diff(&read(FORTIGATE), &read(&other));
        assert_eq!((d.added, d.removed, d.hunks.len()), (1, 1, 1));
    }

    #[test]
    fn a_big_one_is_quick() {
        let big: String = (0..60_000)
            .map(|i| format!("    edit {i}\n        set name \"n{i}\"\n    next\n"))
            .collect();
        let other: String = (0..60_000)
            .map(|i| format!("    edit {i}\n        set name \"m{}\"\n    next\n", i / 7))
            .collect();
        let began = Instant::now();
        let d = of(Dialect::Fortinet, &big, &other);
        assert!(d.added > 0);
        assert!(began.elapsed() < Duration::from_secs(30), "{:?}", began.elapsed());
    }
}
