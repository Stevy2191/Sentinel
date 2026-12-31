//! User accounts (migration 0003): rows, lockout counters, password
//! history and the offline breached-password list.
//!
//! Password hashing and the rules (length, breached, reuse) live in the
//! server (`sentinel_server::accounts`); this module only stores what it is
//! given. Every function takes a connection so callers can put the change
//! and its audit entry in one transaction. Developer notes:
//! `v2/docs/dev/accounts.md`.

use serde::Serialize;
use sqlx::PgConnection;

use crate::{Store, StoreError};

/// The unique index on `lower(username)`.
pub const USERNAME_TAKEN: &str = "users_username_lower";
/// The unique index on `lower(email)`.
pub const EMAIL_TAKEN: &str = "users_email_lower";

/// A user, without secrets. Safe to log and to put in change records.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct User {
    /// Id.
    pub id: i64,
    /// Sign-in name (case kept as entered; unique without regard to case).
    pub username: String,
    /// Name shown in the UI.
    pub display_name: String,
    /// Email for invitations, resets and alerts.
    pub email: Option<String>,
    /// `local`, `ad` or `entra`.
    pub source: String,
    /// The next sign-in must set a new password.
    pub must_change_password: bool,
    /// Disabled accounts cannot sign in.
    pub disabled: bool,
    /// Bumped to revoke every session and token at once.
    pub token_version: i64,
    /// Signing in with a password needs a second step (local accounts).
    pub second_step_required: bool,
}

/// What sign-in needs: the user, the password hash and the lock state.
#[derive(Debug, Clone)]
pub struct SignInRecord {
    /// The user.
    pub user: User,
    /// Argon2id PHC string (local accounts only).
    pub password_hash: Option<String>,
    /// Seconds until the lockout ends, if locked now.
    pub locked_for_seconds: Option<i64>,
}

/// A new local account. The hash is made by the caller.
#[derive(Debug, Clone)]
pub struct NewLocalUser<'a> {
    /// Sign-in name.
    pub username: &'a str,
    /// Name shown in the UI.
    pub display_name: &'a str,
    /// Email, if any.
    pub email: Option<&'a str>,
    /// Argon2id PHC string.
    pub password_hash: &'a str,
    /// Ask for a new password at the first sign-in.
    pub must_change_password: bool,
}

/// After a failed password: whether that failure locked the account.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FailureCount {
    /// Failures in a row so far (0 after a lockout starts).
    pub failures: i32,
    /// Seconds until the lockout ends, when this failure started one.
    pub locked_for_seconds: Option<i64>,
}

/// Creates a local account and returns its id. A duplicate name or email
/// fails with a unique violation on [`USERNAME_TAKEN`] or [`EMAIL_TAKEN`]
/// (see [`StoreError::unique_violation`]).
pub async fn insert_local(conn: &mut PgConnection, new: &NewLocalUser<'_>) -> Result<i64, StoreError> {
    let id = sqlx::query_scalar!(
        "INSERT INTO users (username, display_name, email, source, password_hash,
                            password_changed_at, must_change_password)
         VALUES ($1, $2, $3, 'local', $4, now(), $5)
         RETURNING id",
        new.username,
        new.display_name,
        new.email,
        new.password_hash,
        new.must_change_password,
    )
    .fetch_one(&mut *conn)
    .await?;
    Ok(id)
}

/// A user by id.
pub async fn get(conn: &mut PgConnection, id: i64) -> Result<Option<User>, StoreError> {
    let row = sqlx::query_as!(
        User,
        "SELECT id, username, display_name, email, source, must_change_password, disabled,
                token_version, second_step_required
         FROM users WHERE id = $1",
        id
    )
    .fetch_optional(&mut *conn)
    .await?;
    Ok(row)
}

/// A user by sign-in name (any case), with what sign-in needs.
pub async fn sign_in_record(
    conn: &mut PgConnection,
    username: &str,
) -> Result<Option<SignInRecord>, StoreError> {
    let row = sqlx::query!(
        r#"SELECT id, username, display_name, email, source, must_change_password, disabled,
                  token_version, second_step_required, password_hash,
                  CASE WHEN locked_until > now()
                       THEN ceil(extract(epoch FROM locked_until - now()))::bigint END
                    AS locked_for_seconds
           FROM users WHERE lower(username) = lower($1)"#,
        username
    )
    .fetch_optional(&mut *conn)
    .await?;
    Ok(row.map(|r| SignInRecord {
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
        password_hash: r.password_hash,
        locked_for_seconds: r.locked_for_seconds,
    }))
}

