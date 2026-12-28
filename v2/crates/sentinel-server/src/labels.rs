//! Labels (task C3, part 2): free `key:value` pairs on hosts, one value per
//! key. People set their own; Sentinel sets automatic ones from what it
//! detects (`vendor:`, `os:`, `model:` ...) and people cannot change those.
//! Developer notes: `v2/docs/dev/tags.md`; user-facing:
//! `v2/help/tags-and-labels.md`.

use std::collections::{BTreeMap, BTreeSet};

use sentinel_store::Store;
use sentinel_store::audit::{self, Actor, AuditEvent, Origin, Outcome};
use sentinel_store::hosts;
use sentinel_store::labels;
use serde::Serialize;
use serde_json::json;
use utoipa::ToSchema;

use crate::access::Scope;
use crate::tags::TagError;

/// Most labels a person can set on one host.
pub const MAX_LABELS: usize = 50;

/// Automatic label keys and when Sentinel sets them (shown on the Tags and
/// labels page). Detection in later phases sets these with
/// `sentinel_store::labels::set_auto`.
pub const AUTOMATIC: &[(&str, &str)] = &[
    ("vendor", "Detected from sysObjectID or the agent"),
    ("os", "Detected OS and version family"),
    ("model", "ENTITY-MIB or the agent's hardware info"),
    ("virtual", "The agent sees a hypervisor"),
    ("poe", "A PoE budget is found"),
];

/// A label on a host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct LabelView {
    /// Key (lowercase).
    pub key: String,
    /// Value.
    pub value: String,
    /// Set by Sentinel; people cannot change it.
    pub automatic: bool,
}

/// A label key in use, for pickers and the "Automatic labels" list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct LabelKeyView {
    /// Key.
    pub key: String,
    /// Sentinel sets it.
    pub automatic: bool,
    /// When Sentinel sets it (automatic keys).
    pub set_when: Option<String>,
    /// Hosts in your scope that have it.
    pub hosts: usize,
    /// Its values on those hosts (at most 100, sorted).
    pub values: Vec<String>,
}

fn invalid(field: &'static str, msg: &str) -> TagError {
    TagError::Invalid(field, msg.to_owned())
}

/// Checks and normalizes a label: the key is lowercased; both are trimmed.
pub fn check_label(key: &str, value: &str) -> Result<(String, String), TagError> {
    let key = key.trim().to_lowercase();
    let ok_key = key.len() <= 64
        && key.chars().next().is_some_and(|c| c.is_ascii_alphanumeric())
        && key
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | '.' | '-'));
    if !ok_key {
        return Err(invalid(
            "labels",
            "A label key is 1 to 64 letters, digits, \"_\", \".\" or \"-\", starting with a letter or digit.",
        ));
    }
    let value = value.trim();
    let n = value.chars().count();
    if n == 0 || n > 128 || value.chars().any(char::is_control) {
        return Err(invalid("labels", "A label value is 1 to 128 characters."));
    }
    Ok((key, value.to_owned()))
}

/// The labels service.
#[derive(Debug, Clone)]
pub struct Labels {
    store: Store,
}

impl Labels {
    /// The service on this database.
    pub fn new(store: Store) -> Self {
        Self { store }
    }

    /// A host's labels, by key.
    pub async fn host_labels(&self, scope: &Scope, host_id: i64) -> Result<Vec<LabelView>, TagError> {
        let mut conn = self.store.pool().acquire().await?;
        hosts::get(&mut conn, host_id, false)
            .await?
            .filter(|h| scope.sees_folder(h.folder_id))
            .ok_or(TagError::NotFound("The host"))?;
        Ok(labels::list(&mut conn, Some(host_id))
            .await?
            .into_iter()
            .map(|l| LabelView {
                key: l.key,
                value: l.value,
                automatic: l.automatic,
            })
            .collect())
    }

    /// Replaces a host's own labels (automatic ones stay). A key Sentinel
    /// sets on this host cannot be set by hand.
    pub async fn set_host_labels(
        &self,
        scope: &Scope,
        host_id: i64,
        input: &[(String, String)],
        actor: &Actor,
        origin: &Origin,
    ) -> Result<Vec<LabelView>, TagError> {
        let mut tx = self.store.pool().begin().await?;
        Self::set_in(&mut tx, scope, host_id, input, actor, origin).await?;
        tx.commit().await?;
        self.host_labels(scope, host_id).await
    }

