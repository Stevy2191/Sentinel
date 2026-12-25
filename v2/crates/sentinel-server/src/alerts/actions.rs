//! Actions (phase 2, D4 and D5): which problems people hear of, who, when,
//! and what happens if nobody responds. Conditions, steps and recipients
//! are stored as a `kind` with its values, so new kinds need no migration;
//! a kind this version does not know is refused.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use sentinel_store::alerts::{self as store, ACTION_NAME_TAKEN, ActionFields};
use sentinel_store::audit::{self, Actor, Change, ChangeAction, Origin};
use sentinel_store::{Store, StoreError, folders, host_groups, hosts, time_periods, user_groups, users};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{Connection as _, PgConnection};
use utoipa::ToSchema;

use crate::devices;
use crate::host_groups::{Catalog, ConditionInput as TagInput, HostFacts};

/// Most conditions (they are named by letter) and most steps.
const MAX: usize = 26;
/// Most ids in one condition or step.
const MAX_IDS: usize = 500;
/// A year, in minutes.
const YEAR: u32 = 366 * 1_440;
/// The shortest time between two of the same message.
const MIN_REPEAT: u32 = 5;

/// What a condition asks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ConditionKind {
    /// The problem is at least this severe.
    Severity {
        /// `information`, `warning`, `average`, `high` or `disaster`.
        at_least: String,
    },
    /// The host is in one of these folders or sites, or below them.
    Folder {
        /// Folders.
        ids: Vec<i64>,
    },
    /// The host is in one of these host groups.
    HostGroup {
        /// Host groups.
        ids: Vec<i64>,
    },
    /// It is one of these hosts.
    Host {
        /// Hosts.
        ids: Vec<i64>,
    },
    /// The host has one of these choices of a tag group.
    Tag {
        /// Tag group.
        group_id: i64,
        /// Choices (for Site, the sites' folder ids).
        choice_ids: Vec<i64>,
    },
    /// It is about one of these services; `*` stands for anything.
    Service {
        /// Names, any case, such as `Ping` or `HTTP*`.
        names: Vec<String>,
    },
    /// Its name or what the check says contains this text (any case).
    Problem {
        /// Text.
        text: String,
    },
    /// It is now in this time period. While it is not, people are not told
    /// yet.
    TimePeriod {
        /// Time period.
        id: i64,
    },
}

/// One condition.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Condition {
    /// Turned around: it must not be so.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub not: bool,
    /// What it asks.
    #[serde(flatten)]
    pub is: ConditionKind,
}

/// Who gets a message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Recipient {
    /// Everyone with an account.
    Everyone,
    /// A user group.
    Group {
        /// User group.
        id: i64,
    },
    /// Whoever of a user group is on call. The whole group while on-call is
    /// turned off, nobody is on duty, or that person cannot be reached.
    OnCall {
        /// User group.
        id: i64,
    },
    /// One person.
    User {
        /// Account.
        id: i64,
    },
    /// A channel itself, such as a Teams channel or a webhook: one that
    /// says where its messages go. It hears of every host the action is
    /// about, whoever reads it. `channel_ids` does not matter.
    Channel {
        /// Channel.
        id: i64,
    },
}

/// Sends a message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Send {
    /// This long after people should first hear of the problem.
    #[serde(default)]
    pub after_minutes: u32,
    /// Who.
    pub to: Vec<Recipient>,
    /// Only over these channels; empty: over all of a person's media.
    #[serde(default)]
    pub channel_ids: Vec<i64>,
    /// Again after this long, at least 5 minutes; null: once.
    #[serde(default)]
    pub repeat_minutes: Option<u32>,
    /// How often again; null: until someone acknowledges the problem or it
    /// is over.
    #[serde(default)]
    pub repeat_times: Option<u32>,
    /// Also while the problem is acknowledged.
    #[serde(default)]
    pub when_acknowledged: bool,
}

impl Send {
    /// Whether it goes by this channel.
    pub(super) fn by(&self, channel: i64) -> bool {
        self.channel_ids.is_empty() || self.channel_ids.contains(&channel)
    }
}

/// Opens a ticket at the service desk, unless the problem has one. The
/// ticket hears of everything else by itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct OpenTicket {
    /// This long after people should first hear of the problem.
    #[serde(default)]
    pub after_minutes: u32,
    /// Also while the problem is acknowledged.
    #[serde(default = "yes")]
    pub when_acknowledged: bool,
}

