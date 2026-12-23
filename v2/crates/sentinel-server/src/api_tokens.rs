//! API tokens (task B8, #71): a script's way in. A token belongs to one
//! user, acts as that user and is narrowed by its scope (read, write or
//! admin; see [`crate::access::TokenScope`]). Its access is the owner's
//! current access, worked out on every request, so a token never does
//! more than its owner can do now, and does nothing while its owner can
//! only look. Only the SHA-256 is stored; the token
//! is shown once. Developer notes: `v2/docs/dev/api-tokens.md`;
//! user-facing: `v2/help/api-tokens.md`.

use std::net::IpAddr;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use sentinel_store::api_tokens::{self, ApiToken, NewApiToken};
use sentinel_store::audit::{self, Actor, AuditEvent, Origin, Outcome};
use sentinel_store::users::User;
use sentinel_store::{Store, StoreError};
use serde::Serialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use utoipa::ToSchema;

use crate::access::TokenScope;

/// Every token starts with this, so secret scanners can spot one.
pub const TOKEN_PREFIX: &str = "sntl_";
/// Most working tokens one user may have.
pub const MAX_TOKENS_PER_USER: i64 = 25;
/// Longest lifetime, in days.
pub const MAX_DAYS: i32 = 365;
/// Lifetime when none is given, in days.
pub const DEFAULT_DAYS: i32 = 90;

/// Why a token request was refused. Messages are shown to people.
#[derive(Debug, thiserror::Error)]
pub enum TokenError {
    /// A field is wrong: (field, message).
    #[error("{1}")]
    Invalid(&'static str, String),
    /// The user has too many tokens.
    #[error("You have {MAX_TOKENS_PER_USER} working tokens; revoke one you no longer use first.")]
    TooMany,
    /// No such token (or not the caller's).
    #[error("The token was not found.")]
    NotFound,
    /// The system's random number source failed.
    #[error("Could not make a random token.")]
    Random(#[from] getrandom::Error),
    /// Database failure.
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl From<sqlx::Error> for TokenError {
    fn from(e: sqlx::Error) -> Self {
        Self::Store(e.into())
    }
}

/// A token as the API shows it (never the secret).
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct TokenView {
    /// Id.
    pub id: i64,
    /// Owner's user id.
    pub user_id: i64,
    /// Owner's user name.
    pub username: String,
    /// Name, e.g. `backup script`.
    pub name: String,
    /// The token's first characters, to recognize it.
    pub prefix: String,
    /// Read, write or admin.
    pub scope: TokenScope,
    /// When it was made (RFC 3339, UTC).
    pub created_at: String,
    /// When it stops working (RFC 3339, UTC).
    pub expires_at: String,
    /// Last use (RFC 3339, UTC); at most a minute out of date.
    pub last_used_at: Option<String>,
    /// Address of the last use.
    pub last_used_ip: Option<String>,
    /// False once expired (expired tokens stay listed for 30 days).
    pub active: bool,
}

impl From<ApiToken> for TokenView {
    fn from(t: ApiToken) -> Self {
        Self {
            id: t.id,
            user_id: t.user_id,
            username: t.username,
            name: t.name,
            prefix: t.prefix,
            scope: TokenScope::from_key(&t.scope).unwrap_or(TokenScope::Read),
            created_at: t.created_at,
            expires_at: t.expires_at,
            last_used_at: t.last_used_at,
            last_used_ip: t.last_used_ip,
            active: t.active,
        }
    }
}

/// A token that matched a request.
#[derive(Debug, Clone)]
pub struct Found {
    /// Token id.
    pub id: i64,
    /// Token name.
    pub name: String,
    /// Its scope.
    pub scope: TokenScope,
    /// Its owner.
    pub user: User,
}

/// SHA-256 of a token, as stored.
pub fn token_hash(token: &str) -> [u8; 32] {
    Sha256::digest(token.as_bytes()).into()
}

/// A new random token: the prefix and 256 random bits.
fn new_token() -> Result<String, getrandom::Error> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes)?;
    Ok(format!("{TOKEN_PREFIX}{}", URL_SAFE_NO_PAD.encode(bytes)))
}

/// The part of a token shown in lists (`sntl_` and 4 characters).
fn shown_prefix(token: &str) -> String {
    token.chars().take(TOKEN_PREFIX.len() + 4).collect()
}

fn check_name(name: &str) -> Result<String, TokenError> {
    let name = name.trim();
    let n = name.chars().count();
    if n == 0 || n > 64 || name.chars().any(char::is_control) {
        return Err(TokenError::Invalid(
            "name",
            "Use 1 to 64 characters for the name, such as \"backup script\".".to_owned(),
        ));
    }
    Ok(name.to_owned())
}

fn check_days(days: Option<i32>) -> Result<i32, TokenError> {
    match days.unwrap_or(DEFAULT_DAYS) {
        d @ 1..=MAX_DAYS => Ok(d),
        _ => Err(TokenError::Invalid(
            "expires_in_days",
            format!("Choose 1 to {MAX_DAYS} days; every token expires."),
        )),
    }
}

/// The API tokens service.
#[derive(Debug, Clone)]
pub struct ApiTokens {
    store: Store,
}

impl ApiTokens {
    /// The service on this database.
    pub fn new(store: Store) -> Self {
        Self { store }
    }

