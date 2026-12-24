//! What people do with problems (phase 2, B2 and B3): acknowledge,
//! comment, change the severity, suppress, link a ticket and close by
//! hand, for one problem or many at once. Every change is an entry in the
//! problem's timeline; one audit entry covers a whole request. Developer
//! notes: `v2/docs/dev/problems.md`; the Help article comes with the page (E1).

use std::collections::{BTreeMap, BTreeSet, HashMap};

use sentinel_store::audit::{self, Actor, AuditEvent, Origin, Outcome};
use sentinel_store::problems::{self, Target};
use sentinel_store::{Store, StoreError, tickets, triggers};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use utoipa::ToSchema;

use crate::access::{Access, Permission};
use crate::tickets::Started;

/// The most problems in one request.
pub const MAX_AT_ONCE: usize = 500;
/// The longest note.
const MAX_NOTE: usize = 5_000;
/// The longest a problem can be suppressed.
const MAX_SUPPRESS_SECONDS: i64 = 366 * 86_400;

/// What to do.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Action {
    /// Take it: others see that somebody works on it.
    Acknowledge {
        /// Until it closes; `false`: only until the check's state changes.
        #[serde(default = "yes")]
        sticky: bool,
        /// No further escalation while it is acknowledged.
        #[serde(default = "yes")]
        stop_escalation: bool,
    },
    /// Give it back.
    Unacknowledge,
    /// Only the note.
    Comment {
        /// It says what fixed the problem. A ticket that waits for that
        /// closes.
        #[serde(default)]
        fixed: bool,
    },
    /// Close it by hand; only where its trigger allows that.
    Close,
    /// Give it another severity, until the check's own state changes. Needs
    /// a note.
    Severity {
        /// `information`, `warning`, `average`, `high` or `disaster`.
        severity: String,
    },
    /// Tell nobody until then.
    Suppress {
        /// Until when (RFC 3339).
        until: String,
    },
    /// Tell people again.
    Unsuppress,
    /// Its ticket at the service desk; empty removes it.
    Ticket {
        /// Number or name.
        #[serde(default)]
        ticket: String,
        /// Address (http or https).
        #[serde(default)]
        url: String,
    },
    /// Opens a ticket at the service desk; only while there is none.
    OpenTicket,
}

fn yes() -> bool {
    true
}

/// One change to one or more problems.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct ActionRequest {
    /// Problems, 1 to 500.
    pub ids: Vec<i64>,
    /// What to do.
    #[serde(flatten)]
    pub action: Action,
    /// Why, or what you found.
    #[serde(default)]
    pub note: String,
    /// Asked for with the link in an alert, not by someone signed in.
    #[serde(skip)]
    #[schema(ignore)]
    pub by_link: bool,
}

/// What came of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct ActionResult {
    /// Problems it was done to.
    pub changed: Vec<i64>,
    /// The others, and why not.
    pub skipped: Vec<Skipped>,
}

/// A problem left alone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct Skipped {
    /// The problem.
    pub id: i64,
    /// Why.
    pub reason: String,
}

/// Why nothing was done.
#[derive(Debug, thiserror::Error)]
pub enum ProblemError {
    /// None of them exists (for this person).
    #[error("The problem was not found.")]
    NotFound,
    /// This person may not work on any of them.
    #[error("You do not have permission to do this.")]
    Forbidden,
    /// Fields are wrong.
    #[error("Some fields need attention.")]
    Invalid(BTreeMap<String, String>),
    /// Database failure.
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl From<sqlx::Error> for ProblemError {
    fn from(e: sqlx::Error) -> Self {
        Self::Store(e.into())
    }
}

impl Action {
    fn name(&self) -> &'static str {
        match self {
            Self::Acknowledge { .. } => "acknowledge",
            Self::Unacknowledge => "unacknowledge",
            Self::Comment { .. } => "comment",
            Self::Close => "close",
            Self::Severity { .. } => "severity",
            Self::Suppress { .. } => "suppress",
            Self::Unsuppress => "unsuppress",
            Self::Ticket { .. } => "ticket",
            Self::OpenTicket => "open_ticket",
        }
    }

    /// Why it does not apply to this problem. Pure.
    fn refuse(&self, t: &Target) -> Option<&'static str> {
        let afterwards = matches!(self, Self::Comment { .. } | Self::Ticket { .. });
        if !t.open && !afterwards {
            return Some("It is already closed.");
        }
        match self {
            Self::Unacknowledge if !t.acked => Some("Nobody has acknowledged it."),
            Self::Unsuppress if !t.suppressed => Some("It is not suppressed."),
            Self::Close if t.trigger.is_empty() => {
                Some("It closes by itself when the check is OK again. Acknowledge it instead.")
            }
            Self::Close if !t.manual_close => Some("Its trigger does not allow closing it by hand."),
            _ => None,
        }
    }
}

