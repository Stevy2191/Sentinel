//! Host groups (migration 0015): named sets of hosts by condition or picked
//! by hand. Membership is worked out in the server crate
//! (`crate::host_groups`). Developer notes: `v2/docs/dev/host-groups.md`.

use sqlx::PgConnection;

use crate::StoreError;

/// Unique index on group names (any case).
pub const NAME_TAKEN: &str = "host_groups_name";

/// A host group.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostGroup {
    /// Id.
    pub id: i64,
    /// Name.
    pub name: String,
    /// What it is for.
    pub description: String,
}

/// A condition as stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Condition {
    /// Hosts in this folder (and its subfolders when `subfolders`).
    Folder {
        /// Folder.
        folder_id: i64,
        /// Include subfolders.
        subfolders: bool,
    },
    /// Hosts whose tag in `group_id` resolves to `choice_id` (for Site, the
    /// site folder id).
    Tag {
        /// Tag group.
        group_id: i64,
        /// Choice.
        choice_id: i64,
    },
    /// Hosts with this label (any value when `value` is `None`).
    Label {
        /// Key.
        key: String,
        /// Value.
        value: Option<String>,
    },
}

struct Row {
    group_id: i64,
    kind: String,
    folder_id: Option<i64>,
    subfolders: bool,
    tag_group_id: Option<i64>,
    choice_id: Option<i64>,
    label_key: Option<String>,
    label_value: Option<String>,
}

impl Row {
    fn condition(self) -> Option<(i64, Condition)> {
        let c = match self.kind.as_str() {
            "folder" => Condition::Folder {
                folder_id: self.folder_id?,
                subfolders: self.subfolders,
            },
            "tag" => Condition::Tag {
                group_id: self.tag_group_id?,
                choice_id: self.choice_id?,
            },
            _ => Condition::Label {
                key: self.label_key?,
                value: self.label_value,
            },
        };
        Some((self.group_id, c))
    }
}

/// Every group, by name.
pub async fn list(conn: &mut PgConnection) -> Result<Vec<HostGroup>, StoreError> {
    Ok(sqlx::query_as!(
        HostGroup,
        "SELECT id, name, description FROM host_groups ORDER BY lower(name)"
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Every condition: `(group id, condition)`, in the order given.
pub async fn conditions(conn: &mut PgConnection) -> Result<Vec<(i64, Condition)>, StoreError> {
    Ok(sqlx::query_as!(
        Row,
        "SELECT group_id, kind, folder_id, subfolders, tag_group_id, choice_id, label_key, label_value
         FROM host_group_conditions ORDER BY group_id, id"
    )
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .filter_map(Row::condition)
    .collect())
}

/// Every hand-picked host: `(group id, host id)`.
pub async fn picked(conn: &mut PgConnection) -> Result<Vec<(i64, i64)>, StoreError> {
    Ok(
        sqlx::query!("SELECT group_id, host_id FROM host_group_hosts ORDER BY group_id, host_id")
            .fetch_all(&mut *conn)
            .await?
            .into_iter()
            .map(|r| (r.group_id, r.host_id))
            .collect(),
    )
}

/// Makes a group; returns its id.
pub async fn insert(conn: &mut PgConnection, name: &str, description: &str) -> Result<i64, StoreError> {
    Ok(sqlx::query_scalar!(
        "INSERT INTO host_groups (name, description) VALUES ($1, $2) RETURNING id",
        name,
        description
    )
    .fetch_one(&mut *conn)
    .await?)
}

/// Renames or describes a group.
pub async fn update(
    conn: &mut PgConnection,
    id: i64,
    name: &str,
    description: &str,
) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE host_groups SET name = $2, description = $3, updated_at = now() WHERE id = $1",
        id,
        name,
        description
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Replaces a group's conditions and hand-picked hosts.
pub async fn replace_members(
    conn: &mut PgConnection,
    id: i64,
    conditions: &[Condition],
    hosts: &[i64],
) -> Result<(), StoreError> {
    sqlx::query!("DELETE FROM host_group_conditions WHERE group_id = $1", id)
        .execute(&mut *conn)
        .await?;
    sqlx::query!("DELETE FROM host_group_hosts WHERE group_id = $1", id)
        .execute(&mut *conn)
        .await?;
    for c in conditions {
        let (kind, folder, subfolders, tag_group, choice, key, value) = match c {
            Condition::Folder {
                folder_id,
                subfolders,
            } => ("folder", Some(*folder_id), *subfolders, None, None, None, None),
            Condition::Tag { group_id, choice_id } => {
                ("tag", None, true, Some(*group_id), Some(*choice_id), None, None)
            }
            Condition::Label { key, value } => (
                "label",
                None,
                true,
                None,
                None,
                Some(key.as_str()),
                value.as_deref(),
            ),
        };
        sqlx::query!(
            "INSERT INTO host_group_conditions
                (group_id, kind, folder_id, subfolders, tag_group_id, choice_id, label_key, label_value)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
            id,
            kind,
            folder,
            subfolders,
            tag_group,
            choice,
            key,
            value
        )
        .execute(&mut *conn)
        .await?;
    }
    sqlx::query!(
        "INSERT INTO host_group_hosts (group_id, host_id) SELECT $1, unnest($2::BIGINT[])",
        id,
        hosts
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Deletes a group. False when there was none.
pub async fn delete(conn: &mut PgConnection, id: i64) -> Result<bool, StoreError> {
    Ok(sqlx::query!("DELETE FROM host_groups WHERE id = $1", id)
        .execute(&mut *conn)
        .await?
        .rows_affected()
        == 1)
}

/// Names of the groups that match on this folder (directly, or as a Site
/// choice).
pub async fn using_folder(conn: &mut PgConnection, folder: i64) -> Result<Vec<String>, StoreError> {
    Ok(sqlx::query_scalar!(
        "SELECT DISTINCT g.name FROM host_groups g JOIN host_group_conditions c ON c.group_id = g.id
         JOIN tag_groups t ON t.built_in = 'site'
         WHERE c.folder_id = $1 OR (c.tag_group_id = t.id AND c.choice_id = $1)
         ORDER BY g.name",
        folder
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Names of the groups that match on this tag group (`choice` = `None`) or
/// on one of its choices.
pub async fn using_tag(
    conn: &mut PgConnection,
    group: i64,
    choice: Option<i64>,
) -> Result<Vec<String>, StoreError> {
    Ok(sqlx::query_scalar!(
        "SELECT DISTINCT g.name FROM host_groups g JOIN host_group_conditions c ON c.group_id = g.id
         WHERE c.tag_group_id = $1 AND ($2::BIGINT IS NULL OR c.choice_id = $2) ORDER BY g.name",
        group,
        choice
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Serializes host group changes.
pub async fn lock(conn: &mut PgConnection) -> Result<(), StoreError> {
    sqlx::query!("SELECT pg_advisory_xact_lock(7314)")
        .execute(&mut *conn)
        .await?;
    Ok(())
}