    /// [`Labels::set_host_labels`] inside a transaction.
    pub(crate) async fn set_in(
        tx: &mut sqlx::PgConnection,
        scope: &Scope,
        host_id: i64,
        input: &[(String, String)],
        actor: &Actor,
        origin: &Origin,
    ) -> Result<(), TagError> {
        if input.len() > MAX_LABELS {
            return Err(invalid(
                "labels",
                "A host can have at most 50 labels of your own.",
            ));
        }
        let mut wanted: Vec<(String, String)> = Vec::new();
        for (k, v) in input {
            let (k, v) = check_label(k, v)?;
            if wanted.iter().any(|(w, _)| *w == k) {
                return Err(invalid("labels", &format!("The key \"{k}\" is used twice.")));
            }
            wanted.push((k, v));
        }
        let host = hosts::get(&mut *tx, host_id, false)
            .await?
            .filter(|h| scope.sees_folder(h.folder_id))
            .ok_or(TagError::NotFound("The host"))?;
        let current = labels::list(&mut *tx, Some(host_id)).await?;
        if let Some(a) = current
            .iter()
            .find(|c| c.automatic && wanted.iter().any(|(k, _)| *k == c.key))
        {
            return Err(invalid(
                "labels",
                &format!(
                    "Sentinel sets \"{}\" on this host; it cannot be changed by hand.",
                    a.key
                ),
            ));
        }
        labels::replace_manual(&mut *tx, host_id, &wanted).await?;
        let before: Vec<_> = current
            .iter()
            .filter(|c| !c.automatic)
            .map(|c| format!("{}:{}", c.key, c.value))
            .collect();
        let after: Vec<_> = wanted.iter().map(|(k, v)| format!("{k}:{v}")).collect();
        if before != after {
            audit::audit(
                &mut *tx,
                actor,
                origin,
                &AuditEvent {
                    action: "labels.host.set",
                    outcome: Outcome::Success,
                    target: Some(("host", &host_id.to_string())),
                    detail: json!({ "host": host.name, "before": before, "after": after }),
                },
            )
            .await?;
        }
        Ok(())
    }

    /// Every label key in use on hosts in your scope, plus the automatic
    /// keys Sentinel knows (even when no host has them yet).
    pub async fn keys(&self, scope: &Scope) -> Result<Vec<LabelKeyView>, TagError> {
        let mut conn = self.store.pool().acquire().await?;
        let visible: BTreeSet<i64> = hosts::list(&mut conn)
            .await?
            .into_iter()
            .filter(|h| scope.sees_folder(h.folder_id))
            .map(|h| h.id)
            .collect();
        let mut by_key: BTreeMap<String, (bool, BTreeSet<i64>, BTreeSet<String>)> = AUTOMATIC
            .iter()
            .map(|(k, _)| ((*k).to_owned(), (true, BTreeSet::new(), BTreeSet::new())))
            .collect();
        for l in labels::list(&mut conn, None).await? {
            if !visible.contains(&l.host_id) {
                continue;
            }
            let e = by_key
                .entry(l.key)
                .or_insert_with(|| (false, BTreeSet::new(), BTreeSet::new()));
            e.0 |= l.automatic;
            e.1.insert(l.host_id);
            e.2.insert(l.value);
        }
        Ok(by_key
            .into_iter()
            .map(|(key, (automatic, hosts, values))| LabelKeyView {
                set_when: AUTOMATIC
                    .iter()
                    .find(|(k, _)| *k == key)
                    .map(|(_, w)| (*w).to_owned()),
                key,
                automatic,
                hosts: hosts.len(),
                values: values.into_iter().take(100).collect(),
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_are_checked_and_normalized() {
        assert_eq!(
            check_label(" OS ", " Ubuntu 24.04 ").ok(),
            Some(("os".to_owned(), "Ubuntu 24.04".to_owned()))
        );
        assert!(check_label("", "x").is_err());
        assert!(check_label("-x", "x").is_err());
        assert!(check_label("has space", "x").is_err());
        assert!(check_label("rack", "").is_err());
        assert!(check_label("rack", &"x".repeat(129)).is_err());
        assert!(check_label("app.tier_2-b", "web").is_ok());
    }
}
