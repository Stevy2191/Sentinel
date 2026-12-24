//! Tells the desk what happened, one thing after the other for each ticket,
//! and looks at the open tickets for what people did there.

use std::time::{Duration, Instant};

use jiff::Timestamp;
use sentinel_notify::{Outbound, Retry, SendError};
use sentinel_store::alerts::{self, Problem};
use sentinel_store::audit::Actor;
use sentinel_store::tickets::{self as store, Desk, Event, Job, Seen, Ticket};
use sentinel_store::{Store, StoreError, problems};
use sentinel_tickets::zoho::{Change, NewState, ZohoDesk, refused_fields};
use sentinel_tickets::{Route, State, Ticket as Remote};
use serde_json::{Value, json};
use sqlx::PgConnection;

use super::text::{self, Around, Outage, REPORT, SAYS};
use super::{DeskSettings, Tickets};
use crate::alerts::actions::rank;
use crate::alerts::{self as alerting, message};
use crate::settings::Settings;
use crate::webhooks::{is_away, wait};

const TICK: Duration = Duration::from_secs(5);
/// Things told in one round.
const BATCH: usize = 50;
/// How long a job is taken: longer than it can last.
const LEASE: i32 = 300;
/// Most new tickets in an hour. A flood of tickets helps nobody.
const MOST_PER_HOUR: i64 = 60;
/// How often one ticket is looked at, at most, in seconds.
const LOOK_AFTER: i32 = 300;
/// Pause between two looks: the desk counts requests per day.
const LOOK_EVERY: Duration = Duration::from_secs(60);
/// Time the desk's search needs to know a new ticket.
const SEARCH_LAG: i32 = 120;
/// The try after which the timeline says that something does not work yet:
/// after some minutes, so that a short hiccup says nothing.
const SAY_AT: i32 = 3;
/// Pause when Zoho no longer lets Sentinel in.
const SIGNED_OUT: i32 = 900;

/// Why a job is not done.
#[derive(Debug)]
enum Stop {
    Store(StoreError),
    Desk(SendError),
    /// Not now, without anything being wrong.
    Later(i32),
}

impl From<StoreError> for Stop {
    fn from(e: StoreError) -> Self {
        Self::Store(e)
    }
}
impl From<sqlx::Error> for Stop {
    fn from(e: sqlx::Error) -> Self {
        Self::Store(e.into())
    }
}
impl From<SendError> for Stop {
    fn from(e: SendError) -> Self {
        Self::Desk(e)
    }
}

/// Takes what the desk refused out of a route, or everything it may do
/// without when the desk did not say. Gives the ids of what is gone.
fn leave_out(route: &mut Route, refused: &[String]) -> Vec<String> {
    const PERSON: &str = "assigneeId";
    let has = |id: &str| refused.iter().any(|r| r == id);
    let known = has(PERSON) && route.assignee.is_some() || route.fields.iter().any(|f| has(&f.id));
    let mut gone = Vec::new();
    if (!known || has(PERSON)) && route.assignee.take().is_some() {
        gone.push(PERSON.to_owned());
    }
    route.fields.retain(|f| {
        let stays = known && !has(&f.id);
        if !stays {
            gone.push(f.id.clone());
        }
        stays
    });
    gone
}

fn iso(seconds: i64) -> String {
    let t = Timestamp::from_second(seconds).unwrap_or(Timestamp::UNIX_EPOCH);
    t.strftime("%Y-%m-%dT%H:%M:%S.000Z").to_string()
}

fn state(s: State) -> &'static str {
    match s {
        State::Open => "open",
        State::OnHold => "on_hold",
        State::Closed => "closed",
    }
}

async fn save(conn: &mut PgConnection, id: i64, t: &Remote) -> Result<(), StoreError> {
    let seen = Seen {
        remote_id: &t.id,
        number: &t.number,
        url: t.url.as_deref(),
        state: state(t.state),
        status: &t.status,
        assignee: t.assignee.as_deref(),
    };
    store::seen(conn, id, &seen).await
}