/// What is done, and when.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Step {
    /// Sends a message.
    Send(Send),
    /// Opens a ticket.
    Ticket(OpenTicket),
}

impl Step {
    /// What it sends, if it does.
    pub fn send(&self) -> Option<&Send> {
        match self {
            Self::Send(s) => Some(s),
            Self::Ticket(_) => None,
        }
    }

    /// This long after people should first hear of the problem.
    pub fn after_minutes(&self) -> u32 {
        match self {
            Self::Send(s) => s.after_minutes,
            Self::Ticket(t) => t.after_minutes,
        }
    }

    /// Also while the problem is acknowledged.
    pub fn when_acknowledged(&self) -> bool {
        match self {
            Self::Send(s) => s.when_acknowledged,
            Self::Ticket(t) => t.when_acknowledged,
        }
    }
}

fn yes() -> bool {
    true
}
fn all() -> String {
    "all".to_owned()
}
fn standard_updates() -> Vec<String> {
    vec!["acknowledged".to_owned(), "worse".to_owned()]
}

/// What people set.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct ActionInput {
    /// Name (1 to 64 characters; unique, any case).
    pub name: String,
    /// It is in use.
    #[serde(default = "yes")]
    pub enabled: bool,
    /// Which problems; none: all of them. At most 26, called A, B, C...
    #[serde(default)]
    pub conditions: Vec<Condition>,
    /// `all`, `any`, or a formula such as `A and (B or not C)`.
    #[serde(default = "all")]
    pub combine: String,
    /// What is done and when, 1 to 26.
    pub steps: Vec<Step>,
    /// Tell those who were told when it is over.
    #[serde(default = "yes")]
    pub recovery: bool,
    /// What else they hear of: `acknowledged`, `worse` (a higher severity)
    /// and `comment`.
    #[serde(default = "standard_updates")]
    pub updates: Vec<String>,
}

/// An action.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct ActionView {
    /// Id.
    pub id: i64,
    /// It comes with Sentinel: it can be changed and turned off, not
    /// deleted.
    pub built_in: bool,
    /// Its settings.
    #[serde(flatten)]
    pub action: ActionInput,
    /// Problems it is at work on now.
    pub running: i64,
}

/// An action ready for use.
#[derive(Debug, Clone)]
pub(super) struct Ready {
    pub id: i64,
    pub active_since: i64,
    pub action: ActionInput,
}

/// Why a change was refused.
#[derive(Debug, thiserror::Error)]
pub enum ActionError {
    /// No such action.
    #[error("The action was not found.")]
    NotFound,
    /// Fields are wrong.
    #[error("Some fields need attention.")]
    Invalid(BTreeMap<String, String>),
    /// Another one has this name.
    #[error("Another action already has this name.")]
    NameTaken,
    /// It stays.
    #[error("This action comes with Sentinel. Turn it off instead.")]
    BuiltIn,
    /// Database failure.
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl From<sqlx::Error> for ActionError {
    fn from(e: sqlx::Error) -> Self {
        Self::Store(e.into())
    }
}

fn as_store(e: impl std::fmt::Display) -> StoreError {
    StoreError::Query(sqlx::Error::Protocol(e.to_string()))
}

/// What a problem is, for conditions.
#[derive(Debug, Clone, Copy)]
pub(super) struct Subject<'a> {
    pub host_id: i64,
    pub service: &'a str,
    pub trigger: &'a str,
    pub severity: &'a str,
    pub output: &'a str,
    /// Only needed where [`needs_facts`] says so.
    pub facts: Option<&'a HostFacts>,
    /// The time periods it is in now.
    pub periods: &'a BTreeSet<i64>,
}

/// 0 for information to 4 for disaster.
pub(crate) fn rank(severity: &str) -> Option<usize> {
    ["information", "warning", "average", "high", "disaster"]
        .iter()
        .position(|s| *s == severity)
}

/// Whether a text matches a pattern in which `*` stands for anything, any
/// case. Pure.
pub(crate) fn glob(pattern: &str, text: &str) -> bool {
    let (pattern, text) = (pattern.to_lowercase(), text.to_lowercase());
    let mut parts = pattern.split('*');
    let first = parts.next().unwrap_or_default();
    let Some(mut rest) = text.strip_prefix(first) else {
        return false;
    };
    let mut parts: Vec<&str> = parts.collect();
    let Some(last) = parts.pop() else {
        return rest.is_empty();
    };
    for p in parts {
        match rest.find(p) {
            Some(at) => rest = &rest[at + p.len()..],
            None => return false,
        }
    }
    rest.ends_with(last)
}

