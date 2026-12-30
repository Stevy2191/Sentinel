//! What people ran with the network tools, and what came of it (migration
//! 0150, 0172). Developer notes: `v2/docs/dev/network-tools.md`.

use serde_json::Value;
use sqlx::PgConnection;

use crate::StoreError;

/// A run that starts.
#[derive(Debug, Clone)]
pub struct NewRun<'a> {
    /// `ping`, `mtr`, `traceroute`, `dns`, `ports` or `certificate`.
    pub tool: &'a str,
    /// Who started it.
    pub user_id: Option<i64>,
    /// Their name.
    pub user_name: &'a str,
    /// As it was typed.
    pub target: &'a str,
    /// The address that is asked, if there is one.
    pub address: Option<std::net::IpAddr>,
    /// The host it belongs to.
    pub host_id: Option<i64>,
    /// How it runs.
    pub options: &'a Value,
    /// The device that asks, instead of the server.
    pub from: Option<FromDevice<'a>>,
}

/// A device that asks.
#[derive(Debug, Clone, Copy)]
pub struct FromDevice<'a> {
    /// Its host.
    pub host_id: i64,
    /// The name of that.
    pub name: &'a str,
    /// Which of its addresses it asks from; `None` when it chooses.
    pub address: Option<std::net::Ipv4Addr>,
    /// The person signs in with a credential of their own.
    pub own: bool,
}

/// A run.
#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    /// Id.
    pub id: i64,
    /// Which tool.
    pub tool: String,
    /// `running`, `done`, `stopped`, `failed` or `interrupted`.
    pub status: String,
    /// Who started it; `None` once the account is deleted.
    pub user_id: Option<i64>,
    /// Their name.
    pub user_name: String,
    /// `server` or `device`.
    pub ran_from: String,
    /// The host of that device, while there is one.
    pub from_host_id: Option<i64>,
    /// Its name.
    pub from_name: Option<String>,
    /// Which of its addresses it asked from; `None` when it chose.
    pub from_address: Option<String>,
    /// The person signed in there with a credential of their own.
    pub own_sign_in: bool,
    /// As it was typed.
    pub target: String,
    /// The address that was asked.
    pub address: Option<String>,
    /// The host it belongs to.
    pub host_id: Option<i64>,
    /// How it ran.
    pub options: Value,
    /// What came of it in a few words.
    pub summary: String,
    /// Why it failed.
    pub error: Option<String>,
    /// Unix seconds.
    pub started_at: i64,
    /// Unix seconds.
    pub finished_at: Option<i64>,
}

/// A host that a target means.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Meant {
    /// Id.
    pub id: i64,
    /// Name.
    pub name: String,
    /// Folder.
    pub folder_id: i64,
    /// Its address.
    pub address: Option<String>,
    /// Its DNS name.
    pub dns_name: Option<String>,
}

