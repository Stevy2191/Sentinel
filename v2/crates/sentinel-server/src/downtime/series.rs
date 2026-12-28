//! Recurring downtime (phase 2, C2): daily, weekly, or monthly by weekday,
//! in a time zone. A series is only a plan: [`super::refresh`] makes
//! ordinary downtimes from it a week ahead. Also the calendar, which looks
//! further ahead than that. Developer notes: `v2/docs/dev/downtime.md`.

use std::collections::{BTreeMap, HashMap, HashSet};

use jiff::civil::Date;
use sentinel_store::audit::{self, Actor, AuditEvent, Origin, Outcome};
use sentinel_store::downtime_series::{self as series, Pattern, Series};
use sentinel_store::downtimes::{self as store, Filter, Target};
use sentinel_store::folders;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::PgConnection;
use utoipa::ToSchema;

use super::{
    DowntimeError, Downtimes, Known, TargetInput, TargetView, check_reason, may, refresh, sees,
    service_hosts, target_view, wanted,
};
use crate::host_groups::{HostFacts, HostGroups};
use crate::ingest::rfc3339;
use crate::time_periods::{Day, is_time};

/// The longest stretch the calendar shows at once.
const CALENDAR_MOST: i64 = 100 * 86_400;
/// The most entries of the calendar.
const CALENDAR_ENTRIES: i64 = 2_000;

/// How often a downtime comes back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum Repeats {
    /// Every day.
    Daily,
    /// Every week, on `days`.
    Weekly,
    /// Every month, on the `week`-th of the one day in `days`.
    Monthly,
}

/// A recurring downtime to plan, or what it becomes.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct SeriesRequest {
    /// Why, 1 to 500 characters.
    pub reason: String,
    /// What it is for, 1 to 100 things.
    pub targets: Vec<TargetInput>,
    /// How often.
    pub repeats: Repeats,
    /// Weekly: one or more days. Monthly: one. Daily: none.
    #[serde(default)]
    pub days: Vec<Day>,
    /// Monthly: 1 to 4 (the 2nd Tuesday is 2 with `tue`), or -1 for the
    /// last.
    #[serde(default)]
    pub week: Option<i32>,
    /// From, `HH:MM`.
    pub from: String,
    /// Until, `HH:MM`; `24:00` is midnight. Not after `from`: until that
    /// time the next day.
    pub to: String,
    /// Time zone, e.g. `America/Chicago`; the top folder's when left out.
    #[serde(default)]
    pub time_zone: Option<String>,
    /// The first day it may be on, `YYYY-MM-DD`; today when left out.
    #[serde(default)]
    pub first_day: Option<String>,
    /// The last one; it goes on when left out.
    #[serde(default)]
    pub last_day: Option<String>,
}

/// One time that a series comes back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct NextTime {
    /// The day it begins, in the series' time zone; names it when skipping.
    pub day: String,
    /// Begins (RFC 3339).
    pub starts_at: String,
    /// Ends.
    pub ends_at: String,
}

/// A recurring downtime.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct SeriesView {
    /// Id.
    pub id: i64,
    /// `active` (one of it goes on now), `upcoming` or `ended`.
    pub state: String,
    /// Why.
    pub reason: String,
    /// How often.
    pub repeats: String,
    /// `mon` to `sun`.
    pub days: Vec<String>,
    /// Monthly: 1 to 4, or -1 for the last.
    pub week: Option<i32>,
    /// From, `HH:MM`.
    pub from: String,
    /// Until.
    pub to: String,
    /// Time zone.
    pub time_zone: String,
    /// The first day it may be on.
    pub first_day: String,
    /// The last one.
    pub last_day: Option<String>,
    /// Who planned it.
    pub by: String,
    /// When.
    pub created_at: String,
    /// It does not come back since.
    pub ended_at: Option<String>,
    /// By.
    pub ended_by: Option<String>,
    /// The downtime of it that goes on now.
    pub active_id: Option<i64>,
    /// The next time, skipped ones left out.
    pub next: Option<NextTime>,
    /// What it is for.
    pub targets: Vec<TargetView>,
    /// Whole hosts it is for now.
    pub hosts: i64,
    /// Single services it is for now.
    pub services: i64,
    /// You may change and end it.
    pub can_change: bool,
}