/// Sets whether the account needs a second step after its password.
pub async fn set_second_step_required(
    conn: &mut PgConnection,
    id: i64,
    required: bool,
) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE users SET second_step_required = $2, updated_at = now() WHERE id = $1",
        id,
        required
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Counts a failed password. The `limit`-th failure in a row locks the
/// account for `lock_seconds` and starts the count again.
pub async fn record_password_failure(
    conn: &mut PgConnection,
    id: i64,
    limit: i32,
    lock_seconds: i64,
) -> Result<FailureCount, StoreError> {
    let row = sqlx::query!(
        r#"UPDATE users SET
              failed_passwords = CASE WHEN failed_passwords + 1 >= $2 THEN 0
                                      ELSE failed_passwords + 1 END,
              locked_until = CASE WHEN failed_passwords + 1 >= $2
                                  THEN now() + make_interval(secs => $3::bigint::double precision)
                                  ELSE locked_until END
           WHERE id = $1
           RETURNING failed_passwords,
                     CASE WHEN locked_until > now()
                          THEN ceil(extract(epoch FROM locked_until - now()))::bigint END
                       AS locked_for_seconds"#,
        id,
        limit,
        lock_seconds,
    )
    .fetch_one(&mut *conn)
    .await?;
    Ok(FailureCount {
        failures: row.failed_passwords,
        locked_for_seconds: row.locked_for_seconds,
    })
}

/// Counts a failed second step (code or recovery code). The `limit`-th in
/// a row locks the account for `lock_seconds`.
pub async fn record_mfa_failure(
    conn: &mut PgConnection,
    id: i64,
    limit: i32,
    lock_seconds: i64,
) -> Result<FailureCount, StoreError> {
    let row = sqlx::query!(
        r#"UPDATE users SET
              failed_mfa = CASE WHEN failed_mfa + 1 >= $2 THEN 0 ELSE failed_mfa + 1 END,
              locked_until = CASE WHEN failed_mfa + 1 >= $2
                                  THEN now() + make_interval(secs => $3::bigint::double precision)
                                  ELSE locked_until END
           WHERE id = $1
           RETURNING failed_mfa,
                     CASE WHEN locked_until > now()
                          THEN ceil(extract(epoch FROM locked_until - now()))::bigint END
                       AS locked_for_seconds"#,
        id,
        limit,
        lock_seconds,
    )
    .fetch_one(&mut *conn)
    .await?;
    Ok(FailureCount {
        failures: row.failed_mfa,
        locked_for_seconds: row.locked_for_seconds,
    })
}

/// Seconds until a lockout ends, if the user is locked now.
pub async fn locked_for_seconds(conn: &mut PgConnection, id: i64) -> Result<Option<i64>, StoreError> {
    let s = sqlx::query_scalar!(
        "SELECT CASE WHEN locked_until > now()
                     THEN ceil(extract(epoch FROM locked_until - now()))::bigint END
         FROM users WHERE id = $1",
        id
    )
    .fetch_optional(&mut *conn)
    .await?
    .flatten();
    Ok(s)
}

