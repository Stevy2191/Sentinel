//! Invitations and password-reset links (migration 0007). Only token
//! hashes are stored. Claiming a link is one `UPDATE ... RETURNING` that
//! matches only an unused, unexpired link, so two requests cannot both use
//! it (#19). Developer notes: `v2/docs/dev/invitations.md`.

use std::net::IpAddr;

use ipnet::IpNet;
use sqlx::PgConnection;

use crate::StoreError;
use crate::users::User;

/// An open invitation: the account it will create.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Invitation {
    /// Id.
    pub id: i64,
    /// Sign-in name the account will get.
    pub username: String,
    /// Name shown in the UI.
    pub display_name: String,
    /// Where the invitation was sent.
    pub email: String,
    /// The roles the account gets.
    pub role_ids: Vec<i64>,
    /// The folders the account is limited to (empty: everywhere).
    pub scope_folder_ids: Vec<i64>,
}

/// A new invitation.
#[derive(Debug, Clone, Copy)]
pub struct NewInvitation<'a> {
    /// SHA-256 of the link's token.
    pub token_hash: &'a [u8; 32],
    /// Sign-in name.
    pub username: &'a str,
    /// Display name.
    pub display_name: &'a str,
    /// Email.
    pub email: &'a str,
    /// Who sent it.
    pub invited_by: Option<i64>,
    /// The roles the account gets.
    pub role_ids: &'a [i64],
    /// The folders it is limited to.
    pub scope_folder_ids: &'a [i64],
    /// Lifetime.
    pub ttl_seconds: i64,
}

/// Whether a user name or email is already used by an account or by an
/// open invitation (`"username"` or `"email"`), any case.
pub async fn invitation_conflict(
    conn: &mut PgConnection,
    username: &str,
    email: &str,
) -> Result<Option<&'static str>, StoreError> {
    let row = sqlx::query!(
        r#"SELECT
             EXISTS (SELECT 1 FROM users WHERE lower(username) = lower($1))
             OR EXISTS (SELECT 1 FROM invitations
                        WHERE lower(username) = lower($1) AND accepted_at IS NULL
                          AND revoked_at IS NULL AND expires_at > now()
                          AND lower(email) <> lower($2)) AS "username!",
             EXISTS (SELECT 1 FROM users WHERE lower(email) = lower($2)) AS "email!""#,
        username,
        email
    )
    .fetch_one(&mut *conn)
    .await?;
    Ok(if row.username {
        Some("username")
    } else if row.email {
        Some("email")
    } else {
        None
    })
}

/// Stores an invitation, revoking any open one to the same email. Returns
/// its id.
pub async fn insert_invitation(conn: &mut PgConnection, new: &NewInvitation<'_>) -> Result<i64, StoreError> {
    sqlx::query!(
        "UPDATE invitations SET revoked_at = now()
         WHERE lower(email) = lower($1) AND accepted_at IS NULL AND revoked_at IS NULL",
        new.email
    )
    .execute(&mut *conn)
    .await?;
    let id = sqlx::query_scalar!(
        "INSERT INTO invitations (token_hash, username, display_name, email, invited_by, expires_at,
                                  role_ids, scope_folder_ids)
         VALUES ($1, $2, $3, $4, $5, now() + make_interval(secs => $6::bigint::double precision), $7, $8)
         RETURNING id",
        &new.token_hash[..],
        new.username,
        new.display_name,
        new.email,
        new.invited_by,
        new.ttl_seconds,
        new.role_ids,
        new.scope_folder_ids
    )
    .fetch_one(&mut *conn)
    .await?;
    Ok(id)
}

/// The open invitation with this token hash, if any.
pub async fn open_invitation(
    conn: &mut PgConnection,
    token_hash: &[u8; 32],
) -> Result<Option<Invitation>, StoreError> {
    let row = sqlx::query_as!(
        Invitation,
        "SELECT id, username, display_name, email, role_ids, scope_folder_ids FROM invitations
         WHERE token_hash = $1 AND accepted_at IS NULL AND revoked_at IS NULL AND expires_at > now()",
        &token_hash[..]
    )
    .fetch_optional(&mut *conn)
    .await?;
    Ok(row)
}

/// Claims an open invitation (marks it accepted). Returns it, or `None` if
/// it was used, revoked or expired meanwhile. Call in the transaction that
/// creates the account, then [`set_invitation_user`].
pub async fn claim_invitation(
    conn: &mut PgConnection,
    token_hash: &[u8; 32],
) -> Result<Option<Invitation>, StoreError> {
    let row = sqlx::query_as!(
        Invitation,
        "UPDATE invitations SET accepted_at = now()
         WHERE token_hash = $1 AND accepted_at IS NULL AND revoked_at IS NULL AND expires_at > now()
         RETURNING id, username, display_name, email, role_ids, scope_folder_ids",
        &token_hash[..]
    )
    .fetch_optional(&mut *conn)
    .await?;
    Ok(row)
}

/// Records the account an accepted invitation created.
pub async fn set_invitation_user(conn: &mut PgConnection, id: i64, user_id: i64) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE invitations SET accepted_user_id = $2 WHERE id = $1",
        id,
        user_id
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// An open invitation as admins see it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingInvitation {
    /// Id.
    pub id: i64,
    /// Sign-in name.
    pub username: String,
    /// Display name.
    pub display_name: String,
    /// Email.
    pub email: String,
    /// Roles.
    pub role_ids: Vec<i64>,
    /// Scope.
    pub scope_folder_ids: Vec<i64>,
    /// Who sent it.
    pub invited_by: Option<String>,
    /// Expiry (RFC 3339, UTC).
    pub expires_at: String,
}