/// Something on the calendar.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct CalendarEntry {
    /// The downtime; null for a time of a series that is more than a week
    /// away.
    pub id: Option<i64>,
    /// The series it is from.
    pub series_id: Option<i64>,
    /// The day in the series, to skip it.
    pub series_day: Option<String>,
    /// `upcoming`, `active`, `ended` or `canceled`.
    pub state: String,
    /// Begins (RFC 3339).
    pub starts_at: String,
    /// Ends, or ended early.
    pub ends_at: String,
    /// Why.
    pub reason: String,
    /// Who planned it.
    pub by: String,
    /// What it is for.
    pub targets: Vec<TargetView>,
}

/// The calendar between two moments.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Calendar {
    /// Downtimes, by when they begin.
    pub items: Vec<CalendarEntry>,
    /// There were more than 2,000; the rest is left out.
    pub more: bool,
}

/// What downtimes held back lately.
#[derive(Debug, Clone, Copy, Serialize, ToSchema)]
pub struct DowntimeSummary {
    /// The last this many days.
    pub days: i64,
    /// Downtimes that went on in them.
    pub downtimes: i64,
    /// Problems that opened in one of those.
    pub problems: i64,
    /// Of those, how many were still open when it was over, so that people
    /// were told then.
    pub told_after: i64,
}

fn day_key(d: Day) -> &'static str {
    match d {
        Day::Mon => "mon",
        Day::Tue => "tue",
        Day::Wed => "wed",
        Day::Thu => "thu",
        Day::Fri => "fri",
        Day::Sat => "sat",
        Day::Sun => "sun",
    }
}

/// A date as `YYYY-MM-DD`.
pub(super) fn is_day(s: &str) -> bool {
    s.parse::<Date>()
        .is_ok_and(|d| d.to_string() == s && (2000..=2200).contains(&d.year()))
}

/// Checks when it comes back; the time zone and today come from the
/// database. Pure.
fn pattern(r: &SeriesRequest, zone: String, today: String) -> Result<Pattern, BTreeMap<String, String>> {
    let mut e = BTreeMap::new();
    let mut wrong = |field: &str, why: &str| {
        e.entry(field.to_owned()).or_insert_with(|| why.to_owned());
    };
    let mut days = r.days.clone();
    days.sort_by_key(|d| *d as u8);
    days.dedup();
    let mut week = None;
    match r.repeats {
        Repeats::Daily => days.clear(),
        Repeats::Weekly if days.is_empty() => wrong("days", "Choose at least one day."),
        Repeats::Weekly => {}
        Repeats::Monthly => {
            if days.len() != 1 {
                wrong("days", "Choose one day of the week.");
            }
            week = r.week.filter(|w| matches!(w, 1..=4 | -1));
            if week.is_none() {
                wrong("week", "Choose the 1st, 2nd, 3rd, 4th or last.");
            }
        }
    }
    if !is_time(&r.from, false) {
        wrong("from", "Enter a time as HH:MM.");
    }
    if !is_time(&r.to, true) {
        wrong("to", "Enter a time as HH:MM.");
    }
    let given = |s: &Option<String>| {
        s.as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    };
    let first_day = given(&r.first_day).unwrap_or(today);
    let last_day = given(&r.last_day);
    if !is_day(&first_day) {
        wrong("first_day", "Enter a date as YYYY-MM-DD.");
    }
    if let Some(last) = &last_day {
        if !is_day(last) {
            wrong("last_day", "Enter a date as YYYY-MM-DD.");
        } else if *last < first_day {
            wrong("last_day", "The last day is before the first.");
        }
    }
    if !e.is_empty() {
        return Err(e);
    }
    Ok(Pattern {
        repeats: match r.repeats {
            Repeats::Daily => "daily",
            Repeats::Weekly => "weekly",
            Repeats::Monthly => "monthly",
        }
        .to_owned(),
        days: days.into_iter().map(|d| day_key(d).to_owned()).collect(),
        week,
        from: r.from.clone(),
        to: r.to.clone(),
        time_zone: zone,
        first_day,
        last_day,
    })
}