/// Changes an account's name, email and whether it may sign in. Disabling
/// it ends its sessions. A duplicate email fails with a unique violation on
/// [`EMAIL_TAKEN`].
pub async fn update_account(
    conn: &mut PgConnection,
    id: i64,
    display_name: &str,
    email: Option<&str>,
    disabled: bool,
) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE users SET display_name = $2, email = $3, disabled = $4, updated_at = now(),
                          token_version = token_version + CASE WHEN $4 AND NOT disabled THEN 1 ELSE 0 END
         WHERE id = $1",
        id,
        display_name,
        email,
        disabled,
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Deletes an account and everything that is only its own (sessions, second
/// step, passkeys, API tokens, roles, scope, saved views): the foreign keys
/// cascade. History keeps a snapshot of the name instead of a reference.
pub async fn delete(conn: &mut PgConnection, id: i64) -> Result<(), StoreError> {
    sqlx::query!("DELETE FROM users WHERE id = $1", id)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// Ends every session of a user, and any lockout.
pub async fn sign_out_everywhere(conn: &mut PgConnection, id: i64) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE users SET token_version = token_version + 1, failed_passwords = 0, failed_mfa = 0,
                          locked_until = NULL, updated_at = now()
         WHERE id = $1",
        id
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Clears the second-step failure count after a success.
pub async fn record_mfa_success(conn: &mut PgConnection, id: i64) -> Result<(), StoreError> {
    sqlx::query!("UPDATE users SET failed_mfa = 0 WHERE id = $1", id)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// Records a right password (or what stands in for it): clears the count
/// of wrong ones. Wrong second steps keep counting, or signing in again
/// would give unlimited tries at the code. False when the account was
/// locked in the meantime: the sign-in does not count then, and the lock
/// stays.
pub async fn record_sign_in(conn: &mut PgConnection, id: i64) -> Result<bool, StoreError> {
    let done = sqlx::query!(
        "UPDATE users SET failed_passwords = 0, locked_until = NULL,
                          last_sign_in_at = now()
         WHERE id = $1 AND (locked_until IS NULL OR locked_until <= now())",
        id
    )
    .execute(&mut *conn)
    .await?;
    Ok(done.rows_affected() == 1)
}

/// Locks the user row until the transaction ends, so checks such as "is
/// this the last second step" cannot race. Returns false if there is no
/// such user.
pub async fn lock(conn: &mut PgConnection, id: i64) -> Result<bool, StoreError> {
    let found = sqlx::query_scalar!("SELECT id FROM users WHERE id = $1 FOR UPDATE", id)
        .fetch_optional(&mut *conn)
        .await?;
    Ok(found.is_some())
}

/// The current password hash and up to `keep - 1` earlier ones, newest
/// first, locking the user row until the transaction ends.
pub async fn password_hashes_for_update(
    conn: &mut PgConnection,
    id: i64,
    keep: i64,
) -> Result<Vec<String>, StoreError> {
    let current = sqlx::query_scalar!("SELECT password_hash FROM users WHERE id = $1 FOR UPDATE", id)
        .fetch_optional(&mut *conn)
        .await?
        .flatten();
    let mut out: Vec<String> = current.into_iter().collect();
    let older = sqlx::query_scalar!(
        "SELECT hash FROM password_history WHERE user_id = $1 ORDER BY id DESC LIMIT $2",
        id,
        (keep - 1).max(0)
    )
    .fetch_all(&mut *conn)
    .await?;
    out.extend(older);
    Ok(out)
}

/// Sets a new password: the old hash moves to the history (of which the
/// newest `keep - 1` are kept), and `token_version` is bumped so every
/// session and token of the user ends.
pub async fn set_password(
    conn: &mut PgConnection,
    id: i64,
    hash: &str,
    must_change: bool,
    keep: i64,
) -> Result<(), StoreError> {
    sqlx::query!(
        "INSERT INTO password_history (user_id, hash)
         SELECT id, password_hash FROM users WHERE id = $1 AND password_hash IS NOT NULL",
        id
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!(
        "DELETE FROM password_history WHERE user_id = $1 AND id NOT IN
            (SELECT id FROM password_history WHERE user_id = $1 ORDER BY id DESC LIMIT $2)",
        id,
        (keep - 1).max(0)
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!(
        "UPDATE users SET password_hash = $2, password_changed_at = now(),
                          must_change_password = $3, token_version = token_version + 1,
                          failed_passwords = 0, locked_until = NULL, updated_at = now()
         WHERE id = $1",
        id,
        hash,
        must_change,
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Replaces a hash made with older parameters by one made with the current
/// ones, unless the password changed meanwhile. Sessions are kept.
pub async fn upgrade_password_hash(
    conn: &mut PgConnection,
    id: i64,
    old: &str,
    new: &str,
) -> Result<bool, StoreError> {
    let done = sqlx::query!(
        "UPDATE users SET password_hash = $3 WHERE id = $1 AND password_hash = $2",
        id,
        old,
        new
    )
    .execute(&mut *conn)
    .await?;
    Ok(done.rows_affected() == 1)
}

/// Adds SHA-1 hashes to the offline breached-password list. Returns how
/// many were new.
pub async fn add_breached(conn: &mut PgConnection, hashes: &[[u8; 20]]) -> Result<u64, StoreError> {
    let rows: Vec<Vec<u8>> = hashes.iter().map(|h| h.to_vec()).collect();
    let done = sqlx::query!(
        "INSERT INTO breached_passwords (sha1) SELECT * FROM unnest($1::bytea[])
         ON CONFLICT DO NOTHING",
        &rows
    )
    .execute(&mut *conn)
    .await?;
    Ok(done.rows_affected())
}

impl Store {
    /// What the user picked for themselves (a JSON object).
    pub async fn preferences(&self, user_id: i64) -> Result<serde_json::Value, StoreError> {
        let row = sqlx::query_scalar!("SELECT preferences FROM users WHERE id = $1", user_id)
            .fetch_optional(self.pool())
            .await?;
        Ok(row.unwrap_or_else(|| serde_json::json!({})))
    }

    /// Merges `change` into the user's preferences; returns all of them.
    /// Keys set to null are removed.
    pub async fn change_preferences(
        &self,
        user_id: i64,
        change: &serde_json::Value,
    ) -> Result<serde_json::Value, StoreError> {
        let row = sqlx::query_scalar!(
            r#"UPDATE users SET preferences = jsonb_strip_nulls(preferences || $2)
               WHERE id = $1 RETURNING preferences"#,
            user_id,
            change
        )
        .fetch_optional(self.pool())
        .await?;
        Ok(row.unwrap_or_else(|| serde_json::json!({})))
    }

    /// Whether the offline list has this SHA-1.
    pub async fn is_breached_offline(&self, sha1: &[u8; 20]) -> Result<bool, StoreError> {
        let found = sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM breached_passwords WHERE sha1 = $1) AS "found!""#,
            sha1.as_slice()
        )
        .fetch_one(self.pool())
        .await?;
        Ok(found)
    }

    /// How many hashes the offline list holds.
    pub async fn breached_offline_count(&self) -> Result<i64, StoreError> {
        let n = sqlx::query_scalar!(r#"SELECT count(*) AS "n!" FROM breached_passwords"#)
            .fetch_one(self.pool())
            .await?;
        Ok(n)
    }

    /// How many users exist (first-run setup asks this).
    pub async fn user_count(&self) -> Result<i64, StoreError> {
        let n = sqlx::query_scalar!(r#"SELECT count(*) AS "n!" FROM users"#)
            .fetch_one(self.pool())
            .await?;
        Ok(n)
    }
}
