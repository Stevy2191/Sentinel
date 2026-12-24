//! Rules, "Thresholds and settings" (task C5). A rule gives settings to the
//! hosts it matches, so one change reaches many hosts. Rules live in rule
//! sets, one per topic; a set lists the settings its rules may give. A
//! setting resolves as **host override > rule > folder (nearest first) >
//! profile default > global default** (see `folders::resolve`); among rules
//! the first matching one in the set's order wins, per setting ("merge") or
//! for the whole rule ("first match"). Conditions match like host groups'
//! (same thing ORed, different things ANDed), plus host groups and a host
//! name pattern; a rule with no conditions matches every host. Disabled and
//! expired rules never match. Developer notes: `v2/docs/dev/rules.md`;
//! user-facing: `v2/help/thresholds-and-settings.md`.

use std::collections::{BTreeMap, HashMap};

use regex::{Regex, RegexBuilder};
use sentinel_store::audit::{self, Actor, Change, ChangeAction, Origin};
use sentinel_store::rules::{self, Rule, RuleCondition, RuleFields};
use sentinel_store::{Store, StoreError, folders, host_groups as group_store, hosts, tags as tag_store};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sqlx::{Connection as _, PgConnection};
use utoipa::ToSchema;

use crate::access::Scope;
use crate::folders::resolve::INHERITED;
use crate::folders::{EffectiveSetting, FolderError};
use crate::host_groups::{Catalog, ConditionInput, ConditionView, HostFacts, HostGroupError, HostGroups};

/// Most conditions in one rule.
pub const MAX_CONDITIONS: usize = 50;
/// Most rules in one set.
pub const MAX_RULES: usize = 500;
/// Longest host name pattern.
pub const MAX_PATTERN: usize = 200;

/// How a rule set combines matching rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// For each setting, the first matching rule that sets it.
    Merge,
    /// Only the first matching rule counts, with all its settings.
    FirstMatch,
}

/// A rule set: one topic and the settings its rules may give.
#[derive(Debug)]
pub struct RuleSetDef {
    /// Key, dotted lower snake case.
    pub key: &'static str,
    /// Title on the page.
    pub title: &'static str,
    /// Heading it is listed under.
    pub topic: &'static str,
    /// How matching rules combine.
    pub mode: Mode,
    /// Setting keys (from `folders::resolve::INHERITED`).
    pub settings: &'static [&'static str],
}

/// Every rule set. Each inherited setting is in exactly one set (a test
/// checks). Thresholds sets arrive with the checks they belong to. Keep in
/// step with `v2/help/thresholds-and-settings.md`.
pub static RULE_SETS: &[RuleSetDef] = &[
    RuleSetDef {
        key: "checking.intervals",
        title: "Intervals and attempts",
        topic: "Checking",
        mode: Mode::Merge,
        settings: &[
            "check.interval_seconds",
            "check.retry_interval_seconds",
            "check.max_attempts",
        ],
    },
    RuleSetDef {
        key: "checking.agent",
        title: "Agent reporting",
        topic: "Checking",
        mode: Mode::Merge,
        settings: &["agent.report_interval_seconds"],
    },
    RuleSetDef {
        key: "general.time_zone",
        title: "Time zone",
        topic: "General",
        mode: Mode::Merge,
        settings: &["time_zone"],
    },
    RuleSetDef {
        key: "access.web_link",
        title: "Device web page",
        topic: "Access",
        mode: Mode::Merge,
        settings: &["web.link"],
    },
    RuleSetDef {
        key: "general.runbook",
        title: "Runbook",
        topic: "General",
        mode: Mode::Merge,
        settings: &["help.runbook"],
    },
    RuleSetDef {
        key: "access.snmp",
        title: "SNMP",
        topic: "Access",
        mode: Mode::Merge,
        settings: &["snmp.credentials", "snmp.port"],
    },
];

impl RuleSetDef {
    /// Finds a set by key.
    pub fn find(key: &str) -> Option<&'static RuleSetDef> {
        RULE_SETS.iter().find(|s| s.key == key)
    }
}

