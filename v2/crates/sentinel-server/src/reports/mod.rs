//! Reports (phase 5, H1 to H4): about one incident, or about a period, put
//! together by people, made on a schedule, sent by email. A draft reads its
//! facts every time it is opened; a final one is kept as it was. Developer
//! notes: `v2/docs/dev/reports.md`.

mod facts;
mod incident;
mod period;
mod send;
pub mod setup;
mod time;

use std::collections::BTreeMap;

use sentinel_report::{Block, Document, Fact, Logo, LogoKind};
use sentinel_store::audit::{self, Actor, AuditEvent, Change, ChangeAction, Origin, Outcome};
use sentinel_store::reports::{self as store, Defaults, FollowUp, NewReport, NewSetup, Report};
use sentinel_store::{Store, StoreError, folders};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::PgConnection;

pub use facts::Choice;
pub use incident::Line;
pub use send::{Outgoing, deliver, spawn, tick};
use setup::{Covers, Format, Kind, Look, Part, Setup, Wrong};
use time::{Clock, Span};

use crate::access::Scope;

/// Saved reports there can be.
const MOST: usize = 200;
/// The largest logo.
pub const MAX_LOGO: usize = 500_000;

/// What a person can say an incident came from, and how reports write it.
pub const CAUSES: [(&str, &str); 10] = [
    ("provider", "Internet or phone provider"),
    ("power", "Power"),
    ("cable", "Cable or fiber"),
    ("equipment", "Equipment failure"),
    ("software", "Software"),
    ("change", "Change we made"),
    ("capacity", "Full or overloaded"),
    ("security", "Security"),
    ("outside", "Someone else’s service"),
    ("other", "Something else"),
];

fn cause_name(key: Option<&str>) -> Option<&'static str> {
    CAUSES
        .iter()
        .find(|(k, _)| Some(*k) == key)
        .map(|(_, name)| *name)
}

/// Why something about a report was not done.
#[derive(Debug, thiserror::Error)]
pub enum ReportError {
    /// There is none, or the person may not see it.
    #[error("The report was not found.")]
    NotFound,
    /// Fields need attention.
    #[error("Some fields need attention.")]
    Invalid(Wrong),
    /// Not in the state it is in.
    #[error("{0}")]
    NotNow(String),
    /// Something broke.
    #[error("{0}")]
    Internal(String),
    /// The database.
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl ReportError {
    fn internal(e: impl std::fmt::Display) -> Self {
        Self::Internal(e.to_string())
    }
}

impl From<sqlx::Error> for ReportError {
    fn from(e: sqlx::Error) -> Self {
        Self::Store(e.into())
    }
}

fn invalid(field: &str, why: &str) -> ReportError {
    ReportError::Invalid(BTreeMap::from([(field.to_owned(), why.to_owned())]))
}

/// Who does something.
#[derive(Debug, Clone)]
pub struct By<'a> {
    /// The account, if a person does it.
    pub user_id: Option<i64>,
    /// The name that reports show.
    pub name: &'a str,
    /// For the audit log.
    pub actor: &'a Actor,
    /// Where from.
    pub origin: &'a Origin,
    /// What they may see.
    pub scope: &'a Scope,
}

/// What a report is made from, as it is stored with it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Basis {
    kind: Kind,
    zone: String,
    parts: Vec<Part>,
    look: Look,
    covers: Covers,
    compare: bool,
    span: Option<Span>,
    /// Of an incident: only hosts in these folders and below.
    within: Option<Vec<i64>>,
}

impl Basis {
    fn of(s: &Setup, span: Span) -> Self {
        Self {
            kind: Kind::Period,
            zone: s.schedule.zone.clone(),
            parts: s.parts.clone(),
            look: s.look.clone(),
            covers: s.covers.clone(),
            compare: s.compare,
            span: Some(span),
            within: None,
        }
    }

    fn clock(&self) -> Result<Clock, ReportError> {
        Clock::new(&self.zone).ok_or_else(|| ReportError::Internal(format!("no time zone {}", self.zone)))
    }
}

fn paper_look(l: &Look) -> sentinel_report::Look {
    sentinel_report::Look {
        organization: l.organization.clone(),
        color: l.color.clone(),
        paper: l.paper,
        footer: l.footer.clone(),
        logo: l.logo,
    }
}

