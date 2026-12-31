//! AI assistants, the changes that they propose, and what they did. What a
//! proposal does is the server's `assistants::proposals`.

use std::net::IpAddr;

use ipnet::IpNet;
use serde_json::Value;
use sqlx::PgConnection;

use crate::StoreError;

/// Days until nobody can say yes any more.
pub const DAYS_TO_DECIDE: i32 = 7;

/// A proposal.
#[derive(Debug, Clone, PartialEq)]
pub struct Proposal {
    /// Id.
    pub id: i64,
    /// The assistant; none once it is removed.
    pub assistant_id: Option<i64>,
    /// Its name.
    pub app: String,
    /// What it is about.
    pub title: String,
    /// Why.
    pub why: String,
    /// What to do, sealed; gone once decided.
    pub steps: Option<String>,
    /// `waiting`, `running`, `done`, `failed`, `rejected` or `expired`.
    pub state: String,
    /// Since when (Unix seconds).
    pub created_at: i64,
    /// Until when somebody can say yes (Unix seconds).
    pub expires_at: i64,
    /// When it was decided (Unix seconds).
    pub decided_at: Option<i64>,
    /// What the person said with a no.
    pub answer: Option<String>,
    /// How each step went.
    pub outcome: Option<Value>,
}

/// A new one.
#[derive(Debug, Clone, Copy)]
pub struct NewProposal<'a> {
    /// The assistant.
    pub assistant_id: i64,
    /// Its name.
    pub app: &'a str,
    /// What it is about.
    pub title: &'a str,
    /// Why.
    pub why: &'a str,
    /// What to do, sealed.
    pub steps: &'a str,
}

/// How many wait of an assistant, which is locked until the end of the
/// transaction. `None` when it may not propose any more: it may have been
/// shut out while it was busy.
pub async fn lock_waiting(conn: &mut PgConnection, assistant_id: i64) -> Result<Option<i64>, StoreError> {
    let may = sqlx::query_scalar!(
        "SELECT id FROM assistants WHERE id = $1 AND enabled AND may_propose FOR UPDATE",
        assistant_id
    )
    .fetch_optional(&mut *conn)
    .await?;
    if may.is_none() {
        return Ok(None);
    }
    Ok(Some(
        sqlx::query_scalar!(
            r#"SELECT count(*) AS "n!" FROM assistant_proposals
               WHERE assistant_id = $1 AND state = 'waiting' AND expires_at > now()"#,
            assistant_id
        )
        .fetch_one(&mut *conn)
        .await?,
    ))
}

/// Adds one that waits.
pub async fn insert(conn: &mut PgConnection, new: &NewProposal<'_>) -> Result<i64, StoreError> {
    Ok(sqlx::query_scalar!(
        "INSERT INTO assistant_proposals (assistant_id, app, title, why, steps, expires_at)
         VALUES ($1, $2, $3, $4, $5, now() + make_interval(days => $6)) RETURNING id",
        new.assistant_id,
        new.app,
        new.title,
        new.why,
        new.steps,
        DAYS_TO_DECIDE
    )
    .fetch_one(&mut *conn)
    .await?)
}