/// Open (unused, unrevoked, unexpired) invitations, newest first.
pub async fn open_invitations(conn: &mut PgConnection) -> Result<Vec<PendingInvitation>, StoreError> {
    let rows = sqlx::query_as!(
        PendingInvitation,
        r#"SELECT i.id, i.username, i.display_name, i.email, i.role_ids, i.scope_folder_ids,
                  u.username AS "invited_by?",
                  to_char(i.expires_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS "expires_at!"
           FROM invitations i LEFT JOIN users u ON u.id = i.invited_by
           WHERE i.accepted_at IS NULL AND i.revoked_at IS NULL AND i.expires_at > now()
           ORDER BY i.id DESC"#
    )
    .fetch_all(&mut *conn)
    .await?;
    Ok(rows)
}

/// Revokes an open invitation. Returns false if there was none.
pub async fn revoke_invitation(conn: &mut PgConnection, id: i64) -> Result<bool, StoreError> {
    let done = sqlx::query!(
        "UPDATE invitations SET revoked_at = now()
         WHERE id = $1 AND accepted_at IS NULL AND revoked_at IS NULL",
        id
    )
    .execute(&mut *conn)
    .await?;
    Ok(done.rows_affected() == 1)
}

/// The local, enabled account with this user name or email (any case)
/// and an email address: who a reset link may go to.
pub async fn resettable_user(conn: &mut PgConnection, login: &str) -> Result<Option<User>, StoreError> {
    let row = sqlx::query_as!(
        User,
        "SELECT id, username, display_name, email, source, must_change_password, disabled,
                token_version, second_step_required
         FROM users
         WHERE (lower(username) = lower($1) OR lower(email) = lower($1))
           AND source = 'local' AND NOT disabled AND email IS NOT NULL
         ORDER BY lower(username) = lower($1) DESC
         LIMIT 1",
        login
    )
    .fetch_optional(&mut *conn)
    .await?;
    Ok(row)
}

/// Reset links made in the last hour for this user, and from this address.
pub async fn recent_resets(
    conn: &mut PgConnection,
    user_id: i64,
    ip: Option<IpAddr>,
) -> Result<(i64, i64), StoreError> {
    let ip = ip.map(IpNet::from);
    let row = sqlx::query!(
        r#"SELECT
             (SELECT count(*) FROM password_resets
              WHERE user_id = $1 AND created_at > now() - interval '1 hour') AS "user!",
             (SELECT count(*) FROM password_resets
              WHERE $2::inet IS NOT NULL AND requested_ip = $2
                AND created_at > now() - interval '1 hour') AS "ip!""#,
        user_id,
        ip
    )
    .fetch_one(&mut *conn)
    .await?;
    Ok((row.user, row.ip))
}

/// Stores a reset link, ending any unused earlier one for the user.
pub async fn insert_reset(
    conn: &mut PgConnection,
    user_id: i64,
    token_hash: &[u8; 32],
    ip: Option<IpAddr>,
    ttl_seconds: i64,
) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE password_resets SET expires_at = least(expires_at, now())
         WHERE user_id = $1 AND used_at IS NULL",
        user_id
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!(
        "INSERT INTO password_resets (token_hash, user_id, requested_ip, expires_at)
         VALUES ($1, $2, $3, now() + make_interval(secs => $4::bigint::double precision))",
        &token_hash[..],
        user_id,
        ip.map(IpNet::from),
        ttl_seconds
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// The user an unused, unexpired reset link belongs to.
pub async fn reset_user(conn: &mut PgConnection, token_hash: &[u8; 32]) -> Result<Option<User>, StoreError> {
    let row = sqlx::query_as!(
        User,
        "SELECT u.id, u.username, u.display_name, u.email, u.source, u.must_change_password,
                u.disabled, u.token_version, u.second_step_required
         FROM password_resets r JOIN users u ON u.id = r.user_id
         WHERE r.token_hash = $1 AND r.used_at IS NULL AND r.expires_at > now()
           AND u.source = 'local' AND NOT u.disabled",
        &token_hash[..]
    )
    .fetch_optional(&mut *conn)
    .await?;
    Ok(row)
}

/// Ends a user's unused reset links.
pub async fn end_resets(conn: &mut PgConnection, user_id: i64) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE password_resets SET expires_at = least(expires_at, now())
             WHERE user_id = $1 AND used_at IS NULL",
        user_id
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Claims a reset link (marks it used) and ends the user's other unused
/// links. Returns the user id, or `None` if it was used or expired
/// meanwhile. Call in the transaction that sets the password.
pub async fn claim_reset(conn: &mut PgConnection, token_hash: &[u8; 32]) -> Result<Option<i64>, StoreError> {
    let user_id = sqlx::query_scalar!(
        "UPDATE password_resets SET used_at = now()
         WHERE token_hash = $1 AND used_at IS NULL AND expires_at > now()
         RETURNING user_id",
        &token_hash[..]
    )
    .fetch_optional(&mut *conn)
    .await?;
    if let Some(user_id) = user_id {
        end_resets(conn, user_id).await?;
    }
    Ok(user_id)
}

/// Removes reset links over a day past their expiry, and invitations over
/// 30 days past theirs that were never accepted.
pub async fn purge(conn: &mut PgConnection) -> Result<u64, StoreError> {
    let a = sqlx::query!("DELETE FROM password_resets WHERE expires_at < now() - interval '1 day'")
        .execute(&mut *conn)
        .await?;
    let b = sqlx::query!(
        "DELETE FROM invitations WHERE accepted_at IS NULL AND expires_at < now() - interval '30 days'"
    )
    .execute(&mut *conn)
    .await?;
    Ok(a.rows_affected() + b.rows_affected())
}