/// Why a rule change was refused. Messages are shown to people.
#[derive(Debug, thiserror::Error)]
pub enum RuleError {
    /// No such rule, set or host (or out of scope).
    #[error("{0} was not found.")]
    NotFound(&'static str),
    /// A field is wrong: (field, message).
    #[error("{1}")]
    Invalid(&'static str, String),
    /// Rules span sites, so people limited to some sites cannot change
    /// them.
    #[error("Your access is limited to some sites, so you cannot change rules.")]
    Scoped,
    /// Database failure.
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl From<sqlx::Error> for RuleError {
    fn from(e: sqlx::Error) -> Self {
        Self::Store(e.into())
    }
}

impl From<HostGroupError> for RuleError {
    fn from(e: HostGroupError) -> Self {
        match e {
            HostGroupError::Store(e) => Self::Store(e),
            HostGroupError::Invalid(f, m) => Self::Invalid(f, m),
            other => Self::Invalid("conditions", other.to_string()),
        }
    }
}

impl From<FolderError> for RuleError {
    fn from(e: FolderError) -> Self {
        match e {
            FolderError::Store(e) => Self::Store(e),
            other => Self::Invalid("settings", other.to_string()),
        }
    }
}

fn invalid(field: &'static str, msg: impl Into<String>) -> RuleError {
    RuleError::Invalid(field, msg.into())
}

/// A condition as given by a person.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RuleConditionInput {
    /// Hosts in this folder (and, unless `subfolders` is false, below it).
    Folder {
        /// Folder.
        folder_id: i64,
        /// Include subfolders (default true).
        #[serde(default = "yes")]
        subfolders: bool,
    },
    /// Hosts whose tag in the group is this choice.
    Tag {
        /// Tag group.
        group_id: i64,
        /// Choice (for Site, the site's folder id).
        choice_id: i64,
    },
    /// Hosts with this label; any value when `value` is left out.
    Label {
        /// Key.
        key: String,
        /// Value.
        #[serde(default)]
        value: Option<String>,
    },
    /// Hosts in this host group.
    HostGroup {
        /// Host group.
        host_group_id: i64,
    },
}

fn yes() -> bool {
    true
}

impl From<&RuleCondition> for RuleConditionInput {
    fn from(c: &RuleCondition) -> Self {
        match c {
            RuleCondition::HostGroup(g) => Self::HostGroup { host_group_id: *g },
            RuleCondition::Host(c) => match ConditionInput::from(c) {
                ConditionInput::Folder {
                    folder_id,
                    subfolders,
                } => Self::Folder {
                    folder_id,
                    subfolders,
                },
                ConditionInput::Tag { group_id, choice_id } => Self::Tag { group_id, choice_id },
                ConditionInput::Label { key, value } => Self::Label { key, value },
            },
        }
    }
}

/// A condition as the API shows it, with names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RuleConditionView {
    /// Hosts in a folder.
    Folder {
        /// Folder.
        folder_id: i64,
        /// Its path, when the folder is in your scope.
        folder: Option<String>,
        /// Include subfolders.
        subfolders: bool,
    },
    /// Hosts with a tag.
    Tag {
        /// Tag group.
        group_id: i64,
        /// Its name.
        group: String,
        /// Choice.
        choice_id: i64,
        /// Its name, when known and in your scope.
        choice: Option<String>,
    },
    /// Hosts with a label.
    Label {
        /// Key.
        key: String,
        /// Value; any when none.
        value: Option<String>,
    },
    /// Hosts in a host group.
    HostGroup {
        /// Host group.
        host_group_id: i64,
        /// Its name.
        host_group: String,
    },
}

impl From<ConditionView> for RuleConditionView {
    fn from(v: ConditionView) -> Self {
        match v {
            ConditionView::Folder {
                folder_id,
                folder,
                subfolders,
            } => Self::Folder {
                folder_id,
                folder,
                subfolders,
            },
            ConditionView::Tag {
                group_id,
                group,
                choice_id,
                choice,
            } => Self::Tag {
                group_id,
                group,
                choice_id,
                choice,
            },
            ConditionView::Label { key, value } => Self::Label { key, value },
        }
    }
}

/// A rule as given by a person.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RuleInput {
    /// Conditions (at most 50).
    pub conditions: Vec<RuleConditionInput>,
    /// Regular expression on the host name (any case).
    pub host_name: Option<String>,
    /// Setting key to value; keys from the rule set.
    pub settings: Map<String, Value>,
    /// Turned on.
    pub enabled: bool,
    /// When it stops applying (RFC 3339).
    pub expires_at: Option<String>,
    /// Why the rule exists.
    pub note: String,
}

/// A rule as the API shows it.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct RuleView {
    /// Id.
    pub id: i64,
    /// Rule set key.
    pub rule_set: String,
    /// Order in the set, from 0 (first wins).
    pub position: i32,
    /// Conditions, in the order given.
    pub conditions: Vec<RuleConditionView>,
    /// Regular expression on the host name (any case).
    pub host_name: Option<String>,
    /// Setting key to value.
    #[schema(value_type = Object)]
    pub settings: Value,
    /// Turned on.
    pub enabled: bool,
    /// When it stops applying (RFC 3339, UTC).
    pub expires_at: Option<String>,
    /// Past `expires_at`, so it no longer applies.
    pub expired: bool,
    /// Why the rule exists.
    pub note: String,
    /// Hosts in your scope it matches now (0 when off or expired).
    pub matches: usize,
}

/// A setting a rule set gives.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct RuleSetSetting {
    /// Setting key.
    pub key: String,
    /// The global default.
    #[schema(value_type = Object)]
    pub default: Value,
}

/// A rule set as the API shows it.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct RuleSetView {
    /// Key.
    pub key: String,
    /// Title.
    pub title: String,
    /// Heading it is listed under.
    pub topic: String,
    /// How matching rules combine.
    pub mode: Mode,
    /// The settings its rules may give.
    pub settings: Vec<RuleSetSetting>,
    /// How many rules it has.
    pub rules: usize,
}

