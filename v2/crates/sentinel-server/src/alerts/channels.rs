//! Alert channels (phase 2, D8): the ways to send, with their settings.
//! `sentinel_notify` does the sending. Secrets (tokens, webhook addresses,
//! header values) are sealed with the server's key and never shown again.
//! Developer notes: `v2/docs/dev/alert-channels.md`; user-facing:
//! `v2/help/alert-channels.md`.

use std::collections::{BTreeMap, BTreeSet};

use reqwest::Url;
use sentinel_notify::{Channel as Sender, Invalid, sms};
use sentinel_store::alerts::{self as store, Channel, ChannelFields, Media, NewMessage};
use sentinel_store::audit::{self, Actor, Change, ChangeAction, Origin};
use sentinel_store::{Store, StoreError};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sqlx::{Connection as _, PgConnection};
use utoipa::ToSchema;

use super::actions::{self, Uses};
use super::media::{TEST_EVERY, is_email};
use crate::mail::{MailError, Mailer};
use crate::secrets::KeyRing;
use crate::settings::Settings;

/// Most channels.
const MAX: usize = 50;

/// What a kind of channel can do.
struct KindInfo {
    kind: &'static str,
    /// Settings that are sealed.
    secrets: &'static [&'static str],
    /// Setting that says which server the secrets go to.
    server: Option<&'static str>,
    /// People can add it to their media.
    personal: bool,
    /// The settings alone say where messages go, without an address.
    fixed: bool,
}

const KINDS: [KindInfo; 16] = [
    KindInfo {
        kind: "email",
        secrets: &[],
        server: None,
        personal: true,
        fixed: false,
    },
    KindInfo {
        kind: "teams",
        secrets: &["url"],
        server: None,
        personal: false,
        fixed: true,
    },
    KindInfo {
        kind: "webex",
        secrets: &["token"],
        server: Some("api_url"),
        personal: true,
        fixed: false,
    },
    KindInfo {
        kind: "slack",
        secrets: &["url"],
        server: None,
        personal: false,
        fixed: true,
    },
    KindInfo {
        kind: "discord",
        secrets: &["url"],
        server: None,
        personal: false,
        fixed: true,
    },
    KindInfo {
        kind: "ntfy",
        secrets: &["token"],
        server: Some("url"),
        personal: true,
        fixed: false,
    },
    KindInfo {
        kind: "pushover",
        secrets: &["token"],
        server: Some("api_url"),
        personal: true,
        fixed: false,
    },
    KindInfo {
        kind: "gotify",
        secrets: &["token"],
        server: Some("url"),
        personal: false,
        fixed: true,
    },
    KindInfo {
        kind: "twilio",
        secrets: &["secret"],
        server: Some("api_url"),
        personal: true,
        fixed: false,
    },
    KindInfo {
        kind: "telnyx",
        secrets: &["token"],
        server: Some("api_url"),
        personal: true,
        fixed: false,
    },
    KindInfo {
        kind: "plivo",
        secrets: &["secret"],
        server: Some("api_url"),
        personal: true,
        fixed: false,
    },
    KindInfo {
        kind: "sms",
        secrets: &[],
        server: None,
        personal: true,
        fixed: false,
    },
    KindInfo {
        kind: "signl4",
        secrets: &["secret"],
        server: Some("api_url"),
        personal: false,
        fixed: true,
    },
    KindInfo {
        kind: "pagerduty",
        secrets: &["key"],
        server: Some("api_url"),
        personal: false,
        fixed: true,
    },
    KindInfo {
        kind: "apprise",
        secrets: &["key", "password"],
        server: Some("url"),
        personal: false,
        fixed: true,
    },
    KindInfo {
        kind: "webhook",
        secrets: &["url", "headers"],
        server: Some("url"),
        personal: false,
        fixed: true,
    },
];

fn info(kind: &str) -> Option<&'static KindInfo> {
    KINDS.iter().find(|k| k.kind == kind)
}