/// What it takes to show series: what they are for, and to whom.
struct Shown {
    known: Known,
    of_service: HashMap<i64, (i64, String)>,
    facts: HashMap<i64, HostFacts>,
    hosts: HashSet<i64>,
    targets: HashMap<i64, Vec<Target>>,
}

impl Downtimes<'_> {
    async fn shown(&self, conn: &mut PgConnection, rows: &[Series]) -> Result<Shown, DowntimeError> {
        let ids: Vec<i64> = rows.iter().map(|s| s.id).collect();
        let mut targets: HashMap<i64, Vec<Target>> = HashMap::new();
        for (id, t) in series::targets(conn, &ids).await? {
            targets.entry(id).or_default().push(t);
        }
        let known = Known::load(conn, self.access).await?;
        let of_service = service_hosts(conn, targets.values().flatten()).await?;
        let by_name = |t: &Target| matches!(t.kind.as_str(), "host" | "service");
        let facts = if targets.values().flatten().all(by_name) {
            HashMap::new()
        } else {
            HostGroups::facts(conn).await.map_err(super::as_store)?
        };
        Ok(Shown {
            hosts: known.hosts.keys().copied().collect(),
            known,
            of_service,
            facts,
            targets,
        })
    }

    /// Series this person may see, and how to show them.
    async fn visible(
        &self,
        conn: &mut PgConnection,
        id: Option<i64>,
        ended: Option<bool>,
        folder: Option<i64>,
    ) -> Result<Vec<(Series, SeriesView)>, DowntimeError> {
        let rows = series::list(conn, id, ended, self.now).await?;
        if rows.is_empty() {
            return Ok(Vec::new());
        }
        let there = super::below(conn, folder).await?;
        let mut x = self.shown(conn, &rows).await?;
        let scope = &self.access.scope;
        let mut out = Vec::with_capacity(rows.len());
        for s in rows {
            let own = x.targets.remove(&s.id).unwrap_or_default();
            let refs: Vec<&Target> = own.iter().collect();
            let places: Vec<(i64, String)> = wanted(&refs, &x.facts, &x.hosts, &x.of_service)
                .into_iter()
                .filter(|(h, _)| scope.is_all() || x.known.sees(scope, *h))
                .collect();
            let is_seen = |t: &Target| sees(&x.known, scope, &x.of_service, t);
            if !scope.is_all() && places.is_empty() && !own.iter().any(is_seen) {
                continue;
            }
            if let Some(there) = &there {
                let is_there = |h: &i64| x.known.hosts.get(h).is_some_and(|h| there.contains(&h.folder_id));
                if !places.iter().any(|(h, _)| is_there(h))
                    && !own
                        .iter()
                        .any(|t| t.kind == "folder" && there.contains(&t.ref_id))
                {
                    continue;
                }
            }
            let state = if s.active_id.is_some() {
                "active"
            } else if s.next.is_some() {
                "upcoming"
            } else {
                "ended"
            };
            let hosts = places.iter().filter(|(_, service)| service.is_empty()).count();
            let view = SeriesView {
                id: s.id,
                state: state.to_owned(),
                reason: s.reason.clone(),
                repeats: s.pattern.repeats.clone(),
                days: s.pattern.days.clone(),
                week: s.pattern.week,
                from: s.pattern.from.clone(),
                to: s.pattern.to.clone(),
                time_zone: s.pattern.time_zone.clone(),
                first_day: s.pattern.first_day.clone(),
                last_day: s.pattern.last_day.clone(),
                by: s.author.clone(),
                created_at: rfc3339(s.created_at),
                ended_at: s.ended_at.map(rfc3339),
                ended_by: s.ended_by.clone(),
                active_id: s.active_id,
                next: s.next.as_ref().map(|n| NextTime {
                    day: n.day.clone(),
                    starts_at: rfc3339(n.starts_at),
                    ends_at: rfc3339(n.ends_at),
                }),
                can_change: s.ended_at.is_none()
                    && own.iter().all(|t| may(&x.known, self.access, &x.of_service, t)),
                targets: own.iter().map(|t| target_view(t, is_seen(t))).collect(),
                hosts: i64::try_from(hosts).unwrap_or(i64::MAX),
                services: i64::try_from(places.len() - hosts).unwrap_or(i64::MAX),
            };
            out.push((s, view));
        }
        Ok(out)
    }

    /// Recurring downtimes: those that still come back, or those that
    /// ended; only those for something in `folder` or below it, if given.
    pub async fn series(&self, ended: bool, folder: Option<i64>) -> Result<Vec<SeriesView>, DowntimeError> {
        let mut conn = self.store.pool().acquire().await?;
        let rows = self.visible(&mut conn, None, Some(ended), folder).await?;
        Ok(rows.into_iter().map(|(_, v)| v).collect())
    }

    /// One recurring downtime.
    pub async fn one_series(&self, id: i64) -> Result<SeriesView, DowntimeError> {
        let mut conn = self.store.pool().acquire().await?;
        let mut rows = self.visible(&mut conn, Some(id), None, None).await?;
        rows.pop().map(|(_, v)| v).ok_or(DowntimeError::NotFound)
    }

    async fn check_series(
        &self,
        conn: &mut PgConnection,
        r: &SeriesRequest,
        was: Option<&Series>,
    ) -> Result<(Pattern, String), DowntimeError> {
        let zone = match r.time_zone.as_deref().map(str::trim).filter(|z| !z.is_empty()) {
            Some(z) => z.to_owned(),
            None => folders::top_time_zone(conn).await?,
        };
        if !folders::is_time_zone(conn, &zone).await? {
            return Err(super::wrong(
                "time_zone",
                "Choose a time zone from the list, such as America/Chicago.",
            ));
        }
        let first = match was {
            Some(s) => s.pattern.first_day.clone(),
            None => series::today(conn, &zone, self.now).await?,
        };
        let reason = check_reason(&r.reason);
        match (pattern(r, zone, first), reason) {
            (Ok(p), Ok(reason)) => Ok((p, reason)),
            (p, reason) => {
                let mut e = p.err().unwrap_or_default();
                if let Err(why) = reason {
                    e.insert("reason".to_owned(), why.to_owned());
                }
                Err(DowntimeError::Invalid(e))
            }
        }
    }

    /// Refuses a series that would never come back, which is likely a
    /// mistake.
    async fn comes_back(&self, conn: &mut PgConnection, id: i64) -> Result<(), DowntimeError> {
        let s = series::list(conn, Some(id), None, self.now).await?;
        if s.first()
            .is_some_and(|s| s.next.is_some() || s.active_id.is_some())
        {
            Ok(())
        } else {
            Err(super::wrong(
                "last_day",
                "There is no such day before the last one.",
            ))
        }
    }

    /// Plans a recurring downtime.
    pub async fn create_series(
        &self,
        r: &SeriesRequest,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<SeriesView, DowntimeError> {
        let mut tx = self.store.pool().begin().await?;
        store::lock(&mut tx).await?;
        let (p, reason) = self.check_series(&mut tx, r, None).await?;
        let targets = self.check_targets(&mut tx, &r.targets).await?;
        let id = series::insert(&mut tx, &p, &reason, actor, self.now).await?;
        series::replace_targets(&mut tx, id, &targets).await?;
        refresh(&mut tx, self.now).await?;
        self.comes_back(&mut tx, id).await?;
        record(&mut tx, actor, origin, "create", id, &p, &reason, &targets).await?;
        tx.commit().await?;
        self.one_series(id).await
    }

    /// Locks a series this person may change.
    async fn open_series(
        &self,
        conn: &mut PgConnection,
        id: i64,
    ) -> Result<(Series, Vec<Target>), DowntimeError> {
        store::lock(conn).await?;
        let (s, _) = self
            .visible(conn, Some(id), None, None)
            .await?
            .pop()
            .ok_or(DowntimeError::NotFound)?;
        let targets: Vec<Target> = series::targets(conn, &[id])
            .await?
            .into_iter()
            .map(|(_, t)| t)
            .collect();
        let known = Known::load(conn, self.access).await?;
        self.allowed(conn, &known, &targets).await?;
        if s.ended_at.is_some() {
            return Err(DowntimeError::Over);
        }
        Ok((s, targets))
    }

    /// Changes a series from its next time on. One that goes on now stays
    /// as it is, and skipped days stay skipped.
    pub async fn update_series(
        &self,
        id: i64,
        r: &SeriesRequest,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<SeriesView, DowntimeError> {
        let mut tx = self.store.pool().begin().await?;
        let (s, _) = self.open_series(&mut tx, id).await?;
        let (p, reason) = self.check_series(&mut tx, r, Some(&s)).await?;
        let targets = self.check_targets(&mut tx, &r.targets).await?;
        series::replace_targets(&mut tx, id, &targets).await?;
        series::update(&mut tx, id, &p, &reason, self.now).await?;
        refresh(&mut tx, self.now).await?;
        self.comes_back(&mut tx, id).await?;
        record(&mut tx, actor, origin, "update", id, &p, &reason, &targets).await?;
        tx.commit().await?;
        self.one_series(id).await
    }

    /// Ends a series: it does not come back. One that goes on now stays,
    /// and can be ended by itself.
    pub async fn end_series(
        &self,
        id: i64,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<SeriesView, DowntimeError> {
        let mut tx = self.store.pool().begin().await?;
        let (s, targets) = self.open_series(&mut tx, id).await?;
        series::end(&mut tx, id, self.now, &actor.name).await?;
        record(&mut tx, actor, origin, "end", id, &s.pattern, &s.reason, &targets).await?;
        tx.commit().await?;
        self.one_series(id).await
    }

    /// Skips one day of a series, or takes that back. The day must be one
    /// it comes back on, and still to come.
    pub async fn skip_day(
        &self,
        id: i64,
        day: &str,
        skip: bool,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<SeriesView, DowntimeError> {
        if !is_day(day) {
            return Err(super::wrong("day", "Enter a date as YYYY-MM-DD."));
        }
        let mut tx = self.store.pool().begin().await?;
        let (s, targets) = self.open_series(&mut tx, id).await?;
        let mut made = series::made(&mut tx, id, day).await?;
        if made.is_none() && skip {
            series::make(&mut tx, Some((id, day)), self.now).await?;
            refresh(&mut tx, self.now).await?;
            made = series::made(&mut tx, id, day).await?;
        }
        match made {
            Some((_, starts, _)) if starts <= self.now => {
                return Err(super::wrong("day", "That one has already begun."));
            }
            Some((downtime, starts, false)) if skip => {
                self.close(&mut tx, downtime, starts, &actor.name).await?;
            }
            Some((downtime, _, true)) if !skip => {
                series::forget(&mut tx, downtime).await?;
                refresh(&mut tx, self.now).await?;
            }
            None if skip => {
                return Err(super::wrong("day", "It does not come back on that day."));
            }
            // As asked already.
            _ => return self.one_series(id).await,
        }
        let what = if skip { "skip" } else { "unskip" };
        audit::audit(
            &mut tx,
            actor,
            origin,
            &AuditEvent {
                action: &format!("downtime_series.{what}"),
                outcome: Outcome::Success,
                target: Some(("downtime_series", &id.to_string())),
                detail: json!({ "about": names(&targets), "reason": s.reason, "day": day }),
            },
        )
        .await?;
        tx.commit().await?;
        self.one_series(id).await
    }

    /// Downtimes between two moments (Unix seconds), recurring ones
    /// included, however far away.
    pub async fn calendar(&self, from: i64, until: i64) -> Result<Calendar, DowntimeError> {
        if until <= from || until - from > CALENDAR_MOST {
            return Err(super::wrong(
                "to",
                "Choose a time after the start, at most 100 days later.",
            ));
        }
        let f = Filter {
            between: Some((from, until)),
            ..Filter::default()
        };
        let (rows, total) = self.list(&f, None, CALENDAR_ENTRIES, 0).await?;
        let mut items: Vec<CalendarEntry> = rows
            .into_iter()
            .map(|d| CalendarEntry {
                id: Some(d.id),
                series_id: d.series_id,
                series_day: d.series_day,
                ends_at: match d.ended_at {
                    Some(at) if d.state != "canceled" => at,
                    _ => d.ends_at,
                },
                state: d.state,
                starts_at: d.starts_at,
                reason: d.reason,
                by: d.by,
                targets: d.targets,
            })
            .collect();
        let mut conn = self.store.pool().acquire().await?;
        let views: HashMap<i64, SeriesView> = self
            .visible(&mut conn, None, Some(false), None)
            .await?
            .into_iter()
            .map(|(s, v)| (s.id, v))
            .collect();
        let ids: Vec<i64> = views.keys().copied().collect();
        let later = series::to_come(&mut conn, &ids, (from, until), self.now, CALENDAR_ENTRIES + 1).await?;
        for o in later {
            let Some(s) = views.get(&o.series_id) else {
                continue;
            };
            items.push(CalendarEntry {
                id: None,
                series_id: Some(o.series_id),
                series_day: Some(o.day),
                state: "upcoming".to_owned(),
                starts_at: rfc3339(o.starts_at),
                ends_at: rfc3339(o.ends_at),
                reason: s.reason.clone(),
                by: s.by.clone(),
                targets: s.targets.clone(),
            });
        }
        // RFC 3339 in UTC sorts as text.
        items.sort_by(|a, b| (&a.starts_at, a.id, a.series_id).cmp(&(&b.starts_at, b.id, b.series_id)));
        let most = usize::try_from(CALENDAR_ENTRIES).unwrap_or(usize::MAX);
        let more = total > CALENDAR_ENTRIES || items.len() > most;
        items.truncate(most);
        Ok(Calendar { items, more })
    }

    /// What downtimes held back in the last `days` days.
    pub async fn summary(&self, days: i64) -> Result<DowntimeSummary, DowntimeError> {
        let mut conn = self.store.pool().acquire().await?;
        let since = self.now - days * 86_400;
        let s = series::summary(&mut conn, self.scope().as_deref(), since, self.now).await?;
        Ok(DowntimeSummary {
            days,
            downtimes: s.downtimes,
            problems: s.problems,
            told_after: s.told_after,
        })
    }
}

fn names(targets: &[Target]) -> Vec<&str> {
    targets.iter().map(|t| t.name.as_str()).collect()
}

/// `Every month on the 2nd Tue, 22:00 to 02:00, America/Chicago`. Pure.
fn in_words(p: &Pattern) -> String {
    let title = |d: &String| {
        let mut c = d.chars();
        c.next()
            .map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
    };
    let days: Vec<String> = p.days.iter().map(title).collect();
    let days = days.join(", ");
    let when = match (p.repeats.as_str(), p.week) {
        ("daily", _) => "Every day".to_owned(),
        ("weekly", _) => format!("Every week on {days}"),
        (_, week) => {
            let nth = match week {
                Some(1) => "1st",
                Some(2) => "2nd",
                Some(3) => "3rd",
                Some(4) => "4th",
                _ => "last",
            };
            format!("Every month on the {nth} {days}")
        }
    };
    let last = p
        .last_day
        .as_ref()
        .map_or_else(String::new, |d| format!(", until {d}"));
    format!("{when}, {} to {}, {}{last}", p.from, p.to, p.time_zone)
}

#[allow(clippy::too_many_arguments)] // one caller's worth of facts, used thrice
async fn record(
    conn: &mut PgConnection,
    actor: &Actor,
    origin: &Origin,
    what: &str,
    id: i64,
    p: &Pattern,
    reason: &str,
    targets: &[Target],
) -> Result<(), DowntimeError> {
    audit::audit(
        conn,
        actor,
        origin,
        &AuditEvent {
            action: &format!("downtime_series.{what}"),
            outcome: Outcome::Success,
            target: Some(("downtime_series", &id.to_string())),
            detail: json!({ "about": names(targets), "reason": reason, "when": in_words(p) }),
        },
    )
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(change: impl FnOnce(&mut SeriesRequest)) -> SeriesRequest {
        let mut r = SeriesRequest {
            reason: "Patch Tuesday".to_owned(),
            targets: Vec::new(),
            repeats: Repeats::Monthly,
            days: vec![Day::Tue],
            week: Some(2),
            from: "22:00".to_owned(),
            to: "02:00".to_owned(),
            time_zone: None,
            first_day: None,
            last_day: None,
        };
        change(&mut r);
        r
    }

    fn check(r: &SeriesRequest) -> Result<Pattern, Vec<String>> {
        pattern(r, "America/Chicago".to_owned(), "2026-12-24".to_owned()).map_err(|e| e.into_keys().collect())
    }

    #[test]
    fn patterns_are_checked() {
        let p = check(&request(|_| {})).expect("fine");
        assert_eq!((p.first_day.as_str(), p.week), ("2026-12-24", Some(2)));
        let refused = |change: fn(&mut SeriesRequest)| check(&request(change)).expect_err("refused");
        assert_eq!(refused(|r| r.days = vec![Day::Tue, Day::Wed]), ["days"]);
        assert_eq!(refused(|r| r.week = Some(5)), ["week"]);
        assert_eq!(refused(|r| r.from = "24:00".to_owned()), ["from"]);
        assert_eq!(refused(|r| r.to = "2:00".to_owned()), ["to"]);
        assert_eq!(
            refused(|r| r.first_day = Some("2026-02-30".to_owned())),
            ["first_day"]
        );
        assert_eq!(
            refused(|r| r.last_day = Some("2026-12-23".to_owned())),
            ["last_day"]
        );
        let weekly = |days: Vec<Day>| {
            check(&request(|r| {
                r.repeats = Repeats::Weekly;
                r.days = days;
            }))
        };
        assert_eq!(weekly(Vec::new()), Err(vec!["days".to_owned()]));
        let p = weekly(vec![Day::Sun, Day::Mon, Day::Sun]).expect("fine");
        assert_eq!((p.days, p.week), (vec!["mon".to_owned(), "sun".to_owned()], None));
        let p = check(&request(|r| r.repeats = Repeats::Daily)).expect("fine");
        assert_eq!((p.days, p.week), (Vec::new(), None));
    }

    #[test]
    fn patterns_read_well() {
        let p = check(&request(|_| {})).expect("fine");
        assert_eq!(
            in_words(&p),
            "Every month on the 2nd Tue, 22:00 to 02:00, America/Chicago"
        );
        let p = check(&request(|r| {
            r.repeats = Repeats::Weekly;
            r.days = vec![Day::Sat, Day::Sun];
            r.last_day = Some("2027-06-30".to_owned());
        }))
        .expect("fine");
        assert_eq!(
            in_words(&p),
            "Every week on Sat, Sun, 22:00 to 02:00, America/Chicago, until 2027-06-30"
        );
    }

    #[test]
    fn days_are_dates() {
        assert!(
            is_day("2028-02-29") && !is_day("2027-02-29") && !is_day("2027-2-9") && !is_day("9999-01-01")
        );
    }
}