/// Everything about a report that its page shows.
#[derive(Debug, Clone)]
pub struct Open {
    /// The report.
    pub report: Report,
    /// On paper.
    pub paper: Document,
    /// Its parts.
    pub parts: Vec<Part>,
    /// What people wrote.
    pub words: BTreeMap<String, String>,
    /// Its problems: id and title.
    pub problems: Vec<(i64, String)>,
    /// What a person says it came from.
    pub cause: Option<String>,
    /// What its timeline can have.
    pub entries: Vec<Line>,
    /// What its chart can show.
    pub values: Vec<Choice>,
    /// Its follow-ups.
    pub follow_ups: Vec<FollowUp>,
    /// Earlier versions, with when each was final.
    pub versions: Vec<(i32, i64)>,
}

/// Whether someone who sees this much may see something about these folders
/// (`None`: about everything).
pub fn sees(scope: &Scope, folders: Option<&[i64]>) -> bool {
    match folders {
        _ if scope.is_all() => true,
        None => false,
        Some(f) => f.iter().all(|f| scope.sees_folder(*f)),
    }
}

fn now() -> i64 {
    jiff::Timestamp::now().as_second()
}

fn json_of(v: &impl Serialize) -> Result<Value, ReportError> {
    serde_json::to_value(v).map_err(ReportError::internal)
}

fn read<T: serde::de::DeserializeOwned>(v: &Value) -> Result<T, ReportError> {
    T::deserialize(v).map_err(ReportError::internal)
}

async fn record(
    conn: &mut PgConnection,
    by: &By<'_>,
    kind: &str,
    id: i64,
    before: Option<Value>,
    after: Option<Value>,
) -> Result<(), StoreError> {
    let action = match (&before, &after) {
        (None, _) => ChangeAction::Create,
        (_, None) => ChangeAction::Delete,
        _ => ChangeAction::Update,
    };
    let change = Change {
        object_type: kind,
        object_id: &id.to_string(),
        action,
        before,
        after,
    };
    audit::record_change(conn, by.actor, by.origin, &change)
        .await
        .map(drop)
}

/// Writes down that something was done with a report.
pub(super) async fn note(
    conn: &mut PgConnection,
    (actor, origin): (&Actor, &Origin),
    what: &str,
    id: i64,
    detail: Value,
) -> Result<(), StoreError> {
    let event = AuditEvent {
        action: &format!("report.{what}"),
        outcome: Outcome::Success,
        target: Some(("report", &id.to_string())),
        detail,
    };
    audit::audit(conn, actor, origin, &event).await.map(drop)
}

// Saved reports.

/// Keeps a saved report to what the person may see: nothing chosen means all
/// of that.
fn settle_folders(covers: &mut Covers, scope: &Scope) -> Result<(), ReportError> {
    let Scope::Folders { roots, .. } = scope else {
        return Ok(());
    };
    if covers.folders.is_empty() {
        covers.folders.clone_from(roots);
    }
    if covers.folders.iter().all(|f| scope.sees_folder(*f)) {
        Ok(())
    } else {
        Err(invalid("folders", "Choose folders that you can see."))
    }
}

fn folders_of(covers: &Covers) -> Option<Vec<i64>> {
    (!covers.folders.is_empty()).then(|| covers.folders.clone())
}

/// A saved report with what people set.
#[derive(Debug, Clone)]
pub struct Saved {
    /// The row.
    pub row: store::Setup,
    /// What people set.
    pub setup: Setup,
    /// Its time and what it covers, in words.
    pub about: String,
}

async fn saved(conn: &mut PgConnection, row: store::Setup) -> Result<Saved, ReportError> {
    let setup: Setup = read(&row.content)?;
    let clock = Clock::new(&setup.schedule.zone).ok_or(ReportError::NotFound)?;
    let when = match (&setup.period, Span::of(&setup.period, clock.day(now()))) {
        (setup::Period::Last { last }, _) => match last {
            setup::Every::Day => "Yesterday".to_owned(),
            setup::Every::Week => "Last week".to_owned(),
            setup::Every::Month => "Last month".to_owned(),
            setup::Every::Quarter => "Last quarter".to_owned(),
            setup::Every::Year => "Last year".to_owned(),
        },
        (setup::Period::Days { days }, _) => format!("The last {}", time::counted(usize::from(*days), "day")),
        (setup::Period::Dates { .. }, Ok(span)) => span.text(),
        (setup::Period::Dates { .. }, Err(_)) => String::new(),
    };
    let places = facts::places(conn, &setup.covers).await?;
    let basis = Basis::of(
        &setup,
        Span {
            from: jiff::civil::Date::ZERO,
            until: jiff::civil::Date::ZERO,
            unit: None,
        },
    );
    let about = format!("{when} · {}", period::covers(&basis, &places));
    Ok(Saved { row, setup, about })
}

