//! What an action would have done about a problem of the past (phase 2,
//! D7), without telling anyone: whom it reaches, when, and what stops it.
//! It uses the engine's own rules (`World`), at each moment a step was due,
//! with the people and settings of today.

use std::collections::HashSet;

use sentinel_store::alerts::{self as store, Media, Problem};
use sentinel_store::{Store, StoreError};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use super::World;
use super::actions::{self, ActionError, ActionInput, ConditionKind, Ready};
use crate::access::Scope;
use crate::ingest::rfc3339;
use crate::mail::Mailer;
use crate::settings::Settings;

/// Most entries in an answer.
const MAX_ENTRIES: usize = 50;
/// Most moments looked at.
const MAX_LOOKS: usize = 300;
/// How soon to look again when the conditions do not hold (their hours may
/// begin), in seconds.
const LOOK_AGAIN: i64 = 900;

/// Which action, saved or not, and which problem.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct ReplayInput {
    /// The problem, open or closed.
    pub problem_id: i64,
    /// The action as it is in the editor.
    pub action: ActionInput,
}

/// Someone who would have been told.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct Told {
    /// Name.
    pub name: String,
    /// By which channels.
    pub channels: Vec<String>,
}

/// One moment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct ReplayEntry {
    /// When (RFC 3339).
    pub at: String,
    /// Seconds after the problem opened.
    pub after_seconds: i64,
    /// `problem`, `repeat`, `recovery`, `ticket` when one is opened, or
    /// `wait` when nobody is told yet.
    pub kind: &'static str,
    /// The action's step, from 1.
    pub step: Option<usize>,
    /// Who.
    pub people: Vec<Told>,
    /// Why nobody.
    pub reason: Option<String>,
}

/// What the action would have done.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct Replay {
    /// The problem meets the conditions (at some time while it was open).
    pub matches: bool,
    /// Why nothing happens at all.
    pub reason: Option<String>,
    /// What happens, oldest first.
    pub entries: Vec<ReplayEntry>,
    /// There is more than fits here.
    pub more: bool,
}

fn told(media: &[Media]) -> Vec<Told> {
    let mut out: Vec<(i64, Told)> = Vec::new();
    for m in media {
        match out.iter_mut().find(|(id, _)| *id == m.user_id) {
            Some((_, t)) => t.channels.push(m.channel.clone()),
            None => out.push((
                m.user_id,
                Told {
                    name: m.user.clone(),
                    channels: vec![m.channel.clone()],
                },
            )),
        }
    }
    out.into_iter().map(|(_, t)| t).collect()
}

fn nothing(matches: bool, reason: &str) -> Replay {
    Replay {
        matches,
        reason: Some(reason.to_owned()),
        entries: Vec::new(),
        more: false,
    }
}

/// Works it out. Nothing is saved or sent.
pub async fn replay(
    store_: &Store,
    settings: &Settings,
    mailer: &Mailer,
    scope: &Scope,
    input: &ReplayInput,
    now: i64,
) -> Result<Replay, ActionError> {
    let mut conn = store_.pool().acquire().await?;
    let action = actions::check(&mut conn, &input.action).await?;
    let p = store::problem(&mut conn, input.problem_id, now)
        .await?
        .filter(|p| scope.sees_folder(p.folder_id))
        .ok_or(ActionError::NotFound)?;
    let past = store::past(&mut conn, p.id).await?.ok_or(ActionError::NotFound)?;
    if past.symptom {
        return Ok(nothing(
            true,
            "Another problem caused this one, so people hear of that one.",
        ));
    }
    let a = Ready {
        id: 0,
        action,
        active_since: 0,
    };
    let end = p.closed_at.unwrap_or(now);
    let by_the_clock = a
        .action
        .conditions
        .iter()
        .any(|c| matches!(c.is, ConditionKind::TimePeriod { .. }));

    // When the conditions first hold: that starts the action.
    let (mut looks, mut start) = (0, p.opened_at);
    loop {
        looks += 1;
        let w = World::load(&mut conn, settings, mailer, start).await?;
        if w.matches(&a, &p) {
            break;
        }
        start += LOOK_AGAIN;
        if !by_the_clock || start > end || looks >= MAX_LOOKS {
            return Ok(nothing(false, "The problem does not meet the conditions."));
        }
    }
    let mut run = Run {
        p: &p,
        a: &a,
        acked_at: past.acked_at,
        end,
        looks,
        entries: Vec::new(),
        told: HashSet::new(),
        more: false,
    };
    run.steps(&mut conn, settings, mailer, start).await?;
    if let Some(t) = p.closed_at.filter(|_| a.action.recovery && !run.more) {
        run.recovery(&mut conn, settings, mailer, t).await?;
    }
    Ok(Replay {
        matches: true,
        reason: None,
        entries: run.entries,
        more: run.more,
    })
}

