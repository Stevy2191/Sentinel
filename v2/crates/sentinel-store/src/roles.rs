//! Roles and their grants, users' roles and site scopes (migrations 0011
//! and 0016). Permission keys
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

/// A grant: some permissions, everywhere or on some host groups.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Grant {
    /// Permission keys.
    pub permissions: Vec<String>,
    /// Everywhere (else only on `host_groups`).
    pub everywhere: bool,
    /// Host group ids (when not everywhere).
    pub host_groups: Vec<i64>,
}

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
    /// Accounts that have it.
    pub users: i64,
    /// Its grants, in order.
    pub grants: Vec<Grant>,
    /// The page to open after signing in, for who picked none.
    pub start_page: Option<String>,
}

struct RoleRow {
    id: i64,
    name: String,
    description: String,
    built_in: Option<String>,
    users: i64,
    start_page: Option<String>,
}

struct GrantRow {
    role_id: i64,
    permissions: Vec<String>,
    everywhere: bool,
    host_groups: Vec<i64>,
}

async fn grant_rows(conn: &mut PgConnection, role: Option<i64>) -> Result<Vec<GrantRow>, StoreError> {
    Ok(sqlx::query_as!(
        GrantRow,
        r#"SELECT g.role_id, g.permissions, g.everywhere,
                  coalesce((SELECT array_agg(x.host_group_id ORDER BY x.host_group_id)
                            FROM role_grant_groups x WHERE x.grant_id = g.id), '{}') AS "host_groups!"
           FROM role_grants g WHERE $1::BIGINT IS NULL OR g.role_id = $1
           ORDER BY g.role_id, g.position, g.id"#,
        role
    )
    .fetch_all(&mut *conn)
    .await?)
}

fn with_grants(rows: Vec<RoleRow>, grants: &[GrantRow]) -> Vec<Role> {
    rows.into_iter()
        .map(|r| Role {
            grants: grants
                .iter()
                .filter(|g| g.role_id == r.id)
                .map(|g| Grant {
                    permissions: g.permissions.clone(),
                    everywhere: g.everywhere,
                    host_groups: g.host_groups.clone(),
                })
                .collect(),
            id: r.id,
            name: r.name,
            description: r.description,
            built_in: r.built_in,
            users: r.users,
            start_page: r.start_page,
        })
        .collect()
}

/// Every role, built-ins first.
pub async fn list(conn: &mut PgConnection) -> Result<Vec<Role>, StoreError> {
    let rows = sqlx::query_as!(
        RoleRow,
        r#"SELECT r.id, r.name, r.description, r.built_in, r.start_page,
                  (SELECT count(*) FROM user_roles u WHERE u.role_id = r.id) AS "users!"
           FROM roles r ORDER BY r.built_in IS NULL, r.id"#
    )
    .fetch_all(&mut *conn)
    .await?;
    let grants = grant_rows(conn, None).await?;
    Ok(with_grants(rows, &grants))
}

/// One role.
pub async fn get(conn: &mut PgConnection, id: i64) -> Result<Option<Role>, StoreError> {
    let row = sqlx::query_as!(
        RoleRow,
        r#"SELECT r.id, r.name, r.description, r.built_in, r.start_page,
                  (SELECT count(*) FROM user_roles u WHERE u.role_id = r.id) AS "users!"
           FROM roles r WHERE r.id = $1"#,
        id
    )
    .fetch_optional(&mut *conn)
    .await?;
    let Some(row) = row else { return Ok(None) };
    let grants = grant_rows(conn, Some(id)).await?;
    Ok(with_grants(vec![row], &grants).pop())
}

async fn replace_grants(conn: &mut PgConnection, role: i64, grants: &[Grant]) -> Result<(), StoreError> {
    sqlx::query!("DELETE FROM role_grants WHERE role_id = $1", role)
        .execute(&mut *conn)
        .await?;
    for (i, g) in grants.iter().enumerate() {
        let id = sqlx::query_scalar!(
            "INSERT INTO role_grants (role_id, position, permissions, everywhere)
             VALUES ($1, $2, $3, $4) RETURNING id",
            role,
            i32::try_from(i).unwrap_or(i32::MAX),
            &g.permissions,
            g.everywhere
        )
        .fetch_one(&mut *conn)
        .await?;
        if !g.everywhere {
            sqlx::query!(
                "INSERT INTO role_grant_groups (grant_id, host_group_id) SELECT $1, unnest($2::BIGINT[])",
                id,
                &g.host_groups
            )
            .execute(&mut *conn)
            .await?;
        }
    }
    Ok(())
}

/// Creates a custom role. A taken name fails on [`NAME_TAKEN`].
pub async fn insert(
    conn: &mut PgConnection,
    name: &str,
    description: &str,
    grants: &[Grant],
) -> Result<i64, StoreError> {
    let id = sqlx::query_scalar!(
        "INSERT INTO roles (name, description) VALUES ($1, $2) RETURNING id",
        name,
        description
    )
    .fetch_one(&mut *conn)
    .await?;
    replace_grants(conn, id, grants).await?;
    Ok(id)
}