/// The saved reports a person may see, by name.
pub async fn setups(conn: &mut PgConnection, scope: &Scope) -> Result<Vec<Saved>, ReportError> {
    let mut out = Vec::new();
    for row in store::setups(conn, None).await? {
        if sees(scope, row.folders.as_deref()) {
            out.push(saved(conn, row).await?);
        }
    }
    Ok(out)
}

/// One saved report.
pub async fn setup_of(conn: &mut PgConnection, scope: &Scope, id: i64) -> Result<Saved, ReportError> {
    let row = store::setups(conn, Some(id))
        .await?
        .pop()
        .filter(|s| sees(scope, s.folders.as_deref()))
        .ok_or(ReportError::NotFound)?;
    saved(conn, row).await
}

/// Saves a new report (`id` `None`) or changes one.
pub async fn save_setup(
    db: &Store,
    id: Option<i64>,
    mut input: Setup,
    by: &By<'_>,
) -> Result<Saved, ReportError> {
    let clock = input.check().map_err(ReportError::Invalid)?;
    let mut tx = db.pool().begin().await?;
    let was = match id {
        Some(id) => Some(setup_of(&mut tx, by.scope, id).await?),
        None if store::setups(&mut tx, None).await?.len() >= MOST => {
            return Err(ReportError::NotNow(
                "That is enough; delete one first.".to_owned(),
            ));
        }
        None => None,
    };
    settle_folders(&mut input.covers, by.scope)?;
    let next_at = input
        .schedule
        .on
        .then(|| clock.next(&input.schedule, now()))
        .flatten();
    let content = json_of(&input)?;
    let folders = folders_of(&input.covers);
    let row = NewSetup {
        name: &input.name,
        content: &content,
        folders: folders.as_deref(),
        next_at,
    };
    let saved_id = match id {
        Some(id) => store::update_setup(&mut tx, id, &row).await.map(|()| id),
        None => store::insert_setup(&mut tx, &row, (by.user_id, by.name)).await,
    }
    .map_err(|e| match e.unique_violation() {
        Some(store::NAME_TAKEN) => invalid("name", "Another report already has this name."),
        _ => e.into(),
    })?;
    // The next new report begins with the look of the last one.
    if by.scope.is_all() {
        let look = Defaults {
            look: Some(json_of(&input.look)?),
            incident_parts: None,
        };
        store::set_defaults(&mut tx, &look).await?;
    }
    let before = was.map(|w| w.row.content);
    record(&mut tx, by, "report_setup", saved_id, before, Some(content)).await?;
    let out = setup_of(&mut tx, by.scope, saved_id).await?;
    tx.commit().await?;
    Ok(out)
}

/// Deletes a saved report; what was made from it stays.
pub async fn delete_setup(db: &Store, id: i64, by: &By<'_>) -> Result<(), ReportError> {
    let mut tx = db.pool().begin().await?;
    let was = setup_of(&mut tx, by.scope, id).await?;
    store::delete_setup(&mut tx, id).await?;
    record(&mut tx, by, "report_setup", id, Some(was.row.content), None).await?;
    tx.commit().await?;
    Ok(())
}

/// How a report would look if it were made now.
pub async fn preview(conn: &mut PgConnection, mut s: Setup, by: &By<'_>) -> Result<Document, ReportError> {
    let mut e = Wrong::new();
    let clock = s.check_what(&mut e);
    let Some(clock) = clock.filter(|_| e.is_empty()) else {
        return Err(ReportError::Invalid(e));
    };
    settle_folders(&mut s.covers, by.scope)?;
    let now = now();
    let span = Span::of(&s.period, clock.day(now)).map_err(|why| invalid("period", why))?;
    let title = if s.heading().is_empty() {
        "New report"
    } else {
        s.heading()
    };
    let frame = period::Frame {
        title: title.to_owned(),
        about: vec![fact("Prepared by", by.name), fact("Made", &clock.full(now))],
        words: BTreeMap::new(),
    };
    let basis = Basis::of(&s, span);
    let facts = facts::period(conn, &basis, &span, &clock, now).await?;
    Ok(period::build(&basis, span, &clock, &facts, frame))
}

