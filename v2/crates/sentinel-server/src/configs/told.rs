//! Who hears of it: up to three checks on each device that is copied, for a
//! copy that fails, a change and a broken rule. They are added and removed by
//! Sentinel, and judged when there is something new.

use std::collections::{BTreeMap, HashMap};

use sentinel_ssh::System;
use sentinel_state::{ServiceState, Severity};
use sentinel_store::config_rules::{self, ConfigRule, RuleOutcome};
use sentinel_store::device_configs::{self as store, ConfigCheck, CopyRow, Version};
use sentinel_store::{Store, StoreError, services};
use serde_json::json;

use super::plan::{CopyState, Plans};
use super::rules::{RuleState, is_for};
use crate::ingest::{CheckResult, Judge, Verdict};
use crate::services::remove_in;

/// The kind of these checks, as stored.
pub const KIND: &str = "config";
/// So many nights without a copy are a problem.
const NIGHTS: i32 = 3;
/// A change is told for this long (seconds).
const TOLD_FOR: i64 = 900;
/// A check without news is judged this often (seconds).
const AGAIN: i64 = 3600;

/// What a check is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Part {
    /// The copies work.
    Backup,
    /// It is as it was.
    Change,
    /// It meets the rules.
    Rules,
}

impl Part {
    const ALL: [Self; 3] = [Self::Backup, Self::Change, Self::Rules];

    fn word(self) -> &'static str {
        match self {
            Self::Backup => "backup",
            Self::Change => "change",
            Self::Rules => "rules",
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Backup => "Configuration backup",
            Self::Change => "Configuration changed",
            Self::Rules => "Configuration rules",
        }
    }
}

type Said = (ServiceState, String);

/// What each check said last, and when.
#[derive(Debug, Default)]
pub struct Told(HashMap<(i64, Part), (Said, i64)>);

fn backup(row: &CopyRow, state: CopyState) -> Option<Said> {
    // Without a sign-in nobody tries any more, but the copy is still old.
    if state == CopyState::NoSignIn {
        let why = "No SSH credential is meant for this device any more.";
        // Where only somebody's own ever worked, nothing is missed.
        return row.shared_worked.then(|| (ServiceState::Warning, why.to_owned()));
    }
    if row.new_key {
        let why = "The device has another SSH key than before. No password was sent, and no copy made.";
        return Some((ServiceState::Warning, why.to_owned()));
    }
    if row.failed_nights >= NIGHTS {
        let text = format!("No copy for {} nights. {}", row.failed_nights, row.error);
        return Some((ServiceState::Warning, text));
    }
    row.worked_at
        .map(|_| (ServiceState::Ok, "The copies work.".to_owned()))
}

fn lines(n: i32) -> String {
    format!("{n} line{}", if n == 1 { "" } else { "s" })
}

fn change(v: &Version, at: i64) -> Said {
    let Some((added, removed)) = v.added.zip(v.removed).filter(|_| at - v.at < TOLD_FOR) else {
        return (ServiceState::Ok, "Nothing new.".to_owned());
    };
    let what = match (added, removed) {
        (0, r) => format!("{} removed", lines(r)),
        (a, 0) => format!("{} added", lines(a)),
        (a, r) => format!("{} added, {} removed", lines(a), lines(r)),
    };
    let more = v.sections.len().saturating_sub(3);
    let mut text = format!("The configuration changed: {what}");
    if !v.sections.is_empty() {
        let named: Vec<&str> = v.sections.iter().take(3).map(String::as_str).collect();
        text.push_str(&format!(". In {}", named.join(", ")));
        if more > 0 {
            text.push_str(&format!(" and {more} more"));
        }
    }
    text.push('.');
    (ServiceState::Warning, text)
}