/// Changes a custom role and ends the sessions of everyone who has it,
/// so the change applies at once.
pub async fn update(
    conn: &mut PgConnection,
    id: i64,
    name: &str,
    description: &str,
    grants: &[Grant],
) -> Result<bool, StoreError> {
    let done = sqlx::query!(
        "UPDATE roles SET name = $2, description = $3, updated_at = now()
         WHERE id = $1 AND built_in IS NULL",
        id,
        name,
        description
    )
    .execute(&mut *conn)
    .await?;
    if done.rows_affected() != 1 {
        return Ok(false);
    }
    replace_grants(conn, id, grants).await?;
    sqlx::query!(
        "UPDATE users SET token_version = token_version + 1
         WHERE id IN (SELECT user_id FROM user_roles WHERE role_id = $1)",
        id
    )
    .execute(&mut *conn)
    .await?;
    Ok(true)
}

/// Sets the page people with the role land on, also for a built-in one.
/// Nobody's access changes, so nobody is signed out.
pub async fn set_start_page(
    conn: &mut PgConnection,
    id: i64,
    start_page: Option<&str>,
) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE roles SET start_page = $2, updated_at = now() WHERE id = $1",
        id,
        start_page
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Deletes a custom role nobody has (and no open invitation gives).
/// Returns false if it is built in, in use or missing.
pub async fn delete(conn: &mut PgConnection, id: i64) -> Result<bool, StoreError> {
    let done = sqlx::query!(
        "DELETE FROM roles WHERE id = $1 AND built_in IS NULL
           AND NOT EXISTS (SELECT 1 FROM user_roles WHERE role_id = $1)
           AND NOT EXISTS (SELECT 1 FROM microsoft_group_roles WHERE role_id = $1)
           AND NOT EXISTS (SELECT 1 FROM directory_group_roles WHERE role_id = $1)
           AND NOT EXISTS (SELECT 1 FROM invitations WHERE $1 = ANY(role_ids) AND accepted_at IS NULL
                           AND revoked_at IS NULL AND expires_at > now())",
        id
    )
    .execute(&mut *conn)
    .await?;
    Ok(done.rows_affected() == 1)
}