/// `2026-12-24T08:00:00Z` or with an offset, as Unix seconds.
pub(crate) fn parse_time(text: &str) -> Option<i64> {
    text.trim().parse::<jiff::Timestamp>().ok().map(|t| t.as_second())
}

fn too_long(note: &str) -> bool {
    note.chars().count() > MAX_NOTE
}

/// Checks the request; returns the trimmed note, and until when to suppress.
fn check(req: &ActionRequest, now: i64) -> Result<(String, Option<i64>), ProblemError> {
    let mut e = BTreeMap::new();
    let mut wrong = |field: &str, why: &str| {
        e.insert(field.to_owned(), why.to_owned());
    };
    let note = req.note.trim().to_owned();
    if req.ids.is_empty() || req.ids.len() > MAX_AT_ONCE {
        wrong("ids", "Choose 1 to 500 problems.");
    }
    if too_long(&note) {
        wrong("note", "Keep it under 5,000 characters.");
    }
    let mut until = None;
    match &req.action {
        Action::Comment { .. } if note.is_empty() => wrong("note", "Write a comment."),
        Action::Severity { severity } => {
            if !sentinel_store::problem_list::SEVERITIES.contains(&severity.as_str()) {
                wrong("severity", "Use information, warning, average, high or disaster.");
            }
            if note.is_empty() {
                wrong("note", "Say why.");
            }
        }
        Action::Suppress { until: text } => match parse_time(text) {
            Some(t) if t > now && t <= now + MAX_SUPPRESS_SECONDS => until = Some(t),
            Some(t) if t <= now => wrong("until", "Choose a time that is still to come."),
            Some(_) => wrong("until", "Choose a time within a year."),
            None => wrong("until", "Enter a date and time."),
        },
        Action::Ticket { ticket, url } => {
            if ticket.trim().chars().count() > 100 {
                wrong("ticket", "Keep it under 100 characters.");
            }
            let url = url.trim();
            if !url.is_empty() {
                let fine = url.len() <= 2_000
                    && url::Url::parse(url).is_ok_and(|u| matches!(u.scheme(), "http" | "https"));
                if !fine {
                    wrong("url", "Enter an address that starts with https:// or http://.");
                } else if ticket.trim().is_empty() {
                    wrong("ticket", "Enter the ticket's number.");
                }
            }
        }
        _ => {}
    }
    if e.is_empty() {
        Ok((note, until))
    } else {
        Err(ProblemError::Invalid(e))
    }
}

/// Does one thing to the problems the person may work on; the others are
/// skipped, with a reason. Fails when none of them can be found or worked
/// on by this person.
pub async fn act(
    store: &Store,
    access: &Access,
    req: &ActionRequest,
    actor: &Actor,
    origin: &Origin,
    now: i64,
) -> Result<ActionResult, ProblemError> {
    let (note, until) = check(req, now)?;
    let ids: BTreeSet<i64> = req.ids.iter().copied().collect();
    let ids: Vec<i64> = ids.into_iter().collect();
    let mut tx = store.pool().begin().await?;
    let found: HashMap<i64, Target> = problems::targets(&mut tx, &ids)
        .await?
        .into_iter()
        .filter(|t| access.scope.sees_folder(t.folder_id))
        .map(|t| (t.id, t))
        .collect();
    if found.is_empty() {
        return Err(ProblemError::NotFound);
    }
    let members = if access.can_everywhere(Permission::ProblemsAct) {
        HashMap::new()
    } else {
        crate::host_groups::HostGroups::membership(&mut tx)
            .await
            .map_err(|e| StoreError::Query(sqlx::Error::Protocol(e.to_string())))?
    };
    let may = |t: &Target| access.allows_host(Permission::ProblemsAct, t.host_id, &members);
    if !found.values().any(may) {
        return Err(ProblemError::Forbidden);
    }
    let mut out = ActionResult {
        changed: Vec::new(),
        skipped: Vec::new(),
    };
    for id in ids {
        let refused = match found.get(&id) {
            None => Some("It was not found."),
            Some(t) if !may(t) => Some("You may not work on problems of this host."),
            Some(t) => req.action.refuse(t),
        };
        if let Some(reason) = refused {
            out.skipped.push(Skipped {
                id,
                reason: reason.to_owned(),
            });
        } else if let Some(t) = found.get(&id) {
            if let Some(reason) = apply(&mut tx, t, &req.action, until, &note, actor).await? {
                out.skipped.push(Skipped { id, reason });
                continue;
            }
            out.changed.push(id);
        }
    }
    if let Some(t) = out.changed.first().and_then(|id| found.get(id)) {
        let one = t.id.to_string();
        audit::audit(
            &mut tx,
            actor,
            origin,
            &AuditEvent {
                action: &format!("problem.{}", req.action.name()),
                outcome: Outcome::Success,
                target: (out.changed.len() == 1).then_some(("problem", one.as_str())),
                detail: detail(req, &note, &out.changed, t),
            },
        )
        .await?;
    }
    tx.commit().await?;
    Ok(out)
}

