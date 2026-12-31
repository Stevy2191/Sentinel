//! The audit log and configuration change history: the one place every
//! write path records what it did.
//!
//! - [`record_change`] is called by every code path that changes
//!   configuration, **inside the same transaction as the change**, so the
//!   change, its `config_changes` row and its audit entry commit or roll
//!   back together.
//! - [`audit`] records anything else worth auditing (sign-ins, secret use,
//!   device actions), including failures and denials.
//! - The database chains every audit row to the one before it (migration
//!   0002); [`Store::verify_audit_chain`] finds any row that was changed,
//!   removed or inserted out of turn.
//!
//! Values in `before`/`after` pass through [`redact`] first, so a secret can
//! never land in the history. Developer notes: `v2/docs/dev/audit-log.md`.

use std::collections::{BTreeMap, HashMap};
use std::net::IpAddr;

use serde::Serialize;
use serde_json::{Map, Value, json};
use sqlx::PgConnection;

use crate::{Store, StoreError};

/// Who did something. Stored as a snapshot, so history survives when the
/// user or token is deleted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::Type, Serialize)]
#[sqlx(type_name = "actor_kind", rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
pub enum ActorKind {
    /// Sentinel itself (startup, scheduled jobs, environment seeds).
    System,
    /// A signed-in person.
    User,
    /// An API token.
    ApiToken,
    /// A monitoring agent.
    Agent,
    /// An AI assistant.
    Assistant,
}

/// The actor of an audited action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Actor {
    /// What kind of actor.
    pub kind: ActorKind,
    /// Its id (user id, token id, agent id), if it has one.
    pub id: Option<i64>,
    /// Its name at the time (user name, token name, `system`).
    pub name: String,
}

impl Actor {
    /// Sentinel itself, with a short reason such as `startup` or `env`.
    pub fn system(name: &str) -> Self {
        Self {
            kind: ActorKind::System,
            id: None,
            name: name.to_owned(),
        }
    }

    /// A user.
    pub fn user(id: i64, name: &str) -> Self {
        Self {
            kind: ActorKind::User,
            id: Some(id),
            name: name.to_owned(),
        }
    }
}

/// Where a request came from, for the audit log.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Origin {
    /// The client's address (after trusted-proxy handling, task A5).
    pub ip: Option<IpAddr>,
    /// The request id (`x-request-id`).
    pub request_id: Option<String>,
}

/// How an audited action ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// It happened.
    Success,
    /// It was tried and failed (wrong password, device unreachable).
    Failure,
    /// It was refused (no permission, MFA missing).
    Denied,
}

impl Outcome {
    fn as_str(self) -> &'static str {
        match self {
            Self::Success => "success",
            Self::Failure => "failure",
            Self::Denied => "denied",
        }
    }
}

/// One audit entry.
#[derive(Debug, Clone)]
pub struct AuditEvent<'a> {
    /// Dotted action name, e.g. `auth.sign_in`, `setting.update`.
    pub action: &'a str,
    /// How it ended.
    pub outcome: Outcome,
    /// What it was done to, e.g. (`host`, `42`).
    pub target: Option<(&'a str, &'a str)>,
    /// Extra facts. Never secrets; passed through [`redact`].
    pub detail: Value,
}

/// What kind of configuration change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeAction {
    /// A new object (`before` is `None`).
    Create,
    /// A changed object (both set).
    Update,
    /// A removed object (`after` is `None`).
    Delete,
}

impl ChangeAction {
    fn as_str(self) -> &'static str {
        match self {
            Self::Create => "create",
            Self::Update => "update",
            Self::Delete => "delete",
        }
    }
}

/// One configuration change.
#[derive(Debug, Clone)]
pub struct Change<'a> {
    /// Kind of object, e.g. `setting`, `host`, `folder`.
    pub object_type: &'a str,
    /// Its id (as text).
    pub object_id: &'a str,
    /// Create, update or delete.
    pub action: ChangeAction,
    /// The object before (`None` for create).
    pub before: Option<Value>,
    /// The object after (`None` for delete).
    pub after: Option<Value>,
}

/// What [`record_change`] wrote.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Recorded {
    /// The `config_changes` row, or `None` when nothing changed.
    pub change_id: Option<i64>,
    /// The audit entry, or `None` when nothing changed.
    pub audit_id: Option<i64>,
}

