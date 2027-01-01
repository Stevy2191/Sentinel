//! Invitations and self-service password reset: one-use links sent by
//! email.
//!
//! - An invitation holds the account to create. Accepting it claims the
//!   invitation and creates the account in one transaction, so a link
//!   cannot make two accounts (#19). The new user then signs in and sets
//!   up their second step as usual.
//! - A reset link sets a new password for a local account and ends every
//!   session (#81). It never skips the second step.
//!
//! Tokens are 256-bit random; only their SHA-256 is stored. Links are
//! built from `general.external_url` only, never from the request's `Host`
//! (which a client controls), and put the token after `#` so it is not
//! sent to the server or written to proxy logs when the page loads.
//! Developer notes: `v2/docs/dev/invitations.md`.

use std::net::IpAddr;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use secrecy::SecretString;
use sentinel_store::StoreError;
use sentinel_store::audit::{self, Actor, ActorKind, AuditEvent, Change, ChangeAction, Origin, Outcome};
use sentinel_store::links::{self, Invitation, NewInvitation};
use sentinel_store::roles;
use sentinel_store::users::{self, EMAIL_TAKEN, NewLocalUser, USERNAME_TAKEN, User};
use serde_json::json;
use sha2::{Digest, Sha256};

use super::breach::BreachStatus;
use super::password::PasswordProblem;
use super::{AccountError, Accounts, PASSWORD_HISTORY, valid_email, valid_username};
use crate::mail::{Email, MailError};
use crate::settings::SettingDef;

/// How long an invitation link works.
pub const INVITATION_DAYS: i64 = 7;
/// How long a reset link works.
pub const RESET_MINUTES: i64 = 60;
/// Reset links one account may get per hour.
pub const RESETS_PER_USER_HOUR: i64 = 3;
/// Reset links that may be sent per hour for requests from one address.
pub const RESETS_PER_IP_HOUR: i64 = 10;

/// Why an invitation or reset did not happen. Messages are shown to people.
#[derive(Debug, thiserror::Error)]
pub enum LinkError {
    /// Email or the external URL is not set up.
    #[error("{0}")]
    NotConfigured(String),
    /// The link is wrong, used, revoked or expired.
    #[error("This link is not valid any more. It may have expired or been used already; ask for a new one.")]
    InvalidLink,
    /// The email could not be sent.
    #[error(transparent)]
    Mail(#[from] MailError),
    /// The account change was refused (rules, names taken, database).
    #[error(transparent)]
    Account(#[from] AccountError),
}

impl From<StoreError> for LinkError {
    fn from(e: StoreError) -> Self {
        Self::Account(e.into())
    }
}

/// An invitation to send.
#[derive(Debug, Clone, Copy)]
pub struct NewInvite<'a> {
    /// Sign-in name the account will get.
    pub username: &'a str,
    /// Name shown in the UI (may be empty).
    pub display_name: &'a str,
    /// Where to send it.
    pub email: &'a str,
    /// The roles the account gets (checked by the caller; not empty).
    pub role_ids: &'a [i64],
    /// The folders it is limited to (checked by the caller; empty:
    /// everywhere).
    pub scope_folder_ids: &'a [i64],
}

/// A new link token and the hash to store.
fn new_token() -> Result<(String, [u8; 32]), AccountError> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| AccountError::Random(e.to_string()))?;
    let token = URL_SAFE_NO_PAD.encode(bytes);
    let hash = token_hash(&token);
    Ok((token, hash))
}

/// The stored hash of a token as typed (surrounding spaces ignored).
pub fn token_hash(token: &str) -> [u8; 32] {
    Sha256::digest(token.trim().as_bytes()).into()
}

impl Accounts {
    /// The address links point to. Refused when not set: building it from
    /// the request would let a client choose where the link goes.
    async fn link_base(&self) -> Result<String, LinkError> {
        let def = SettingDef::find("general.external_url")
            .ok_or_else(|| LinkError::NotConfigured("general.external_url is not registered".to_owned()))?;
        let v = self
            .settings
            .get(def)
            .await
            .map_err(|e| MailError::Settings(e.to_string()))?;
        v.as_str()
            .filter(|s| !s.is_empty())
            .map(|s| s.trim_end_matches('/').to_owned())
            .ok_or_else(|| {
                LinkError::NotConfigured(
                    "Set the external URL (general.external_url) first: links in emails point there."
                        .to_owned(),
                )
            })
    }

