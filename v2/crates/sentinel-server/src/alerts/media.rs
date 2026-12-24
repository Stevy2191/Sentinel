//! Media (phase 2, D3): how each person is reached, for what and when.
//! People set their own; `users.manage` sets anyone's.

use std::collections::BTreeMap;

use sentinel_store::alerts::{self as store, Media, MediaFields, NewMessage};
use sentinel_store::audit::{self, Actor, Change, ChangeAction, Origin};
use sentinel_store::{Store, StoreError, time_periods, users};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::PgConnection;
use utoipa::ToSchema;

use super::actions::rank;
use crate::mail::{MailError, Mailer};
use crate::settings::Settings;

/// Most media one person can have.
const MAX_MEDIA: usize = 20;
/// At most one test message in this many seconds.
const TEST_EVERY: i64 = 30;

/// A way to reach people.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct ChannelView {
    /// Id.
    pub id: i64,
    /// `email`.
    pub kind: String,
    /// Name.
    pub name: String,
    /// It is in use.
    pub enabled: bool,
    /// What keeps it from working, if anything.
    pub not_ready: Option<String>,
}

fn yes() -> bool {
    true
}
fn warning() -> String {
    "warning".to_owned()
}

/// What people set for one of their media.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, ToSchema)]
pub struct MediaInput {
    /// Channel.
    pub channel_id: i64,
    /// Where to; for email, empty means the address of the account.
    #[serde(default)]
    pub address: Option<String>,
    /// Only problems at least this severe (`warning` when left out).
    #[serde(default = "warning")]
    pub min_severity: String,
    /// Only in this time period; Always when left out.
    #[serde(default)]
    pub time_period_id: Option<i64>,
    /// It is in use.
    #[serde(default = "yes")]
    pub enabled: bool,
}

/// One of a person's media.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct MediaView {
    /// Id.
    pub id: i64,
    /// Channel.
    pub channel_id: i64,
    /// Its name.
    pub channel: String,
    /// Its kind.
    pub channel_kind: String,
    /// The address given here; null: the account's own.
    pub address: Option<String>,
    /// Where messages go; null when the account has no address.
    pub send_to: Option<String>,
    /// Only problems at least this severe.
    pub min_severity: String,
    /// Only in this time period.
    pub time_period_id: i64,
    /// Its name.
    pub time_period: String,
    /// It is in use.
    pub enabled: bool,
}

impl From<Media> for MediaView {
    fn from(m: Media) -> Self {
        Self {
            id: m.id,
            channel_id: m.channel_id,
            channel: m.channel,
            channel_kind: m.channel_kind,
            address: m.address,
            send_to: m.send_to,
            min_severity: m.min_severity,
            time_period_id: m.time_period_id,
            time_period: m.time_period,
            enabled: m.enabled,
        }
    }
}

