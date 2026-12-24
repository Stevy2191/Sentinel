//! Ticketing systems Sentinel can open tickets in. Zoho Desk is the first.
//!
//! Like `sentinel-notify`, this crate only talks to the other system. Which
//! problem gets a ticket, when it closes and what happens after a failure is
//! the server's business. The types here fit any desk; only the module of a
//! desk knows its API. Developer notes: `v2/docs/dev/ticketing.md`.

pub mod zoho;

pub use sentinel_notify::{Retry, SendError, Severity};

/// A ticket to open. All text is plain text; the desk's module escapes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewTicket {
    /// Subject, one line.
    pub subject: String,
    /// What is wrong, one or more lines.
    pub text: String,
    /// The problem in Sentinel.
    pub link: Option<String>,
    /// Severity of the problem; becomes the ticket's priority.
    pub severity: Severity,
    /// Where it goes.
    pub route: Route,
}

/// Who gets a ticket.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Route {
    /// Id of the department or queue.
    pub department: String,
    /// Id of the person, if one is chosen.
    pub assignee: Option<String>,
    /// Other fields to fill in, such as the desk's categories.
    pub fields: Vec<Field>,
}

/// A field of a ticket and what it holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    /// Id for the desk's API.
    pub id: String,
    /// The value, as the desk spells it.
    pub value: String,
}

/// The fields that people fill in on tickets, and with what.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UsedFields {
    /// The fields, the most used first.
    pub fields: Vec<Choice>,
    /// What tickets had in them, in the same order; empty: nothing. Each
    /// combination once, the most common first.
    pub used: Vec<Vec<String>>,
}

/// What a ticket's status means, whatever the desk calls it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// Someone has to do something.
    Open,
    /// Waiting.
    OnHold,
    /// Done.
    Closed,
}

/// A ticket as the desk has it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ticket {
    /// Id for the desk's API.
    pub id: String,
    /// Number people use.
    pub number: String,
    /// The ticket's page, if the desk gave a usable address.
    pub url: Option<String>,
    /// Subject.
    pub subject: String,
    /// The desk's own word for the status.
    pub status: String,
    /// What that status means.
    pub state: State,
    /// Name of the person it is assigned to, if the desk told.
    pub assignee: Option<String>,
    /// Something is written in its Resolution field.
    pub resolved: bool,
    /// How many comments it has, if the desk told.
    pub comments: Option<i64>,
}

/// A comment on a ticket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comment {
    /// Id for the desk's API.
    pub id: String,
    /// Who wrote it.
    pub author: String,
    /// Plain text.
    pub text: String,
}

/// Something to choose from in the settings: a department or a person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    /// Id for the desk's API.
    pub id: String,
    /// Name to show.
    pub name: String,
}
