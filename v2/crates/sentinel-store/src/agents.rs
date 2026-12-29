//! Agents on servers, their install tokens and the key the server signs with
//! (migration 0200). The server crate decides; this only reads and writes.
//! Developer notes: `v2/docs/dev/agent.md`.

use std::net::IpAddr;

use ipnet::IpNet;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::StoreError;

/// Unique index: a host has one trusted agent.
pub const HOST_HAS_AGENT: &str = "agents_one_per_host";
/// Unique constraint on public keys.
pub const KEY_KNOWN: &str = "agents_public_key_key";
/// Starts of an agent that are remembered.
const RUNS_KEPT: i64 = 20;

// ---------------------------------------------------------------------------
// The server's key

/// The sealed private half of the server's key, if there is one.
pub async fn server_key(conn: &mut PgConnection) -> Result<Option<Vec<u8>>, StoreError> {
    Ok(sqlx::query_scalar!("SELECT sealed FROM agent_server_key")
        .fetch_optional(&mut *conn)
        .await?)
}

/// Keeps a new key, unless there is one already.
pub async fn add_server_key(
    conn: &mut PgConnection,
    public_key: &[u8; 32],
    sealed: &[u8],
) -> Result<(), StoreError> {
    sqlx::query!(
        "INSERT INTO agent_server_key (public_key, sealed) VALUES ($1, $2) ON CONFLICT DO NOTHING",
        public_key.as_slice(),
        sealed
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Install tokens

/// An install token as people see it (never the token itself).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Token {
    pub id: i64,
    pub name: String,
    /// First characters, to recognize it.
    pub prefix: String,
    /// Where new hosts go.
    pub folder_id: i64,
    /// Only for this host.
    pub host_id: Option<i64>,
    pub max_uses: i32,
    pub uses: i32,
    /// Where it may be used from; empty for anywhere.
    pub networks: Vec<IpNet>,
    /// Who made it.
    pub created_by: String,
    pub created_by_id: i64,
    /// RFC 3339, UTC.
    pub created_at: String,
    /// RFC 3339, UTC.
    pub expires_at: String,
    pub expired: bool,
    /// Someone took it back, or its maker's account is disabled.
    pub revoked: bool,
}

/// An install token being made.
#[derive(Debug, Clone)]
pub struct NewToken<'a> {
    pub name: &'a str,
    pub prefix: &'a str,
    /// SHA-256 of the token.
    pub token_hash: &'a [u8; 32],
    pub folder_id: i64,
    pub host_id: Option<i64>,
    pub max_uses: i32,
    pub networks: &'a [IpNet],
    pub created_by: i64,
    pub hours: i32,
}

/// Makes a token; returns its id.
pub async fn add_token(conn: &mut PgConnection, new: &NewToken<'_>) -> Result<i64, StoreError> {
    Ok(sqlx::query_scalar!(
        "INSERT INTO agent_tokens
            (name, prefix, token_hash, folder_id, host_id, max_uses, networks, created_by, expires_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, now() + make_interval(hours => $9))
         RETURNING id",
        new.name,
        new.prefix,
        new.token_hash.as_slice(),
        new.folder_id,
        new.host_id,
        new.max_uses,
        new.networks as &[IpNet],
        new.created_by,
        new.hours
    )
    .fetch_one(&mut *conn)
    .await?)
}

