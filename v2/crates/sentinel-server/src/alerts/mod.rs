//! Alerts (phase 2, D1 and D3 to D5): who is told of a problem, how, and
//! what happens if nobody responds. [`tick`] works out what is due and puts
//! messages into the outbox; [`deliver`] sends them. Everything they know
//! is in the database, so a restart loses nothing. Developer notes:
//! `v2/docs/dev/alerts.md`; user-facing: `v2/help/alerts.md`.

pub mod ack;
pub mod actions;
mod behind;
pub mod channels;
pub mod deliver;
mod digest;
pub mod email;
mod jokes;
pub mod media;
pub mod message;
pub mod replay;
pub mod says;
pub mod templates;

use std::collections::hash_map::Entry;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::time::Duration;

use sentinel_notify::Outbound;
use sentinel_store::alerts::{self as store, Media, NewMessage, Problem};
use sentinel_store::{Store, StoreError, host_parents, problems, time_periods, user_groups};
use serde::Serialize;
use serde_json::json;
use sqlx::PgConnection;
use utoipa::ToSchema;

use self::actions::{Ready, Recipient, Send, Subject, rank};
use self::message::{Event, Frame};
use self::templates::Texts;
use crate::access::{Access, Scope};
use crate::host_groups::{HostFacts, HostGroups};
use crate::ingest::rfc3339;
use crate::mail::Mailer;
use crate::on_call;
use crate::settings::{SettingDef, Settings};
use crate::tickets::{self, DeskSettings, Place, Started};

/// How often [`tick`] and [`deliver::send_due`] run.
const TICK: Duration = Duration::from_secs(5);

pub(crate) async fn text_setting(settings: &Settings, key: &str) -> Option<String> {
    let v = settings.get(SettingDef::find(key)?).await.ok()?;
    v.as_str().map(str::to_owned).filter(|s| !s.is_empty())
}

async fn number_setting(settings: &Settings, key: &str) -> Option<i64> {
    settings.get(SettingDef::find(key)?).await.ok()?.as_i64()
}

async fn flag(settings: &Settings, key: &str) -> bool {
    let Some(def) = SettingDef::find(key) else {
        return false;
    };
    settings.get(def).await.is_ok_and(|v| v.as_bool() == Some(true))
}

pub(crate) async fn server_name(settings: &Settings) -> String {
    text_setting(settings, "general.server_name")
        .await
        .unwrap_or_else(|| "Sentinel".to_owned())
}

/// Everything about people, channels and actions, read once per [`tick`].
struct World {
    actions: Vec<Ready>,
    media: Vec<Media>,
    members: HashMap<i64, BTreeSet<i64>>,
    /// Who is on duty, by user group; empty while on-call is turned off.
    duty: HashMap<i64, i64>,
    /// Channels that work.
    ready: HashSet<i64>,
    periods: BTreeSet<i64>,
    facts: HashMap<i64, HostFacts>,
    scopes: HashMap<i64, Scope>,
    /// How hosts are connected.
    links: Vec<host_parents::Link>,
    server: String,
    url: Option<String>,
    texts: Texts,
    /// A funny last line is wanted.
    jokes: bool,
    now: i64,
}

impl World {
    async fn load(
        conn: &mut PgConnection,
        settings: &Settings,
        mailer: &Mailer,
        now: i64,
    ) -> Result<Self, StoreError> {
        let as_store = |e: String| StoreError::Query(sqlx::Error::Protocol(e));
        let actions = actions::ready(conn).await?;
        let facts = if actions.iter().any(|a| a.action.needs_facts()) {
            HostGroups::facts(conn)
                .await
                .map_err(|e| as_store(e.to_string()))?
        } else {
            HashMap::new()
        };
        let mut ready = HashSet::new();
        let mut media = store::media(conn, None, now).await?;
        let zone = store::default_time_zone(conn).await?;
        for c in store::channels(conn).await? {
            if c.enabled && channels::not_ready(&c, settings, mailer).await?.is_none() {
                ready.insert(c.id);
            }
            if channels::is_shared(&c) {
                media.push(channels::as_media(&c, &zone));
            }
        }
        let mut members: HashMap<i64, BTreeSet<i64>> = HashMap::new();
        for m in user_groups::members(conn).await? {
            members.entry(m.group_id).or_default().insert(m.user_id);
        }
        // A setting that cannot be read must not hold up alerts: the group is
        // told then.
        let duty = if on_call::enabled(settings).await.unwrap_or(false) {
            on_call::on_duty(conn, now).await?
        } else {
            HashMap::new()
        };
        Ok(Self {
            actions,
            media,
            members,
            duty,
            ready,
            periods: time_periods::list(conn, now)
                .await?
                .into_iter()
                .filter(|p| p.now)
                .map(|p| p.id)
                .collect(),
            facts,
            scopes: HashMap::new(),
            links: host_parents::links(conn).await?,
            server: server_name(settings).await,
            url: text_setting(settings, "general.external_url").await,
            texts: Texts::load(conn).await?,
            jokes: flag(settings, "alerts.jokes").await,
            now,
        })
    }

