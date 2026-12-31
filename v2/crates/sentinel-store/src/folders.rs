//! Folders, sites and settings set on folders (migration 0008). Tree
//! rules (no cycles, no site inside a site, what a deleted folder takes along)
//! are checked by the server crate while holding [`lock_tree`]. Developer
//! notes: `v2/docs/dev/folders.md`.

use ipnet::IpNet;
use serde_json::Value;
use sqlx::PgConnection;

use crate::StoreError;

/// The root folder, "All hosts".
pub const ROOT: i64 = 1;

/// Unique index on sibling names (any case).
pub const SIBLING_NAME_TAKEN: &str = "folders_sibling_name";

/// A folder (a site when `is_site`).
#[derive(Debug, Clone, PartialEq)]
pub struct Folder {
    /// Id (1 is the root).
    pub id: i64,
    /// Parent; `None` only for the root.
    pub parent_id: Option<i64>,
    /// Name, unique among its siblings.
    pub name: String,
    /// Notes (Markdown).
    pub notes: String,
    /// This folder is a site.
    pub is_site: bool,
    /// Site postal address.
    pub address: Option<String>,
    /// Site latitude.
    pub latitude: Option<f64>,
    /// Site longitude.
    pub longitude: Option<f64>,
    /// Site networks.
    pub networks: Vec<IpNet>,
}

/// What a folder holds that can be edited.
#[derive(Debug, Clone, PartialEq)]
pub struct FolderFields<'a> {
    /// Name.
    pub name: &'a str,
    /// Notes.
    pub notes: &'a str,
    /// Site flag.
    pub is_site: bool,
    /// Site address.
    pub address: Option<&'a str>,
    /// Site position (latitude, longitude).
    pub position: Option<(f64, f64)>,
    /// Site networks.
    pub networks: &'a [IpNet],
}

/// A setting set on a folder.
#[derive(Debug, Clone, PartialEq)]
pub struct FolderSetting {
    /// The folder.
    pub folder_id: i64,
    /// Its name.
    pub folder_name: String,
    /// Steps up from the folder asked about (0 = that folder).
    pub depth: i32,
    /// Setting key.
    pub key: String,
    /// Value.
    pub value: Value,
}

/// Serializes tree changes (create, move, delete, site flag) until the
/// transaction ends, so concurrent moves cannot make a cycle.
pub async fn lock_tree(conn: &mut PgConnection) -> Result<(), StoreError> {
    sqlx::query!("SELECT pg_advisory_xact_lock(hashtext('sentinel.folders'))")
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// Every folder, ordered by id.
pub async fn list(conn: &mut PgConnection) -> Result<Vec<Folder>, StoreError> {
    let rows = sqlx::query_as!(
        Folder,
        r#"SELECT id, parent_id, name, notes, is_site, address, latitude, longitude,
                  networks AS "networks: Vec<IpNet>"
           FROM folders ORDER BY id"#
    )
    .fetch_all(&mut *conn)
    .await?;
    Ok(rows)
}

/// One folder.
pub async fn get(conn: &mut PgConnection, id: i64) -> Result<Option<Folder>, StoreError> {
    let row = sqlx::query_as!(
        Folder,
        r#"SELECT id, parent_id, name, notes, is_site, address, latitude, longitude,
                  networks AS "networks: Vec<IpNet>"
           FROM folders WHERE id = $1"#,
        id
    )
    .fetch_optional(&mut *conn)
    .await?;
    Ok(row)
}

/// The folder and its ancestors, nearest first (the folder, its parent,
/// ..., the root).
pub async fn chain(conn: &mut PgConnection, id: i64) -> Result<Vec<Folder>, StoreError> {
    let rows = sqlx::query_as!(
        Folder,
        r#"WITH RECURSIVE up AS (
               SELECT f.*, 0 AS depth FROM folders f WHERE f.id = $1
               UNION ALL
               SELECT p.*, up.depth + 1 FROM folders p JOIN up ON p.id = up.parent_id
           )
           SELECT id AS "id!", parent_id, name AS "name!", notes AS "notes!",
                  is_site AS "is_site!", address, latitude, longitude,
                  networks AS "networks!: Vec<IpNet>"
           FROM up ORDER BY depth"#,
        id
    )
    .fetch_all(&mut *conn)
    .await?;
    Ok(rows)
}