/// Object keys whose values are replaced by `"[redacted]"` in history and
/// audit details, at any depth (compared lowercase; `_` and `-` ignored).
const SECRET_KEYS: &[&str] = &[
    "password",
    "passphrase",
    "secret",
    "token",
    "apikey",
    "privatekey",
    "sealed",
    "community",
    "authkey",
    "privkey",
    "recoverycodes",
];

/// Placeholder for a redacted value.
pub const REDACTED: &str = "[redacted]";

fn is_secret_key(key: &str) -> bool {
    let k: String = key
        .chars()
        .filter(|c| *c != '_' && *c != '-')
        .collect::<String>()
        .to_ascii_lowercase();
    SECRET_KEYS.iter().any(|s| k.contains(s))
}

/// Replaces the value of every secret-looking key (see `SECRET_KEYS`) with
/// `"[redacted]"`, at any depth. A secret that was set shows as
/// `"[redacted]"`; one that was not set stays `null`, so the history still
/// shows that it was set, changed or cleared.
pub fn redact(value: &Value) -> Value {
    match value {
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(k, v)| {
                    let v = if is_secret_key(k) && !v.is_null() {
                        json!(REDACTED)
                    } else {
                        redact(v)
                    };
                    (k.clone(), v)
                })
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.iter().map(redact).collect()),
        other => other.clone(),
    }
}

/// The fields that differ between `before` and `after`, as a list of
/// `{"path": "a.b", "before": .., "after": ..}` (objects are compared key
/// by key; anything else, arrays included, as a whole). Missing keys show
/// as `null`.
pub fn diff(before: Option<&Value>, after: Option<&Value>) -> Value {
    let mut out = Vec::new();
    diff_into(String::new(), before, after, &mut out);
    Value::Array(out)
}

fn diff_into(path: String, before: Option<&Value>, after: Option<&Value>, out: &mut Vec<Value>) {
    match (before, after) {
        (Some(Value::Object(a)), Some(Value::Object(b))) => {
            let mut keys: Vec<&String> = a.keys().chain(b.keys()).collect();
            keys.sort();
            keys.dedup();
            for k in keys {
                let p = if path.is_empty() {
                    k.clone()
                } else {
                    format!("{path}.{k}")
                };
                diff_into(p, a.get(k), b.get(k), out);
            }
        }
        (a, b) if a == b => {}
        (a, b) => {
            let mut m = Map::new();
            m.insert("path".into(), json!(path));
            m.insert("before".into(), a.cloned().unwrap_or(Value::Null));
            m.insert("after".into(), b.cloned().unwrap_or(Value::Null));
            out.push(Value::Object(m));
        }
    }
}

/// [`diff`] of the real values, with secret values hidden: a changed
/// password shows as a changed path with `"[redacted]"` on each side that
/// had a value, so the history says *that* it changed, never *to what*.
pub fn redacted_diff(before: Option<&Value>, after: Option<&Value>) -> Value {
    let Value::Array(entries) = diff(before, after) else {
        return json!([]);
    };
    let hide = |v: &Value| if v.is_null() { Value::Null } else { json!(REDACTED) };
    Value::Array(
        entries
            .into_iter()
            .map(|mut e| {
                let secret = e["path"]
                    .as_str()
                    .is_some_and(|p| p.split('.').any(is_secret_key));
                for side in ["before", "after"] {
                    let v = e[side].take();
                    e[side] = if secret { hide(&v) } else { redact(&v) };
                }
                e
            })
            .collect(),
    )
}

/// Writes one audit entry on `conn` (use the caller's transaction where
/// there is one). The database fills in the time and the hash chain.
pub async fn audit(
    conn: &mut PgConnection,
    actor: &Actor,
    origin: &Origin,
    event: &AuditEvent<'_>,
) -> Result<i64, StoreError> {
    let (target_type, target_id) = event.target.unzip();
    let ip = origin.ip.map(ipnet::IpNet::from);
    let id = sqlx::query_scalar!(
        "INSERT INTO audit_log
            (actor_kind, actor_id, actor_name, action, outcome, target_type, target_id,
             source_ip, request_id, detail, prev_hash, hash, chain_seq)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, '', '', 0)
         RETURNING id",
        actor.kind as ActorKind,
        actor.id,
        actor.name,
        event.action,
        event.outcome.as_str(),
        target_type,
        target_id,
        ip,
        origin.request_id,
        redact(&event.detail),
    )
    .fetch_one(&mut *conn)
    .await?;
    Ok(id)
}