/// The audit entry's detail: the problems, what they are about when there is
/// only one, and what was asked.
fn detail(req: &ActionRequest, note: &str, changed: &[i64], first: &Target) -> Value {
    let mut d = json!({"problems": changed});
    if changed.len() == 1 {
        d["about"] = json!(about(first));
    }
    if !note.is_empty() {
        d["note"] = json!(note);
    }
    if req.by_link {
        d["via"] = json!("the link in an alert");
    }
    match &req.action {
        Action::Severity { severity } => d["severity"] = json!(severity),
        Action::Suppress { until } => d["until"] = json!(until.trim()),
        Action::Ticket { ticket, .. } => d["ticket"] = json!(ticket.trim()),
        _ => {}
    }
    d
}

/// `core-sw-01 / Ping`, `core-sw-01 / Slow for 15 minutes` or `core-sw-01`.
fn about(t: &Target) -> String {
    let what = if t.trigger.is_empty() {
        &t.service
    } else {
        &t.trigger
    };
    if what.is_empty() {
        t.host.clone()
    } else {
        format!("{} / {what}", t.host)
    }
}

async fn apply(
    tx: &mut sqlx::PgConnection,
    t: &Target,
    action: &Action,
    until: Option<i64>,
    note: &str,
    actor: &Actor,
) -> Result<Option<String>, StoreError> {
    let (kind, detail) = match action {
        Action::Acknowledge {
            sticky,
            stop_escalation,
        } => {
            problems::acknowledge(tx, t.id, actor, *sticky, *stop_escalation).await?;
            (
                "acknowledged",
                json!({"sticky": sticky, "stop_escalation": stop_escalation}),
            )
        }
        Action::Unacknowledge => {
            problems::unacknowledge(tx, t.id).await?;
            ("unacknowledged", json!({}))
        }
        Action::Comment { fixed } => ("comment", if *fixed { json!({"fixed": true}) } else { json!({}) }),
        Action::Close => {
            // The database writes the timeline entry.
            problems::close_by_hand(tx, t.id, actor, note).await?;
            if let Some(trigger) = t.trigger_id {
                triggers::dismiss(tx, trigger).await?;
            }
            return Ok(None);
        }
        Action::Severity { severity } => {
            problems::set_severity(tx, t.id, severity).await?;
            ("severity", json!({"from": t.severity, "to": severity}))
        }
        Action::Suppress { .. } => {
            problems::suppress(tx, t.id, until).await?;
            ("suppressed", json!({"until": until.map(crate::ingest::rfc3339)}))
        }
        Action::Unsuppress => {
            problems::suppress(tx, t.id, None).await?;
            ("unsuppressed", json!({}))
        }
        Action::Ticket { ticket, url } => {
            let clean = |s: &str| Some(s.trim().to_owned()).filter(|s| !s.is_empty());
            return set_ticket(tx, t, clean(ticket), clean(url), note, actor).await;
        }
        Action::OpenTicket => {
            // The timeline hears of it when the ticket is there.
            match crate::tickets::start(tx, t.id).await? {
                Started::Yes if note.is_empty() => return Ok(None),
                Started::Yes => ("comment", json!({})),
                Started::Has => return Ok(Some("It has a ticket already.".to_owned())),
                Started::NotReady(why) => return Ok(Some(why)),
            }
        }
    };
    problems::add_event(tx, t.id, kind, Some(actor), note, &detail).await?;
    Ok(None)
}