/// A channel ready to send.
#[derive(Debug, Clone)]
pub(super) enum Ready {
    /// With the server's own mail settings.
    Email,
    /// Through an email gateway, with the server's own mail settings.
    Sms(sms::Settings),
    /// Over HTTP.
    Http(Sender),
}

impl Ready {
    fn parse(kind: &str, settings: Value) -> Result<Self, Invalid> {
        // The error can quote a value, so it is not passed on.
        let unreadable = || Invalid {
            field: "settings",
            message: "A setting is missing, unknown or of the wrong type.".to_owned(),
        };
        let ready = match kind {
            "email" => Self::Email,
            "sms" => Self::Sms(serde_json::from_value(settings).map_err(|_| unreadable())?),
            _ => match Sender::read(kind, settings) {
                Some(sender) => Self::Http(sender.map_err(|_| unreadable())?),
                None => {
                    return Err(Invalid {
                        field: "kind",
                        message: "This version of Sentinel does not know this kind of channel.".to_owned(),
                    });
                }
            },
        };
        match &ready {
            Self::Email => {}
            Self::Sms(s) => s.check()?,
            Self::Http(s) => s.check()?,
        }
        Ok(ready)
    }

    /// Checks an address people type for this channel.
    pub(super) fn check_address(&self, to: &str) -> Result<(), String> {
        match self {
            Self::Email if is_email(to) => Ok(()),
            Self::Email => Err("Enter an email address, such as alex@example.org.".to_owned()),
            Self::Sms(s) => s.address(to).map(drop).map_err(|e| e.message),
            Self::Http(s) => s.check_address(to).map_err(|e| e.message),
        }
    }
}

fn context(id: i64) -> String {
    format!("alert_channel:{id}")
}

/// The secrets of a channel.
fn unseal(keys: &KeyRing, c: &Channel) -> Result<Map<String, Value>, String> {
    let Some(sealed) = &c.secrets else {
        return Ok(Map::new());
    };
    let broken = "Its secrets cannot be read. Enter them again.";
    let plain = keys.open(&context(c.id), sealed).map_err(|_| broken.to_owned())?;
    serde_json::from_slice(&plain).map_err(|_| broken.to_owned())
}

/// Reads a channel's settings; what is wrong with them otherwise.
pub(super) fn ready(keys: &KeyRing, c: &Channel) -> Result<Ready, String> {
    let mut all = c.settings.as_object().cloned().unwrap_or_default();
    all.extend(unseal(keys, c)?);
    Ready::parse(&c.kind, Value::Object(all)).map_err(|e| e.message)
}

/// What keeps a channel from working.
pub(super) async fn not_ready(
    c: &Channel,
    settings: &Settings,
    mailer: &Mailer,
) -> Result<Option<String>, StoreError> {
    let by_mail = match ready(settings.keys(), c) {
        Err(why) => return Ok(Some(why)),
        Ok(r) => matches!(r, Ready::Email | Ready::Sms(_)),
    };
    if by_mail && !mailer.is_configured(settings).await.map_err(as_store)? {
        return Ok(Some(crate::mail::NOT_SET_UP.to_owned()));
    }
    Ok(None)
}

pub(super) fn as_store(e: MailError) -> StoreError {
    StoreError::Query(sqlx::Error::Protocol(e.to_string()))
}

/// Whether people can add this kind to their media.
pub(super) fn is_personal(kind: &str) -> bool {
    info(kind).is_some_and(|k| k.personal)
}

/// Whether an action can post to the channel itself: a Teams channel, a
/// webhook, or a Webex space or ntfy topic set here.
pub(super) fn is_shared(c: &Channel) -> bool {
    c.address.is_some() || info(&c.kind).is_some_and(|k| k.fixed)
}