impl Condition {
    pub(super) fn holds(&self, s: &Subject<'_>) -> bool {
        let is = match &self.is {
            ConditionKind::Severity { at_least } => rank(s.severity) >= rank(at_least),
            ConditionKind::Folder { ids } => {
                s.facts.is_some_and(|f| f.folders.iter().any(|x| ids.contains(x)))
            }
            ConditionKind::HostGroup { ids } => {
                s.facts.is_some_and(|f| ids.iter().any(|x| f.groups.contains(x)))
            }
            ConditionKind::Host { ids } => ids.contains(&s.host_id),
            ConditionKind::Tag { group_id, choice_ids } => s
                .facts
                .and_then(|f| f.tags.get(group_id))
                .is_some_and(|c| choice_ids.contains(c)),
            ConditionKind::Service { names } => {
                let bare = devices::bare_port_name(s.service);
                names.iter().any(|n| glob(n, s.service) || glob(n, bare))
            }
            ConditionKind::Problem { text } => {
                let text = text.to_lowercase();
                [s.service, s.trigger, s.output]
                    .iter()
                    .any(|x| x.to_lowercase().contains(&text))
            }
            ConditionKind::TimePeriod { id } => s.periods.contains(id),
        };
        is != self.not
    }

    pub(super) fn needs_facts(&self) -> bool {
        matches!(
            self.is,
            ConditionKind::Folder { .. } | ConditionKind::HostGroup { .. } | ConditionKind::Tag { .. }
        )
    }
}

impl ActionInput {
    /// Whether it is about this problem.
    pub(super) fn matches(&self, s: &Subject<'_>) -> bool {
        let values: Vec<bool> = self.conditions.iter().map(|c| c.holds(s)).collect();
        match self.combine.as_str() {
            _ if values.is_empty() => true,
            "all" => values.iter().all(|v| *v),
            "any" => values.iter().any(|v| *v),
            // Checked when it was saved.
            f => formula(f, &values).unwrap_or(false),
        }
    }

    /// Whether [`Subject::facts`] matter.
    pub(super) fn needs_facts(&self) -> bool {
        self.conditions.iter().any(Condition::needs_facts)
    }
}

/// Works out `A and (B or not C)`. `and` binds stronger than `or`. Pure.
fn formula(text: &str, values: &[bool]) -> Result<bool, String> {
    let spaced = text.replace('(', " ( ").replace(')', " ) ");
    let tokens: Vec<String> = spaced.split_whitespace().map(str::to_lowercase).collect();
    let mut at = 0;
    let v = either(&tokens, &mut at, values, 0)?;
    match tokens.get(at) {
        None => Ok(v),
        Some(t) => Err(format!("\"{t}\" is not expected there.")),
    }
}

fn either(t: &[String], at: &mut usize, values: &[bool], deep: usize) -> Result<bool, String> {
    let mut v = both(t, at, values, deep)?;
    while t.get(*at).is_some_and(|x| x == "or") {
        *at += 1;
        v |= both(t, at, values, deep)?;
    }
    Ok(v)
}

fn both(t: &[String], at: &mut usize, values: &[bool], deep: usize) -> Result<bool, String> {
    let mut v = one(t, at, values, deep)?;
    while t.get(*at).is_some_and(|x| x == "and") {
        *at += 1;
        v &= one(t, at, values, deep)?;
    }
    Ok(v)
}

fn one(t: &[String], at: &mut usize, values: &[bool], deep: usize) -> Result<bool, String> {
    if deep > 20 {
        return Err("There are too many parentheses.".to_owned());
    }
    let Some(token) = t.get(*at) else {
        return Err("Something is missing at the end.".to_owned());
    };
    *at += 1;
    match token.as_str() {
        "not" => one(t, at, values, deep + 1).map(|v| !v),
        "(" => {
            let v = either(t, at, values, deep + 1)?;
            if t.get(*at).is_none_or(|x| x != ")") {
                return Err("A closing parenthesis is missing.".to_owned());
            }
            *at += 1;
            Ok(v)
        }
        letter => {
            let i = match letter.as_bytes() {
                [b] if b.is_ascii_lowercase() => usize::from(b - b'a'),
                _ => return Err(format!("\"{letter}\" is not expected there.")),
            };
            values
                .get(i)
                .copied()
                .ok_or_else(|| format!("There is no condition {}.", letter.to_uppercase()))
        }
    }
}

