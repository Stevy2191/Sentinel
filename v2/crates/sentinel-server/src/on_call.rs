//! On-call (phase 3, I5): the people of a user group take turns, and an
//! alert step for "whoever is on call" reaches one of them instead of the
//! whole group. It is off until someone turns it on, and whenever nobody is
//! on duty or that person cannot be reached, the whole group is told.
//! Developer notes: `v2/docs/dev/on-call.md`; user-facing:
//! `v2/help/on-call.md`.

use std::collections::HashMap;

use jiff::Timestamp;
use sentinel_store::audit::{self, Actor, Change, ChangeAction, Origin};
use sentinel_store::on_call::{self as store, Cover, Rotation, Turn};
use sentinel_store::{Store, StoreError, folders};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::PgConnection;
use utoipa::ToSchema;

use crate::ingest::rfc3339;
use crate::settings::{SettingDef, Settings, SettingsError};
use crate::user_groups::{self, GroupMember, UserGroupView};

/// Whether steps for "whoever is on call" go to one person.
pub const SETTING: &str = "on_call.enabled";
/// How many turns the plan shows ahead.
const AHEAD: usize = 8;
const DAY: i64 = 86_400;
/// The longest cover.
const MAX_COVER: i64 = 366 * DAY;

/// What people set.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct RotationInput {
    /// The ids of people in the group, in the order of their turns (1 to
    /// 50).
    pub people: Vec<i64>,
    /// Days in a turn, 1 to 90; 7 is a week.
    pub every_days: i32,
    /// The first turn begins on this day, such as `2026-12-28`.
    pub starts_on: String,
    /// The time of day when turns change, such as `08:00`.
    pub handover: String,
    /// Time zone; null: the server's.
    #[serde(default)]
    pub time_zone: Option<String>,
}

/// Someone who takes over for a while.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct CoverInput {
    /// Someone in the group.
    pub user_id: i64,
    /// Begins (RFC 3339).
    pub starts_at: String,
    /// Ends (RFC 3339), at most a year later.
    pub ends_at: String,
}

/// A stretch of time with one person on duty.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct DutyView {
    /// Who.
    pub user_id: i64,
    /// Their name; null when the account is gone.
    pub name: Option<String>,
    /// The account is gone, turned off or no longer in the group, so the
    /// whole group is told instead.
    pub absent: bool,
    /// Begins (RFC 3339).
    pub starts_at: String,
    /// Ends (RFC 3339).
    pub ends_at: String,
    /// They stand in for someone: the cover's id.
    pub cover_id: Option<i64>,
}

/// The turns of one group.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct RotationView {
    /// The user group.
    pub group_id: i64,
    /// Its name.
    pub group: String,
    /// The order of the turns.
    pub people: Vec<i64>,
    /// Days in a turn.
    pub every_days: i32,
    /// The day of the first turn.
    pub starts_on: String,
    /// When turns change.
    pub handover: String,
    /// Its own time zone, if not the server's.
    pub time_zone: Option<String>,
    /// Who is on duty now and next. The first one may not have begun.
    pub plan: Vec<DutyView>,
    /// Who takes over and when, now and later.
    pub covers: Vec<DutyView>,
}

/// On-call.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct OnCallView {
    /// It is turned on (the setting `on_call.enabled`).
    pub enabled: bool,
    /// The groups that take turns, by name.
    pub rotations: Vec<RotationView>,
}