/// An entry in the problem's timeline, which the desk need not hear.
async fn note(
    conn: &mut PgConnection,
    problem: i64,
    text: &str,
    mut detail: Value,
) -> Result<(), StoreError> {
    detail["desk"] = json!(true);
    problems::add_event(conn, problem, "ticket", None, text, &detail).await
}

/// Shows a ticket on a problem.
async fn show(conn: &mut PgConnection, problem: i64, t: &Remote, text: &str) -> Result<(), StoreError> {
    problems::set_ticket(conn, problem, Some(&t.number), t.url.as_deref()).await?;
    note(conn, problem, text, json!({"ticket": t.number, "url": t.url})).await
}

/// One round with one connection.
struct Round<'a> {
    conn: &'a mut PgConnection,
    settings: &'a Settings,
    desk: &'a Desk,
    set: &'a DeskSettings,
    zoho: &'a ZohoDesk,
    now: i64,
}

impl Round<'_> {
    async fn problem(&mut self, id: i64) -> Result<Option<Problem>, StoreError> {
        alerts::problem(self.conn, id, self.now).await
    }

    async fn local(&mut self, at: i64) -> Result<String, StoreError> {
        let zone = alerts::default_time_zone(self.conn).await?;
        alerts::local_time(self.conn, at, &zone).await
    }

    async fn url(&self) -> Option<String> {
        alerting::text_setting(self.settings, "general.external_url").await
    }

    async fn say(&mut self, t: &Ticket, comment: &str) -> Result<(), SendError> {
        self.say_with(t, comment, None).await
    }

    async fn say_with(&mut self, t: &Ticket, comment: &str, link: Option<&str>) -> Result<(), SendError> {
        self.zoho
            .comment(t.remote_id.as_deref().unwrap_or_default(), comment, link)
            .await
    }

    /// Does one job.
    async fn run(&mut self, job: &Job) -> Result<(), Stop> {
        let Some(t) = store::get(self.conn, job.ticket_id).await? else {
            return Ok(());
        };
        match job.kind.as_str() {
            "open" => self.open(&t).await,
            _ if t.remote_id.is_none() => Ok(()),
            "again" => self.again(&t, job.problem_id).await,
            _ => self.event(&t, job).await,
        }
    }

    async fn open(&mut self, t: &Ticket) -> Result<(), Stop> {
        let last = store::problems(self.conn, t.id).await?.last().copied();
        let problem = match last {
            Some(id) => self.problem(id).await?,
            None => None,
        };
        let is_open = problem.as_ref().is_some_and(|p| p.closed_at.is_none());
        if let Some(from) = t.tried_from {
            let range = (iso(from - 60), iso(self.now + 60));
            let department = t.department.as_deref().unwrap_or_default();
            let found = self
                .zoho
                .opened_since(department, &t.subject, (&range.0, &range.1))
                .await?;
            for f in &found {
                if !store::is_known(self.conn, self.desk.id, &f.id).await? {
                    self.opened(t, f, "").await?;
                    return Ok(());
                }
            }
        }
        let Some(p) = problem.filter(|_| is_open) else {
            // It was over before the desk heard of it.
            store::set_state(self.conn, t.id, "canceled").await?;
            return Ok(());
        };
        if store::opened_lately(self.conn, self.desk.id).await? >= MOST_PER_HOUR {
            return Err(Stop::Later(LEASE));
        }
        let Some(place) = alerting::where_to(self.conn, &p, self.set).await? else {
            return Err(SendError::not_sent("Choose where tickets go.").into());
        };
        let cut_off = alerting::cut_off_by(self.conn, &p).await?;
        let (url, since) = (self.url().await, self.local(p.opened_at).await?);
        let server = alerting::server_name(self.settings).await;
        let around = Around {
            server: &server,
            url: url.as_deref(),
            since: &since,
            cut_off: &cut_off,
        };
        let mut new = text::new_ticket(&p, &around, place.route(&self.set.fields));
        let (mut said, mut left_out) = (String::new(), Vec::new());
        loop {
            store::trying(self.conn, t.id, &new.subject, &new.route.department, true).await?;
            let e = match self.zoho.open(&new).await {
                Ok(remote) => {
                    self.opened(t, &remote, &said).await?;
                    return Ok(());
                }
                // A 5xx may come after the ticket was made.
                Err(e) if e.maybe_done || e.status.is_some_and(|s| s >= 500) => {
                    return Err(SendError {
                        retry: Retry::After(Duration::from_secs(SEARCH_LAG.unsigned_abs().into())),
                        ..e
                    }
                    .into());
                }
                Err(e) => e,
            };
            store::trying(self.conn, t.id, &new.subject, &new.route.department, false).await?;
            // Someone left, or a category was renamed: a ticket without
            // them is better than none.
            let less = if e.status == Some(422) {
                leave_out(&mut new.route, &refused_fields(&e))
            } else {
                Vec::new()
            };
            if less.is_empty() {
                return Err(e.into());
            }
            let name = |id: &String| {
                let all = place.fields.iter().chain(&self.set.fields);
                let known = all.into_iter().find(|f| f.id == *id).map(|f| f.name.clone());
                known.unwrap_or_else(|| "the person".to_owned())
            };
            left_out.extend(less.iter().map(name));
            said = format!(
                "Zoho Desk did not take {} for {}, so the ticket is without. {}",
                left_out.join(", "),
                place.department.name,
                e.message
            );
        }
    }

    async fn opened(&mut self, t: &Ticket, remote: &Remote, said: &str) -> Result<(), StoreError> {
        save(self.conn, t.id, remote).await?;
        if let Some(p) = store::problems(self.conn, t.id).await?.last() {
            show(self.conn, *p, remote, said).await?;
        }
        Ok(())
    }

    /// The same thing failed again.
    async fn again(&mut self, t: &Ticket, problem_id: i64) -> Result<(), Stop> {
        let Some(p) = self.problem(problem_id).await? else {
            return Ok(());
        };
        let id = t.remote_id.as_deref().unwrap_or_default();
        let remote = match self.zoho.get(id).await {
            Ok(r) => r,
            Err(e) if e.status == Some(404) => {
                store::set_state(self.conn, t.id, "gone").await?;
                let new = store::create(self.conn, self.desk.id).await?;
                store::link(self.conn, p.id, new).await?;
                store::queue(self.conn, new, "open", p.id).await?;
                return Ok(());
            }
            Err(e) => return Err(e.into()),
        };
        let change = Change {
            severity: Some(text::level(&p.severity)),
            state: (remote.state == State::Closed).then_some(NewState::Open),
            ..Change::default()
        };
        let remote = self.zoho.change(id, &change).await?;
        let since = self.local(p.opened_at).await?;
        let output = p.output.trim();
        let output = if output.is_empty() {
            ""
        } else {
            &format!("\n\n{output}")
        };
        self.say(
            t,
            &text::says(&format!("it happened again, since {since}.{output}")),
        )
        .await?;
        save(self.conn, t.id, &remote).await?;
        store::set_waits(self.conn, t.id, false).await?;
        show(self.conn, p.id, &remote, "").await?;
        Ok(())
    }

    async fn event(&mut self, t: &Ticket, job: &Job) -> Result<(), Stop> {
        let (Some(p), Some(event_id)) = (self.problem(job.problem_id).await?, job.event_id) else {
            return Ok(());
        };
        let events = store::events(self.conn, p.id).await?;
        let Some(e) = events.iter().find(|e| e.id == event_id) else {
            return Ok(());
        };
        if e.kind == "closed" {
            return self.over(t, &p).await;
        }
        let id = t.remote_id.as_deref().unwrap_or_default();
        if e.kind == "severity" {
            let change = Change {
                severity: e.detail["to"].as_str().map(text::level),
                ..Change::default()
            };
            self.zoho.change(id, &change).await?;
        }
        if let Some(comment) = text::update(e) {
            self.say(t, &comment).await?;
        }
        if text::is_fix(e) && p.closed_at.is_some() {
            // What it waited for, or something to add to the report.
            return self.finish(t).await;
        }
        Ok(())
    }

    /// Whether the newest problem of a ticket is still there.
    async fn goes_on(&mut self, t: &Ticket) -> Result<bool, StoreError> {
        Ok(match store::problems(self.conn, t.id).await?.last() {
            Some(id) => self.problem(*id).await?.is_some_and(|p| p.closed_at.is_none()),
            None => false,
        })
    }

    async fn over(&mut self, t: &Ticket, p: &Problem) -> Result<(), Stop> {
        let ended = self.local(p.closed_at.unwrap_or(self.now)).await?;
        if self.goes_on(t).await? {
            let lasted = message::lasted(p.closed_at.unwrap_or(self.now) - p.opened_at);
            self.say(
                t,
                &text::says(&format!("it was over at {ended}, after {lasted}.")),
            )
            .await?;
            return Ok(());
        }
        let all = self.outages(t).await?;
        let events: Vec<&Event> = all.iter().flat_map(|o| &o.events).map(|(_, e)| e).collect();
        let fixed = events.iter().any(|e| text::is_fix(e));
        let serious = all.iter().any(|o| {
            let events: Vec<Event> = o.events.iter().map(|(_, e)| e.clone()).collect();
            let worst = text::worst(&events).and_then(rank);
            self.set
                .wait_from
                .as_deref()
                .and_then(rank)
                .is_some_and(|w| worst >= Some(w))
        });
        if fixed || !serious || t.state == "closed" {
            return self.finish(t).await;
        }
        let url = self.url().await;
        let page = message::page(p, url.as_deref());
        self.say_with(t, &text::waits(p, &ended), page.as_deref()).await?;
        store::set_waits(self.conn, t.id, true).await?;
        note(
            self.conn,
            p.id,
            "",
            json!({"ticket": t.number, "url": t.url, "waits": true}),
        )
        .await?;
        Ok(())
    }

    async fn outages(&mut self, t: &Ticket) -> Result<Vec<Outage>, StoreError> {
        let mut out = Vec::new();
        for id in store::problems(self.conn, t.id).await? {
            let Some(p) = self.problem(id).await? else {
                continue;
            };
            let began = self.local(p.opened_at).await?;
            let ended = match p.closed_at {
                Some(at) => Some(self.local(at).await?),
                None => None,
            };
            let mut events = Vec::new();
            for e in store::events(self.conn, id).await? {
                events.push((self.local(e.at).await?, e));
            }
            out.push(Outage {
                problem: p,
                times: (began, ended),
                events,
            });
        }
        Ok(out)
    }

    /// Closes the ticket with a report. A resolution that a person wrote
    /// stays.
    async fn finish(&mut self, t: &Ticket) -> Result<(), Stop> {
        let id = t.remote_id.as_deref().unwrap_or_default();
        let (remote, resolution) = self.zoho.read(id).await?;
        let ours = resolution.is_empty() || resolution.starts_with(REPORT);
        let change = Change {
            resolution: if ours {
                Some(text::report(&self.outages(t).await?))
            } else {
                None
            },
            state: (remote.state != State::Closed).then_some(NewState::Closed),
            ..Change::default()
        };
        let closes = change.state.is_some();
        let remote = if change == Change::default() {
            remote
        } else {
            self.zoho.change(id, &change).await?
        };
        save(self.conn, t.id, &remote).await?;
        store::set_waits(self.conn, t.id, false).await?;
        if closes && let Some(p) = store::problems(self.conn, t.id).await?.last() {
            let detail = json!({"ticket": remote.number, "url": remote.url, "closed": true, "report": true});
            note(self.conn, *p, "", detail).await?;
        }
        Ok(())
    }

    /// Reads a ticket and takes over what people did there.
    async fn look(&mut self, t: &Ticket) -> Result<(), Stop> {
        let id = t.remote_id.as_deref().unwrap_or_default();
        let (remote, resolution) = self.zoho.read(id).await?;
        let Some(problem) = store::problems(self.conn, t.id).await?.last().copied() else {
            save(self.conn, t.id, &remote).await?;
            return Ok(());
        };
        if remote.comments.is_none_or(|n| n != t.comments) {
            for c in self.zoho.comments(id).await? {
                let ours = c.text.starts_with(SAYS.trim_end()) || c.text.is_empty();
                if !store::new_comment(self.conn, t.id, &c.id).await? || ours {
                    continue;
                }
                self.heard(problem, &c.author, &c.text, false).await?;
            }
            if let Some(n) = remote.comments {
                store::set_comments(self.conn, t.id, n).await?;
            }
        }
        if remote.state != State::Closed {
            save(self.conn, t.id, &remote).await?;
            return Ok(());
        }
        // Someone closed it there. The report comes first: if that fails,
        // the next look finds the ticket as it was.
        if self.goes_on(t).await? {
            save(self.conn, t.id, &remote).await?;
        } else {
            self.finish(t).await?;
        }
        let detail = json!({"ticket": remote.number, "url": remote.url, "closed": true});
        note(self.conn, problem, "", detail).await?;
        if !resolution.is_empty() && !resolution.starts_with(REPORT) {
            let by = remote.assignee.clone().unwrap_or_default();
            self.heard(problem, &by, &resolution, true).await?;
        }
        Ok(())
    }

    /// A comment from the desk, on the problem.
    async fn heard(&mut self, problem: i64, by: &str, said: &str, fixed: bool) -> Result<(), StoreError> {
        let clean: String = said
            .chars()
            .filter(|c| *c == '\n' || !c.is_control())
            .take(5_000)
            .collect();
        let by: String = by.chars().filter(|c| !c.is_control()).take(80).collect();
        let name = if by.trim().is_empty() {
            "Zoho Desk".to_owned()
        } else {
            format!("{} (Zoho Desk)", by.trim())
        };
        let mut detail = json!({"desk": true});
        if fixed {
            detail["fixed"] = json!(true);
        }
        let actor = Actor::system(&name);
        problems::add_event(self.conn, problem, "comment", Some(&actor), clean.trim(), &detail).await
    }

    /// Says that a job does not work for now.
    async fn not_yet(&mut self, job: &Job, e: &SendError) -> Result<(), StoreError> {
        let Some(t) = store::get(self.conn, job.ticket_id).await? else {
            return Ok(());
        };
        let text = format!("{} Sentinel tries again for a day.", e.message);
        let detail = json!({"ticket": t.number, "failed": true, "again": true});
        note(self.conn, job.problem_id, &text, detail).await
    }

    /// Gives up on a job, and says so.
    async fn give_up(&mut self, job: &Job, e: &SendError) -> Result<(), StoreError> {
        let Some(t) = store::get(self.conn, job.ticket_id).await? else {
            return Ok(());
        };
        tracing::warn!(ticket = t.number, problem = job.problem_id, error = %e.message, "the service desk was not told");
        if t.remote_id.is_none() {
            store::set_state(self.conn, t.id, "failed").await?;
        } else if e.status == Some(404) {
            store::set_state(self.conn, t.id, "gone").await?;
        }
        note(
            self.conn,
            job.problem_id,
            &e.message,
            json!({"ticket": t.number, "failed": true}),
        )
        .await
    }
}