    fn matches(&self, a: &Ready, p: &Problem) -> bool {
        a.action.matches(&Subject {
            host_id: p.host_id,
            service: &p.service,
            trigger: &p.trigger,
            severity: &p.severity,
            output: &p.output,
            facts: self.facts.get(&p.host_id),
            periods: &self.periods,
        })
    }

    /// Whether a person may see this host. Someone whose access cannot be
    /// read may not. A channel itself (0) hears of whatever the action is
    /// about; administrators decide who reads it.
    async fn sees(&mut self, conn: &mut PgConnection, user: i64, folder: i64) -> Result<bool, StoreError> {
        if user == 0 {
            return Ok(true);
        }
        if let Entry::Vacant(e) = self.scopes.entry(user) {
            e.insert(Access::read(conn, user).await?.scope);
        }
        Ok(self.scopes.get(&user).is_some_and(|s| s.sees_folder(folder)))
    }

    /// The hosts a problem cuts off, those this person may see.
    async fn cut_off(
        &mut self,
        conn: &mut PgConnection,
        user: i64,
        p: &Problem,
    ) -> Result<Vec<String>, StoreError> {
        if p.closed_at.is_none() && crate::moved::headline(&p.service, &p.output).is_some() {
            let mut names = Vec::new();
            for m in sentinel_store::moved::members(conn, p.id).await? {
                if m.until.is_none() && self.sees(conn, user, m.folder_id).await? {
                    names.push(m.name);
                }
            }
            return Ok(names);
        }
        if p.closed_at.is_some() || !p.service.is_empty() || !p.trigger.is_empty() {
            return Ok(Vec::new());
        }
        let mut names = Vec::new();
        for i in behind::cut_off(&self.links, p.host_id, p.opened_at) {
            let Some((folder, name)) = self.links.get(i).map(|l| (l.folder_id, l.host.clone())) else {
                continue;
            };
            if self.sees(conn, user, folder).await? {
                names.push(name);
            }
        }
        Ok(names)
    }

    /// Media that can be used now: the account and the channel work, the
    /// person may see the host and wants messages at this time.
    async fn usable(&mut self, conn: &mut PgConnection, m: &Media, p: &Problem) -> Result<bool, StoreError> {
        Ok(!m.user_disabled
            && m.enabled
            && m.in_hours
            && m.channel_enabled
            && m.send_to.is_some()
            && self.ready.contains(&m.channel_id)
            && self.sees(conn, m.user_id, p.folder_id).await?)
    }

    /// Whom "whoever of this group is on call" stands for now: that person,
    /// or the whole group if a message could not reach them. Someone whose
    /// media are for worse problems only counts as reached.
    async fn on_call(
        &mut self,
        conn: &mut PgConnection,
        group: i64,
        s: &Send,
        p: &Problem,
    ) -> Result<BTreeSet<i64>, StoreError> {
        let members = self.members.get(&group).cloned().unwrap_or_default();
        let Some(person) = self.duty.get(&group).copied().filter(|u| members.contains(u)) else {
            return Ok(members);
        };
        let theirs: Vec<Media> = self
            .media
            .iter()
            .filter(|m| m.user_id == person && s.by(m.channel_id))
            .cloned()
            .collect();
        for m in &theirs {
            if self.usable(conn, m, p).await? {
                return Ok(BTreeSet::from([person]));
            }
        }
        Ok(members)
    }

