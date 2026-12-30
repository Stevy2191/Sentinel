//! What configurations must have, or must not (phase 4, G4).

use std::collections::BTreeSet;
use std::sync::Arc;

use sentinel_configs::Rule;
use sentinel_ssh::System;
use sentinel_store::audit::{Actor, Change, ChangeAction, Origin, record_change};
use sentinel_store::config_rules::{self as store, ConfigRule, RuleFields, RuleOutcome};
use sentinel_store::{Store, StoreError, device_configs};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::Acquire;
use utoipa::ToSchema;

use super::{ConfigError, kept};
use crate::host_groups::HostFacts;
use crate::probes::ParamErrors;
use crate::secrets::KeyRing;

/// Most rules.
const MOST: usize = 200;

/// What a device that breaks a rule is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum RuleState {
    /// Only the page shows it.
    None,
    /// A problem, as a warning.
    Warning,
    /// A problem, critical.
    Critical,
}

impl RuleState {
    /// From the stored word.
    pub fn parse(word: &str) -> Self {
        match word {
            "critical" => Self::Critical,
            "warning" => Self::Warning,
            _ => Self::None,
        }
    }

    fn word(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Warning => "warning",
            Self::Critical => "critical",
        }
    }
}

/// A line that must not be there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[schema(as = RuleFoundLine)]
pub struct FoundLine {
    /// Its number.
    pub line: usize,
    /// Its text, with secrets hidden.
    pub text: String,
}

/// A rule as people write it.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = ConfigRuleInput)]
pub struct RuleInput {
    /// Name, unique.
    pub name: String,
    /// True: all of the lines have to be there. False: none may.
    pub must: bool,
    /// 1 to 20 lines. A `*` stands for anything.
    pub lines: Vec<String>,
    /// The lines are regular expressions.
    #[serde(default)]
    pub regex: bool,
    /// `cisco_ios`, `fortigate`, `edgeswitch`, `fortiswitch`.
    pub systems: Vec<String>,
    /// Only devices in one of these host groups; empty: every device.
    #[serde(default)]
    pub host_groups: Vec<i64>,
    /// What a device that breaks it is.
    pub state: RuleState,
    /// It counts.
    #[serde(default = "yes")]
    pub enabled: bool,
}

fn yes() -> bool {
    true
}

