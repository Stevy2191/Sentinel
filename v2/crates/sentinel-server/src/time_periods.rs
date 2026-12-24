//! Time periods (phase 2, A3): named hours that alerts and people's media
//! refer to, such as business hours. The database answers whether a time is
//! in one (`in_time_period`), since it knows time zones. Developer notes:
//! `v2/docs/dev/time-periods-and-groups.md`; user-facing:
//! `v2/help/time-periods.md`.

use jiff::civil::Date;
use sentinel_store::audit::{self, Actor, Change, ChangeAction, Origin};
use sentinel_store::time_periods::{self as store, Fields, NAME_TAKEN, TimePeriod};
use sentinel_store::{Store, StoreError, folders};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{Connection as _, PgConnection};
use utoipa::ToSchema;

use crate::alerts::actions::{self, Uses};

/// Most rows of hours, and most special days, in one period.
const MAX_ROWS: usize = 100;

/// A day of the week.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
#[allow(missing_docs)]
pub enum Day {
    Mon,
    Tue,
    Wed,
    Thu,
    Fri,
    Sat,
    Sun,
}

/// Hours on some days of the week.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Hours {
    /// On these days.
    pub days: Vec<Day>,
    /// From, `HH:MM`.
    pub from: String,
    /// Until, `HH:MM`; `24:00` is midnight. Not after `from`: until that
    /// time the next day.
    pub to: String,
}

/// Days that differ from the week, such as holidays.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Special {
    /// What day it is, e.g. `Christmas`.
    pub name: String,
    /// First day, `YYYY-MM-DD`.
    pub first: String,
    /// Last day; the first when left out.
    #[serde(default)]
    pub last: Option<String>,
    /// The same days every year.
    #[serde(default)]
    pub every_year: bool,
    /// Only these hours count on those days; without them, none do.
    #[serde(default)]
    pub from: Option<String>,
    /// Until.
    #[serde(default)]
    pub to: Option<String>,
}

/// What people set.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct TimePeriodInput {
    /// Name (1 to 64 characters; unique, any case).
    pub name: String,
    /// What it is for (at most 500 characters).
    #[serde(default)]
    pub description: String,
    /// Time zone, e.g. `America/Chicago`; the top folder's when left out.
    #[serde(default)]
    pub time_zone: Option<String>,
    /// Every time outside this other period; then hours, dates and time
    /// zone stay empty.
    #[serde(default)]
    pub outside_of: Option<i64>,
    /// Hours of the week.
    #[serde(default)]
    pub hours: Vec<Hours>,
    /// Days that differ from the week.
    #[serde(default)]
    pub dates: Vec<Special>,
}

/// A time period.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct TimePeriodView {
    /// Id.
    pub id: i64,
    /// Name.
    pub name: String,
    /// What it is for.
    pub description: String,
    /// `always`, `business_hours` or `after_hours`: comes with Sentinel and
    /// cannot be deleted; `always` cannot be changed.
    pub built_in: Option<String>,
    /// Null: the top folder's.
    pub time_zone: Option<String>,
    /// Every time outside this other period.
    pub outside_of: Option<i64>,
    /// Hours of the week.
    pub hours: Vec<Hours>,
    /// Days that differ from the week.
    pub dates: Vec<Special>,
    /// It is now in this period.
    pub now: bool,
}

impl TimePeriodView {
    fn new(p: TimePeriod) -> Self {
        Self {
            id: p.id,
            name: p.name,
            description: p.description,
            built_in: p.built_in,
            time_zone: p.time_zone,
            outside_of: p.outside_of,
            hours: serde_json::from_value(p.hours).unwrap_or_default(),
            dates: serde_json::from_value(p.dates).unwrap_or_default(),
            now: p.now,
        }
    }
}

