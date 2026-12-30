//! API tokens (migration 0012). The server crate makes the token, checks
//! the rules and turns the scope into permissions. Developer notes:
//! `v2/docs/dev/api-tokens.md`.

use std::net::IpAddr;

use ipnet::IpNet;
use sqlx::PgConnection;

use crate::StoreError;
use crate::users::User;

/// A token as its owner and admins see it (never the token itself).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiToken {
    /// Id.
    pub id: i64,
    /// Owner.
    pub user_id: i64,
    /// Owner's user name.
    pub username: String,
    /// Name.
    pub name: String,
    /// First characters, to recognize it.
    pub prefix: String,
    /// `read`, `write` or `admin`.
    pub scope: String,
    /// When it was made (RFC 3339, UTC).
    pub created_at: String,
    /// When it stops working (RFC 3339, UTC).
    pub expires_at: String,
    /// Last use (RFC 3339, UTC).
    pub last_used_at: Option<String>,
    /// Address of the last use.
    pub last_used_ip: Option<String>,
    /// Expired or revoked.
    pub active: bool,
}

/// A token being made.
#[derive(Debug, Clone)]
pub struct NewApiToken<'a> {
    /// Owner.
    pub user_id: i64,
    /// Name.
    pub name: &'a str,
    /// First characters of the token.
    pub prefix: &'a str,
    /// SHA-256 of the token.
    pub token_hash: &'a [u8; 32],
    /// `read`, `write` or `admin`.
    pub scope: &'a str,
    /// Lifetime in days.
    pub days: i32,
}

/// A token presented with a request, and its owner.
#[derive(Debug, Clone)]
pub struct TokenUse {
    /// Token id.
    pub id: i64,
    /// Token name.
    pub name: String,
    /// `read`, `write` or `admin`.
    pub scope: String,
    /// Not used in the last minute (so the last use should be saved).
    pub stale: bool,
    /// The owner.
    pub user: User,
}

/// Makes a token; returns its id.
pub async fn insert(conn: &mut PgConnection, new: &NewApiToken<'_>) -> Result<i64, StoreError> {
    let id = sqlx::query_scalar!(
        "INSERT INTO api_tokens (user_id, name, prefix, token_hash, scope, expires_at)
         VALUES ($1, $2, $3, $4, $5, now() + make_interval(days => $6))
         RETURNING id",
        new.user_id,
        new.name,
        new.prefix,
        new.token_hash.as_slice(),
        new.scope,
        new.days
    )
    .fetch_one(&mut *conn)
    .await?;
    Ok(id)
}

/// Working (not expired, not revoked) tokens of a user.
pub async fn active_count(conn: &mut PgConnection, user_id: i64) -> Result<i64, StoreError> {
    let n = sqlx::query_scalar!(
        r#"SELECT count(*) AS "n!" FROM api_tokens
           WHERE user_id = $1 AND revoked_at IS NULL AND expires_at > now()"#,
        user_id
    )
    .fetch_one(&mut *conn)
    .await?;
    Ok(n)
}

/// Tokens, newest first: one user's, or everyone's with `None`. Revoked
/// tokens are left out; expired ones are kept (marked inactive) for 30
/// days so people can see why a script stopped.
pub async fn list(conn: &mut PgConnection, user_id: Option<i64>) -> Result<Vec<ApiToken>, StoreError> {
    let rows = sqlx::query_as!(
        ApiToken,
        r#"SELECT t.id, t.user_id, u.username, t.name, t.prefix, t.scope,
                  to_char(t.created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS "created_at!",
                  to_char(t.expires_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS "expires_at!",
                  to_char(t.last_used_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS last_used_at,
                  host(t.last_used_ip) AS last_used_ip,
                  (t.expires_at > now()) AS "active!"
           FROM api_tokens t JOIN users u ON u.id = t.user_id
           WHERE ($1::bigint IS NULL OR t.user_id = $1)
             AND t.revoked_at IS NULL AND t.expires_at > now() - interval '30 days'
           ORDER BY t.id DESC"#,
        user_id
    )
    .fetch_all(&mut *conn)
    .await?;
    Ok(rows)
}

/// One token (revoked ones are not found).
pub async fn get(conn: &mut PgConnection, id: i64) -> Result<Option<ApiToken>, StoreError> {
    let row = sqlx::query_as!(
        ApiToken,
        r#"SELECT t.id, t.user_id, u.username, t.name, t.prefix, t.scope,
                  to_char(t.created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS "created_at!",
                  to_char(t.expires_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS "expires_at!",
                  to_char(t.last_used_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS last_used_at,
                  host(t.last_used_ip) AS last_used_ip,
                  (t.expires_at > now()) AS "active!"
           FROM api_tokens t JOIN users u ON u.id = t.user_id
           WHERE t.id = $1 AND t.revoked_at IS NULL"#,
        id
    )
    .fetch_optional(&mut *conn)
    .await?;
    Ok(row)
}

/// Revokes a token. Returns false if it was already revoked or missing.
pub async fn revoke(conn: &mut PgConnection, id: i64) -> Result<bool, StoreError> {
    let done = sqlx::query!(
        "UPDATE api_tokens SET revoked_at = now() WHERE id = $1 AND revoked_at IS NULL",
        id
    )
    .execute(&mut *conn)
    .await?;
    Ok(done.rows_affected() == 1)
}

/// The working token with this hash and its enabled owner, if any.
pub async fn find(conn: &mut PgConnection, token_hash: &[u8; 32]) -> Result<Option<TokenUse>, StoreError> {
    let row = sqlx::query!(
        r#"SELECT t.id AS token_id, t.name AS token_name, t.scope,
                  (t.last_used_at IS NULL OR t.last_used_at < now() - interval '1 minute') AS "stale!",
                  u.id, u.username, u.display_name, u.email, u.source,
                  u.must_change_password, u.disabled, u.token_version, u.second_step_required
           FROM api_tokens t JOIN users u ON u.id = t.user_id
           WHERE t.token_hash = $1 AND t.revoked_at IS NULL AND t.expires_at > now()
             AND NOT u.disabled
             -- Nobody tells Sentinel when someone leaves the organization:
             -- without a sign-in, their tokens stop too.
             AND (u.source <> 'entra' OR u.last_sign_in_at > now() - interval '30 days')
             -- Active Directory is asked every 15 minutes, unless it does
             -- not answer or is turned off here.
             AND (u.source <> 'ad' OR (u.directory_out IS NULL
                                       AND u.directory_seen_at > now() - interval '24 hours'))"#,
        token_hash.as_slice()
    )
    .fetch_optional(&mut *conn)
    .await?;
    Ok(row.map(|r| TokenUse {
        id: r.token_id,
        name: r.token_name,
        scope: r.scope,
        stale: r.stale,
        user: User {
            id: r.id,
            username: r.username,
            display_name: r.display_name,
            email: r.email,
            source: r.source,
            must_change_password: r.must_change_password,
            disabled: r.disabled,
            token_version: r.token_version,
            second_step_required: r.second_step_required,
        },
    }))
}

/// Saves when and from where a token was last used.
pub async fn touch(conn: &mut PgConnection, id: i64, ip: Option<IpAddr>) -> Result<(), StoreError> {
    let ip = ip.map(IpNet::from);
    sqlx::query!(
        "UPDATE api_tokens SET last_used_at = now(), last_used_ip = $2 WHERE id = $1",
        id,
        ip as Option<IpNet>
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}
