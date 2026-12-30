//! The configuration as a file, to use in another install or to keep with
//! other files (phase 3, C6): the same document as in a version, whole or in
//! part. An import adds and changes, and never removes anything. User-facing:
//! `v2/help/import-export.md`.

use std::collections::{BTreeSet, HashSet};

use sentinel_store::audit::{self, AuditEvent, Outcome};
use sentinel_store::config_versions as store;
use sentinel_store::{Store, StoreError, locks};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::PgConnection;
use utoipa::ToSchema;

use super::doc::{Captured, Doc, FORMAT, FolderDoc, Part, VERSION, diff, items};
use super::names::Ids;
use super::restore::{Kept, Restore};
use super::{ConfigChange, VersionError, Who, digest, save, save_now};
use crate::rules::Evaluator;
use crate::settings::Settings;

/// Most things in one file. Each one is a change with checks of its own.
const MAX_THINGS: usize = 1_000;

/// What a file can have. Credentials and alert channels are never in one:
/// without their secrets they are of no use, and where a credential may be
/// used is not for a file to say.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = ConfigSection)]
pub enum Section {
    /// Time periods.
    TimePeriods,
    /// Tag groups with their choices.
    TagGroups,
    /// Folders and sites, with their settings and tags.
    Folders,
    /// Host groups.
    HostGroups,
    /// Rules of every set.
    Rules,
    /// Alert messages.
    AlertTexts,
    /// Alert actions.
    Actions,
}

/// How many hosts a new rule matches.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct RuleReach {
    /// Its set and place.
    pub name: String,
    /// Hosts it matches now.
    pub hosts: usize,
}

/// What importing a file does.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct ImportPlan {
    /// What changes.
    pub changes: Vec<ConfigChange>,
    /// What is left out, and why.
    pub kept: Vec<Kept>,
    /// The new rules, and how many hosts each matches.
    pub rules: Vec<RuleReach>,
    /// The file and the configuration this was worked out for; send it back
    /// to go ahead.
    pub based_on: String,
}

/// Names of one kind of thing in conditions and steps.
fn mentioned(v: &Value, keys: &[&str], out: &mut BTreeSet<String>) {
    match v {
        Value::Array(all) => all.iter().for_each(|x| mentioned(x, keys, out)),
        Value::Object(o) => {
            for (k, x) in o {
                if keys.contains(&k.as_str()) {
                    let names = x.as_array().map_or(std::slice::from_ref(x), Vec::as_slice);
                    out.extend(names.iter().filter_map(Value::as_str).map(str::to_owned));
                } else {
                    mentioned(x, keys, out);
                }
            }
        }
        _ => {}
    }
}

/// Leaves only these sections, with the time periods, tag groups and host
/// groups that they refer to.
fn only(all: Doc, sections: &[Section]) -> Doc {
    let has = |s: Section| sections.is_empty() || sections.contains(&s);
    let mut d = Doc {
        credentials: Vec::new(),
        channels: Vec::new(),
        ..all.clone()
    };
    if !has(Section::Folders) {
        d.folders.clear();
    }
    if !has(Section::Rules) {
        d.rules.clear();
    }
    if !has(Section::AlertTexts) {
        d.alert_texts.clear();
    }
    if !has(Section::Actions) {
        d.actions.clear();
    }
    let used = |d: &Doc, keys: &[&str]| {
        let mut out = BTreeSet::new();
        for r in d.rules.values().flatten() {
            mentioned(&r.conditions, keys, &mut out);
        }
        for g in &d.host_groups {
            mentioned(&g.conditions, keys, &mut out);
        }
        for a in &d.actions {
            mentioned(&a.conditions, keys, &mut out);
            mentioned(&a.steps, keys, &mut out);
        }
        out
    };
    if !has(Section::HostGroups) {
        d.host_groups.clear();
        let used = used(&d, &["host_group", "host_groups"]);
        d.host_groups = all.host_groups;
        d.host_groups.retain(|g| used.contains(&g.name));
    }
    if !has(Section::TagGroups) {
        let mut used = used(&d, &["tag_group"]);
        used.extend(d.folders.iter().flat_map(|f| f.tags.keys().cloned()));
        d.tag_groups.retain(|g| used.contains(&g.name));
    }
    if !has(Section::TimePeriods) {
        let mut used = used(&d, &["time_period"]);
        // One can be the time outside of another.
        for _ in 0..d.time_periods.len() {
            let more: Vec<String> = d
                .time_periods
                .iter()
                .filter(|p| used.contains(&p.name))
                .filter_map(|p| p.outside_of.clone())
                .filter(|o| !used.contains(o))
                .collect();
            if more.is_empty() {
                break;
            }
            used.extend(more);
        }
        d.time_periods.retain(|p| used.contains(&p.name));
    }
    d
}