    /// Whom a step reaches now, one entry per address; when nobody, why.
    async fn reached(
        &mut self,
        conn: &mut PgConnection,
        s: &Send,
        p: &Problem,
    ) -> Result<(Vec<Media>, String), StoreError> {
        let mut on_call = BTreeSet::new();
        for to in &s.to {
            if let Recipient::OnCall { id } = to {
                on_call.extend(self.on_call(conn, *id, s, p).await?);
            }
        }
        let named = |m: &Media| {
            let person = m.user_id != 0;
            let by = s.by(m.channel_id);
            s.to.iter().any(|to| match to {
                Recipient::Everyone => person && by,
                Recipient::Group { id } => by && self.members.get(id).is_some_and(|g| g.contains(&m.user_id)),
                Recipient::OnCall { .. } => by && on_call.contains(&m.user_id),
                Recipient::User { id } => by && *id == m.user_id,
                Recipient::Channel { id } => !person && *id == m.channel_id,
            })
        };
        let theirs: Vec<Media> = self
            .media
            .iter()
            .filter(|m| !m.user_disabled && named(m))
            .cloned()
            .collect();
        // The reason nearest to a message that would have gone out.
        let mut why = (0, "There is nobody to tell.".to_owned());
        let mut because = |rank: u8, reason: String| {
            if rank > why.0 {
                why = (rank, reason);
            }
        };
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for m in theirs {
            if !self.sees(conn, m.user_id, p.folder_id).await? {
                continue;
            }
            let wanted = m.enabled && m.in_hours && rank(&p.severity) >= rank(&m.min_severity);
            if !wanted {
                because(1, "Nobody wants to hear of this now.".to_owned());
            } else if !m.channel_enabled {
                because(3, format!("{} is turned off.", m.channel));
            } else if !self.ready.contains(&m.channel_id) {
                because(3, format!("{} is not set up.", m.channel));
            } else if let Some(to) = &m.send_to {
                if seen.insert((m.channel_id, to.to_lowercase())) {
                    out.push(m);
                }
            } else {
                because(2, "The people to tell have no address.".to_owned());
            }
        }
        Ok((out, why.1))
    }
}

/// Messages of one problem on their way to the outbox.
struct Outbox<'a> {
    problem_links: serde_json::Value,
    problem: &'a Problem,
    title: String,
    /// What each address got already in this round.
    got: HashSet<(i64, &'static str)>,
    times: HashMap<String, String>,
    /// The hosts it cuts off, by who reads about them.
    cut_off: HashMap<i64, Vec<String>>,
    queued: usize,
}

impl<'a> Outbox<'a> {
    fn new(w: &World, problem: &'a Problem) -> Self {
        Self {
            problem_links: json!(templates::links(problem, w.url.as_deref())),
            title: message::title(problem),
            problem,
            got: HashSet::new(),
            times: HashMap::new(),
            cut_off: HashMap::new(),
            queued: 0,
        }
    }

