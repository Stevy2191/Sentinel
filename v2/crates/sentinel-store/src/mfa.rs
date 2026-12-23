//! Multi-factor sign-in data (migration 0005): authenticator-app secrets
//! (sealed by the caller) and recovery-code hashes. Developer notes:
//! `v2/docs/dev/mfa.md`.

use sqlx::PgConnection;

use crate::StoreError;

/// A user's authenticator-app record.
#[derive(Debug, Clone)]
pub struct Totp {
    /// The sealed secret.
    pub secret_sealed: Vec<u8>,
    /// The user entered a code from it, so it is in use.
    pub confirmed: bool,
    /// Highest time step accepted so far.
    pub last_used_step: i64,
}

/// The authenticator-app record of a user, if any.
pub async fn totp(conn: &mut PgConnection, user_id: i64) -> Result<Option<Totp>, StoreError> {
    let row = sqlx::query!(
        r#"SELECT secret_sealed, confirmed_at IS NOT NULL AS "confirmed!", last_used_step
           FROM mfa_totp WHERE user_id = $1"#,
        user_id
    )
    .fetch_optional(&mut *conn)
    .await?;
    Ok(row.map(|r| Totp {
        secret_sealed: r.secret_sealed,
        confirmed: r.confirmed,
        last_used_step: r.last_used_step,
    }))
}

/// Stores a new, unconfirmed secret, replacing an unconfirmed one. Returns
/// false (and changes nothing) if the user already has a confirmed one.
pub async fn begin_totp(conn: &mut PgConnection, user_id: i64, sealed: &[u8]) -> Result<bool, StoreError> {
    let done = sqlx::query!(
        "INSERT INTO mfa_totp (user_id, secret_sealed) VALUES ($1, $2)
         ON CONFLICT (user_id) DO UPDATE
            SET secret_sealed = EXCLUDED.secret_sealed, created_at = now(), last_used_step = 0
            WHERE mfa_totp.confirmed_at IS NULL",
        user_id,
        sealed
    )
    .execute(&mut *conn)
    .await?;
    Ok(done.rows_affected() == 1)
}

/// Marks the secret confirmed, recording the step of the code used.
pub async fn confirm_totp(conn: &mut PgConnection, user_id: i64, step: i64) -> Result<bool, StoreError> {
    let done = sqlx::query!(
        "UPDATE mfa_totp SET confirmed_at = now(), last_used_step = $2
         WHERE user_id = $1 AND confirmed_at IS NULL",
        user_id,
        step
    )
    .execute(&mut *conn)
    .await?;
    Ok(done.rows_affected() == 1)
}

/// Keeps a new secret beside the confirmed one until a code from it is
/// entered. Returns false if there is no confirmed one to replace.
pub async fn begin_replacement(
    conn: &mut PgConnection,
    user_id: i64,
    sealed: &[u8],
) -> Result<bool, StoreError> {
    let done = sqlx::query!(
        "UPDATE mfa_totp SET replacement_sealed = $2
         WHERE user_id = $1 AND confirmed_at IS NOT NULL",
        user_id,
        sealed
    )
    .execute(&mut *conn)
    .await?;
    Ok(done.rows_affected() == 1)
}

/// The secret waiting to replace the confirmed one, if any.
pub async fn replacement(conn: &mut PgConnection, user_id: i64) -> Result<Option<Vec<u8>>, StoreError> {
    let row = sqlx::query_scalar!(
        "SELECT replacement_sealed FROM mfa_totp WHERE user_id = $1 AND confirmed_at IS NOT NULL",
        user_id
    )
    .fetch_optional(&mut *conn)
    .await?;
    Ok(row.flatten())
}

/// Puts the waiting secret in use, recording the step of the code used.
pub async fn confirm_replacement(
    conn: &mut PgConnection,
    user_id: i64,
    step: i64,
) -> Result<bool, StoreError> {
    let done = sqlx::query!(
        "UPDATE mfa_totp SET secret_sealed = replacement_sealed, replacement_sealed = NULL,
                confirmed_at = now(), last_used_step = $2
         WHERE user_id = $1 AND confirmed_at IS NOT NULL AND replacement_sealed IS NOT NULL",
        user_id,
        step
    )
    .execute(&mut *conn)
    .await?;
    Ok(done.rows_affected() == 1)
}

/// Accepts a code's time step if it is newer than every step used before
/// (replay protection). Atomic: two requests with one code cannot both win.
pub async fn use_totp_step(conn: &mut PgConnection, user_id: i64, step: i64) -> Result<bool, StoreError> {
    let done = sqlx::query!(
        "UPDATE mfa_totp SET last_used_step = $2
         WHERE user_id = $1 AND confirmed_at IS NOT NULL AND last_used_step < $2",
        user_id,
        step
    )
    .execute(&mut *conn)
    .await?;
    Ok(done.rows_affected() == 1)
}

/// Replaces all recovery codes of a user.
pub async fn replace_recovery_codes(
    conn: &mut PgConnection,
    user_id: i64,
    hashes: &[[u8; 32]],
) -> Result<(), StoreError> {
    sqlx::query!("DELETE FROM mfa_recovery_codes WHERE user_id = $1", user_id)
        .execute(&mut *conn)
        .await?;
    let rows: Vec<Vec<u8>> = hashes.iter().map(|h| h.to_vec()).collect();
    sqlx::query!(
        "INSERT INTO mfa_recovery_codes (user_id, code_hash) SELECT $1, unnest($2::bytea[])",
        user_id,
        &rows
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Uses up a recovery code. True if it existed and was unused.
pub async fn use_recovery_code(
    conn: &mut PgConnection,
    user_id: i64,
    hash: &[u8; 32],
) -> Result<bool, StoreError> {
    let done = sqlx::query!(
        "UPDATE mfa_recovery_codes SET used_at = now()
         WHERE user_id = $1 AND code_hash = $2 AND used_at IS NULL",
        user_id,
        hash.as_slice()
    )
    .execute(&mut *conn)
    .await?;
    Ok(done.rows_affected() == 1)
}

/// Unused recovery codes left.
pub async fn recovery_codes_left(conn: &mut PgConnection, user_id: i64) -> Result<i64, StoreError> {
    let n = sqlx::query_scalar!(
        r#"SELECT count(*) AS "n!" FROM mfa_recovery_codes WHERE user_id = $1 AND used_at IS NULL"#,
        user_id
    )
    .fetch_one(&mut *conn)
    .await?;
    Ok(n)
}

/// Removes every second step of a user: authenticator app, passkeys and
/// recovery codes. Their next sign-in asks them to set one up.
pub async fn remove_all(conn: &mut PgConnection, user_id: i64) -> Result<(), StoreError> {
    sqlx::query!("DELETE FROM mfa_totp WHERE user_id = $1", user_id)
        .execute(&mut *conn)
        .await?;
    sqlx::query!("DELETE FROM mfa_recovery_codes WHERE user_id = $1", user_id)
        .execute(&mut *conn)
        .await?;
    sqlx::query!("DELETE FROM passkeys WHERE user_id = $1", user_id)
        .execute(&mut *conn)
        .await?;
    sqlx::query!("DELETE FROM passkey_ceremonies WHERE user_id = $1", user_id)
        .execute(&mut *conn)
        .await?;
    Ok(())
}