/// Everything ids in an action can point at.
struct Known {
    folders: BTreeSet<i64>,
    host_groups: BTreeSet<i64>,
    hosts: BTreeSet<i64>,
    periods: BTreeSet<i64>,
    channels: BTreeSet<i64>,
    /// Those that messages can go to without a person.
    shared: BTreeSet<i64>,
    user_groups: BTreeSet<i64>,
    catalog: Catalog,
}

impl Known {
    async fn load(conn: &mut PgConnection) -> Result<Self, StoreError> {
        let channels = store::channels(conn).await?;
        Ok(Self {
            folders: folders::list(conn).await?.into_iter().map(|x| x.id).collect(),
            host_groups: host_groups::list(conn).await?.into_iter().map(|x| x.id).collect(),
            hosts: hosts::list(conn).await?.into_iter().map(|x| x.id).collect(),
            periods: time_periods::list(conn, 0)
                .await?
                .into_iter()
                .map(|x| x.id)
                .collect(),
            shared: channels
                .iter()
                .filter(|c| super::channels::is_shared(c))
                .map(|c| c.id)
                .collect(),
            channels: channels.into_iter().map(|x| x.id).collect(),
            user_groups: user_groups::list(conn).await?.into_iter().map(|x| x.id).collect(),
            catalog: Catalog::load(conn).await?,
        })
    }

    /// What is wrong with a condition.
    fn condition(&self, c: &mut Condition) -> Result<(), &'static str> {
        let some = |ids: &[i64], known: &BTreeSet<i64>, why: &'static str| {
            if ids.is_empty() || ids.len() > MAX_IDS {
                Err("Choose 1 to 500 things in each condition.")
            } else if ids.iter().all(|x| known.contains(x)) {
                Ok(())
            } else {
                Err(why)
            }
        };
        match &mut c.is {
            ConditionKind::Severity { at_least } => rank(at_least)
                .map(|_| ())
                .ok_or("Use information, warning, average, high or disaster."),
            ConditionKind::Folder { ids } => some(ids, &self.folders, "A folder was not found."),
            ConditionKind::HostGroup { ids } => some(ids, &self.host_groups, "A host group was not found."),
            ConditionKind::Host { ids } => {
                // Hosts deleted since are no reason to refuse other changes.
                ids.retain(|x| self.hosts.contains(x));
                some(ids, &self.hosts, "A host was not found.")
            }
            ConditionKind::Tag { group_id, choice_ids } => {
                if choice_ids.is_empty() || choice_ids.len() > MAX_IDS {
                    return Err("Choose at least one tag.");
                }
                let known = choice_ids.iter().all(|choice| {
                    self.catalog
                        .check(&TagInput::Tag {
                            group_id: *group_id,
                            choice_id: *choice,
                        })
                        .is_ok()
                });
                known.then_some(()).ok_or("A tag was not found.")
            }
            ConditionKind::Service { names } => {
                for n in names.iter_mut() {
                    *n = n.trim().to_owned();
                }
                names.retain(|n| !n.is_empty());
                if names.is_empty() || names.len() > 100 || names.iter().any(|n| n.chars().count() > 200) {
                    Err("Enter the names of 1 to 100 services.")
                } else {
                    Ok(())
                }
            }
            ConditionKind::Problem { text } => {
                *text = text.trim().to_owned();
                if (1..=200).contains(&text.chars().count()) {
                    Ok(())
                } else {
                    Err("Enter a text of 1 to 200 characters.")
                }
            }
            ConditionKind::TimePeriod { id } => self
                .periods
                .contains(id)
                .then_some(())
                .ok_or("A time period was not found."),
        }
    }

    /// What is wrong with a step. `people`: accounts that exist.
    fn step(&self, s: &Step, people: &BTreeSet<i64>) -> Result<(), &'static str> {
        if s.after_minutes() > YEAR {
            return Err("Start within a year.");
        }
        let Some(s) = s.send() else {
            return Ok(());
        };
        if s.to.is_empty() || s.to.len() > MAX_IDS {
            return Err("Choose who is told.");
        }
        for to in &s.to {
            match to {
                Recipient::Everyone => {}
                Recipient::Group { id } | Recipient::OnCall { id } if !self.user_groups.contains(id) => {
                    return Err("A user group was not found.");
                }
                Recipient::User { id } if !people.contains(id) => return Err("Someone was not found."),
                Recipient::Channel { id } if !self.channels.contains(id) => {
                    return Err("A channel was not found.");
                }
                Recipient::Channel { id } if !self.shared.contains(id) => {
                    return Err("Set where the channel posts first, or choose people.");
                }
                Recipient::Group { .. }
                | Recipient::OnCall { .. }
                | Recipient::User { .. }
                | Recipient::Channel { .. } => {}
            }
        }
        if !s.channel_ids.iter().all(|c| self.channels.contains(c)) {
            return Err("A channel was not found.");
        }
        match (s.repeat_minutes, s.repeat_times) {
            (None, Some(_)) => Err("Say after how many minutes it is repeated."),
            (Some(m), _) if !(MIN_REPEAT..=YEAR).contains(&m) => Err("Repeat after 5 minutes or more."),
            (_, Some(0)) => Err("Repeat it at least once."),
            _ => Ok(()),
        }
    }
}

