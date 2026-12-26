//! Hosts, their paused periods and settings overridden on a host
//! (migration 0009). Input is checked by the server crate. Developer
//! notes: `v2/docs/dev/hosts.md`.

use ipnet::IpNet;
use serde_json::Value;
use sqlx::PgConnection;

use crate::StoreError;

/// Unique index on host names (any case).
pub const NAME_TAKEN: &str = "hosts_name";

/// A host. Addresses are host routes (`/32` or `/128`); use `.addr()`.
#[derive(Debug, Clone, PartialEq)]
pub struct Host {
    /// Id.
    pub id: i64,
    /// The folder it lives in.
    pub folder_id: i64,
    /// Name, unique (any case).
    pub name: String,
    /// What it is: `device`, `website`, `domain`, ... (`hosts_kind`).
    pub kind: String,
    /// DNS name (lower case).
    pub dns_name: Option<String>,
    /// Primary address.
    pub address: Option<IpNet>,
    /// More addresses.
    pub addresses: Vec<IpNet>,
    /// `icmp`, `agent`, `tcp` or `none`.
    pub check_mode: String,
    /// Port for `tcp`.
    pub check_port: Option<i32>,
    /// `address` or `dns_name`.
    pub check_target: String,
    /// Notes (Markdown).
    pub notes: String,
    /// Links (`[{"title", "url"}]`).
    pub links: Value,
    /// `enabled`, `disabled` or `paused`.
    pub state: String,
    /// Why it was disabled or paused.
    pub state_note: String,
    /// When the state last changed (RFC 3339, UTC).
    pub state_since: String,
}

/// What can be edited on a host.
#[derive(Debug, Clone, PartialEq)]
pub struct HostFields<'a> {
    /// Name.
    pub name: &'a str,
    /// What it is.
    pub kind: &'a str,
    /// DNS name.
    pub dns_name: Option<&'a str>,
    /// Primary address.
    pub address: Option<IpNet>,
    /// More addresses.
    pub addresses: &'a [IpNet],
    /// Check mode.
    pub check_mode: &'a str,
    /// TCP port.
    pub check_port: Option<i32>,
    /// Check target.
    pub check_target: &'a str,
    /// Notes.
    pub notes: &'a str,
    /// Links.
    pub links: &'a Value,
}