/// How one rule fared for one host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct RuleCheck {
    /// Rule id.
    pub rule_id: i64,
    /// Its position.
    pub position: i32,
    /// It matches the host.
    pub matched: bool,
    /// Why not, when it does not ("Turned off", "Tag Role is not core", ...).
    pub reason: Option<String>,
    /// The settings it gives this host (empty when an earlier rule won them
    /// all, or it did not match).
    pub gives: Vec<String>,
}

/// Rule explain for one set on one host.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct RuleSetExplain {
    /// Rule set key.
    pub rule_set: String,
    /// Its title.
    pub title: String,
    /// Each rule, in order.
    pub rules: Vec<RuleCheck>,
    /// The resulting settings and where each came from.
    pub settings: Vec<EffectiveSetting>,
}

/// Compiles a host name pattern: any case, bounded size (the regex crate
/// runs in linear time, so a pattern cannot hang the server).
fn compile(pattern: &str) -> Result<Regex, String> {
    RegexBuilder::new(pattern)
        .case_insensitive(true)
        .size_limit(1 << 20)
        .dfa_size_limit(1 << 20)
        .build()
        .map_err(|_| "The host name pattern is not a valid regular expression.".to_owned())
}

/// A rule ready to match.
struct Compiled {
    rule: Rule,
    name: Option<Regex>,
}

/// Why a rule does not match a host, or `None` when it does.
fn miss(c: &Compiled, host: &HostFacts, names: &Names) -> Option<String> {
    if !c.rule.enabled {
        return Some("Turned off".to_owned());
    }
    if c.rule.expired {
        return Some("Expired".to_owned());
    }
    // Alternatives per thing, in the order first given.
    let mut things: Vec<(String, bool)> = Vec::new();
    for cond in &c.rule.conditions {
        let (thing, hit) = match cond {
            RuleCondition::Host(h) => crate::host_groups::hit(host, h),
            RuleCondition::HostGroup(g) => ("host_group".to_owned(), host.groups.contains(g)),
        };
        match things.iter_mut().find(|(t, _)| *t == thing) {
            Some((_, h)) => *h |= hit,
            None => things.push((thing, hit)),
        }
    }
    if let Some((thing, _)) = things.iter().find(|(_, hit)| !hit) {
        return Some(names.thing(thing));
    }
    if let Some(re) = &c.name
        && !re.is_match(&host.name)
    {
        return Some("Host name does not match".to_owned());
    }
    None
}

/// Names for explaining misses.
#[derive(Default)]
struct Names {
    tag_groups: HashMap<i64, String>,
}

impl Names {
    fn thing(&self, thing: &str) -> String {
        if thing == "folder" {
            "Not in the folders".to_owned()
        } else if thing == "host_group" {
            "Not in the host groups".to_owned()
        } else if let Some(id) = thing.strip_prefix("tag:").and_then(|i| i.parse::<i64>().ok()) {
            format!(
                "Tag {} does not match",
                self.tag_groups.get(&id).map_or("?", String::as_str)
            )
        } else {
            format!(
                "Label {} is missing or different",
                thing.strip_prefix("label:").unwrap_or(thing)
            )
        }
    }
}

/// Everything rule evaluation needs, read once: rules, every host's facts,
/// folder and host settings. Use one per request (or per scheduler reload).
pub struct Evaluator {
    rules: Vec<Compiled>,
    facts: HashMap<i64, HostFacts>,
    folder_names: HashMap<i64, String>,
    folder_settings: HashMap<i64, Vec<(String, Value)>>,
    host_settings: HashMap<i64, Vec<(String, Value)>>,
    names: Names,
}

impl Evaluator {
    /// Reads everything from the database.
    pub async fn load(conn: &mut PgConnection) -> Result<Self, StoreError> {
        let rules = rules::list(conn, None)
            .await?
            .into_iter()
            .map(|rule| {
                // Stored patterns were checked on write; one that no longer
                // compiles matches nothing rather than everything.
                let name = rule
                    .host_name
                    .as_deref()
                    .map(|p| compile(p).unwrap_or_else(|_| never()));
                Compiled { rule, name }
            })
            .collect();
        let facts = HostGroups::facts(conn).await.map_err(|e| match e {
            HostGroupError::Store(e) => e,
            other => sqlx::Error::Protocol(other.to_string()).into(),
        })?;
        let folder_names = folders::list(conn)
            .await?
            .into_iter()
            .map(|f| (f.id, f.name))
            .collect();
        let mut folder_settings: HashMap<i64, Vec<(String, Value)>> = HashMap::new();
        for (f, k, v) in folders::all_settings(conn).await? {
            folder_settings.entry(f).or_default().push((k, v));
        }
        let mut host_settings: HashMap<i64, Vec<(String, Value)>> = HashMap::new();
        for (h, k, v) in hosts::all_settings(conn).await? {
            host_settings.entry(h).or_default().push((k, v));
        }
        let names = Names {
            tag_groups: tag_store::groups(conn)
                .await?
                .into_iter()
                .map(|g| (g.id, g.name))
                .collect(),
        };
        Ok(Self {
            rules,
            facts,
            folder_names,
            folder_settings,
            host_settings,
            names,
        })
    }