/// Records a configuration change: a `config_changes` row with redacted
/// before/after and their diff, and an audit entry
/// `<object_type>.<action>` pointing at it. Call it inside the transaction
/// that makes the change. An update that changes nothing records nothing.
pub async fn record_change(
    conn: &mut PgConnection,
    actor: &Actor,
    origin: &Origin,
    change: &Change<'_>,
) -> Result<Recorded, StoreError> {
    let before = change.before.as_ref().map(redact);
    let after = change.after.as_ref().map(redact);
    let changes = redacted_diff(change.before.as_ref(), change.after.as_ref());
    let unchanged = change.action == ChangeAction::Update && change.before == change.after;
    if unchanged {
        return Ok(Recorded {
            change_id: None,
            audit_id: None,
        });
    }
    let change_id = sqlx::query_scalar!(
        "INSERT INTO config_changes
            (actor_kind, actor_id, actor_name, object_type, object_id, action,
             before, after, diff, request_id)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
         RETURNING id",
        actor.kind as ActorKind,
        actor.id,
        actor.name,
        change.object_type,
        change.object_id,
        change.action.as_str(),
        before,
        after,
        changes,
        origin.request_id,
    )
    .fetch_one(&mut *conn)
    .await?;
    let action = format!("{}.{}", change.object_type, change.action.as_str());
    let audit_id = audit(
        conn,
        actor,
        origin,
        &AuditEvent {
            action: &action,
            outcome: Outcome::Success,
            target: Some((change.object_type, change.object_id)),
            detail: json!({ "change_id": change_id }),
        },
    )
    .await?;
    Ok(Recorded {
        change_id: Some(change_id),
        audit_id: Some(audit_id),
    })
}

/// Which audit entries.
#[derive(Debug, Clone, Default)]
pub struct AuditFilter {
    /// Text in the actor, action, object or address (any case).
    pub search: Option<String>,
    /// First parts of the action, e.g. `auth` for every sign-in event.
    pub kinds: Option<Vec<String>>,
    /// Only `failure` and `denied`.
    pub refused: bool,
    /// From this moment on (RFC 3339).
    pub since: Option<String>,
    /// Only entries before this position (for the next page).
    pub before: Option<i64>,
    /// The column to sort by, one of `SORTS`; without it the newest come first.
    pub sort: Option<String>,
    /// From the end.
    pub desc: bool,
    /// How many to skip; `before` is no help when sorted by something else.
    pub offset: i64,
}

/// What the log can be sorted by.
pub const SORTS: &[&str] = &["at", "who", "action", "object", "from"];

/// An audit entry for people to read.
#[derive(Debug, Clone, PartialEq)]
pub struct AuditEntry {
    /// Position in the chain; higher is newer.
    pub seq: i64,
    /// When (RFC 3339, UTC).
    pub at: String,
    /// `user`, `token`, `system` or another actor kind.
    pub actor_kind: String,
    /// Who, by the name they had then.
    pub actor: String,
    /// What, e.g. `host.update`.
    pub action: String,
    /// `success`, `failure` or `denied`.
    pub outcome: String,
    /// Kind of object.
    pub target_type: Option<String>,
    /// Its id.
    pub target_id: Option<String>,
    /// Its name then, where the change recorded one.
    pub target_name: Option<String>,
    /// Address it came from.
    pub source_ip: Option<String>,
    /// More about it.
    pub detail: Value,
    /// Fields changed: `[{path, before, after}]`; empty for other events.
    pub diff: Value,
}

/// The most objects one entry gets names for ([`names`]).
const MAX_NAMES: usize = 50;

/// The objects an entry's detail and changes point at by id, as (kind, id).
fn mentioned(entry: &AuditEntry) -> Vec<(&'static str, String)> {
    let mut out = Vec::new();
    mentioned_in("", &entry.detail, &mut out);
    for change in entry.diff.as_array().into_iter().flatten() {
        let path = change["path"].as_str().unwrap_or_default();
        let key = path.rsplit('.').next().unwrap_or_default();
        mentioned_in(key, &change["before"], &mut out);
        mentioned_in(key, &change["after"], &mut out);
    }
    out.sort_unstable();
    out.dedup();
    out.truncate(MAX_NAMES);
    out
}