/// Makes a report from a saved one, as of a moment. It is a draft.
async fn make(
    conn: &mut PgConnection,
    s: &Saved,
    by: Option<(Option<i64>, &str)>,
    at: i64,
) -> Result<i64, ReportError> {
    let clock = Clock::new(&s.setup.schedule.zone).ok_or(ReportError::NotFound)?;
    let span = Span::of(&s.setup.period, clock.day(at)).map_err(|why| invalid("period", why))?;
    let new = NewReport {
        setup_id: Some(s.row.id),
        kind: Kind::Period.key(),
        title: s.setup.heading(),
        covers: &span.text(),
        folders: s.row.folders.as_deref(),
        basis: &json_of(&Basis::of(&s.setup, span))?,
        problems: &[],
        by,
        // What a person makes goes out when that person sends it.
        send_after: by.is_none() && s.setup.review,
    };
    Ok(store::insert_report(conn, &new).await?)
}

/// Makes a report from a saved one now.
pub async fn make_now(db: &Store, setup: i64, by: &By<'_>) -> Result<i64, ReportError> {
    let mut tx = db.pool().begin().await?;
    let s = setup_of(&mut tx, by.scope, setup).await?;
    let id = make(&mut tx, &s, Some((by.user_id, by.name)), now()).await?;
    note(
        &mut tx,
        (by.actor, by.origin),
        "make",
        id,
        json!({"name": s.setup.name}),
    )
    .await?;
    tx.commit().await?;
    Ok(id)
}

// Reports.

fn fact(label: &str, value: &str) -> Fact {
    Fact {
        label: label.to_owned(),
        value: value.to_owned(),
    }
}

/// Makes the report about an incident from some problems.
pub async fn make_incident(db: &Store, problems: &[i64], by: &By<'_>) -> Result<i64, ReportError> {
    if problems.is_empty() || problems.len() > 50 {
        return Err(invalid("problems", "Choose 1 to 50 problems."));
    }
    let mut tx = db.pool().begin().await?;
    let defaults = store::defaults(&mut tx).await?;
    let mut look: Look = match &defaults.look {
        Some(l) => read(l)?,
        None => Look::default(),
    };
    look.logo = true;
    let basis = Basis {
        kind: Kind::Incident,
        zone: folders::top_time_zone(&mut tx).await?,
        parts: match &defaults.incident_parts {
            Some(p) => read(p)?,
            None => setup::incident_parts(),
        },
        look,
        covers: Covers {
            folders: Vec::new(),
            groups: Vec::new(),
            tags: Vec::new(),
            severity: "information".to_owned(),
            only_down: false,
            outside: true,
            downtime: true,
            minutes: 0,
        },
        compare: false,
        span: None,
        within: match by.scope {
            Scope::All => None,
            Scope::Folders { roots, .. } => Some(roots.clone()),
        },
    };
    let found = facts::incident(&mut tx, &basis, problems, 0, now()).await?;
    let list = &found.facts.problems;
    if list.len() != problems.len() || list.iter().any(|p| !by.scope.sees_folder(p.folder_id)) {
        return Err(invalid(
            "problems",
            "One of these problems is not there any more.",
        ));
    }
    let clock = basis.clock()?;
    let first = list.first().ok_or(ReportError::NotFound)?;
    let title: String = period::title(first).chars().take(150).collect();
    let new = NewReport {
        setup_id: None,
        kind: Kind::Incident.key(),
        title: &title,
        covers: &clock.day(first.from).strftime("%b %-d, %Y").to_string(),
        folders: Some(&found.folders),
        basis: &json_of(&basis)?,
        problems,
        by: Some((by.user_id, by.name)),
        send_after: false,
    };
    let id = store::insert_report(&mut tx, &new).await?;
    note(
        &mut tx,
        (by.actor, by.origin),
        "make",
        id,
        json!({"title": title}),
    )
    .await?;
    tx.commit().await?;
    Ok(id)
}

/// The reports a person may see, the newest first.
pub async fn list(conn: &mut PgConnection, scope: &Scope) -> Result<Vec<Report>, ReportError> {
    let all = store::reports(conn, None).await?;
    Ok(all
        .into_iter()
        .filter(|r| sees(scope, r.folders.as_deref()))
        .collect())
}

/// One report, with its facts as they are now, or as they were kept.
pub async fn open(conn: &mut PgConnection, scope: &Scope, id: i64) -> Result<Open, ReportError> {
    let report = store::reports(conn, Some(id))
        .await?
        .pop()
        .filter(|r| sees(scope, r.folders.as_deref()))
        .ok_or(ReportError::NotFound)?;
    let out = assemble(conn, report, now()).await?;
    // An incident can have reached further since.
    if sees(scope, out.report.folders.as_deref()) {
        Ok(out)
    } else {
        Err(ReportError::NotFound)
    }
}

