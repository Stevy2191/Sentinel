//! Roles, users' roles and site scopes (migration 0011). Permission keys
//! and the rules (built-ins are fixed, the last admin stays) are checked
//! by the server crate. Developer notes: `v2/docs/dev/roles.md`.

use sqlx::PgConnection;

use crate::StoreError;

/// The built-in Administrator role.
pub const ADMIN: i64 = 1;
/// The built-in Operator role.
pub const OPERATOR: i64 = 2;
/// The built-in Viewer role (the default for new accounts).
pub const VIEWER: i64 = 3;

/// Unique index on role names (any case).
pub const NAME_TAKEN: &str = "roles_name";

/// A role.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Role {
    /// Id (1 to 3 are built in).
    pub id: i64,
    /// Name.
    pub name: String,
    /// What it is for.
    pub description: String,
    /// `admin`, `operator` or `viewer` for built-in roles.
    pub built_in: Option<String>,
    /// Permission keys.
    pub permissions: Vec<String>,
    /// Accounts that have it.
    pub users: i64,
}

/// Every role, built-ins first.
pub async fn list(conn: &mut PgConnection) -> Result<Vec<Role>, StoreError> {
    let rows = sqlx::query_as!(
        Role,
        r#"SELECT r.id, r.name, r.description, r.built_in, r.permissions,
                  (SELECT count(*) FROM users u WHERE u.role_id = r.id) AS "users!"
           FROM roles r ORDER BY r.built_in IS NULL, r.id"#
    )
    .fetch_all(&mut *conn)
    .await?;
    Ok(rows)
}

/// One role.
pub async fn get(conn: &mut PgConnection, id: i64) -> Result<Option<Role>, StoreError> {
    let row = sqlx::query_as!(
        Role,
        r#"SELECT r.id, r.name, r.description, r.built_in, r.permissions,
                  (SELECT count(*) FROM users u WHERE u.role_id = r.id) AS "users!"
           FROM roles r WHERE r.id = $1"#,
        id
    )
    .fetch_optional(&mut *conn)
    .await?;
    Ok(row)
}

/// Creates a custom role. A taken name fails on [`NAME_TAKEN`].
pub async fn insert(
    conn: &mut PgConnection,
    name: &str,
    description: &str,
    permissions: &[String],
) -> Result<i64, StoreError> {
    let id = sqlx::query_scalar!(
        "INSERT INTO roles (name, description, permissions) VALUES ($1, $2, $3) RETURNING id",
        name,
        description,
        permissions
    )
    .fetch_one(&mut *conn)
    .await?;
    Ok(id)
}

/// Changes a custom role and ends the sessions of everyone who has it,
/// so the change applies at once.
pub async fn update(
    conn: &mut PgConnection,
    id: i64,
    name: &str,
    description: &str,
    permissions: &[String],
) -> Result<bool, StoreError> {
    let done = sqlx::query!(
        "UPDATE roles SET name = $2, description = $3, permissions = $4, updated_at = now()
         WHERE id = $1 AND built_in IS NULL",
        id,
        name,
        description,
        permissions
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!(
        "UPDATE users SET token_version = token_version + 1 WHERE role_id = $1",
        id
    )
    .execute(&mut *conn)
    .await?;
    Ok(done.rows_affected() == 1)
}

/// Deletes a custom role nobody has (and no open invitation gives).
/// Returns false if it is built in, in use or missing.
pub async fn delete(conn: &mut PgConnection, id: i64) -> Result<bool, StoreError> {
    let done = sqlx::query!(
        "DELETE FROM roles WHERE id = $1 AND built_in IS NULL
           AND NOT EXISTS (SELECT 1 FROM users WHERE role_id = $1)
           AND NOT EXISTS (SELECT 1 FROM invitations WHERE role_id = $1 AND accepted_at IS NULL
                           AND revoked_at IS NULL AND expires_at > now())",
        id
    )
    .execute(&mut *conn)
    .await?;
    Ok(done.rows_affected() == 1)
}

/// What a user may do and where.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserAccess {
    /// The role.
    pub role_id: i64,
    /// Its name.
    pub role_name: String,
    /// `admin`, `operator`, `viewer` or `None` (custom).
    pub built_in: Option<String>,
    /// Its permission keys.
    pub permissions: Vec<String>,
    /// Scope roots (empty: everywhere).
    pub scope: Vec<i64>,
}

/// A user's role and scope.
pub async fn user_access(conn: &mut PgConnection, user_id: i64) -> Result<Option<UserAccess>, StoreError> {
    let row = sqlx::query_as!(
        UserAccess,
        r#"SELECT r.id AS role_id, r.name AS role_name, r.built_in, r.permissions,
                  coalesce((SELECT array_agg(s.folder_id ORDER BY s.folder_id) FROM user_scopes s
                            WHERE s.user_id = u.id), '{}') AS "scope!"
           FROM users u JOIN roles r ON r.id = u.role_id WHERE u.id = $1"#,
        user_id
    )
    .fetch_optional(&mut *conn)
    .await?;
    Ok(row)
}