/// Tidies one condition; what is wrong with it otherwise.
pub(crate) async fn check_condition(
    conn: &mut PgConnection,
    c: &mut Condition,
) -> Result<Result<(), &'static str>, StoreError> {
    Ok(Known::load(conn).await?.condition(c))
}

/// Trims and checks; a map of what is wrong otherwise.
pub(super) async fn check(conn: &mut PgConnection, input: &ActionInput) -> Result<ActionInput, ActionError> {
    let mut a = input.clone();
    let mut e = BTreeMap::new();
    a.name = a.name.trim().to_owned();
    if !(1..=64).contains(&a.name.chars().count()) {
        e.insert(
            "name".to_owned(),
            "Enter a name of 1 to 64 characters.".to_owned(),
        );
    }
    let known = Known::load(conn).await?;
    if a.conditions.len() > MAX {
        e.insert("conditions".to_owned(), "Use at most 26 conditions.".to_owned());
    }
    for c in a.conditions.iter_mut().take(MAX) {
        if let Err(why) = known.condition(c) {
            e.insert("conditions".to_owned(), why.to_owned());
        }
    }
    a.combine = a.combine.trim().to_owned();
    match a.combine.to_lowercase().as_str() {
        w @ ("all" | "any") => a.combine = w.to_owned(),
        "" => a.combine = all(),
        f => {
            let wrong = if f.len() > 500 {
                Some("Keep it under 500 characters.".to_owned())
            } else {
                formula(f, &vec![true; a.conditions.len()]).err()
            };
            if let Some(why) = wrong {
                e.insert("combine".to_owned(), why);
            }
        }
    }
    if a.steps.is_empty() || a.steps.len() > MAX {
        e.insert("steps".to_owned(), "Use 1 to 26 steps.".to_owned());
    }
    let mut people = BTreeSet::new();
    for s in a.steps.iter().take(MAX) {
        for to in s.send().iter().flat_map(|s| &s.to) {
            if let Recipient::User { id } = to
                && users::get(conn, *id).await?.is_some()
            {
                people.insert(*id);
            }
        }
    }
    for s in a.steps.iter().take(MAX) {
        if let Err(why) = known.step(s, &people) {
            e.insert("steps".to_owned(), why.to_owned());
        }
    }
    a.updates.sort_unstable();
    a.updates.dedup();
    if !a
        .updates
        .iter()
        .all(|u| matches!(u.as_str(), "acknowledged" | "worse" | "comment"))
    {
        e.insert(
            "updates".to_owned(),
            "Use acknowledged, worse and comment.".to_owned(),
        );
    }
    if e.is_empty() {
        Ok(a)
    } else {
        Err(ActionError::Invalid(e))
    }
}

/// An action from the database. One with a kind that this version does not
/// know (after going back to an older one) is an error, never half an
/// action.
fn stored(a: &store::Action) -> Result<ActionInput, serde_json::Error> {
    Ok(ActionInput {
        name: a.name.clone(),
        enabled: a.enabled,
        conditions: serde_json::from_value(a.conditions.clone())?,
        combine: a.combine.clone(),
        steps: serde_json::from_value(a.steps.clone())?,
        recovery: a.recovery,
        updates: a.updates.clone(),
    })
}

