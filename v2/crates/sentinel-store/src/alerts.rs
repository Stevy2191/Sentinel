//! Alerts (migration 0035): channels, people's media, actions, how far each
//! action got with each problem, and the outbox that is also the delivery
//! log. What it all means is in the server (`crate::alerts`). Developer
//! notes: `v2/docs/dev/alerts.md`.

use serde_json::Value;
use sqlx::PgConnection;

use crate::StoreError;

/// Unique index on action names (any case).
pub const ACTION_NAME_TAKEN: &str = "alert_actions_name";
/// Unique index on channel names (any case).
pub const CHANNEL_NAME_TAKEN: &str = "alert_channels_name";

/// A way to reach people.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Channel {
    /// Id.
    pub id: i64,
    /// `email`: the one that comes with Sentinel.
    pub built_in: Option<String>,
    /// `email`, `teams`, `webex`, `ntfy`, `sms` or `webhook`.
    pub kind: String,
    /// Name.
    pub name: String,
    /// It is in use.
    pub enabled: bool,
    /// Settings that are not secret, a JSON object.
    pub settings: Value,
    /// Its secrets, sealed.
    pub secrets: Option<Vec<u8>>,
    /// Where messages to the channel itself go.
    pub address: Option<String>,
}

/// What people set for a channel, without its secrets.
#[derive(Debug, Clone, Copy)]
pub struct ChannelFields<'a> {
    /// Name.
    pub name: &'a str,
    /// It is in use.
    pub enabled: bool,
    /// Settings that are not secret.
    pub settings: &'a Value,
    /// Where messages to the channel itself go.
    pub address: Option<&'a str>,
}

/// What came of a channel's messages lately.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelCount {
    /// Channel.
    pub channel_id: i64,
    /// Sent.
    pub sent: i64,
    /// Given up.
    pub failed: i64,
}

/// One of a person's media.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Media {
    /// Id.
    pub id: i64,
    /// Whose.
    pub user_id: i64,
    /// Their name.
    pub user: String,
    /// Their account is turned off.
    pub user_disabled: bool,
    /// Their time zone, else the top folder's, else UTC.
    pub time_zone: String,
    /// Channel.
    pub channel_id: i64,
    /// Its kind.
    pub channel_kind: String,
    /// Its name.
    pub channel: String,
    /// The channel is in use.
    pub channel_enabled: bool,
    /// Address given here; `None`: the account's own.
    pub address: Option<String>,
    /// Where messages go; `None` when the account has no address.
    pub send_to: Option<String>,
    /// Only problems at least this severe.
    pub min_severity: String,
    /// Only in this time period.
    pub time_period_id: i64,
    /// Its name.
    pub time_period: String,
    /// It is in use.
    pub enabled: bool,
    /// It is in its time period now.
    pub in_hours: bool,
}

/// What people set for one of their media.
#[derive(Debug, Clone, Copy)]
pub struct MediaFields<'a> {
    /// Channel.
    pub channel_id: i64,
    /// `None`: the account's own.
    pub address: Option<&'a str>,
    /// Only problems at least this severe.
    pub min_severity: &'a str,
    /// Only in this time period.
    pub time_period_id: i64,
    /// It is in use.
    pub enabled: bool,
}

/// An action, with its JSON as stored.
#[derive(Debug, Clone, PartialEq)]
pub struct Action {
    /// Id.
    pub id: i64,
    /// `tell_the_team`.
    pub built_in: Option<String>,
    /// Name.
    pub name: String,
    /// It is in use.
    pub enabled: bool,
    /// Which problems.
    pub conditions: Value,
    /// `all`, `any` or a formula.
    pub combine: String,
    /// Who is told when.
    pub steps: Value,
    /// Tell them when it is over.
    pub recovery: bool,
    /// What else they hear of.
    pub updates: Vec<String>,
    /// Only problems people were due to hear of since then (Unix seconds).
    pub active_since: i64,
    /// Problems it is at work on.
    pub running: i64,
}

/// What people set for an action.
#[derive(Debug, Clone, Copy)]
pub struct ActionFields<'a> {
    /// Name.
    pub name: &'a str,
    /// It is in use.
    pub enabled: bool,
    /// Which problems.
    pub conditions: &'a Value,
    /// How they combine.
    pub combine: &'a str,
    /// Who is told when.
    pub steps: &'a Value,
    /// Tell them when it is over.
    pub recovery: bool,
    /// What else they hear of.
    pub updates: &'a [String],
}

/// A problem people are to be told about, locked.
#[derive(Debug, Clone, Default)]
pub struct Problem {
    /// Id.
    pub id: i64,
    /// Host.
    pub host_id: i64,
    /// Its name.
    pub host: String,
    /// Its address, or else its DNS name.
    pub address: String,
    /// Its folder.
    pub folder_id: i64,
    /// Where it is: `HQ / Network`.
    pub place: String,
    /// Service (`""`: the host's own check).
    pub service: String,
    /// Trigger (`""`: the check's own state).
    pub trigger: String,
    /// Severity as shown.
    pub severity: String,
    /// What the check says.
    pub output: String,
    /// Opened (Unix seconds).
    pub opened_at: i64,
    /// Closed.
    pub closed_at: Option<i64>,
    /// Why it closed, when that was not a good check.
    pub close_note: String,
    /// Since when people should hear of it.
    pub alert_from: Option<i64>,
    /// Why nobody is told for now (`alert_pause`).
    pub pause: Option<String>,
}

/// An action at work on a problem.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Escalation {
    /// Id.
    pub id: i64,
    /// The action.
    pub action_id: i64,
    /// Began (Unix seconds).
    pub started_at: i64,
    /// Over.
    pub ended_at: Option<i64>,
}

/// A step of an escalation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    /// Escalation.
    pub escalation_id: i64,
    /// Place in the action's steps, from 0.
    pub step: i32,
    /// Due (Unix seconds); `None`: done.
    pub due_at: Option<i64>,
    /// How often it was done.
    pub done_times: i32,
    /// It goes on when the problem is acknowledged.
    pub when_acknowledged: bool,
}

