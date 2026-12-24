//! The texts administrators changed (phase 2, D2): for every channel, or
//! for one. A channel's own text wins, then the one for every channel, then
//! what Sentinel comes with (`message::STANDARD`).

use std::collections::HashMap;

use sentinel_store::alerts::{self as store, Template};
use sentinel_store::audit::{self, Actor, Change, ChangeAction, Origin};
use sentinel_store::{Store, StoreError};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{Connection as _, PgConnection};
use utoipa::ToSchema;

use super::email::{self, Link, Parts};
use super::message::{self, Event, MACROS, Macro, STANDARD, Standard};

/// A text an administrator wrote.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct Changed {
    /// The channel it is for; `null`: every channel without its own.
    pub channel_id: Option<i64>,
    /// The channel's name.
    pub channel: Option<String>,
    /// Which event.
    pub event: String,
    /// Subject.
    pub subject: String,
    /// Text.
    pub body: String,
}

/// Every text.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Templates {
    /// What Sentinel comes with, one per event.
    pub standard: &'static [Standard],
    /// What was changed.
    pub changed: Vec<Changed>,
    /// What the texts can use.
    pub macros: &'static [Macro],
}

/// A text to save.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct TemplateInput {
    /// For this channel only; left out: every channel without its own.
    #[serde(default)]
    pub channel_id: Option<i64>,
    /// Subject, up to 200 characters.
    pub subject: String,
    /// Text, up to 5,000 characters. A line whose macros are all empty is
    /// left out.
    pub body: String,
}

/// What a text looks like with an example problem.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Preview {
    /// Subject.
    pub subject: String,
    /// Plain text, as chat channels get it.
    pub text: String,
    /// The email. Show it only in a sandboxed frame.
    pub html: String,
}