/// What the rules that make a problem say. None when there is none.
fn rules(of: &[(&ConfigRule, Option<&RuleOutcome>)]) -> Option<Said> {
    let loud = of
        .iter()
        .filter(|(r, _)| RuleState::parse(&r.fields.state) != RuleState::None);
    let mut any = false;
    let mut broken: Vec<(RuleState, &str)> = Vec::new();
    for (r, outcome) in loud {
        any = true;
        if outcome.is_some_and(|o| !o.ok) {
            broken.push((RuleState::parse(&r.fields.state), &r.fields.name));
        }
    }
    if !any {
        return None;
    }
    let Some(worst) = broken.iter().map(|b| b.0).max() else {
        return Some((ServiceState::Ok, "It meets the rules.".to_owned()));
    };
    let names: Vec<&str> = broken.iter().map(|b| b.1).collect();
    let state = if worst == RuleState::Critical {
        ServiceState::Critical
    } else {
        ServiceState::Warning
    };
    Some((state, format!("It breaks: {}.", names.join("; "))))
}

/// Gives a device the checks it needs, takes away the others, and judges
/// those with news.
pub(super) async fn tell(
    store_: &Store,
    plans: &Plans,
    judge: &mut Judge,
    told: &mut Told,
    at: i64,
) -> Result<(), StoreError> {
    let mut conn = store_.pool().acquire().await?;
    let hosts = store::hosts(&mut conn).await?;
    let rows = store::copies(&mut conn, None).await?;
    let rows: HashMap<i64, CopyRow> = rows.into_iter().map(|r| (r.host_id, r)).collect();
    let newest = store::newest(&mut conn).await?;
    let newest: HashMap<i64, Version> = newest.into_iter().map(|(v, _)| (v.host_id, v)).collect();
    let all = config_rules::list(&mut conn, None).await?;
    let mut results: HashMap<(i64, i64), RuleOutcome> = HashMap::new();
    for r in config_rules::results(&mut conn, None).await? {
        results.insert((r.host_id, r.rule_id), r);
    }
    let mut checks: HashMap<i64, Vec<ConfigCheck>> = HashMap::new();
    for c in store::checks(&mut conn).await? {
        checks.entry(c.host_id).or_default().push(c);
    }
    drop(conn);
    for h in &hosts {
        let plan = plans.of(h.id);
        let mut want: BTreeMap<Part, Said> = BTreeMap::new();
        if let (true, Some(system), Some(row)) = (plan.on, plan.system, rows.get(&h.id)) {
            want.extend(backup(row, plan.state(Some(row), h.unmet)).map(|s| (Part::Backup, s)));
            if let Some(v) = newest.get(&h.id) {
                want.insert(Part::Change, change(v, at));
                want.extend(of_rules(plans, h.id, system, &all, &results).map(|s| (Part::Rules, s)));
            }
        }
        let have = checks.remove(&h.id).unwrap_or_default();
        if settle(store_, h.id, &have, &want).await? {
            // The new ones are judged in the next round.
            super::wake();
        }
        for (part, said) in want {
            let Some(check) = have.iter().find(|c| c.part == part.word()) else {
                continue;
            };
            let known = told.0.get(&(h.id, part));
            let news = known.is_none_or(|(s, t)| *s != said || at - t >= AGAIN);
            if !check.on || (check.judged && !news) {
                continue;
            }
            let result = CheckResult {
                host_id: h.id,
                service: check.name.clone(),
                at,
                verdict: Verdict::Service(said.0),
                output: said.1.clone(),
                values: Vec::new(),
                passive: true,
            };
            let quiet = (part == Part::Change).then_some(Severity::Information);
            judge.results_as(store_, &[result], quiet).await?;
            told.0.insert((h.id, part), (said, at));
        }
    }
    Ok(())
}

fn of_rules(
    plans: &Plans,
    host: i64,
    system: System,
    all: &[ConfigRule],
    results: &HashMap<(i64, i64), RuleOutcome>,
) -> Option<Said> {
    let facts = plans.eval.facts(host)?;
    let mine: Vec<(&ConfigRule, Option<&RuleOutcome>)> = all
        .iter()
        .filter(|r| is_for(r, system.key(), facts))
        .map(|r| (r, results.get(&(host, r.id))))
        .collect();
    rules(&mine)
}