/// Something that happened to a problem that people hear of.
#[derive(Debug, Clone, PartialEq)]
pub struct Update {
    /// `acknowledged`, `severity` or `comment`.
    pub kind: String,
    /// Who.
    pub actor_id: Option<i64>,
    /// Their name.
    pub actor: Option<String>,
    /// What they wrote.
    pub text: String,
    /// More.
    pub detail: Value,
}

/// A message for the outbox.
#[derive(Debug, Clone, Default)]
pub struct NewMessage<'a> {
    /// `problem`, `repeat`, `recovery`, `update` or `test`.
    pub kind: &'a str,
    /// The problem, if it is about one.
    pub problem_id: Option<i64>,
    /// What it is called.
    pub problem: &'a str,
    /// Its severity.
    pub severity: Option<&'a str>,
    /// Its host.
    pub host_id: Option<i64>,
    /// The host's name.
    pub host: &'a str,
    /// The host's folder.
    pub folder_id: Option<i64>,
    /// The action.
    pub action_id: Option<i64>,
    /// Its name.
    pub action: &'a str,
    /// Place in the action's steps, from 0.
    pub step: Option<i32>,
    /// Subject.
    pub subject: &'a str,
    /// Text.
    pub body: &'a str,
    /// `[{"label": "Open the problem", "url": "https://..."}]`.
    pub links: serde_json::Value,
    /// What the macros stood for.
    pub macros: serde_json::Value,
    /// An update that says that someone took the problem.
    pub acknowledged: bool,
}

/// A text an administrator wrote for an event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Template {
    /// Its channel; `None`: every channel.
    pub channel_id: Option<i64>,
    /// The channel's name.
    pub channel: Option<String>,
    /// Event.
    pub event: String,
    /// Subject.
    pub subject: String,
    /// Text.
    pub body: String,
}

/// A message to send now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outgoing {
    /// Id.
    pub id: i64,
    /// `problem`, `repeat`, `recovery`, `update` or `test`.
    pub kind: String,
    /// Its problem.
    pub problem_id: Option<i64>,
    /// What it is called.
    pub problem: String,
    /// Its severity.
    pub severity: Option<String>,
    /// Its host.
    pub host: String,
    /// The action.
    pub action: String,
    /// The person; `None`: a channel itself.
    pub user_id: Option<i64>,
    /// Channel.
    pub channel_id: Option<i64>,
    /// Channel kind.
    pub channel_kind: String,
    /// Channel name.
    pub channel: String,
    /// Who.
    pub recipient: String,
    /// Where to.
    pub address: String,
    /// Subject.
    pub subject: String,
    /// Text.
    pub body: String,
    /// `[{"label": "Open the problem", "url": "https://..."}]`.
    pub links: serde_json::Value,
    /// What the macros stood for.
    pub macros: serde_json::Value,
    /// As in [`NewMessage`].
    pub acknowledged: bool,
    /// How many tries, with this one.
    pub attempts: i32,
}

/// A message in the delivery log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Logged {
    /// Id.
    pub id: i64,
    /// Made (RFC 3339).
    pub at: String,
    /// `problem`, `repeat`, `recovery`, `update` or `test`.
    pub kind: String,
    /// The problem, while it exists.
    pub problem_id: Option<i64>,
    /// What it was called.
    pub problem: String,
    /// Its severity.
    pub severity: Option<String>,
    /// The host's name.
    pub host: String,
    /// The action's name.
    pub action: String,
    /// Place in its steps, from 1.
    pub step: Option<i32>,
    /// Who.
    pub recipient: String,
    /// Channel name.
    pub channel: String,
    /// Where to.
    pub address: String,
    /// Subject.
    pub subject: String,
    /// `queued`, `sending`, `sent`, `failed` or `canceled`.
    pub state: String,
    /// Tries so far.
    pub attempts: i32,
    /// Other messages it went out with, as one.
    pub together: i64,
    /// What the last try came to.
    pub answer: Option<String>,
    /// Sent or given up (RFC 3339).
    pub finished_at: Option<String>,
}

/// Which messages.
#[derive(Debug, Clone, Default)]
pub struct LogFilter<'a> {
    /// Only about hosts in these folders (the user's scope).
    pub scope: Option<&'a [i64]>,
    /// Only in this state.
    pub state: Option<&'a str>,
    /// Only about this problem.
    pub problem_id: Option<i64>,
    /// Text in host, problem, action, person, address or channel.
    pub search: Option<&'a str>,
    /// The column to sort by, one of `LOG_SORTS`; without it the newest come first.
    pub sort: Option<&'a str>,
    /// From the end.
    pub desc: bool,
}

/// What the delivery log can be sorted by.
pub const LOG_SORTS: &[&str] = &["at", "problem", "action", "to", "state"];