/// Whether `id`'s subtree (the folder itself excluded) contains a site.
pub async fn subtree_has_site(conn: &mut PgConnection, id: i64) -> Result<bool, StoreError> {
    let found = sqlx::query_scalar!(
        r#"WITH RECURSIVE down AS (
               SELECT id, is_site FROM folders WHERE parent_id = $1
               UNION ALL
               SELECT f.id, f.is_site FROM folders f JOIN down ON f.parent_id = down.id
           )
           SELECT EXISTS (SELECT 1 FROM down WHERE is_site) AS "found!""#,
        id
    )
    .fetch_one(&mut *conn)
    .await?;
    Ok(found)
}

/// Creates a folder. A name taken among the siblings fails with a unique
/// violation on [`SIBLING_NAME_TAKEN`].
pub async fn insert(
    conn: &mut PgConnection,
    parent_id: i64,
    f: &FolderFields<'_>,
) -> Result<i64, StoreError> {
    let id = sqlx::query_scalar!(
        "INSERT INTO folders (parent_id, name, notes, is_site, address, latitude, longitude, networks)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
         RETURNING id",
        parent_id,
        f.name,
        f.notes,
        f.is_site,
        f.address,
        f.position.map(|p| p.0),
        f.position.map(|p| p.1),
        f.networks as &[IpNet],
    )
    .fetch_one(&mut *conn)
    .await?;
    Ok(id)
}

/// Updates a folder's fields.
pub async fn update(conn: &mut PgConnection, id: i64, f: &FolderFields<'_>) -> Result<bool, StoreError> {
    let done = sqlx::query!(
        "UPDATE folders SET name = $2, notes = $3, is_site = $4, address = $5, latitude = $6,
                longitude = $7, networks = $8, updated_at = now()
         WHERE id = $1",
        id,
        f.name,
        f.notes,
        f.is_site,
        f.address,
        f.position.map(|p| p.0),
        f.position.map(|p| p.1),
        f.networks as &[IpNet],
    )
    .execute(&mut *conn)
    .await?;
    Ok(done.rows_affected() == 1)
}

/// Gives a folder a new parent.
pub async fn set_parent(conn: &mut PgConnection, id: i64, parent_id: i64) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE folders SET parent_id = $2, updated_at = now() WHERE id = $1",
        id,
        parent_id
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Deletes a folder (and the settings set on it).
pub async fn delete(conn: &mut PgConnection, id: i64) -> Result<bool, StoreError> {
    let done = sqlx::query!("DELETE FROM folders WHERE id = $1", id)
        .execute(&mut *conn)
        .await?;
    Ok(done.rows_affected() == 1)
}

/// What is deleted, or loses its folder, along with some folders: names.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Along {
    /// Circuits, which are deleted.
    pub circuits: Vec<String>,
    /// Install tokens of the agent that still work, which are deleted.
    pub install_tokens: Vec<String>,
    /// Scans and rules of Discovery that put devices there.
    pub discovery: Vec<String>,
}

/// What goes along with these folders.
pub async fn along(conn: &mut PgConnection, ids: &[i64]) -> Result<Along, StoreError> {
    let r = sqlx::query!(
        r#"SELECT
             ARRAY(SELECT name FROM circuits WHERE folder_id = ANY($1) ORDER BY lower(name), id)
                 AS "circuits!",
             ARRAY(SELECT name FROM agent_tokens
                   WHERE folder_id = ANY($1) AND revoked_at IS NULL AND expires_at > now()
                     AND uses < max_uses ORDER BY lower(name), id) AS "install_tokens!",
             ARRAY(SELECT name FROM scans WHERE folder_id = ANY($1)
                   UNION SELECT name FROM auto_add_rules WHERE folder_id = ANY($1)
                   ORDER BY name) AS "discovery!""#,
        ids
    )
    .fetch_one(&mut *conn)
    .await?;
    Ok(Along {
        circuits: r.circuits,
        install_tokens: r.install_tokens,
        discovery: r.discovery,
    })
}

