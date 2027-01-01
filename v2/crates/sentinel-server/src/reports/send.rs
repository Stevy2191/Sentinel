//! Runs reports on their schedule and sends them. What goes out is queued
//! with the report in one transaction, so a restart loses nothing and sends
//! nothing twice.

use std::collections::BTreeSet;
use std::time::Duration;

use sentinel_report::{Block, Document};
use sentinel_store::audit::{Actor, Origin};
use sentinel_store::reports::{self as store, Mail};
use sentinel_store::{Store, users};
use serde_json::json;
use sqlx::PgConnection;

use super::setup::{Format, PEOPLE, is_email};
use super::time::Clock;
use super::{
    By, File, Open, ReportError, Saved, assemble, file, finish, invalid, make, note, now, sees, trimmed,
};
use crate::access::{Access, Scope};
use crate::alerts::{email, text_setting};
use crate::mail::{Attachment, Email, Mailer};
use crate::settings::Settings;

/// Seconds until the next try, after each try that failed.
const AGAIN: [i64; 5] = [60, 300, 1_800, 7_200, 21_600];

/// Makes the reports that are due and sends what is queued, twice a minute.
pub fn spawn(db: Store, settings: Settings, mailer: Mailer) {
    tokio::spawn(async move {
        let mut every = tokio::time::interval(Duration::from_secs(30));
        every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            every.tick().await;
            if let Err(e) = tick(&db, &settings, &mailer).await {
                tracing::warn!(error = %e, "making or sending reports failed");
            }
        }
    });
}

/// Does everything that is due now.
pub async fn tick(db: &Store, settings: &Settings, mailer: &Mailer) -> Result<(), ReportError> {
    while run_next(db).await? {}
    while let Some(mail) = {
        let mut conn = db.pool().acquire().await?;
        store::claim_mail(&mut conn, None).await?
    } {
        send(db, settings, mailer, &mail).await?;
    }
    Ok(())
}

/// Runs one saved report whose time has come. One that was missed because
/// the server was off runs once, for the time it should have run at.
async fn run_next(db: &Store) -> Result<bool, ReportError> {
    let mut tx = db.pool().begin().await?;
    let Some(id) = store::due_setup(&mut tx).await? else {
        return Ok(false);
    };
    let now = now();
    // A setup that this version cannot read must not stop the others.
    let (next, result) = match super::setup_of(&mut tx, &Scope::All, id).await {
        Ok(s) => {
            let next = Clock::new(&s.setup.schedule.zone)
                .filter(|_| s.setup.schedule.on)
                .and_then(|c| c.next(&s.setup.schedule, now));
            (next, Some(s))
        }
        Err(ReportError::Store(e)) => return Err(e.into()),
        Err(e) => {
            tracing::warn!(setup = id, error = %e, "a saved report cannot be read");
            (None, None)
        }
    };
    let why = match &result {
        Some(s) => {
            // Undone by itself when it fails, so that the schedule goes on.
            let mut part = sqlx::Acquire::begin(&mut *tx).await?;
            match run(&mut part, s, now).await {
                Ok(()) => {
                    part.commit().await?;
                    None
                }
                Err(e) => {
                    part.rollback().await?;
                    tracing::warn!(setup = id, error = %e, "making a scheduled report failed");
                    Some("The last report could not be made. The server log says more.")
                }
            }
        }
        None => Some("This report cannot be read. Save it again."),
    };
    store::setup_ran(&mut tx, id, next, why).await?;
    tx.commit().await?;
    Ok(true)
}

async fn run(conn: &mut PgConnection, s: &Saved, now: i64) -> Result<(), ReportError> {
    let at = s.row.next_at.unwrap_or(now).min(now);
    let id = make(conn, s, None, at).await?;
    let (actor, origin) = (Actor::system("schedule"), Origin::default());
    note(conn, (&actor, &origin), "make", id, json!({"name": s.setup.name})).await?;
    if s.setup.review {
        // Whoever put it together writes the words.
        let owner = match s.row.owner_id {
            Some(owner) => users::get(conn, owner).await?,
            None => None,
        };
        if let Some(address) = owner.filter(|u| !u.disabled).and_then(|u| u.email) {
            store::queue_mail(conn, id, &address, "", &[]).await?;
        }
        return Ok(());
    }
    let report = store::lock_report(conn, id).await?.ok_or(ReportError::NotFound)?;
    finish(conn, report, now).await?;
    queue_for(conn, s.row.id, id).await
}