/// The configuration as it is, as a document. Everything when `sections` is
/// empty.
pub async fn export(conn: &mut PgConnection, sections: &[Section]) -> Result<Value, StoreError> {
    let doc = only(Captured::read(conn).await?.doc, sections);
    serde_json::to_value(doc).map_err(super::doc::odd)
}

fn read(file: &Value) -> Result<Doc, String> {
    if file.get("format") != Some(&json!(FORMAT)) {
        return Err("This is not a configuration file of Sentinel.".to_owned());
    }
    if file.get("version").and_then(Value::as_u64).unwrap_or(u64::MAX) > VERSION.into() {
        return Err("This file was made by a newer Sentinel. Update this one first.".to_owned());
    }
    let doc: Doc =
        serde_json::from_value(file.clone()).map_err(|e| format!("The file cannot be read: {e}."))?;
    let count = doc.time_periods.len()
        + doc.tag_groups.len()
        + doc.folders.len()
        + doc.host_groups.len()
        + doc.rules.values().map(Vec::len).sum::<usize>()
        + doc.alert_texts.len()
        + doc.actions.len();
    if count > MAX_THINGS {
        return Err(format!(
            "The file has {count} things in it. At most {MAX_THINGS} can be imported at once: export it in parts."
        ));
    }
    Ok(doc)
}

