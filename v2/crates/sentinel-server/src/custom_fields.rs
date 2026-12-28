//! Custom fields (phase 3, I3): what people write down about their hosts,
//! such as an asset tag or the end of the warranty, and reminders before a
//! date. A reminder is a service of kind `date` that this module adds,
//! changes and removes, so states, problems, alerts and downtimes work as
//! for any check. Developer notes: `v2/docs/dev/custom-fields.md`;
//! user-facing: `v2/help/custom-fields.md`.

use std::collections::{BTreeMap, HashMap, HashSet};

use jiff::civil::Date;
use sentinel_store::audit::{self, Actor, AuditEvent, Change, ChangeAction, Origin, Outcome};
use sentinel_store::custom_fields::{self as store, Field, NAME_TAKEN};
use sentinel_store::{Store, StoreError, hosts, services};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::PgConnection;
use utoipa::ToSchema;

use crate::access::Scope;
use crate::services::{ServiceKind, remove_in};

/// Most fields.
const MAX_FIELDS: usize = 50;
/// Most choices of a field.
const MAX_CHOICES: usize = 100;

/// What a field holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Holds {
    /// Any text.
    Text,
    /// One of a list.
    Choice,
    /// A day.
    Date,
}

impl Holds {
    fn as_str(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Choice => "choice",
            Self::Date => "date",
        }
    }

    fn parse(word: &str) -> Self {
        match word {
            "choice" => Self::Choice,
            "date" => Self::Date,
            _ => Self::Text,
        }
    }
}

/// The hosts a field is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ShownOn {
    /// All of them.
    All,
    /// Devices and servers.
    Devices,
    /// Websites, domain names and certificates.
    Web,
}

impl ShownOn {
    fn as_str(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Devices => "devices",
            Self::Web => "web",
        }
    }

    fn parse(word: &str) -> Self {
        match word {
            "devices" => Self::Devices,
            "web" => Self::Web,
            _ => Self::All,
        }
    }
}

/// A field.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct FieldView {
    /// Id.
    pub id: i64,
    /// Name.
    pub name: String,
    /// What it holds.
    pub holds: Holds,
    /// Of a `choice`, in order.
    pub choices: Vec<String>,
    /// The hosts it is for.
    pub shown_on: ShownOn,
    /// A date's reminder: a Warning this many days before.
    pub warn_days: Option<i32>,
    /// Then High this many days before.
    pub high_days: Option<i32>,
    /// Hosts in your scope it is for.
    pub hosts: i64,
    /// Of those, the ones where it is filled in.
    pub filled: i64,
}

/// A choice to save.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct ChoiceInput {
    /// The choice (1 to 64 characters).
    pub name: String,
    /// What it was called before, to rename it on the hosts that have it.
    #[serde(default)]
    pub was: Option<String>,
}

/// A new field, or all of a changed one.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct FieldInput {
    /// Name (1 to 64 characters; unique, any case).
    pub name: String,
    /// What it holds. Cannot be changed later.
    pub holds: Holds,
    /// All choices of a `choice`, in order. One left out is deleted; that
    /// is refused while a host has it.
    #[serde(default)]
    pub choices: Vec<ChoiceInput>,
    /// The hosts it is for.
    pub shown_on: ShownOn,
    /// For a date: a Warning this many days before (1 to 3650); `null` for
    /// no reminder.
    #[serde(default)]
    pub warn_days: Option<i32>,
    /// For a date with a reminder: High this many days before (0 to
    /// `warn_days`).
    #[serde(default)]
    pub high_days: Option<i32>,
}

/// A field on a host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct HostFieldView {
    /// The field.
    pub field_id: i64,
    /// Its name.
    pub name: String,
    /// What it holds.
    pub holds: Holds,
    /// Of a `choice`.
    pub choices: Vec<String>,
    /// What is filled in (a date as `2027-03-01`).
    pub value: Option<String>,
}