/// Every channel, by name.
pub async fn channels(conn: &mut PgConnection) -> Result<Vec<Channel>, StoreError> {
    Ok(sqlx::query_as!(
        Channel,
        "SELECT id, built_in, kind, name, enabled, settings, secrets, address
         FROM alert_channels ORDER BY lower(name)"
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Makes a channel, without its secrets; returns its id.
pub async fn insert_channel(
    conn: &mut PgConnection,
    kind: &str,
    f: &ChannelFields<'_>,
) -> Result<i64, StoreError> {
    Ok(sqlx::query_scalar!(
        "INSERT INTO alert_channels (kind, name, enabled, settings, address)
         VALUES ($1, $2, $3, $4, $5) RETURNING id",
        kind,
        f.name,
        f.enabled,
        f.settings,
        f.address
    )
    .fetch_one(&mut *conn)
    .await?)
}

/// Changes one, but not its secrets.
pub async fn update_channel(
    conn: &mut PgConnection,
    id: i64,
    f: &ChannelFields<'_>,
) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE alert_channels SET name = $2, enabled = $3, settings = $4, address = $5, updated_at = now()
         WHERE id = $1",
        id,
        f.name,
        f.enabled,
        f.settings,
        f.address
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Replaces a channel's sealed secrets.
pub async fn set_channel_secrets(
    conn: &mut PgConnection,
    id: i64,
    sealed: Option<&[u8]>,
) -> Result<(), StoreError> {
    sqlx::query!("UPDATE alert_channels SET secrets = $2 WHERE id = $1", id, sealed)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// Deletes one, with the media people made for it.
pub async fn delete_channel(conn: &mut PgConnection, id: i64) -> Result<(), StoreError> {
    sqlx::query!("DELETE FROM alert_channels WHERE id = $1", id)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// What came of each channel's messages in the past 7 days.
pub async fn channel_counts(conn: &mut PgConnection) -> Result<Vec<ChannelCount>, StoreError> {
    Ok(sqlx::query_as!(
        ChannelCount,
        r#"SELECT channel_id AS "channel_id!", count(*) FILTER (WHERE state = 'sent') AS "sent!",
                  count(*) FILTER (WHERE state = 'failed') AS "failed!"
           FROM notifications
           WHERE channel_id IS NOT NULL AND created_at > now() - interval '7 days'
           GROUP BY channel_id"#
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// What the last message of a channel in the past 7 days failed with;
/// `None` when it was sent, or there was none.
pub async fn last_error(conn: &mut PgConnection, channel_id: i64) -> Result<Option<String>, StoreError> {
    Ok(sqlx::query_scalar!(
        "SELECT CASE WHEN n.state = 'failed' THEN
                    (SELECT d.answer FROM delivery_attempts d WHERE d.notification_id = n.id
                     ORDER BY d.id DESC LIMIT 1) END
         FROM notifications n
         WHERE n.channel_id = $1 AND n.state IN ('sent', 'failed') AND n.created_at > now() - interval '7 days'
         ORDER BY n.finished_at DESC, n.id DESC LIMIT 1",
        channel_id
    )
    .fetch_optional(&mut *conn)
    .await?
    .flatten())
}

/// The time zone of the top folder, else UTC: for messages to nobody in
/// particular.
pub async fn default_time_zone(conn: &mut PgConnection) -> Result<String, StoreError> {
    Ok(sqlx::query_scalar!(
        r#"SELECT coalesce((SELECT value #>> '{}' FROM folder_settings
                            WHERE folder_id = 1 AND key = 'time_zone'), 'UTC') AS "zone!""#
    )
    .fetch_one(&mut *conn)
    .await?)
}

/// Media of one person, or everyone's.
pub async fn media(
    conn: &mut PgConnection,
    user_id: Option<i64>,
    now: i64,
) -> Result<Vec<Media>, StoreError> {
    Ok(sqlx::query_as!(
        Media,
        r#"SELECT m.id, m.user_id, coalesce(nullif(u.display_name, ''), u.username) AS "user!",
                  (u.disabled OR u.directory_out IS NOT NULL) AS "user_disabled!",
                  coalesce(u.preferences ->> 'time_zone',
                           (SELECT value #>> '{}' FROM folder_settings WHERE folder_id = 1 AND key = 'time_zone'),
                           'UTC') AS "time_zone!",
                  m.channel_id, c.kind AS channel_kind, c.name AS channel, c.enabled AS channel_enabled,
                  m.address, coalesce(m.address, CASE WHEN c.kind = 'email' THEN u.email END) AS send_to,
                  m.min_severity, m.time_period_id, t.name AS time_period, m.enabled,
                  in_time_period(m.time_period_id, to_timestamp($2::BIGINT)) AS "in_hours!"
           FROM user_media m
           JOIN users u ON u.id = m.user_id
           JOIN alert_channels c ON c.id = m.channel_id
           JOIN time_periods t ON t.id = m.time_period_id
           WHERE $1::BIGINT IS NULL OR m.user_id = $1
           ORDER BY m.user_id, m.id"#,
        user_id,
        now
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Gives a person one more way to be reached; returns its id.
pub async fn insert_media(
    conn: &mut PgConnection,
    user_id: i64,
    f: &MediaFields<'_>,
) -> Result<i64, StoreError> {
    Ok(sqlx::query_scalar!(
        "INSERT INTO user_media (user_id, channel_id, address, min_severity, time_period_id, enabled)
         VALUES ($1, $2, $3, $4, $5, $6) RETURNING id",
        user_id,
        f.channel_id,
        f.address,
        f.min_severity,
        f.time_period_id,
        f.enabled
    )
    .fetch_one(&mut *conn)
    .await?)
}

/// Changes one.
pub async fn update_media(conn: &mut PgConnection, id: i64, f: &MediaFields<'_>) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE user_media SET channel_id = $2, address = $3, min_severity = $4, time_period_id = $5,
                enabled = $6 WHERE id = $1",
        id,
        f.channel_id,
        f.address,
        f.min_severity,
        f.time_period_id,
        f.enabled
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Removes one.
pub async fn delete_media(conn: &mut PgConnection, id: i64) -> Result<(), StoreError> {
    sqlx::query!("DELETE FROM user_media WHERE id = $1", id)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// Every action, the built-in one first, then by name.
pub async fn actions(conn: &mut PgConnection) -> Result<Vec<Action>, StoreError> {
    Ok(sqlx::query_as!(
        Action,
        r#"SELECT id, built_in, name, enabled, conditions, combine, steps, recovery, updates,
                  extract(epoch FROM active_since)::BIGINT AS "active_since!",
                  (SELECT count(*) FROM alert_escalations e
                   WHERE e.action_id = a.id AND e.ended_at IS NULL) AS "running!"
           FROM alert_actions a ORDER BY built_in IS NULL, lower(name)"#
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Only one change of actions at a time.
pub async fn lock_actions(conn: &mut PgConnection) -> Result<(), StoreError> {
    sqlx::query!("SELECT pg_advisory_xact_lock(7335)")
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// Makes one; returns its id.
pub async fn insert_action(conn: &mut PgConnection, f: &ActionFields<'_>) -> Result<i64, StoreError> {
    Ok(sqlx::query_scalar!(
        "INSERT INTO alert_actions (name, enabled, conditions, combine, steps, recovery, updates)
         VALUES ($1, $2, $3, $4, $5, $6, $7) RETURNING id",
        f.name,
        f.enabled,
        f.conditions,
        f.combine,
        f.steps,
        f.recovery,
        f.updates
    )
    .fetch_one(&mut *conn)
    .await?)
}

/// Changes one. `afresh`: from now on it looks only at problems people are
/// due to hear of from now on.
pub async fn update_action(
    conn: &mut PgConnection,
    id: i64,
    f: &ActionFields<'_>,
    afresh: bool,
) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE alert_actions SET name = $2, enabled = $3, conditions = $4, combine = $5, steps = $6,
                recovery = $7, updates = $8, updated_at = now(),
                active_since = CASE WHEN $9 THEN now() ELSE active_since END
         WHERE id = $1",
        id,
        f.name,
        f.enabled,
        f.conditions,
        f.combine,
        f.steps,
        f.recovery,
        f.updates,
        afresh
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Ends what an action has under way, telling nobody.
pub async fn end_action(conn: &mut PgConnection, id: i64) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE alert_escalations SET ended_at = now() WHERE action_id = $1 AND ended_at IS NULL",
        id
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Deletes one.
pub async fn delete_action(conn: &mut PgConnection, id: i64) -> Result<(), StoreError> {
    sqlx::query!("DELETE FROM alert_actions WHERE id = $1", id)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// The name of an action with a condition or recipient like this one
/// (`[{"kind": "folder", "ids": [6]}]`), if there is one.
pub async fn action_with(
    conn: &mut PgConnection,
    conditions: Option<&Value>,
    steps: Option<&Value>,
) -> Result<Option<String>, StoreError> {
    Ok(sqlx::query_scalar!(
        "SELECT name FROM alert_actions WHERE conditions @> $1 OR steps @> $2 ORDER BY id LIMIT 1",
        conditions,
        steps
    )
    .fetch_optional(&mut *conn)
    .await?)
}

/// Problems there may be something to do about now, oldest first.
pub async fn work(conn: &mut PgConnection, now: i64) -> Result<Vec<i64>, StoreError> {
    Ok(sqlx::query_scalar!(
        r#"SELECT id AS "id!" FROM (
               -- People should hear of it, and an action has not looked yet.
               SELECT p.id FROM problems p
               WHERE p.alert_from IS NOT NULL AND p.closed_at IS NULL
                 AND EXISTS (SELECT 1 FROM alert_actions a
                             WHERE a.enabled AND a.active_since <= p.alert_from
                               AND NOT EXISTS (SELECT 1 FROM alert_escalations e
                                               WHERE e.problem_id = p.id AND e.action_id = a.id))
                 AND coalesce(alert_pause(p, to_timestamp($1::BIGINT)), 'acknowledged') = 'acknowledged'
               UNION
               -- A step is due.
               SELECT p.id FROM alert_steps s
               JOIN alert_escalations e ON e.id = s.escalation_id AND e.ended_at IS NULL
               JOIN problems p ON p.id = e.problem_id AND p.closed_at IS NULL
               WHERE s.due_at <= to_timestamp($1::BIGINT)
                 AND CASE WHEN s.when_acknowledged
                          THEN coalesce(alert_pause(p, to_timestamp($1::BIGINT)), 'acknowledged') = 'acknowledged'
                          ELSE alert_pause(p, to_timestamp($1::BIGINT)) IS NULL END
               UNION
               -- It is over.
               SELECT p.id FROM alert_escalations e JOIN problems p ON p.id = e.problem_id
               WHERE e.ended_at IS NULL AND p.closed_at IS NOT NULL
               UNION
               SELECT problem_id FROM alert_updates
           ) w ORDER BY 1"#,
        now
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// A problem, locked; `None` when it is gone or someone is working on it
/// (it comes up again).
pub async fn lock_problem(conn: &mut PgConnection, id: i64, now: i64) -> Result<Option<Problem>, StoreError> {
    let locked = sqlx::query_scalar!(
        "SELECT id FROM problems WHERE id = $1 FOR NO KEY UPDATE SKIP LOCKED",
        id
    )
    .fetch_optional(&mut *conn)
    .await?;
    match locked {
        Some(id) => problem(conn, id, now).await,
        None => Ok(None),
    }
}

/// A problem.
pub async fn problem(conn: &mut PgConnection, id: i64, now: i64) -> Result<Option<Problem>, StoreError> {
    Ok(sqlx::query_as!(
        Problem,
        r#"SELECT p.id, p.host_id, h.name AS "host!", h.folder_id AS "folder_id!",
                  coalesce((SELECT coalesce(host(x.address), x.dns_name) FROM hosts x WHERE x.id = p.host_id), '') AS "address!",
                  (WITH RECURSIVE up AS (
                       SELECT f.parent_id, f.name, 1 AS n FROM folders f WHERE f.id = h.folder_id
                       UNION ALL
                       SELECT f.parent_id, f.name, up.n + 1 FROM up JOIN folders f ON f.id = up.parent_id
                   ) SELECT coalesce(string_agg(name, ' / ' ORDER BY n DESC) FILTER (WHERE parent_id IS NOT NULL), '')
                     FROM up) AS "place!",
                  p.service, p.trigger, p.shown_severity AS severity, p.output,
                  extract(epoch FROM p.opened_at)::BIGINT AS "opened_at!",
                  extract(epoch FROM p.closed_at)::BIGINT AS closed_at, p.close_note,
                  extract(epoch FROM p.alert_from)::BIGINT AS alert_from,
                  alert_pause(p, to_timestamp($2::BIGINT)) AS pause
           FROM problems p JOIN problem_hosts h ON h.id = p.host_id
           WHERE p.id = $1"#,
        id,
        now
    )
    .fetch_optional(&mut *conn)
    .await?)
}

/// What a replay needs to know besides.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Past {
    /// Acknowledged (Unix seconds).
    pub acked_at: Option<i64>,
    /// Another problem caused it.
    pub symptom: bool,
}

/// How a problem went.
pub async fn past(conn: &mut PgConnection, id: i64) -> Result<Option<Past>, StoreError> {
    Ok(sqlx::query_as!(
        Past,
        r#"SELECT CASE WHEN ack_stops_escalation THEN extract(epoch FROM acked_at)::BIGINT END AS acked_at,
                  root_id IS NOT NULL AS "symptom!"
           FROM problems WHERE id = $1"#,
        id
    )
    .fetch_optional(&mut *conn)
    .await?)
}

/// When the downtime ends that a problem's host or service was in at a
/// time (Unix seconds).
pub async fn downtime_until(conn: &mut PgConnection, id: i64, at: i64) -> Result<Option<i64>, StoreError> {
    Ok(sqlx::query_scalar!(
        r#"SELECT extract(epoch FROM d.ends_at)::BIGINT AS "t!" FROM problems p
           JOIN downtimes d ON d.id = downtime_at(p.host_id, p.service, to_timestamp($2::BIGINT))
           WHERE p.id = $1"#,
        id,
        at
    )
    .fetch_optional(&mut *conn)
    .await?)
}

/// Every action that worked or works on a problem.
pub async fn escalations(conn: &mut PgConnection, problem_id: i64) -> Result<Vec<Escalation>, StoreError> {
    Ok(sqlx::query_as!(
        Escalation,
        r#"SELECT id, action_id, extract(epoch FROM started_at)::BIGINT AS "started_at!",
                  extract(epoch FROM ended_at)::BIGINT AS ended_at
           FROM alert_escalations WHERE problem_id = $1 ORDER BY id"#,
        problem_id
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// The steps of a problem's escalations.
pub async fn steps(conn: &mut PgConnection, problem_id: i64) -> Result<Vec<Step>, StoreError> {
    Ok(sqlx::query_as!(
        Step,
        "SELECT s.escalation_id, s.step, extract(epoch FROM s.due_at)::BIGINT AS due_at, s.done_times,
                s.when_acknowledged
         FROM alert_steps s JOIN alert_escalations e ON e.id = s.escalation_id
         WHERE e.problem_id = $1 ORDER BY s.escalation_id, s.step",
        problem_id
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Sets an action to work on a problem. `steps`: when each is due, and
/// whether it goes on when acknowledged.
pub async fn start(
    conn: &mut PgConnection,
    problem_id: i64,
    action_id: i64,
    now: i64,
    steps: &[(i64, bool)],
) -> Result<i64, StoreError> {
    let id = sqlx::query_scalar!(
        "INSERT INTO alert_escalations (problem_id, action_id, started_at)
         VALUES ($1, $2, to_timestamp($3::BIGINT)) RETURNING id",
        problem_id,
        action_id,
        now
    )
    .fetch_one(&mut *conn)
    .await?;
    let (due, acked): (Vec<i64>, Vec<bool>) = steps.iter().copied().unzip();
    sqlx::query!(
        "INSERT INTO alert_steps (escalation_id, step, due_at, when_acknowledged)
         SELECT $1, (n - 1)::INT, to_timestamp(due), acked
         FROM unnest($2::BIGINT[], $3::BOOLEAN[]) WITH ORDINALITY AS s (due, acked, n)",
        id,
        &due,
        &acked
    )
    .execute(&mut *conn)
    .await?;
    Ok(id)
}

/// A step was done; `due_at`: again then, or never.
pub async fn step_done(
    conn: &mut PgConnection,
    escalation_id: i64,
    step: i32,
    due_at: Option<i64>,
) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE alert_steps SET done_times = done_times + 1, due_at = to_timestamp($3::BIGINT)
         WHERE escalation_id = $1 AND step = $2",
        escalation_id,
        step,
        due_at
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// All that worked on a problem is over.
pub async fn end(conn: &mut PgConnection, problem_id: i64, now: i64) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE alert_escalations SET ended_at = to_timestamp($2::BIGINT)
         WHERE problem_id = $1 AND ended_at IS NULL",
        problem_id,
        now
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Takes what happened to a problem since the last time, oldest first.
pub async fn take_updates(conn: &mut PgConnection, problem_id: i64) -> Result<Vec<Update>, StoreError> {
    Ok(sqlx::query_as!(
        Update,
        r#"WITH taken AS (DELETE FROM alert_updates WHERE problem_id = $1 RETURNING event_id)
           SELECT e.kind, e.actor_id, e.actor, e.text, e.detail
           FROM problem_events e WHERE e.id IN (SELECT event_id FROM taken) ORDER BY e.id"#,
        problem_id
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Media that got (or are about to get) a message that a problem is open. A
/// message to a channel itself has no media: that is minus the channel's id.
/// `gone_out`: not those whose message still waits.
pub async fn told(conn: &mut PgConnection, problem_id: i64, gone_out: bool) -> Result<Vec<i64>, StoreError> {
    Ok(sqlx::query_scalar!(
        r#"SELECT DISTINCT coalesce(media_id, -channel_id) AS "id!" FROM notifications
           WHERE problem_id = $1 AND kind IN ('problem', 'repeat')
             AND coalesce(media_id, channel_id) IS NOT NULL
             AND (state IN ('sending', 'sent') OR (state = 'queued' AND NOT $2))"#,
        problem_id,
        gone_out
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// What those who were told of a problem heard: the id as in [`told`], and a
/// severity it had then. One row for each that differs.
pub async fn told_severities(
    conn: &mut PgConnection,
    problem_id: i64,
) -> Result<Vec<(i64, String)>, StoreError> {
    let rows = sqlx::query!(
        r#"SELECT DISTINCT coalesce(media_id, -channel_id) AS "id!", severity AS "severity!" FROM notifications
           WHERE problem_id = $1 AND kind IN ('problem', 'repeat', 'update') AND severity IS NOT NULL
             AND coalesce(media_id, channel_id) IS NOT NULL AND state IN ('queued', 'sending', 'sent')"#,
        problem_id
    )
    .fetch_all(&mut *conn)
    .await?;
    Ok(rows.into_iter().map(|r| (r.id, r.severity)).collect())
}

/// Drops messages that still wait to say that a problem is open.
pub async fn cancel(conn: &mut PgConnection, problem_id: i64) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE notifications SET state = 'canceled', finished_at = now()
         WHERE problem_id = $1 AND state = 'queued' AND kind IN ('problem', 'repeat', 'update')",
        problem_id
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Puts a message for one of a person's media into the outbox. One without a
/// person (`user_id` 0) or media of theirs (a negative id) goes to the
/// channel itself.
pub async fn queue(conn: &mut PgConnection, m: &NewMessage<'_>, to: &Media) -> Result<i64, StoreError> {
    Ok(sqlx::query_scalar!(
        "INSERT INTO notifications (kind, problem_id, problem, severity, host_id, host, folder_id, action_id,
                action, step, subject, body, user_id, recipient, media_id, channel_id, channel_kind,
                channel, address, links, macros, acknowledged)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17, $18, $19,
                 coalesce(nullif($20, 'null'::jsonb), '[]'), coalesce(nullif($21, 'null'::jsonb), '{}'), $22)
         RETURNING id",
        m.kind,
        m.problem_id,
        m.problem,
        m.severity,
        m.host_id,
        m.host,
        m.folder_id,
        m.action_id,
        m.action,
        m.step,
        m.subject,
        m.body,
        (to.user_id > 0).then_some(to.user_id),
        to.user,
        (to.id > 0).then_some(to.id),
        to.channel_id,
        to.channel_kind,
        to.channel,
        to.send_to.as_deref().unwrap_or_default(),
        m.links,
        m.macros,
        m.acknowledged
    )
    .fetch_one(&mut *conn)
    .await?)
}

/// A time (Unix seconds) as people in a time zone write it: `Wed, Dec 23,
/// 5:42 PM`.
pub async fn local_time(conn: &mut PgConnection, at: i64, zone: &str) -> Result<String, StoreError> {
    Ok(sqlx::query_scalar!(
        r#"SELECT to_char(to_timestamp($1::BIGINT) AT TIME ZONE $2, 'Dy, Mon FMDD, FMHH12:MI AM') AS "t!""#,
        at,
        zone
    )
    .fetch_one(&mut *conn)
    .await?)
}

/// Every text an administrator wrote.
pub async fn templates(conn: &mut PgConnection) -> Result<Vec<Template>, StoreError> {
    Ok(sqlx::query_as!(
        Template,
        r#"SELECT t.channel_id, c.name AS "channel?", t.event, t.subject, t.body
           FROM alert_templates t LEFT JOIN alert_channels c ON c.id = t.channel_id
           ORDER BY t.channel_id NULLS FIRST, t.event"#
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Saves the text of an event, for one channel or all.
pub async fn save_template(
    conn: &mut PgConnection,
    channel_id: Option<i64>,
    event: &str,
    subject: &str,
    body: &str,
) -> Result<(), StoreError> {
    sqlx::query!(
        "INSERT INTO alert_templates (channel_id, event, subject, body) VALUES ($1, $2, $3, $4)
         ON CONFLICT ON CONSTRAINT alert_templates_one
         DO UPDATE SET subject = excluded.subject, body = excluded.body, updated_at = now()",
        channel_id,
        event,
        subject,
        body
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Deletes the text of an event.
pub async fn delete_template(
    conn: &mut PgConnection,
    channel_id: Option<i64>,
    event: &str,
) -> Result<(), StoreError> {
    sqlx::query!(
        "DELETE FROM alert_templates WHERE channel_id IS NOT DISTINCT FROM $1 AND event = $2",
        channel_id,
        event
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// How messages to one address wait for each other. Webhooks, incident
/// services (each problem is an incident of its own there) and test
/// messages never do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pace {
    /// Seconds between two messages; those that come up in between go out
    /// as one.
    pub every: i32,
    /// After this many messages in `window` seconds, only one every
    /// `storm_every` seconds. A new Disaster does not wait that long.
    pub storm_after: i64,
    /// See `storm_after`.
    pub window: i32,
    /// See `storm_after`.
    pub storm_every: i32,
}

/// Takes messages to send now, for `lease` seconds: whoever took them and
/// does not say what came of it by then lost them, and they are sent again.
/// Those with the same `batch` go out as one; at most `limit` batches.
/// Messages saying that a problem is open that is not any more are dropped.
pub async fn claim(
    conn: &mut PgConnection,
    limit: i64,
    lease: i32,
    pace: Pace,
) -> Result<Vec<(i64, Outgoing)>, StoreError> {
    // One at a time, so that nobody takes half of a batch.
    sqlx::query!("SELECT pg_advisory_xact_lock(hashtext('sentinel alert outbox'))")
        .execute(&mut *conn)
        .await?;
    sqlx::query!(
        "UPDATE notifications n SET state = 'canceled', finished_at = now()
         WHERE n.state = 'queued' AND n.due_at <= now() AND n.kind IN ('problem', 'repeat', 'update')
           AND NOT EXISTS (SELECT 1 FROM problems p WHERE p.id = n.problem_id AND p.closed_at IS NULL)"
    )
    .execute(&mut *conn)
    .await?;
    let rows = sqlx::query!(
        r#"WITH due AS (
               SELECT id, channel_id, lower(address) AS address, severity, kind,
                      CASE WHEN kind = 'test' OR channel_kind IN ('webhook', 'signl4', 'pagerduty') OR channel_id IS NULL
                           -- It sounds until the end of this one problem stops it.
                           OR (channel_kind = 'pushover' AND severity = 'disaster')
                           THEN id ELSE 0 END AS alone
               FROM notifications WHERE state IN ('queued', 'sending') AND due_at <= now()
           ), batches AS (
               SELECT channel_id, address, alone, min(id) AS first,
                      bool_or(kind = 'problem' AND severity = 'disaster') AS urgent
               FROM due GROUP BY channel_id, address, alone
           ), ready AS (
               SELECT b.* FROM batches b
               CROSS JOIN LATERAL (
                   SELECT max(s.finished_at) AS last, count(DISTINCT s.batch_id) AS n FROM notifications s
                   WHERE s.channel_id = b.channel_id AND lower(s.address) = b.address
                     AND s.state = 'sent' AND s.kind <> 'test'
                     AND s.finished_at > now() - make_interval(secs => $5)
               ) lately
               WHERE b.alone <> 0 OR (
                   coalesce(lately.last <= now() - make_interval(
                       secs => CASE WHEN lately.n >= $4 AND NOT b.urgent THEN $6::FLOAT8 ELSE $3::FLOAT8 END), true)
                   AND NOT EXISTS (
                       SELECT 1 FROM notifications o
                       WHERE o.state = 'sending' AND o.due_at > now() AND o.kind <> 'test'
                         AND o.channel_id = b.channel_id AND lower(o.address) = b.address))
               ORDER BY b.first LIMIT $1
           )
           UPDATE notifications n SET state = 'sending', attempts = n.attempts + 1, batch_id = r.first,
                  due_at = now() + make_interval(secs => $2)
           FROM due d JOIN ready r ON r.channel_id IS NOT DISTINCT FROM d.channel_id
                                  AND r.address = d.address AND r.alone = d.alone
           WHERE n.id = d.id AND n.state IN ('queued', 'sending')
           RETURNING n.batch_id AS "batch_id!", n.id, n.problem_id, n.problem, n.host, n.action, n.user_id, n.channel_id,
                     n.channel_kind, n.channel, n.recipient, n.address, n.subject, n.body, n.kind, n.severity,
                     n.links, n.macros, n.acknowledged, n.attempts"#,
        limit,
        f64::from(lease),
        f64::from(pace.every),
        pace.storm_after,
        f64::from(pace.window),
        f64::from(pace.storm_every)
    )
    .fetch_all(&mut *conn)
    .await?;
    let mut out: Vec<(i64, Outgoing)> = rows
        .into_iter()
        .map(|r| {
            let m = Outgoing {
                id: r.id,
                problem_id: r.problem_id,
                problem: r.problem,
                host: r.host,
                action: r.action,
                user_id: r.user_id,
                channel_id: r.channel_id,
                channel_kind: r.channel_kind,
                channel: r.channel,
                recipient: r.recipient,
                address: r.address,
                subject: r.subject,
                body: r.body,
                kind: r.kind,
                severity: r.severity,
                links: r.links,
                macros: r.macros,
                acknowledged: r.acknowledged,
                attempts: r.attempts,
            };
            (r.batch_id, m)
        })
        .collect();
    out.sort_by_key(|(batch, m)| (*batch, m.id));
    Ok(out)
}

/// A problem that a message was about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct About {
    /// Problem.
    pub id: i64,
    /// What it is called.
    pub name: String,
    /// Severity now.
    pub severity: String,
    /// Still open.
    pub open: bool,
    /// Someone acknowledged it.
    pub acked: bool,
    /// Who.
    pub acked_by: Option<String>,
}

/// The problems that went out to a person in one message, by severity.
pub async fn about(conn: &mut PgConnection, batch: i64, user_id: i64) -> Result<Vec<About>, StoreError> {
    Ok(sqlx::query_as!(
        About,
        r#"SELECT p.id, max(n.problem) AS "name!", p.severity, p.closed_at IS NULL AS "open!",
                  p.acked_at IS NOT NULL AS "acked!", p.acked_by
           FROM notifications n JOIN problems p ON p.id = n.problem_id
           WHERE n.batch_id = $1 AND n.user_id = $2
           GROUP BY p.id
           ORDER BY array_position(ARRAY['disaster', 'high', 'average', 'warning', 'information'], p.severity), p.id"#,
        batch,
        user_id
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Whether a message's link to acknowledge was used.
pub async fn ack_link_used(conn: &mut PgConnection, batch: i64) -> Result<bool, StoreError> {
    Ok(sqlx::query_scalar!(
        "SELECT ack_link_used_at IS NOT NULL FROM notifications WHERE id = $1",
        batch
    )
    .fetch_optional(&mut *conn)
    .await?
    .flatten()
    // The log keeps messages longer than links work.
    .unwrap_or(true))
}

/// Uses up a message's link to acknowledge; `false`: it was used before.
pub async fn use_ack_link(conn: &mut PgConnection, batch: i64) -> Result<bool, StoreError> {
    let done = sqlx::query!(
        "UPDATE notifications SET ack_link_used_at = now() WHERE id = $1 AND ack_link_used_at IS NULL",
        batch
    )
    .execute(&mut *conn)
    .await?;
    Ok(done.rows_affected() == 1)
}

/// What came of a try. `retry_in`: seconds until the next one; `None`: this
/// was the last.
pub async fn tried(
    conn: &mut PgConnection,
    id: i64,
    ok: bool,
    answer: &str,
    took_ms: i32,
    retry_in: Option<i32>,
) -> Result<(), StoreError> {
    sqlx::query!(
        "INSERT INTO delivery_attempts (notification_id, ok, answer, took_ms) VALUES ($1, $2, $3, $4)",
        id,
        ok,
        answer,
        took_ms
    )
    .execute(&mut *conn)
    .await?;
    let state = match (ok, retry_in) {
        (true, _) => "sent",
        (false, Some(_)) => "queued",
        (false, None) => "failed",
    };
    sqlx::query!(
        "UPDATE notifications SET state = $2, due_at = now() + make_interval(secs => $3),
                finished_at = CASE WHEN $2 = 'queued' THEN NULL ELSE now() END
         WHERE id = $1",
        id,
        state,
        f64::from(retry_in.unwrap_or(0))
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Brings the timeline entry of a step (`action` and `step` in `detail`) up
/// to date; false when there is none yet.
pub async fn note_again(
    conn: &mut PgConnection,
    problem_id: i64,
    detail: &Value,
) -> Result<bool, StoreError> {
    let done = sqlx::query!(
        "UPDATE problem_events SET detail = $2::jsonb WHERE id = (
             SELECT id FROM problem_events WHERE problem_id = $1 AND kind = 'alert'
               AND detail ->> 'action' = $2::jsonb ->> 'action' AND detail -> 'step' = $2::jsonb -> 'step'
             ORDER BY id DESC LIMIT 1)",
        problem_id,
        detail
    )
    .execute(&mut *conn)
    .await?;
    Ok(done.rows_affected() == 1)
}

/// Notes in a problem's timeline that a message did not get through.
pub async fn note_failure(
    conn: &mut PgConnection,
    problem_id: i64,
    detail: &Value,
) -> Result<(), StoreError> {
    sqlx::query!(
        "INSERT INTO problem_events (problem_id, kind, detail)
         SELECT id, 'alert_failed', $2 FROM problems WHERE id = $1",
        problem_id,
        detail
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Seconds since a person last asked for a test message.
pub async fn tests(conn: &mut PgConnection, user_id: i64) -> Result<(Option<i64>, i64), StoreError> {
    let row = sqlx::query!(
        r#"SELECT extract(epoch FROM now() - max(created_at))::BIGINT AS last, count(*) AS "today!"
           FROM notifications
           WHERE kind = 'test' AND user_id = $1 AND created_at > now() - interval '1 day'"#,
        user_id
    )
    .fetch_one(&mut *conn)
    .await?;
    Ok((row.last, row.today))
}

/// One page of the delivery log, and how many match.
pub async fn log(
    conn: &mut PgConnection,
    f: &LogFilter<'_>,
    limit: i64,
    offset: i64,
) -> Result<(Vec<Logged>, i64), StoreError> {
    let search = crate::status::like(f.search);
    let rows = sqlx::query!(
        r#"SELECT n.id, to_char(n.created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS "at!",
                  n.kind, p.id AS "problem_id?", n.problem, n.severity, n.host, n.action, n.step + 1 AS step,
                  n.recipient, n.channel, n.address, n.subject, n.state, n.attempts,
                  greatest((SELECT count(*) FROM notifications o WHERE o.batch_id = n.batch_id) - 1, 0) AS "together!",
                  (SELECT d.answer FROM delivery_attempts d WHERE d.notification_id = n.id
                   ORDER BY d.id DESC LIMIT 1) AS answer,
                  to_char(n.finished_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS finished_at,
                  count(*) OVER () AS "total!"
           FROM notifications n LEFT JOIN problems p ON p.id = n.problem_id
           CROSS JOIN LATERAL (SELECT CASE $7::TEXT
                   WHEN 'at' THEN to_char(n.created_at AT TIME ZONE 'UTC', 'YYYYMMDDHH24MISSUS')
                   WHEN 'problem' THEN lower(n.problem) WHEN 'action' THEN lower(nullif(n.action, ''))
                   WHEN 'to' THEN lower(n.recipient) WHEN 'state' THEN n.state END AS key) o
           WHERE ($1::BIGINT[] IS NULL OR n.folder_id = ANY($1))
             AND ($2::TEXT IS NULL OR n.state = $2 OR ($2 = 'queued' AND n.state = 'sending'))
             AND ($3::BIGINT IS NULL OR n.problem_id = $3)
             AND ($4::TEXT IS NULL OR concat_ws(' ', n.host, n.problem, n.action, n.recipient, n.address, n.channel)
                                      ILIKE $4)
           ORDER BY CASE WHEN NOT $8 THEN o.key END NULLS LAST, CASE WHEN $8 THEN o.key END DESC NULLS LAST,
                    n.id DESC
           LIMIT $5 OFFSET $6"#,
        f.scope,
        f.state,
        f.problem_id,
        search,
        limit,
        offset,
        f.sort,
        f.desc
    )
    .fetch_all(&mut *conn)
    .await?;
    let total = rows.first().map_or(0, |r| r.total);
    let items = rows
        .into_iter()
        .map(|r| Logged {
            id: r.id,
            at: r.at,
            kind: r.kind,
            problem_id: r.problem_id,
            problem: r.problem,
            severity: r.severity,
            host: r.host,
            action: r.action,
            step: r.step,
            recipient: r.recipient,
            channel: r.channel,
            address: r.address,
            subject: r.subject,
            state: r.state,
            attempts: r.attempts,
            together: r.together,
            answer: r.answer,
            finished_at: r.finished_at,
        })
        .collect();
    Ok((items, total))
}

/// Removes messages older than this many days that are not waiting.
pub async fn purge(conn: &mut PgConnection, days: i32) -> Result<u64, StoreError> {
    let done = sqlx::query!(
        "DELETE FROM notifications WHERE created_at < now() - make_interval(days => $1)
         AND state NOT IN ('queued', 'sending')",
        days
    )
    .execute(&mut *conn)
    .await?;
    Ok(done.rows_affected())
}

/// Why nobody is told of an open problem for now.
pub async fn pause(conn: &mut PgConnection, problem_id: i64, now: i64) -> Result<Option<String>, StoreError> {
    Ok(sqlx::query_scalar!(
        "SELECT alert_pause(p, to_timestamp($2::BIGINT)) FROM problems p WHERE id = $1 AND closed_at IS NULL",
        problem_id,
        now
    )
    .fetch_optional(&mut *conn)
    .await?
    .flatten())
}