/// A channel an action posts to, in the shape of a person's media, so that
/// the engine treats both alike. Its id is negative and it belongs to nobody
/// (`user_id` 0).
pub(super) fn as_media(c: &Channel, time_zone: &str) -> Media {
    Media {
        id: -c.id,
        user_id: 0,
        user: c.name.clone(),
        user_disabled: false,
        time_zone: time_zone.to_owned(),
        channel_id: c.id,
        channel_kind: c.kind.clone(),
        channel: c.name.clone(),
        channel_enabled: c.enabled,
        address: c.address.clone(),
        send_to: Some(c.address.clone().unwrap_or_default()),
        min_severity: "information".to_owned(),
        time_period_id: 0,
        time_period: String::new(),
        enabled: true,
        in_hours: true,
    }
}

fn yes() -> bool {
    true
}

/// What people set for a channel.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ChannelInput {
    /// `teams`, `webex`, `slack`, `discord`, `ntfy`, `pushover`, `gotify`,
    /// `twilio`, `telnyx`, `plivo`, `sms` (texts by an email gateway),
    /// `signl4`, `pagerduty`, `apprise` or `webhook`. It stays what it is.
    pub kind: String,
    /// Name (1 to 64 characters; unique, any case).
    pub name: String,
    /// It is in use.
    #[serde(default = "yes")]
    pub enabled: bool,
    /// Where messages to the channel itself go, so that an action can post
    /// there: the id of a Webex space, an ntfy topic, a Pushover group, a
    /// phone number. Not for kinds whose settings already say it.
    #[serde(default)]
    pub address: Option<String>,
    /// By kind; an asterisk marks a secret:
    ///
    /// - `teams`, `slack`, `discord`: `url`*
    /// - `webex`: `token`*, `api_url`
    /// - `ntfy`: `url`, `token`*
    /// - `pushover`: `token`*, `emergency`
    /// - `gotify`: `url`, `token`*
    /// - `twilio`: `account`, `api_key`, `secret`*, `from`
    /// - `telnyx`: `token`*, `from`
    /// - `plivo`: `account`, `secret`*, `from`
    /// - `sms`: `gateway`
    /// - `signl4`: `secret`*
    /// - `pagerduty`: `key`*, `api_url` (for the EU)
    /// - `apprise`: `url`, `key`*, `tag`, `user`, `password`*
    /// - `webhook`: `url`*, `method` (`POST` or `PUT`), `headers`
    ///   (`[{"name", "value"}]`, the values are secret), `template`
    ///
    /// Leave a secret out (or null) to keep it, and send `""` to remove it.
    /// All other settings are replaced.
    #[serde(default)]
    #[schema(value_type = std::collections::HashMap<String, Value>)]
    pub settings: Map<String, Value>,
}

/// A channel with its settings.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct ChannelDetail {
    /// Id.
    pub id: i64,
    /// `email`, or a kind as in `ChannelInput`.
    pub kind: String,
    /// It comes with Sentinel and cannot be deleted; its settings are the
    /// mail settings.
    pub built_in: bool,
    /// Name.
    pub name: String,
    /// It is in use.
    pub enabled: bool,
    /// Where messages to the channel itself go.
    pub address: Option<String>,
    /// Settings that are not secret.
    #[schema(value_type = std::collections::HashMap<String, Value>)]
    pub settings: Value,
    /// Secrets that are set, by name. For a webhook's headers, their names.
    pub secrets_set: Vec<String>,
    /// Names of a webhook's headers.
    pub header_names: Vec<String>,
    /// The server a secret address (Teams, Slack, Discord, webhook) is on.
    pub server: Option<String>,
    /// What keeps it from working, if anything.
    pub not_ready: Option<String>,
    /// The last failure in the past 7 days, if nothing was sent since.
    pub last_error: Option<String>,
}

