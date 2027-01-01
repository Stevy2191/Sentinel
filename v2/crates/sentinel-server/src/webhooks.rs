//! Webhooks out (phase 2, D11): what happens to problems and to the
//! configuration, sent to other systems as signed JSON. Unlike an alert, a
//! webhook has no conditions and no escalation: it gets every event it
//! asked for, also during a downtime. Developer notes:
//! `v2/docs/dev/webhooks.md`; user-facing: `v2/help/webhooks.md`.

use std::collections::{BTreeMap, HashSet};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use jiff::Timestamp;
use secrecy::SecretString;
use sentinel_notify::signed::{self, KEY_PREFIX, Target};
use sentinel_notify::webhook::Header;
use sentinel_notify::{Outbound, Retry, SendError};
use sentinel_store::audit::{self, Actor, Change, ChangeAction, Origin};
use sentinel_store::webhooks::{self as store, Fields, Logged, Outgoing, Tried, Webhook};
use sentinel_store::{Store, StoreError};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sqlx::PgConnection;
use tokio::task::JoinSet;
use utoipa::ToSchema;

use crate::alerts::actions::rank;
use crate::alerts::channels::{self, ChannelError, header_names, server_of, wrong};
use crate::secrets::KeyRing;
use crate::settings::Settings;

/// Every event a webhook can ask for.
pub const EVENTS: [&str; 12] = [
    "problem.opened",
    "problem.severity",
    "problem.acknowledged",
    "problem.unacknowledged",
    "problem.comment",
    "problem.suppressed",
    "problem.unsuppressed",
    "problem.ticket",
    "problem.closed",
    "change.created",
    "change.updated",
    "change.deleted",
];

/// Most webhooks.
const MAX: usize = 20;
/// Most tests of one webhook in a minute.
const TESTS: i64 = 5;
/// How often the outbox is looked at.
const TICK: Duration = Duration::from_secs(2);
/// Deliveries taken at a time; they go out one after the other.
const BATCH: i64 = 20;
/// How long a claim lasts: longer than a batch can take.
const LEASE: i32 = 300;
/// Waits after the first, second, ... try, in seconds; then the last one
/// again until a day is over.
const RETRY_AFTER: [i32; 5] = [30, 120, 600, 1_800, 3_600];
/// Longest text of an event.
const TEXT_LIMIT: usize = 4_000;
/// Largest list of changed fields, in bytes of JSON.
const CHANGES_LIMIT: usize = 64 * 1024;

fn yes() -> bool {
    true
}

fn any_severity() -> String {
    "information".to_owned()
}

/// A header of a webhook.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct HeaderInput {
    /// Name.
    pub name: String,
    /// Value, a secret. Leave it out to keep the saved one.
    #[serde(default)]
    pub value: Option<String>,
}

/// What people set for a webhook.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct WebhookInput {
    /// Name (1 to 64 characters; unique, any case).
    pub name: String,
    /// It is in use. Turning it off drops what it still had to send.
    #[serde(default = "yes")]
    pub enabled: bool,
    /// Where to send, a secret. Leave it out to keep the saved one.
    #[serde(default)]
    pub url: Option<String>,
    /// Extra headers, such as `Authorization`. The list replaces the saved
    /// one; leave it out to keep that.
    #[serde(default)]
    pub headers: Option<Vec<HeaderInput>>,
    /// `problem.opened`, `problem.severity`, `problem.acknowledged`,
    /// `problem.unacknowledged`, `problem.comment`, `problem.suppressed`,
    /// `problem.unsuppressed`, `problem.ticket`, `problem.closed`,
    /// `change.created`, `change.updated` or `change.deleted`.
    pub events: Vec<String>,
    /// Problems of this severity and up: `information` to `disaster`.
    #[serde(default = "any_severity")]
    pub min_severity: String,
}

/// A webhook.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct WebhookView {
    /// Id.
    pub id: i64,
    /// Name.
    pub name: String,
    /// It is in use.
    pub enabled: bool,
    /// The server of its address; the rest is secret.
    pub server: Option<String>,
    /// Names of its extra headers.
    pub header_names: Vec<String>,
    /// Events it gets.
    pub events: Vec<String>,
    /// Problems of this severity and up.
    pub min_severity: String,
    /// It could not be reached; the next try is then (RFC 3339).
    pub paused_until: Option<String>,
    /// What keeps it from working, if anything.
    pub not_ready: Option<String>,
    /// The last failure in the past 7 days, if nothing was sent since.
    pub last_error: Option<String>,
}

