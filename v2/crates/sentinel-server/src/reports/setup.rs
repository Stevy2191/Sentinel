//! What people set for a report: its time, what counts, its parts, its look,
//! and when and to whom it goes. Checked here before anything is saved.

use std::collections::{BTreeMap, HashSet};

use sentinel_report::Paper;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use super::time::{Clock, Span, weekday};
use crate::time_periods::is_time;

/// The most parts a report has.
const PARTS: usize = 40;
/// The most people and addresses it goes to.
pub const PEOPLE: usize = 50;

/// What a report is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
#[schema(as = ReportKind)]
pub enum Kind {
    /// One incident.
    Incident,
    /// Everything in some days.
    Period,
}

impl Kind {
    /// As it is stored.
    pub fn key(self) -> &'static str {
        match self {
            Self::Incident => "incident",
            Self::Period => "period",
        }
    }
}

/// How often, or how long.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
#[schema(as = ReportEvery)]
pub enum Every {
    /// A day.
    Day,
    /// A week, from Monday.
    Week,
    /// A month.
    Month,
    /// A quarter of a year.
    Quarter,
    /// A year.
    Year,
}

/// Which days a report covers, seen from the day it is made.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(untagged)]
#[schema(as = ReportPeriod)]
pub enum Period {
    /// The whole one before: last month, say.
    Last {
        /// Of what.
        last: Every,
    },
    /// This many days, up to yesterday.
    Days {
        /// 1 to 731.
        days: u16,
    },
    /// Days that stay the same.
    Dates {
        /// The first, `YYYY-MM-DD`.
        from: String,
        /// The last.
        to: String,
    },
}

/// Which problems are incidents in a report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = ReportCovers)]
pub struct Covers {
    /// Only in these folders and sites; none: everywhere.
    pub folders: Vec<i64>,
    /// Only hosts in one of these host groups.
    pub groups: Vec<i64>,
    /// Only hosts with these tags: tag group and choice.
    pub tags: Vec<(i64, i64)>,
    /// The least severity.
    pub severity: String,
    /// Only what took something down.
    pub only_down: bool,
    /// Outside services too.
    pub outside: bool,
    /// Those that began in planned downtime too.
    pub downtime: bool,
    /// Shorter ones are left out (minutes).
    pub minutes: u32,
}

/// In which order incidents are listed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
#[schema(as = ReportOrder)]
pub enum Order {
    /// The oldest first.
    Time,
    /// The longest first.
    Longest,
    /// The most serious first.
    Severity,
}

/// How a comparison is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
#[schema(as = ReportShow)]
pub enum Show {
    /// Bars below each other.
    Bars,
    /// Columns side by side.
    Columns,
    /// A table.
    Table,
}

/// What gets a row of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
#[schema(as = ReportPer)]
pub enum Per {
    /// A site.
    Site,
    /// A device.
    Device,
}

/// A line that a person adds to a timeline.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = ReportNote)]
pub struct Note {
    /// When, in the report's time zone: `2026-12-09T14:20`.
    pub at: String,
    /// What happened.
    pub text: String,
}

/// One part of a report.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = ReportPart)]
pub struct Part {
    /// Names it within the report.
    pub id: String,
    /// What it shows: `figures`, `incidents`, `text` and so on.
    pub kind: String,
    /// Its heading; empty for none.
    pub title: String,
    /// It is in the report.
    pub on: bool,
    /// Begins on a new page.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub new_page: bool,
    /// At most this many rows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub most: Option<u16>,
    /// Order of a list.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order: Option<Order>,
    /// How it is drawn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show: Option<Show>,
    /// What gets a row.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub per: Option<Per>,
    /// The availability to reach, in percent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<f64>,
    /// Words that are the same in every report.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// Rows to leave out, by their keys.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub without: Vec<String>,
    /// Of a timeline: entries that people added.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<Note>,
    /// Rows that people added to its figures or its table: a text per column.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub added: Vec<Vec<String>>,
    /// Of a chart: the value it shows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<i64>,
}

/// When a report runs by itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = ReportSchedule)]
pub struct Schedule {
    /// It does.
    pub on: bool,
    /// How often; not yearly.
    pub every: Every,
    /// Weekly: `mon` to `sun`.
    pub weekday: String,
    /// Monthly, and in the first month of a quarter: the day, or the last one
    /// of a shorter month.
    pub day: i8,
    /// `HH:MM`.
    pub time: String,
    /// Time zone, e.g. `America/Chicago`; also that of all times in the report.
    pub zone: String,
}