    /// Makes a token for `user`. Returns the token (shown once, never
    /// stored) and its view.
    pub async fn create(
        &self,
        user: &User,
        name: &str,
        scope: TokenScope,
        days: Option<i32>,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<(String, TokenView), TokenError> {
        let name = check_name(name)?;
        let days = check_days(days)?;
        let token = new_token()?;
        let mut tx = self.store.pool().begin().await?;
        // One at a time per user, so the limit holds.
        sqlx::query("SELECT id FROM users WHERE id = $1 FOR UPDATE")
            .bind(user.id)
            .execute(&mut *tx)
            .await?;
        if api_tokens::active_count(&mut tx, user.id).await? >= MAX_TOKENS_PER_USER {
            return Err(TokenError::TooMany);
        }
        let id = api_tokens::insert(
            &mut tx,
            &NewApiToken {
                user_id: user.id,
                name: &name,
                prefix: &shown_prefix(&token),
                token_hash: &token_hash(&token),
                scope: scope.key(),
                days,
            },
        )
        .await?;
        audit::audit(
            &mut tx,
            actor,
            origin,
            &AuditEvent {
                action: "api_token.create",
                outcome: Outcome::Success,
                target: Some(("api_token", &id.to_string())),
                detail: json!({ "name": name, "scope": scope.key(), "days": days, "owner": user.username }),
            },
        )
        .await?;
        let view = api_tokens::get(&mut tx, id).await?.ok_or(TokenError::NotFound)?;
        tx.commit().await?;
        Ok((token, view.into()))
    }

    /// Tokens, newest first: one user's, or everyone's with `None`.
    pub async fn list(&self, user_id: Option<i64>) -> Result<Vec<TokenView>, TokenError> {
        let mut conn = self.store.pool().acquire().await?;
        Ok(api_tokens::list(&mut conn, user_id)
            .await?
            .into_iter()
            .map(TokenView::from)
            .collect())
    }

    /// Revokes a token: the caller's own, or anyone's if `any` (an
    /// administrator). Someone else's token is "not found" otherwise.
    pub async fn revoke(
        &self,
        caller: i64,
        any: bool,
        id: i64,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<(), TokenError> {
        let mut tx = self.store.pool().begin().await?;
        let token = api_tokens::get(&mut tx, id)
            .await?
            .filter(|t| any || t.user_id == caller)
            .ok_or(TokenError::NotFound)?;
        if !api_tokens::revoke(&mut tx, id).await? {
            return Err(TokenError::NotFound);
        }
        audit::audit(
            &mut tx,
            actor,
            origin,
            &AuditEvent {
                action: "api_token.revoke",
                outcome: Outcome::Success,
                target: Some(("api_token", &id.to_string())),
                detail: json!({ "name": token.name, "owner": token.username }),
            },
        )
        .await?;
        tx.commit().await?;
        Ok(())
    }

    /// The working token presented with a request, if any, and saves its
    /// last use (at most once a minute).
    pub async fn authenticate(&self, token: &str, ip: Option<IpAddr>) -> Result<Option<Found>, TokenError> {
        if !token.starts_with(TOKEN_PREFIX) || token.len() > 128 {
            return Ok(None);
        }
        let mut conn = self.store.pool().acquire().await?;
        let Some(found) = api_tokens::find(&mut conn, &token_hash(token)).await? else {
            return Ok(None);
        };
        let Some(scope) = TokenScope::from_key(&found.scope) else {
            return Ok(None);
        };
        if found.stale {
            api_tokens::touch(&mut conn, found.id, ip).await?;
        }
        Ok(Some(Found {
            id: found.id,
            name: found.name,
            scope,
            user: found.user,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_look_right() -> Result<(), getrandom::Error> {
        let a = new_token()?;
        let b = new_token()?;
        assert_ne!(a, b);
        assert!(a.starts_with(TOKEN_PREFIX));
        assert_eq!(a.len(), TOKEN_PREFIX.len() + 43);
        assert_eq!(shown_prefix(&a).len(), 9);
        assert_eq!(token_hash(&a), token_hash(&a));
        Ok(())
    }

    #[test]
    fn input_is_checked() {
        assert!(check_name("  backup script ").is_ok_and(|n| n == "backup script"));
        assert!(check_name("").is_err() && check_name(&"x".repeat(65)).is_err());
        assert!(check_days(None).is_ok_and(|d| d == DEFAULT_DAYS));
        assert!(check_days(Some(0)).is_err() && check_days(Some(366)).is_err());
        assert!(check_days(Some(365)).is_ok());
    }
}