fn mentioned_in(key: &str, value: &Value, out: &mut Vec<(&'static str, String)>) {
    match value {
        Value::Object(map) => {
            // A choice's id says what it is only with its group: for Site it
            // is the site's folder.
            if let (Some(group), Some(choice)) = (
                map.get("group_id").and_then(Value::as_i64),
                map.get("choice_id").and_then(Value::as_i64),
            ) {
                out.push(("tag_choice", format!("{group}:{choice}")));
            }
            for (k, v) in map {
                mentioned_in(k, v, out);
            }
        }
        Value::Array(items) => {
            for v in items {
                mentioned_in(key, v, out);
            }
        }
        Value::Number(id) => {
            let kind = match key {
                "folder_id" | "parent_id" | "scope" => "folder",
                "hosts" => "host",
                "role_ids" => "role",
                "host_groups" | "host_group_id" => "host_group",
                "group_id" => "tag_group",
                _ => return,
            };
            if id.is_i64() {
                out.push((kind, id.to_string()));
            }
        }
        _ => {}
    }
}

/// Names for the ids in each entry's detail and changes, keyed `folder:6`
/// (kinds: `folder`, `host`, `role`, `host_group`, `tag_group`, and
/// `tag_choice:<group>:<choice>`). The name is the one the object had when
/// the entry was written, where the change history knows it, so later
/// renames and deletions do not alter what an old entry says. An id nobody
/// can name is left out.
pub async fn names(
    conn: &mut PgConnection,
    entries: &[AuditEntry],
) -> Result<HashMap<i64, BTreeMap<String, String>>, StoreError> {
    let (mut seqs, mut kinds, mut ids) = (Vec::new(), Vec::new(), Vec::new());
    for e in entries {
        for (kind, id) in mentioned(e) {
            seqs.push(e.seq);
            kinds.push(kind.to_owned());
            ids.push(id);
        }
    }
    let mut out: HashMap<i64, BTreeMap<String, String>> = HashMap::new();
    if seqs.is_empty() {
        return Ok(out);
    }
    let rows = sqlx::query!(
        r#"SELECT r.seq AS "seq!", r.kind AS "kind!", r.id AS "id!",
                  coalesce(
                      (SELECT coalesce(c.after->>'name', c.before->>'name')
                       FROM config_changes c
                       WHERE c.object_type = r.kind AND c.object_id = r.id AND c.at <= a.at
                       ORDER BY c.at DESC, c.id DESC LIMIT 1),
                      CASE r.kind
                          WHEN 'folder' THEN (SELECT f.name FROM folders f WHERE f.id = r.id::bigint)
                          WHEN 'host' THEN (SELECT h.name FROM hosts h WHERE h.id = r.id::bigint)
                          WHEN 'role' THEN (SELECT o.name FROM roles o WHERE o.id = r.id::bigint)
                          WHEN 'host_group' THEN (SELECT g.name FROM host_groups g WHERE g.id = r.id::bigint)
                          WHEN 'tag_group' THEN (SELECT t.name FROM tag_groups t WHERE t.id = r.id::bigint)
                          WHEN 'tag_choice' THEN (
                              SELECT CASE WHEN t.built_in = 'site'
                                          THEN (SELECT f.name FROM folders f
                                                WHERE f.id = split_part(r.id, ':', 2)::bigint)
                                          ELSE (SELECT o.name FROM tag_choices o
                                                WHERE o.group_id = t.id
                                                  AND o.id = split_part(r.id, ':', 2)::bigint) END
                              FROM tag_groups t WHERE t.id = split_part(r.id, ':', 1)::bigint)
                      END) AS name
           FROM unnest($1::bigint[], $2::text[], $3::text[]) AS r(seq, kind, id)
           JOIN audit_log a ON a.chain_seq = r.seq"#,
        &seqs,
        &kinds,
        &ids,
    )
    .fetch_all(&mut *conn)
    .await?;
    for r in rows {
        if let Some(name) = r.name {
            out.entry(r.seq)
                .or_default()
                .insert(format!("{}:{}", r.kind, r.id), name);
        }
    }
    Ok(out)
}

/// Audit entries, newest first unless the filter says otherwise.
pub async fn list(
    conn: &mut PgConnection,
    filter: &AuditFilter,
    limit: i64,
) -> Result<Vec<AuditEntry>, StoreError> {
    let search = filter.search.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let rows = sqlx::query_as!(
        AuditEntry,
        r#"SELECT a.chain_seq AS seq,
                  to_char(a.at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS "at!",
                  a.actor_kind::text AS "actor_kind!", a.actor_name AS actor, a.action, a.outcome,
                  a.target_type, a.target_id, nullif(n.name, '') AS target_name,
                  host(a.source_ip) AS source_ip, a.detail, coalesce(c.diff, '[]') AS "diff!"
           FROM audit_log a
           LEFT JOIN config_changes c
             ON c.id = CASE WHEN jsonb_typeof(a.detail->'change_id') = 'number'
                            THEN (a.detail->>'change_id')::bigint END
           LEFT JOIN users u ON a.target_type IN ('user', 'user_access') AND u.id::text = a.target_id
           LEFT JOIN hosts th ON a.target_type = 'host' AND th.id::text = a.target_id
           LEFT JOIN folders tf ON a.target_type = 'folder' AND tf.id::text = a.target_id
           LEFT JOIN hosts h ON a.target_type IN ('service', 'host_setting')
                            AND h.id::text = coalesce(c.after, c.before)->>'host_id'
           LEFT JOIN folders sf ON a.target_type = 'folder_setting'
                               AND sf.id::text = coalesce(c.after, c.before)->>'folder_id'
           LEFT JOIN invitations i ON a.target_type = 'invitation' AND i.id::text = a.target_id
           -- What it was about, or what that was on, when it is gone now.
           LEFT JOIN LATERAL (
               SELECT coalesce(d.before->>'name', d.before->>'username') AS name
               FROM config_changes d
               WHERE d.action = 'delete'
                 AND d.object_type = CASE WHEN a.target_type IN ('folder', 'folder_setting') THEN 'folder'
                                          WHEN a.target_type IN ('host', 'host_setting', 'service') THEN 'host'
                                          WHEN a.target_type IN ('user', 'user_access') THEN 'user' END
                 AND d.object_id = CASE WHEN a.target_type IN ('folder', 'host', 'user', 'user_access')
                                             THEN a.target_id
                                        ELSE coalesce(c.after->>'folder_id', c.before->>'folder_id',
                                                      c.after->>'host_id', c.before->>'host_id') END
               LIMIT 1) gone ON true
           CROSS JOIN LATERAL (
               SELECT concat_ws(' on ', coalesce(c.after->>'name', c.before->>'name',
                                                 c.after->>'key', c.before->>'key',
                                                 c.after->>'username', a.detail->>'host',
                                                 a.detail->>'name', a.detail->>'username',
                                                 c.after->>'rule_set', c.before->>'rule_set',
                                                 u.username, i.username, th.name, tf.name,
                                                 CASE WHEN a.target_type IN ('folder', 'host', 'user', 'user_access')
                                                      THEN gone.name END),
                                coalesce(h.name, sf.name,
                                         CASE WHEN a.target_type NOT IN ('folder', 'host', 'user', 'user_access')
                                              THEN gone.name END)) AS name) n
           CROSS JOIN LATERAL (SELECT CASE $7::text
                   WHEN 'at' THEN to_char(a.at AT TIME ZONE 'UTC', 'YYYYMMDDHH24MISSUS')
                   WHEN 'who' THEN lower(a.actor_name) WHEN 'action' THEN a.action
                   WHEN 'object' THEN lower(nullif(n.name, ''))
                   WHEN 'from' THEN inet_send(a.source_ip)::text END AS key) o
           WHERE ($1::bigint IS NULL OR a.chain_seq < $1)
             AND ($2::text[] IS NULL OR split_part(a.action, '.', 1) = ANY($2))
             AND (NOT $3 OR a.outcome <> 'success')
             AND ($4::text IS NULL OR a.at >= $4::text::timestamptz)
             AND ($5::text IS NULL
                  OR strpos(lower(concat_ws(' ', a.actor_name, a.action, a.target_type, a.target_id,
                                            n.name, host(a.source_ip))), lower($5)) > 0)
           ORDER BY CASE WHEN NOT $8 THEN o.key END NULLS LAST, CASE WHEN $8 THEN o.key END DESC NULLS LAST,
                    a.chain_seq DESC
           LIMIT $6 OFFSET $9"#,
        filter.before,
        filter.kinds.as_deref(),
        filter.refused,
        filter.since,
        search,
        limit,
        filter.sort,
        filter.desc,
        filter.offset,
    )
    .fetch_all(&mut *conn)
    .await?;
    Ok(rows)
}

/// A break in the audit chain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChainBreak {
    /// Position of the first bad row.
    pub chain_seq: i64,
    /// `gap` (a row is missing), `link` (it does not follow the row before)
    /// or `hash` (the row was changed).
    pub problem: String,
}

/// The newest entry of the chain, to note down elsewhere (a SIEM, a
/// printout): if the log is later cut short, the noted hash is missing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChainHead {
    /// Number of entries.
    pub chain_seq: i64,
    /// Hash of the newest entry, as hex.
    pub hash: String,
}