fn same(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

/// `mine` first, then what else is in `file`.
fn both(mine: &[String], file: &[String]) -> Vec<String> {
    let mut out = mine.to_vec();
    for x in file {
        if !out.iter().any(|o| same(o, x)) {
            out.push(x.clone());
        }
    }
    out
}

/// The file laid over what is here: what it does not mention stays.
fn laid_over(mut file: Doc, now: &Doc) -> (Doc, Vec<Kept>) {
    let missing = |part, name: &String| Kept {
        part,
        name: name.clone(),
        why: "It is not imported, as its secrets are never in a file. Add it by hand.".to_owned(),
    };
    let mut kept = Vec::new();
    for c in std::mem::take(&mut file.credentials) {
        if !now.credentials.iter().any(|n| same(&n.name, &c.name)) {
            kept.push(missing(Part::Credential, &c.name));
        }
    }
    for c in std::mem::take(&mut file.channels) {
        if !now.channels.iter().any(|n| same(&n.name, &c.name)) {
            kept.push(missing(Part::AlertChannel, &c.name));
        }
    }
    let or = |file: &mut String, mine: &String| {
        if file.is_empty() {
            file.clone_from(mine);
        }
    };
    for g in &mut file.tag_groups {
        if let Some(n) = now.tag_groups.iter().find(|n| same(&n.name, &g.name)) {
            g.choices = both(&n.choices, &g.choices);
            or(&mut g.description, &n.description);
        }
    }
    for f in &mut file.folders {
        let Some(n) = now.folders.iter().find(|n| same(&n.path(), &f.path())) else {
            continue;
        };
        let FolderDoc {
            notes,
            site,
            settings,
            tags,
            ..
        } = n.clone();
        or(&mut f.notes, &notes);
        f.site = f.site.take().or(site);
        for (k, v) in settings {
            f.settings.entry(k).or_insert(v);
        }
        for (k, v) in tags {
            f.tags.entry(k).or_insert(v);
        }
    }
    for g in &mut file.host_groups {
        if let Some(n) = now.host_groups.iter().find(|n| same(&n.name, &g.name)) {
            g.hosts = both(&n.hosts, &g.hosts);
            or(&mut g.description, &n.description);
        }
    }
    (file, kept)
}

async fn reach(
    conn: &mut PgConnection,
    before: &Captured,
    after: &Captured,
) -> Result<Vec<RuleReach>, StoreError> {
    let of = |c: &Captured| items(&c.doc, &c.doc, &c.ids, Part::Rule);
    let old: HashSet<Option<i64>> = of(before).into_iter().map(|r| r.id).collect();
    let new: Vec<_> = of(after).into_iter().filter(|r| !old.contains(&r.id)).collect();
    if new.is_empty() {
        return Ok(Vec::new());
    }
    let hosts = Evaluator::load(conn).await?;
    Ok(new
        .into_iter()
        .map(|r| RuleReach {
            hosts: r.id.map_or(0, |id| hosts.matched(id)),
            name: r.name,
        })
        .collect())
}

async fn bring_in(
    conn: &mut PgConnection,
    store_: &Store,
    settings: &Settings,
    file: &Value,
    who: Who<'_>,
) -> Result<(ImportPlan, Captured), VersionError> {
    let doc = read(file).map_err(VersionError::Unreadable)?;
    store::lock(conn).await?;
    // Before the first audit entry, or two changes wait for each other.
    locks::configuration(conn).await?;
    let before = Captured::read(conn).await?;
    let based_on = digest(&(file, &before.doc, &before.ids))?;
    let (doc, mut kept) = laid_over(doc, &before.doc);
    let to = Captured {
        doc,
        ids: Ids::default(),
    };
    let rest = Restore {
        store: store_,
        settings,
        to: &to,
        actor: who.actor,
        origin: who.origin,
        only_add: true,
    }
    .run(conn)
    .await?;
    kept.extend(rest);
    let after = Captured::read(conn).await?;
    let plan = ImportPlan {
        changes: diff(&before, &after),
        rules: reach(conn, &before, &after).await?,
        kept,
        based_on,
    };
    Ok((plan, after))
}

/// What importing a file would do. It is tried out and undone, so this is
/// what really happens.
pub async fn preview_import(
    store_: &Store,
    settings: &Settings,
    file: &Value,
    who: Who<'_>,
) -> Result<ImportPlan, VersionError> {
    let mut tx = store_.pool().begin().await?;
    let done = bring_in(&mut tx, store_, settings, file, who).await;
    tx.rollback().await?;
    Ok(done?.0)
}

/// Imports a file, if it and the configuration are still those the preview
/// was `based_on`.
pub async fn import(
    store_: &Store,
    settings: &Settings,
    file: &Value,
    based_on: &str,
    who: Who<'_>,
) -> Result<ImportPlan, VersionError> {
    // So that this can be undone.
    save_now(store_).await?;
    let mut tx = store_.pool().begin().await?;
    let (plan, after) = bring_in(&mut tx, store_, settings, file, who).await?;
    if plan.based_on != based_on {
        return Err(VersionError::Changed);
    }
    if plan.changes.is_empty() {
        return Err(VersionError::Same);
    }
    save(&mut tx, &after, None).await?;
    audit::audit(
        &mut tx,
        who.actor,
        who.origin,
        &AuditEvent {
            action: "config_version.import",
            outcome: Outcome::Success,
            target: None,
            detail: json!({
                "changes": plan.changes.len(),
                "kept": plan.kept.iter().map(|k| format!("{}: {}", k.name, k.why)).collect::<Vec<_>>(),
            }),
        },
    )
    .await?;
    tx.commit().await?;
    Ok(plan)
}