/// Why it did not work.
#[derive(Debug, thiserror::Error)]
pub enum FieldError {
    /// Not there, or out of scope.
    #[error("{0} was not found.")]
    NotFound(&'static str),
    /// Fields are wrong (field -> message).
    #[error("Some fields need attention.")]
    Invalid(BTreeMap<String, String>),
    /// The name is used.
    #[error("There is already a field with this name.")]
    NameTaken,
    /// Hosts have a choice that would go.
    #[error("{0} is still filled in on {1}. Change it there first, or rename it.")]
    InUse(String, String),
    /// Enough.
    #[error("There can be at most {MAX_FIELDS} fields.")]
    TooMany,
    /// Database failure.
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl From<sqlx::Error> for FieldError {
    fn from(e: sqlx::Error) -> Self {
        Self::Store(e.into())
    }
}

fn named(e: StoreError) -> FieldError {
    if e.unique_violation() == Some(NAME_TAKEN) {
        FieldError::NameTaken
    } else {
        e.into()
    }
}

fn is_name(text: &str) -> bool {
    (1..=64).contains(&text.chars().count()) && !text.chars().any(char::is_control)
}

/// The field to store, and the choices to rename: old and new names. Pure.
fn check(id: i64, input: &FieldInput) -> Result<(Field, Vec<(String, String)>), FieldError> {
    let mut e: BTreeMap<String, String> = BTreeMap::new();
    let mut wrong = |field: &str, why: &str| {
        e.entry(field.to_owned()).or_insert_with(|| why.to_owned());
    };
    let name = input.name.trim().to_owned();
    if !is_name(&name) {
        wrong("name", "Use 1 to 64 characters.");
    }
    let mut choices = Vec::new();
    let mut renamed = Vec::new();
    if input.holds == Holds::Choice {
        let mut seen = HashSet::new();
        for c in &input.choices {
            let to = c.name.trim().to_owned();
            if !is_name(&to) {
                wrong("choices", "Use 1 to 64 characters for each choice.");
            }
            if !seen.insert(to.to_lowercase()) {
                wrong("choices", "Two choices have the same name.");
            }
            if let Some(was) = c.was.as_ref().filter(|w| **w != to) {
                renamed.push((was.clone(), to.clone()));
            }
            choices.push(to);
        }
        if choices.is_empty() || choices.len() > MAX_CHOICES {
            wrong("choices", "Add 1 to 100 choices.");
        }
    }
    let (mut warn_days, mut high_days) = (None, None);
    if input.holds == Holds::Date && (input.warn_days.is_some() || input.high_days.is_some()) {
        (warn_days, high_days) = (input.warn_days, input.high_days);
        if !warn_days.is_some_and(|d| (1..=3650).contains(&d)) {
            wrong("warn_days", "Enter 1 to 3650 days.");
        }
        if !high_days.is_some_and(|d| (0..=3650).contains(&d)) {
            wrong("high_days", "Enter 0 to 3650 days.");
        } else if high_days > warn_days {
            wrong(
                "high_days",
                "High comes later than Warning, so fewer days before.",
            );
        }
    }
    if !e.is_empty() {
        return Err(FieldError::Invalid(e));
    }
    let field = Field {
        id,
        name,
        holds: input.holds.as_str().to_owned(),
        choices,
        shown_on: input.shown_on.as_str().to_owned(),
        warn_days,
        high_days,
    };
    Ok((field, renamed))
}

/// A value as it is stored; `None` when it is empty.
fn check_value(f: &Field, text: &str) -> Result<Option<String>, &'static str> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    match Holds::parse(&f.holds) {
        Holds::Text => {
            if text.chars().count() > 500 || text.chars().any(char::is_control) {
                return Err("Use at most 500 characters, on one line.");
            }
            Ok(Some(text.to_owned()))
        }
        Holds::Choice => f
            .choices
            .iter()
            .find(|c| *c == text)
            .map(|c| Some(c.clone()))
            .ok_or("Choose one of the list."),
        Holds::Date => text
            .parse::<Date>()
            .ok()
            .filter(|d| (1970..=2200).contains(&d.year()))
            .map(|d| Some(d.to_string()))
            .ok_or("Enter a date such as 2027-03-01."),
    }
}

fn view(f: &Field, u: Option<&store::Use>) -> FieldView {
    FieldView {
        id: f.id,
        name: f.name.clone(),
        holds: Holds::parse(&f.holds),
        choices: f.choices.clone(),
        shown_on: ShownOn::parse(&f.shown_on),
        warn_days: f.warn_days,
        high_days: f.high_days,
        hosts: u.map_or(0, |u| u.hosts),
        filled: u.map_or(0, |u| u.filled),
    }
}

/// For the audit log.
fn recorded(f: &Field) -> Value {
    json!({"name": f.name, "holds": f.holds, "choices": f.choices, "shown_on": f.shown_on,
           "warn_days": f.warn_days, "high_days": f.high_days})
}

fn folders(scope: &Scope) -> Option<Vec<i64>> {
    match scope {
        Scope::All => None,
        Scope::Folders { visible, .. } => Some(visible.iter().copied().collect()),
    }
}

