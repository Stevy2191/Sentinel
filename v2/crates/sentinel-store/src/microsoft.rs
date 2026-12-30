//! Sign in with Microsoft (migration 0040): the Entra groups that give
//! access, and the accounts that come from there. Developer notes:
//! `v2/docs/dev/microsoft-sign-in.md`.

use serde::Serialize;
use sqlx::PgConnection;

use crate::StoreError;
use crate::roles::{ADMIN, UserAccess};

/// The unique constraint on `object_id`.
pub const GROUP_TAKEN: &str = "microsoft_groups_object_id_key";

/// A group in Entra and what its members get.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Group {
    /// Id.
    pub id: i64,
    /// Its object id in Entra (lowercase), or that of one person.
    pub object_id: String,
    /// What people call it.
    pub name: String,
    /// Roles its members get.
    pub roles: Vec<i64>,
    /// Folders and sites they are limited to; empty: everywhere.
    pub scope: Vec<i64>,
}

/// Every group, by name.
pub async fn groups(conn: &mut PgConnection) -> Result<Vec<Group>, StoreError> {
    Ok(sqlx::query_as!(
        Group,
        r#"SELECT g.id, g.object_id, g.name,
                  coalesce((SELECT array_agg(r.role_id ORDER BY r.role_id) FROM microsoft_group_roles r
                            WHERE r.group_id = g.id), '{}') AS "roles!",
                  coalesce((SELECT array_agg(f.folder_id ORDER BY f.folder_id) FROM microsoft_group_folders f
                            WHERE f.group_id = g.id), '{}') AS "scope!"
           FROM microsoft_groups g ORDER BY lower(g.name), g.id"#
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Adds a group. One with the same object id fails with a unique violation
/// on [`GROUP_TAKEN`].
pub async fn insert_group(
    conn: &mut PgConnection,
    object_id: &str,
    name: &str,
    roles: &[i64],
    scope: &[i64],
) -> Result<i64, StoreError> {
    let id = sqlx::query_scalar!(
        "INSERT INTO microsoft_groups (object_id, name) VALUES ($1, $2) RETURNING id",
        object_id,
        name
    )
    .fetch_one(&mut *conn)
    .await?;
    give(conn, id, roles, scope).await?;
    Ok(id)
}

/// Changes a group.
pub async fn update_group(conn: &mut PgConnection, g: &Group) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE microsoft_groups SET object_id = $2, name = $3 WHERE id = $1",
        g.id,
        g.object_id,
        g.name
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!("DELETE FROM microsoft_group_roles WHERE group_id = $1", g.id)
        .execute(&mut *conn)
        .await?;
    sqlx::query!("DELETE FROM microsoft_group_folders WHERE group_id = $1", g.id)
        .execute(&mut *conn)
        .await?;
    give(conn, g.id, &g.roles, &g.scope).await
}

async fn give(conn: &mut PgConnection, id: i64, roles: &[i64], scope: &[i64]) -> Result<(), StoreError> {
    sqlx::query!(
        "INSERT INTO microsoft_group_roles (group_id, role_id) SELECT $1, unnest($2::BIGINT[])",
        id,
        roles
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!(
        "INSERT INTO microsoft_group_folders (group_id, folder_id) SELECT $1, unnest($2::BIGINT[])",
        id,
        scope
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Deletes a group.
pub async fn delete_group(conn: &mut PgConnection, id: i64) -> Result<(), StoreError> {
    sqlx::query!("DELETE FROM microsoft_groups WHERE id = $1", id)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// Lets one change of groups or memberships through at a time, so that a
/// sign-in never gives what a group no longer gives.
pub async fn lock(conn: &mut PgConnection) -> Result<(), StoreError> {
    sqlx::query!("LOCK TABLE microsoft_groups IN SHARE ROW EXCLUSIVE MODE")
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// The accounts that were in a group at their last sign-in.
pub async fn members(conn: &mut PgConnection, group: i64) -> Result<Vec<i64>, StoreError> {
    Ok(sqlx::query_scalar!(
        "SELECT user_id FROM microsoft_group_members WHERE group_id = $1 ORDER BY user_id",
        group
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Records the groups an account is in now.
pub async fn set_memberships(conn: &mut PgConnection, user: i64, groups: &[i64]) -> Result<(), StoreError> {
    sqlx::query!("DELETE FROM microsoft_group_members WHERE user_id = $1", user)
        .execute(&mut *conn)
        .await?;
    sqlx::query!(
        "INSERT INTO microsoft_group_members (group_id, user_id) SELECT unnest($2::BIGINT[]), $1",
        user,
        groups
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// The groups an account was in at its last sign-in.
pub async fn memberships(conn: &mut PgConnection, user: i64) -> Result<Vec<i64>, StoreError> {
    Ok(sqlx::query_scalar!(
        "SELECT group_id FROM microsoft_group_members WHERE user_id = $1 ORDER BY group_id",
        user
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// What groups give together: the roles of all of them, in the sites of
/// all of them. A group without sites, or the Administrator role, means
/// everywhere.
pub fn together<'a>(groups: impl Iterator<Item = &'a Group> + Clone) -> (Vec<i64>, Vec<i64>) {
    let mut roles: Vec<i64> = groups.clone().flat_map(|g| g.roles.iter().copied()).collect();
    roles.sort_unstable();
    roles.dedup();
    if roles.contains(&ADMIN) || groups.clone().any(|g| g.scope.is_empty()) {
        return (roles, Vec::new());
    }
    let mut scope: Vec<i64> = groups.flat_map(|g| g.scope.iter().copied()).collect();
    scope.sort_unstable();
    scope.dedup();
    (roles, scope)
}

/// Whether an account has exactly these roles and sites.
pub fn has(access: &UserAccess, roles: &[i64], scope: &[i64]) -> bool {
    access.role_ids() == roles && access.scope == scope
}

/// The account with this id in Entra, locked until the transaction ends.
pub async fn find_user(conn: &mut PgConnection, external_id: &str) -> Result<Option<i64>, StoreError> {
    Ok(sqlx::query_scalar!(
        "SELECT id FROM users WHERE source = 'entra' AND external_id = $1 FOR UPDATE",
        external_id
    )
    .fetch_optional(&mut *conn)
    .await?)
}

/// Remembers who an account is in Active Directory, and only this account.
pub async fn set_sid(conn: &mut PgConnection, user: i64, sid: Option<&str>) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE users SET directory_sid = NULL WHERE source = 'entra' AND directory_sid = $1 AND id <> $2",
        sid,
        user
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!(
        "UPDATE users SET directory_sid = $1 WHERE source = 'entra' AND id = $2 AND directory_sid IS DISTINCT FROM $1",
        sid,
        user
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Makes an account for someone from Entra. A name that is taken fails with
/// a unique violation on [`crate::users::USERNAME_TAKEN`].
pub async fn insert_user(
    conn: &mut PgConnection,
    external_id: &str,
    username: &str,
    display_name: &str,
) -> Result<i64, StoreError> {
    Ok(sqlx::query_scalar!(
        "INSERT INTO users (username, display_name, source, external_id)
         VALUES ($1, $2, 'entra', $3) RETURNING id",
        username,
        display_name,
        external_id
    )
    .fetch_one(&mut *conn)
    .await?)
}

/// Takes over the name and email Entra has. An email that another account
/// has is left out.
pub async fn refresh_user(
    conn: &mut PgConnection,
    user: i64,
    display_name: &str,
    email: Option<&str>,
) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE users SET display_name = $2, updated_at = now(),
                          email = (SELECT $3::text WHERE NOT EXISTS (
                              SELECT 1 FROM users o WHERE lower(o.email) = lower($3) AND o.id <> $1))
         WHERE id = $1 AND (display_name, email) IS DISTINCT FROM ($2, $3)",
        user,
        display_name,
        email
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}