/// Why a text was not saved.
#[derive(Debug, thiserror::Error)]
pub enum TemplateError {
    /// No such event or channel.
    #[error("The message was not found.")]
    NotFound,
    /// A field is wrong.
    #[error("Some fields need attention.")]
    Invalid(&'static str, String),
    /// Database failure.
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl From<sqlx::Error> for TemplateError {
    fn from(e: sqlx::Error) -> Self {
        Self::Store(e.into())
    }
}

fn event(key: &str) -> Result<Event<'static>, TemplateError> {
    Ok(match key {
        "problem" => Event::Opened,
        "repeat" => Event::StillOpen(1_800),
        "recovery" => Event::Resolved(1_800),
        "acknowledged" => Event::Acknowledged("Alex"),
        "worse" => Event::Worse,
        "comment" => Event::Comment("Alex"),
        _ => return Err(TemplateError::NotFound),
    })
}

fn check(t: &TemplateInput) -> Result<(String, String), TemplateError> {
    let subject = t.subject.trim().to_owned();
    let body = t.body.replace("\r\n", "\n").trim().to_owned();
    let length = |s: &str, max| (1..=max).contains(&s.chars().count());
    if !length(&subject, 200) || subject.contains('\n') {
        return Err(TemplateError::Invalid(
            "subject",
            "Enter one line of 1 to 200 characters.".to_owned(),
        ));
    }
    if !length(&body, 5_000) {
        return Err(TemplateError::Invalid(
            "body",
            "Enter 1 to 5,000 characters.".to_owned(),
        ));
    }
    for (field, s) in [("subject", &subject), ("body", &body)] {
        if let Some(name) = message::unknown(s) {
            return Err(TemplateError::Invalid(
                field,
                format!("{{{name}}} is not a macro Sentinel knows."),
            ));
        }
    }
    Ok((subject, body))
}

/// Every text.
pub async fn list(conn: &mut PgConnection) -> Result<Templates, StoreError> {
    Ok(Templates {
        standard: STANDARD,
        changed: store::templates(conn)
            .await?
            .into_iter()
            .map(|t| Changed {
                channel_id: t.channel_id,
                channel: t.channel,
                event: t.event,
                subject: t.subject,
                body: t.body,
            })
            .collect(),
        macros: MACROS,
    })
}

/// Fills in a text with an example.
pub fn preview(key: &str, t: &TemplateInput) -> Result<Preview, TemplateError> {
    let e = event(key)?;
    let (subject, body) = check(t)?;
    let (mut p, f) = message::example();
    let kind = match e {
        Event::Opened => "problem",
        Event::StillOpen(_) => "repeat",
        Event::Resolved(_) => {
            p.close_note = "Host paused".to_owned();
            "recovery"
        }
        _ => "update",
    };
    let values = message::values(&p, e, &f);
    let (subject, text) = message::compose(&subject, &body, &values);
    let links = links(&p, f.url);
    let html = email::html(&Parts {
        kind,
        severity: Some(&p.severity),
        body: &text,
        links: &links,
        why: values.get("ALERT.WHY").map_or("", String::as_str),
    });
    Ok(Preview { subject, text, html })
}

/// What people can open from a message about a problem.
pub(super) fn links(p: &store::Problem, url: Option<&str>) -> Vec<Link> {
    message::page(p, url)
        .map(|url| Link {
            label: "Open the problem".to_owned(),
            url,
        })
        .into_iter()
        .collect()
}

/// What a test message links to.
pub(super) fn test_links(url: Option<&str>) -> serde_json::Value {
    let link = |url: &str| Link {
        label: "Open Sentinel".to_owned(),
        url: url.to_owned(),
    };
    serde_json::json!(url.map(link).into_iter().collect::<Vec<_>>())
}

fn recorded(event: &str, channel: Option<&str>, t: Option<(&str, &str)>) -> Option<Value> {
    t.map(|(subject, body)| {
        json!({
            "name": STANDARD.iter().find(|s| s.event == event).map_or(event, |s| s.about),
            "channel": channel.unwrap_or("Every channel"),
            "subject": subject,
            "text": body,
        })
    })
}

/// Saves the text for an event (`Some`), or goes back to the one before it
/// (`None`).
pub async fn save(
    store_: &Store,
    key: &str,
    channel_id: Option<i64>,
    input: Option<&TemplateInput>,
    actor: &Actor,
    origin: &Origin,
) -> Result<(), TemplateError> {
    let mut conn = store_.pool().acquire().await?;
    save_in(&mut conn, key, channel_id, input, actor, origin).await
}

/// [`save`] on this connection, as part of its transaction if it has one.
pub(crate) async fn save_in(
    conn: &mut PgConnection,
    key: &str,
    channel_id: Option<i64>,
    input: Option<&TemplateInput>,
    actor: &Actor,
    origin: &Origin,
) -> Result<(), TemplateError> {
    event(key)?;
    let new = input.map(check).transpose()?;
    let mut tx = conn.begin().await?;
    let channel = match channel_id {
        None => None,
        Some(id) => Some(
            store::channels(&mut tx)
                .await?
                .into_iter()
                .find(|c| c.id == id)
                .ok_or(TemplateError::NotFound)?
                .name,
        ),
    };
    let was = store::templates(&mut tx)
        .await?
        .into_iter()
        .find(|t| t.event == key && t.channel_id == channel_id);
    match &new {
        Some((subject, body)) => store::save_template(&mut tx, channel_id, key, subject, body).await?,
        None if was.is_none() => return Ok(()),
        None => store::delete_template(&mut tx, channel_id, key).await?,
    }
    let was_text = was.as_ref().map(|t| (t.subject.as_str(), t.body.as_str()));
    let new_text = new.as_ref().map(|(s, b)| (s.as_str(), b.as_str()));
    audit::record_change(
        &mut tx,
        actor,
        origin,
        &Change {
            object_type: "alert_template",
            object_id: &channel_id.map_or_else(|| key.to_owned(), |id| format!("{key}/{id}")),
            action: match (was_text, new_text) {
                (None, _) => ChangeAction::Create,
                (_, None) => ChangeAction::Delete,
                _ => ChangeAction::Update,
            },
            before: recorded(key, channel.as_deref(), was_text),
            after: recorded(key, channel.as_deref(), new_text),
        },
    )
    .await?;
    tx.commit().await?;
    Ok(())
}

/// The texts to use, by channel and event.
#[derive(Debug, Default)]
pub(super) struct Texts(HashMap<(Option<i64>, String), Template>);

impl Texts {
    pub(super) async fn load(conn: &mut PgConnection) -> Result<Self, StoreError> {
        Ok(Self(
            store::templates(conn)
                .await?
                .into_iter()
                .map(|t| ((t.channel_id, t.event.clone()), t))
                .collect(),
        ))
    }

    /// Subject and text for a channel.
    pub(super) fn get(&self, channel: i64, event: &str) -> (&str, &str) {
        let of = |c| self.0.get(&(c, event.to_owned()));
        if let Some(t) = of(Some(channel)).or_else(|| of(None)) {
            return (&t.subject, &t.body);
        }
        STANDARD
            .iter()
            .find(|s| s.event == event)
            .map_or(("{EVENT.NAME}", "{ITEM.VALUE}"), |s| (s.subject, s.body))
    }
}