/// How a report looks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = ReportLook)]
pub struct Look {
    /// The organization's name.
    pub organization: String,
    /// Accent color, `#rrggbb`.
    pub color: String,
    /// Paper size.
    pub paper: Paper,
    /// A line at the foot of every page.
    pub footer: String,
    /// With the logo.
    pub logo: bool,
}

impl Default for Look {
    fn default() -> Self {
        let l = sentinel_report::Look::default();
        Self {
            organization: l.organization,
            color: l.color,
            paper: l.paper,
            footer: l.footer,
            logo: true,
        }
    }
}

/// A file a report is sent as.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
#[schema(as = ReportFormat)]
pub enum Format {
    /// PDF.
    Pdf,
    /// Word.
    Docx,
}

/// A report about a period, as people put it together.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = ReportSetup)]
pub struct Setup {
    /// Its name in the list, 1 to 150 characters.
    pub name: String,
    /// `period`.
    pub kind: Kind,
    /// What is printed at the top; empty: the name.
    pub title: String,
    /// Which days.
    pub period: Period,
    /// Beside the period before it.
    pub compare: bool,
    /// What counts as an incident.
    pub covers: Covers,
    /// Its parts, in order.
    pub parts: Vec<Part>,
    /// Its look.
    pub look: Look,
    /// When it runs.
    pub schedule: Schedule,
    /// Accounts it goes to.
    pub users: Vec<i64>,
    /// Other addresses it goes to.
    pub emails: Vec<String>,
    /// As which files.
    pub formats: Vec<Format>,
    /// It waits as a draft until a person makes it final.
    pub review: bool,
}

const SHARED: &[&str] = &["figures", "summary", "follow_ups", "text"];
const OF_INCIDENT: &[&str] = &["cause", "affected", "chart", "timeline", "told"];
const OF_PERIOD: &[&str] = &[
    "trend",
    "by_site",
    "by_cause",
    "by_category",
    "by_severity",
    "incidents",
    "availability",
    "often",
    "downtimes",
];

/// The fields that need attention.
pub type Wrong = BTreeMap<String, String>;

fn wrong(e: &mut Wrong, field: &str, why: &str) {
    e.entry(field.to_owned()).or_insert_with(|| why.to_owned());
}

/// A line of text: no line breaks or other control characters.
fn is_line(text: &str, most: usize) -> bool {
    text.chars().count() <= most && !text.chars().any(char::is_control)
}

/// What is wrong with a title or name, if anything.
pub fn check_title(e: &mut Wrong, field: &str, title: &str) {
    if title.trim().is_empty() || !is_line(title, 150) {
        wrong(e, field, "Enter 1 to 150 characters.");
    }
}

/// Checks the parts of a report.
pub fn check_parts(e: &mut Wrong, kind: Kind, parts: &[Part]) {
    let of = match kind {
        Kind::Incident => OF_INCIDENT,
        Kind::Period => OF_PERIOD,
    };
    let mut ids = HashSet::new();
    for p in parts {
        let known = SHARED.contains(&p.kind.as_str()) || of.contains(&p.kind.as_str());
        let id = (1..=20).contains(&p.id.len()) && p.id.bytes().all(|b| b.is_ascii_alphanumeric());
        if !known || !id || !ids.insert(&p.id) {
            wrong(e, "parts", "A part is not one that this report can have.");
        } else if !is_line(&p.title, 100) {
            wrong(e, "parts", "A heading can have 100 characters.");
        } else if p.text.as_ref().is_some_and(|t| t.chars().count() > 5_000) {
            wrong(e, "parts", "A text can have 5,000 characters.");
        } else if p.most == Some(0)
            || p.target
                .is_some_and(|t| !t.is_finite() || !(0.0..=100.0).contains(&t))
        {
            wrong(e, "parts", "A number is out of range.");
        } else if p.without.len() > 2_000
            || p.without.iter().any(|w| w.chars().count() > 400)
            || p.notes.len() > 200
            || p.notes
                .iter()
                .any(|n| n.text.trim().is_empty() || n.text.chars().count() > 500 || n.at.len() > 25)
        {
            wrong(
                e,
                "parts",
                "A timeline entry needs a time and up to 500 characters.",
            );
        } else if p.added.len() > 100
            || p.added
                .iter()
                .any(|r| r.len() > 8 || r.iter().any(|t| !is_line(t, 1_000)))
        {
            wrong(
                e,
                "parts",
                "A row that you add can have 1,000 characters in a column.",
            );
        }
    }
    if parts.len() > PARTS {
        wrong(e, "parts", "A report can have 40 parts.");
    }
}