    /// What matchers see of a host.
    /// Every host.
    pub(crate) fn hosts(&self) -> impl Iterator<Item = i64> + '_ {
        self.facts.keys().copied()
    }

    pub(crate) fn facts(&self, host: i64) -> Option<&HostFacts> {
        self.facts.get(&host)
    }

    fn set_rules<'a>(&'a self, set: &'a str) -> impl Iterator<Item = &'a Compiled> + 'a {
        self.rules.iter().filter(move |c| c.rule.rule_set == set)
    }

    /// For one set and host: each rule's outcome and what it gives.
    fn check_set(&self, def: &RuleSetDef, host: &HostFacts) -> Vec<(RuleCheck, Vec<(String, Value)>)> {
        let mut taken: Vec<String> = Vec::new();
        let mut done = false;
        self.set_rules(def.key)
            .map(|c| {
                let reason = miss(c, host, &self.names);
                let mut gives = Vec::new();
                if reason.is_none() && !done {
                    for key in def.settings {
                        if let Some(v) = c.rule.settings.get(*key)
                            && !taken.iter().any(|t| t == key)
                        {
                            taken.push((*key).to_owned());
                            gives.push(((*key).to_owned(), v.clone()));
                        }
                    }
                    done = def.mode == Mode::FirstMatch;
                }
                (
                    RuleCheck {
                        rule_id: c.rule.id,
                        position: c.rule.position,
                        matched: reason.is_none(),
                        reason,
                        gives: gives.iter().map(|(k, _)| k.clone()).collect(),
                    },
                    gives,
                )
            })
            .collect()
    }

    /// The rule layer for a host: setting key to (rule id, value).
    fn rule_layer(&self, host: &HostFacts) -> HashMap<String, (i64, Value)> {
        let mut out = HashMap::new();
        for def in RULE_SETS {
            for (check, gives) in self.check_set(def, host) {
                for (k, v) in gives {
                    out.insert(k, (check.rule_id, v));
                }
            }
        }
        out
    }

    /// Every inherited setting's value for a host and where it came from,
    /// or `None` for an unknown host.
    pub fn settings(&self, host: i64) -> Option<Vec<EffectiveSetting>> {
        let facts = self.facts.get(&host)?;
        let chain: Vec<folders::FolderSetting> = facts
            .folders
            .iter()
            .enumerate()
            .flat_map(|(depth, f)| {
                self.folder_settings
                    .get(f)
                    .into_iter()
                    .flatten()
                    .map(move |(k, v)| folders::FolderSetting {
                        folder_id: *f,
                        folder_name: self.folder_names.get(f).cloned().unwrap_or_default(),
                        depth: i32::try_from(depth).unwrap_or(i32::MAX),
                        key: k.clone(),
                        value: v.clone(),
                    })
            })
            .collect();
        let own = self.host_settings.get(&host).cloned().unwrap_or_default();
        let rules = self.rule_layer(facts);
        Some(crate::folders::effective(&chain, &own, &rules, None))
    }

    /// One setting's value for a host.
    pub fn value(&self, host: i64, key: &str) -> Option<Value> {
        self.settings(host)?
            .into_iter()
            .find(|s| s.key == key)
            .map(|s| s.value)
    }

    /// Rule explain for a host: every set, every rule.
    pub fn explain(&self, host: i64) -> Option<Vec<RuleSetExplain>> {
        let facts = self.facts.get(&host)?;
        let all = self.settings(host)?;
        Some(
            RULE_SETS
                .iter()
                .map(|def| RuleSetExplain {
                    rule_set: def.key.to_owned(),
                    title: def.title.to_owned(),
                    rules: self.check_set(def, facts).into_iter().map(|(c, _)| c).collect(),
                    settings: all
                        .iter()
                        .filter(|s| def.settings.contains(&s.key.as_str()))
                        .cloned()
                        .collect(),
                })
                .collect(),
        )
    }

    /// Hosts in scope a rule matches.
    fn matches(&self, scope: &Scope, rule: i64) -> usize {
        let Some(c) = self.rules.iter().find(|c| c.rule.id == rule) else {
            return 0;
        };
        self.facts
            .values()
            .filter(|f| f.folders.first().is_some_and(|id| scope.sees_folder(*id)))
            .filter(|f| miss(c, f, &self.names).is_none())
            .count()
    }
}

/// A pattern that matches nothing.
fn never() -> Regex {
    // `[^\s\S]` matches no character, so the pattern never matches.
    #[allow(clippy::unwrap_used)]
    Regex::new(r"[^\s\S]").unwrap()
}

/// The rules service.
#[derive(Debug, Clone)]
pub struct Rules {
    store: Store,
}