/// Hosts with one of these names, DNS names or addresses, all in small
/// letters.
pub async fn hosts_called(conn: &mut PgConnection, texts: &[String]) -> Result<Vec<Meant>, StoreError> {
    Ok(sqlx::query_as!(
        Meant,
        r#"SELECT id, name, folder_id, host(address) AS address, dns_name FROM hosts
           WHERE lower(name) = ANY($1) OR dns_name = ANY($1) OR host(address) = ANY($1)
              OR EXISTS (SELECT 1 FROM unnest(addresses) a WHERE host(a) = ANY($1))
           ORDER BY id"#,
        texts
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Writes down a run that starts; returns its id.
pub async fn insert(conn: &mut PgConnection, run: &NewRun<'_>) -> Result<i64, StoreError> {
    Ok(sqlx::query_scalar!(
        "INSERT INTO tool_runs (tool, user_id, user_name, target, address, host_id, options,
                                ran_from, from_host_id, from_name, from_address, own_sign_in)
         VALUES ($1, $2, $3, $4, $5::TEXT::INET, $6, $7,
                 CASE WHEN $9::TEXT IS NULL THEN 'server' ELSE 'device' END, $8, $9, $10::TEXT::INET, $11) RETURNING id",
        run.tool,
        run.user_id,
        run.user_name,
        run.target,
        run.address.map(|a| a.to_string()) as _,
        run.host_id,
        run.options,
        run.from.map(|f| f.host_id),
        run.from.map(|f| f.name) as _,
        run.from.and_then(|f| f.address).map(|a| a.to_string()) as _,
        run.from.is_some_and(|f| f.own)
    )
    .fetch_one(&mut *conn)
    .await?)
}

/// Ends a run.
pub async fn finish(
    conn: &mut PgConnection,
    id: i64,
    status: &str,
    found: &Value,
    summary: &str,
    error: Option<&str>,
) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE tool_runs SET status = $2, found = $3, summary = $4, error = $5, finished_at = now()
         WHERE id = $1 AND status = 'running'",
        id,
        status,
        found,
        summary,
        error
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Ends those that ran when Sentinel stopped. For the start of the server.
pub async fn interrupted(conn: &mut PgConnection) -> Result<u64, StoreError> {
    let done = sqlx::query!(
        "UPDATE tool_runs SET status = 'interrupted', finished_at = now() WHERE status = 'running'"
    )
    .execute(&mut *conn)
    .await?;
    Ok(done.rows_affected())
}

/// Which runs to list.
#[derive(Debug, Clone, Copy, Default)]
pub struct Which<'a> {
    /// Only those of this person.
    pub user_id: Option<i64>,
    /// Only this tool.
    pub tool: Option<&'a str>,
    /// Only with this in the target, the address or the name of the person.
    pub text: Option<&'a str>,
    /// Only those before this one.
    pub before: Option<i64>,
}

/// Runs, the newest first.
pub async fn list(conn: &mut PgConnection, which: Which<'_>, limit: i64) -> Result<Vec<Run>, StoreError> {
    Ok(sqlx::query_as!(
        Run,
        r#"SELECT id, tool, status, user_id, user_name, ran_from, from_host_id, from_name,
                  host(from_address) AS from_address, own_sign_in, target, host(address) AS address, host_id,
                  options, summary, error, extract(epoch FROM started_at)::BIGINT AS "started_at!",
                  extract(epoch FROM finished_at)::BIGINT AS finished_at
           FROM tool_runs
           WHERE ($1::BIGINT IS NULL OR user_id = $1) AND ($2::TEXT IS NULL OR tool = $2)
             AND ($3::TEXT IS NULL OR strpos(lower(target), lower($3)) > 0
                  OR strpos(coalesce(host(address), ''), $3) > 0 OR strpos(lower(user_name), lower($3)) > 0
                  OR strpos(lower(coalesce(from_name, '')), lower($3)) > 0)
             AND ($4::BIGINT IS NULL OR id < $4)
           ORDER BY id DESC LIMIT $5"#,
        which.user_id,
        which.tool,
        which.text,
        which.before,
        limit
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// One run, and what it found.
pub async fn get(conn: &mut PgConnection, id: i64) -> Result<Option<(Run, Option<Value>)>, StoreError> {
    let Some(run) = sqlx::query_as!(
        Run,
        r#"SELECT id, tool, status, user_id, user_name, ran_from, from_host_id, from_name,
                  host(from_address) AS from_address, own_sign_in, target, host(address) AS address, host_id,
                  options, summary, error, extract(epoch FROM started_at)::BIGINT AS "started_at!",
                  extract(epoch FROM finished_at)::BIGINT AS finished_at
           FROM tool_runs WHERE id = $1"#,
        id
    )
    .fetch_optional(&mut *conn)
    .await?
    else {
        return Ok(None);
    };
    let found = sqlx::query_scalar!("SELECT found FROM tool_runs WHERE id = $1", id)
        .fetch_optional(&mut *conn)
        .await?
        .flatten();
    Ok(Some((run, found)))
}

/// Deletes runs of more than 90 days ago.
pub async fn purge(conn: &mut PgConnection) -> Result<u64, StoreError> {
    let done = sqlx::query!("DELETE FROM tool_runs WHERE started_at < now() - INTERVAL '90 days'")
        .execute(&mut *conn)
        .await?;
    Ok(done.rows_affected())
}