fn check_look(e: &mut Wrong, l: &Look) {
    let hex = l
        .color
        .strip_prefix('#')
        .is_some_and(|c| c.len() == 6 && c.bytes().all(|b| b.is_ascii_hexdigit()));
    if !hex {
        wrong(e, "color", "Choose a color.");
    }
    if !is_line(&l.organization, 100) {
        wrong(e, "organization", "This can have 100 characters.");
    }
    if !is_line(&l.footer, 200) {
        wrong(e, "footer", "This can have 200 characters.");
    }
}

/// Whether this is an email address.
pub fn is_email(text: &str) -> bool {
    // "Name <a@example.org>" is for senders; here it could hide the address.
    text.len() <= 254 && !text.contains(['<', '>', ' ']) && text.parse::<lettre::Address>().is_ok()
}

impl Setup {
    /// Puts typed text in order and says which fields need attention.
    pub fn check(&mut self) -> Result<Clock, Wrong> {
        let e = &mut Wrong::new();
        self.name = self.name.trim().to_owned();
        self.title = self.title.trim().to_owned();
        for m in &mut self.emails {
            *m = m.trim().to_owned();
        }
        check_title(e, "name", &self.name);
        if !is_line(&self.title, 150) {
            wrong(e, "title", "This can have 150 characters.");
        }
        if self.kind != Kind::Period {
            wrong(e, "kind", "Only a report about a period can be saved.");
        }
        let clock = self.check_what(e);
        let s = &self.schedule;
        if s.every == Every::Year {
            wrong(e, "every", "Choose how often.");
        }
        if weekday(&s.weekday).is_none() {
            wrong(e, "weekday", "Choose a day.");
        }
        if !(1..=31).contains(&s.day) {
            wrong(e, "day", "Choose a day from 1 to 31.");
        }
        if !is_time(&s.time, false) {
            wrong(e, "time", "Enter a time such as 07:00.");
        }
        if let Some(bad) = self.emails.iter().find(|m| !is_email(m)) {
            wrong(e, "emails", &format!("{bad} is not an email address."));
        }
        if self.emails.len() + self.users.len() > PEOPLE {
            wrong(e, "emails", "A report can go to 50 people.");
        }
        let anyone = !self.emails.is_empty() || !self.users.is_empty();
        if s.on && anyone && self.formats.is_empty() {
            wrong(e, "formats", "Choose PDF or Word.");
        }
        match clock {
            Some(c) if e.is_empty() => Ok(c),
            _ => Err(std::mem::take(e)),
        }
    }

    /// Checks what a preview needs; gives the clock of its time zone.
    pub fn check_what(&self, e: &mut Wrong) -> Option<Clock> {
        check_parts(e, Kind::Period, &self.parts);
        check_look(e, &self.look);
        if severities(&self.covers.severity).is_empty() {
            wrong(e, "severity", "Choose a severity.");
        }
        if self.covers.minutes > 10_080 {
            wrong(e, "minutes", "Enter 0 to 10080 minutes.");
        }
        if [
            self.covers.folders.len(),
            self.covers.groups.len(),
            self.covers.tags.len(),
        ]
        .iter()
        .any(|n| *n > 200)
        {
            wrong(e, "folders", "Choose 200 at most.");
        }
        if let Err(why) = Span::of(&self.period, jiff::civil::date(2026, 1, 1)) {
            wrong(e, "period", why);
        }
        let clock = Clock::new(&self.schedule.zone);
        if clock.is_none() {
            wrong(e, "zone", "Choose a time zone.");
        }
        clock
    }

    /// What is printed at the top.
    pub fn heading(&self) -> &str {
        if self.title.is_empty() {
            &self.name
        } else {
            &self.title
        }
    }
}

/// This severity and those above it, worst first; none when it is not one.
pub fn severities(least: &str) -> Vec<String> {
    let all = sentinel_store::problem_list::SEVERITIES;
    let end = all.iter().position(|s| *s == least).map_or(0, |i| i + 1);
    all.iter().take(end).map(|s| (*s).to_owned()).collect()
}

/// The parts that a report about an incident has when nobody chose others.
pub fn incident_parts() -> Vec<Part> {
    [
        ("figures", ""),
        ("summary", "Summary"),
        ("cause", "Root cause"),
        ("affected", "What was affected"),
        ("chart", "Before, during and after"),
        ("timeline", "Timeline"),
        ("told", "Who was told"),
        ("follow_ups", "Follow-ups"),
    ]
    .iter()
    .enumerate()
    .map(|(i, (kind, title))| Part {
        id: format!("p{}", i + 1),
        kind: (*kind).to_owned(),
        title: (*title).to_owned(),
        on: true,
        new_page: false,
        most: None,
        order: None,
        show: None,
        per: None,
        target: None,
        text: None,
        without: Vec::new(),
        notes: Vec::new(),
        added: Vec::new(),
        value: None,
    })
    .collect()
}