/// Every token that can still be used, and those that ended in the last 30
/// days, newest first. With `id`, only that one.
pub async fn tokens(conn: &mut PgConnection, id: Option<i64>) -> Result<Vec<Token>, StoreError> {
    Ok(sqlx::query_as!(
        Token,
        r#"SELECT t.id, t.name, t.prefix, t.folder_id, t.host_id, t.max_uses, t.uses,
                  t.networks AS "networks: Vec<IpNet>", u.username AS created_by, u.id AS created_by_id,
                  to_char(t.created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS "created_at!",
                  to_char(t.expires_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS "expires_at!",
                  (t.expires_at <= now()) AS "expired!",
                  (t.revoked_at IS NOT NULL OR u.disabled) AS "revoked!"
           FROM agent_tokens t JOIN users u ON u.id = t.created_by
           WHERE ($1::BIGINT IS NULL OR t.id = $1)
           ORDER BY t.id DESC"#,
        id
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// The token with this hash, locked until the transaction ends.
pub async fn token_by_hash(conn: &mut PgConnection, hash: &[u8; 32]) -> Result<Option<Token>, StoreError> {
    let id = sqlx::query_scalar!(
        "SELECT id FROM agent_tokens WHERE token_hash = $1 FOR UPDATE",
        hash.as_slice()
    )
    .fetch_optional(&mut *conn)
    .await?;
    match id {
        Some(id) => Ok(tokens(conn, Some(id)).await?.pop()),
        None => Ok(None),
    }
}

/// Notes the token that an agent came with, also when it did not let it in.
pub async fn came_with(conn: &mut PgConnection, agent: i64, token: i64) -> Result<(), StoreError> {
    sqlx::query!("UPDATE agents SET token_id = $2 WHERE id = $1", agent, token)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// Counts one use of a token.
pub async fn use_token(conn: &mut PgConnection, id: i64) -> Result<(), StoreError> {
    sqlx::query!("UPDATE agent_tokens SET uses = uses + 1 WHERE id = $1", id)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// Takes a token back. False when it was already.
pub async fn revoke_token(conn: &mut PgConnection, id: i64) -> Result<bool, StoreError> {
    let done = sqlx::query!(
        "UPDATE agent_tokens SET revoked_at = now() WHERE id = $1 AND revoked_at IS NULL",
        id
    )
    .execute(&mut *conn)
    .await?;
    Ok(done.rows_affected() == 1)
}

// ---------------------------------------------------------------------------
// Agents

/// An agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Agent {
    pub id: i64,
    /// `waiting`, `trusted`, `revoked` or `renew`.
    pub state: String,
    /// Why, where there is something to say.
    pub reason: String,
    /// RFC 3339, UTC.
    pub state_since: String,
    pub host_id: Option<i64>,
    /// While it waits: the host it may be.
    pub match_host_id: Option<i64>,
    /// `token`, `uuid`, `mac`, `name_address`, `name` or `address`.
    pub match_by: Option<String>,
    pub version: String,
    pub hostname: String,
    pub os: String,
    pub os_name: String,
    pub kernel: String,
    pub arch: String,
    /// Where it speaks from: behind address translation not its own.
    pub address: Option<IpNet>,
    /// The one its server has, as it says.
    pub own_address: Option<IpNet>,
    /// The install token it came with, while that is kept.
    pub token_id: Option<i64>,
    /// SHA-256 of its program; nothing from one that cannot update itself.
    pub program: Option<String>,
    /// Why its last update did not work; empty when it did.
    pub update_failed: String,
    /// Its host was in Sentinel before it.
    pub joined: bool,
    /// RFC 3339, UTC.
    pub first_seen_at: String,
    /// RFC 3339, UTC.
    pub last_seen_at: String,
}

/// What an agent says about itself, and where it is.
#[derive(Debug, Clone)]
pub struct About<'a> {
    pub version: &'a str,
    pub hostname: &'a str,
    /// `linux`, `windows` or `unknown`.
    pub os: &'a str,
    pub os_name: &'a str,
    pub kernel: &'a str,
    pub arch: &'a str,
    pub machine_uuid: Option<Uuid>,
    /// `00:00:5e:00:53:01`.
    pub macs: &'a [String],
    pub address: Option<IpAddr>,
    /// The same, when the machine has that address itself.
    pub reach: Option<IpAddr>,
    /// The one the machine says it has.
    pub own: Option<IpAddr>,
    pub program: Option<&'a str>,
    pub update_failed: &'a str,
}

/// What was decided about an agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Standing<'a> {
    pub state: &'a str,
    pub reason: &'a str,
    pub host_id: Option<i64>,
    pub matched: Option<(i64, &'a str)>,
}

/// Agents, those that wait first, then by name. With `id`, only that one.
pub async fn list(conn: &mut PgConnection, id: Option<i64>) -> Result<Vec<Agent>, StoreError> {
    Ok(sqlx::query_as!(
        Agent,
        r#"SELECT id, state, reason, host_id, match_host_id, match_by, version, hostname, os, os_name,
                  kernel, arch, address AS "address: IpNet", own_address AS "own_address: IpNet", token_id,
                  program, update_failed,
                  EXISTS (SELECT 1 FROM hosts h WHERE h.id = host_id AND h.created_at < first_seen_at) AS "joined!",
                  to_char(state_since AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS "state_since!",
                  to_char(first_seen_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS "first_seen_at!",
                  to_char(last_seen_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS "last_seen_at!"
           FROM agents
           WHERE ($1::BIGINT IS NULL OR id = $1)
           ORDER BY state <> 'waiting', lower(hostname), id"#,
        id
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// How the agent of a host is doing itself.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Own {
    pub host_id: i64,
    pub cpu_percent: Option<f64>,
    pub memory_bytes: Option<f64>,
    /// Reports that wait on the host.
    pub waiting: Option<f64>,
}

/// The same for all agents, as they said last.
pub async fn own_use(conn: &mut PgConnection) -> Result<Vec<Own>, StoreError> {
    Ok(sqlx::query_as!(
        Own,
        r#"SELECT host_id,
                  max(value) FILTER (WHERE metric = 'agent_cpu') AS cpu_percent,
                  max(value) FILTER (WHERE metric = 'agent_memory') AS memory_bytes,
                  max(value) FILTER (WHERE metric = 'agent_waiting') AS waiting
           FROM device_values WHERE metric IN ('agent_cpu', 'agent_memory', 'agent_waiting')
           GROUP BY host_id"#
    )
    .fetch_all(conn)
    .await?)
}

/// One agent, locked until the transaction ends.
pub async fn get(conn: &mut PgConnection, id: i64) -> Result<Option<Agent>, StoreError> {
    sqlx::query!("SELECT id FROM agents WHERE id = $1 FOR UPDATE", id)
        .fetch_optional(&mut *conn)
        .await?;
    Ok(list(conn, Some(id)).await?.pop())
}

/// The agent with this public key, locked until the transaction ends.
pub async fn by_key(conn: &mut PgConnection, key: &[u8; 32]) -> Result<Option<Agent>, StoreError> {
    let id = sqlx::query_scalar!(
        "SELECT id FROM agents WHERE public_key = $1 FOR UPDATE",
        key.as_slice()
    )
    .fetch_optional(&mut *conn)
    .await?;
    match id {
        Some(id) => Ok(list(conn, Some(id)).await?.pop()),
        None => Ok(None),
    }
}

/// How many wait for a person.
pub async fn waiting(conn: &mut PgConnection) -> Result<i64, StoreError> {
    Ok(
        sqlx::query_scalar!(r#"SELECT count(*) AS "n!" FROM agents WHERE state = 'waiting'"#)
            .fetch_one(&mut *conn)
            .await?,
    )
}

/// Writes down a new agent; returns its id.
pub async fn add(
    conn: &mut PgConnection,
    key: &[u8; 32],
    about: &About<'_>,
    standing: &Standing<'_>,
) -> Result<i64, StoreError> {
    let (match_host, match_by) = standing.matched.unzip();
    Ok(sqlx::query_scalar!(
        "INSERT INTO agents
            (public_key, state, reason, host_id, match_host_id, match_by, version, hostname, os,
             os_name, kernel, arch, machine_uuid, macs, address, reach, own_address, program, update_failed)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14::TEXT[]::MACADDR[], $15, $16, $17,
                 $18, $19)
         RETURNING id",
        key.as_slice(),
        standing.state,
        standing.reason,
        standing.host_id,
        match_host,
        match_by,
        about.version,
        about.hostname,
        about.os,
        about.os_name,
        about.kernel,
        about.arch,
        about.machine_uuid,
        about.macs,
        about.address.map(IpNet::from) as Option<IpNet>,
        about.reach.map(IpNet::from) as Option<IpNet>,
        about.own.map(IpNet::from) as Option<IpNet>,
        about.program,
        about.update_failed
    )
    .fetch_one(&mut *conn)
    .await?)
}

/// What an agent says about itself now.
pub async fn describe(conn: &mut PgConnection, id: i64, about: &About<'_>) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE agents SET version = $2, hostname = $3, os = $4, os_name = $5, kernel = $6, arch = $7,
                machine_uuid = $8, macs = $9::TEXT[]::MACADDR[], address = $10, reach = $11, own_address = $12,
                program = $13, update_failed = $14, last_seen_at = now()
         WHERE id = $1",
        id,
        about.version,
        about.hostname,
        about.os,
        about.os_name,
        about.kernel,
        about.arch,
        about.machine_uuid,
        about.macs,
        about.address.map(IpNet::from) as Option<IpNet>,
        about.reach.map(IpNet::from) as Option<IpNet>,
        about.own.map(IpNet::from) as Option<IpNet>,
        about.program,
        about.update_failed
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Forgets why the last update did not work: there is another one now.
pub async fn update_begins(conn: &mut PgConnection, id: i64) -> Result<(), StoreError> {
    sqlx::query!("UPDATE agents SET update_failed = '' WHERE id = $1", id)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// Writes down a decision about an agent.
pub async fn decide(conn: &mut PgConnection, id: i64, standing: &Standing<'_>) -> Result<(), StoreError> {
    let (match_host, match_by) = standing.matched.unzip();
    sqlx::query!(
        "UPDATE agents SET state = $2, reason = $3, host_id = $4, match_host_id = $5, match_by = $6,
                state_since = CASE WHEN state = $2 THEN state_since ELSE now() END
         WHERE id = $1",
        id,
        standing.state,
        standing.reason,
        standing.host_id,
        match_host,
        match_by
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// The trusted agent of a host.
pub async fn of_host(conn: &mut PgConnection, host: i64) -> Result<Option<i64>, StoreError> {
    Ok(sqlx::query_scalar!(
        "SELECT id FROM agents WHERE host_id = $1 AND state = 'trusted' FOR UPDATE",
        host
    )
    .fetch_optional(&mut *conn)
    .await?)
}

/// What is known of the agent of a host that goes silent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Silent {
    /// `trusted` or `renew`.
    pub state: String,
    pub reason: String,
    /// What it said when it stopped: `stopped` or `shutdown`.
    pub left_why: Option<String>,
}

/// The agent of a host, for whoever wonders why it does not report.
pub async fn silent(conn: &mut PgConnection, host: i64) -> Result<Option<Silent>, StoreError> {
    Ok(sqlx::query_as!(
        Silent,
        "SELECT state, reason, left_why FROM agents
         WHERE host_id = $1 AND state IN ('trusted', 'renew')
         ORDER BY state = 'trusted' DESC, state_since DESC LIMIT 1",
        host
    )
    .fetch_optional(&mut *conn)
    .await?)
}

/// How many seconds ago the trusted agent of a host was heard, and whether it
/// said that it stops (`left_why`).
pub async fn last_heard(
    conn: &mut PgConnection,
    host: i64,
) -> Result<Option<(i64, Option<String>)>, StoreError> {
    let found = sqlx::query!(
        r#"SELECT extract(epoch FROM now() - last_seen_at)::BIGINT AS "seconds!", left_why
           FROM agents WHERE host_id = $1 AND state = 'trusted'"#,
        host
    )
    .fetch_optional(&mut *conn)
    .await?;
    Ok(found.map(|f| (f.seconds, f.left_why)))
}

/// Writes down that an agent stops, or with `None` that it is back.
pub async fn left(conn: &mut PgConnection, agent: i64, why: Option<&str>) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE agents SET left_why = $2 WHERE id = $1 AND left_why IS DISTINCT FROM $2",
        agent,
        why
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Where Sentinel may reach the host of a trusted agent.
pub async fn reach(conn: &mut PgConnection, host: i64) -> Result<Option<IpAddr>, StoreError> {
    let found = sqlx::query_scalar!(
        r#"SELECT reach AS "reach!: IpNet" FROM agents WHERE host_id = $1 AND state = 'trusted' AND reach IS NOT NULL"#,
        host
    )
    .fetch_optional(&mut *conn)
    .await?;
    Ok(found.map(|a| a.addr()))
}

/// The name of a host's "Agent reports", when it is turned on.
pub async fn reports_check(conn: &mut PgConnection, host: i64) -> Result<Option<String>, StoreError> {
    Ok(sqlx::query_scalar!(
        "SELECT name FROM services
         WHERE host_id = $1 AND kind = 'agent' AND params ->> 'part' = 'reports' AND state = 'enabled'",
        host
    )
    .fetch_optional(&mut *conn)
    .await?)
}

/// The trusted agents with their hosts.
pub async fn trusted(conn: &mut PgConnection) -> Result<Vec<(i64, i64)>, StoreError> {
    let rows = sqlx::query!(
        r#"SELECT id, host_id AS "host_id!" FROM agents WHERE state = 'trusted' AND host_id IS NOT NULL"#
    )
    .fetch_all(conn)
    .await?;
    Ok(rows.into_iter().map(|r| (r.id, r.host_id)).collect())
}

/// The system of the host's agent, as the agent says.
pub async fn system(conn: &mut PgConnection, host: i64) -> Result<Option<String>, StoreError> {
    Ok(sqlx::query_scalar!(
        "SELECT os FROM agents WHERE host_id = $1 AND state = 'trusted' ORDER BY id DESC LIMIT 1",
        host
    )
    .fetch_optional(conn)
    .await?)
}

/// A check of something that an agent reports.
#[derive(Debug, Clone, PartialEq)]
pub struct HealthCheck {
    /// Its name.
    pub name: String,
    /// Its settings.
    pub params: serde_json::Value,
}

/// The checks of what the agent of a host reports that are on.
pub async fn health_checks(conn: &mut PgConnection, host: i64) -> Result<Vec<HealthCheck>, StoreError> {
    Ok(sqlx::query_as!(
        HealthCheck,
        "SELECT name, params FROM services
         WHERE host_id = $1 AND kind = 'agent' AND params ->> 'part' IN ('health', 'file', 'job', 'program', 'log')
               AND state = 'enabled'
         ORDER BY id",
        host
    )
    .fetch_all(conn)
    .await?)
}

/// What an agent has to be told to look at.
#[derive(Debug)]
pub struct Watched {
    pub host: i64,
    /// `file`, `program` or `log`.
    pub part: String,
    /// Its path, or its name; of a log all settings, as JSON.
    pub what: String,
}

/// The files, folders, programs and logs to look at.
pub async fn watched(conn: &mut PgConnection) -> Result<Vec<Watched>, StoreError> {
    Ok(sqlx::query_as!(
        Watched,
        r#"SELECT DISTINCT host_id AS host, params ->> 'part' AS "part!",
                  CASE WHEN params ->> 'part' = 'log' THEN params::text
                       ELSE coalesce(params ->> 'path', params ->> 'program') END AS "what!" FROM services
           WHERE kind = 'agent' AND params ->> 'part' IN ('file', 'program', 'log')
             AND coalesce(params ->> 'path', params ->> 'program') IS NOT NULL AND state = 'enabled'
           ORDER BY 1, 2, 3"#
    )
    .fetch_all(conn)
    .await?)
}

/// The name of the check that searches this log already, other than `but`.
pub async fn log_check(
    conn: &mut PgConnection,
    host: i64,
    path: &str,
    but: Option<i64>,
) -> Result<Option<String>, StoreError> {
    Ok(sqlx::query_scalar!(
        "SELECT name FROM services
         WHERE host_id = $1 AND kind = 'agent' AND params ->> 'part' = 'log' AND params ->> 'path' = $2
               AND id IS DISTINCT FROM $3
         LIMIT 1",
        host,
        path,
        but
    )
    .fetch_optional(conn)
    .await?)
}

/// How many checks of such a part a host has, on or not.
pub async fn own_checks(conn: &mut PgConnection, host: i64, part: &str) -> Result<i64, StoreError> {
    Ok(sqlx::query_scalar!(
        r#"SELECT count(*) AS "n!" FROM services
           WHERE host_id = $1 AND kind = 'agent' AND params ->> 'part' = $2"#,
        host,
        part
    )
    .fetch_one(conn)
    .await?)
}

/// Whether the agent of a host was found on two machines, and nobody has
/// chosen one of them yet.
pub async fn is_cloned(conn: &mut PgConnection, host: i64) -> Result<bool, StoreError> {
    Ok(sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM agents WHERE host_id = $1 AND state = 'renew' AND reason = 'clone')
              AND NOT EXISTS (SELECT 1 FROM agents WHERE host_id = $1 AND state = 'trusted') AS "cloned!""#,
        host
    )
    .fetch_one(&mut *conn)
    .await?)
}

// ---------------------------------------------------------------------------
// Which host is this machine?

/// Hosts whose agent said it is on a machine with this UUID.
pub async fn hosts_by_uuid(conn: &mut PgConnection, uuid: Uuid) -> Result<Vec<i64>, StoreError> {
    Ok(sqlx::query_scalar!(
        r#"SELECT DISTINCT host_id AS "id!" FROM agents
           WHERE machine_uuid = $1 AND host_id IS NOT NULL LIMIT 2"#,
        uuid
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Hosts with one of these network cards: their agent said so, or a router has
/// the host's address on that card now. A host whose agent gave another UUID
/// than `uuid` is another machine.
pub async fn hosts_by_mac(
    conn: &mut PgConnection,
    macs: &[String],
    uuid: Option<Uuid>,
) -> Result<Vec<i64>, StoreError> {
    Ok(sqlx::query_scalar!(
        r#"WITH found AS (
               SELECT host_id AS id FROM agents
               WHERE macs && $1::TEXT[]::MACADDR[] AND host_id IS NOT NULL
               UNION
               SELECT h.id FROM arp_stays a JOIN hosts h ON host(h.address) = host(a.address)
               WHERE a.mac = ANY($1::TEXT[]::MACADDR[]) AND a.until IS NULL)
           SELECT id AS "id!" FROM found f
           WHERE $2::UUID IS NULL OR NOT EXISTS (
               SELECT 1 FROM agents a
               WHERE a.host_id = f.id AND a.machine_uuid IS NOT NULL AND a.machine_uuid <> $2)
           LIMIT 2"#,
        macs,
        uuid
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// A host that a machine may be, going by what people wrote down.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Alike {
    pub id: i64,
    pub same_name: bool,
    pub same_address: bool,
}

/// Hosts with this name or address. Names count up to their first dot, and
/// `Files 01` is `files-01`; one that is the same to the letter comes first.
/// By its address alone no host is found whose own agent is trusted: that is
/// another machine, such as one at another site.
pub async fn hosts_alike(
    conn: &mut PgConnection,
    name: &str,
    address: Option<IpAddr>,
) -> Result<Vec<Alike>, StoreError> {
    Ok(sqlx::query_as!(
        Alike,
        r#"WITH plain AS (
               SELECT h.id, lower(h.name) = lower($1) AS whole,
                      trim('-' FROM regexp_replace(lower(split_part($1, '.', 1)), '[^[:alnum:]]+', '-', 'g')) AS said,
                      trim('-' FROM regexp_replace(lower(split_part(h.name, '.', 1)), '[^[:alnum:]]+', '-', 'g')) AS name,
                      split_part(h.dns_name, '.', 1) AS dns,
                      COALESCE(host(h.address) = host($2::INET) OR $2::INET = ANY(h.addresses), false) AS placed
               FROM hosts h),
           alike AS (
               SELECT id, whole, placed,
                      whole OR (said <> '' AND (name = said OR COALESCE(dns = said, false))) AS named
               FROM plain)
           SELECT id, named AS "same_name!", placed AS "same_address!"
           FROM alike a
           WHERE named OR (placed AND NOT EXISTS (
               SELECT 1 FROM agents g WHERE g.host_id = a.id AND g.state = 'trusted'))
           ORDER BY whole DESC, id"#,
        name,
        address.map(IpNet::from) as Option<IpNet>
    )
    .fetch_all(&mut *conn)
    .await?)
}

// ---------------------------------------------------------------------------
// Runs

/// One start of an agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Run {
    pub run: i64,
    pub last_number: i64,
    pub last_wait: i64,
    /// Its own clock at its first message.
    pub began: i64,
}

/// The starts of an agent that are remembered, newest first.
pub async fn runs(conn: &mut PgConnection, agent: i64) -> Result<Vec<Run>, StoreError> {
    Ok(sqlx::query_as!(
        Run,
        "SELECT run, last_number, last_wait, began FROM agent_runs WHERE agent_id = $1 ORDER BY id DESC",
        agent
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Where an agent spoke from lately, newest first, each address once.
pub async fn addresses(conn: &mut PgConnection, agent: i64) -> Result<Vec<String>, StoreError> {
    Ok(sqlx::query_scalar!(
        r#"SELECT host(address) AS "address!" FROM agent_runs
           WHERE agent_id = $1 AND address IS NOT NULL
           GROUP BY address ORDER BY max(last_seen_at) DESC LIMIT 5"#,
        agent
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Writes down a message: its run (a new one, or one we know) and number.
pub async fn heard(
    conn: &mut PgConnection,
    agent: i64,
    run: &Run,
    address: Option<IpAddr>,
) -> Result<(), StoreError> {
    let address = address.map(IpNet::from);
    let new = sqlx::query_scalar!(
        r#"INSERT INTO agent_runs AS r (agent_id, run, last_number, last_wait, began, address)
           VALUES ($1, $2, $3, $4, $5, $6)
           ON CONFLICT (agent_id, run) DO UPDATE
               SET last_number = excluded.last_number, last_wait = excluded.last_wait,
                   address = excluded.address, last_seen_at = now()
           RETURNING (first_seen_at = last_seen_at) AS "new!""#,
        agent,
        run.run,
        run.last_number,
        run.last_wait,
        run.began,
        address as Option<IpNet>
    )
    .fetch_one(&mut *conn)
    .await?;
    if new {
        sqlx::query!(
            "DELETE FROM agent_runs WHERE agent_id = $1 AND id NOT IN
                (SELECT id FROM agent_runs WHERE agent_id = $1 ORDER BY id DESC LIMIT $2)",
            agent,
            RUNS_KEPT
        )
        .execute(&mut *conn)
        .await?;
    }
    sqlx::query!(
        "UPDATE agents SET last_seen_at = now(), address = $2 WHERE id = $1",
        agent,
        address as Option<IpNet>
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Forgets agents that waited and were not heard of for a week, and tokens
/// that ended 30 days ago.
pub async fn purge(conn: &mut PgConnection) -> Result<(), StoreError> {
    sqlx::query!("DELETE FROM agents WHERE state = 'waiting' AND last_seen_at < now() - interval '7 days'")
        .execute(&mut *conn)
        .await?;
    sqlx::query!("DELETE FROM agent_tokens WHERE least(expires_at, revoked_at) < now() - interval '30 days'")
        .execute(&mut *conn)
        .await?;
    Ok(())
}
