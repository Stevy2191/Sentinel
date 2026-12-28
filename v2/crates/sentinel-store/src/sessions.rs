//! Sign-in sessions (migration 0004). The caller makes the random token and
//! passes only its SHA-256 here. Developer notes: `v2/docs/dev/sessions.md`.

use std::net::IpAddr;

use sqlx::PgConnection;

use crate::users::User;
use crate::{Store, StoreError};

/// A new session.
#[derive(Debug, Clone)]
pub struct NewSession<'a> {
    /// SHA-256 of the cookie token.
    pub token_hash: &'a [u8; 32],
    /// The user.
    pub user_id: i64,
    /// The user's `token_version` now.
    pub token_version: i64,
    /// Lifetime from now, in seconds (extended on use).
    pub ttl_seconds: i64,
    /// Client address.
    pub source_ip: Option<IpAddr>,
    /// Browser's user agent (cut to 256 characters by the caller).
    pub user_agent: Option<&'a str>,
    /// Waiting for the second step (only MFA endpoints accept it).
    pub mfa_pending: bool,
    /// The second step was just passed (sets `mfa_at`).
    pub mfa_done: bool,
}

/// A valid session and its user.
#[derive(Debug, Clone)]
pub struct ActiveSession {
    /// Session id.
    pub id: i64,
    /// Its user.
    pub user: User,
    /// Last use was over a minute ago: extend it with [`Store::touch_session`].
    pub stale: bool,
    /// Waiting for the second step.
    pub mfa_pending: bool,
    /// Seconds since the second step was last passed in this session.
    pub mfa_age_seconds: Option<i64>,
}

/// One of a user's sessions, for their list of signed-in browsers.
#[derive(Debug, Clone)]
pub struct SessionRow {
    /// Session id.
    pub id: i64,
    /// Signed in at (UTC, RFC 3339).
    pub created_at: String,
    /// Last used (kept to the minute).
    pub last_seen_at: String,
    /// Address it was created from.
    pub source_ip: Option<IpAddr>,
    /// The browser's user agent.
    pub user_agent: Option<String>,
}

/// Creates a session; returns its id.
pub async fn insert(conn: &mut PgConnection, new: &NewSession<'_>) -> Result<i64, StoreError> {
    let ip = new.source_ip.map(ipnet::IpNet::from);
    let id = sqlx::query_scalar!(
        "INSERT INTO sessions (token_hash, user_id, token_version, expires_at, source_ip, user_agent,
                               mfa_pending, mfa_at)
         VALUES ($1, $2, $3, now() + make_interval(secs => $4::bigint::double precision), $5, $6,
                 $7, CASE WHEN $8 THEN now() END)
         RETURNING id",
        new.token_hash.as_slice(),
        new.user_id,
        new.token_version,
        new.ttl_seconds,
        ip,
        new.user_agent,
        new.mfa_pending,
        new.mfa_done,
    )
    .fetch_one(&mut *conn)
    .await?;
    Ok(id)
}