/// Why a change was refused.
#[derive(Debug, thiserror::Error)]
pub enum OnCallError {
    /// No such thing.
    #[error("{0} was not found.")]
    NotFound(&'static str),
    /// A field is wrong: (field, message).
    #[error("{1}")]
    Invalid(&'static str, &'static str),
    /// Two covers at the same time.
    #[error("Someone already covers a part of that time. Remove that first.")]
    Overlap,
    /// Reading the setting failed.
    #[error(transparent)]
    Settings(#[from] SettingsError),
    /// Database failure.
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl From<sqlx::Error> for OnCallError {
    fn from(e: sqlx::Error) -> Self {
        Self::Store(e.into())
    }
}

/// Whether on-call is turned on.
pub async fn enabled(settings: &Settings) -> Result<bool, SettingsError> {
    let Some(def) = SettingDef::find(SETTING) else {
        return Ok(false);
    };
    Ok(settings.get(def).await?.as_bool() == Some(true))
}

/// One group's turns with its covers laid over them: who is on duty when,
/// and by which cover. Turns and covers are in order. Pure.
fn plan(turns: &[Turn], covers: &[Cover]) -> Vec<(Turn, Option<i64>)> {
    let mut out: Vec<(Turn, Option<i64>)> = Vec::new();
    for t in turns {
        let mut at = t.starts_at;
        for c in covers {
            let c = &c.turn;
            if c.ends_at <= at || c.starts_at >= t.ends_at {
                continue;
            }
            if c.starts_at > at {
                let rest = Turn {
                    starts_at: at,
                    ends_at: c.starts_at,
                    ..t.clone()
                };
                out.push((rest, None));
            }
            at = c.ends_at;
        }
        if at < t.ends_at {
            let rest = Turn {
                starts_at: at,
                ..t.clone()
            };
            out.push((rest, None));
        }
    }
    out.extend(covers.iter().map(|c| (c.turn.clone(), Some(c.id))));
    out.sort_by_key(|(t, _)| t.starts_at);
    out
}

/// Who is on duty now, by user group. Whether they are still in the group
/// is for the caller to check.
pub(crate) async fn on_duty(conn: &mut PgConnection, now: i64) -> Result<HashMap<i64, i64>, StoreError> {
    let is_now = |t: &Turn| t.starts_at <= now && now < t.ends_at;
    let turns = store::turns(conn, now, now + 1).await?;
    let covers = store::covers(conn, now).await?;
    // Covers come later, so they win.
    Ok(turns
        .into_iter()
        .chain(covers.into_iter().map(|c| c.turn))
        .filter(is_now)
        .map(|t| (t.group_id, t.user_id))
        .collect())
}

fn duty(t: &Turn, cover_id: Option<i64>, members: &[GroupMember]) -> DutyView {
    let who = members.iter().find(|m| m.id == t.user_id);
    DutyView {
        user_id: t.user_id,
        name: who.map(|m| m.name.clone()),
        absent: who.is_none_or(|m| m.disabled),
        starts_at: rfc3339(t.starts_at),
        ends_at: rfc3339(t.ends_at),
        cover_id,
    }
}

/// Everything about on-call.
pub async fn view(store_: &Store, settings: &Settings, now: i64) -> Result<OnCallView, OnCallError> {
    let enabled = enabled(settings).await?;
    let mut conn = store_.pool().acquire().await?;
    Ok(OnCallView {
        enabled,
        rotations: rotations(&mut conn, now).await?,
    })
}

async fn rotations(conn: &mut PgConnection, now: i64) -> Result<Vec<RotationView>, StoreError> {
    let groups = user_groups::list(conn).await?;
    let covers = store::covers(conn, now).await?;
    let mut out = Vec::new();
    let all = store::rotations(conn).await?;
    let longest = all.iter().map(|r| i64::from(r.every_days)).max().unwrap_or(0);
    let ahead = i64::try_from(AHEAD).unwrap_or(0);
    let turns = store::turns(conn, now, now + longest * ahead * DAY).await?;
    for r in all {
        let members = groups
            .iter()
            .find(|g| g.id == r.group_id)
            .map_or(&[][..], |g| &g.members);
        let turns: Vec<Turn> = turns
            .iter()
            .filter(|t| t.group_id == r.group_id)
            .cloned()
            .collect();
        let covers: Vec<Cover> = covers
            .iter()
            .filter(|c| c.turn.group_id == r.group_id)
            .cloned()
            .collect();
        out.push(RotationView {
            plan: plan(&turns, &covers)
                .iter()
                .filter(|(t, _)| t.ends_at > now)
                .take(AHEAD)
                .map(|(t, c)| duty(t, *c, members))
                .collect(),
            covers: covers
                .iter()
                .map(|c| duty(&c.turn, Some(c.id), members))
                .collect(),
            group_id: r.group_id,
            group: r.group,
            people: r.people,
            every_days: r.every_days,
            starts_on: r.starts_on,
            handover: r.handover,
            time_zone: r.time_zone,
        });
    }
    Ok(out)
}

async fn group(conn: &mut PgConnection, id: i64) -> Result<UserGroupView, OnCallError> {
    user_groups::list(conn)
        .await?
        .into_iter()
        .find(|g| g.id == id)
        .ok_or(OnCallError::NotFound("The user group"))
}

async fn rotation(conn: &mut PgConnection, group_id: i64) -> Result<Option<Rotation>, StoreError> {
    let all = store::rotations(conn).await?;
    Ok(all.into_iter().find(|r| r.group_id == group_id))
}

fn name(g: &UserGroupView, id: i64) -> &str {
    g.members
        .iter()
        .find(|m| m.id == id)
        .map_or("someone who left", |m| m.name.as_str())
}

/// For the audit log.
fn recorded(g: &UserGroupView, r: &Rotation) -> Value {
    let people: Vec<&str> = r.people.iter().map(|p| name(g, *p)).collect();
    json!({"group": g.name, "people": people, "every_days": r.every_days, "starts_on": r.starts_on,
           "handover": r.handover, "time_zone": r.time_zone})
}

fn recorded_cover(g: &UserGroupView, t: &Turn) -> Value {
    json!({"group": g.name, "person": name(g, t.user_id), "starts_at": rfc3339(t.starts_at),
           "ends_at": rfc3339(t.ends_at)})
}

async fn check(
    conn: &mut PgConnection,
    g: &UserGroupView,
    input: &RotationInput,
) -> Result<Rotation, OnCallError> {
    use OnCallError::Invalid;
    let people = &input.people;
    if people.is_empty() || people.len() > 50 {
        return Err(Invalid("people", "Choose 1 to 50 people."));
    }
    if !people.iter().all(|p| g.members.iter().any(|m| m.id == *p)) {
        return Err(Invalid("people", "Choose people of this group."));
    }
    if !(1..=90).contains(&input.every_days) {
        return Err(Invalid("every_days", "Use 1 to 90 days."));
    }
    let day: jiff::civil::Date = input
        .starts_on
        .trim()
        .parse()
        .map_err(|_| Invalid("starts_on", "Enter a date such as 2026-12-28."))?;
    if !(2000..=2100).contains(&day.year()) {
        return Err(Invalid("starts_on", "Enter a date from 2000 to 2100."));
    }
    let at: jiff::civil::Time = input
        .handover
        .trim()
        .parse()
        .map_err(|_| Invalid("handover", "Enter a time such as 08:00."))?;
    let zone = input
        .time_zone
        .as_deref()
        .map(str::trim)
        .filter(|z| !z.is_empty());
    if let Some(z) = zone
        && !folders::is_time_zone(conn, z).await?
    {
        return Err(Invalid(
            "time_zone",
            "Pick a time zone name such as America/Chicago.",
        ));
    }
    Ok(Rotation {
        group_id: g.id,
        group: g.name.clone(),
        people: people.clone(),
        every_days: input.every_days,
        starts_on: day.to_string(),
        handover: format!("{:02}:{:02}", at.hour(), at.minute()),
        time_zone: zone.map(str::to_owned),
    })
}

/// Sets the turns of a group.
pub async fn save(
    store_: &Store,
    group_id: i64,
    input: &RotationInput,
    actor: &Actor,
    origin: &Origin,
) -> Result<RotationView, OnCallError> {
    let mut tx = store_.pool().begin().await?;
    let g = group(&mut tx, group_id).await?;
    let r = check(&mut tx, &g, input).await?;
    let was = rotation(&mut tx, group_id).await?;
    store::save(&mut tx, &r).await?;
    audit::record_change(
        &mut tx,
        actor,
        origin,
        &Change {
            object_type: "on_call",
            object_id: &group_id.to_string(),
            action: if was.is_some() {
                ChangeAction::Update
            } else {
                ChangeAction::Create
            },
            before: was.as_ref().map(|r| recorded(&g, r)),
            after: Some(recorded(&g, &r)),
        },
    )
    .await?;
    let now = crate::health::now();
    let view = rotations(&mut tx, now)
        .await?
        .into_iter()
        .find(|r| r.group_id == group_id)
        .ok_or(OnCallError::NotFound("The rotation"))?;
    tx.commit().await?;
    Ok(view)
}

/// Ends the turns of a group: the whole group is told again.
pub async fn delete(
    store_: &Store,
    group_id: i64,
    actor: &Actor,
    origin: &Origin,
) -> Result<(), OnCallError> {
    let mut tx = store_.pool().begin().await?;
    let g = group(&mut tx, group_id).await?;
    let was = rotation(&mut tx, group_id)
        .await?
        .ok_or(OnCallError::NotFound("The rotation"))?;
    store::delete(&mut tx, group_id).await?;
    audit::record_change(
        &mut tx,
        actor,
        origin,
        &Change {
            object_type: "on_call",
            object_id: &group_id.to_string(),
            action: ChangeAction::Delete,
            before: Some(recorded(&g, &was)),
            after: None,
        },
    )
    .await?;
    tx.commit().await?;
    Ok(())
}

/// Lets someone take over for a while.
pub async fn add_cover(
    store_: &Store,
    group_id: i64,
    input: &CoverInput,
    now: i64,
    actor: &Actor,
    origin: &Origin,
) -> Result<DutyView, OnCallError> {
    use OnCallError::Invalid;
    let time = |field, text: &str| {
        text.parse::<Timestamp>()
            .map(Timestamp::as_second)
            .map_err(|_| Invalid(field, "Enter a date and time."))
    };
    let (from, to) = (
        time("starts_at", &input.starts_at)?,
        time("ends_at", &input.ends_at)?,
    );
    if to <= from {
        return Err(Invalid("ends_at", "It has to end after it begins."));
    }
    if to <= now {
        return Err(Invalid("ends_at", "That time is over."));
    }
    if to - from > MAX_COVER {
        return Err(Invalid("ends_at", "Use at most a year."));
    }
    let mut tx = store_.pool().begin().await?;
    let g = group(&mut tx, group_id).await?;
    if rotation(&mut tx, group_id).await?.is_none() {
        return Err(OnCallError::NotFound("The rotation"));
    }
    if !g.members.iter().any(|m| m.id == input.user_id) {
        return Err(Invalid("user_id", "Choose someone of this group."));
    }
    let turn = Turn {
        group_id,
        user_id: input.user_id,
        starts_at: from,
        ends_at: to,
    };
    let id = store::add_cover(&mut tx, &turn)
        .await?
        .ok_or(OnCallError::Overlap)?;
    audit::record_change(
        &mut tx,
        actor,
        origin,
        &Change {
            object_type: "on_call_cover",
            object_id: &id.to_string(),
            action: ChangeAction::Create,
            before: None,
            after: Some(recorded_cover(&g, &turn)),
        },
    )
    .await?;
    tx.commit().await?;
    Ok(duty(&turn, Some(id), &g.members))
}

/// Takes a cover away, now or before it began.
pub async fn delete_cover(
    store_: &Store,
    id: i64,
    now: i64,
    actor: &Actor,
    origin: &Origin,
) -> Result<(), OnCallError> {
    let mut tx = store_.pool().begin().await?;
    let cover = store::covers(&mut tx, now)
        .await?
        .into_iter()
        .find(|c| c.id == id)
        .ok_or(OnCallError::NotFound("The cover"))?;
    let g = group(&mut tx, cover.turn.group_id).await?;
    store::delete_cover(&mut tx, id).await?;
    audit::record_change(
        &mut tx,
        actor,
        origin,
        &Change {
            object_type: "on_call_cover",
            object_id: &id.to_string(),
            action: ChangeAction::Delete,
            before: Some(recorded_cover(&g, &cover.turn)),
            after: None,
        },
    )
    .await?;
    tx.commit().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turn(user_id: i64, starts_at: i64, ends_at: i64) -> Turn {
        Turn {
            group_id: 1,
            user_id,
            starts_at,
            ends_at,
        }
    }

    #[test]
    fn covers_lie_over_turns() {
        let turns = [turn(1, 0, 10), turn(2, 10, 20), turn(3, 20, 30)];
        let cover = |id, t| Cover { id, turn: t };
        // Inside a turn, over a handover, and a whole turn.
        let covers = [
            cover(7, turn(9, 2, 4)),
            cover(8, turn(8, 9, 12)),
            cover(9, turn(7, 20, 30)),
        ];
        let got: Vec<(i64, i64, i64, Option<i64>)> = plan(&turns, &covers)
            .into_iter()
            .map(|(t, c)| (t.user_id, t.starts_at, t.ends_at, c))
            .collect();
        assert_eq!(
            got,
            [
                (1, 0, 2, None),
                (9, 2, 4, Some(7)),
                (1, 4, 9, None),
                (8, 9, 12, Some(8)),
                (2, 12, 20, None),
                (7, 20, 30, Some(9)),
            ]
        );
        assert_eq!(plan(&turns, &[]).len(), 3);
    }
}