    /// Puts one message into the outbox, unless this person's media got the
    /// same from another action in this round.
    #[allow(clippy::too_many_arguments)]
    async fn put(
        &mut self,
        conn: &mut PgConnection,
        w: &mut World,
        kind: &'static str,
        event: Event<'_>,
        note: &str,
        a: &Ready,
        step: Option<(i32, Option<u32>)>,
        to: &Media,
    ) -> Result<(), StoreError> {
        let p = self.problem;
        // Not "problem" and "repeat" in the same round either.
        let once = if kind == "repeat" { "problem" } else { kind };
        if kind != "update" && !self.got.insert((to.id, once)) {
            return Ok(());
        }
        if !self.times.contains_key(&to.time_zone) {
            let t = store::local_time(conn, p.opened_at, &to.time_zone).await?;
            self.times.insert(to.time_zone.clone(), t);
        }
        if let Entry::Vacant(e) = self.cut_off.entry(to.user_id) {
            e.insert(w.cut_off(conn, to.user_id, p).await?);
        }
        let values = message::values(
            p,
            event,
            &Frame {
                server: &w.server,
                url: w.url.as_deref(),
                now: w.now,
                since: self.times.get(&to.time_zone).map_or("", String::as_str),
                note,
                action: &a.action.name,
                repeats: step.and_then(|(_, r)| r),
                cut_off: self.cut_off.get(&to.user_id).map_or(&[], Vec::as_slice),
            },
        );
        let (subject, body) = w.texts.get(to.channel_id, event.key());
        let (subject, mut body) = message::compose(subject, body, &values);
        if let Some(joke) = jokes::line(p, event, to).filter(|_| w.jokes) {
            body = format!("{}\n\n{joke}", body.trim_end());
        }
        store::queue(
            conn,
            &NewMessage {
                kind,
                problem_id: Some(p.id),
                problem: &self.title,
                severity: Some(&p.severity),
                host_id: Some(p.host_id),
                host: &p.host,
                folder_id: Some(p.folder_id),
                action_id: Some(a.id),
                action: &a.action.name,
                step: step.map(|(n, _)| n),
                subject: &subject,
                body: &body,
                acknowledged: matches!(event, Event::Acknowledged(_)),
                links: self.problem_links.clone(),
                macros: json!(values),
            },
            to,
        )
        .await?;
        self.queued += 1;
        Ok(())
    }
}

/// `[{"name": "Alex", "channels": ["Email"]}]` for the timeline. A channel
/// told itself has no `channels`.
fn people(media: &[Media]) -> serde_json::Value {
    let mut out: Vec<(i64, &str, Vec<&str>)> = Vec::new();
    for m in media {
        if m.user_id == 0 {
            out.push((0, &m.user, vec![]));
            continue;
        }
        match out.iter_mut().find(|(id, ..)| *id == m.user_id) {
            Some((.., channels)) => channels.push(&m.channel),
            None => out.push((m.user_id, &m.user, vec![&m.channel])),
        }
    }
    out.into_iter()
        .map(|(_, name, channels)| json!({"name": name, "channels": channels}))
        .collect()
}

/// Works out what is due now and puts it into the outbox; returns how many
/// messages. Each problem is one transaction, so one that fails does not
/// hold up the others and comes up again next time.
pub async fn tick(
    store_: &Store,
    settings: &Settings,
    mailer: &Mailer,
    now: i64,
) -> Result<usize, StoreError> {
    let mut conn = store_.pool().acquire().await?;
    let work = store::work(&mut conn, now).await?;
    if work.is_empty() {
        return Ok(0);
    }
    let mut world = World::load(&mut conn, settings, mailer, now).await?;
    drop(conn);
    let mut queued = 0;
    for id in work {
        let mut tx = store_.pool().begin().await?;
        match one(&mut tx, &mut world, id, now).await {
            Ok(n) => {
                tx.commit().await?;
                queued += n;
            }
            Err(e) => tracing::error!(problem = id, error = %e, "alerting on a problem failed; trying again"),
        }
    }
    Ok(queued)
}