impl Store {
    /// The session for a token hash, if it is still valid: not expired,
    /// used within `idle_seconds` (0 = no idle limit), user enabled and
    /// `token_version` unchanged.
    pub async fn active_session(
        &self,
        token_hash: &[u8; 32],
        idle_seconds: i64,
    ) -> Result<Option<ActiveSession>, StoreError> {
        let row = sqlx::query!(
            r#"SELECT s.id AS session_id, s.last_seen_at < now() - interval '1 minute' AS "stale!",
                      s.mfa_pending,
                      floor(extract(epoch FROM now() - s.mfa_at))::bigint AS mfa_age_seconds,
                      u.id, u.username, u.display_name, u.email, u.source,
                      u.must_change_password, u.disabled, u.token_version, u.second_step_required
               FROM sessions s JOIN users u ON u.id = s.user_id
               WHERE s.token_hash = $1
                 AND s.expires_at > now()
                 AND ($2::bigint = 0 OR s.last_seen_at > now() - make_interval(secs => $2::bigint::double precision))
                 AND s.token_version = u.token_version
                 AND NOT u.disabled"#,
            token_hash.as_slice(),
            idle_seconds,
        )
        .fetch_optional(self.pool())
        .await?;
        Ok(row.map(|r| ActiveSession {
            id: r.session_id,
            stale: r.stale,
            mfa_pending: r.mfa_pending,
            mfa_age_seconds: r.mfa_age_seconds,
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

    /// Marks a session as used now and, with `ttl_seconds`, extends it by
    /// that.
    pub async fn touch_session(&self, id: i64, ttl_seconds: Option<i64>) -> Result<(), StoreError> {
        sqlx::query!(
            "UPDATE sessions SET last_seen_at = now(),
                    expires_at = coalesce(now() + make_interval(secs => $2::bigint::double precision), expires_at)
             WHERE id = $1",
            id,
            ttl_seconds,
        )
        .execute(self.pool())
        .await?;
        Ok(())
    }

    /// Records that the second step was passed again in this session
    /// (step-up).
    pub async fn mark_session_mfa(&self, id: i64) -> Result<(), StoreError> {
        sqlx::query!("UPDATE sessions SET mfa_at = now() WHERE id = $1", id)
            .execute(self.pool())
            .await?;
        Ok(())
    }

    /// A user's sessions that are still valid and past the second step,
    /// last used first.
    pub async fn user_sessions(
        &self,
        user_id: i64,
        idle_seconds: i64,
    ) -> Result<Vec<SessionRow>, StoreError> {
        let rows = sqlx::query!(
            r#"SELECT s.id, s.source_ip, s.user_agent,
                      to_char(s.created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS "created_at!",
                      to_char(s.last_seen_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS "last_seen_at!"
               FROM sessions s JOIN users u ON u.id = s.user_id
               WHERE s.user_id = $1
                 AND NOT s.mfa_pending
                 AND s.expires_at > now()
                 AND ($2::bigint = 0 OR s.last_seen_at > now() - make_interval(secs => $2::bigint::double precision))
                 AND s.token_version = u.token_version
               ORDER BY s.last_seen_at DESC, s.id DESC
               LIMIT 100"#,
            user_id,
            idle_seconds,
        )
        .fetch_all(self.pool())
        .await?;
        Ok(rows
            .into_iter()
            .map(|r| SessionRow {
                id: r.id,
                created_at: r.created_at,
                last_seen_at: r.last_seen_at,
                source_ip: r.source_ip.map(|n| n.addr()),
                user_agent: r.user_agent,
            })
            .collect())
    }

    /// Whether a session could still be used, without counting as use.
    pub async fn session_is_valid(&self, id: i64, idle_seconds: i64) -> Result<bool, StoreError> {
        Ok(sqlx::query_scalar!(
            r#"SELECT EXISTS (
                   SELECT 1 FROM sessions s JOIN users u ON u.id = s.user_id
                   WHERE s.id = $1 AND NOT s.mfa_pending AND s.expires_at > now()
                     AND ($2::bigint = 0 OR s.last_seen_at > now() - make_interval(secs => $2::bigint::double precision))
                     AND s.token_version = u.token_version AND NOT u.disabled) AS "valid!""#,
            id,
            idle_seconds,
        )
        .fetch_one(self.pool())
        .await?)
    }

    /// Ends one session if it belongs to the user.
    pub async fn delete_own_session(&self, user_id: i64, id: i64) -> Result<bool, StoreError> {
        let done = sqlx::query!("DELETE FROM sessions WHERE id = $1 AND user_id = $2", id, user_id)
            .execute(self.pool())
            .await?;
        Ok(done.rows_affected() == 1)
    }

    /// Ends every session of a user but one; returns how many.
    pub async fn delete_other_sessions(&self, user_id: i64, keep: i64) -> Result<u64, StoreError> {
        let done = sqlx::query!(
            "DELETE FROM sessions WHERE user_id = $1 AND id <> $2",
            user_id,
            keep
        )
        .execute(self.pool())
        .await?;
        Ok(done.rows_affected())
    }

    /// Ends one session.
    pub async fn delete_session(&self, id: i64) -> Result<(), StoreError> {
        sqlx::query!("DELETE FROM sessions WHERE id = $1", id)
            .execute(self.pool())
            .await?;
        Ok(())
    }

    /// Ends every session of a user; returns how many there were.
    pub async fn delete_user_sessions(&self, user_id: i64) -> Result<u64, StoreError> {
        let done = sqlx::query!("DELETE FROM sessions WHERE user_id = $1", user_id)
            .execute(self.pool())
            .await?;
        Ok(done.rows_affected())
    }

    /// Removes expired sessions and those of an old `token_version`, and
    /// expired passkey challenges, reset links and invitations. Sessions idle past the timeout are
    /// refused on use and removed here once they expire.
    pub async fn purge_sessions(&self) -> Result<u64, StoreError> {
        let mut conn = self.pool().acquire().await?;
        crate::passkeys::purge_ceremonies(&mut conn).await?;
        crate::links::purge(&mut conn).await?;
        crate::agents::purge(&mut conn).await?;
        drop(conn);
        let done = sqlx::query!(
            "DELETE FROM sessions s USING users u
             WHERE u.id = s.user_id AND (s.expires_at <= now() OR s.token_version <> u.token_version)"
        )
        .execute(self.pool())
        .await?;
        Ok(done.rows_affected())
    }
}