/// Queues a report for everyone that its setup names.
pub(super) async fn queue_for(conn: &mut PgConnection, setup: i64, report: i64) -> Result<(), ReportError> {
    let s = super::setup_of(conn, &Scope::All, setup).await?;
    for address in addresses(conn, report, &s.setup.users, &s.setup.emails).await? {
        store::queue_mail(conn, report, &address, "", &formats(&s.setup.formats)).await?;
    }
    Ok(())
}

fn formats(f: &[Format]) -> Vec<String> {
    let key = |f: &Format| match f {
        Format::Pdf => "pdf",
        Format::Docx => "docx",
    };
    f.iter().map(|f| key(f).to_owned()).collect()
}

/// Where a report goes, each address once. People who may not see all that it
/// is about, or cannot sign in any more, get none.
async fn addresses(
    conn: &mut PgConnection,
    report: i64,
    people: &[i64],
    emails: &[String],
) -> Result<Vec<String>, ReportError> {
    let folders = store::reports(conn, Some(report))
        .await?
        .pop()
        .and_then(|r| r.folders);
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    let mut add = |address: String| {
        if seen.insert(address.to_lowercase()) {
            out.push(address);
        }
    };
    for id in people {
        let Some(user) = users::get(conn, *id).await?.filter(|u| !u.disabled) else {
            continue;
        };
        let access = Access::read(conn, *id).await?;
        if let Some(address) = user.email.filter(|_| sees(&access.scope, folders.as_deref())) {
            add(address);
        }
    }
    emails.iter().cloned().for_each(&mut add);
    Ok(out)
}

/// What a person sends.
#[derive(Debug, Clone)]
pub struct Outgoing {
    /// Accounts.
    pub users: Vec<i64>,
    /// Other addresses.
    pub emails: Vec<String>,
    /// A few words with it.
    pub note: String,
    /// As which files.
    pub formats: Vec<Format>,
}

/// Sends a report now and says how that went.
pub async fn deliver(
    db: &Store,
    settings: &Settings,
    mailer: &Mailer,
    id: i64,
    mut out: Outgoing,
    by: &By<'_>,
) -> Result<(), ReportError> {
    for m in &mut out.emails {
        *m = m.trim().to_owned();
    }
    if let Some(bad) = out.emails.iter().find(|m| !is_email(m)) {
        return Err(invalid("emails", &format!("{bad} is not an email address.")));
    }
    if out.formats.is_empty() {
        return Err(invalid("formats", "Choose PDF or Word."));
    }
    if out.note.chars().count() > 2_000 {
        return Err(invalid("note", "This can have 2,000 characters."));
    }
    if out.users.len() + out.emails.len() > PEOPLE {
        return Err(invalid("emails", "A report can go to 50 people."));
    }
    if !mailer
        .is_configured(settings)
        .await
        .map_err(ReportError::internal)?
    {
        return Err(ReportError::NotNow(crate::mail::NOT_SET_UP.to_owned()));
    }
    let mut tx = db.pool().begin().await?;
    // That the person may see it was checked when it was opened; the draft
    // itself goes as it is now.
    super::open(&mut tx, by.scope, id).await?;
    let to = addresses(&mut tx, id, &out.users, &out.emails).await?;
    if to.is_empty() {
        return Err(invalid(
            "users",
            "None of these people has an email address and may see this report.",
        ));
    }
    let mut queued = Vec::new();
    for address in &to {
        queued.push(store::queue_mail(&mut tx, id, address, out.note.trim(), &formats(&out.formats)).await?);
    }
    note(&mut tx, (by.actor, by.origin), "send", id, json!({"to": to})).await?;
    tx.commit().await?;
    let mut failed = None;
    for mail in queued {
        let mut conn = db.pool().acquire().await?;
        let claimed = store::claim_mail(&mut conn, Some(mail)).await?;
        drop(conn);
        // Or the schedule took it, and sends it just now.
        if let Some(m) = claimed {
            if let Some(why) = send(db, settings, mailer, &m).await? {
                failed = Some(format!("{}: {why}", m.address));
            }
        }
    }
    match failed {
        None => Ok(()),
        Some(why) => Err(ReportError::NotNow(format!(
            "Not everyone got it yet. Sentinel tries again for some hours. {why}"
        ))),
    }
}

