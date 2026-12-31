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
use sentinel_profiles::format::Limits;
use sentinel_store::audit::{self, Actor, Change, ChangeAction, Origin};
use sentinel_store::rules::{self, Rule, RuleCondition, RuleFields};
use sentinel_store::{
    Store, StoreError, folders, host_groups as group_store, hosts, interfaces, services, snmp_devices,
    tags as tag_store,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sqlx::{Connection as _, PgConnection};
use utoipa::ToSchema;

use crate::access::Scope;
use crate::agents::checks;
use crate::devices;
use crate::folders::resolve::{self, INHERITED, Source};
use crate::folders::{EffectiveSetting, FolderError};
use crate::host_groups::{Catalog, ConditionInput, ConditionView, HostFacts, HostGroupError, HostGroups};
use crate::services::ServiceKind;

/// Most conditions in one rule.
pub const MAX_CONDITIONS: usize = 50;
/// What the settings with levels begin with; the metric follows.
const LEVELS: &str = "levels.";
/// Most rules in one set.
pub const MAX_RULES: usize = 500;
/// Longest name pattern.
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
    /// Its settings are used check by check, so its rules can be for some
    /// checks of a host only.
    pub checks: bool,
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
        checks: true,
        settings: &[
            "check.interval_seconds",
            "check.retry_interval_seconds",
            "check.max_attempts",
        ],
    },
    RuleSetDef {
        key: "thresholds.device",
        title: "Processor, memory, storage and sensors",
        topic: "Thresholds",
        mode: Mode::Merge,
        checks: true,
        settings: &[
            "levels.cpu_pct",
            "levels.memory_pct",
            "levels.storage_pct",
            "levels.storage_inodes_pct",
            "levels.swap_pct",
            "levels.clock_difference",
            "levels.temperature",
            "levels.humidity",
            "levels.fan_speed",
            "levels.power",
        ],
    },
    RuleSetDef {
        key: "thresholds.ups",
        title: "UPSes: battery and load",
        topic: "Thresholds",
        mode: Mode::Merge,
        checks: true,
        settings: &[
            "levels.battery_charge",
            "levels.battery_minutes",
            "levels.ups_load",
        ],
    },
    RuleSetDef {
        key: "thresholds.printer",
        title: "Printers: toner and other supplies",
        topic: "Thresholds",
        mode: Mode::Merge,
        checks: true,
        settings: &["levels.supply_pct"],
    },
    RuleSetDef {
        key: "thresholds.port",
        title: "Ports: traffic, errors and discards",
        topic: "Thresholds",
        mode: Mode::Merge,
        checks: true,
        settings: &[
            "levels.port_used",
            "levels.port_errors",
            "levels.port_damaged",
            "levels.port_discards",
            "levels.port_dropped",
        ],
    },
    RuleSetDef {
        key: "checking.ports",
        title: "Ports that are watched",
        topic: "Checking",
        mode: Mode::Merge,
        checks: false,
        settings: &["ports.watch"],
    },
    RuleSetDef {
        key: "checking.sites",
        title: "Servers that run at another site",
        topic: "Checking",
        mode: Mode::Merge,
        checks: false,
        settings: &[crate::moved::TELL],
    },
    RuleSetDef {
        key: "checking.agent",
        title: "Agent reporting",
        topic: "Checking",
        mode: Mode::Merge,
        checks: false,
        settings: &["agent.report_interval_seconds"],
    },
    RuleSetDef {
        key: "general.time_zone",
        title: "Time zone",
        topic: "General",
        mode: Mode::Merge,
        checks: false,
        settings: &["time_zone"],
    },
    RuleSetDef {
        key: "access.web_link",
        title: "Device web page",
        topic: "Access",
        mode: Mode::Merge,
        checks: false,
        settings: &["web.link"],
    },
    RuleSetDef {
        key: "general.runbook",
        title: "Runbook",
        topic: "General",
        mode: Mode::Merge,
        checks: false,
        settings: &["help.runbook"],
    },
    RuleSetDef {
        key: "access.snmp",
        title: "SNMP",
        topic: "Access",
        mode: Mode::Merge,
        checks: false,
        settings: &["snmp.credentials", "snmp.port"],
    },
    RuleSetDef {
        key: "access.ssh",
        title: "SSH",
        topic: "Access",
        mode: Mode::Merge,
        checks: false,
        settings: &["ssh.credentials", "ssh.port", "ssh.old_encryption"],
    },
    RuleSetDef {
        key: "access.config",
        title: "Configuration backup",
        topic: "Access",
        mode: Mode::Merge,
        checks: false,
        settings: &["config.backup", "config.system"],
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
    /// Regular expression on the name of a check (any case).
    #[serde(default)]
    pub check_name: Option<String>,
    /// Only checks of these kinds; all when empty.
    #[serde(default)]
    pub check_types: Vec<String>,
    /// Only checks of ports that are for one of these.
    #[serde(default)]
    pub port_roles: Vec<String>,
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
    /// Regular expression on the name of a check (any case): only for those.
    pub check_name: Option<String>,
    /// Only for checks of these kinds; for all when empty.
    pub check_types: Vec<String>,
    /// Only for checks of ports that are for one of these; for all when
    /// empty.
    pub port_roles: Vec<String>,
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
    /// Its rules can be for some checks of a host only (`check_name`,
    /// `check_types`, `port_roles`).
    pub checks: bool,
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

/// One of a host's checks, as rules see it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Check<'a> {
    /// Its name.
    pub name: &'a str,
    /// Its kind, as stored: `icmp`, `http`, `snmp` ...
    pub kind: &'a str,
    /// What its port is for, when it is about a port.
    pub port_role: Option<&'a str>,
}