impl Tickets {
    /// Tells the desk what is due, and with `look` reads one open ticket;
    /// returns how much it did.
    pub async fn work(&self, look: bool, now: i64) -> Result<usize, StoreError> {
        let mut conn = self.store.pool().acquire().await?;
        let Ok((desk, set)) = super::ready(&mut conn).await? else {
            return Ok(0);
        };
        if desk.paused_until.is_some() {
            return Ok(0);
        }
        let zoho = match self.keys(&desk).and_then(|k| self.client(&k, &set)) {
            Ok(z) => z,
            Err(e) => {
                store::desk_said(&mut conn, desk.id, Some(&e.to_string()), Some(SIGNED_OUT)).await?;
                return Ok(0);
            }
        };
        let mut r = Round {
            conn: &mut conn,
            settings: &self.settings,
            desk: &desk,
            set: &set,
            zoho: &zoho,
            now,
        };
        let mut done = 0;
        let mut checked = false;
        while done < BATCH {
            let Some(job) = store::next_job(r.conn, desk.id, LEASE).await? else {
                break;
            };
            if !checked {
                // A sign-in that no longer works is not this job's fault.
                if let Err(e) = zoho.check().await {
                    store::later(r.conn, job.id, 0, true).await?;
                    self.signed_out(r.conn, &desk, &e).await?;
                    return Ok(done);
                }
                checked = true;
            }
            done += 1;
            let e = match r.run(&job).await {
                Ok(()) => {
                    store::done(r.conn, job.id).await?;
                    store::desk_said(r.conn, desk.id, None, None).await?;
                    continue;
                }
                Err(Stop::Store(e)) => return Err(e),
                Err(Stop::Later(seconds)) => {
                    store::later(r.conn, job.id, seconds, true).await?;
                    continue;
                }
                Err(Stop::Desk(e)) => e,
            };
            let again = wait(job.attempts, e.retry).filter(|_| !job.last);
            let Some(seconds) = again else {
                r.give_up(&job, &e).await?;
                store::done(r.conn, job.id).await?;
                store::desk_said(r.conn, desk.id, Some(&e.message), None).await?;
                continue;
            };
            store::later(r.conn, job.id, seconds, false).await?;
            if job.attempts == SAY_AT {
                r.not_yet(&job, &e).await?;
            }
            let away = is_away(&e);
            store::desk_said(r.conn, desk.id, Some(&e.message), away.then_some(seconds)).await?;
            if away {
                tracing::warn!(error = %e.message, "the service desk cannot be reached");
                return Ok(done);
            }
        }
        if look
            && done < BATCH
            && let Some(t) = store::next_check(r.conn, desk.id, LOOK_AFTER).await?
        {
            if let Err(e) = zoho.check().await {
                self.signed_out(r.conn, &desk, &e).await?;
                return Ok(done);
            }
            match r.look(&t).await {
                Ok(()) => store::desk_said(r.conn, desk.id, None, None).await?,
                Err(Stop::Store(e)) => return Err(e),
                Err(Stop::Desk(e)) if e.status == Some(404) => {
                    store::set_state(r.conn, t.id, "gone").await?;
                    if let Some(p) = store::problems(r.conn, t.id).await?.last() {
                        note(
                            r.conn,
                            *p,
                            &e.message,
                            json!({"ticket": t.number, "failed": true}),
                        )
                        .await?;
                    }
                }
                Err(Stop::Desk(e)) => {
                    let pause = is_away(&e).then(|| wait(1, e.retry)).flatten();
                    store::desk_said(r.conn, desk.id, Some(&e.message), pause).await?;
                }
                Err(Stop::Later(_)) => {}
            }
            done += 1;
        }
        Ok(done)
    }

    async fn signed_out(
        &self,
        conn: &mut PgConnection,
        desk: &Desk,
        e: &SendError,
    ) -> Result<(), StoreError> {
        tracing::warn!(error = %e.message, "signing in at the service desk failed");
        let pause = wait(1, e.retry).unwrap_or(SIGNED_OUT);
        store::desk_said(conn, desk.id, Some(&e.message), Some(pause)).await
    }
}

/// Keeps telling and looking.
pub fn spawn(store_: Store, settings: Settings, out: Outbound) {
    let tickets = Tickets::new(store_, settings, out);
    tokio::spawn(async move {
        let mut every = tokio::time::interval(TICK);
        every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut looked = Instant::now();
        loop {
            every.tick().await;
            let look = looked.elapsed() >= LOOK_EVERY;
            if look {
                looked = Instant::now();
            }
            if let Err(e) = tickets.work(look, crate::health::now()).await {
                tracing::warn!(error = %e, "working on tickets failed");
            }
        }
    });
}