/// Custom fields.
#[derive(Debug, Clone)]
pub struct CustomFields {
    store: Store,
}

impl CustomFields {
    /// On this database.
    pub fn new(store: Store) -> Self {
        Self { store }
    }

    /// Every field, and on how many hosts in scope it is filled in.
    pub async fn list(&self, scope: &Scope) -> Result<Vec<FieldView>, FieldError> {
        let mut conn = self.store.pool().acquire().await?;
        let uses = store::uses(&mut conn, folders(scope).as_deref()).await?;
        Ok(store::list(&mut conn)
            .await?
            .iter()
            .map(|f| view(f, uses.iter().find(|u| u.field_id == f.id)))
            .collect())
    }

    async fn one(&self, scope: &Scope, id: i64) -> Result<FieldView, FieldError> {
        let all = self.list(scope).await?;
        all.into_iter()
            .find(|f| f.id == id)
            .ok_or(FieldError::NotFound("The field"))
    }

    /// Adds a field.
    pub async fn create(
        &self,
        scope: &Scope,
        input: &FieldInput,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<FieldView, FieldError> {
        let (field, _) = check(0, input)?;
        let mut tx = self.store.pool().begin().await?;
        store::lock_all(&mut tx).await?;
        if store::list(&mut tx).await?.len() >= MAX_FIELDS {
            return Err(FieldError::TooMany);
        }
        let id = store::insert(&mut tx, &field).await.map_err(named)?;
        record(&mut tx, (actor, origin), id, None, Some(&field)).await?;
        tx.commit().await?;
        self.one(scope, id).await
    }

    /// Changes a field. Hosts keep what they have; a renamed choice is
    /// renamed on them.
    pub async fn update(
        &self,
        scope: &Scope,
        id: i64,
        input: &FieldInput,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<FieldView, FieldError> {
        let (field, renamed) = check(id, input)?;
        let mut tx = self.store.pool().begin().await?;
        store::lock_all(&mut tx).await?;
        let before = find(&mut tx, id).await?;
        if before.holds != field.holds {
            return Err(FieldError::Invalid(BTreeMap::from([(
                "holds".to_owned(),
                "What a field holds cannot be changed. Add another field.".to_owned(),
            )])));
        }
        if input.holds == Holds::Choice {
            let (from, to): (Vec<_>, Vec<_>) = renamed.into_iter().unzip();
            store::rename_choices(&mut tx, id, &from, &to).await?;
            for (value, n) in store::value_counts(&mut tx, id).await? {
                if !field.choices.contains(&value) {
                    let hosts = if n == 1 {
                        "1 host".to_owned()
                    } else {
                        format!("{n} hosts")
                    };
                    return Err(FieldError::InUse(value, hosts));
                }
            }
        }
        store::update(&mut tx, &field).await.map_err(named)?;
        sync_reminders(&mut tx, None).await?;
        record(&mut tx, (actor, origin), id, Some(&before), Some(&field)).await?;
        tx.commit().await?;
        self.one(scope, id).await
    }

    /// Deletes a field, what hosts have in it, and its reminders.
    pub async fn delete(&self, id: i64, actor: &Actor, origin: &Origin) -> Result<(), FieldError> {
        let mut tx = self.store.pool().begin().await?;
        store::lock_all(&mut tx).await?;
        let before = find(&mut tx, id).await?;
        store::delete(&mut tx, id).await?;
        sync_reminders(&mut tx, None).await?;
        record(&mut tx, (actor, origin), id, Some(&before), None).await?;
        tx.commit().await?;
        Ok(())
    }

    /// The fields for a host, and what it has in them.
    pub async fn of_host(&self, scope: &Scope, host_id: i64) -> Result<Vec<HostFieldView>, FieldError> {
        let mut conn = self.store.pool().acquire().await?;
        let host = host_in(&mut conn, scope, host_id, false).await?;
        host_view(&mut conn, &host).await
    }

    /// Fills in fields of a host: field id to value; an empty one or
    /// `None` empties it. Fields that are not named stay.
    pub async fn set_on_host(
        &self,
        scope: &Scope,
        host_id: i64,
        values: &BTreeMap<i64, Option<String>>,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<Vec<HostFieldView>, FieldError> {
        let mut tx = self.store.pool().begin().await?;
        store::lock_all(&mut tx).await?;
        let host = host_in(&mut tx, scope, host_id, true).await?;
        let before = host_view(&mut tx, &host).await?;
        let fields = store::list(&mut tx).await?;
        let mut wrong = BTreeMap::new();
        for (id, value) in values {
            let field = fields
                .iter()
                .find(|f| f.id == *id && before.iter().any(|b| b.field_id == *id));
            let checked = field
                .ok_or("This host does not have this field.")
                .and_then(|f| check_value(f, value.as_deref().unwrap_or_default()));
            match checked {
                Ok(v) => store::set_value(&mut tx, host_id, *id, v.as_deref()).await?,
                Err(why) => {
                    wrong.insert(format!("values.{id}"), why.to_owned());
                }
            }
        }
        if !wrong.is_empty() {
            return Err(FieldError::Invalid(wrong));
        }
        let after = host_view(&mut tx, &host).await?;
        if after != before {
            sync_reminders(&mut tx, Some(host_id)).await?;
            let filled = |of: &[HostFieldView]| -> BTreeMap<String, String> {
                of.iter()
                    .filter_map(|f| Some((f.name.clone(), f.value.clone()?)))
                    .collect()
            };
            audit::audit(
                &mut tx,
                actor,
                origin,
                &AuditEvent {
                    action: "custom_fields.host.set",
                    outcome: Outcome::Success,
                    target: Some(("host", &host_id.to_string())),
                    detail: json!({"host": host.name, "before": filled(&before), "after": filled(&after)}),
                },
            )
            .await?;
        }
        tx.commit().await?;
        Ok(after)
    }
}

async fn find(conn: &mut PgConnection, id: i64) -> Result<Field, FieldError> {
    store::list(conn)
        .await?
        .into_iter()
        .find(|f| f.id == id)
        .ok_or(FieldError::NotFound("The field"))
}

async fn host_in(
    conn: &mut PgConnection,
    scope: &Scope,
    id: i64,
    lock: bool,
) -> Result<hosts::Host, FieldError> {
    hosts::get(conn, id, lock)
        .await?
        .filter(|h| scope.sees_folder(h.folder_id))
        .ok_or(FieldError::NotFound("The host"))
}

async fn host_view(conn: &mut PgConnection, host: &hosts::Host) -> Result<Vec<HostFieldView>, FieldError> {
    let mut values: HashMap<i64, String> = store::host_values(conn, host.id).await?.into_iter().collect();
    Ok(store::for_host(conn, host.id)
        .await?
        .into_iter()
        .map(|f| HostFieldView {
            value: values.remove(&f.id),
            field_id: f.id,
            name: f.name,
            holds: Holds::parse(&f.holds),
            choices: f.choices,
        })
        .collect())
}

async fn record(
    conn: &mut PgConnection,
    (actor, origin): (&Actor, &Origin),
    id: i64,
    before: Option<&Field>,
    after: Option<&Field>,
) -> Result<(), StoreError> {
    let action = match (before, after) {
        (None, _) => ChangeAction::Create,
        (_, None) => ChangeAction::Delete,
        _ => ChangeAction::Update,
    };
    let change = Change {
        object_type: "custom_field",
        object_id: &id.to_string(),
        action,
        before: before.map(recorded),
        after: after.map(recorded),
    };
    audit::record_change(conn, actor, origin, &change)
        .await
        .map(|_| ())
}

/// A name for a reminder that no other service of the host has.
fn free_name(want: &str, taken: &HashSet<String>) -> String {
    if !taken.contains(&want.to_lowercase()) {
        return want.to_owned();
    }
    (1..)
        .map(|n| match n {
            1 => format!("{want} (custom field)"),
            n => format!("{want} (custom field {n})"),
        })
        .find(|name| !taken.contains(&name.to_lowercase()))
        .unwrap_or_default()
}

/// Makes the reminders' services what the fields ask for, on one host or
/// on all: call it in the transaction that changed a value, a field or a
/// host's kind. A service keeps its past when the field is renamed.
pub(crate) async fn sync_reminders(conn: &mut PgConnection, host_id: Option<i64>) -> Result<(), StoreError> {
    store::lock_all(conn).await?;
    let wanted = store::reminders(conn, host_id).await?;
    let mut have = store::reminder_services(conn, host_id).await?;
    let field = |params: &Value| params.get("field_id").and_then(Value::as_i64);
    // First what goes, so that names are free.
    let (keep, gone): (Vec<_>, Vec<_>) = have.drain(..).partition(|s| {
        wanted
            .iter()
            .any(|w| w.host_id == s.host_id && field(&s.params) == Some(w.field_id))
    });
    for s in gone {
        remove_in(conn, s.id, s.host_id, &s.name, "Reminder removed").await?;
    }
    for w in wanted {
        let now = keep
            .iter()
            .find(|s| s.host_id == w.host_id && field(&s.params) == Some(w.field_id));
        // Its name, or that name with an addition.
        let named = now.is_some_and(|s| s.name == w.name || s.name.starts_with(&format!("{} (", w.name)));
        if now.is_some_and(|s| named && s.params == w.params) {
            continue;
        }
        let taken: HashSet<String> = services::for_host(conn, w.host_id)
            .await?
            .into_iter()
            .filter(|s| now.is_none_or(|n| n.id != s.id))
            .map(|s| s.name.to_lowercase())
            .collect();
        match now {
            None => {
                let name = free_name(&w.name, &taken);
                services::insert(conn, w.host_id, &name, ServiceKind::Date.as_str(), &w.params).await?;
            }
            Some(s) => {
                let name = if named {
                    s.name.clone()
                } else {
                    free_name(&w.name, &taken)
                };
                services::update(conn, s.id, &name, &w.params).await?;
                if name != s.name {
                    services::rename_history(conn, s.host_id, &s.name, &name).await?;
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(holds: Holds) -> FieldInput {
        FieldInput {
            name: " Warranty ends ".to_owned(),
            holds,
            choices: Vec::new(),
            shown_on: ShownOn::Devices,
            warn_days: Some(60),
            high_days: Some(14),
        }
    }

    fn errors(i: &FieldInput) -> Vec<String> {
        match check(1, i) {
            Err(FieldError::Invalid(e)) => e.into_keys().collect(),
            _ => Vec::new(),
        }
    }

    #[test]
    fn fields_are_checked() {
        let Ok((f, _)) = check(1, &input(Holds::Date)) else {
            panic!("refused")
        };
        assert_eq!((f.name.as_str(), f.warn_days), ("Warranty ends", Some(60)));
        // Only dates remind.
        assert!(check(1, &input(Holds::Text)).is_ok_and(|(f, _)| f.warn_days.is_none()));
        assert_eq!(errors(&input(Holds::Choice)), ["choices"]);
        let late = FieldInput {
            name: " ".to_owned(),
            high_days: Some(90),
            ..input(Holds::Date)
        };
        assert_eq!(errors(&late), ["high_days", "name"]);
        let half = FieldInput {
            high_days: None,
            ..input(Holds::Date)
        };
        assert_eq!(errors(&half), ["high_days"]);
        let choice = |name: &str, was: Option<&str>| ChoiceInput {
            name: name.to_owned(),
            was: was.map(str::to_owned),
        };
        let list = FieldInput {
            choices: vec![choice("Net", Some("Network")), choice("Servers", Some("Servers"))],
            ..input(Holds::Choice)
        };
        let Ok((f, renamed)) = check(1, &list) else {
            panic!("refused")
        };
        assert_eq!(f.choices, ["Net", "Servers"]);
        assert_eq!(renamed, [("Network".to_owned(), "Net".to_owned())]);
        let twice = FieldInput {
            choices: vec![choice("Net", None), choice("net", None)],
            ..input(Holds::Choice)
        };
        assert_eq!(errors(&twice), ["choices"]);
    }

    #[test]
    fn values_are_checked() {
        let field = |holds: &str| Field {
            id: 1,
            name: String::new(),
            holds: holds.to_owned(),
            choices: vec!["HQ".to_owned()],
            shown_on: "all".to_owned(),
            warn_days: None,
            high_days: None,
        };
        let ok = |h: &str, v: &str| check_value(&field(h), v).ok().flatten();
        assert_eq!(ok("text", "  A-0117 ").as_deref(), Some("A-0117"));
        assert_eq!(check_value(&field("date"), " "), Ok(None));
        assert_eq!(ok("date", "2027-03-01").as_deref(), Some("2027-03-01"));
        assert!(check_value(&field("date"), "2027-02-30").is_err());
        assert!(check_value(&field("date"), "0027-02-03").is_err());
        assert_eq!(ok("choice", "HQ").as_deref(), Some("HQ"));
        assert!(check_value(&field("choice"), "Annex").is_err());
        assert!(check_value(&field("text"), "two\nlines").is_err());
    }

    #[test]
    fn a_name_is_free() {
        let taken = HashSet::from(["support".to_owned(), "support (custom field)".to_owned()]);
        assert_eq!(free_name("Warranty", &taken), "Warranty");
        assert_eq!(free_name("Support", &taken), "Support (custom field 2)");
    }
}