/// Why a change was refused.
#[derive(Debug, thiserror::Error)]
pub enum ChannelError {
    /// No such channel.
    #[error("The channel was not found.")]
    NotFound,
    /// Fields are wrong.
    #[error("Some fields need attention.")]
    Invalid(BTreeMap<String, String>),
    /// It cannot be done now.
    #[error("{0}")]
    NotNow(String),
    /// Sealing failed.
    #[error(transparent)]
    Secrets(#[from] crate::secrets::SecretsError),
    /// Database failure.
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl From<sqlx::Error> for ChannelError {
    fn from(e: sqlx::Error) -> Self {
        Self::Store(e.into())
    }
}

pub(crate) fn wrong(field: &str, why: &str) -> ChannelError {
    ChannelError::Invalid(BTreeMap::from([(field.to_owned(), why.to_owned())]))
}

async fn find(conn: &mut PgConnection, id: i64) -> Result<Channel, ChannelError> {
    store::channels(conn)
        .await?
        .into_iter()
        .find(|c| c.id == id)
        .ok_or(ChannelError::NotFound)
}

pub(crate) fn header_names(secrets: &Map<String, Value>) -> Vec<String> {
    secrets
        .get("headers")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|h| Some(h.get("name")?.as_str()?.to_owned()))
        .collect()
}

/// `https://hooks.example.org` of an address.
pub(crate) fn server_of(v: Option<&Value>) -> Option<String> {
    let url = Url::parse(v?.as_str()?.trim()).ok()?;
    Some(url.origin().ascii_serialization())
}

async fn detail(
    conn: &mut PgConnection,
    settings: &Settings,
    mailer: &Mailer,
    c: &Channel,
) -> Result<ChannelDetail, StoreError> {
    let secrets = unseal(settings.keys(), c).unwrap_or_default();
    Ok(ChannelDetail {
        id: c.id,
        kind: c.kind.clone(),
        built_in: c.built_in.is_some(),
        name: c.name.clone(),
        enabled: c.enabled,
        address: c.address.clone(),
        settings: c.settings.clone(),
        header_names: header_names(&secrets),
        server: server_of(secrets.get("url")),
        secrets_set: secrets.keys().cloned().collect(),
        not_ready: not_ready(c, settings, mailer).await?,
        last_error: store::last_error(conn, c.id).await?,
    })
}

/// One channel with its settings.
pub async fn get(
    conn: &mut PgConnection,
    settings: &Settings,
    mailer: &Mailer,
    id: i64,
) -> Result<ChannelDetail, ChannelError> {
    let c = find(conn, id).await?;
    Ok(detail(conn, settings, mailer, &c).await?)
}

type Object = Map<String, Value>;

/// Splits new settings into open ones and secrets, keeping the saved
/// secrets that are left out. Pure.
fn merge(
    kind: &KindInfo,
    input: &Map<String, Value>,
    saved_open: &Value,
    saved: &Map<String, Value>,
) -> Result<(Object, Object), ChannelError> {
    let mut open = Map::new();
    let mut secrets = Map::new();
    let mut kept: Option<&str> = None;
    for (k, v) in input {
        let empty = v.is_null() || v.as_str().is_some_and(|s| s.trim().is_empty());
        if !kind.secrets.contains(&k.as_str()) && !empty {
            open.insert(k.clone(), v.clone());
        }
    }
    for name in kind.secrets {
        let old = saved.get(*name);
        let new = match input.get(*name) {
            None | Some(Value::Null) => {
                if old.is_some() {
                    kept = Some(name);
                }
                old.cloned()
            }
            Some(Value::String(s)) if s.trim().is_empty() => None,
            Some(Value::Array(headers)) if *name == "headers" => {
                let mut out = Vec::new();
                for h in headers {
                    let header = h.get("name").and_then(Value::as_str).unwrap_or_default();
                    let keep = h.get("value").is_none_or(Value::is_null);
                    let before = old.and_then(Value::as_array).into_iter().flatten().find(|o| {
                        o.get("name")
                            .and_then(Value::as_str)
                            .is_some_and(|n| n.eq_ignore_ascii_case(header))
                    });
                    match (keep, before) {
                        (true, Some(o)) => {
                            kept = Some(name);
                            out.push(o.clone());
                        }
                        (true, None) => return Err(wrong("headers", "Enter a value for each header.")),
                        (false, _) => out.push(h.clone()),
                    }
                }
                (!out.is_empty()).then_some(Value::Array(out))
            }
            Some(v) => Some(v.clone()),
        };
        if let Some(v) = new {
            secrets.insert((*name).to_owned(), v);
        }
    }
    // Or someone could read a token by sending it to a server of their own.
    if let (Some(field), Some(kept)) = (kind.server, kept) {
        let now = server_of(secrets.get(field).or_else(|| open.get(field)));
        let before = server_of(saved.get(field).or_else(|| saved_open.get(field)));
        if now != before {
            let what = if kept == "headers" { "header values" } else { kept };
            return Err(wrong(
                kept,
                &format!("Enter the {what} again, since the address is on another server."),
            ));
        }
    }
    Ok((open, secrets))
}

/// The secrets of a webhook of its own ([`crate::webhooks`]): what is new,
/// and what is kept of the saved ones.
pub(crate) fn merge_webhook(input: &Object, saved: &Object) -> Result<Object, ChannelError> {
    let kind = info("webhook").ok_or(ChannelError::NotFound)?;
    merge(kind, input, &json!({}), saved).map(|(_, secrets)| secrets)
}

/// Makes a channel (`id` `None`) or changes one.
pub async fn save(
    store_: &Store,
    settings: &Settings,
    mailer: &Mailer,
    id: Option<i64>,
    input: &ChannelInput,
    actor: &Actor,
    origin: &Origin,
) -> Result<ChannelDetail, ChannelError> {
    let mut conn = store_.pool().acquire().await?;
    save_in(&mut conn, settings, mailer, id, input, actor, origin).await
}

/// [`save`] on this connection, as part of its transaction if it has one.
pub(crate) async fn save_in(
    conn: &mut PgConnection,
    settings: &Settings,
    mailer: &Mailer,
    id: Option<i64>,
    input: &ChannelInput,
    actor: &Actor,
    origin: &Origin,
) -> Result<ChannelDetail, ChannelError> {
    let mut tx = conn.begin().await?;
    // Actions check that their channels exist.
    store::lock_actions(&mut tx).await?;
    let was = match id {
        Some(id) => Some(find(&mut tx, id).await?),
        None if store::channels(&mut tx).await?.len() >= MAX => {
            return Err(ChannelError::NotNow(
                "That is enough; remove one first.".to_owned(),
            ));
        }
        None => None,
    };
    let kind = info(&input.kind).ok_or_else(|| wrong("kind", "There is no such kind of channel."))?;
    match &was {
        Some(w) if w.kind != kind.kind => return Err(wrong("kind", "The kind of a channel stays.")),
        None if kind.kind == "email" => {
            return Err(wrong("kind", "There is an email channel already."));
        }
        _ => {}
    }
    let mut e = BTreeMap::new();
    let name = input.name.trim();
    if !(1..=64).contains(&name.chars().count()) || name.contains(char::is_control) {
        e.insert(
            "name".to_owned(),
            "Enter a name of 1 to 64 characters.".to_owned(),
        );
    }
    let address = input.address.as_deref().map(str::trim).filter(|a| !a.is_empty());
    let saved = match &was {
        // Unreadable ones (another key) have to be entered again anyway.
        Some(w) => unseal(settings.keys(), w).unwrap_or_default(),
        None => Map::new(),
    };
    let no_settings = json!({});
    let saved_open = was.as_ref().map_or(&no_settings, |w| &w.settings);
    let (open, secrets) = if kind.kind == "email" {
        if !input.settings.is_empty() || address.is_some() {
            e.insert(
                "settings".to_owned(),
                "Email uses the mail server in Admin > Settings.".to_owned(),
            );
        }
        Default::default()
    } else {
        merge(kind, &input.settings, saved_open, &saved)?
    };
    let mut all = open.clone();
    all.extend(secrets.clone());
    for required in required(kind.kind) {
        if !all.contains_key(*required) {
            e.insert((*required).to_owned(), "This is needed.".to_owned());
        }
    }
    if e.is_empty() {
        match (Ready::parse(kind.kind, Value::Object(all)), address) {
            (Err(why), _) => {
                e.insert(why.field.to_owned(), why.message);
            }
            (Ok(_), Some(_)) if kind.fixed => {
                e.insert(
                    "address".to_owned(),
                    "The channel's settings already say where messages go.".to_owned(),
                );
            }
            (Ok(r), Some(a)) => {
                if let Err(why) = r.check_address(a) {
                    e.insert("address".to_owned(), why);
                }
            }
            (Ok(_), None) => {}
        }
    }
    if !e.is_empty() {
        return Err(ChannelError::Invalid(e));
    }
    if let Some(w) = &was
        && w.address.is_some()
        && address.is_none()
        && let Some(user) = actions::using(&mut tx, &Uses::Channel(w.id)).await?
    {
        return Err(wrong(
            "address",
            &format!("It is still used by {user}, which posts there."),
        ));
    }

    let fields = ChannelFields {
        name,
        enabled: input.enabled,
        settings: &Value::Object(open),
        address,
    };
    let saved_id = match id {
        Some(id) => store::update_channel(&mut tx, id, &fields).await.map(|()| id),
        None => store::insert_channel(&mut tx, kind.kind, &fields).await,
    }
    .map_err(|e| match e.unique_violation() {
        Some(store::CHANNEL_NAME_TAKEN) => wrong("name", "Another channel already has this name."),
        _ => e.into(),
    })?;
    let sealed = if secrets.is_empty() {
        None
    } else {
        let plain = zeroize::Zeroizing::new(Value::Object(secrets.clone()).to_string());
        Some(settings.keys().seal(&context(saved_id), plain.as_bytes())?)
    };
    store::set_channel_secrets(&mut tx, saved_id, sealed.as_deref()).await?;

    let c = find(&mut tx, saved_id).await?;
    let changed: BTreeSet<&str> = secrets
        .iter()
        .filter(|(k, v)| saved.get(*k) != Some(*v))
        .map(|(k, _)| k.as_str())
        .collect();
    let mut after = recorded(&c, &secrets);
    if was.is_some() && !changed.is_empty() {
        after["secrets_changed"] = json!(changed);
    }
    let before = was.as_ref().map(|w| recorded(w, &saved));
    record(&mut tx, saved_id, before, Some(after), actor, origin).await?;
    let view = detail(&mut tx, settings, mailer, &c).await?;
    tx.commit().await?;
    Ok(view)
}

fn required(kind: &str) -> &'static [&'static str] {
    match kind {
        "teams" | "slack" | "discord" | "webhook" => &["url"],
        "webex" | "pushover" => &["token"],
        "gotify" => &["url", "token"],
        "twilio" | "plivo" => &["account", "secret", "from"],
        "telnyx" => &["token", "from"],
        "signl4" => &["secret"],
        "pagerduty" => &["key"],
        "apprise" => &["url", "key"],
        _ => &[],
    }
}