/// Why a change was refused.
#[derive(Debug, thiserror::Error)]
pub enum MediaError {
    /// No such person or media.
    #[error("{0} was not found.")]
    NotFound(&'static str),
    /// Fields are wrong.
    #[error("Some fields need attention.")]
    Invalid(BTreeMap<String, String>),
    /// It cannot be done now.
    #[error("{0}")]
    NotNow(String),
    /// Database failure.
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl From<sqlx::Error> for MediaError {
    fn from(e: sqlx::Error) -> Self {
        Self::Store(e.into())
    }
}

fn wrong(field: &str, why: &str) -> MediaError {
    MediaError::Invalid(BTreeMap::from([(field.to_owned(), why.to_owned())]))
}

/// What keeps a kind of channel from working.
pub(super) async fn not_ready(
    kind: &str,
    settings: &Settings,
    mailer: &Mailer,
) -> Result<Option<String>, MailError> {
    Ok(match kind {
        "email" if mailer.is_configured(settings).await? => None,
        "email" => Some(crate::mail::NOT_SET_UP.to_owned()),
        _ => Some("This version of Sentinel does not know this kind of channel.".to_owned()),
    })
}

/// Every channel, and whether it works.
pub async fn channels(
    conn: &mut PgConnection,
    settings: &Settings,
    mailer: &Mailer,
) -> Result<Vec<ChannelView>, StoreError> {
    let mut out = Vec::new();
    for c in store::channels(conn).await? {
        let not_ready = not_ready(&c.kind, settings, mailer)
            .await
            .map_err(|e| StoreError::Query(sqlx::Error::Protocol(e.to_string())))?;
        out.push(ChannelView {
            id: c.id,
            kind: c.kind,
            name: c.name,
            enabled: c.enabled,
            not_ready,
        });
    }
    Ok(out)
}

/// A person's media.
pub async fn list(conn: &mut PgConnection, user_id: i64) -> Result<Vec<MediaView>, MediaError> {
    users::get(conn, user_id)
        .await?
        .ok_or(MediaError::NotFound("The user"))?;
    Ok(store::media(conn, Some(user_id), 0)
        .await?
        .into_iter()
        .map(MediaView::from)
        .collect())
}

/// Whether a text is one plain email address.
fn is_email(s: &str) -> bool {
    s.len() <= 254 && !s.contains(['<', '>', ',', ';']) && s.parse::<lettre::Address>().is_ok()
}

/// Gives a person one more way to be reached (`id` `None`), or changes one.
pub async fn save(
    store_: &Store,
    user_id: i64,
    id: Option<i64>,
    input: &MediaInput,
    actor: &Actor,
    origin: &Origin,
) -> Result<MediaView, MediaError> {
    let mut tx = store_.pool().begin().await?;
    let all = list(&mut tx, user_id).await?;
    let was = match id {
        None if all.len() >= MAX_MEDIA => {
            return Err(MediaError::NotNow("That is enough; remove one first.".to_owned()));
        }
        None => None,
        Some(id) => Some(
            all.into_iter()
                .find(|m| m.id == id)
                .ok_or(MediaError::NotFound("The media"))?,
        ),
    };
    let channel = store::channels(&mut tx)
        .await?
        .into_iter()
        .find(|c| c.id == input.channel_id)
        .ok_or_else(|| wrong("channel_id", "The channel was not found."))?;
    let address = input.address.as_deref().map(str::trim).filter(|a| !a.is_empty());
    match address {
        Some(a) if channel.kind == "email" && !is_email(a) => {
            return Err(wrong(
                "address",
                "Enter an email address, such as alex@example.org.",
            ));
        }
        None if channel.kind != "email" => return Err(wrong("address", "Enter an address.")),
        _ => {}
    }
    if rank(&input.min_severity).is_none() {
        return Err(wrong(
            "min_severity",
            "Use information, warning, average, high or disaster.",
        ));
    }
    let period = time_periods::list(&mut tx, 0)
        .await?
        .into_iter()
        .find(|p| match input.time_period_id {
            Some(id) => p.id == id,
            None => p.built_in.as_deref() == Some("always"),
        })
        .ok_or_else(|| wrong("time_period_id", "The time period was not found."))?;
    let fields = MediaFields {
        channel_id: channel.id,
        address,
        min_severity: &input.min_severity,
        time_period_id: period.id,
        enabled: input.enabled,
    };
    let saved = match id {
        None => store::insert_media(&mut tx, user_id, &fields).await?,
        Some(id) => {
            store::update_media(&mut tx, id, &fields).await?;
            id
        }
    };
    let now = list(&mut tx, user_id)
        .await?
        .into_iter()
        .find(|m| m.id == saved)
        .ok_or(MediaError::NotFound("The media"))?;
    record(&mut tx, user_id, saved, was.as_ref(), Some(&now), actor, origin).await?;
    tx.commit().await?;
    Ok(now)
}

/// Removes one of a person's media.
pub async fn delete(
    store_: &Store,
    user_id: i64,
    id: i64,
    actor: &Actor,
    origin: &Origin,
) -> Result<(), MediaError> {
    let mut tx = store_.pool().begin().await?;
    let was = list(&mut tx, user_id)
        .await?
        .into_iter()
        .find(|m| m.id == id)
        .ok_or(MediaError::NotFound("The media"))?;
    store::delete_media(&mut tx, id).await?;
    record(&mut tx, user_id, id, Some(&was), None, actor, origin).await?;
    tx.commit().await?;
    Ok(())
}

async fn record(
    conn: &mut PgConnection,
    user_id: i64,
    id: i64,
    before: Option<&MediaView>,
    after: Option<&MediaView>,
    actor: &Actor,
    origin: &Origin,
) -> Result<(), StoreError> {
    let user = users::get(conn, user_id).await?.map(|u| u.username);
    let recorded = |m: &MediaView| -> Value {
        json!({
            "user": user,
            "channel": m.channel,
            "address": m.address.as_deref().unwrap_or("the account's address"),
            "min_severity": m.min_severity,
            "time_period": m.time_period,
            "enabled": m.enabled,
        })
    };
    audit::record_change(
        conn,
        actor,
        origin,
        &Change {
            object_type: "user_media",
            object_id: &id.to_string(),
            action: match (before, after) {
                (None, _) => ChangeAction::Create,
                (_, None) => ChangeAction::Delete,
                _ => ChangeAction::Update,
            },
            before: before.map(recorded),
            after: after.map(recorded),
        },
    )
    .await?;
    Ok(())
}

/// Sends a test to one of a person's media, whatever its hours; returns the
/// message's id in the delivery log.
pub async fn test(
    store_: &Store,
    settings: &Settings,
    mailer: &Mailer,
    user_id: i64,
    id: i64,
    actor: &Actor,
) -> Result<i64, MediaError> {
    let mut tx = store_.pool().begin().await?;
    let m = store::media(&mut tx, Some(user_id), 0)
        .await?
        .into_iter()
        .find(|m| m.id == id)
        .ok_or(MediaError::NotFound("The media"))?;
    if m.send_to.is_none() {
        return Err(MediaError::NotNow("The account has no email address.".to_owned()));
    }
    let as_store = |e: MailError| StoreError::Query(sqlx::Error::Protocol(e.to_string()));
    if let Some(why) = not_ready(&m.channel_kind, settings, mailer)
        .await
        .map_err(as_store)?
    {
        return Err(MediaError::NotNow(why));
    }
    if store::last_test(&mut tx, user_id)
        .await?
        .is_some_and(|s| s < TEST_EVERY)
    {
        return Err(MediaError::NotNow(
            "A test was just sent. Try again in half a minute.".to_owned(),
        ));
    }
    let server = super::server_name(settings).await;
    let body = format!(
        "This is a test from {server}, asked for by {}. Alerts will reach you here.",
        actor.name
    );
    let sent = store::queue(
        &mut tx,
        &NewMessage {
            kind: "test",
            subject: &format!("[{server}] Test message"),
            body: &body,
            ..NewMessage::default()
        },
        &m,
    )
    .await?;
    tx.commit().await?;
    Ok(sent)
}
