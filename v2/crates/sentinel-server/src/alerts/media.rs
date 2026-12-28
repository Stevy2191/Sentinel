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
use super::channels;
use crate::mail::Mailer;
use crate::settings::Settings;

/// Most media one person can have.
const MAX_MEDIA: usize = 20;
/// At most one test message in this many seconds.
const TEST_EVERY: i64 = 30;
const TOO_SOON: &str = "A test was just sent. Try again in half a minute.";
/// Most test messages of one person in 24 hours: anyone can enter a number,
/// and texts cost money.
const TESTS_A_DAY: i64 = 30;

/// A way to reach people.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct ChannelView {
    /// Id.
    pub id: i64,
    /// `email`, or a kind as in `ChannelInput`.
    pub kind: String,
    /// Name.
    pub name: String,
    /// It is in use.
    pub enabled: bool,
    /// People can add it to how they are reached.
    pub personal: bool,
    /// An action can send to the channel itself.
    pub shared: bool,
    /// What keeps it from working, if anything.
    pub not_ready: Option<String>,
    /// Messages sent in the past 7 days.
    pub sent: i64,
    /// Messages given up in the past 7 days.
    pub failed: i64,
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

/// Every channel, and whether it works.
pub async fn list_channels(
    conn: &mut PgConnection,
    settings: &Settings,
    mailer: &Mailer,
) -> Result<Vec<ChannelView>, StoreError> {
    let counts = store::channel_counts(conn).await?;
    let mut out = Vec::new();
    for c in store::channels(conn).await? {
        let count = counts.iter().find(|n| n.channel_id == c.id);
        out.push(ChannelView {
            id: c.id,
            personal: channels::is_personal(&c.kind),
            shared: channels::is_shared(&c),
            not_ready: channels::not_ready(&c, settings, mailer).await?,
            sent: count.map_or(0, |n| n.sent),
            failed: count.map_or(0, |n| n.failed),
            kind: c.kind,
            name: c.name,
            enabled: c.enabled,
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
pub(super) fn is_email(s: &str) -> bool {
    s.len() <= 254 && !s.contains(['<', '>', ',', ';']) && s.parse::<lettre::Address>().is_ok()
}

/// Why this person cannot send a test message now.
pub(super) async fn test_refused(
    conn: &mut PgConnection,
    user_id: i64,
) -> Result<Option<&'static str>, StoreError> {
    let (last, today) = store::tests(conn, user_id).await?;
    Ok(if last.is_some_and(|s| s < TEST_EVERY) {
        Some(TOO_SOON)
    } else if today >= TESTS_A_DAY {
        Some("You sent 30 test messages in the last 24 hours. Try again later.")
    } else {
        None
    })
}

/// Gives a person one more way to be reached (`id` `None`), or changes one.
pub async fn save(
    store_: &Store,
    settings: &Settings,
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
    if !channels::is_personal(&channel.kind) {
        return Err(wrong(
            "channel_id",
            "This channel posts to one place. Choose it in an alert action instead.",
        ));
    }
    match address {
        Some(a) => channels::ready(settings.keys(), &channel)
            .map_err(|why| wrong("channel_id", &format!("The channel does not work: {why}")))?
            .check_address(a)
            .map_err(|why| wrong("address", &why))?,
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
    for c in store::channels(&mut tx).await? {
        if c.id == m.channel_id
            && let Some(why) = channels::not_ready(&c, settings, mailer).await?
        {
            return Err(MediaError::NotNow(why));
        }
    }
    if let Some(why) = test_refused(&mut tx, user_id).await? {
        return Err(MediaError::NotNow(why.to_owned()));
    }
    let server = super::server_name(settings).await;
    let url = super::text_setting(settings, "general.external_url").await;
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
            links: super::templates::test_links(url.as_deref()),
            ..NewMessage::default()
        },
        &m,
    )
    .await?;
    tx.commit().await?;
    Ok(sent)
}