/// Deletes a channel, with the media people made for it.
pub async fn delete(
    store_: &Store,
    settings: &Settings,
    id: i64,
    actor: &Actor,
    origin: &Origin,
) -> Result<(), ChannelError> {
    let mut conn = store_.pool().acquire().await?;
    delete_in(&mut conn, settings, id, actor, origin).await
}

/// [`delete`] on this connection, as part of its transaction if it has one.
pub(crate) async fn delete_in(
    conn: &mut PgConnection,
    settings: &Settings,
    id: i64,
    actor: &Actor,
    origin: &Origin,
) -> Result<(), ChannelError> {
    let mut tx = conn.begin().await?;
    store::lock_actions(&mut tx).await?;
    let c = find(&mut tx, id).await?;
    if c.built_in.is_some() {
        return Err(ChannelError::NotNow(
            "This channel comes with Sentinel. Turn it off instead.".to_owned(),
        ));
    }
    for uses in [Uses::Channel(id), Uses::OnlyBy(id)] {
        if let Some(user) = actions::using(&mut tx, &uses).await? {
            return Err(ChannelError::NotNow(format!("It is still used by {user}.")));
        }
    }
    store::delete_channel(&mut tx, id).await?;
    let secrets = unseal(settings.keys(), &c).unwrap_or_default();
    record(&mut tx, id, Some(recorded(&c, &secrets)), None, actor, origin).await?;
    tx.commit().await?;
    Ok(())
}