/// The actions in use, for the engine.
pub(super) async fn ready(conn: &mut PgConnection) -> Result<Vec<Ready>, StoreError> {
    let mut out = Vec::new();
    for a in store::actions(conn).await?.into_iter().filter(|a| a.enabled) {
        match stored(&a) {
            Ok(action) => out.push(Ready {
                id: a.id,
                active_since: a.active_since,
                action,
            }),
            Err(e) => {
                tracing::error!(action = a.name, error = %e, "an alert action cannot be read and is skipped")
            }
        }
    }
    Ok(out)
}

/// Every action, the built-in one first.
pub async fn list(conn: &mut PgConnection) -> Result<Vec<ActionView>, StoreError> {
    store::actions(conn)
        .await?
        .into_iter()
        .map(|a| {
            Ok(ActionView {
                id: a.id,
                built_in: a.built_in.is_some(),
                action: stored(&a).map_err(as_store)?,
                running: a.running,
            })
        })
        .collect()
}

async fn view(conn: &mut PgConnection, id: i64) -> Result<ActionView, ActionError> {
    list(conn)
        .await?
        .into_iter()
        .find(|a| a.id == id)
        .ok_or(ActionError::NotFound)
}

/// Makes an action (`id` `None`) or changes one. What it has under way goes
/// on with the new steps; turned off, it ends without a word.
pub async fn save(
    store_: &Store,
    id: Option<i64>,
    input: &ActionInput,
    actor: &Actor,
    origin: &Origin,
) -> Result<ActionView, ActionError> {
    let mut conn = store_.pool().acquire().await?;
    save_in(&mut conn, id, input, actor, origin).await
}

/// [`save`] on this connection, as part of its transaction if it has one.
pub(crate) async fn save_in(
    conn: &mut PgConnection,
    id: Option<i64>,
    input: &ActionInput,
    actor: &Actor,
    origin: &Origin,
) -> Result<ActionView, ActionError> {
    let mut tx = conn.begin().await?;
    store::lock_actions(&mut tx).await?;
    let was = match id {
        None => None,
        Some(id) => Some(view(&mut tx, id).await?),
    };
    let a = check(&mut tx, input).await?;
    let (conditions, steps) = (
        serde_json::to_value(&a.conditions).map_err(as_store)?,
        serde_json::to_value(&a.steps).map_err(as_store)?,
    );
    let fields = ActionFields {
        name: &a.name,
        enabled: a.enabled,
        conditions: &conditions,
        combine: &a.combine,
        steps: &steps,
        recovery: a.recovery,
        updates: &a.updates,
    };
    let saved = match (id, &was) {
        (Some(id), Some(w)) => {
            let w = &w.action;
            // Nobody wants a message about every old problem because a
            // condition was changed.
            let afresh = w.conditions != a.conditions || w.combine != a.combine || (a.enabled && !w.enabled);
            store::update_action(&mut tx, id, &fields, afresh)
                .await
                .map(|()| id)
        }
        _ => store::insert_action(&mut tx, &fields).await,
    };
    let saved = saved.map_err(|e| match e.unique_violation() {
        Some(ACTION_NAME_TAKEN) => ActionError::NameTaken,
        _ => e.into(),
    })?;
    if !a.enabled {
        store::end_action(&mut tx, saved).await?;
    }
    let now = view(&mut tx, saved).await?;
    let change = Change {
        object_type: "alert_action",
        object_id: &saved.to_string(),
        action: if was.is_some() {
            ChangeAction::Update
        } else {
            ChangeAction::Create
        },
        before: match &was {
            Some(w) => Some(recorded(&mut tx, &w.action).await?),
            None => None,
        },
        after: Some(recorded(&mut tx, &now.action).await?),
    };
    audit::record_change(&mut tx, actor, origin, &change).await?;
    tx.commit().await?;
    Ok(now)
}

/// Deletes an action, with what it has under way.
pub async fn delete(store_: &Store, id: i64, actor: &Actor, origin: &Origin) -> Result<(), ActionError> {
    let mut conn = store_.pool().acquire().await?;
    delete_in(&mut conn, id, actor, origin).await
}