async fn assemble(conn: &mut PgConnection, mut report: Report, now: i64) -> Result<Open, ReportError> {
    let basis: Basis = read(&report.basis)?;
    let words: BTreeMap<String, String> = read(&report.words)?;
    let clock = basis.clock()?;
    let kept = store::paper(conn, report.id, None)
        .await?
        .filter(|_| !report.draft);
    let mut about = Vec::new();
    if let Some(name) = &report.made_by {
        about.push(fact("Prepared by", name));
    }
    about.push(fact("Made", &clock.full(report.made_at)));
    if report.version > 1 {
        about.push(fact("Version", &report.version.to_string()));
    }
    let frame = period::Frame {
        title: report.title.clone(),
        about,
        words: words.clone(),
    };
    let mut open = Open {
        paper: Document::default(),
        parts: basis.parts.clone(),
        words,
        problems: Vec::new(),
        cause: None,
        entries: Vec::new(),
        values: Vec::new(),
        follow_ups: store::follow_ups(conn, Some(report.id), None).await?,
        versions: store::versions(conn, report.id).await?,
        report: report.clone(),
    };
    match basis.span {
        Some(span) if kept.is_none() => {
            let facts = facts::period(conn, &basis, &span, &clock, now).await?;
            open.paper = period::build(&basis, span, &clock, &facts, frame);
        }
        Some(_) => {}
        None => {
            let problems = store::problems_of(conn, report.id).await?;
            let found = facts::incident(conn, &basis, &problems, report.id, now).await?;
            let list = &found.facts.problems;
            open.problems = list.iter().map(|p| (p.id, period::title(p))).collect();
            open.cause = list.iter().find_map(|p| p.cause.clone());
            if kept.is_none() {
                open.entries = incident::lines(&basis, &clock, &found.facts);
                open.paper = incident::build(&basis, &clock, &found.facts, frame);
                open.values = found.values;
                report.folders = Some(found.folders);
                open.report = report;
            }
        }
    }
    if let Some(kept) = kept {
        open.paper = read(&kept)?;
    }
    Ok(open)
}

/// Leaves out the parts that say nothing: for paper, not for the editor.
fn trimmed(mut d: Document) -> Document {
    let silent = |b: &Block| matches!(b, Block::Words { text } if text.trim().is_empty());
    d.sections.retain(|s| !s.blocks.iter().all(silent));
    d
}

/// A change to a draft; what is left out stays.
#[derive(Debug, Clone, Default)]
pub struct Edit {
    /// Title.
    pub title: Option<String>,
    /// Parts.
    pub parts: Option<Vec<Part>>,
    /// Words, by part; `None` goes back to Sentinel's own.
    pub words: BTreeMap<String, Option<String>>,
    /// What it came from; `Some(None)`: not known.
    pub cause: Option<Option<String>>,
}

async fn locked(conn: &mut PgConnection, scope: &Scope, id: i64) -> Result<Report, ReportError> {
    store::lock_report(conn, id)
        .await?
        .filter(|r| sees(scope, r.folders.as_deref()))
        .ok_or(ReportError::NotFound)
}

fn still_draft(r: &Report) -> Result<(), ReportError> {
    if r.draft {
        Ok(())
    } else {
        Err(ReportError::NotNow(
            "This report is final. Press “Correct it” to change it.".to_owned(),
        ))
    }
}

/// Changes a draft.
pub async fn edit(db: &Store, id: i64, e: Edit, by: &By<'_>) -> Result<(), ReportError> {
    let mut tx = db.pool().begin().await?;
    let r = locked(&mut tx, by.scope, id).await?;
    still_draft(&r)?;
    let mut basis: Basis = read(&r.basis)?;
    let mut words: BTreeMap<String, String> = read(&r.words)?;
    let mut wrong = Wrong::new();
    let title = e.title.map_or(r.title, |t| t.trim().to_owned());
    setup::check_title(&mut wrong, "title", &title);
    if let Some(parts) = e.parts {
        setup::check_parts(&mut wrong, basis.kind, &parts);
        basis.parts = parts;
    }
    for (part, text) in e.words {
        if !basis.parts.iter().any(|p| p.id == part)
            || text.as_ref().is_some_and(|t| t.chars().count() > 20_000)
        {
            wrong.insert(
                "words".to_owned(),
                "A text can have 20,000 characters.".to_owned(),
            );
        }
        match text {
            Some(t) => words.insert(part, t),
            None => words.remove(&part),
        };
    }
    words.retain(|part, _| basis.parts.iter().any(|p| p.id == *part));
    if let Some(cause) = &e.cause {
        if cause.is_some() && cause_name(cause.as_deref()).is_none() {
            wrong.insert("cause".to_owned(), "Choose one of the causes.".to_owned());
        } else {
            let problems = store::problems_of(&mut tx, id).await?;
            store::set_cause(&mut tx, &problems, cause.as_deref()).await?;
        }
    }
    if !wrong.is_empty() {
        return Err(ReportError::Invalid(wrong));
    }
    store::update_draft(&mut tx, id, &title, &json_of(&basis)?, &json_of(&words)?).await?;
    tx.commit().await?;
    Ok(())
}