impl Rules {
    /// The service on this database.
    pub fn new(store: Store) -> Self {
        Self { store }
    }

    /// Every rule set, with its rule count.
    pub async fn sets(&self) -> Result<Vec<RuleSetView>, RuleError> {
        let mut conn = self.store.pool().acquire().await?;
        let all = rules::list(&mut conn, None).await?;
        Ok(RULE_SETS
            .iter()
            .map(|d| RuleSetView {
                key: d.key.to_owned(),
                title: d.title.to_owned(),
                topic: d.topic.to_owned(),
                mode: d.mode,
                settings: d
                    .settings
                    .iter()
                    .filter_map(|k| INHERITED.iter().find(|i| i.key == *k))
                    .map(|i| RuleSetSetting {
                        key: i.key.to_owned(),
                        default: (i.default)(),
                    })
                    .collect(),
                rules: all.iter().filter(|r| r.rule_set == d.key).count(),
            })
            .collect())
    }

    /// A set's rules, in order, with matches in your scope.
    pub async fn list(&self, scope: &Scope, set: &str) -> Result<Vec<RuleView>, RuleError> {
        let def = RuleSetDef::find(set).ok_or(RuleError::NotFound("The rule set"))?;
        let mut conn = self.store.pool().acquire().await?;
        let eval = Evaluator::load(&mut conn).await?;
        let catalog = Catalog::load(&mut conn).await?;
        let groups: HashMap<i64, String> = group_store::list(&mut conn)
            .await?
            .into_iter()
            .map(|g| (g.id, g.name))
            .collect();
        Ok(eval
            .set_rules(def.key)
            .map(|c| view(&c.rule, scope, &catalog, &groups, eval.matches(scope, c.rule.id)))
            .collect())
    }

    /// One rule.
    pub async fn get(&self, scope: &Scope, id: i64) -> Result<RuleView, RuleError> {
        let set = {
            let mut conn = self.store.pool().acquire().await?;
            rules::get(&mut conn, id)
                .await?
                .ok_or(RuleError::NotFound("The rule"))?
                .rule_set
        };
        self.list(scope, &set)
            .await?
            .into_iter()
            .find(|r| r.id == id)
            .ok_or(RuleError::NotFound("The rule"))
    }