    /// Whether invitations and reset emails can be sent (email and the
    /// external URL are set up).
    pub async fn links_available(&self) -> Result<(), LinkError> {
        self.link_base().await?;
        if !self.mailer.is_configured(&self.settings).await? {
            return Err(MailError::NotConfigured(crate::mail::NOT_SET_UP.to_owned()).into());
        }
        Ok(())
    }

    /// Invites someone: stores the invitation and emails the link. If the
    /// email cannot be sent, nothing is stored. An earlier open invitation
    /// to the same address stops working. Returns the invitation id.
    pub async fn invite(
        &self,
        new: &NewInvite<'_>,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<i64, LinkError> {
        let username = new.username.trim();
        if !valid_username(username) {
            return Err(AccountError::InvalidUsername.into());
        }
        let email = new.email.trim();
        if !valid_email(email) {
            return Err(AccountError::InvalidEmail.into());
        }
        let display_name = new.display_name.trim();
        if display_name.chars().count() > 128 || display_name.chars().any(char::is_control) {
            return Err(AccountError::InvalidDisplayName.into());
        }
        let base = self.link_base().await?;
        let (token, hash) = new_token()?;

        let mut tx = self.store.pool().begin().await.map_err(StoreError::from)?;
        match links::invitation_conflict(&mut tx, username, email).await? {
            Some("username") => return Err(AccountError::UsernameTaken.into()),
            Some(_) => return Err(AccountError::EmailTaken.into()),
            None => {}
        }
        let id = links::insert_invitation(
            &mut tx,
            &NewInvitation {
                token_hash: &hash,
                username,
                display_name,
                email,
                invited_by: actor.id,
                ttl_seconds: INVITATION_DAYS * 24 * 3600,
                role_ids: new.role_ids,
                scope_folder_ids: new.scope_folder_ids,
            },
        )
        .await?;
        audit::audit(
            &mut tx,
            actor,
            origin,
            &AuditEvent {
                action: "invitation.create",
                outcome: Outcome::Success,
                target: Some(("invitation", &id.to_string())),
                detail: json!({ "username": username, "email": email }),
            },
        )
        .await?;
        let inviter = if actor.name.is_empty() {
            "An administrator"
        } else {
            &actor.name
        };
        let body = format!(
            "{inviter} invited you to Sentinel. Your user name is {username}.\n\n\
             To choose your password, open this link within {INVITATION_DAYS} days:\n\n\
             {base}/invite#token={token}\n\n\
             After that, Sentinel asks you to set up two-step sign-in (an authenticator app or \
             a passkey).\n\n\
             If you did not expect this invitation, ignore this email.\n"
        );
        // Send before committing: a failed send leaves no invitation behind.
        self.mailer
            .send(
                &self.settings,
                Email {
                    to: email.to_owned(),
                    subject: "You are invited to Sentinel".to_owned(),
                    body,
                    html: None,
                    attachments: Vec::new(),
                },
            )
            .await?;
        tx.commit().await.map_err(StoreError::from)?;
        Ok(id)
    }

    /// The open invitation a link token belongs to (for the "choose your
    /// password" page).
    pub async fn invitation(&self, token: &str) -> Result<Option<Invitation>, LinkError> {
        let mut conn = self.store.pool().acquire().await.map_err(StoreError::from)?;
        Ok(links::open_invitation(&mut conn, &token_hash(token)).await?)
    }