/// Why a change was refused.
#[derive(Debug, thiserror::Error)]
pub enum TimePeriodError {
    /// No such period.
    #[error("The time period was not found.")]
    NotFound,
    /// A field is wrong: (field, message).
    #[error("{1}")]
    Invalid(&'static str, String),
    /// Another one has this name.
    #[error("Another time period already has this name.")]
    NameTaken,
    /// Always means always.
    #[error("Always cannot be changed.")]
    Always,
    /// Built-in ones stay.
    #[error("Time periods that come with Sentinel cannot be deleted.")]
    BuiltIn,
    /// Something refers to it.
    #[error("This time period is still in use.")]
    InUse,
    /// Database failure.
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl From<sqlx::Error> for TimePeriodError {
    fn from(e: sqlx::Error) -> Self {
        Self::Store(e.into())
    }
}

fn wrong(field: &'static str, why: &str) -> TimePeriodError {
    TimePeriodError::Invalid(field, why.to_owned())
}

/// `HH:MM`, or `24:00` at the end.
pub(crate) fn is_time(s: &str, end: bool) -> bool {
    let Some((h, m)) = s.split_once(':') else {
        return false;
    };
    let two = |x: &str| {
        (x.len() == 2 && x.bytes().all(|b| b.is_ascii_digit()))
            .then(|| x.parse::<u8>().ok())
            .flatten()
    };
    match (two(h), two(m)) {
        (Some(24), Some(0)) => end,
        (Some(h), Some(m)) => h < 24 && m < 60,
        _ => false,
    }
}

const TIMES: &str = "Enter times as HH:MM.";

/// Trims and checks what does not need the database. Pure.
pub(crate) fn check(p: &TimePeriodInput) -> Result<TimePeriodInput, TimePeriodError> {
    let mut p = p.clone();
    p.name = p.name.trim().to_owned();
    p.description = p.description.trim().to_owned();
    p.time_zone = p.time_zone.map(|z| z.trim().to_owned()).filter(|z| !z.is_empty());
    if !(1..=64).contains(&p.name.chars().count()) {
        return Err(wrong("name", "Enter a name of 1 to 64 characters."));
    }
    if p.description.chars().count() > 500 {
        return Err(wrong("description", "Keep it under 500 characters."));
    }
    if p.outside_of.is_some() {
        if !p.hours.is_empty() || !p.dates.is_empty() || p.time_zone.is_some() {
            return Err(wrong(
                "outside_of",
                "A period outside another one has no hours of its own.",
            ));
        }
        return Ok(p);
    }
    if p.hours.len() > MAX_ROWS || p.dates.len() > MAX_ROWS {
        return Err(wrong("hours", "That is too many; use at most 100."));
    }
    for h in &mut p.hours {
        if h.days.is_empty() {
            return Err(wrong("hours", "Choose at least one day."));
        }
        h.days.sort_by_key(|d| *d as u8);
        h.days.dedup();
        if !is_time(&h.from, false) || !is_time(&h.to, true) {
            return Err(wrong("hours", TIMES));
        }
    }
    for d in &mut p.dates {
        d.name = d.name.trim().to_owned();
        if !(1..=64).contains(&d.name.chars().count()) {
            return Err(wrong("dates", "Give each day a name of 1 to 64 characters."));
        }
        let day = |s: &str| {
            s.parse::<Date>()
                .ok()
                .filter(|p| p.to_string() == s)
                .ok_or_else(|| wrong("dates", "Enter dates as YYYY-MM-DD."))
        };
        let first = day(&d.first)?;
        let last = match &d.last {
            Some(l) => day(l)?,
            None => first,
        };
        if last < first {
            return Err(wrong("dates", "The last day is before the first."));
        }
        if d.every_year && last.year() - first.year() > 1 {
            return Err(wrong("dates", "Days that come every year last less than a year."));
        }
        d.last = Some(last.to_string());
        let fine = match (&d.from, &d.to) {
            (None, None) => true,
            (Some(f), Some(t)) => is_time(f, false) && is_time(t, true),
            _ => false,
        };
        if !fine {
            return Err(wrong("dates", TIMES));
        }
    }
    Ok(p)
}

fn as_json<T: Serialize>(v: &T) -> Result<Value, StoreError> {
    serde_json::to_value(v).map_err(|e| StoreError::Query(sqlx::Error::Protocol(e.to_string())))
}

/// The time period service.
#[derive(Debug)]
pub struct TimePeriods<'a> {
    /// The database.
    pub store: &'a Store,
    /// Now (Unix seconds).
    pub now: i64,
}

impl TimePeriods<'_> {
    /// Every period, built-in ones first.
    pub async fn list(&self) -> Result<Vec<TimePeriodView>, TimePeriodError> {
        let mut conn = self.store.pool().acquire().await?;
        Ok(self.all(&mut conn).await?)
    }

    async fn all(&self, conn: &mut PgConnection) -> Result<Vec<TimePeriodView>, StoreError> {
        Ok(store::list(conn, self.now)
            .await?
            .into_iter()
            .map(TimePeriodView::new)
            .collect())
    }