struct Run<'a> {
    p: &'a Problem,
    a: &'a Ready,
    acked_at: Option<i64>,
    end: i64,
    looks: usize,
    entries: Vec<ReplayEntry>,
    told: HashSet<i64>,
    more: bool,
}

impl Run<'_> {
    fn put(
        &mut self,
        at: i64,
        kind: &'static str,
        step: Option<usize>,
        to: &[Media],
        reason: Option<String>,
    ) {
        self.entries.push(ReplayEntry {
            at: rfc3339(at),
            after_seconds: at - self.p.opened_at,
            kind,
            step: step.map(|s| s + 1),
            people: told(to),
            reason,
        });
    }

    async fn steps(
        &mut self,
        conn: &mut sqlx::PgConnection,
        settings: &Settings,
        mailer: &Mailer,
        start: i64,
    ) -> Result<(), StoreError> {
        // (due, step, times done), and whether the wait was mentioned.
        let mut due: Vec<(i64, usize, u32, bool)> = self
            .a
            .action
            .steps
            .iter()
            .enumerate()
            .map(|(i, s)| (start + i64::from(s.after_minutes()) * 60, i, 0, false))
            .collect();
        while let Some(next) = due
            .iter()
            .enumerate()
            .min_by_key(|(_, d)| (d.0, d.1))
            .map(|(i, _)| i)
        {
            let (at, i, done, said) = due.swap_remove(next);
            let Some(s) = self.a.action.steps.get(i) else {
                continue;
            };
            let taken = self.acked_at.is_some_and(|t| t <= at) && !s.when_acknowledged();
            // Closed in the same second: it is over.
            if at > self.end || (at == self.end && self.p.closed_at.is_some()) || taken {
                continue;
            }
            if self.entries.len() >= MAX_ENTRIES || self.looks >= MAX_LOOKS {
                self.more = true;
                return Ok(());
            }
            self.looks += 1;
            if let Some(until) = store::downtime_until(conn, self.p.id, at).await? {
                if !said {
                    self.put(at, "wait", Some(i), &[], Some("It is in downtime.".to_owned()));
                }
                due.push((until.max(at + 1), i, done, true));
                continue;
            }
            let mut w = World::load(conn, settings, mailer, at).await?;
            if !w.matches(self.a, self.p) {
                due.push((at + LOOK_AGAIN, i, done, said));
                continue;
            }
            let Some(s) = s.send() else {
                self.put(at, "ticket", Some(i), &[], None);
                continue;
            };
            let (to, why) = w.reached(conn, s, self.p).await?;
            if to.is_empty() {
                if done == 0 {
                    self.put(at, "wait", Some(i), &[], Some(why.to_owned()));
                }
            } else {
                let again = to.iter().all(|m| self.told.contains(&m.id));
                self.told.extend(to.iter().map(|m| m.id));
                self.put(at, if again { "repeat" } else { "problem" }, Some(i), &to, None);
            }
            if let Some(m) = s
                .repeat_minutes
                .filter(|_| s.repeat_times.is_none_or(|n| done < n))
            {
                due.push((at + i64::from(m) * 60, i, done + 1, false));
            }
        }
        Ok(())
    }

    async fn recovery(
        &mut self,
        conn: &mut sqlx::PgConnection,
        settings: &Settings,
        mailer: &Mailer,
        at: i64,
    ) -> Result<(), StoreError> {
        let mut w = World::load(conn, settings, mailer, at).await?;
        let theirs: Vec<Media> = w
            .media
            .iter()
            .filter(|m| self.told.contains(&m.id))
            .cloned()
            .collect();
        let mut to = Vec::new();
        for m in theirs {
            if w.usable(conn, &m, self.p).await? {
                to.push(m);
            }
        }
        if !to.is_empty() {
            self.put(at, "recovery", None, &to, None);
        }
        Ok(())
    }
}