impl Store {
    /// Writes one audit entry outside any transaction.
    pub async fn audit(
        &self,
        actor: &Actor,
        origin: &Origin,
        event: &AuditEvent<'_>,
    ) -> Result<i64, StoreError> {
        let mut conn = self.pool().acquire().await?;
        audit(&mut conn, actor, origin, event).await
    }

    /// Checks the whole audit chain. `Ok(None)` means intact.
    pub async fn verify_audit_chain(&self) -> Result<Option<ChainBreak>, StoreError> {
        let row = sqlx::query!(
            r#"SELECT chain_seq AS "chain_seq!", problem AS "problem!" FROM audit_log_verify()"#
        )
        .fetch_optional(self.pool())
        .await?;
        Ok(row.map(|r| ChainBreak {
            chain_seq: r.chain_seq,
            problem: r.problem,
        }))
    }

    /// The newest audit entry's position and hash, if any.
    pub async fn audit_chain_head(&self) -> Result<Option<ChainHead>, StoreError> {
        let row = sqlx::query!(
            r#"SELECT chain_seq, encode(hash, 'hex') AS "hash!" FROM audit_log ORDER BY chain_seq DESC LIMIT 1"#
        )
        .fetch_optional(self.pool())
        .await?;
        Ok(row.map(|r| ChainHead {
            chain_seq: r.chain_seq,
            hash: r.hash,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_are_redacted_at_any_depth() {
        let v = json!({
            "name": "core-sw-01",
            "snmp": {"community": "public", "v3": {"auth_key": "k", "priv-key": "p"}},
            "smtp": {"password": "hunter2", "password_set": true},
            "api_token": null,
            "list": [{"Secret": "s"}],
            "sealed": "AQID"
        });
        let r = redact(&v);
        assert_eq!(r["name"], "core-sw-01");
        assert_eq!(r["snmp"]["community"], REDACTED);
        assert_eq!(r["snmp"]["v3"]["auth_key"], REDACTED);
        assert_eq!(r["snmp"]["v3"]["priv-key"], REDACTED);
        assert_eq!(r["smtp"]["password"], REDACTED);
        assert_eq!(r["api_token"], Value::Null, "unset stays null");
        assert_eq!(r["list"][0]["Secret"], REDACTED);
        assert_eq!(r["sealed"], REDACTED);
        assert!(!r.to_string().contains("hunter2"));
    }

    #[test]
    fn a_changed_secret_shows_in_the_diff_without_its_value() {
        let before = json!({"smtp": {"host": "mail.example.org", "password": "old-pw"}});
        let after = json!({"smtp": {"host": "mail.example.org", "password": "new-pw"}});
        let d = redacted_diff(Some(&before), Some(&after));
        assert_eq!(
            d,
            json!([{"path": "smtp.password", "before": REDACTED, "after": REDACTED}])
        );
        let cleared = redacted_diff(
            Some(&before),
            Some(&json!({"smtp": {"host": "mail.example.org"}})),
        );
        assert_eq!(
            cleared,
            json!([{"path": "smtp.password", "before": REDACTED, "after": null}])
        );
        let nested = redacted_diff(
            Some(&json!({"snmp": null})),
            Some(&json!({"snmp": {"community": "c"}})),
        );
        assert_eq!(
            nested,
            json!([{"path": "snmp", "before": null, "after": {"community": REDACTED}}])
        );
    }

    #[test]
    fn diff_lists_changed_paths() {
        let before = json!({"name": "a", "interval": 60, "tags": ["x"], "snmp": {"port": 161, "v": 2}});
        let after = json!({"name": "a", "interval": 30, "tags": ["x", "y"], "snmp": {"port": 161}, "new": 1});
        let d = diff(Some(&before), Some(&after));
        assert_eq!(
            d,
            json!([
                {"path": "interval", "before": 60, "after": 30},
                {"path": "new", "before": null, "after": 1},
                {"path": "snmp.v", "before": 2, "after": null},
                {"path": "tags", "before": ["x"], "after": ["x", "y"]},
            ])
        );
        assert_eq!(diff(Some(&before), Some(&before)), json!([]));
        assert_eq!(
            diff(None, Some(&json!(5))),
            json!([{"path": "", "before": null, "after": 5}])
        );
    }
}