/// Names of the roles whose grants use this host group.
pub async fn using_host_group(conn: &mut PgConnection, group: i64) -> Result<Vec<String>, StoreError> {
    Ok(sqlx::query_scalar!(
        "SELECT DISTINCT r.name FROM roles r JOIN role_grants g ON g.role_id = r.id
         JOIN role_grant_groups x ON x.grant_id = g.id WHERE x.host_group_id = $1 ORDER BY r.name",
        group
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// What a user may do and where.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserAccess {
    /// Their roles, by id.
    pub roles: Vec<Role>,
    /// Scope roots (empty: everywhere).
    pub scope: Vec<i64>,
}

impl UserAccess {
    /// Their role ids, sorted.
    pub fn role_ids(&self) -> Vec<i64> {
        self.roles.iter().map(|r| r.id).collect()
    }

    /// The page their roles open after signing in. A role of one's own goes
    /// before a built-in one, then the oldest: most people are Viewers too.
    pub fn start_page(&self) -> Option<&str> {
        let of = |built_in: bool| {
            self.roles
                .iter()
                .filter(move |r| r.built_in.is_some() == built_in)
                .find_map(|r| r.start_page.as_deref())
        };
        of(false).or_else(|| of(true))
    }

    /// Whether one of their roles is the Administrator role.
    pub fn admin(&self) -> bool {
        self.roles.iter().any(|r| r.id == ADMIN)
    }
}

/// A user's roles and scope; `None` when there is no such user.
pub async fn user_access(conn: &mut PgConnection, user_id: i64) -> Result<Option<UserAccess>, StoreError> {
    let row = sqlx::query!(
        r#"SELECT coalesce((SELECT array_agg(r.role_id ORDER BY r.role_id) FROM user_roles r
                            WHERE r.user_id = u.id), '{}') AS "roles!",
                  coalesce((SELECT array_agg(s.folder_id ORDER BY s.folder_id) FROM user_scopes s
                            WHERE s.user_id = u.id), '{}') AS "scope!"
           FROM users u WHERE u.id = $1"#,
        user_id
    )
    .fetch_optional(&mut *conn)
    .await?;
    let Some(row) = row else { return Ok(None) };
    let roles = list(conn)
        .await?
        .into_iter()
        .filter(|r| row.roles.contains(&r.id))
        .collect();
    Ok(Some(UserAccess {
        roles,
        scope: row.scope,
    }))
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

async fn replace_roles(conn: &mut PgConnection, user_id: i64, roles: &[i64]) -> Result<(), StoreError> {
    sqlx::query!("DELETE FROM user_roles WHERE user_id = $1", user_id)
        .execute(&mut *conn)
        .await?;
    sqlx::query!(
        "INSERT INTO user_roles (user_id, role_id) SELECT $1, unnest($2::BIGINT[])",
        user_id,
        roles
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Gives a user roles and a scope (replacing the old ones) and ends their
/// sessions, so the change applies at once (#15). Without any role they
/// cannot use API tokens either; only for someone who has lost all access.
pub async fn set_user_access(
    conn: &mut PgConnection,
    user_id: i64,
    roles: &[i64],
    scope: &[i64],
) -> Result<(), StoreError> {
    replace_roles(conn, user_id, roles).await?;
    sqlx::query!(
        "UPDATE users SET token_version = token_version + 1, updated_at = now() WHERE id = $1",
        user_id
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

/// Gives a new account its roles and scope, without ending sessions (it
/// has none yet).
pub async fn set_new_user_access(
    conn: &mut PgConnection,
    user_id: i64,
    roles: &[i64],
    scope: &[i64],
) -> Result<(), StoreError> {
    replace_roles(conn, user_id, roles).await?;
    sqlx::query!(
        "INSERT INTO user_scopes (user_id, folder_id) SELECT $1, unnest($2::bigint[])",
        user_id,
        scope
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Enabled administrators other than `except` who sign in without a
/// directory, so that a way in is left when that is down.
pub async fn other_admins(conn: &mut PgConnection, except: i64) -> Result<i64, StoreError> {
    let n = sqlx::query_scalar!(
        r#"SELECT count(*) AS "n!" FROM users u
           WHERE NOT u.disabled AND u.id <> $1 AND u.source = 'local'
             AND EXISTS (SELECT 1 FROM user_roles r WHERE r.user_id = u.id AND r.role_id = 1)"#,
        except
    )
    .fetch_one(&mut *conn)
    .await?;
    Ok(n)
}

/// An administrator who can sign in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Admin {
    /// Id.
    pub id: i64,
    /// Email.
    pub email: Option<String>,
}

/// Every administrator who can sign in.
pub async fn admins(conn: &mut PgConnection) -> Result<Vec<Admin>, StoreError> {
    Ok(sqlx::query_as!(
        Admin,
        "SELECT u.id, u.email FROM users u JOIN user_roles r ON r.user_id = u.id AND r.role_id = 1
         WHERE NOT u.disabled AND u.directory_out IS NULL ORDER BY u.id"
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Locks every administrator row, so two demotions cannot both pass the
/// last-admin check.
pub async fn lock_admins(conn: &mut PgConnection) -> Result<(), StoreError> {
    sqlx::query!("SELECT user_id FROM user_roles WHERE role_id = 1 FOR UPDATE")
        .fetch_all(&mut *conn)
        .await?;
    Ok(())
}

/// Whether a folder is in the scope of a user, a group from a directory or an
/// open invitation.
pub async fn folder_scoped(conn: &mut PgConnection, folder_id: i64) -> Result<bool, StoreError> {
    let found = sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM user_scopes WHERE folder_id = $1)
               OR EXISTS (SELECT 1 FROM microsoft_group_folders WHERE folder_id = $1)
               OR EXISTS (SELECT 1 FROM directory_group_folders WHERE folder_id = $1)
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
    /// Locked now after too many failed sign-ins.
    pub locked: bool,
    /// Role ids.
    pub roles: Vec<i64>,
    /// Scope roots.
    pub scope: Vec<i64>,
    /// Has an authenticator app or a passkey.
    pub mfa: bool,
    /// Needs one after the password (local accounts).
    pub second_step_required: bool,
    /// Last sign-in (RFC 3339, UTC).
    pub last_sign_in_at: Option<String>,
    /// Why Active Directory keeps them out.
    pub directory_out: Option<String>,
}

/// Every account, by user name.
pub async fn users(conn: &mut PgConnection) -> Result<Vec<UserRow>, StoreError> {
    let rows = sqlx::query_as!(
        UserRow,
        r#"SELECT u.id, u.username, u.display_name, u.email, u.source, u.disabled,
                  coalesce(u.locked_until > now(), false) AS "locked!",
                  coalesce((SELECT array_agg(r.role_id ORDER BY r.role_id) FROM user_roles r
                            WHERE r.user_id = u.id), '{}') AS "roles!",
                  coalesce((SELECT array_agg(s.folder_id ORDER BY s.folder_id) FROM user_scopes s
                            WHERE s.user_id = u.id), '{}') AS "scope!",
                  (EXISTS (SELECT 1 FROM mfa_totp t WHERE t.user_id = u.id AND t.confirmed_at IS NOT NULL)
                   OR EXISTS (SELECT 1 FROM passkeys p WHERE p.user_id = u.id)) AS "mfa!",
                  u.second_step_required,
                  to_char(u.last_sign_in_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS last_sign_in_at,
                  u.directory_out
           FROM users u ORDER BY lower(u.username)"#
    )
    .fetch_all(&mut *conn)
    .await?;
    Ok(rows)
}