/// Proposals of one assistant or of all, newest first: those that wait, or
/// also the others.
pub async fn list(
    conn: &mut PgConnection,
    assistant_id: Option<i64>,
    waiting: bool,
    limit: i64,
) -> Result<Vec<Proposal>, StoreError> {
    Ok(sqlx::query_as!(
        Proposal,
        r#"SELECT id, assistant_id, app, title, why, steps, answer, outcome,
                  CASE WHEN state = 'waiting' AND expires_at <= now() THEN 'expired' ELSE state END AS "state!",
                  extract(epoch FROM created_at)::bigint AS "created_at!",
                  extract(epoch FROM expires_at)::bigint AS "expires_at!",
                  extract(epoch FROM decided_at)::bigint AS decided_at
           FROM assistant_proposals
           WHERE ($1::bigint IS NULL OR assistant_id = $1) AND (NOT $2 OR (state = 'waiting' AND expires_at > now()))
           ORDER BY id DESC LIMIT $3"#,
        assistant_id,
        waiting,
        limit
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// One proposal, of this assistant if one is given.
pub async fn get(
    conn: &mut PgConnection,
    assistant_id: Option<i64>,
    id: i64,
) -> Result<Option<Proposal>, StoreError> {
    Ok(sqlx::query_as!(
        Proposal,
        r#"SELECT id, assistant_id, app, title, why, steps, answer, outcome,
                  CASE WHEN state = 'waiting' AND expires_at <= now() THEN 'expired' ELSE state END AS "state!",
                  extract(epoch FROM created_at)::bigint AS "created_at!",
                  extract(epoch FROM expires_at)::bigint AS "expires_at!",
                  extract(epoch FROM decided_at)::bigint AS decided_at
           FROM assistant_proposals WHERE ($1::bigint IS NULL OR assistant_id = $1) AND id = $2"#,
        assistant_id,
        id
    )
    .fetch_optional(&mut *conn)
    .await?)
}

/// Takes one that waits, to run it. False when it does not wait any more, so
/// it can never run twice.
pub async fn start(conn: &mut PgConnection, id: i64) -> Result<bool, StoreError> {
    Ok(sqlx::query!(
        "UPDATE assistant_proposals SET state = 'running', decided_at = now()
         WHERE id = $1 AND state = 'waiting' AND expires_at > now()",
        id
    )
    .execute(&mut *conn)
    .await?
    .rows_affected()
        == 1)
}

/// Says how one that ran went, and forgets what it was in detail.
pub async fn finish(conn: &mut PgConnection, id: i64, ok: bool, outcome: &Value) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE assistant_proposals SET state = $2, outcome = $3, steps = NULL
         WHERE id = $1 AND state = 'running'",
        id,
        if ok { "done" } else { "failed" },
        outcome
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Says no to one that waits.
pub async fn reject(conn: &mut PgConnection, id: i64, answer: Option<&str>) -> Result<bool, StoreError> {
    Ok(sqlx::query!(
        "UPDATE assistant_proposals SET state = 'rejected', decided_at = now(), answer = $2, steps = NULL
         WHERE id = $1 AND state = 'waiting'",
        id,
        answer
    )
    .execute(&mut *conn)
    .await?
    .rows_affected()
        == 1)
}

/// Says no to all that wait of an assistant.
pub async fn reject_all(conn: &mut PgConnection, assistant_id: i64, answer: &str) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE assistant_proposals SET state = 'rejected', decided_at = now(), answer = $2, steps = NULL
         WHERE assistant_id = $1 AND state = 'waiting'",
        assistant_id,
        answer
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Shuts out assistants that nobody used for 90 days, and forgets tokens that
/// ran out. Closes proposals that nobody decided in time and those that a
/// stop of Sentinel cut short, and removes what was decided more than a year ago;
/// the audit log has them.
pub async fn purge(conn: &mut PgConnection) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE assistants SET enabled = false
         WHERE enabled AND greatest(last_seen_at, enabled_at) < now() - interval '90 days'"
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!("DELETE FROM assistant_codes WHERE expires_at < now()")
        .execute(&mut *conn)
        .await?;
    sqlx::query!("DELETE FROM assistant_tokens WHERE expires_at < now()")
        .execute(&mut *conn)
        .await?;
    sqlx::query!(
        "UPDATE assistant_proposals SET state = 'expired', decided_at = now(), steps = NULL
         WHERE state = 'waiting' AND expires_at <= now()"
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!(
        "UPDATE assistant_proposals SET state = 'failed', steps = NULL,
                outcome = '[{\"ok\": false, \"message\": \"Sentinel stopped before this was done. Look at what was changed.\"}]'
         WHERE state = 'running' AND decided_at < now() - interval '1 hour'"
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!("DELETE FROM assistant_proposals WHERE decided_at < now() - interval '1 year'")
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// Something an assistant did, from the audit log.
#[derive(Debug, Clone, PartialEq)]
pub struct Activity {
    /// Position in the audit log.
    pub seq: i64,
    /// When (Unix seconds).
    pub at: i64,
    /// What, e.g. `assistant.read`.
    pub action: String,
    /// `success`, `failure` or `denied`.
    pub outcome: String,
    /// Who: the assistant, or the person who decided.
    pub actor: String,
    /// The rest.
    pub detail: Value,
}

/// What the assistants did in the last 30 days, and what was decided about
/// it, newest first.
pub async fn activity(conn: &mut PgConnection, limit: i64) -> Result<Vec<Activity>, StoreError> {
    Ok(sqlx::query_as!(
        Activity,
        r#"SELECT chain_seq AS seq, extract(epoch FROM at)::bigint AS "at!", action, outcome,
                  actor_name AS actor, detail
           FROM audit_log
           WHERE action = ANY('{assistant.read,assistant.test,assistant.refused,assistant.propose,assistant.withdraw,assistant.approve,assistant.reject}')
             AND at > now() - interval '30 days'
           ORDER BY chain_seq DESC LIMIT $1"#,
        limit
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// An assistant (never its key).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Assistant {
    /// Id.
    pub id: i64,
    /// Name.
    pub name: String,
    /// False: shut out.
    pub enabled: bool,
    /// False: it only looks.
    pub may_propose: bool,
    /// Since when (Unix seconds).
    pub created_at: i64,
    /// When it last asked something (Unix seconds).
    pub last_seen_at: Option<i64>,
    /// From where.
    pub last_seen_ip: Option<String>,
    /// It signs in, and has no key.
    pub signs_in: bool,
}

/// All of them, by name.
pub async fn all(conn: &mut PgConnection) -> Result<Vec<Assistant>, StoreError> {
    Ok(sqlx::query_as!(
        Assistant,
        r#"SELECT id, name, enabled, may_propose, extract(epoch FROM created_at)::bigint AS "created_at!",
                  extract(epoch FROM last_seen_at)::bigint AS last_seen_at, host(last_seen_ip) AS last_seen_ip,
                  key_hash IS NULL AS "signs_in!"
           FROM assistants ORDER BY lower(name)"#
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// One, locked until the end of the transaction.
pub async fn lock(conn: &mut PgConnection, id: i64) -> Result<Option<Assistant>, StoreError> {
    Ok(sqlx::query_as!(
        Assistant,
        r#"SELECT id, name, enabled, may_propose, extract(epoch FROM created_at)::bigint AS "created_at!",
                  extract(epoch FROM last_seen_at)::bigint AS last_seen_at, host(last_seen_ip) AS last_seen_ip,
                  key_hash IS NULL AS "signs_in!"
           FROM assistants WHERE id = $1 FOR UPDATE"#,
        id
    )
    .fetch_optional(&mut *conn)
    .await?)
}

/// Adds one. `None`: the name is taken.
pub async fn add(
    conn: &mut PgConnection,
    name: &str,
    may_propose: bool,
    key_hash: &[u8; 32],
) -> Result<Option<i64>, StoreError> {
    Ok(sqlx::query_scalar!(
        "INSERT INTO assistants (name, may_propose, key_hash) VALUES ($1, $2, $3)
         ON CONFLICT (lower(name)) DO NOTHING RETURNING id",
        name,
        may_propose,
        key_hash.as_slice()
    )
    .fetch_optional(&mut *conn)
    .await?)
}

/// Lets it in or shuts it out, and says whether it may propose.
pub async fn change(
    conn: &mut PgConnection,
    id: i64,
    enabled: bool,
    may_propose: bool,
) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE assistants SET may_propose = $3, enabled = $2,
                enabled_at = CASE WHEN $2 AND NOT enabled THEN now() ELSE enabled_at END
         WHERE id = $1",
        id,
        enabled,
        may_propose
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Gives it another key; the old one stops working.
pub async fn new_key(conn: &mut PgConnection, id: i64, key_hash: &[u8; 32]) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE assistants SET key_hash = $2, enabled_at = now() WHERE id = $1",
        id,
        key_hash.as_slice()
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Removes it. What it proposed stays.
pub async fn remove(conn: &mut PgConnection, id: i64) -> Result<(), StoreError> {
    sqlx::query!("DELETE FROM assistants WHERE id = $1", id)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// The assistant with this key or token, unless it is shut out; saves that it was
/// here, at most once a minute.
pub async fn find(
    conn: &mut PgConnection,
    key_hash: &[u8; 32],
    ip: Option<IpAddr>,
) -> Result<Option<(i64, String, bool)>, StoreError> {
    let Some(r) = sqlx::query!(
        r#"SELECT id, name, may_propose,
                  (last_seen_at IS NULL OR last_seen_at < now() - interval '1 minute') AS "stale!"
           FROM assistants
           WHERE enabled AND (key_hash = $1 OR id = (SELECT assistant_id FROM assistant_tokens
                                                     WHERE hash = $1 AND NOT refresh AND expires_at > now()))"#,
        key_hash.as_slice()
    )
    .fetch_optional(&mut *conn)
    .await?
    else {
        return Ok(None);
    };
    if r.stale {
        sqlx::query!(
            "UPDATE assistants SET last_seen_at = now(), last_seen_ip = $2 WHERE id = $1",
            r.id,
            ip.map(IpNet::from) as Option<IpNet>
        )
        .execute(&mut *conn)
        .await?;
    }
    Ok(Some((r.id, r.name, r.may_propose)))
}

/// Adds one that signs in. `None`: the name is taken.
pub async fn add_signs_in(
    conn: &mut PgConnection,
    name: &str,
    may_propose: bool,
) -> Result<Option<i64>, StoreError> {
    Ok(sqlx::query_scalar!(
        "INSERT INTO assistants (name, may_propose) VALUES ($1, $2)
         ON CONFLICT (lower(name)) DO NOTHING RETURNING id",
        name,
        may_propose
    )
    .fetch_optional(&mut *conn)
    .await?)
}

/// What an app gets after a yes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Code {
    /// The assistant.
    pub assistant_id: i64,
    /// Hash of the id of the app.
    pub client_hash: Vec<u8>,
    /// Where the app gets it.
    pub redirect_uri: String,
    /// The hash of what only the app knows.
    pub challenge: String,
}

/// Keeps a code for five minutes. One that this assistant did not use is gone.
pub async fn add_code(conn: &mut PgConnection, hash: &[u8; 32], code: &Code) -> Result<(), StoreError> {
    sqlx::query!(
        "DELETE FROM assistant_codes WHERE assistant_id = $1",
        code.assistant_id
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!(
        "INSERT INTO assistant_codes (hash, assistant_id, client_hash, redirect_uri, challenge, expires_at)
         VALUES ($1, $2, $3, $4, $5, now() + interval '5 minutes')",
        hash.as_slice(),
        code.assistant_id,
        code.client_hash,
        code.redirect_uri,
        code.challenge
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Takes a code: it works once, right or wrong.
pub async fn take_code(conn: &mut PgConnection, hash: &[u8; 32]) -> Result<Option<Code>, StoreError> {
    let row = sqlx::query!(
        r#"DELETE FROM assistant_codes WHERE hash = $1
           RETURNING assistant_id, client_hash, redirect_uri, challenge, expires_at > now() AS "fresh!""#,
        hash.as_slice()
    )
    .fetch_optional(&mut *conn)
    .await?;
    Ok(row.filter(|r| r.fresh).map(|r| Code {
        assistant_id: r.assistant_id,
        client_hash: r.client_hash,
        redirect_uri: r.redirect_uri,
        challenge: r.challenge,
    }))
}

/// Gives an assistant a token to ask with (an hour) and one to get the next
/// ones with (90 days).
pub async fn add_tokens(
    conn: &mut PgConnection,
    assistant_id: i64,
    client_hash: &[u8],
    access: &[u8; 32],
    refresh: &[u8; 32],
) -> Result<(), StoreError> {
    sqlx::query!(
        "INSERT INTO assistant_tokens (hash, assistant_id, client_hash, refresh, expires_at)
         VALUES ($1, $3, $4, false, now() + interval '1 hour'),
                ($2, $3, $4, true, now() + interval '90 days')",
        access.as_slice(),
        refresh.as_slice(),
        assistant_id,
        client_hash
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Removes all tokens of an assistant.
pub async fn remove_tokens(conn: &mut PgConnection, assistant_id: i64) -> Result<(), StoreError> {
    sqlx::query!(
        "DELETE FROM assistant_tokens WHERE assistant_id = $1",
        assistant_id
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// A refresh token, just before it is used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refresh {
    /// The assistant.
    pub assistant_id: i64,
    /// Hash of the id of the app.
    pub client_hash: Vec<u8>,
    /// It was used more than a minute ago: an app that missed the answer asks
    /// again sooner.
    pub stale: bool,
}

/// Uses a refresh token.
pub async fn use_refresh(conn: &mut PgConnection, hash: &[u8; 32]) -> Result<Option<Refresh>, StoreError> {
    let row = sqlx::query_as!(
        Refresh,
        r#"SELECT assistant_id, client_hash,
                  coalesce(used_at < now() - interval '1 minute', false) AS "stale!"
           FROM assistant_tokens WHERE hash = $1 AND refresh AND expires_at > now() FOR UPDATE"#,
        hash.as_slice()
    )
    .fetch_optional(&mut *conn)
    .await?;
    if row.is_some() {
        sqlx::query!(
            "UPDATE assistant_tokens SET used_at = coalesce(used_at, now()) WHERE hash = $1",
            hash.as_slice()
        )
        .execute(&mut *conn)
        .await?;
    }
    Ok(row)
}