/// Says what one problem came from.
pub async fn set_cause(
    db: &Store,
    problem: i64,
    cause: Option<&str>,
    actor: &Actor,
    origin: &Origin,
) -> Result<(), ReportError> {
    if cause.is_some() && cause_name(cause).is_none() {
        return Err(invalid("cause", "Choose one of the causes."));
    }
    let mut tx = db.pool().begin().await?;
    store::set_cause(&mut tx, &[problem], cause).await?;
    let event = AuditEvent {
        action: "problem.cause",
        outcome: Outcome::Success,
        target: Some(("problem", &problem.to_string())),
        detail: json!({"cause": cause}),
    };
    audit::audit(&mut tx, actor, origin, &event).await?;
    tx.commit().await?;
    Ok(())
}

/// Keeps a draft as it is now. Its text and facts never change again.
async fn finish(conn: &mut PgConnection, r: Report, at: i64) -> Result<(), ReportError> {
    let id = r.id;
    let mut open = assemble(conn, r, at).await?;
    let basis: Basis = read(&open.report.basis)?;
    // When it was made says less now than when it became final.
    let final_at = basis.clock()?.full(at);
    for f in &mut open.paper.about {
        if f.label == "Made" {
            *f = fact("Final", &final_at);
        }
    }
    let paper = json_of(&trimmed(open.paper))?;
    store::finish(conn, id, &paper, open.report.folders.as_deref(), at).await?;
    Ok(())
}

/// Makes a draft final, and sends it if it waited for that.
pub async fn make_final(db: &Store, id: i64, by: &By<'_>) -> Result<(), ReportError> {
    let mut tx = db.pool().begin().await?;
    let r = locked(&mut tx, by.scope, id).await?;
    still_draft(&r)?;
    // The first final version of a scheduled report goes out, no correction.
    let sends = r.setup_id.filter(|_| r.send_after && r.version == 1);
    finish(&mut tx, r, now()).await?;
    if !sees(
        by.scope,
        store::reports(&mut tx, Some(id))
            .await?
            .pop()
            .and_then(|r| r.folders)
            .as_deref(),
    ) {
        return Err(ReportError::NotFound);
    }
    if let Some(setup) = sends {
        send::queue_for(&mut tx, setup, id).await?;
    }
    note(&mut tx, (by.actor, by.origin), "final", id, json!({})).await?;
    tx.commit().await?;
    Ok(())
}

/// Makes a final report a draft again, as its next version.
pub async fn reopen(db: &Store, id: i64, by: &By<'_>) -> Result<(), ReportError> {
    let mut tx = db.pool().begin().await?;
    let r = locked(&mut tx, by.scope, id).await?;
    if r.draft {
        return Err(ReportError::NotNow("This report is a draft already.".to_owned()));
    }
    store::reopen(&mut tx, id).await?;
    note(
        &mut tx,
        (by.actor, by.origin),
        "correct",
        id,
        json!({"version": r.version + 1}),
    )
    .await?;
    tx.commit().await?;
    Ok(())
}

/// Deletes a report with its versions.
pub async fn delete(db: &Store, id: i64, by: &By<'_>) -> Result<(), ReportError> {
    let mut tx = db.pool().begin().await?;
    let r = locked(&mut tx, by.scope, id).await?;
    store::delete_report(&mut tx, id).await?;
    note(
        &mut tx,
        (by.actor, by.origin),
        "delete",
        id,
        json!({"title": r.title}),
    )
    .await?;
    tx.commit().await?;
    Ok(())
}