    /// Accepts an invitation: checks the password, then claims the
    /// invitation and creates the local account in one transaction.
    pub async fn accept_invitation(
        &self,
        token: &str,
        password: &SecretString,
        origin: &Origin,
    ) -> Result<(User, BreachStatus), LinkError> {
        let hash = token_hash(token);
        let invitation = self.invitation(token).await?.ok_or(LinkError::InvalidLink)?;
        let (problems, status) = self.check_new_password(&invitation.username, password).await;
        if !problems.is_empty() {
            return Err(AccountError::Password(problems).into());
        }
        let password_hash = self.hasher.hash(password).await.map_err(AccountError::from)?;

        let mut tx = self.store.pool().begin().await.map_err(StoreError::from)?;
        let invitation = links::claim_invitation(&mut tx, &hash)
            .await?
            .ok_or(LinkError::InvalidLink)?;
        let inserted = users::insert_local(
            &mut tx,
            &NewLocalUser {
                username: &invitation.username,
                display_name: &invitation.display_name,
                email: Some(&invitation.email),
                password_hash: &password_hash,
                must_change_password: false,
            },
        )
        .await;
        let id = match inserted {
            Ok(id) => id,
            Err(e) => {
                return Err(match e.unique_violation() {
                    Some(USERNAME_TAKEN) => AccountError::UsernameTaken,
                    Some(EMAIL_TAKEN) => AccountError::EmailTaken,
                    _ => e.into(),
                }
                .into());
            }
        };
        links::set_invitation_user(&mut tx, invitation.id, id).await?;
        // A scope folder deleted meanwhile must not widen the scope.
        let scope = &invitation.scope_folder_ids;
        if roles::existing_folders(&mut tx, scope).await? != i64::try_from(scope.len()).unwrap_or(i64::MAX) {
            return Err(LinkError::InvalidLink);
        }
        roles::set_new_user_access(&mut tx, id, &invitation.role_ids, scope).await?;
        let user = users::get(&mut tx, id).await?.ok_or(AccountError::NotFound)?;
        let actor = Actor::user(id, &user.username);
        audit::record_change(
            &mut tx,
            &actor,
            origin,
            &Change {
                object_type: "user",
                object_id: &id.to_string(),
                action: ChangeAction::Create,
                before: None,
                after: Some(json!(user)),
            },
        )
        .await?;
        audit::audit(
            &mut tx,
            &actor,
            origin,
            &AuditEvent {
                action: "invitation.accept",
                outcome: Outcome::Success,
                target: Some(("invitation", &invitation.id.to_string())),
                detail: json!({ "user_id": id }),
            },
        )
        .await?;
        tx.commit().await.map_err(StoreError::from)?;
        Ok((user, status))
    }