    /// Adds a rule at the end of a set.
    pub async fn create(
        &self,
        scope: &Scope,
        set: &str,
        input: &RuleInput,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<RuleView, RuleError> {
        let mut conn = self.store.pool().acquire().await?;
        let done = self
            .create_in(&mut conn, scope, set, input, actor, origin)
            .await?;
        drop(conn);
        self.get(scope, done).await
    }

    /// [`Self::create`] on this connection, as part of its transaction if it has one.
    pub(crate) async fn create_in(
        &self,
        conn: &mut PgConnection,
        scope: &Scope,
        set: &str,
        input: &RuleInput,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<i64, RuleError> {
        unscoped(scope)?;
        let def = RuleSetDef::find(set).ok_or(RuleError::NotFound("The rule set"))?;
        let mut tx = conn.begin().await?;
        rules::lock(&mut tx).await?;
        if rules::list(&mut tx, Some(def.key)).await?.len() >= MAX_RULES {
            return Err(invalid("rule_set", "A rule set can have at most 500 rules."));
        }
        let checked = check(&mut tx, def, input).await?;
        let id = rules::insert(&mut tx, def.key, &checked.fields()).await?;
        let after = rules::get(&mut tx, id).await?.map(|r| stored(&r));
        record(&mut tx, actor, origin, id, ChangeAction::Create, None, after).await?;
        tx.commit().await?;
        Ok(id)
    }

    /// Changes a rule (its set and position stay).
    pub async fn update(
        &self,
        scope: &Scope,
        id: i64,
        input: &RuleInput,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<RuleView, RuleError> {
        let mut conn = self.store.pool().acquire().await?;
        let done = self.update_in(&mut conn, scope, id, input, actor, origin).await?;
        drop(conn);
        self.get(scope, done).await
    }

    /// [`Self::update`] on this connection, as part of its transaction if it has one.
    pub(crate) async fn update_in(
        &self,
        conn: &mut PgConnection,
        scope: &Scope,
        id: i64,
        input: &RuleInput,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<i64, RuleError> {
        unscoped(scope)?;
        let mut tx = conn.begin().await?;
        rules::lock(&mut tx).await?;
        let before = rules::get(&mut tx, id)
            .await?
            .ok_or(RuleError::NotFound("The rule"))?;
        let def = RuleSetDef::find(&before.rule_set).ok_or(RuleError::NotFound("The rule set"))?;
        let checked = check(&mut tx, def, input).await?;
        rules::update(&mut tx, id, &checked.fields()).await?;
        let after = rules::get(&mut tx, id).await?.map(|r| stored(&r));
        record(
            &mut tx,
            actor,
            origin,
            id,
            ChangeAction::Update,
            Some(stored(&before)),
            after,
        )
        .await?;
        tx.commit().await?;
        Ok(id)
    }

    /// Deletes a rule.
    pub async fn delete(
        &self,
        scope: &Scope,
        id: i64,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<(), RuleError> {
        let mut conn = self.store.pool().acquire().await?;
        self.delete_in(&mut conn, scope, id, actor, origin).await
    }

    /// [`Self::delete`] on this connection, as part of its transaction if it has one.
    pub(crate) async fn delete_in(
        &self,
        conn: &mut PgConnection,
        scope: &Scope,
        id: i64,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<(), RuleError> {
        unscoped(scope)?;
        let mut tx = conn.begin().await?;
        rules::lock(&mut tx).await?;
        let before = rules::get(&mut tx, id)
            .await?
            .ok_or(RuleError::NotFound("The rule"))?;
        rules::delete(&mut tx, id).await?;
        record(
            &mut tx,
            actor,
            origin,
            id,
            ChangeAction::Delete,
            Some(stored(&before)),
            None,
        )
        .await?;
        tx.commit().await?;
        Ok(())
    }

    /// Puts a set's rules in a new order; `ids` must be exactly its rules.
    pub async fn reorder(
        &self,
        scope: &Scope,
        set: &str,
        ids: &[i64],
        actor: &Actor,
        origin: &Origin,
    ) -> Result<Vec<RuleView>, RuleError> {
        let mut conn = self.store.pool().acquire().await?;
        let done = self.reorder_in(&mut conn, scope, set, ids, actor, origin).await?;
        drop(conn);
        self.list(scope, done).await
    }

    /// [`Self::reorder`] on this connection, as part of its transaction if it has one.
    pub(crate) async fn reorder_in(
        &self,
        conn: &mut PgConnection,
        scope: &Scope,
        set: &str,
        ids: &[i64],
        actor: &Actor,
        origin: &Origin,
    ) -> Result<&'static str, RuleError> {
        unscoped(scope)?;
        let def = RuleSetDef::find(set).ok_or(RuleError::NotFound("The rule set"))?;
        let mut tx = conn.begin().await?;
        rules::lock(&mut tx).await?;
        let current: Vec<i64> = rules::list(&mut tx, Some(def.key))
            .await?
            .into_iter()
            .map(|r| r.id)
            .collect();
        let mut a = current.clone();
        let mut b = ids.to_vec();
        a.sort_unstable();
        b.sort_unstable();
        if a != b {
            return Err(invalid("ids", "List every rule of the set exactly once."));
        }
        rules::reorder(&mut tx, def.key, ids).await?;
        audit::record_change(
            &mut tx,
            actor,
            origin,
            &Change {
                object_type: "rule_set",
                object_id: def.key,
                action: ChangeAction::Update,
                before: Some(json!({ "order": current })),
                after: Some(json!({ "order": ids })),
            },
        )
        .await?;
        tx.commit().await?;
        Ok(def.key)
    }

    /// Rule explain for a host in your scope.
    pub async fn explain(&self, scope: &Scope, host: i64) -> Result<Vec<RuleSetExplain>, RuleError> {
        let mut conn = self.store.pool().acquire().await?;
        let h = hosts::get(&mut conn, host, false)
            .await?
            .filter(|h| scope.sees_folder(h.folder_id))
            .ok_or(RuleError::NotFound("The host"))?;
        Evaluator::load(&mut conn)
            .await?
            .explain(h.id)
            .ok_or(RuleError::NotFound("The host"))
    }
}

fn unscoped(scope: &Scope) -> Result<(), RuleError> {
    match scope {
        Scope::All => Ok(()),
        Scope::Folders { .. } => Err(RuleError::Scoped),
    }
}

/// A rule after checks, ready to store.
struct Checked {
    conditions: Vec<RuleCondition>,
    host_name: Option<String>,
    settings: Value,
    enabled: bool,
    expires_at: Option<String>,
    note: String,
}

impl Checked {
    fn fields(&self) -> RuleFields<'_> {
        RuleFields {
            host_name: self.host_name.as_deref(),
            settings: &self.settings,
            enabled: self.enabled,
            expires_at: self.expires_at.as_deref(),
            note: &self.note,
            conditions: &self.conditions,
        }
    }
}

async fn check(conn: &mut PgConnection, def: &RuleSetDef, input: &RuleInput) -> Result<Checked, RuleError> {
    if input.conditions.len() > MAX_CONDITIONS {
        return Err(invalid("conditions", "A rule can have at most 50 conditions."));
    }
    let catalog = Catalog::load(conn).await?;
    let groups: Vec<i64> = group_store::list(conn).await?.into_iter().map(|g| g.id).collect();
    let mut conditions = Vec::new();
    for c in &input.conditions {
        let c = match c {
            RuleConditionInput::HostGroup { host_group_id } => {
                if !groups.contains(host_group_id) {
                    return Err(invalid(
                        "conditions",
                        "A host group in the conditions was not found.",
                    ));
                }
                RuleCondition::HostGroup(*host_group_id)
            }
            RuleConditionInput::Folder {
                folder_id,
                subfolders,
            } => RuleCondition::Host(catalog.check(&ConditionInput::Folder {
                folder_id: *folder_id,
                subfolders: *subfolders,
            })?),
            RuleConditionInput::Tag { group_id, choice_id } => {
                RuleCondition::Host(catalog.check(&ConditionInput::Tag {
                    group_id: *group_id,
                    choice_id: *choice_id,
                })?)
            }
            RuleConditionInput::Label { key, value } => {
                RuleCondition::Host(catalog.check(&ConditionInput::Label {
                    key: key.clone(),
                    value: value.clone(),
                })?)
            }
        };
        if !conditions.contains(&c) {
            conditions.push(c);
        }
    }
    let host_name = match input.host_name.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(p) if p.chars().count() > MAX_PATTERN || p.chars().any(char::is_control) => {
            return Err(invalid("host_name", "Use at most 200 characters."));
        }
        Some(p) => {
            compile(p).map_err(|m| invalid("host_name", m))?;
            Some(p.to_owned())
        }
    };
    if input.settings.is_empty() {
        return Err(invalid("settings", "Give at least one setting."));
    }
    let mut settings = Map::new();
    for (key, value) in &input.settings {
        if !def.settings.contains(&key.as_str()) {
            return Err(invalid(
                "settings",
                format!("\"{key}\" is not a setting of {}.", def.title),
            ));
        }
        let value = crate::folders::check_setting(conn, key, value)
            .await
            .map_err(|e| match e {
                FolderError::Invalid(_, m) => invalid("settings", format!("{key} {m}")),
                other => other.into(),
            })?;
        settings.insert(key.clone(), value);
    }
    let note = input.note.trim().to_owned();
    if note.chars().count() > 500 {
        return Err(invalid("note", "Use at most 500 characters."));
    }
    let expires_at = match input.expires_at.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(t) => {
            if t.len() > 40 || !rules::is_time(conn, t).await? {
                return Err(invalid(
                    "expires_at",
                    "Give a date and time such as 2027-01-31T17:00:00Z.",
                ));
            }
            Some(t.to_owned())
        }
    };
    Ok(Checked {
        conditions,
        host_name,
        settings: Value::Object(settings),
        enabled: input.enabled,
        expires_at,
        note,
    })
}

fn view(
    rule: &Rule,
    scope: &Scope,
    catalog: &Catalog,
    groups: &HashMap<i64, String>,
    matches: usize,
) -> RuleView {
    RuleView {
        id: rule.id,
        rule_set: rule.rule_set.clone(),
        position: rule.position,
        conditions: rule
            .conditions
            .iter()
            .map(|c| match c {
                RuleCondition::Host(h) => catalog.view(scope, h).into(),
                RuleCondition::HostGroup(g) => RuleConditionView::HostGroup {
                    host_group_id: *g,
                    host_group: groups.get(g).cloned().unwrap_or_default(),
                },
            })
            .collect(),
        host_name: rule.host_name.clone(),
        settings: rule.settings.clone(),
        enabled: rule.enabled,
        expires_at: rule.expires_at.clone(),
        expired: rule.expired,
        note: rule.note.clone(),
        matches,
    }
}

/// The audited form of a rule.
fn stored(r: &Rule) -> Value {
    json!({
        "rule_set": r.rule_set,
        "position": r.position,
        "conditions": r.conditions.iter().map(RuleConditionInput::from).collect::<Vec<_>>(),
        "host_name": r.host_name,
        "settings": r.settings,
        "enabled": r.enabled,
        "expires_at": r.expires_at,
        "note": r.note,
    })
}

async fn record(
    conn: &mut PgConnection,
    actor: &Actor,
    origin: &Origin,
    id: i64,
    action: ChangeAction,
    before: Option<Value>,
    after: Option<Value>,
) -> Result<(), RuleError> {
    audit::record_change(
        conn,
        actor,
        origin,
        &Change {
            object_type: "rule",
            object_id: &id.to_string(),
            action,
            before,
            after,
        },
    )
    .await?;
    Ok(())
}

/// "rule 2 in Intervals and attempts" for refusal messages (positions shown
/// from 1).
pub fn describe(uses: &[(String, i32)]) -> Option<String> {
    let (set, pos) = uses.first()?;
    let title = RuleSetDef::find(set).map_or(set.as_str(), |d| d.title);
    Some(format!("rule {} in {title}", pos + 1))
}

/// The `web.link` for every host (none when the setting is empty or the
/// host has no address to put in it).
pub fn web_links(eval: &Evaluator, hosts: &[(i64, Option<String>, Option<String>)]) -> BTreeMap<i64, String> {
    hosts
        .iter()
        .filter_map(|(id, address, dns)| {
            let template = eval.value(*id, "web.link")?;
            let link =
                crate::folders::resolve::web_link(template.as_str()?, address.as_deref(), dns.as_deref())?;
            Some((*id, link))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use sentinel_store::host_groups::Condition;

    #[test]
    fn every_inherited_setting_is_in_one_rule_set() {
        for def in INHERITED {
            let n = RULE_SETS.iter().filter(|s| s.settings.contains(&def.key)).count();
            assert_eq!(n, 1, "{}", def.key);
        }
        for set in RULE_SETS {
            for key in set.settings {
                assert!(INHERITED.iter().any(|d| d.key == *key), "{key}");
            }
        }
    }

    fn rule(id: i64, settings: Value, conditions: Vec<RuleCondition>, host_name: Option<&str>) -> Compiled {
        Compiled {
            rule: Rule {
                id,
                rule_set: "s".to_owned(),
                position: i32::try_from(id).unwrap_or(0),
                host_name: host_name.map(str::to_owned),
                settings,
                enabled: true,
                expires_at: None,
                expired: false,
                note: String::new(),
                conditions,
            },
            name: host_name.and_then(|p| compile(p).ok()),
        }
    }

    fn eval(rules: Vec<Compiled>) -> Evaluator {
        Evaluator {
            rules,
            facts: HashMap::new(),
            folder_names: HashMap::new(),
            folder_settings: HashMap::new(),
            host_settings: HashMap::new(),
            names: Names::default(),
        }
    }

    fn host() -> HostFacts {
        HostFacts {
            name: "core-sw-01".to_owned(),
            folders: vec![5, 2, 1],
            tags: HashMap::from([(10, 100)]),
            labels: HashMap::from([("rack".to_owned(), "a1".to_owned())]),
            groups: [7].into(),
        }
    }

    #[test]
    fn conditions_match_like_host_groups() {
        let names = Names::default();
        let tag = |c| {
            RuleCondition::Host(Condition::Tag {
                group_id: 10,
                choice_id: c,
            })
        };
        let folder = |f| {
            RuleCondition::Host(Condition::Folder {
                folder_id: f,
                subfolders: true,
            })
        };
        let h = host();
        assert_eq!(miss(&rule(1, json!({}), vec![], None), &h, &names), None);
        assert_eq!(
            miss(&rule(1, json!({}), vec![tag(100), tag(101)], None), &h, &names),
            None
        );
        assert!(miss(&rule(1, json!({}), vec![tag(101)], None), &h, &names).is_some());
        assert!(miss(&rule(1, json!({}), vec![tag(100), folder(9)], None), &h, &names).is_some());
        assert_eq!(miss(&rule(1, json!({}), vec![folder(2)], None), &h, &names), None);
        assert_eq!(
            miss(
                &rule(1, json!({}), vec![RuleCondition::HostGroup(7)], None),
                &h,
                &names
            ),
            None
        );
        assert!(
            miss(
                &rule(1, json!({}), vec![RuleCondition::HostGroup(8)], None),
                &h,
                &names
            )
            .is_some()
        );
        assert_eq!(
            miss(&rule(1, json!({}), vec![], Some("^CORE-")), &h, &names),
            None
        );
        assert_eq!(
            miss(&rule(1, json!({}), vec![], Some("^acc-")), &h, &names).as_deref(),
            Some("Host name does not match")
        );
        let mut off = rule(1, json!({}), vec![], None);
        off.rule.enabled = false;
        assert_eq!(miss(&off, &h, &names).as_deref(), Some("Turned off"));
        let mut old = rule(1, json!({}), vec![], None);
        old.rule.expired = true;
        assert_eq!(miss(&old, &h, &names).as_deref(), Some("Expired"));
    }

    #[test]
    fn merge_takes_each_setting_from_the_first_rule_that_sets_it() {
        let def = RuleSetDef {
            key: "s",
            title: "S",
            topic: "T",
            mode: Mode::Merge,
            settings: &["a", "b"],
        };
        let e = eval(vec![
            rule(0, json!({"a": 1}), vec![RuleCondition::HostGroup(8)], None),
            rule(1, json!({"a": 2}), vec![], None),
            rule(2, json!({"a": 3, "b": 4}), vec![], None),
        ]);
        let out = e.check_set(&def, &host());
        assert!(!out[0].0.matched);
        assert_eq!(out[1].0.gives, ["a"]);
        assert_eq!(out[2].0.gives, ["b"]);
        assert_eq!(out[2].1, [("b".to_owned(), json!(4))]);

        let first = RuleSetDef {
            mode: Mode::FirstMatch,
            ..def
        };
        let out = e.check_set(&first, &host());
        assert_eq!(out[1].0.gives, ["a"]);
        assert!(out[2].0.matched && out[2].0.gives.is_empty());
    }

    #[test]
    fn patterns_are_checked() {
        assert!(compile("^core-sw-[0-9]+$").is_ok());
        assert!(compile("(").is_err());
        assert!(compile("a{100000}{100000}").is_err(), "too big");
        assert!(!never().is_match(""));
        assert_eq!(
            describe(&[("checking.intervals".to_owned(), 1)]).as_deref(),
            Some("rule 2 in Intervals and attempts")
        );
    }
}