/// The folders `roots` and everything below them.
pub async fn subtree_ids(conn: &mut PgConnection, roots: &[i64]) -> Result<Vec<i64>, StoreError> {
    let ids = sqlx::query_scalar!(
        r#"WITH RECURSIVE down AS (
               SELECT id FROM folders WHERE id = ANY($1)
               UNION
               SELECT f.id FROM folders f JOIN down ON f.parent_id = down.id
           )
           SELECT id AS "id!" FROM down"#,
        roots
    )
    .fetch_all(&mut *conn)
    .await?;
    Ok(ids)
}

/// How many of these folder ids exist.
pub async fn existing_folders(conn: &mut PgConnection, ids: &[i64]) -> Result<i64, StoreError> {
    let n = sqlx::query_scalar!(r#"SELECT count(*) AS "n!" FROM folders WHERE id = ANY($1)"#, ids)
        .fetch_one(&mut *conn)
        .await?;
    Ok(n)
}

/// Gives a user a role and scope (replacing the old ones) and ends their
/// sessions, so the change applies at once (#15).
pub async fn set_user_access(
    conn: &mut PgConnection,
    user_id: i64,
    role_id: i64,
    scope: &[i64],
) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE users SET role_id = $2, token_version = token_version + 1, updated_at = now()
         WHERE id = $1",
        user_id,
        role_id
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!("DELETE FROM user_scopes WHERE user_id = $1", user_id)
        .execute(&mut *conn)
        .await?;
    sqlx::query!(
        "INSERT INTO user_scopes (user_id, folder_id) SELECT $1, unnest($2::bigint[])",
        user_id,
        scope
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Gives a new account its role and scope, without ending sessions (it
/// has none yet).
pub async fn set_new_user_access(
    conn: &mut PgConnection,
    user_id: i64,
    role_id: i64,
    scope: &[i64],
) -> Result<(), StoreError> {
    sqlx::query!("UPDATE users SET role_id = $2 WHERE id = $1", user_id, role_id)
        .execute(&mut *conn)
        .await?;
    sqlx::query!(
        "INSERT INTO user_scopes (user_id, folder_id) SELECT $1, unnest($2::bigint[])",
        user_id,
        scope
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Enabled administrators other than `except`.
pub async fn other_admins(conn: &mut PgConnection, except: i64) -> Result<i64, StoreError> {
    let n = sqlx::query_scalar!(
        r#"SELECT count(*) AS "n!" FROM users WHERE role_id = 1 AND NOT disabled AND id <> $1"#,
        except
    )
    .fetch_one(&mut *conn)
    .await?;
    Ok(n)
}

/// Locks every administrator row, so two demotions cannot both pass the
/// last-admin check.
pub async fn lock_admins(conn: &mut PgConnection) -> Result<(), StoreError> {
    sqlx::query!("SELECT id FROM users WHERE role_id = 1 FOR UPDATE")
        .fetch_all(&mut *conn)
        .await?;
    Ok(())
}

/// Whether a folder is in a user's scope or an open invitation's.
pub async fn folder_scoped(conn: &mut PgConnection, folder_id: i64) -> Result<bool, StoreError> {
    let found = sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM user_scopes WHERE folder_id = $1)
               OR EXISTS (SELECT 1 FROM invitations WHERE $1 = ANY(scope_folder_ids)
                          AND accepted_at IS NULL AND revoked_at IS NULL AND expires_at > now())
           AS "found!""#,
        folder_id
    )
    .fetch_one(&mut *conn)
    .await?;
    Ok(found)
}

/// An account as admins see it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserRow {
    /// Id.
    pub id: i64,
    /// Sign-in name.
    pub username: String,
    /// Name shown.
    pub display_name: String,
    /// Email.
    pub email: Option<String>,
    /// `local`, `ad` or `entra`.
    pub source: String,
    /// Disabled.
    pub disabled: bool,
    /// Role.
    pub role_id: i64,
    /// Scope roots.
    pub scope: Vec<i64>,
    /// Has an authenticator app or a passkey.
    pub mfa: bool,
    /// Last sign-in (RFC 3339, UTC).
    pub last_sign_in_at: Option<String>,
}

/// Every account, by user name.
pub async fn users(conn: &mut PgConnection) -> Result<Vec<UserRow>, StoreError> {
    let rows = sqlx::query_as!(
        UserRow,
        r#"SELECT u.id, u.username, u.display_name, u.email, u.source, u.disabled, u.role_id,
                  coalesce((SELECT array_agg(s.folder_id ORDER BY s.folder_id) FROM user_scopes s
                            WHERE s.user_id = u.id), '{}') AS "scope!",
                  (EXISTS (SELECT 1 FROM mfa_totp t WHERE t.user_id = u.id AND t.confirmed_at IS NOT NULL)
                   OR EXISTS (SELECT 1 FROM passkeys p WHERE p.user_id = u.id)) AS "mfa!",
                  to_char(u.last_sign_in_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS last_sign_in_at
           FROM users u ORDER BY lower(u.username)"#
    )
    .fetch_all(&mut *conn)
    .await?;
    Ok(rows)
}