/// Sends one email. Gives the reason when that did not work.
async fn send(
    db: &Store,
    settings: &Settings,
    mailer: &Mailer,
    m: &Mail,
) -> Result<Option<String>, ReportError> {
    let result = match compose(db, settings, m).await {
        Ok(email) => mailer.send(settings, email).await.map_err(|e| e.to_string()),
        Err(ReportError::Store(e)) => return Err(e.into()),
        Err(e) => Err(e.to_string()),
    };
    let mut conn = db.pool().acquire().await?;
    let tried = usize::try_from(m.attempts - 1).unwrap_or_default();
    let failed = result
        .as_ref()
        .err()
        .map(|why| (why.as_str(), AGAIN.get(tried).copied()));
    store::mail_tried(&mut conn, m, failed).await?;
    if let Some((why, again)) = failed {
        tracing::warn!(
            report = m.report_id,
            error = why,
            again_in = again,
            "sending a report failed"
        );
    }
    Ok(result.err())
}

async fn compose(db: &Store, settings: &Settings, m: &Mail) -> Result<Email, ReportError> {
    let mut conn = db.pool().acquire().await?;
    let report = store::reports(&mut conn, Some(m.report_id))
        .await?
        .pop()
        .ok_or(ReportError::NotFound)?;
    let open = assemble(&mut conn, report, now()).await?;
    let mut files: Vec<File> = Vec::new();
    for f in &m.formats {
        let format = if f == "pdf" { Format::Pdf } else { Format::Docx };
        files.push(file(&mut conn, &open, None, format).await?);
    }
    let waits = m.formats.is_empty();
    let links: Vec<_> = text_setting(settings, "general.external_url")
        .await
        .map(|url| email::Link {
            label: if waits {
                "Finish the report"
            } else {
                "Open the report"
            }
            .to_owned(),
            url: format!("{}/reports/{}", url.trim_end_matches('/'), open.report.id),
        })
        .into_iter()
        .collect();
    let body = body(&open, &m.note, waits);
    let parts = email::Parts {
        kind: "report",
        severity: None,
        body: &body,
        links: &links,
        why: if waits {
            "You get this because you set up this report."
        } else {
            ""
        },
    };
    let subject = if waits {
        format!("Ready for you to finish: {}", open.paper.title)
    } else {
        format!("{}, {}", open.paper.title, open.report.covers)
    };
    Ok(Email {
        to: m.address.clone(),
        subject: crate::alerts::message::line(&subject, 250),
        body: email::plain(&parts),
        html: Some(email::html(&parts)),
        attachments: files
            .into_iter()
            .map(|f| Attachment {
                name: f.name,
                media_type: f.format.media_type(),
                bytes: f.bytes,
            })
            .collect(),
    })
}

/// What an email says: the sender's words, or the summary.
fn body(open: &Open, note: &str, waits: bool) -> String {
    let paper: Document = trimmed(open.paper.clone());
    let mut out = format!("{}\n{}", paper.title, paper.subtitle);
    if waits {
        out += "\n\nThis report is made. Write its summary and make it final; then it goes out.";
        return out;
    }
    let summary = paper
        .sections
        .iter()
        .filter(|s| s.kind == "summary")
        .flat_map(|s| &s.blocks)
        .find_map(|b| match b {
            Block::Words { text } => Some(text.trim()),
            _ => None,
        });
    for text in [Some(note.trim()), summary].into_iter().flatten() {
        if !text.is_empty() {
            out += &format!("\n\n{text}");
        }
    }
    out
}
