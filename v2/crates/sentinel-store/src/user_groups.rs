//! User groups (migration 0034): the people alerts go to together.
//! Developer notes: `v2/docs/dev/time-periods-and-groups.md`.

use sqlx::PgConnection;

use crate::StoreError;

/// Unique index on names (any case).
pub const NAME_TAKEN: &str = "user_groups_name";

/// A user group.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserGroup {
    /// Id.
    pub id: i64,
    /// Name.
    pub name: String,
    /// What it is for.
    pub description: String,
}

/// Someone in a group.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Member {
    /// The group.
    pub group_id: i64,
    /// The person.
    pub user_id: i64,
    /// Their name.
    pub name: String,
    /// Their account is turned off.
    pub disabled: bool,
}

/// Every group, by name.
pub async fn list(conn: &mut PgConnection) -> Result<Vec<UserGroup>, StoreError> {
    Ok(sqlx::query_as!(
        UserGroup,
        "SELECT id, name, description FROM user_groups ORDER BY lower(name)"
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Everyone in a group, by name.
pub async fn members(conn: &mut PgConnection) -> Result<Vec<Member>, StoreError> {
    Ok(sqlx::query_as!(
        Member,
        r#"SELECT m.group_id, m.user_id, u.disabled,
                  coalesce(nullif(u.display_name, ''), u.username) AS "name!"
           FROM user_group_members m JOIN users u ON u.id = m.user_id
           ORDER BY lower(coalesce(nullif(u.display_name, ''), u.username)), u.id"#
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Makes a group; returns its id.
pub async fn insert(conn: &mut PgConnection, name: &str, description: &str) -> Result<i64, StoreError> {
    Ok(sqlx::query_scalar!(
        "INSERT INTO user_groups (name, description) VALUES ($1, $2) RETURNING id",
        name,
        description
    )
    .fetch_one(&mut *conn)
    .await?)
}

/// Renames or describes one.
pub async fn update(
    conn: &mut PgConnection,
    id: i64,
    name: &str,
    description: &str,
) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE user_groups SET name = $2, description = $3, updated_at = now() WHERE id = $1",
        id,
        name,
        description
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Puts exactly these people in a group; returns how many of them exist.
pub async fn set_members(conn: &mut PgConnection, id: i64, users: &[i64]) -> Result<usize, StoreError> {
    // Who stays is left alone: the row says who put them there.
    sqlx::query!(
        "DELETE FROM user_group_members WHERE group_id = $1 AND user_id <> ALL($2)",
        id,
        users
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!(
        "INSERT INTO user_group_members (group_id, user_id) SELECT $1, id FROM users WHERE id = ANY($2)
         ON CONFLICT DO NOTHING",
        id,
        users
    )
    .execute(&mut *conn)
    .await?;
    let n = sqlx::query_scalar!(
        r#"SELECT count(*) AS "n!" FROM user_group_members WHERE group_id = $1"#,
        id
    )
    .fetch_one(&mut *conn)
    .await?;
    Ok(usize::try_from(n).unwrap_or(usize::MAX))
}

/// Deletes one. Fails with a foreign key violation while something uses it.
pub async fn delete(conn: &mut PgConnection, id: i64) -> Result<(), StoreError> {
    sqlx::query!("DELETE FROM user_groups WHERE id = $1", id)
        .execute(&mut *conn)
        .await?;
    Ok(())
}