/// A webhook with its new key, which is shown only this once.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct WebhookKey {
    /// The webhook.
    pub webhook: WebhookView,
    /// The key that its requests are signed with (`whsec_...`).
    pub key: String,
}

/// A delivery in a webhook's log.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct DeliveryView {
    /// Id.
    pub id: i64,
    /// When it happened (RFC 3339).
    pub at: String,
    /// Event; `test` for a test.
    pub event: String,
    /// Its problem.
    pub problem_id: Option<i64>,
    /// `queued`, `sending`, `sent`, `failed` or `canceled`.
    pub state: String,
    /// Tries so far.
    pub attempts: i32,
    /// HTTP status of the last one.
    pub status: Option<i32>,
    /// What the other side said, or what went wrong.
    pub answer: Option<String>,
    /// The next try (RFC 3339), while it waits.
    pub next_try: Option<String>,
    /// What was sent; `None` until the first try.
    #[schema(value_type = Option<std::collections::HashMap<String, Value>>)]
    pub body: Option<Value>,
}

impl From<Logged> for DeliveryView {
    fn from(l: Logged) -> Self {
        Self {
            id: l.id,
            at: l.at,
            event: l.event,
            problem_id: l.problem_id,
            state: l.state,
            attempts: l.attempts,
            status: l.status,
            answer: l.answer,
            next_try: l.next_try,
            body: l.body.and_then(|b| serde_json::from_str(&b).ok()),
        }
    }
}

type Object = Map<String, Value>;

fn context(id: i64) -> String {
    format!("webhook:{id}")
}

fn unseal(keys: &KeyRing, w: &Webhook) -> Result<Object, String> {
    let broken =
        || "Its address and key cannot be read. Enter the address again and make a new key.".to_owned();
    let sealed = w.secrets.as_ref().ok_or_else(broken)?;
    let plain = keys.open(&context(w.id), sealed).map_err(|_| broken())?;
    serde_json::from_slice(&plain).map_err(|_| broken())
}

fn target(secrets: &Object) -> Result<Target, ChannelError> {
    let text = |k: &str| {
        SecretString::from(
            secrets
                .get(k)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
        )
    };
    let headers: Vec<Header> = match secrets.get("headers") {
        // The error can quote a value, so it is not passed on.
        Some(h) => {
            serde_json::from_value(h.clone()).map_err(|_| wrong("headers", "A header is not valid."))?
        }
        None => Vec::new(),
    };
    let t = Target {
        url: text("url"),
        headers,
        key: text("key"),
    };
    t.check().map_err(|e| wrong(e.field, &e.message))?;
    Ok(t)
}

fn ready(keys: &KeyRing, w: &Webhook) -> Result<Target, String> {
    target(&unseal(keys, w)?).map_err(|e| match e {
        ChannelError::Invalid(fields) => fields.into_values().collect::<Vec<_>>().join(" "),
        e => e.to_string(),
    })
}

fn time(seconds: i64) -> String {
    Timestamp::from_second(seconds)
        .unwrap_or(Timestamp::UNIX_EPOCH)
        .to_string()
}

async fn view(conn: &mut PgConnection, keys: &KeyRing, w: &Webhook) -> Result<WebhookView, StoreError> {
    let secrets = unseal(keys, w).unwrap_or_default();
    Ok(WebhookView {
        id: w.id,
        name: w.name.clone(),
        enabled: w.enabled,
        server: server_of(secrets.get("url")),
        header_names: header_names(&secrets),
        events: w.events.clone(),
        min_severity: w.min_severity.clone(),
        paused_until: w.paused_until.map(time),
        not_ready: ready(keys, w).err(),
        last_error: store::last_error(conn, w.id).await?,
    })
}

/// Every webhook, by name.
pub async fn list(conn: &mut PgConnection, settings: &Settings) -> Result<Vec<WebhookView>, StoreError> {
    let mut out = Vec::new();
    for w in store::list(conn).await? {
        out.push(view(conn, settings.keys(), &w).await?);
    }
    Ok(out)
}

async fn find(conn: &mut PgConnection, id: i64) -> Result<Webhook, ChannelError> {
    store::list(conn)
        .await?
        .into_iter()
        .find(|w| w.id == id)
        .ok_or(ChannelError::NotFound)
}