/// Settings set on the folder and its ancestors, nearest first.
pub async fn chain_settings(conn: &mut PgConnection, id: i64) -> Result<Vec<FolderSetting>, StoreError> {
    let rows = sqlx::query_as!(
        FolderSetting,
        r#"WITH RECURSIVE up AS (
               SELECT f.id, f.parent_id, f.name, 0 AS depth FROM folders f WHERE f.id = $1
               UNION ALL
               SELECT p.id, p.parent_id, p.name, up.depth + 1
               FROM folders p JOIN up ON p.id = up.parent_id
           )
           SELECT up.id AS "folder_id!", up.name AS "folder_name!", up.depth AS "depth!",
                  s.key, s.value
           FROM up JOIN folder_settings s ON s.folder_id = up.id
           ORDER BY up.depth, s.key"#,
        id
    )
    .fetch_all(&mut *conn)
    .await?;
    Ok(rows)
}

/// Every setting set on any folder: `(folder id, key, value)`.
pub async fn all_settings(conn: &mut PgConnection) -> Result<Vec<(i64, String, Value)>, StoreError> {
    Ok(
        sqlx::query!("SELECT folder_id, key, value FROM folder_settings ORDER BY folder_id, key")
            .fetch_all(&mut *conn)
            .await?
            .into_iter()
            .map(|r| (r.folder_id, r.key, r.value))
            .collect(),
    )
}

/// The value set on this folder for `key`, if any.
pub async fn setting(conn: &mut PgConnection, id: i64, key: &str) -> Result<Option<Value>, StoreError> {
    let v = sqlx::query_scalar!(
        "SELECT value FROM folder_settings WHERE folder_id = $1 AND key = $2",
        id,
        key
    )
    .fetch_optional(&mut *conn)
    .await?;
    Ok(v)
}

/// Sets a value on a folder.
pub async fn set_setting(
    conn: &mut PgConnection,
    id: i64,
    key: &str,
    value: &Value,
) -> Result<(), StoreError> {
    sqlx::query!(
        "INSERT INTO folder_settings (folder_id, key, value) VALUES ($1, $2, $3)
         ON CONFLICT (folder_id, key) DO UPDATE SET value = $3, updated_at = now()",
        id,
        key,
        value
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Removes a value from a folder, so it inherits again.
pub async fn unset_setting(conn: &mut PgConnection, id: i64, key: &str) -> Result<bool, StoreError> {
    let done = sqlx::query!(
        "DELETE FROM folder_settings WHERE folder_id = $1 AND key = $2",
        id,
        key
    )
    .execute(&mut *conn)
    .await?;
    Ok(done.rows_affected() == 1)
}

/// The time zone of the top folder: the server's, unless something says
/// otherwise.
pub async fn top_time_zone(conn: &mut PgConnection) -> Result<String, StoreError> {
    Ok(sqlx::query_scalar!(
        r#"SELECT coalesce((SELECT value #>> '{}' FROM folder_settings
                            WHERE folder_id = 1 AND key = 'time_zone'), 'UTC') AS "zone!""#
    )
    .fetch_one(&mut *conn)
    .await?)
}

/// Whether PostgreSQL knows this time zone name (IANA, e.g.
/// `America/Chicago`).
pub async fn is_time_zone(conn: &mut PgConnection, name: &str) -> Result<bool, StoreError> {
    let found = sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM pg_timezone_names WHERE name = $1) AS "found!""#,
        name
    )
    .fetch_one(&mut *conn)
    .await?;
    Ok(found)
}