    /// Makes one (`id` `None`) or changes one.
    pub async fn save(
        &self,
        id: Option<i64>,
        input: &TimePeriodInput,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<TimePeriodView, TimePeriodError> {
        let mut conn = self.store.pool().acquire().await?;
        self.save_in(&mut conn, id, input, actor, origin).await
    }

    /// [`Self::save`] on this connection, as part of its transaction if it has one.
    pub(crate) async fn save_in(
        &self,
        conn: &mut PgConnection,
        id: Option<i64>,
        input: &TimePeriodInput,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<TimePeriodView, TimePeriodError> {
        let p = check(input)?;
        let mut tx = conn.begin().await?;
        let all = self.all(&mut tx).await?;
        let was = match id {
            None => None,
            Some(id) => Some(all.iter().find(|x| x.id == id).ok_or(TimePeriodError::NotFound)?),
        };
        if was.is_some_and(|w| w.built_in.as_deref() == Some("always")) {
            return Err(TimePeriodError::Always);
        }
        if let Some(other) = p.outside_of {
            // One step only, so there are no circles.
            let plain = all
                .iter()
                .any(|x| x.id == other && x.outside_of.is_none() && Some(x.id) != id);
            let referred = id.is_some() && all.iter().any(|x| x.outside_of == id);
            if !plain || referred {
                return Err(wrong("outside_of", "Choose a period that has hours of its own."));
            }
        }
        if let Some(zone) = &p.time_zone
            && !folders::is_time_zone(&mut tx, zone).await?
        {
            return Err(wrong(
                "time_zone",
                "Choose a time zone from the list, such as America/Chicago.",
            ));
        }
        let (hours, dates) = (as_json(&p.hours)?, as_json(&p.dates)?);
        let fields = Fields {
            name: &p.name,
            description: &p.description,
            time_zone: p.time_zone.as_deref(),
            outside_of: p.outside_of,
            hours: &hours,
            dates: &dates,
        };
        let saved = match id {
            None => store::insert(&mut tx, &fields).await,
            Some(id) => store::update(&mut tx, id, &fields).await.map(|()| id),
        };
        let saved = saved.map_err(|e| match e.unique_violation() {
            Some(NAME_TAKEN) => TimePeriodError::NameTaken,
            _ => e.into(),
        })?;
        let after = self.all(&mut tx).await?;
        let view = after
            .iter()
            .find(|x| x.id == saved)
            .cloned()
            .ok_or(TimePeriodError::NotFound)?;
        audit::record_change(
            &mut tx,
            actor,
            origin,
            &Change {
                object_type: "time_period",
                object_id: &saved.to_string(),
                action: if was.is_some() {
                    ChangeAction::Update
                } else {
                    ChangeAction::Create
                },
                before: was.map(|w| recorded(w, &all)),
                after: Some(recorded(&view, &after)),
            },
        )
        .await?;
        tx.commit().await?;
        Ok(view)
    }

    /// Deletes one nothing refers to.
    pub async fn delete(&self, id: i64, actor: &Actor, origin: &Origin) -> Result<(), TimePeriodError> {
        let mut conn = self.store.pool().acquire().await?;
        self.delete_in(&mut conn, id, actor, origin).await
    }

    /// [`Self::delete`] on this connection, as part of its transaction if it has one.
    pub(crate) async fn delete_in(
        &self,
        conn: &mut PgConnection,
        id: i64,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<(), TimePeriodError> {
        let mut tx = conn.begin().await?;
        let all = self.all(&mut tx).await?;
        let was = all.iter().find(|x| x.id == id).ok_or(TimePeriodError::NotFound)?;
        if was.built_in.is_some() {
            return Err(TimePeriodError::BuiltIn);
        }
        if actions::using(&mut tx, &Uses::TimePeriod(id)).await?.is_some() {
            return Err(TimePeriodError::InUse);
        }
        store::delete(&mut tx, id).await.map_err(|e| {
            if e.foreign_key_violation() {
                TimePeriodError::InUse
            } else {
                e.into()
            }
        })?;
        audit::record_change(
            &mut tx,
            actor,
            origin,
            &Change {
                object_type: "time_period",
                object_id: &id.to_string(),
                action: ChangeAction::Delete,
                before: Some(recorded(was, &all)),
                after: None,
            },
        )
        .await?;
        tx.commit().await?;
        Ok(())
    }
}

/// For the audit log: hours and days in words, and names for ids.
fn recorded(p: &TimePeriodView, all: &[TimePeriodView]) -> Value {
    let hours: Vec<String> = p
        .hours
        .iter()
        .map(|h| {
            let days: Vec<String> = h.days.iter().map(|d| format!("{d:?}")).collect();
            format!("{} {} to {}", days.join(" "), h.from, h.to)
        })
        .collect();
    let dates: Vec<String> = p
        .dates
        .iter()
        .map(|d| {
            let last = d
                .last
                .as_ref()
                .filter(|l| **l != d.first)
                .map_or(String::new(), |l| format!(" to {l}"));
            let every = if d.every_year { " every year" } else { "" };
            let open = match (&d.from, &d.to) {
                (Some(f), Some(t)) => format!(", {f} to {t}"),
                _ => String::new(),
            };
            format!("{} {}{last}{every}{open}", d.name, d.first)
        })
        .collect();
    json!({
        "name": p.name,
        "description": p.description,
        "time_zone": p.time_zone,
        "outside_of": p.outside_of.and_then(|o| all.iter().find(|x| x.id == o)).map(|x| &x.name),
        "hours": hours,
        "dates": dates,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times() {
        assert!(is_time("00:00", false) && is_time("23:59", false) && is_time("24:00", true));
        for bad in ["24:00", "8:00", "08:60", "08", "0a:00", "+8:00", ""] {
            assert!(!is_time(bad, false), "{bad}");
        }
        assert!(!is_time("24:01", true));
    }
}