/// [`delete`] on this connection, as part of its transaction if it has one.
pub(crate) async fn delete_in(
    conn: &mut PgConnection,
    id: i64,
    actor: &Actor,
    origin: &Origin,
) -> Result<(), ActionError> {
    let mut tx = conn.begin().await?;
    store::lock_actions(&mut tx).await?;
    let was = view(&mut tx, id).await?;
    if was.built_in {
        return Err(ActionError::BuiltIn);
    }
    let before = recorded(&mut tx, &was.action).await?;
    store::delete_action(&mut tx, id).await?;
    audit::record_change(
        &mut tx,
        actor,
        origin,
        &Change {
            object_type: "alert_action",
            object_id: &id.to_string(),
            action: ChangeAction::Delete,
            before: Some(before),
            after: None,
        },
    )
    .await?;
    tx.commit().await?;
    Ok(())
}

/// The name of an action that uses this folder, tag, host group, time
/// period, user group..., so it must not be deleted: `the alert action
/// "Tell the team"`.
pub async fn using(conn: &mut PgConnection, what: &Uses) -> Result<Option<String>, StoreError> {
    let condition = |c: Value| (Some(json!([c])), None);
    let to = |kind: &str, id: &i64| (None, Some(json!([{"to": [{"kind": kind, "id": id}]}])));
    let (conditions, steps) = match what {
        Uses::Folder(id) => condition(json!({"kind": "folder", "ids": [id]})),
        Uses::HostGroup(id) => condition(json!({"kind": "host_group", "ids": [id]})),
        Uses::Tag(group, None) => condition(json!({"kind": "tag", "group_id": group})),
        Uses::Tag(group, Some(choice)) => {
            condition(json!({"kind": "tag", "group_id": group, "choice_ids": [choice]}))
        }
        Uses::TimePeriod(id) => condition(json!({"kind": "time_period", "id": id})),
        Uses::UserGroup(id) => to("group", id),
        Uses::OnCall(id) => to("on_call", id),
        Uses::Channel(id) => to("channel", id),
        Uses::OnlyBy(id) => (None, Some(json!([{"channel_ids": [id]}]))),
    };
    Ok(store::action_with(conn, conditions.as_ref(), steps.as_ref())
        .await?
        .map(|name| format!("the alert action \"{name}\"")))
}

/// Something an action can use.
#[derive(Debug, Clone, Copy)]
pub enum Uses {
    /// A folder or site.
    Folder(i64),
    /// A host group.
    HostGroup(i64),
    /// A tag group, or one choice of it.
    Tag(i64, Option<i64>),
    /// A time period.
    TimePeriod(i64),
    /// A user group.
    UserGroup(i64),
    /// Whoever of a user group is on call.
    OnCall(i64),
    /// A channel that is told itself.
    Channel(i64),
    /// A channel that people are told by.
    OnlyBy(i64),
}