async fn one(conn: &mut PgConnection, w: &mut World, id: i64, now: i64) -> Result<usize, StoreError> {
    let Some(p) = store::lock_problem(conn, id, now).await? else {
        return Ok(0);
    };
    let mut out = Outbox::new(w, &p);
    let updates = store::take_updates(conn, id).await?;
    if p.closed_at.is_some() {
        over(conn, w, &mut out, now).await?;
        return Ok(out.queued);
    }
    // Nobody hears of it for now, except those who follow it after someone
    // took it.
    let acked = p.pause.as_deref() == Some("acknowledged");
    if p.pause.is_some() && !acked {
        return Ok(0);
    }
    tell_updates(conn, w, &mut out, &updates).await?;

    let known = store::escalations(conn, id).await?;
    for a in w.actions.clone() {
        let due = p.alert_from.is_some_and(|t| a.active_since <= t);
        if due && known.iter().all(|e| e.action_id != a.id) && w.matches(&a, &p) {
            let steps: Vec<(i64, bool)> = a
                .action
                .steps
                .iter()
                .map(|s| (now + i64::from(s.after_minutes()) * 60, s.when_acknowledged()))
                .collect();
            store::start(conn, id, a.id, now, &steps).await?;
        }
    }

    let mut told: HashSet<i64> = store::told(conn, id, false).await?.into_iter().collect();
    let running = store::escalations(conn, id).await?;
    let worse = updates.iter().any(is_worse);
    for step in store::steps(conn, id).await? {
        let due = step.due_at.is_some_and(|t| t <= now);
        // Now it may concern people who only want to hear of worse ones.
        let catch_up = worse && !due && step.done_times > 0;
        let go = (due || catch_up) && (!acked || step.when_acknowledged);
        let action = running
            .iter()
            .find(|e| e.id == step.escalation_id && e.ended_at.is_none())
            .and_then(|e| w.actions.iter().find(|a| a.id == e.action_id))
            .cloned();
        let (true, Some(a)) = (go, action) else {
            continue;
        };
        let Some(s) = usize::try_from(step.step)
            .ok()
            .and_then(|i| a.action.steps.get(i))
        else {
            // The action has fewer steps now.
            store::step_done(conn, step.escalation_id, step.step, None).await?;
            continue;
        };
        // It may have become less severe, or it is after hours.
        if !w.matches(&a, &p) {
            continue;
        }
        let Some(s) = s.send() else {
            if due {
                open_ticket(conn, &p, &a, step.step).await?;
                store::step_done(conn, step.escalation_id, step.step, None).await?;
            }
            continue;
        };
        let (mut to, why) = w.reached(conn, s, &p).await?;
        if catch_up {
            to.retain(|m| !told.contains(&m.id));
        }
        for m in &to {
            let (kind, event) = if told.contains(&m.id) {
                ("repeat", Event::StillOpen(now - p.opened_at))
            } else {
                ("problem", Event::Opened)
            };
            let at = Some((step.step, s.repeat_minutes));
            out.put(conn, w, kind, event, "", &a, at, m).await?;
        }
        told.extend(to.iter().map(|m| m.id));
        if !to.is_empty() || step.done_times == 0 {
            let times = step.done_times + i32::from(due);
            let mut detail = json!({
                "action": a.action.name,
                "step": step.step + 1,
                "times": times,
                "people": people(&to),
            });
            if to.is_empty() {
                detail["reason"] = json!(why);
            }
            detail["last_at"] = json!(rfc3339(now));
            // One entry per step: a problem that stays open for weeks would
            // fill its timeline.
            if step.done_times == 0 || catch_up || !store::note_again(conn, id, &detail).await? {
                problems::add_event(conn, id, "alert", None, "", &detail).await?;
            }
        }
        if catch_up {
            continue;
        }
        let more = s
            .repeat_times
            .is_none_or(|n| u32::try_from(step.done_times).unwrap_or(u32::MAX) < n);
        let next = s.repeat_minutes.filter(|_| more).map(|m| now + i64::from(m) * 60);
        store::step_done(conn, step.escalation_id, step.step, next).await?;
    }
    Ok(out.queued)
}

/// The step that opens a ticket. The timeline hears of the ticket when it is
/// there; here only why there will be none.
async fn open_ticket(conn: &mut PgConnection, p: &Problem, a: &Ready, step: i32) -> Result<(), StoreError> {
    if let Started::NotReady(why) = tickets::start(conn, p.id).await? {
        let detail = json!({"action": a.action.name, "step": step + 1, "times": 1, "people": [],
                            "ticket": true, "reason": why});
        problems::add_event(conn, p.id, "alert", None, "", &detail).await?;
    }
    Ok(())
}

/// The hosts a problem cuts off, whoever may see them.
pub(crate) async fn cut_off_by(conn: &mut PgConnection, p: &Problem) -> Result<Vec<String>, StoreError> {
    if p.closed_at.is_none() && crate::moved::headline(&p.service, &p.output).is_some() {
        let all = sentinel_store::moved::members(conn, p.id).await?;
        let away = all.into_iter().filter(|m| m.until.is_none());
        return Ok(away.map(|m| m.name).collect());
    }
    if p.closed_at.is_some() || !p.service.is_empty() || !p.trigger.is_empty() {
        return Ok(Vec::new());
    }
    let links = host_parents::links(conn).await?;
    Ok(behind::cut_off(&links, p.host_id, p.opened_at)
        .into_iter()
        .filter_map(|i| links.get(i).map(|l| l.host.clone()))
        .collect())
}