/// Compiles a name pattern: any case, bounded size (the regex crate
/// runs in linear time, so a pattern cannot hang the server).
fn compile(pattern: &str) -> Result<Regex, String> {
    RegexBuilder::new(pattern)
        .case_insensitive(true)
        .size_limit(1 << 20)
        .dfa_size_limit(1 << 20)
        .build()
        .map_err(|_| "The name pattern is not a valid regular expression.".to_owned())
}

/// A rule ready to match.
struct Compiled {
    rule: Rule,
    name: Option<Regex>,
    check: Option<Regex>,
}

impl Compiled {
    fn new(rule: Rule) -> Self {
        // Stored patterns were checked on write; one that no longer
        // compiles matches nothing rather than everything.
        let re = |p: &Option<String>| p.as_deref().map(|p| compile(p).unwrap_or_else(|_| never()));
        Self {
            name: re(&rule.host_name),
            check: re(&rule.check_name),
            rule,
        }
    }

    /// It is for some checks only.
    fn by_check(&self) -> bool {
        self.check.is_some() || !self.rule.check_types.is_empty() || !self.rule.port_roles.is_empty()
    }
}

/// Why a rule does not match a check, or `None` when it does. Without a
/// check it is about the host itself.
fn miss_check(c: &Compiled, check: Option<Check<'_>>) -> Option<&'static str> {
    if !c.by_check() {
        return None;
    }
    let Some(check) = check else {
        return Some("Only for some checks");
    };
    if !c.rule.check_types.is_empty() && !c.rule.check_types.iter().any(|k| k == check.kind) {
        return Some("Another type of check");
    }
    let roles = &c.rule.port_roles;
    if !roles.is_empty() && !check.port_role.is_some_and(|r| roles.iter().any(|x| x == r)) {
        return Some(if check.port_role.is_some() {
            "The port is for something else"
        } else {
            "Only for ports"
        });
    }
    let named = c.check.as_ref().is_none_or(|re| {
        // Also as it was called before people wrote something on the port.
        re.is_match(check.name) || re.is_match(devices::bare_port_name(check.name))
    });
    (!named).then_some("Check name does not match")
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
            .map(Compiled::new)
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

    /// Every host.
    pub(crate) fn hosts(&self) -> impl Iterator<Item = i64> + '_ {
        self.facts.keys().copied()
    }

    /// How many hosts a rule matches.
    pub(crate) fn matched(&self, rule: i64) -> usize {
        let Some(c) = self.rules.iter().find(|c| c.rule.id == rule) else {
            return 0;
        };
        self.facts
            .values()
            .filter(|f| miss(c, f, &self.names).is_none())
            .count()
    }

    /// What matchers see of a host.
    pub(crate) fn facts(&self, host: i64) -> Option<&HostFacts> {
        self.facts.get(&host)
    }

    fn set_rules<'a>(&'a self, set: &'a str) -> impl Iterator<Item = &'a Compiled> + 'a {
        self.rules.iter().filter(move |c| c.rule.rule_set == set)
    }

    /// Whether a rule that applies now is for some checks only, so that it
    /// matters which kind a check is.
    pub fn by_check(&self) -> bool {
        self.rules
            .iter()
            .any(|c| c.by_check() && c.rule.enabled && !c.rule.expired)
    }

    /// The settings that some checks may get other than their host.
    pub fn check_keys(&self) -> impl Iterator<Item = &String> {
        let rules = self.rules.iter().filter(|c| c.by_check());
        rules
            .filter_map(|c| c.rule.settings.as_object())
            .flat_map(Map::keys)
    }

    /// The shortest interval that any check here has.
    pub fn shortest_interval(&self) -> Option<u64> {
        let key = "check.interval_seconds";
        let hosts = self.hosts().filter_map(|h| self.value(h, key)?.as_u64());
        let rules = self.rules.iter().filter(|c| c.by_check());
        hosts
            .chain(rules.filter_map(|c| c.rule.settings.get(key)?.as_u64()))
            .min()
    }

    /// For one set and host, or one of its checks: each rule's outcome and
    /// what it gives.
    fn check_set(
        &self,
        def: &RuleSetDef,
        host: &HostFacts,
        check: Option<Check<'_>>,
    ) -> Vec<(RuleCheck, Vec<(String, Value)>)> {
        let mut taken: Vec<String> = Vec::new();
        let mut done = false;
        self.set_rules(def.key)
            .map(|c| {
                let reason = miss(c, host, &self.names).or_else(|| miss_check(c, check).map(str::to_owned));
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

    /// The rule layer for a host or a check: setting key to (rule id, value).
    fn rule_layer(&self, host: &HostFacts, check: Option<Check<'_>>) -> HashMap<String, (i64, Value)> {
        let mut out = HashMap::new();
        for def in RULE_SETS {
            for (check, gives) in self.check_set(def, host, check) {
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
        self.settings_of(host, None)
    }

    /// The same for one of its checks.
    fn settings_of(&self, host: i64, check: Option<Check<'_>>) -> Option<Vec<EffectiveSetting>> {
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
        let rules = self.rule_layer(facts, check);
        Some(crate::folders::effective(&chain, &own, &rules, None))
    }

    /// One setting's value for a host.
    pub fn value(&self, host: i64, key: &str) -> Option<Value> {
        self.value_of(host, None, key)
    }

    /// One setting's value for a check, or for the host itself. The same as
    /// in [`Self::settings`], without working out the others.
    pub fn value_of(&self, host: i64, check: Option<Check<'_>>, key: &str) -> Option<Value> {
        let inherited = INHERITED.iter().find(|d| d.key == key)?;
        self.set_for(host, check, key)
            .or_else(|| {
                let by = resolve::silenced_by(key)?;
                self.set_for(host, check, &by).map(|_| resolve::never())
            })
            .or_else(|| self.facts.get(&host).map(|_| (inherited.default)()))
    }

    /// What someone set for it on the host, in a rule or on a folder.
    fn set_for(&self, host: i64, check: Option<Check<'_>>, key: &str) -> Option<Value> {
        let facts = self.facts.get(&host)?;
        let of = |all: &HashMap<i64, Vec<(String, Value)>>, id: i64| {
            let own = all.get(&id)?.iter().find(|(k, _)| k == key)?;
            Some(own.1.clone())
        };
        let ruled = || {
            let def = RULE_SETS.iter().find(|s| s.settings.contains(&key))?;
            let mut matching = self
                .set_rules(def.key)
                .filter(|c| miss_check(c, check).is_none() && miss(c, facts, &self.names).is_none());
            match def.mode {
                Mode::Merge => matching.find_map(|c| c.rule.settings.get(key)),
                Mode::FirstMatch => matching.next()?.rule.settings.get(key),
            }
            .cloned()
        };
        of(&self.host_settings, host)
            .or_else(ruled)
            .or_else(|| facts.folders.iter().find_map(|f| of(&self.folder_settings, *f)))
    }

    /// From when on a metric is a problem for a check, when that is set
    /// somewhere. If not, its device's profile says.
    pub fn levels(&self, host: i64, check: Check<'_>, metric: &str) -> Option<Limits> {
        let value = self.value_of(host, Some(check), &levels_key(metric))?;
        // `null` is no levels, and `Limits` would not take it.
        serde_json::from_value(value).ok()
    }

    /// Rule explain for a host: every set, every rule. For a check: those
    /// about checks.
    pub fn explain(&self, host: i64, check: Option<Check<'_>>) -> Option<Vec<RuleSetExplain>> {
        let facts = self.facts.get(&host)?;
        let all = self.settings_of(host, check)?;
        Some(
            RULE_SETS
                .iter()
                .filter(|def| check.is_none() || def.checks)
                .map(|def| RuleSetExplain {
                    rule_set: def.key.to_owned(),
                    title: def.title.to_owned(),
                    rules: self
                        .check_set(def, facts, check)
                        .into_iter()
                        .map(|(c, _)| c)
                        .collect(),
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

/// The setting that has the levels of a metric.
pub(crate) fn levels_key(metric: &str) -> String {
    format!("{LEVELS}{metric}")
}

/// Whether a setting says anything about a check: levels are for those that
/// watch their metric.
pub(crate) fn is_for(key: &str, params: &Value) -> bool {
    key.strip_prefix(LEVELS)
        .is_none_or(|metric| devices::metrics(params).contains(&metric))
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
                checks: d.checks,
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

    /// Rule explain for a host in your scope, or for one of its checks.
    pub async fn explain(
        &self,
        scope: &Scope,
        host: i64,
        service: Option<i64>,
    ) -> Result<Vec<RuleSetExplain>, RuleError> {
        let mut conn = self.store.pool().acquire().await?;
        let h = hosts::get(&mut conn, host, false)
            .await?
            .filter(|h| scope.sees_folder(h.folder_id))
            .ok_or(RuleError::NotFound("The host"))?;
        let eval = Evaluator::load(&mut conn).await?;
        let gone = RuleError::NotFound("The host");
        let Some(service) = service else {
            return eval.explain(h.id, None).ok_or(gone);
        };
        let service = services::get(&mut conn, service, false)
            .await?
            .filter(|s| s.host_id == h.id)
            .ok_or(RuleError::NotFound("The check"))?;
        let port = match devices::port_id(&service.params) {
            Some(id) => interfaces::list(&mut conn, h.id)
                .await?
                .into_iter()
                .find(|p| p.id == id),
            None => None,
        };
        let check = Check {
            name: &service.name,
            kind: &service.kind,
            port_role: port.as_ref().map(|p| p.role.as_str()),
        };
        let mut sets = eval.explain(h.id, Some(check)).ok_or(gone)?;
        for set in &mut sets {
            set.settings.retain(|s| is_for(&s.key, &service.params));
            for s in &mut set.settings {
                if !s.key.starts_with(LEVELS) {
                    continue;
                }
                let metric = s.key.strip_prefix(LEVELS).unwrap_or_default().to_owned();
                if let Some(own) = devices::own(&service.params, &metric) {
                    s.value = own.clone();
                    s.source = Source::Check;
                } else if s.source == Source::Global {
                    let profile = if service.kind == checks::KIND {
                        checks::profile(&mut conn, h.id).await?
                    } else {
                        snmp_devices::get(&mut conn, h.id).await?.and_then(|d| d.profile)
                    };
                    if let Some((profile, limits)) = devices::profile_levels(profile.as_deref(), &metric) {
                        s.value = json!(limits);
                        s.source = Source::Profile { profile };
                    }
                }
            }
        }
        sets.retain(|s| !s.settings.is_empty());
        Ok(sets)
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
    check_name: Option<String>,
    check_types: Vec<String>,
    port_roles: Vec<String>,
    settings: Value,
    enabled: bool,
    expires_at: Option<String>,
    note: String,
}

impl Checked {
    fn fields(&self) -> RuleFields<'_> {
        RuleFields {
            host_name: self.host_name.as_deref(),
            check_name: self.check_name.as_deref(),
            check_types: &self.check_types,
            port_roles: &self.port_roles,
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
    let host_name = pattern("host_name", input.host_name.as_deref())?;
    let check_name = pattern("check_name", input.check_name.as_deref())?;
    let mut check_types: Vec<String> = Vec::new();
    for word in &input.check_types {
        if ServiceKind::parse(word).is_none() {
            return Err(invalid(
                "check_types",
                format!("There is no check of the type \"{word}\"."),
            ));
        }
        if !check_types.contains(word) {
            check_types.push(word.clone());
        }
    }
    let port_roles = json!(input.port_roles);
    let Some(port_roles) = resolve::port_roles(&port_roles) else {
        return Err(invalid(
            "port_roles",
            format!("A port is for one of: {}.", resolve::PORT_ROLES.join(", ")),
        ));
    };
    if !def.checks && (check_name.is_some() || !check_types.is_empty() || !port_roles.is_empty()) {
        let field = match (&check_name, check_types.is_empty()) {
            (Some(_), _) => "check_name",
            (None, false) => "check_types",
            (None, true) => "port_roles",
        };
        let why = format!("{} is for whole hosts, not for single checks.", def.title);
        return Err(invalid(field, why));
    }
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
        check_name,
        check_types,
        port_roles: port_roles.into_iter().map(str::to_owned).collect(),
        settings: Value::Object(settings),
        enabled: input.enabled,
        expires_at,
        note,
    })
}

/// A name pattern as typed; none when empty.
fn pattern(field: &'static str, typed: Option<&str>) -> Result<Option<String>, RuleError> {
    match typed.map(str::trim) {
        None | Some("") => Ok(None),
        Some(p) if p.chars().count() > MAX_PATTERN || p.chars().any(char::is_control) => {
            Err(invalid(field, "Use at most 200 characters."))
        }
        Some(p) => {
            compile(p).map_err(|m| invalid(field, m))?;
            Ok(Some(p.to_owned()))
        }
    }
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
        check_name: rule.check_name.clone(),
        check_types: rule.check_types.clone(),
        port_roles: rule.port_roles.clone(),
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
        "check_name": r.check_name,
        "check_types": r.check_types,
        "port_roles": r.port_roles,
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
        Compiled::new(Rule {
            id,
            rule_set: "s".to_owned(),
            position: i32::try_from(id).unwrap_or(0),
            host_name: host_name.map(str::to_owned),
            check_name: None,
            check_types: Vec::new(),
            port_roles: Vec::new(),
            settings,
            enabled: true,
            expires_at: None,
            expired: false,
            note: String::new(),
            conditions,
        })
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
            checks: false,
            settings: &["a", "b"],
        };
        let e = eval(vec![
            rule(0, json!({"a": 1}), vec![RuleCondition::HostGroup(8)], None),
            rule(1, json!({"a": 2}), vec![], None),
            rule(2, json!({"a": 3, "b": 4}), vec![], None),
        ]);
        let out = e.check_set(&def, &host(), None);
        assert!(!out[0].0.matched);
        assert_eq!(out[1].0.gives, ["a"]);
        assert_eq!(out[2].0.gives, ["b"]);
        assert_eq!(out[2].1, [("b".to_owned(), json!(4))]);

        let first = RuleSetDef {
            mode: Mode::FirstMatch,
            ..def
        };
        let out = e.check_set(&first, &host(), None);
        assert_eq!(out[1].0.gives, ["a"]);
        assert!(out[2].0.matched && out[2].0.gives.is_empty());
    }

    #[test]
    fn some_ports_only() {
        let mut c = rule(
            0,
            json!({"levels.port_used": {"high": {"warning": 50}}}),
            vec![],
            None,
        );
        c.rule.rule_set = "thresholds.port".to_owned();
        c.rule.port_roles = vec!["wan".to_owned()];
        let mut e = eval(vec![Compiled::new(c.rule)]);
        e.facts.insert(1, host());
        let of = |port_role| {
            let check = Check {
                name: "Interface 1",
                kind: "snmp",
                port_role,
            };
            e.levels(1, check, "port_used").and_then(|l| l.high?.warning)
        };
        assert_eq!(of(Some("wan")), Some(50.0));
        assert_eq!(of(Some("uplink")), Some(80.0));
        assert_eq!(of(None), Some(80.0));
    }

    /// Levels of errors and discards that someone set win over the defaults
    /// for a whole hour.
    #[test]
    fn a_rule_about_discards_is_the_last_word() {
        let with = |settings: Value| {
            let mut c = rule(0, settings, vec![], None);
            c.rule.rule_set = "thresholds.port".to_owned();
            c.rule.port_roles = vec!["uplink".to_owned()];
            let mut e = eval(vec![Compiled::new(c.rule)]);
            e.facts.insert(1, host());
            move |port_role, metric: &str| {
                let check = Check {
                    name: "Interface 1",
                    kind: "snmp",
                    port_role: Some(port_role),
                };
                let warns = e.levels(1, check, metric).and_then(|l| l.high?.warning);
                let all = e.settings_of(1, Some(check)).expect("the host is known");
                let shown = all.into_iter().find(|s| s.key == levels_key(metric));
                assert_eq!(shown.and_then(|s| s.value["high"]["warning"].as_f64()), warns);
                warns
            }
        };
        let own = json!({"high": {"warning": 10}, "for_minutes": 30});
        let of = with(json!({"levels.port_discards": own}));
        assert_eq!(of("uplink", "port_dropped"), None);
        assert_eq!(of("uplink", "port_damaged"), Some(0.1));
        assert_eq!(of("wan", "port_dropped"), Some(0.1));
        let of = with(json!({"levels.port_discards": own, "levels.port_dropped": {"high": {"warning": 2}}}));
        assert_eq!(of("uplink", "port_dropped"), Some(2.0));
    }

    #[test]
    fn some_checks_only() {
        let for_checks = |name: Option<&str>, kinds: &[&str], minutes: i64| {
            let mut c = rule(0, json!({"check.interval_seconds": minutes * 60}), vec![], None);
            c.rule.rule_set = "checking.intervals".to_owned();
            c.rule.check_name = name.map(str::to_owned);
            c.rule.check_types = kinds.iter().map(|k| (*k).to_owned()).collect();
            Compiled::new(c.rule)
        };
        let mut e = eval(vec![
            for_checks(Some("^shop"), &["http"], 2),
            for_checks(None, &["http", "tls"], 3),
            for_checks(Some("CPU"), &[], 4),
        ]);
        e.facts.insert(1, host());
        e.folder_settings
            .insert(2, vec![("check.interval_seconds".to_owned(), json!(300))]);
        let of = |name, kind| {
            let check = Some(Check {
                name,
                kind,
                port_role: None,
            });
            let key = "check.interval_seconds";
            let one = e.value_of(1, check, key);
            // Both ways to find a value agree.
            let all = e.settings_of(1, check).unwrap_or_default();
            assert_eq!(one, all.into_iter().find(|s| s.key == key).map(|s| s.value));
            one.and_then(|v| v.as_i64())
        };
        assert_eq!(of("Shop front", "http"), Some(120));
        assert_eq!(of("Shop front", "tls"), Some(180));
        assert_eq!(of("cpu 2", "snmp"), Some(240));
        assert_eq!(of("Ping", "icmp"), Some(300), "from the folder");
        assert_eq!(e.value(1, "check.interval_seconds"), Some(json!(300)), "the host");
        assert_eq!(e.shortest_interval(), Some(120));
        assert!(e.by_check());
        let why: Vec<_> = e.explain(1, None).unwrap_or_default()[0]
            .rules
            .iter()
            .map(|r| r.reason.clone())
            .collect();
        assert_eq!(why, vec![Some("Only for some checks".to_owned()); 3]);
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