/// Names for ids.
fn names(map: &HashMap<i64, String>, ids: &[i64]) -> String {
    ids.iter()
        .map(|i| {
            map.get(i)
                .cloned()
                .unwrap_or_else(|| "something deleted".to_owned())
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// Conditions in words, with the names of today.
pub(crate) async fn in_words(conn: &mut PgConnection, all: &[Condition]) -> Result<Vec<String>, StoreError> {
    let folders: HashMap<i64, String> = folders::list(conn)
        .await?
        .into_iter()
        .map(|x| (x.id, x.name))
        .collect();
    let groups: HashMap<i64, String> = host_groups::list(conn)
        .await?
        .into_iter()
        .map(|x| (x.id, x.name))
        .collect();
    let hosts: HashMap<i64, String> = hosts::list(conn)
        .await?
        .into_iter()
        .map(|x| (x.id, x.name))
        .collect();
    let periods: HashMap<i64, String> = time_periods::list(conn, 0)
        .await?
        .into_iter()
        .map(|x| (x.id, x.name))
        .collect();
    let catalog = Catalog::load(conn).await?;
    let mut conditions = Vec::new();
    for c in all {
        let text = match &c.is {
            ConditionKind::Severity { at_least } => format!("severity at least {at_least}"),
            ConditionKind::Folder { ids } => format!("in {}", names(&folders, ids)),
            ConditionKind::HostGroup { ids } => format!("host group {}", names(&groups, ids)),
            ConditionKind::Host { ids } => format!("host {}", names(&hosts, ids)),
            ConditionKind::Tag { group_id, choice_ids } => {
                let tags: Vec<String> = choice_ids
                    .iter()
                    .map(|choice| catalog.tag_name(*group_id, *choice))
                    .collect();
                format!("tag {}", tags.join(", "))
            }
            ConditionKind::Service { names } => format!("service {}", names.join(", ")),
            ConditionKind::Problem { text } => format!("text \"{text}\""),
            ConditionKind::TimePeriod { id } => format!("during {}", names(&periods, &[*id])),
        };
        conditions.push(if c.not { format!("not {text}") } else { text });
    }
    Ok(conditions)
}

/// For the audit log: everything in words, with the names of today.
async fn recorded(conn: &mut PgConnection, a: &ActionInput) -> Result<Value, StoreError> {
    let teams: HashMap<i64, String> = user_groups::list(conn)
        .await?
        .into_iter()
        .map(|x| (x.id, x.name))
        .collect();
    let channels: HashMap<i64, String> = store::channels(conn)
        .await?
        .into_iter()
        .map(|x| (x.id, x.name))
        .collect();
    let conditions = in_words(conn, &a.conditions).await?;
    let mut steps = Vec::new();
    for step in &a.steps {
        let Some(s) = step.send() else {
            let also = if step.when_acknowledged() {
                ""
            } else {
                ", unless acknowledged"
            };
            steps.push(format!("after {} min open a ticket{also}", step.after_minutes()));
            continue;
        };
        let mut to = Vec::new();
        for r in &s.to {
            to.push(match r {
                Recipient::Everyone => "everyone".to_owned(),
                Recipient::Group { id } => names(&teams, &[*id]),
                Recipient::OnCall { id } => format!("whoever of {} is on call", names(&teams, &[*id])),
                Recipient::User { id } => users::get(conn, *id)
                    .await?
                    .map_or_else(|| "someone deleted".to_owned(), |u| u.username),
                Recipient::Channel { id } => format!("channel {}", names(&channels, &[*id])),
            });
        }
        let mut text = format!("after {} min tell {}", s.after_minutes, to.join(", "));
        if !s.channel_ids.is_empty() {
            text += &format!(" by {}", names(&channels, &s.channel_ids));
        }
        if let Some(m) = s.repeat_minutes {
            text += &format!(", again every {m} min");
            if let Some(n) = s.repeat_times {
                text += &format!(", {n} times");
            }
        }
        if s.when_acknowledged {
            text += ", also when acknowledged";
        }
        steps.push(text);
    }
    Ok(json!({
        "name": a.name,
        "enabled": a.enabled,
        "applies_to": conditions,
        "combine": a.combine,
        "steps": steps,
        "recovery": a.recovery,
        "updates": a.updates,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formulas() {
        let v = [true, false, true];
        for (f, want) in [
            ("A", true),
            ("b", false),
            ("A and B", false),
            ("A or B and B", true),
            ("(A or B) and B", false),
            ("A and (B or C)", true),
            ("not B and not(not A)", true),
        ] {
            assert_eq!(formula(f, &v), Ok(want), "{f}");
        }
        for f in ["", "A B", "A and", "(A", "A)", "D", "A xor B", "and", "()"] {
            assert!(formula(f, &v).is_err(), "{f}");
        }
        assert!(formula(&"(".repeat(5_000), &v).is_err());
    }

    #[test]
    fn patterns() {
        for (p, t, want) in [
            ("ping", "Ping", true),
            ("ping", "Ping 2", false),
            ("HTTP*", "HTTP example.org", true),
            ("*disk*", "Free disk D:", true),
            ("a*b*c", "aXbYc", true),
            ("a*b*c", "acb", false),
            ("ab*ba", "aba", false),
            ("*", "", true),
        ] {
            assert_eq!(glob(p, t), want, "{p} {t}");
        }
    }

    #[test]
    fn unknown_kinds_are_refused() {
        assert!(serde_json::from_value::<Condition>(json!({"kind": "moon", "phase": 1})).is_err());
        assert!(serde_json::from_value::<Step>(json!({"kind": "explode", "to": []})).is_err());
        let c: Condition = serde_json::from_value(json!({"kind": "host", "ids": [1], "not": true}))
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(
            serde_json::to_value(&c).unwrap_or_default(),
            json!({"kind": "host", "ids": [1], "not": true})
        );
    }
}