/// Every host, by name.
pub async fn list(conn: &mut PgConnection) -> Result<Vec<Host>, StoreError> {
    let rows = sqlx::query_as!(
        Host,
        r#"SELECT id, folder_id, name, kind, dns_name, address,
                  addresses AS "addresses: Vec<IpNet>", check_mode, check_port, check_target,
                  notes, links, state, state_note,
                  to_char(state_since AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS "state_since!"
           FROM hosts ORDER BY lower(name)"#
    )
    .fetch_all(&mut *conn)
    .await?;
    Ok(rows)
}

/// One host; `lock` takes a row lock until the transaction ends.
pub async fn get(conn: &mut PgConnection, id: i64, lock: bool) -> Result<Option<Host>, StoreError> {
    let row = if lock {
        sqlx::query_as!(
            Host,
            r#"SELECT id, folder_id, name, kind, dns_name, address,
                      addresses AS "addresses: Vec<IpNet>", check_mode, check_port, check_target,
                      notes, links, state, state_note,
                      to_char(state_since AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS "state_since!"
               FROM hosts WHERE id = $1 FOR UPDATE"#,
            id
        )
        .fetch_optional(&mut *conn)
        .await?
    } else {
        sqlx::query_as!(
            Host,
            r#"SELECT id, folder_id, name, kind, dns_name, address,
                      addresses AS "addresses: Vec<IpNet>", check_mode, check_port, check_target,
                      notes, links, state, state_note,
                      to_char(state_since AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS "state_since!"
               FROM hosts WHERE id = $1"#,
            id
        )
        .fetch_optional(&mut *conn)
        .await?
    };
    Ok(row)
}

/// Creates a host in a folder. A taken name fails with a unique
/// violation on [`NAME_TAKEN`].
pub async fn insert(conn: &mut PgConnection, folder_id: i64, f: &HostFields<'_>) -> Result<i64, StoreError> {
    let id = sqlx::query_scalar!(
        "INSERT INTO hosts (folder_id, name, dns_name, address, addresses, check_mode, check_port,
                            check_target, notes, links, kind)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)
         RETURNING id",
        folder_id,
        f.name,
        f.dns_name,
        f.address,
        f.addresses as &[IpNet],
        f.check_mode,
        f.check_port,
        f.check_target,
        f.notes,
        f.links,
        f.kind,
    )
    .fetch_one(&mut *conn)
    .await?;
    Ok(id)
}

/// Updates a host's fields.
pub async fn update(conn: &mut PgConnection, id: i64, f: &HostFields<'_>) -> Result<bool, StoreError> {
    let done = sqlx::query!(
        "UPDATE hosts SET name = $2, dns_name = $3, address = $4, addresses = $5, check_mode = $6,
                check_port = $7, check_target = $8, notes = $9, links = $10, kind = $11, updated_at = now()
         WHERE id = $1",
        id,
        f.name,
        f.dns_name,
        f.address,
        f.addresses as &[IpNet],
        f.check_mode,
        f.check_port,
        f.check_target,
        f.notes,
        f.links,
        f.kind,
    )
    .execute(&mut *conn)
    .await?;
    Ok(done.rows_affected() == 1)
}

/// Moves a host to another folder.
pub async fn set_folder(conn: &mut PgConnection, id: i64, folder_id: i64) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE hosts SET folder_id = $2, updated_at = now() WHERE id = $1",
        id,
        folder_id
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Deletes a host (with its pauses and settings).
/// Its problems stay (migration 0036): open ones close, and they keep its
/// name and folder.
pub async fn delete(conn: &mut PgConnection, id: i64) -> Result<bool, StoreError> {
    let done = sqlx::query!("DELETE FROM hosts WHERE id = $1", id)
        .execute(&mut *conn)
        .await?;
    Ok(done.rows_affected() == 1)
}

/// Sets the state (`enabled`, `disabled`, `paused`) and its note, and
/// keeps the paused periods in step: leaving `paused` ends the open
/// period, entering it starts one.
pub async fn set_state(conn: &mut PgConnection, id: i64, state: &str, note: &str) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE host_pauses SET ended_at = now() WHERE host_id = $1 AND ended_at IS NULL",
        id
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!(
        "UPDATE hosts SET state = $2, state_note = $3, state_since = now(), updated_at = now()
         WHERE id = $1",
        id,
        state,
        note
    )
    .execute(&mut *conn)
    .await?;
    if state == "paused" {
        sqlx::query!(
            "INSERT INTO host_pauses (host_id, note) VALUES ($1, $2)",
            id,
            note
        )
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

/// Changes only the note of the current state (and of the open paused
/// period).
pub async fn set_state_note(conn: &mut PgConnection, id: i64, note: &str) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE hosts SET state_note = $2, updated_at = now() WHERE id = $1",
        id,
        note
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!(
        "UPDATE host_pauses SET note = $2 WHERE host_id = $1 AND ended_at IS NULL",
        id,
        note
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// A paused period.
#[derive(Debug, Clone, PartialEq)]
pub struct Pause {
    /// Start (RFC 3339, UTC).
    pub started_at: String,
    /// End, or `None` while still paused.
    pub ended_at: Option<String>,
    /// Why.
    pub note: String,
}

/// A host's paused periods, newest first.
pub async fn pauses(conn: &mut PgConnection, id: i64) -> Result<Vec<Pause>, StoreError> {
    let rows = sqlx::query_as!(
        Pause,
        r#"SELECT to_char(started_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS "started_at!",
                  to_char(ended_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS ended_at,
                  note
           FROM host_pauses WHERE host_id = $1 ORDER BY started_at DESC, id DESC"#,
        id
    )
    .fetch_all(&mut *conn)
    .await?;
    Ok(rows)
}

/// How many hosts are directly in each folder: `(folder id, hosts)`. Outside
/// services do not count. Empty folders are left out.
pub async fn count_by_folder(conn: &mut PgConnection) -> Result<Vec<(i64, i64)>, StoreError> {
    Ok(sqlx::query!(
        r#"SELECT folder_id, count(*) AS "hosts!" FROM hosts h
               WHERE NOT EXISTS (SELECT 1 FROM outside_services o WHERE o.host_id = h.id) GROUP BY folder_id"#
    )
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .map(|r| (r.folder_id, r.hosts))
    .collect())
}

/// Whether any host lives in this folder.
pub async fn folder_has_hosts(conn: &mut PgConnection, folder_id: i64) -> Result<bool, StoreError> {
    let found = sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM hosts WHERE folder_id = $1) AS "found!""#,
        folder_id
    )
    .fetch_one(&mut *conn)
    .await?;
    Ok(found)
}

/// Settings overridden on a host: (key, value), by key.
pub async fn settings(conn: &mut PgConnection, id: i64) -> Result<Vec<(String, Value)>, StoreError> {
    let rows = sqlx::query!(
        "SELECT key, value FROM host_settings WHERE host_id = $1 ORDER BY key",
        id
    )
    .fetch_all(&mut *conn)
    .await?;
    Ok(rows.into_iter().map(|r| (r.key, r.value)).collect())
}

/// Every setting overridden on any host: `(host id, key, value)`.
pub async fn all_settings(conn: &mut PgConnection) -> Result<Vec<(i64, String, Value)>, StoreError> {
    Ok(
        sqlx::query!("SELECT host_id, key, value FROM host_settings ORDER BY host_id, key")
            .fetch_all(&mut *conn)
            .await?
            .into_iter()
            .map(|r| (r.host_id, r.key, r.value))
            .collect(),
    )
}

/// The value overridden on this host for `key`, if any.
pub async fn setting(conn: &mut PgConnection, id: i64, key: &str) -> Result<Option<Value>, StoreError> {
    let v = sqlx::query_scalar!(
        "SELECT value FROM host_settings WHERE host_id = $1 AND key = $2",
        id,
        key
    )
    .fetch_optional(&mut *conn)
    .await?;
    Ok(v)
}

/// Overrides a setting on a host.
pub async fn set_setting(
    conn: &mut PgConnection,
    id: i64,
    key: &str,
    value: &Value,
) -> Result<(), StoreError> {
    sqlx::query!(
        "INSERT INTO host_settings (host_id, key, value) VALUES ($1, $2, $3)
         ON CONFLICT (host_id, key) DO UPDATE SET value = $3, updated_at = now()",
        id,
        key,
        value
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Removes a host override, so the host inherits again.
pub async fn unset_setting(conn: &mut PgConnection, id: i64, key: &str) -> Result<bool, StoreError> {
    let done = sqlx::query!(
        "DELETE FROM host_settings WHERE host_id = $1 AND key = $2",
        id,
        key
    )
    .execute(&mut *conn)
    .await?;
    Ok(done.rows_affected() == 1)
}

/// Copies what a person set on host `from` to host `to` (Clone host):
/// settings overridden on the host, the host's own tags and its own
/// labels. Automatic tags and labels are left to detection and auto-fill.
pub async fn copy_config(conn: &mut PgConnection, from: i64, to: i64) -> Result<(), StoreError> {
    sqlx::query!(
        "INSERT INTO host_settings (host_id, key, value)
         SELECT $2, key, value FROM host_settings WHERE host_id = $1
         ON CONFLICT (host_id, key) DO UPDATE SET value = EXCLUDED.value, updated_at = now()",
        from,
        to
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!(
        "INSERT INTO host_tags (host_id, group_id, choice_id, source)
         SELECT $2, group_id, choice_id, source FROM host_tags WHERE host_id = $1 AND source = 'manual'
         ON CONFLICT (host_id, group_id) DO UPDATE SET choice_id = EXCLUDED.choice_id, source = EXCLUDED.source",
        from,
        to
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!(
        "INSERT INTO host_parents (host_id, parent_id)
         SELECT $2, parent_id FROM host_parents WHERE host_id = $1 ON CONFLICT DO NOTHING",
        from,
        to
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!(
        "INSERT INTO host_labels (host_id, key, value, source)
         SELECT $2, key, value, source FROM host_labels WHERE host_id = $1 AND source = 'manual'
         ON CONFLICT (host_id, key) DO NOTHING",
        from,
        to
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Turns alerts of a host on or off. Returns whether that changed it.
pub async fn set_alerts(conn: &mut PgConnection, id: i64, on: bool) -> Result<bool, StoreError> {
    let done = sqlx::query!(
        "UPDATE hosts SET alerts = $2, updated_at = now() WHERE id = $1 AND alerts <> $2",
        id,
        on
    )
    .execute(&mut *conn)
    .await?;
    Ok(done.rows_affected() == 1)
}