/// New reports about incidents begin with the parts of this one.
pub async fn use_layout(db: &Store, id: i64, by: &By<'_>) -> Result<(), ReportError> {
    let mut tx = db.pool().begin().await?;
    let r = locked(&mut tx, by.scope, id).await?;
    let basis: Basis = read(&r.basis)?;
    if basis.kind != Kind::Incident {
        return Err(ReportError::NotNow(
            "This is for reports about an incident.".to_owned(),
        ));
    }
    // What belongs to this incident alone stays behind.
    let parts: Vec<Part> = basis
        .parts
        .into_iter()
        .map(|p| Part {
            without: Vec::new(),
            notes: Vec::new(),
            value: None,
            ..p
        })
        .collect();
    let new = Defaults {
        look: None,
        incident_parts: Some(json_of(&parts)?),
    };
    store::set_defaults(&mut tx, &new).await?;
    note(&mut tx, (by.actor, by.origin), "layout", id, json!({})).await?;
    tx.commit().await?;
    Ok(())
}

/// The look that new reports begin with.
pub async fn look(conn: &mut PgConnection) -> Result<Look, ReportError> {
    match store::defaults(conn).await?.look {
        Some(l) => read(&l),
        None => Ok(Look::default()),
    }
}

// Follow-ups.

/// What people set of a follow-up; what is left out stays.
#[derive(Debug, Clone, Default)]
pub struct FollowUpEdit {
    /// What.
    pub text: Option<String>,
    /// Who.
    pub owner: Option<String>,
    /// The day it is due, `YYYY-MM-DD`.
    pub due: Option<Option<String>>,
    /// Ticket.
    pub ticket: Option<String>,
    /// It is done.
    pub done: Option<bool>,
}

fn apply(f: &mut FollowUp, e: FollowUpEdit) -> Result<(), ReportError> {
    let mut wrong = Wrong::new();
    let mut set = |field: &str, to: &mut String, text: Option<String>, least: usize, most: usize| {
        let Some(text) = text else { return };
        text.trim().clone_into(to);
        if !(least..=most).contains(&to.chars().count()) || to.chars().any(char::is_control) {
            wrong.insert(field.to_owned(), format!("Enter {least} to {most} characters."));
        }
    };
    set("text", &mut f.text, e.text, 1, 500);
    set("owner", &mut f.owner, e.owner, 0, 150);
    set("ticket", &mut f.ticket, e.ticket, 0, 100);
    if let Some(due) = e.due {
        let day = due.as_ref().map(|d| d.parse::<jiff::civil::Date>());
        match day {
            Some(Ok(d)) if (2000..=2200).contains(&d.year()) => f.due = Some(d.to_string()),
            None => f.due = None,
            Some(_) => {
                wrong.insert("due".to_owned(), "Choose a day.".to_owned());
            }
        }
    }
    match e.done {
        Some(true) if f.done_at.is_none() => f.done_at = Some(now()),
        Some(false) => f.done_at = None,
        _ => {}
    }
    if wrong.is_empty() {
        Ok(())
    } else {
        Err(ReportError::Invalid(wrong))
    }
}

/// The follow-ups a person may see, open ones first.
pub async fn follow_ups(conn: &mut PgConnection, scope: &Scope) -> Result<Vec<FollowUp>, ReportError> {
    let all = store::follow_ups(conn, None, None).await?;
    Ok(all
        .into_iter()
        .filter(|f| sees(scope, f.folders.as_deref()))
        .collect())
}

/// Adds a follow-up to a report, or changes one.
pub async fn save_follow_up(
    db: &Store,
    report: Option<i64>,
    id: Option<i64>,
    e: FollowUpEdit,
    by: &By<'_>,
) -> Result<FollowUp, ReportError> {
    let mut tx = db.pool().begin().await?;
    let was = match (id, report) {
        (Some(id), _) => store::follow_ups(&mut tx, None, Some(id))
            .await?
            .pop()
            .filter(|f| sees(by.scope, f.folders.as_deref()))
            .ok_or_else(|| ReportError::NotNow("This follow-up is not there any more.".to_owned()))?,
        (None, Some(report)) => {
            let r = locked(&mut tx, by.scope, report).await?;
            FollowUp {
                report_id: Some(r.id),
                folders: r.folders,
                ..FollowUp::default()
            }
        }
        (None, None) => return Err(ReportError::NotFound),
    };
    let mut f = was.clone();
    apply(&mut f, e)?;
    if id.is_none() && f.text.is_empty() {
        return Err(invalid("text", "Enter 1 to 500 characters."));
    }
    let shown = |f: &FollowUp| json!({"text": f.text, "owner": f.owner, "due": f.due, "ticket": f.ticket, "done": f.done_at.is_some()});
    let saved = match id {
        Some(id) => {
            store::update_follow_up(&mut tx, &f).await?;
            id
        }
        None => store::insert_follow_up(&mut tx, &f).await?,
    };
    let before = id.map(|_| shown(&was));
    record(&mut tx, by, "follow_up", saved, before, Some(shown(&f))).await?;
    let out = store::follow_ups(&mut tx, None, Some(saved)).await?.pop();
    tx.commit().await?;
    out.ok_or(ReportError::NotFound)
}