    /// Revokes an open invitation. Returns false if there was none.
    pub async fn revoke_invitation(
        &self,
        id: i64,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<bool, LinkError> {
        let mut tx = self.store.pool().begin().await.map_err(StoreError::from)?;
        if !links::revoke_invitation(&mut tx, id).await? {
            return Ok(false);
        }
        audit::audit(
            &mut tx,
            actor,
            origin,
            &AuditEvent {
                action: "invitation.revoke",
                outcome: Outcome::Success,
                target: Some(("invitation", &id.to_string())),
                detail: json!({}),
            },
        )
        .await?;
        tx.commit().await.map_err(StoreError::from)?;
        Ok(true)
    }

    /// "Forgot your password?": emails a reset link if `login` (a user name
    /// or email, any case) is a local, enabled account with an email, and
    /// the hourly limits allow. Says nothing either way, so the answer
    /// cannot tell whether an account exists; every request is audited.
    pub async fn request_password_reset(
        &self,
        login: &str,
        ip: Option<IpAddr>,
        origin: &Origin,
    ) -> Result<(), LinkError> {
        let login = login.trim();
        let base = self.link_base().await?;
        let mut conn = self.store.pool().acquire().await.map_err(StoreError::from)?;
        let user = if login.is_empty() || login.chars().count() > 254 {
            None
        } else {
            links::resettable_user(&mut conn, login).await?
        };
        let Some(user) = user else {
            let shown = if valid_username(login) || valid_email(login) {
                login
            } else {
                "(not a user name)"
            };
            let actor = Actor {
                kind: ActorKind::User,
                id: None,
                name: shown.chars().take(254).collect(),
            };
            self.audit_reset(&mut conn, &actor, origin, Outcome::Failure, "no_such_account")
                .await?;
            return Ok(());
        };
        let actor = Actor::user(user.id, &user.username);
        let (for_user, for_ip) = links::recent_resets(&mut conn, user.id, ip).await?;
        if for_user >= RESETS_PER_USER_HOUR || for_ip >= RESETS_PER_IP_HOUR {
            self.audit_reset(&mut conn, &actor, origin, Outcome::Denied, "rate_limited")
                .await?;
            return Ok(());
        }
        let Some(email) = user.email.clone() else {
            return Ok(());
        };
        let (token, hash) = new_token()?;
        links::insert_reset(&mut conn, user.id, &hash, ip, RESET_MINUTES * 60).await?;
        self.audit_reset(&mut conn, &actor, origin, Outcome::Success, "sent")
            .await?;
        drop(conn);
        let from = ip.map_or_else(String::new, |ip| format!(" from the address {ip}"));
        let body = format!(
            "Someone{from} asked to reset the Sentinel password of {username}.\n\n\
             To choose a new password, open this link within {RESET_MINUTES} minutes:\n\n\
             {base}/reset-password#token={token}\n\n\
             Changing the password signs you out everywhere. Signing in still needs your second \
             step (authenticator app or passkey).\n\n\
             If you did not ask for this, ignore this email: your password stays as it is.\n",
            username = user.username,
        );
        self.mailer
            .send(
                &self.settings,
                Email {
                    to: email,
                    subject: "Reset your Sentinel password".to_owned(),
                    body,
                    html: None,
                    attachments: Vec::new(),
                },
            )
            .await?;
        Ok(())
    }

    async fn audit_reset(
        &self,
        conn: &mut sqlx::PgConnection,
        actor: &Actor,
        origin: &Origin,
        outcome: Outcome,
        reason: &str,
    ) -> Result<(), StoreError> {
        let target = actor.id.map(|id| id.to_string());
        audit::audit(
            conn,
            actor,
            origin,
            &AuditEvent {
                action: "auth.password_reset_request",
                outcome,
                target: target.as_deref().map(|id| ("user", id)),
                detail: json!({ "reason": reason }),
            },
        )
        .await?;
        Ok(())
    }

    /// The account a reset link is for (for the "choose a new password"
    /// page).
    pub async fn reset_link_user(&self, token: &str) -> Result<Option<User>, LinkError> {
        let mut conn = self.store.pool().acquire().await.map_err(StoreError::from)?;
        Ok(links::reset_user(&mut conn, &token_hash(token)).await?)
    }

    /// Sets a new password from a reset link. The password must meet every
    /// rule (including no reuse); only then is the link used up. Every
    /// session of the account ends and the password lockout clears.
    pub async fn finish_password_reset(
        &self,
        token: &str,
        password: &SecretString,
        origin: &Origin,
    ) -> Result<User, LinkError> {
        let hash = token_hash(token);
        let user = self.reset_link_user(token).await?.ok_or(LinkError::InvalidLink)?;
        let (mut problems, _) = self.check_new_password(&user.username, password).await;
        if !problems.is_empty() {
            return Err(AccountError::Password(problems).into());
        }
        let password_hash = self.hasher.hash(password).await.map_err(AccountError::from)?;

        let mut tx = self.store.pool().begin().await.map_err(StoreError::from)?;
        let recent = users::password_hashes_for_update(&mut tx, user.id, PASSWORD_HISTORY).await?;
        if self
            .hasher
            .matches_any(password, &recent)
            .await
            .map_err(AccountError::from)?
        {
            problems.push(PasswordProblem::Reused);
            return Err(AccountError::Password(problems).into());
        }
        if links::claim_reset(&mut tx, &hash).await? != Some(user.id) {
            return Err(LinkError::InvalidLink);
        }
        users::set_password(&mut tx, user.id, &password_hash, false, PASSWORD_HISTORY).await?;
        // An administrator can have the link sent elsewhere, by changing the
        // address first.
        sentinel_store::user_credentials::forget(&mut tx, user.id).await?;
        let actor = Actor::user(user.id, &user.username);
        audit::audit(
            &mut tx,
            &actor,
            origin,
            &AuditEvent {
                action: "auth.password_reset",
                outcome: Outcome::Success,
                target: Some(("user", &user.id.to_string())),
                detail: json!({}),
            },
        )
        .await?;
        tx.commit().await.map_err(StoreError::from)?;
        Ok(user)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_are_long_random_and_hashed_trimmed() -> Result<(), AccountError> {
        let (a, ha) = new_token()?;
        let (b, _) = new_token()?;
        assert_ne!(a, b);
        assert_eq!(a.len(), 43);
        assert_eq!(token_hash(&format!(" {a}\n")), ha);
        Ok(())
    }
}