/// Adds and takes away checks. Whether there are new ones.
async fn settle(
    store_: &Store,
    host: i64,
    have: &[ConfigCheck],
    want: &BTreeMap<Part, Said>,
) -> Result<bool, StoreError> {
    let gone = have
        .iter()
        .filter(|c| !want.keys().any(|p| p.word() == c.part))
        .collect::<Vec<_>>();
    let new: Vec<Part> = Part::ALL
        .into_iter()
        .filter(|p| want.contains_key(p) && !have.iter().any(|c| c.part == p.word()))
        .collect();
    if gone.is_empty() && new.is_empty() {
        return Ok(false);
    }
    let mut tx = store_.pool().begin().await?;
    for c in gone {
        remove_in(&mut tx, c.id, host, &c.name, "Not needed any more").await?;
    }
    tx.commit().await?;
    let mut conn = store_.pool().acquire().await?;
    let mut added = false;
    for p in new {
        let made = services::insert(&mut conn, host, p.name(), KIND, &json!({"part": p.word()})).await;
        match made {
            // A person has a check of that name, or the host is gone.
            Err(e) if e.unique_violation().is_some() || e.foreign_key_violation() => {
                tracing::debug!(host, name = p.name(), "a configuration check was not added");
            }
            other => {
                other?;
                added = true;
            }
        }
    }
    Ok(added)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version(added: Option<i32>, removed: Option<i32>, sections: &[&str]) -> Version {
        Version {
            id: 1,
            host_id: 1,
            at: 1_000,
            seen_at: 1_000,
            system: "cisco_ios".to_owned(),
            lines: 100,
            added,
            removed,
            sections: sections.iter().map(|s| (*s).to_owned()).collect(),
        }
    }

    #[test]
    fn a_change_is_told_for_a_while() {
        let v = version(Some(1), Some(2), &["interface Vlan20"]);
        let (state, text) = change(&v, 1_100);
        assert_eq!(state, ServiceState::Warning);
        assert_eq!(
            text,
            "The configuration changed: 1 line added, 2 lines removed. In interface Vlan20."
        );
        assert_eq!(change(&v, 1_000 + TOLD_FOR).0, ServiceState::Ok);
        assert_eq!(change(&version(None, None, &[]), 1_100).0, ServiceState::Ok);
        let many = version(Some(5), Some(0), &["a", "b", "c", "d", "e"]);
        assert_eq!(
            change(&many, 1_100).1,
            "The configuration changed: 5 lines added. In a, b, c and 2 more."
        );
    }

    #[test]
    fn a_copy_that_fails() {
        let row = CopyRow {
            worked_at: Some(1),
            shared_worked: true,
            error: "The device did not answer in time.".to_owned(),
            failed_nights: 2,
            ..CopyRow::default()
        };
        let state = |r: &CopyRow| backup(r, CopyState::Failing).map(|s| s.0);
        assert_eq!(state(&row), Some(ServiceState::Ok));
        let third = CopyRow {
            failed_nights: 3,
            worked_at: None,
            ..row.clone()
        };
        assert_eq!(state(&third), Some(ServiceState::Warning));
        let key = CopyRow {
            new_key: true,
            ..row.clone()
        };
        assert_eq!(state(&key), Some(ServiceState::Warning));
        // One that never worked is only on the page at first.
        let never = CopyRow {
            worked_at: None,
            failed_nights: 1,
            ..row.clone()
        };
        assert_eq!(state(&never), None);
        assert_eq!(
            backup(&row, CopyState::NoSignIn).map(|s| s.0),
            Some(ServiceState::Warning)
        );
        let own = CopyRow {
            shared_worked: false,
            ..row
        };
        assert_eq!(backup(&own, CopyState::NoSignIn), None);
    }
}