/// Where the ticket of a problem goes.
pub(crate) async fn where_to(
    conn: &mut PgConnection,
    p: &Problem,
    set: &DeskSettings,
) -> Result<Option<Place>, StoreError> {
    let facts = if set.routes.iter().any(|r| r.when.needs_facts()) {
        HostGroups::facts(conn)
            .await
            .map_err(|e| StoreError::Query(sqlx::Error::Protocol(e.to_string())))?
    } else {
        HashMap::new()
    };
    let subject = Subject {
        host_id: p.host_id,
        service: &p.service,
        trigger: &p.trigger,
        severity: &p.severity,
        output: &p.output,
        facts: facts.get(&p.host_id),
        periods: &BTreeSet::new(),
    };
    let route = set.routes.iter().find(|r| r.when.holds(&subject));
    Ok(route.map(|r| r.to.clone()).or_else(|| set.otherwise.clone()))
}

/// Whether an update says that the problem got worse. Pure.
fn is_worse(u: &store::Update) -> bool {
    let level = |k: &str| u.detail[k].as_str().and_then(rank);
    u.kind == "severity" && level("to") > level("from")
}

/// Tells those who were told of the problem what happened to it.
async fn tell_updates(
    conn: &mut PgConnection,
    w: &mut World,
    out: &mut Outbox<'_>,
    updates: &[store::Update],
) -> Result<(), StoreError> {
    if updates.is_empty() {
        return Ok(());
    }
    let p = out.problem;
    let told = store::told(conn, p.id, false).await?;
    let running: Vec<i64> = store::escalations(conn, p.id)
        .await?
        .into_iter()
        .filter(|e| e.ended_at.is_none())
        .map(|e| e.action_id)
        .collect();
    for u in updates {
        // The name people know, rather than the sign-in name.
        let known = w.media.iter().find(|m| Some(m.user_id) == u.actor_id);
        let who = known
            .map(|m| m.user.clone())
            .or_else(|| u.actor.clone())
            .unwrap_or_else(|| "Sentinel".to_owned());
        let (key, event) = match u.kind.as_str() {
            "acknowledged" => ("acknowledged", Event::Acknowledged(&who)),
            "comment" => ("comment", Event::Comment(&who)),
            "severity" if is_worse(u) => ("worse", Event::Worse),
            _ => continue,
        };
        let Some(a) = w
            .actions
            .iter()
            .find(|a| running.contains(&a.id) && a.action.updates.iter().any(|x| x == key))
            .cloned()
        else {
            continue;
        };
        // One that falls below a level and comes back got no worse for those
        // who heard of that level before.
        let heard = match event {
            Event::Worse => store::told_severities(conn, p.id).await?,
            _ => Vec::new(),
        };
        let news = |m: &Media| {
            let before = heard.iter().filter(|(id, _)| *id == m.id);
            before.map(|(_, s)| rank(s)).max() < Some(rank(&p.severity))
        };
        let to: Vec<Media> = w
            .media
            .iter()
            .filter(|m| told.contains(&m.id) && Some(m.user_id) != u.actor_id && news(m))
            .cloned()
            .collect();
        for m in &to {
            if w.usable(conn, m, p).await? {
                // Sentinel's own severity changes carry what the check said,
                // which the message has anyway.
                let note = if u.actor.is_some() { u.text.as_str() } else { "" };
                out.put(conn, w, "update", event, note, &a, None, m).await?;
            }
        }
    }
    Ok(())
}

