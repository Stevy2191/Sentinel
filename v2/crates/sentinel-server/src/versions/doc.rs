//! The document of a version: what it holds, reading it from the database,
//! and comparing two of them.

use std::collections::{BTreeMap, HashMap, HashSet};

use sentinel_store::{
    StoreError, alerts, audit, config_versions, credentials, folders, host_groups, hosts, rules, tags,
    time_periods, user_groups,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sqlx::PgConnection;
use utoipa::ToSchema;

use super::names::{self, Ids, Names};
use crate::host_groups::ConditionInput;
use crate::rules::{RULE_SETS, RuleConditionInput};

/// The document format. Documented in `v2/docs/dev/config-versions.md`.
pub(super) const FORMAT: &str = "sentinel-config";
/// Raised when an older Sentinel could not read it any more.
pub(super) const VERSION: u32 = 1;

/// The whole configuration that versions cover.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct Doc {
    pub format: String,
    pub version: u32,
    #[serde(default)]
    pub time_periods: Vec<PeriodDoc>,
    #[serde(default)]
    pub tag_groups: Vec<TagGroupDoc>,
    /// A folder comes after the one it is in.
    #[serde(default)]
    pub folders: Vec<FolderDoc>,
    #[serde(default)]
    pub host_groups: Vec<HostGroupDoc>,
    #[serde(default)]
    pub credentials: Vec<CredentialDoc>,
    /// By rule set, in order.
    #[serde(default)]
    pub rules: BTreeMap<String, Vec<RuleDoc>>,
    #[serde(default)]
    pub channels: Vec<ChannelDoc>,
    #[serde(default)]
    pub alert_texts: Vec<TextDoc>,
    #[serde(default)]
    pub actions: Vec<ActionDoc>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct PeriodDoc {
    pub name: String,
    #[serde(default)]
    pub built_in: bool,
    pub description: String,
    pub time_zone: Option<String>,
    pub outside_of: Option<String>,
    pub hours: Value,
    pub dates: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct TagGroupDoc {
    pub name: String,
    #[serde(default)]
    pub built_in: bool,
    pub description: String,
    pub hidden: bool,
    pub choices: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct FolderDoc {
    pub name: String,
    /// The path of the folder it is in (`HQ/Server room`); empty: All hosts.
    /// Null: it is All hosts itself.
    pub inside: Option<String>,
    pub notes: String,
    pub site: Option<SiteDoc>,
    pub settings: Map<String, Value>,
    /// Tag group to choice.
    pub tags: BTreeMap<String, String>,
}

impl FolderDoc {
    pub(super) fn path(&self) -> String {
        match self.inside.as_deref() {
            None => String::new(),
            Some("") => self.name.clone(),
            Some(p) => format!("{p}/{}", self.name),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct SiteDoc {
    pub address: Option<String>,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub networks: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct HostGroupDoc {
    pub name: String,
    pub description: String,
    pub conditions: Value,
    pub hosts: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct CredentialDoc {
    pub name: String,
    pub kind: String,
    /// Without its secrets.
    pub settings: Map<String, Value>,
    /// Paths of the folders it may be used in.
    pub folders: Vec<String>,
    pub host_groups: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct RuleDoc {
    pub conditions: Value,
    pub host_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check_name: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub check_types: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub port_roles: Vec<String>,
    pub settings: Map<String, Value>,
    pub enabled: bool,
    pub expires_at: Option<String>,
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct ChannelDoc {
    pub name: String,
    pub kind: String,
    #[serde(default)]
    pub built_in: bool,
    pub enabled: bool,
    pub address: Option<String>,
    /// Without its secrets.
    pub settings: Map<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct TextDoc {
    /// Null: every channel.
    pub channel: Option<String>,
    pub event: String,
    pub subject: String,
    pub body: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct ActionDoc {
    pub name: String,
    #[serde(default)]
    pub built_in: bool,
    pub enabled: bool,
    pub conditions: Value,
    pub combine: String,
    pub steps: Value,
    pub recovery: bool,
    pub updates: Vec<String>,
}

/// The configuration at one time.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Captured {
    pub doc: Doc,
    pub ids: Ids,
}

pub(super) fn odd(e: impl std::fmt::Display) -> StoreError {
    StoreError::Query(sqlx::Error::Protocol(e.to_string()))
}

fn object(v: Value) -> Map<String, Value> {
    match v {
        Value::Object(m) => m,
        _ => Map::new(),
    }
}

impl Captured {
    /// Reads it as it is now.
    pub(super) async fn read(conn: &mut PgConnection) -> Result<Self, StoreError> {
        let mut ids = Ids::default();
        let all_folders = crate::folders::views(&folders::list(conn).await?);
        for f in &all_folders {
            ids.add(names::FOLDER, f.path.join("/"), f.id);
        }
        let groups = tags::groups(conn).await?;
        let group_names: HashMap<i64, &str> = groups.iter().map(|g| (g.id, g.name.as_str())).collect();
        let choices = tags::choices(conn).await?;
        for g in &groups {
            ids.add(names::TAG_GROUP, g.name.clone(), g.id);
            if g.built_in.as_deref() == Some("site") {
                ids.add(names::SITE_GROUP, g.name.clone(), g.id);
            }
        }
        for c in &choices {
            let group = group_names.get(&c.group_id).copied().unwrap_or_default();
            ids.add(names::CHOICE, format!("{group}\t{}", c.name), c.id);
        }
        for h in hosts::list(conn).await? {
            ids.add(names::HOST, h.name, h.id);
        }
        let host_group_list = host_groups::list(conn).await?;
        for g in &host_group_list {
            ids.add(names::HOST_GROUP, g.name.clone(), g.id);
        }
        let periods = time_periods::list(conn, 0).await?;
        for p in &periods {
            ids.add(names::TIME_PERIOD, p.name.clone(), p.id);
        }
        for g in user_groups::list(conn).await? {
            ids.add(names::USER_GROUP, g.name, g.id);
        }
        for (id, name) in config_versions::user_names(conn).await? {
            ids.add(names::USER, name, id);
        }
        let channels = alerts::channels(conn).await?;
        for c in &channels {
            ids.add(names::CHANNEL, c.name.clone(), c.id);
        }
        let actions = alerts::actions(conn).await?;
        for a in &actions {
            ids.add(names::ACTION, a.name.clone(), a.id);
        }
        let credential_list = credentials::list(conn).await?;
        for c in &credential_list {
            ids.add(names::CREDENTIAL, c.name.clone(), c.id);
        }
        let known = ids.names();

        let time_periods = periods
            .into_iter()
            .map(|p| PeriodDoc {
                outside_of: p.outside_of.map(|o| known.or_number(names::TIME_PERIOD, o)),
                name: p.name,
                built_in: p.built_in.is_some(),
                description: p.description,
                time_zone: p.time_zone,
                hours: p.hours,
                dates: p.dates,
            })
            .collect();
        let tag_groups = groups
            .iter()
            .map(|g| TagGroupDoc {
                name: g.name.clone(),
                built_in: g.built_in.is_some(),
                description: g.description.clone(),
                hidden: g.hidden,
                choices: choices
                    .iter()
                    .filter(|c| c.group_id == g.id)
                    .map(|c| c.name.clone())
                    .collect(),
            })
            .collect();
        let folder_docs = Self::folders(conn, &all_folders, &known).await?;
        let conditions = host_groups::conditions(conn).await?;
        let picked = host_groups::picked(conn).await?;
        let mut group_docs = Vec::new();
        for g in host_group_list {
            let of: Vec<ConditionInput> = conditions
                .iter()
                .filter(|(id, _)| *id == g.id)
                .map(|(_, c)| c.into())
                .collect();
            group_docs.push(HostGroupDoc {
                conditions: names::to_names(&serde_json::to_value(of).map_err(odd)?, &known),
                hosts: picked
                    .iter()
                    .filter(|(id, _)| *id == g.id)
                    .map(|(_, h)| known.or_number(names::HOST, *h))
                    .collect(),
                name: g.name,
                description: g.description,
            });
        }
        let credential_docs = credential_list
            .into_iter()
            .map(|c| CredentialDoc {
                name: c.name,
                kind: c.kind,
                settings: object(c.settings),
                folders: c
                    .folders
                    .iter()
                    .map(|f| known.or_number(names::FOLDER, *f))
                    .collect(),
                host_groups: c
                    .host_groups
                    .iter()
                    .map(|g| known.or_number(names::HOST_GROUP, *g))
                    .collect(),
            })
            .collect();
        let mut rule_docs: BTreeMap<String, Vec<RuleDoc>> = BTreeMap::new();
        for r in rules::list(conn, None).await? {
            let set = rule_docs.entry(r.rule_set.clone()).or_default();
            ids.add(names::RULE, format!("{}\t{}", r.rule_set, set.len()), r.id);
            let of: Vec<RuleConditionInput> = r.conditions.iter().map(Into::into).collect();
            set.push(RuleDoc {
                conditions: names::to_names(&serde_json::to_value(of).map_err(odd)?, &known),
                host_name: r.host_name,
                check_name: r.check_name,
                check_types: r.check_types,
                port_roles: r.port_roles,
                settings: names::settings_to_names(&object(r.settings), &known),
                enabled: r.enabled,
                expires_at: r.expires_at,
                note: r.note,
            });
        }
        let channel_docs = channels
            .into_iter()
            .map(|c| ChannelDoc {
                name: c.name,
                kind: c.kind,
                built_in: c.built_in.is_some(),
                enabled: c.enabled,
                address: c.address,
                settings: object(c.settings),
            })
            .collect();
        let alert_texts = alerts::templates(conn)
            .await?
            .into_iter()
            .map(|t| TextDoc {
                channel: t.channel,
                event: t.event,
                subject: t.subject,
                body: t.body,
            })
            .collect();
        let action_docs = actions
            .into_iter()
            .map(|a| ActionDoc {
                name: a.name,
                built_in: a.built_in.is_some(),
                enabled: a.enabled,
                conditions: names::to_names(&a.conditions, &known),
                combine: a.combine,
                steps: names::to_names(&a.steps, &known),
                recovery: a.recovery,
                updates: a.updates,
            })
            .collect();
        Ok(Self {
            doc: Doc {
                format: FORMAT.to_owned(),
                version: VERSION,
                time_periods,
                tag_groups,
                folders: folder_docs,
                host_groups: group_docs,
                credentials: credential_docs,
                rules: rule_docs,
                channels: channel_docs,
                alert_texts,
                actions: action_docs,
            },
            ids,
        })
    }

    async fn folders(
        conn: &mut PgConnection,
        all: &[crate::folders::FolderView],
        known: &Names,
    ) -> Result<Vec<FolderDoc>, StoreError> {
        let settings = folders::all_settings(conn).await?;
        let folder_tags = tags::folder_tags(conn).await?;
        let mut out: Vec<FolderDoc> = all
            .iter()
            .map(|f| FolderDoc {
                name: f.name.clone(),
                inside: f.parent_id.map(|_| {
                    f.path
                        .split_last()
                        .map(|(_, up)| up.join("/"))
                        .unwrap_or_default()
                }),
                notes: f.notes.clone(),
                site: f.site.as_ref().map(|s| SiteDoc {
                    address: s.address.clone(),
                    latitude: s.latitude,
                    longitude: s.longitude,
                    networks: s.networks.clone(),
                }),
                settings: names::settings_to_names(
                    &settings
                        .iter()
                        .filter(|(id, _, _)| *id == f.id)
                        .map(|(_, k, v)| (k.clone(), v.clone()))
                        .collect(),
                    known,
                ),
                tags: folder_tags
                    .iter()
                    .filter(|t| t.target == f.id)
                    .map(|t| {
                        let full = known.or_number(names::CHOICE, t.choice_id);
                        let choice = full.split_once('\t').map_or(full.as_str(), |(_, c)| c);
                        (known.or_number(names::TAG_GROUP, t.group_id), choice.to_owned())
                    })
                    .collect(),
            })
            .collect();
        // Level by level, so a folder comes after the one it is in.
        out.sort_by_cached_key(|f| {
            let path = f.path();
            let depth = if path.is_empty() {
                0
            } else {
                path.matches('/').count() + 1
            };
            (depth, path.to_lowercase())
        });
        Ok(out)
    }

    /// One saved earlier.
    pub(super) fn saved(c: &config_versions::Content) -> Result<Self, String> {
        let head = |k: &str| c.doc.get(k).cloned().unwrap_or_default();
        if head("format") != json!(FORMAT) || head("version").as_u64() > Some(VERSION.into()) {
            return Err("This version was saved by a newer Sentinel.".to_owned());
        }
        let doc = serde_json::from_value(c.doc.clone()).map_err(|e| e.to_string())?;
        let ids = serde_json::from_value(c.ids.clone()).map_err(|e| e.to_string())?;
        Ok(Self { doc, ids })
    }

    /// The same, referring to things by the names they have in `now`, when
    /// they are still there. What things themselves are called stays.
    pub(super) fn in_terms_of(&self, now: &Ids) -> Doc {
        let known = now.names();
        let name = |kind: &str, n: &str| names::renamed(kind, n, &self.ids, &known);
        let refs = |v: &Value| match names::to_ids(v, &self.ids, true) {
            // An id that is gone gets its name of then back.
            Ok(ids) => {
                let mut all = self.ids.names();
                all.replace(&known);
                names::to_names(&ids, &all)
            }
            Err(_) => v.clone(),
        };
        let mut d = self.doc.clone();
        for p in &mut d.time_periods {
            p.outside_of = p.outside_of.as_ref().map(|o| name(names::TIME_PERIOD, o));
        }
        for f in &mut d.folders {
            f.settings = names::settings_renamed(&f.settings, &self.ids, &known);
            f.inside = f.inside.as_ref().map(|p| name(names::FOLDER, p));
            f.tags = f
                .tags
                .iter()
                .map(|(g, c)| {
                    let full = name(names::CHOICE, &format!("{g}\t{c}"));
                    let c = full.split_once('\t').map_or(c.as_str(), |(_, c)| c);
                    (name(names::TAG_GROUP, g), c.to_owned())
                })
                .collect();
        }
        for g in &mut d.host_groups {
            g.conditions = refs(&g.conditions);
            g.hosts = g.hosts.iter().map(|h| name(names::HOST, h)).collect();
        }
        for c in &mut d.credentials {
            c.folders = c.folders.iter().map(|f| name(names::FOLDER, f)).collect();
            c.host_groups = c.host_groups.iter().map(|g| name(names::HOST_GROUP, g)).collect();
        }
        for r in d.rules.values_mut().flatten() {
            r.settings = names::settings_renamed(&r.settings, &self.ids, &known);
            r.conditions = refs(&r.conditions);
        }
        for t in &mut d.alert_texts {
            t.channel = t.channel.as_ref().map(|c| name(names::CHANNEL, c));
        }
        for a in &mut d.actions {
            a.conditions = refs(&a.conditions);
            a.steps = refs(&a.steps);
        }
        d
    }
}

/// What a change or note is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Part {
    /// A time period.
    TimePeriod,
    /// A tag group with its choices.
    TagGroup,
    /// A folder or site, with its settings and tags.
    Folder,
    /// A host group.
    HostGroup,
    /// A credential, without its secrets.
    Credential,
    /// An alert channel.
    AlertChannel,
    /// An alert text.
    AlertTemplate,
    /// A rule.
    Rule,
    /// The order of a rule set.
    RuleSet,
    /// An alert action.
    AlertAction,
}

/// One object of a document.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Item {
    /// What it is found by when it has no id in common.
    pub key: String,
    /// For people.
    pub name: String,
    pub id: Option<i64>,
    pub value: Value,
    pub built_in: bool,
}

fn item<T: Serialize>(key: String, name: &str, id: Option<i64>, built_in: bool, v: &T) -> Item {
    let mut value = serde_json::to_value(v).unwrap_or_default();
    if let Value::Object(m) = &mut value {
        m.remove("built_in");
    }
    Item {
        name: name.to_owned(),
        key,
        id,
        value,
        built_in,
    }
}

/// The objects of one part, in the document's order. `ids` are those of the
/// document itself.
pub(super) fn items(doc: &Doc, own: &Doc, ids: &Ids, part: Part) -> Vec<Item> {
    let named = |kind: &str, n: &str, of_then: &str, built_in: bool, v: &dyn Fn() -> Value| Item {
        built_in,
        ..item(n.to_owned(), n, ids.get(kind, of_then), false, &v())
    };
    let json_of = |v: Result<Value, serde_json::Error>| v.unwrap_or_default();
    match part {
        Part::TimePeriod => doc
            .time_periods
            .iter()
            .map(|p| {
                named(names::TIME_PERIOD, &p.name, &p.name, p.built_in, &|| {
                    json_of(serde_json::to_value(p))
                })
            })
            .collect(),
        Part::TagGroup => doc
            .tag_groups
            .iter()
            .map(|g| {
                named(names::TAG_GROUP, &g.name, &g.name, g.built_in, &|| {
                    json_of(serde_json::to_value(g))
                })
            })
            .collect(),
        Part::Folder => doc
            .folders
            .iter()
            .zip(&own.folders)
            .map(|(f, then)| Item {
                name: f.path().replace('/', " / "),
                ..item(
                    f.path(),
                    "",
                    ids.get(names::FOLDER, &then.path()),
                    f.inside.is_none(),
                    f,
                )
            })
            .collect(),
        Part::HostGroup => doc
            .host_groups
            .iter()
            .map(|g| {
                named(names::HOST_GROUP, &g.name, &g.name, false, &|| {
                    json_of(serde_json::to_value(g))
                })
            })
            .collect(),
        Part::Credential => doc
            .credentials
            .iter()
            .map(|c| {
                named(names::CREDENTIAL, &c.name, &c.name, false, &|| {
                    json_of(serde_json::to_value(c))
                })
            })
            .collect(),
        Part::AlertChannel => doc
            .channels
            .iter()
            .map(|c| {
                named(names::CHANNEL, &c.name, &c.name, c.built_in, &|| {
                    json_of(serde_json::to_value(c))
                })
            })
            .collect(),
        Part::AlertTemplate => doc
            .alert_texts
            .iter()
            .map(|t| {
                let channel = t.channel.as_deref().unwrap_or_default();
                item(
                    format!("{}\t{channel}", t.event),
                    &format!(
                        "{}{}{channel}",
                        t.event,
                        if channel.is_empty() { "" } else { ", " }
                    ),
                    None,
                    false,
                    t,
                )
            })
            .collect(),
        Part::Rule | Part::RuleSet => doc
            .rules
            .iter()
            .flat_map(|(set, all)| {
                all.iter().enumerate().map(move |(i, r)| Item {
                    // Rules have no name: found by id or, if made again, as
                    // the same.
                    key: String::new(),
                    ..item(
                        String::new(),
                        &rule_name(set, i),
                        ids.get(names::RULE, &format!("{set}\t{i}")),
                        false,
                        &json!({"set": set, "rule": r}),
                    )
                })
            })
            .collect(),
        Part::AlertAction => doc
            .actions
            .iter()
            .map(|a| {
                named(names::ACTION, &a.name, &a.name, a.built_in, &|| {
                    json_of(serde_json::to_value(a))
                })
            })
            .collect(),
    }
}

fn title(set: &str) -> &str {
    RULE_SETS.iter().find(|s| s.key == set).map_or(set, |s| s.title)
}

fn rule_name(set: &str, i: usize) -> String {
    format!("{}, rule {}", title(set), i + 1)
}

/// For each of `a`, which of `b` is the same thing: by id, else by name,
/// else (rules) one that says the same.
pub(super) fn pair(a: &[Item], b: &[Item]) -> Vec<Option<usize>> {
    let mut taken = HashSet::new();
    let mut out: Vec<Option<usize>> = a
        .iter()
        .map(|x| {
            let i = b.iter().position(|y| x.id.is_some() && x.id == y.id)?;
            taken.insert(i);
            Some(i)
        })
        .collect();
    for (x, slot) in a.iter().zip(&mut out).filter(|(_, s)| s.is_none()) {
        let same = |y: &Item| {
            if x.key.is_empty() && y.key.is_empty() {
                x.value == y.value
            } else {
                x.key.to_lowercase() == y.key.to_lowercase()
            }
        };
        if let Some(i) = b
            .iter()
            .enumerate()
            .position(|(i, y)| !taken.contains(&i) && same(y))
        {
            taken.insert(i);
            *slot = Some(i);
        }
    }
    out
}

/// What happened to an object.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Happened {
    /// It is new.
    Added,
    /// It is different.
    Changed,
    /// It is gone.
    Removed,
}

/// One difference between two versions.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct ConfigChange {
    /// What it is about.
    pub part: Part,
    /// Its name; for a rule, its set and place.
    pub name: String,
    /// What happened.
    pub action: Happened,
    /// For a change, what differs: `[{"path", "before", "after"}]`.
    #[schema(value_type = Vec<std::collections::HashMap<String, Value>>)]
    pub fields: Value,
}

/// What differs, in the order of [`Part`].
pub(super) fn diff(before: &Captured, after: &Captured) -> Vec<ConfigChange> {
    let was = before.in_terms_of(&after.ids);
    let mut out = Vec::new();
    for part in [
        Part::TimePeriod,
        Part::TagGroup,
        Part::Folder,
        Part::HostGroup,
        Part::Credential,
        Part::AlertChannel,
        Part::AlertTemplate,
        Part::Rule,
        Part::AlertAction,
    ] {
        let a = items(&was, &before.doc, &before.ids, part);
        let b = items(&after.doc, &after.doc, &after.ids, part);
        let pairs = pair(&a, &b);
        let old: HashMap<usize, &Item> = pairs
            .iter()
            .zip(&a)
            .filter_map(|(p, x)| p.map(|i| (i, x)))
            .collect();
        for (i, y) in b.iter().enumerate() {
            let (action, fields) = match old.get(&i) {
                None => (Happened::Added, json!([])),
                Some(x) if x.value == y.value => continue,
                Some(x) => (
                    Happened::Changed,
                    audit::diff(Some(inner(&x.value)), Some(inner(&y.value))),
                ),
            };
            out.push(ConfigChange {
                part,
                name: y.name.clone(),
                action,
                fields,
            });
        }
        for (x, _) in a.iter().zip(&pairs).filter(|(_, p)| p.is_none()) {
            out.push(ConfigChange {
                part,
                name: x.name.clone(),
                action: Happened::Removed,
                fields: json!([]),
            });
        }
        if part == Part::Rule {
            for set in after.doc.rules.keys() {
                let places: Vec<usize> = a
                    .iter()
                    .zip(&pairs)
                    .filter(|(x, _)| x.value["set"] == json!(set))
                    .filter_map(|(_, p)| *p)
                    .collect();
                if !places.is_sorted() {
                    out.push(ConfigChange {
                        part: Part::RuleSet,
                        name: title(set).to_owned(),
                        action: Happened::Changed,
                        fields: json!([]),
                    });
                }
            }
        }
    }
    out
}

/// A rule without its set.
fn inner(v: &Value) -> &Value {
    v.get("rule").unwrap_or(v)
}