/// Why a rule was not saved.
#[derive(Debug, thiserror::Error)]
pub enum RuleError {
    /// It is gone.
    #[error("The rule was not found.")]
    NotFound,
    /// Fields that need attention.
    #[error("Some fields need attention.")]
    Invalid(ParamErrors),
    /// Database failure.
    #[error(transparent)]
    Store(#[from] StoreError),
}

fn wrong(field: &str, why: &str) -> RuleError {
    RuleError::Invalid(ParamErrors::from([(field.to_owned(), why.to_owned())]))
}

fn check(input: &RuleInput) -> Result<RuleFields, RuleError> {
    let name = input.name.trim();
    let mut errors = ParamErrors::new();
    if name.is_empty() || name.chars().count() > 100 || name.chars().any(char::is_control) {
        errors.insert(
            "name".to_owned(),
            "Enter a name of 1 to 100 characters.".to_owned(),
        );
    }
    if let Err(e) = Rule::new(input.must, &input.lines, input.regex) {
        errors.insert("lines".to_owned(), e.0);
    }
    let systems: Vec<String> = System::ALL
        .iter()
        .map(|s| s.key().to_owned())
        .filter(|s| input.systems.contains(s))
        .collect();
    if systems.is_empty() || input.systems.iter().any(|s| !systems.contains(s)) {
        errors.insert("systems".to_owned(), "Choose at least one system.".to_owned());
    }
    if !errors.is_empty() {
        return Err(RuleError::Invalid(errors));
    }
    let lines = input.lines.iter().map(|l| l.trim()).filter(|l| !l.is_empty());
    let groups: BTreeSet<i64> = input.host_groups.iter().copied().collect();
    Ok(RuleFields {
        name: name.to_owned(),
        must: input.must,
        lines: lines.map(str::to_owned).collect(),
        regex: input.regex,
        systems,
        host_groups: groups.into_iter().collect(),
        state: input.state.word().to_owned(),
        enabled: input.enabled,
    })
}

fn told(r: &RuleFields) -> Value {
    json!({
        "name": r.name, "must": r.must, "lines": r.lines, "regex": r.regex, "systems": r.systems,
        "host_groups": r.host_groups, "state": r.state, "enabled": r.enabled,
    })
}

/// Saves a rule: a new one, or this one.
pub async fn save(
    store_: &Store,
    id: Option<i64>,
    input: &RuleInput,
    actor: &Actor,
    origin: &Origin,
) -> Result<i64, RuleError> {
    let fields = check(input)?;
    let mut conn = store_.pool().acquire().await.map_err(StoreError::from)?;
    let mut tx = conn.begin().await.map_err(StoreError::from)?;
    let all = store::list(&mut tx, None).await?;
    let before = match id {
        Some(id) => Some(all.iter().find(|r| r.id == id).ok_or(RuleError::NotFound)?),
        None if all.len() >= MOST => {
            return Err(wrong("name", &format!("There can be at most {MOST} rules.")));
        }
        None => None,
    };
    let saved = store::save(&mut tx, id, &fields).await.map_err(|e| {
        if e.unique_violation().is_some() {
            wrong("name", "Another rule has this name.")
        } else if e.foreign_key_violation() {
            wrong("host_groups", "A host group is gone. Choose again.")
        } else {
            e.into()
        }
    })?;
    let saved = saved.ok_or(RuleError::NotFound)?;
    let change = Change {
        object_type: "config_rule",
        object_id: &saved.to_string(),
        action: if before.is_some() {
            ChangeAction::Update
        } else {
            ChangeAction::Create
        },
        before: before.map(|r| told(&r.fields)),
        after: Some(told(&fields)),
    };
    record_change(&mut tx, actor, origin, &change).await?;
    tx.commit().await.map_err(StoreError::from)?;
    Ok(saved)
}

/// Deletes a rule.
pub async fn delete(store_: &Store, id: i64, actor: &Actor, origin: &Origin) -> Result<(), RuleError> {
    let mut conn = store_.pool().acquire().await.map_err(StoreError::from)?;
    let mut tx = conn.begin().await.map_err(StoreError::from)?;
    let before = store::list(&mut tx, Some(id))
        .await?
        .pop()
        .ok_or(RuleError::NotFound)?;
    store::delete(&mut tx, id).await?;
    let change = Change {
        object_type: "config_rule",
        object_id: &id.to_string(),
        action: ChangeAction::Delete,
        before: Some(told(&before.fields)),
        after: None,
    };
    record_change(&mut tx, actor, origin, &change).await?;
    tx.commit().await.map_err(StoreError::from)?;
    Ok(())
}

/// Whether a rule is for a device.
pub fn is_for(rule: &ConfigRule, system: &str, host: &HostFacts) -> bool {
    let r = &rule.fields;
    r.enabled
        && r.systems.iter().any(|s| s == system)
        && (r.host_groups.is_empty() || r.host_groups.iter().any(|g| host.groups.contains(g)))
}

/// Checks every newest configuration that was not checked against a rule as
/// it is now.
pub async fn check_all(store_: &Store, keys: &Arc<KeyRing>) -> Result<(), ConfigError> {
    let mut conn = store_.pool().acquire().await.map_err(StoreError::from)?;
    let hosts = store::unchecked(&mut conn).await?;
    if hosts.is_empty() {
        return Ok(());
    }
    let rules: Vec<ConfigRule> = store::list(&mut conn, None).await?;
    let rules = Arc::new(rules.into_iter().filter(|r| r.fields.enabled).collect::<Vec<_>>());
    for host in hosts {
        let Some(copy) = device_configs::kept(&mut conn, host, None).await? else {
            continue;
        };
        let (keys, rules) = (keys.clone(), rules.clone());
        let checked = tokio::task::spawn_blocking(move || outcomes(&keys, host, &copy, &rules)).await;
        match checked.map_err(std::io::Error::other)? {
            Ok(all) => {
                for r in all {
                    store::set_result(&mut conn, &r).await?;
                }
            }
            Err(e) => tracing::debug!(host, error = %e, "checking a configuration failed"),
        }
    }
    Ok(())
}

fn outcomes(
    keys: &KeyRing,
    host: i64,
    copy: &device_configs::Kept,
    rules: &[ConfigRule],
) -> Result<Vec<RuleOutcome>, ConfigError> {
    let config = kept::read(keys, host, copy)?;
    let for_it = rules.iter().filter(|r| r.fields.systems.contains(&copy.system));
    Ok(for_it
        .filter_map(|r| {
            let f = &r.fields;
            let made = Rule::new(f.must, &f.lines, f.regex).ok()?.check(&config);
            let found = made.found.into_iter().map(|l| FoundLine {
                line: l.line,
                text: l.text,
            });
            Some(RuleOutcome {
                host_id: host,
                rule_id: r.id,
                config_id: copy.id,
                revision: r.revision,
                ok: made.ok,
                found: json!(found.collect::<Vec<_>>()),
                missing: made.missing,
            })
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input() -> RuleInput {
        RuleInput {
            name: " Time servers ".to_owned(),
            must: true,
            lines: vec!["  ntp server *".to_owned(), String::new()],
            regex: false,
            systems: vec!["fortigate".to_owned(), "cisco_ios".to_owned()],
            host_groups: vec![2, 1, 2],
            state: RuleState::Warning,
            enabled: true,
        }
    }

    #[test]
    fn what_a_rule_may_be() {
        let r = check(&input()).expect("a rule");
        assert_eq!((r.name.as_str(), r.lines.len()), ("Time servers", 1));
        assert_eq!(r.host_groups, [1, 2]);
        assert_eq!(r.systems, ["cisco_ios", "fortigate"]);
        let bad = RuleInput {
            name: String::new(),
            lines: vec!["(".to_owned()],
            regex: true,
            systems: vec!["junos".to_owned()],
            ..input()
        };
        let Err(RuleError::Invalid(e)) = check(&bad) else {
            panic!("it was taken");
        };
        assert_eq!(e.into_keys().collect::<Vec<_>>(), ["lines", "name", "systems"]);
    }
}