/// Tells those whose message went out that the problem is over; the others
/// need not hear of it at all.
async fn over(
    conn: &mut PgConnection,
    w: &mut World,
    out: &mut Outbox<'_>,
    now: i64,
) -> Result<(), StoreError> {
    let p = out.problem;
    store::cancel(conn, p.id).await?;
    let told = store::told(conn, p.id, true).await?;
    let action = store::escalations(conn, p.id)
        .await?
        .into_iter()
        .filter(|e| e.ended_at.is_none())
        .find_map(|e| {
            w.actions
                .iter()
                .find(|a| a.id == e.action_id && a.action.recovery)
        })
        .cloned();
    if let Some(a) = action.filter(|_| !told.is_empty()) {
        let theirs: Vec<Media> = w.media.iter().filter(|m| told.contains(&m.id)).cloned().collect();
        let mut to = Vec::new();
        for m in theirs {
            if w.usable(conn, &m, p).await? {
                to.push(m);
            }
        }
        let lasted = p.closed_at.unwrap_or(now) - p.opened_at;
        for m in &to {
            out.put(conn, w, "recovery", Event::Resolved(lasted), "", &a, None, m)
                .await?;
        }
        if !to.is_empty() {
            let detail = json!({"action": a.action.name, "recovery": true, "people": people(&to)});
            problems::add_event(conn, p.id, "alert", None, "", &detail).await?;
        }
    }
    store::end(conn, p.id, now).await
}

/// Runs [`tick`] and the delivery every 5 seconds, apart from each other so
/// that a slow mail server does not hold up escalation.
pub fn spawn(store_: Store, settings: Settings, mailer: Mailer, outbound: Outbound) {
    let (s, set, m) = (store_.clone(), settings.clone(), mailer.clone());
    tokio::spawn(async move {
        let mut every = tokio::time::interval(TICK);
        every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            every.tick().await;
            match tick(&s, &set, &m, crate::health::now()).await {
                Ok(_) => crate::heartbeat::alerts_worked_out(),
                Err(e) => tracing::warn!(error = %e, "working out who to alert failed"),
            }
        }
    });
    tokio::spawn(async move {
        let mut every = tokio::time::interval(TICK);
        every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            every.tick().await;
            match deliver::send_due(&store_, &settings, &mailer, &outbound).await {
                Ok(_) => crate::heartbeat::alerts_sent(),
                Err(e) => tracing::warn!(error = %e, "sending alerts failed"),
            }
        }
    });
}

/// How far an action got with a problem.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct EscalationView {
    /// The action.
    pub action_id: i64,
    /// Its name.
    pub action: String,
    /// Began (RFC 3339).
    pub started_at: String,
    /// `running`, `paused` (see `pause`) or `ended`.
    pub state: String,
    /// Its steps.
    pub steps: Vec<StepView>,
}

/// How far a step got.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct StepView {
    /// Place in the action's steps, from 1.
    pub step: i32,
    /// How often it was done.
    pub done_times: i32,
    /// Due (RFC 3339); null when it is done.
    pub due_at: Option<String>,
}

/// Who is told of a problem next.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct ProblemAlerts {
    /// Why nobody is told for now: `held`, `downtime`, `alerts_off`,
    /// `symptom`, `suppressed`, `flapping`, `waiting`, `restored` or
    /// `acknowledged`.
    pub pause: Option<String>,
    /// Actions at work on it, or that were.
    pub escalations: Vec<EscalationView>,
}

/// How far the actions got with a problem.
pub async fn of_problem(conn: &mut PgConnection, id: i64, now: i64) -> Result<ProblemAlerts, StoreError> {
    let pause = store::pause(conn, id, now).await?;
    let names: HashMap<i64, String> = store::actions(conn)
        .await?
        .into_iter()
        .map(|a| (a.id, a.name))
        .collect();
    let steps = store::steps(conn, id).await?;
    let escalations = store::escalations(conn, id)
        .await?
        .into_iter()
        .map(|e| {
            let state = match (e.ended_at, &pause) {
                (Some(_), _) => "ended",
                (None, Some(_)) => "paused",
                (None, None) => "running",
            };
            EscalationView {
                action_id: e.action_id,
                action: names.get(&e.action_id).cloned().unwrap_or_default(),
                started_at: rfc3339(e.started_at),
                state: state.to_owned(),
                steps: steps
                    .iter()
                    .filter(|s| s.escalation_id == e.id)
                    .map(|s| StepView {
                        step: s.step + 1,
                        done_times: s.done_times,
                        due_at: s.due_at.filter(|_| e.ended_at.is_none()).map(rfc3339),
                    })
                    .collect(),
            }
        })
        .collect();
    Ok(ProblemAlerts { pause, escalations })
}