/// Deletes a follow-up.
pub async fn delete_follow_up(db: &Store, id: i64, by: &By<'_>) -> Result<(), ReportError> {
    let mut tx = db.pool().begin().await?;
    let f = store::follow_ups(&mut tx, None, Some(id))
        .await?
        .pop()
        .filter(|f| sees(by.scope, f.folders.as_deref()))
        .ok_or(ReportError::NotFound)?;
    store::delete_follow_up(&mut tx, id).await?;
    record(&mut tx, by, "follow_up", id, Some(json!({"text": f.text})), None).await?;
    tx.commit().await?;
    Ok(())
}

// The logo and files.

/// What kind of picture this is, by its first bytes.
fn picture(bytes: &[u8]) -> Option<LogoKind> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some(LogoKind::Png)
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        Some(LogoKind::Jpeg)
    } else {
        None
    }
}

/// Replaces the logo, or takes it away.
pub async fn set_logo(db: &Store, bytes: Option<&[u8]>, by: &By<'_>) -> Result<(), ReportError> {
    let kind = match bytes {
        None => None,
        Some(b) if b.len() > MAX_LOGO => return Err(invalid("data", "A logo can be 500 KB at most.")),
        Some(b) => {
            let wrong = || invalid("data", "Choose a PNG or JPEG picture.");
            let kind = picture(b).ok_or_else(wrong)?;
            // A picture that cannot be printed would break every report.
            let logo = Logo {
                bytes: b.to_vec(),
                kind,
            };
            let tried =
                tokio::task::spawn_blocking(move || sentinel_report::pdf(&Document::default(), Some(&logo)))
                    .await
                    .map_err(ReportError::internal)?;
            tried.map_err(|_| wrong())?;
            Some(if kind == LogoKind::Png { "png" } else { "jpeg" })
        }
    };
    let mut tx = db.pool().begin().await?;
    store::set_logo(&mut tx, bytes.zip(kind)).await?;
    let event = AuditEvent {
        action: "report.logo",
        outcome: Outcome::Success,
        target: None,
        detail: json!({"removed": bytes.is_none()}),
    };
    audit::audit(&mut tx, by.actor, by.origin, &event).await?;
    tx.commit().await?;
    Ok(())
}

/// A file with a report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct File {
    /// Its name.
    pub name: String,
    /// What it is.
    pub format: Format,
    /// What is in it.
    pub bytes: Vec<u8>,
}

impl Format {
    /// Its media type.
    pub fn media_type(self) -> &'static str {
        match self {
            Self::Pdf => "application/pdf",
            Self::Docx => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        }
    }
}

/// A name that every system can save: `Monthly summary, December 2026.pdf`.
fn file_name(title: &str, covers: &str, f: Format) -> String {
    let clean: String = format!("{title}, {covers}")
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || " ,.-_()'".contains(c) {
                c
            } else {
                ' '
            }
        })
        .collect();
    let clean = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    let short: String = clean.chars().take(120).collect();
    let end = match f {
        Format::Pdf => "pdf",
        Format::Docx => "docx",
    };
    format!("{}.{end}", short.trim_matches(['.', ' ']))
}

/// A report as a file: as it is now, or an earlier version.
pub async fn file(
    conn: &mut PgConnection,
    open: &Open,
    version: Option<i32>,
    format: Format,
) -> Result<File, ReportError> {
    let paper = match version.filter(|v| *v != open.report.version) {
        Some(v) => read(
            &store::paper(conn, open.report.id, Some(v))
                .await?
                .ok_or(ReportError::NotFound)?,
        )?,
        None => trimmed(open.paper.clone()),
    };
    let logo = store::logo(conn).await?.and_then(|(bytes, _)| {
        let kind = picture(&bytes)?;
        Some(Logo { bytes, kind })
    });
    let made = tokio::task::spawn_blocking(move || {
        let logo = logo.as_ref().filter(|_| paper.look.logo);
        match format {
            Format::Pdf => sentinel_report::pdf(&paper, logo),
            Format::Docx => sentinel_report::docx(&paper, logo),
        }
    });
    let bytes = made
        .await
        .map_err(ReportError::internal)?
        .map_err(ReportError::internal)?;
    Ok(File {
        name: file_name(&open.report.title, &open.report.covers, format),
        format,
        bytes,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