/// For the audit log: no secret, but which server they go to.
fn recorded(c: &Channel, secrets: &Map<String, Value>) -> Value {
    json!({
        "name": c.name,
        "kind": c.kind,
        "enabled": c.enabled,
        "address": c.address,
        "settings": c.settings,
        "server": server_of(secrets.get("url")),
        "headers": header_names(secrets),
        "secrets_set": secrets.keys().collect::<Vec<_>>(),
    })
}

async fn record(
    conn: &mut PgConnection,
    id: i64,
    before: Option<Value>,
    after: Option<Value>,
    actor: &Actor,
    origin: &Origin,
) -> Result<(), StoreError> {
    audit::record_change(
        conn,
        actor,
        origin,
        &Change {
            object_type: "alert_channel",
            object_id: &id.to_string(),
            action: match (&before, &after) {
                (None, _) => ChangeAction::Create,
                (_, None) => ChangeAction::Delete,
                _ => ChangeAction::Update,
            },
            before,
            after,
        },
    )
    .await?;
    Ok(())
}

/// Sends a test over a channel, to the channel itself or to one address;
/// returns the message's id in the delivery log.
pub async fn test(
    store_: &Store,
    settings: &Settings,
    mailer: &Mailer,
    id: i64,
    to: Option<&str>,
    (user_id, actor): (i64, &Actor),
) -> Result<i64, ChannelError> {
    let mut tx = store_.pool().begin().await?;
    let c = find(&mut tx, id).await?;
    if let Some(why) = not_ready(&c, settings, mailer).await? {
        return Err(ChannelError::NotNow(why));
    }
    let r = ready(settings.keys(), &c).map_err(ChannelError::NotNow)?;
    let to = to.map(str::trim).filter(|t| !t.is_empty());
    let mut media = as_media(&c, "UTC");
    match to {
        Some(_) if info(&c.kind).is_some_and(|k| k.fixed) => {}
        Some(to) => {
            r.check_address(to).map_err(|why| wrong("to", &why))?;
            media.send_to = Some(to.to_owned());
        }
        None if !is_shared(&c) => return Err(wrong("to", "Enter where to send the test.")),
        None => {}
    }
    // The log says who asked, and `last_test` counts by person.
    media.user_id = user_id;
    if store::last_test(&mut tx, user_id)
        .await?
        .is_some_and(|s| s < TEST_EVERY)
    {
        return Err(ChannelError::NotNow(super::media::TOO_SOON.to_owned()));
    }
    let server = super::server_name(settings).await;
    let url = super::text_setting(settings, "general.external_url").await;
    let sent = store::queue(
        &mut tx,
        &NewMessage {
            kind: "test",
            subject: &format!("[{server}] Test message"),
            body: &format!(
                "This is a test from {server}, asked for by {}. Alerts will arrive like this.",
                actor.name
            ),
            links: super::templates::test_links(url.as_deref()),
            ..NewMessage::default()
        },
        &media,
    )
    .await?;
    tx.commit().await?;
    Ok(sent)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn object(v: Value) -> Map<String, Value> {
        v.as_object().cloned().unwrap_or_default()
    }

    fn merged(kind: &str, input: Value, open: Value, saved: Value) -> Result<(Value, Value), String> {
        let kind = info(kind).ok_or("kind")?;
        match merge(kind, &object(input), &open, &object(saved)) {
            Ok((o, s)) => Ok((Value::Object(o), Value::Object(s))),
            Err(ChannelError::Invalid(e)) => Err(e.into_keys().collect()),
            Err(e) => Err(e.to_string()),
        }
    }

    #[test]
    fn every_kind_can_be_set_up() -> Result<(), Invalid> {
        for k in &KINDS {
            let mut all = Map::new();
            for name in required(k.kind) {
                let v = match (k.kind, *name) {
                    (_, "url") => "https://a.example.org",
                    (_, "from") => "555-123-4567",
                    ("twilio", "account") => "AC0123456789",
                    ("pagerduty", _) => "0123456789abcdef0123456789abcdef",
                    _ => "abcdefghij0123456789abcdefghij",
                };
                all.insert((*name).to_owned(), json!(v));
            }
            Ready::parse(k.kind, Value::Object(all))?;
            // A setting that holds a secret must be known as one.
            assert!(k.server.is_none_or(|s| s.ends_with("url")), "{}", k.kind);
        }
        Ok(())
    }

    #[test]
    fn secrets_are_kept_changed_or_removed() {
        let open = json!({"url": "https://ntfy.example.org"});
        let saved = json!({"token": "tk_old"});
        let same = json!({"url": "https://ntfy.example.org/"});
        let ok = |s: Value| Ok((same.clone(), s));
        assert_eq!(
            merged("ntfy", same.clone(), open.clone(), saved.clone()),
            ok(saved.clone())
        );
        let with = |t: Value| json!({"url": "https://ntfy.example.org/", "token": t});
        let m = |t: Value| merged("ntfy", with(t), open.clone(), saved.clone());
        assert_eq!(m(json!(null)), ok(saved.clone()));
        assert_eq!(m(json!("")), ok(json!({})));
        assert_eq!(m(json!("tk_new")), ok(json!({"token": "tk_new"})));
    }

    #[test]
    fn a_kept_secret_never_goes_to_another_server() {
        let saved = json!({"token": "tk_old"});
        let open = json!({"url": "https://ntfy.example.org"});
        let moved = json!({"url": "https://evil.example.net"});
        assert_eq!(
            merged("ntfy", moved, open.clone(), saved.clone()),
            Err("token".to_owned())
        );
        // Back to the default server is another server too.
        assert_eq!(
            merged("ntfy", json!({}), open.clone(), saved.clone()),
            Err("token".to_owned())
        );
        let both = json!({"url": "https://evil.example.net", "token": "tk_new"});
        assert!(merged("ntfy", both, open, saved).is_ok());

        let hook = json!({"url": "https://a.example.org/x", "headers": [{"name": "X-Key", "value": "k"}]});
        let keep = json!({"url": "https://b.example.org/x", "headers": [{"name": "x-key"}]});
        assert_eq!(
            merged("webhook", keep, json!({}), hook.clone()),
            Err("headers".to_owned())
        );
        let path = json!({"url": "https://a.example.org/y", "headers": [{"name": "x-key"}]});
        let want = json!({"url": "https://a.example.org/y", "headers": [{"name": "X-Key", "value": "k"}]});
        assert_eq!(
            merged("webhook", path, json!({}), hook.clone()),
            Ok((json!({}), want))
        );
        let unknown = json!({"headers": [{"name": "Other"}]});
        assert_eq!(
            merged("webhook", unknown, json!({}), hook),
            Err("headers".to_owned())
        );
    }
}