/// Notes a ticket on a problem. Another one than Sentinel opened takes its
/// place, and Sentinel leaves its own alone. The number of its own keeps the
/// two together, or brings them together again.
async fn set_ticket(
    tx: &mut sqlx::PgConnection,
    t: &Target,
    ticket: Option<String>,
    url: Option<String>,
    note: &str,
    actor: &Actor,
) -> Result<Option<String>, StoreError> {
    let same = |number: &str| {
        ticket
            .as_ref()
            .is_some_and(|n| n.trim_start_matches(['#', ' ']) == number)
    };
    let own = tickets::of_problem(tx, t.id)
        .await?
        .filter(|own| own.state != "gone" && own.number.as_deref().is_some_and(same));
    if let Some(own) = own {
        if note.is_empty() {
            return Ok(Some(
                "It has this ticket already, and Sentinel keeps it up to date.".to_owned(),
            ));
        }
        let url = url.or(own.url);
        problems::set_ticket(tx, t.id, own.number.as_deref(), url.as_deref()).await?;
    } else {
        tickets::unlink(tx, t.id).await?;
        problems::set_ticket(tx, t.id, ticket.as_deref(), url.as_deref()).await?;
        let mut detail = json!({"ticket": ticket, "url": url});
        if !tickets::relink(tx, t.id).await? {
            problems::add_event(tx, t.id, "ticket", Some(actor), note, &detail).await?;
            return Ok(None);
        }
        detail["linked"] = json!(true);
        problems::add_event(tx, t.id, "ticket", Some(actor), "", &detail).await?;
    }
    // On a ticket of Sentinel's, a note is something to tell the desk.
    if !note.is_empty() {
        problems::add_event(tx, t.id, "comment", Some(actor), note, &json!({})).await?;
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(body: Value) -> ActionRequest {
        serde_json::from_value(body).unwrap_or_else(|e| panic!("{e}"))
    }

    fn fields(body: Value) -> Vec<String> {
        match check(&req(body), 1_800_000_000) {
            Ok(_) => Vec::new(),
            Err(ProblemError::Invalid(f)) => f.into_keys().collect(),
            Err(e) => panic!("{e}"),
        }
    }

    #[test]
    fn requests_are_checked() {
        let ack = req(json!({"ids": [1], "action": "acknowledge"}));
        assert_eq!(
            ack.action,
            Action::Acknowledge {
                sticky: true,
                stop_escalation: true
            }
        );
        assert!(fields(json!({"ids": [1], "action": "acknowledge"})).is_empty());
        assert_eq!(fields(json!({"ids": [], "action": "unsuppress"})), ["ids"]);
        assert_eq!(
            fields(json!({"ids": [1], "action": "comment", "note": " "})),
            ["note"]
        );
        assert_eq!(
            fields(json!({"ids": [1], "action": "severity", "severity": "bad"})),
            ["note", "severity"]
        );
        for (until, ok) in [
            ("2027-01-15T09:00:00Z", true),
            ("2027-01-15T10:00:00+01:00", true),
            ("2027-01-15T07:00:00Z", false),
            ("2036-01-15T07:00:00Z", false),
            ("infinity", false),
        ] {
            let f = fields(json!({"ids": [1], "action": "suppress", "until": until}));
            assert_eq!(f.is_empty(), ok, "{until}");
        }
        let ticket = |url: &str| json!({"ids": [1], "action": "ticket", "ticket": "42", "url": url});
        assert!(fields(ticket("https://desk.example.org/42")).is_empty());
        assert_eq!(fields(ticket("javascript:alert(1)")), ["url"]);
    }

    #[test]
    fn some_things_do_not_apply() {
        let t = Target {
            id: 1,
            host_id: 1,
            host: "core-sw-01".to_owned(),
            folder_id: 1,
            service: "Ping".to_owned(),
            trigger: String::new(),
            open: true,
            acked: false,
            severity: "high".to_owned(),
            suppressed: false,
            trigger_id: None,
            manual_close: false,
        };
        let closed = Target {
            open: false,
            ..t.clone()
        };
        let own = Target {
            trigger: "Slow".to_owned(),
            manual_close: true,
            ..t.clone()
        };
        assert!(Action::Close.refuse(&t).is_some());
        assert!(Action::Close.refuse(&own).is_none());
        assert!(Action::Unacknowledge.refuse(&t).is_some());
        assert!(Action::Comment { fixed: false }.refuse(&closed).is_none());
        assert!(Action::Unsuppress.refuse(&closed).is_some());
        assert_eq!(about(&t), "core-sw-01 / Ping");
        assert_eq!(about(&own), "core-sw-01 / Slow");
    }
}