/// One webhook.
pub async fn get(conn: &mut PgConnection, settings: &Settings, id: i64) -> Result<WebhookView, ChannelError> {
    let w = find(conn, id).await?;
    Ok(view(conn, settings.keys(), &w).await?)
}

fn new_key() -> Result<String, ChannelError> {
    let mut bytes = zeroize::Zeroizing::new([0u8; 32]);
    getrandom::fill(bytes.as_mut())
        .map_err(|e| ChannelError::Secrets(crate::secrets::SecretsError::Random(e.to_string())))?;
    Ok(format!("{KEY_PREFIX}{}", STANDARD.encode(bytes.as_slice())))
}

/// For the audit log: no secret, but which server it goes to.
fn recorded(w: &Webhook, secrets: &Object) -> Value {
    json!({
        "name": w.name,
        "enabled": w.enabled,
        "server": server_of(secrets.get("url")),
        "headers": header_names(secrets),
        "events": w.events,
        "min_severity": w.min_severity,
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
    let action = match (&before, &after) {
        (None, _) => ChangeAction::Create,
        (_, None) => ChangeAction::Delete,
        _ => ChangeAction::Update,
    };
    let change = Change {
        object_type: "webhook",
        object_id: &id.to_string(),
        action,
        before,
        after,
    };
    audit::record_change(conn, actor, origin, &change).await.map(drop)
}

async fn seal(
    conn: &mut PgConnection,
    settings: &Settings,
    id: i64,
    secrets: &Object,
) -> Result<(), ChannelError> {
    let plain = zeroize::Zeroizing::new(serde_json::to_string(secrets).unwrap_or_default());
    let sealed = settings.keys().seal(&context(id), plain.as_bytes())?;
    Ok(store::set_secrets(conn, id, &sealed).await?)
}

/// Makes a webhook (`id` `None`) or changes one. The key is given only when
/// it is new.
pub async fn save(
    store_: &Store,
    settings: &Settings,
    id: Option<i64>,
    input: &WebhookInput,
    actor: &Actor,
    origin: &Origin,
) -> Result<(WebhookView, Option<String>), ChannelError> {
    let mut tx = store_.pool().begin().await?;
    let was = match id {
        Some(id) => Some(find(&mut tx, id).await?),
        None if store::list(&mut tx).await?.len() >= MAX => {
            return Err(ChannelError::NotNow(
                "That is enough; remove one first.".to_owned(),
            ));
        }
        None => None,
    };
    let mut e = BTreeMap::new();
    let mut bad = |field: &str, why: &str| {
        e.insert(field.to_owned(), why.to_owned());
    };
    let name = input.name.trim();
    if !(1..=64).contains(&name.chars().count()) || name.contains(char::is_control) {
        bad("name", "Enter a name of 1 to 64 characters.");
    }
    let mut events: Vec<String> = Vec::new();
    for known in EVENTS {
        if input.events.iter().any(|e| e == known) {
            events.push(known.to_owned());
        }
    }
    if let Some(unknown) = input.events.iter().find(|e| !EVENTS.contains(&e.as_str())) {
        bad("events", &format!("There is no event {unknown:?}."));
    } else if events.is_empty() {
        bad("events", "Choose at least one event.");
    }
    if rank(&input.min_severity).is_none() {
        bad("min_severity", "Choose a severity.");
    }

    // Unreadable ones (another key) have to be entered again anyway.
    let saved = was
        .as_ref()
        .and_then(|w| unseal(settings.keys(), w).ok())
        .unwrap_or_default();
    let mut given = Map::new();
    if let Some(url) = &input.url {
        given.insert("url".to_owned(), json!(url));
    }
    if let Some(headers) = &input.headers {
        let list: Vec<Value> = headers
            .iter()
            .map(|h| json!({"name": h.name, "value": h.value}))
            .collect();
        given.insert("headers".to_owned(), Value::Array(list));
    }
    let mut secrets = channels::merge_webhook(&given, &saved)?;
    if !secrets.contains_key("url") {
        bad("url", "This is needed.");
    }
    let old_key = saved.get("key").cloned();
    let made = match old_key {
        Some(_) => None,
        None => Some(new_key()?),
    };
    secrets.insert(
        "key".to_owned(),
        old_key.unwrap_or_else(|| json!(made.as_deref())),
    );
    if e.is_empty() {
        target(&secrets)?;
    } else {
        return Err(ChannelError::Invalid(e));
    }

    let fields = Fields {
        name,
        enabled: input.enabled,
        events: &events,
        min_severity: &input.min_severity,
    };
    let saved_id = match id {
        Some(id) => store::update(&mut tx, id, &fields).await.map(|()| id),
        None => store::insert(&mut tx, &fields).await,
    }
    .map_err(|e| match e.unique_violation() {
        Some(store::NAME_TAKEN) => wrong("name", "Another webhook already has this name."),
        _ => e.into(),
    })?;
    seal(&mut tx, settings, saved_id, &secrets).await?;
    let w = find(&mut tx, saved_id).await?;
    let mut after = recorded(&w, &secrets);
    if was.is_some() && secrets != saved {
        after["secrets_changed"] = json!(true);
    }
    let before = was.as_ref().map(|w| recorded(w, &saved));
    record(&mut tx, saved_id, before, Some(after), actor, origin).await?;
    let view = view(&mut tx, settings.keys(), &w).await?;
    tx.commit().await?;
    Ok((view, made))
}

/// Gives a webhook a new key; the old one signs nothing from now on.
pub async fn renew_key(
    store_: &Store,
    settings: &Settings,
    id: i64,
    actor: &Actor,
    origin: &Origin,
) -> Result<WebhookKey, ChannelError> {
    let mut tx = store_.pool().begin().await?;
    let w = find(&mut tx, id).await?;
    let mut secrets = unseal(settings.keys(), &w).map_err(ChannelError::NotNow)?;
    let key = new_key()?;
    secrets.insert("key".to_owned(), json!(key));
    seal(&mut tx, settings, id, &secrets).await?;
    let before = recorded(&w, &secrets);
    let mut after = before.clone();
    after["key"] = json!("replaced");
    record(&mut tx, id, Some(before), Some(after), actor, origin).await?;
    let w = find(&mut tx, id).await?;
    let webhook = view(&mut tx, settings.keys(), &w).await?;
    tx.commit().await?;
    Ok(WebhookKey { webhook, key })
}

/// Deletes a webhook, with its log.
pub async fn delete(
    store_: &Store,
    settings: &Settings,
    id: i64,
    actor: &Actor,
    origin: &Origin,
) -> Result<(), ChannelError> {
    let mut tx = store_.pool().begin().await?;
    let w = find(&mut tx, id).await?;
    store::delete(&mut tx, id).await?;
    let secrets = unseal(settings.keys(), &w).unwrap_or_default();
    record(&mut tx, id, Some(recorded(&w, &secrets)), None, actor, origin).await?;
    tx.commit().await?;
    Ok(())
}

/// Queues a test; returns its id in the log.
pub async fn test(store_: &Store, settings: &Settings, id: i64, actor: &Actor) -> Result<i64, ChannelError> {
    let mut tx = store_.pool().begin().await?;
    let w = find(&mut tx, id).await?;
    ready(settings.keys(), &w).map_err(ChannelError::NotNow)?;
    if store::tests_lately(&mut tx, id).await? >= TESTS {
        return Err(ChannelError::NotNow(
            "That was enough tests for now. Wait a minute.".to_owned(),
        ));
    }
    let server = crate::alerts::server_name(settings).await;
    let body = envelope(
        "test",
        crate::health::now(),
        json!({"server": server, "by": actor.name, "text": "This is a test."}),
    );
    let sent = store::queue_test(&mut tx, id, &body).await?;
    tx.commit().await?;
    Ok(sent)
}

/// Sends a delivery that is done once more, with the same id and body.
pub async fn resend(store_: &Store, id: i64, delivery: i64) -> Result<(), ChannelError> {
    let mut conn = store_.pool().acquire().await?;
    let w = find(&mut conn, id).await?;
    if !w.enabled {
        return Err(ChannelError::NotNow("The webhook is turned off.".to_owned()));
    }
    if store::resend(&mut conn, id, delivery).await? {
        Ok(())
    } else {
        Err(ChannelError::NotNow(
            "This delivery is gone or still on its way.".to_owned(),
        ))
    }
}

// ---------------------------------------------------------------------------
// What is sent

fn envelope(event: &str, at: i64, data: Value) -> String {
    json!({"type": event, "timestamp": time(at), "data": data}).to_string()
}

fn cut(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

/// Writes the body of a delivery; `None` when what it is about is gone.
async fn body(
    conn: &mut PgConnection,
    settings: &Settings,
    d: &Outgoing,
) -> Result<Option<String>, StoreError> {
    let Some(source) = d.source_id else {
        return Ok(None);
    };
    let server = crate::alerts::server_name(settings).await;
    let Some(problem_id) = d.problem_id else {
        let Some(c) = store::config_change(conn, source).await? else {
            return Ok(None);
        };
        let whole = c.diff.to_string().len() <= CHANGES_LIMIT;
        let data = json!({
            "server": server,
            "by": {"kind": c.actor_kind, "name": c.actor},
            "object": {"type": c.object_type, "id": c.object_id, "name": c.name},
            "changes": if whole { c.diff } else { json!([]) },
            "changes_left_out": !whole,
        });
        return Ok(Some(envelope(&d.event, c.at, data)));
    };
    let Some(e) = store::problem_event(conn, source).await? else {
        return Ok(None);
    };
    let Some(p) = sentinel_store::alerts::problem(conn, problem_id, crate::health::now()).await? else {
        return Ok(None);
    };
    let url = crate::alerts::text_setting(settings, "general.external_url").await;
    let or_null = |t: &str| (!t.is_empty()).then(|| cut(t, TEXT_LIMIT));
    let data = json!({
        "server": server,
        "by": e.actor,
        "text": cut(&e.text, TEXT_LIMIT),
        "from_severity": e.detail["from"],
        "problem": {
            "id": p.id,
            "title": crate::alerts::message::title(&p),
            "url": url.map(|u| format!("{u}/problems/{}", p.id)),
            "state": if p.closed_at.is_some() { "closed" } else { "open" },
            "severity": p.severity,
            "output": cut(&p.output, TEXT_LIMIT),
            "opened_at": time(p.opened_at),
            "closed_at": p.closed_at.map(time),
            "close_note": or_null(&p.close_note),
            "acknowledged_by": e.acked_by,
            // Why nobody is alerted: downtime, symptom, acknowledged, ...
            "quiet": p.pause,
            "ticket": e.ticket.map(|id| json!({"id": id, "url": e.ticket_url})),
            "service": or_null(&p.service),
            "trigger": or_null(&p.trigger),
            "host": {"id": p.host_id, "name": p.host, "address": or_null(&p.address), "folder": or_null(&p.place)},
        },
    });
    Ok(Some(envelope(&d.event, e.at, data)))
}

// ---------------------------------------------------------------------------
// Sending

/// Seconds until the next try after this many.
pub(crate) fn wait(attempts: i32, retry: Retry) -> Option<i32> {
    let i = usize::try_from(attempts.max(1) - 1).unwrap_or(0);
    let wait = RETRY_AFTER[i.min(RETRY_AFTER.len() - 1)];
    match retry {
        Retry::No => None,
        Retry::Yes => Some(wait),
        Retry::After(d) => Some(wait.max(i32::try_from(d.as_secs()).unwrap_or(i32::MAX))),
    }
}

/// Nobody there, or too busy: the next one would fail in the same way.
pub(crate) fn is_away(e: &SendError) -> bool {
    e.retry != Retry::No && matches!(e.status, None | Some(429 | 502..=504))
}

/// Sends what a webhook has waiting, one after the other, so that events
/// arrive in order as long as nothing fails; returns how many tries it made.
async fn serve(store_: Store, settings: Settings, out: Outbound, id: i64) -> Result<usize, StoreError> {
    let mut tries = 0;
    loop {
        let mut tx = store_.pool().begin().await?;
        let batch = store::claim(&mut tx, id, BATCH, LEASE).await?;
        let w = store::list(&mut tx).await?.into_iter().find(|w| w.id == id);
        tx.commit().await?;
        let (Some(w), false) = (w, batch.is_empty()) else {
            return Ok(tries);
        };
        let to = ready(settings.keys(), &w);
        for (i, d) in batch.iter().enumerate() {
            let mut conn = store_.pool().acquire().await?;
            let text = match &d.body {
                Some(b) => Some(b.clone()),
                None => {
                    let b = body(&mut conn, &settings, d).await?;
                    if let Some(b) = &b {
                        store::set_body(&mut conn, d.id, b).await?;
                    }
                    b
                }
            };
            // Not held while the other side takes its time.
            drop(conn);
            let sent = match (&to, text) {
                (Err(why), _) => Err(SendError::not_sent(why)),
                (_, None) => Err(SendError::not_sent("What it was about is gone.")),
                (Ok(to), Some(text)) => {
                    let msg = format!("msg_{}_{}", d.id, id);
                    signed::send(&out, to, &msg, crate::health::now(), text).await
                }
            };
            tries += 1;
            let (status, answer, retry_in) = match &sent {
                Ok(r) => (Some(r.status), r.answer.clone(), None),
                Err(e) => (
                    e.status,
                    format!("{} {}", e.message, e.answer).trim().to_owned(),
                    wait(d.attempts, e.retry),
                ),
            };
            let answer: String = answer.chars().filter(|c| !c.is_control()).take(1_000).collect();
            let mut tx = store_.pool().begin().await?;
            let tried = Tried {
                ok: sent.is_ok(),
                status: status.map(i32::from),
                answer: &answer,
                retry_in,
            };
            store::tried(&mut tx, d.id, &tried).await?;
            if let (Err(e), Some(seconds)) = (&sent, retry_in)
                && is_away(e)
            {
                let rest: Vec<i64> = batch[i + 1..].iter().map(|d| d.id).collect();
                store::hold(&mut tx, id, seconds, &rest).await?;
                tx.commit().await?;
                tracing::warn!(webhook = w.name, error = answer, "a webhook cannot be reached");
                return Ok(tries);
            }
            tx.commit().await?;
            if sent.is_err() && retry_in.is_none() {
                tracing::warn!(
                    webhook = w.name,
                    delivery = d.id,
                    error = answer,
                    "a webhook refused an event"
                );
            }
        }
    }
}

/// Sends everything that is due, each webhook on its own; returns how many
/// tries it made.
pub async fn send_due(store_: &Store, settings: &Settings, out: &Outbound) -> Result<usize, StoreError> {
    let waiting = {
        let mut conn = store_.pool().acquire().await?;
        store::waiting(&mut conn, &[]).await?
    };
    let mut tries = 0;
    for id in waiting {
        tries += serve(store_.clone(), settings.clone(), out.clone(), id).await?;
    }
    Ok(tries)
}

/// Keeps sending. Every webhook has a task of its own while it has
/// something to send, so one that is slow holds up no other.
pub fn spawn(store_: Store, settings: Settings, out: Outbound) {
    tokio::spawn(async move {
        let mut every = tokio::time::interval(TICK);
        every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut busy: HashSet<i64> = HashSet::new();
        let mut tasks: JoinSet<i64> = JoinSet::new();
        loop {
            tokio::select! {
                Some(done) = tasks.join_next() => {
                    match done {
                        Ok(id) => { busy.remove(&id); }
                        // Which one is unknown; the claims keep them apart.
                        Err(e) => {
                            tracing::error!(error = %e, "sending webhooks broke off");
                            busy.clear();
                        }
                    }
                }
                _ = every.tick() => {
                    let list: Vec<i64> = busy.iter().copied().collect();
                    let waiting = match store_.pool().acquire().await {
                        Ok(mut conn) => store::waiting(&mut conn, &list).await,
                        Err(e) => Err(e.into()),
                    };
                    match waiting {
                        Ok(ids) => for id in ids {
                            busy.insert(id);
                            let (s, set, o) = (store_.clone(), settings.clone(), out.clone());
                            tasks.spawn(async move {
                                if let Err(e) = serve(s, set, o, id).await {
                                    tracing::warn!(webhook = id, error = %e, "sending webhooks failed");
                                }
                                id
                            });
                        },
                        Err(e) => tracing::warn!(error = %e, "looking for webhooks to send failed"),
                    }
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waits_between_tries() {
        assert_eq!(wait(1, Retry::Yes), Some(30));
        assert_eq!(wait(5, Retry::Yes), Some(3_600));
        assert_eq!(wait(20, Retry::Yes), Some(3_600));
        assert_eq!(wait(1, Retry::No), None);
        assert_eq!(wait(1, Retry::After(Duration::from_secs(90))), Some(90));
        assert_eq!(wait(2, Retry::After(Duration::from_secs(90))), Some(120));
    }

    #[test]
    fn new_keys_work() -> Result<(), ChannelError> {
        let key = new_key()?;
        assert_ne!(key, new_key()?);
        let secrets = json!({"url": "https://example.org/in", "key": key});
        target(secrets.as_object().unwrap_or(&Map::new())).map(drop)
    }
}
