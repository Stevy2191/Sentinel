//! The second sign-in step: setting up an authenticator app, checking its
//! codes (each code works once) and recovery codes, with lockout after
//! [`LOCK_AFTER_MFA_FAILURES`] wrong codes in a row. Developer notes:
//! `v2/docs/dev/mfa.md`.

use sentinel_store::StoreError;
use sentinel_store::audit::{self, Actor, AuditEvent, Origin, Outcome};
use sentinel_store::mfa;
use sentinel_store::users::{self, User};
use serde::Serialize;
use serde_json::json;
use zeroize::Zeroizing;

use super::totp;
use super::{AccountError, Accounts, LOCK_SECONDS};

/// Wrong codes in a row that lock an account.
pub const LOCK_AFTER_MFA_FAILURES: i32 = 5;

/// What the user typed as the second step.
#[derive(Debug, Clone, Copy)]
pub enum SecondStep<'a> {
    /// A 6-digit code from the authenticator app.
    Code(&'a str),
    /// One of the recovery codes.
    RecoveryCode(&'a str),
}

/// The result of a second-step check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MfaCheck {
    /// Passed.
    Ok,
    /// Wrong, already used, or no authenticator set up.
    Failed,
    /// Locked after too many failures; for this many more seconds.
    Locked(i64),
}

/// A user's MFA state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, utoipa::ToSchema)]
pub struct MfaStatus {
    /// An authenticator app is set up.
    pub authenticator: bool,
    /// Passkeys set up.
    pub passkeys: i64,
    /// Unused recovery codes left.
    pub recovery_codes_left: i64,
}

/// A new authenticator secret to show once (as a QR code and as text).
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct TotpSetup {
    /// The secret in base32, for typing in by hand.
    pub secret: String,
    /// The `otpauth://` link to show as a QR code.
    pub otpauth_uri: String,
}

fn context(user_id: i64) -> String {
    format!("mfa_totp:{user_id}")
}

impl Accounts {
    /// Whether the user has set up an authenticator, and recovery codes left.
    pub async fn mfa_status(&self, user_id: i64) -> Result<MfaStatus, AccountError> {
        let mut conn = self.store.pool().acquire().await.map_err(StoreError::from)?;
        let authenticator = mfa::totp(&mut conn, user_id).await?.is_some_and(|t| t.confirmed);
        let recovery_codes_left = mfa::recovery_codes_left(&mut conn, user_id).await?;
        let passkeys = sentinel_store::passkeys::count(&mut conn, user_id).await?;
        Ok(MfaStatus {
            authenticator,
            passkeys,
            recovery_codes_left,
        })
    }

    /// Starts setting up an authenticator app at sign-in: a new secret,
    /// stored sealed and unconfirmed until [`Accounts::confirm_totp`].
    /// Refused (`None`) once a second step exists: a confirmed authenticator
    /// (replacing it is an admin reset) or a passkey (else setting one up
    /// would skip the passkey).
    pub async fn begin_totp(&self, user: &User) -> Result<Option<TotpSetup>, AccountError> {
        let secret = Zeroizing::new(totp::new_secret().map_err(|e| AccountError::Random(e.to_string()))?);
        let sealed = self
            .settings
            .keys()
            .seal(&context(user.id), secret.as_slice())
            .map_err(|e| AccountError::Random(e.to_string()))?;
        let mut conn = self.store.pool().acquire().await.map_err(StoreError::from)?;
        if sentinel_store::passkeys::count(&mut conn, user.id).await? > 0 {
            return Ok(None);
        }
        if !mfa::begin_totp(&mut conn, user.id, &sealed).await? {
            return Ok(None);
        }
        let b32 = totp::base32(secret.as_slice());
        Ok(Some(TotpSetup {
            otpauth_uri: totp::otpauth_uri("Sentinel", &user.username, &b32),
            secret: b32,
        }))
    }

    fn open_secret(&self, user_id: i64, sealed: &[u8]) -> Result<Zeroizing<Vec<u8>>, AccountError> {
        self.settings
            .keys()
            .open(&context(user_id), sealed)
            .map_err(|e| AccountError::Random(e.to_string()))
    }

    /// Finishes setting up the authenticator with a code from it. Returns
    /// new recovery codes to show once, or `None` if the code was wrong.
    pub async fn confirm_totp(
        &self,
        user: &User,
        code: &str,
        origin: &Origin,
    ) -> Result<Option<Vec<String>>, AccountError> {
        let actor = Actor::user(user.id, &user.username);
        let mut tx = self.store.pool().begin().await.map_err(StoreError::from)?;
        users::lock(&mut tx, user.id).await?;
        if sentinel_store::passkeys::count(&mut tx, user.id).await? > 0 {
            return Err(AccountError::SecondStepExists);
        }
        let Some(record) = mfa::totp(&mut tx, user.id).await?.filter(|t| !t.confirmed) else {
            return Ok(None);
        };
        let secret = self.open_secret(user.id, &record.secret_sealed)?;
        let Some(step) = totp::matching_step(&secret, code, totp::now_unix()) else {
            return Ok(None);
        };
        let step = i64::try_from(step).unwrap_or(i64::MAX);
        if !mfa::confirm_totp(&mut tx, user.id, step).await? {
            return Ok(None);
        }
        let (codes, hashes) = totp::new_recovery_codes().map_err(|e| AccountError::Random(e.to_string()))?;
        mfa::replace_recovery_codes(&mut tx, user.id, &hashes).await?;
        audit::audit(
            &mut tx,
            &actor,
            origin,
            &AuditEvent {
                action: "auth.mfa_enrolled",
                outcome: Outcome::Success,
                target: Some(("user", &user.id.to_string())),
                detail: json!({ "method": "authenticator" }),
            },
        )
        .await?;
        tx.commit().await.map_err(StoreError::from)?;
        Ok(Some(codes))
    }

    /// Starts adding or replacing the authenticator app of a signed-in user
    /// (the caller asks for a recent second step first). The current app
    /// keeps working until [`Self::confirm_authenticator_change`].
    pub async fn begin_authenticator_change(&self, user: &User) -> Result<TotpSetup, AccountError> {
        let secret = Zeroizing::new(totp::new_secret().map_err(|e| AccountError::Random(e.to_string()))?);
        let sealed = self
            .settings
            .keys()
            .seal(&context(user.id), secret.as_slice())
            .map_err(|e| AccountError::Random(e.to_string()))?;
        let mut tx = self.store.pool().begin().await.map_err(StoreError::from)?;
        users::lock(&mut tx, user.id).await?;
        if !mfa::begin_replacement(&mut tx, user.id, &sealed).await? {
            mfa::begin_totp(&mut tx, user.id, &sealed).await?;
        }
        tx.commit().await.map_err(StoreError::from)?;
        let b32 = totp::base32(secret.as_slice());
        Ok(TotpSetup {
            otpauth_uri: totp::otpauth_uri("Sentinel", &user.username, &b32),
            secret: b32,
        })
    }

    /// Puts the new authenticator app in use, given a code from it. False
    /// if the code is wrong or none was started. Recovery codes stay.
    pub async fn confirm_authenticator_change(
        &self,
        user: &User,
        code: &str,
        origin: &Origin,
    ) -> Result<bool, AccountError> {
        let mut tx = self.store.pool().begin().await.map_err(StoreError::from)?;
        users::lock(&mut tx, user.id).await?;
        let replacement = mfa::replacement(&mut tx, user.id).await?;
        let replaced = replacement.is_some();
        let sealed = match replacement {
            Some(sealed) => sealed,
            None => match mfa::totp(&mut tx, user.id).await?.filter(|t| !t.confirmed) {
                Some(record) => record.secret_sealed,
                None => return Ok(false),
            },
        };
        let secret = self.open_secret(user.id, &sealed)?;
        let Some(step) = totp::matching_step(&secret, code, totp::now_unix()) else {
            return Ok(false);
        };
        let step = i64::try_from(step).unwrap_or(i64::MAX);
        let done = if replaced {
            mfa::confirm_replacement(&mut tx, user.id, step).await?
        } else {
            mfa::confirm_totp(&mut tx, user.id, step).await?
        };
        if !done {
            return Ok(false);
        }
        audit::audit(
            &mut tx,
            &Actor::user(user.id, &user.username),
            origin,
            &AuditEvent {
                action: "auth.mfa_enrolled",
                outcome: Outcome::Success,
                target: Some(("user", &user.id.to_string())),
                detail: json!({ "method": "authenticator", "replaced": replaced }),
            },
        )
        .await?;
        tx.commit().await.map_err(StoreError::from)?;
        Ok(true)
    }

    /// Checks a second step. Wrong codes count toward a lockout of
    /// [`LOCK_SECONDS`] after [`LOCK_AFTER_MFA_FAILURES`] in a row; a code
    /// that was already used is refused. Every outcome is audited.
    pub async fn check_second_step(
        &self,
        user: &User,
        step: SecondStep<'_>,
        origin: &Origin,
    ) -> Result<MfaCheck, AccountError> {
        let actor = Actor::user(user.id, &user.username);
        let method = match step {
            SecondStep::Code(_) => "authenticator",
            SecondStep::RecoveryCode(_) => "recovery_code",
        };
        let mut conn = self.store.pool().acquire().await.map_err(StoreError::from)?;
        if let Some(seconds) = users::locked_for_seconds(&mut conn, user.id).await? {
            self.audit_mfa(&actor, origin, Outcome::Denied, method, "locked")
                .await?;
            return Ok(MfaCheck::Locked(seconds));
        }
        let passed = match step {
            SecondStep::Code(code) => match mfa::totp(&mut conn, user.id).await?.filter(|t| t.confirmed) {
                Some(record) => {
                    let secret = self.open_secret(user.id, &record.secret_sealed)?;
                    match totp::matching_step(&secret, code, totp::now_unix()) {
                        Some(s) => {
                            mfa::use_totp_step(&mut conn, user.id, i64::try_from(s).unwrap_or(i64::MAX))
                                .await?
                        }
                        None => false,
                    }
                }
                None => false,
            },
            SecondStep::RecoveryCode(code) => {
                mfa::use_recovery_code(&mut conn, user.id, &totp::recovery_hash(code)).await?
            }
        };
        if !passed {
            let count =
                users::record_mfa_failure(&mut conn, user.id, LOCK_AFTER_MFA_FAILURES, LOCK_SECONDS).await?;
            self.audit_mfa(&actor, origin, Outcome::Failure, method, "wrong_code")
                .await?;
            if let Some(seconds) = count.locked_for_seconds {
                self.store
                    .audit(
                        &actor,
                        origin,
                        &AuditEvent {
                            action: "auth.lockout",
                            outcome: Outcome::Success,
                            target: Some(("user", &user.id.to_string())),
                            detail: json!({ "failures": LOCK_AFTER_MFA_FAILURES, "seconds": seconds, "step": "mfa" }),
                        },
                    )
                    .await?;
            }
            return Ok(MfaCheck::Failed);
        }
        users::record_mfa_success(&mut conn, user.id).await?;
        self.audit_mfa(&actor, origin, Outcome::Success, method, "ok")
            .await?;
        Ok(MfaCheck::Ok)
    }

    async fn audit_mfa(
        &self,
        actor: &Actor,
        origin: &Origin,
        outcome: Outcome,
        method: &str,
        reason: &str,
    ) -> Result<(), StoreError> {
        let target = actor.id.map(|id| id.to_string());
        self.store
            .audit(
                actor,
                origin,
                &AuditEvent {
                    action: "auth.mfa",
                    outcome,
                    target: target.as_deref().map(|id| ("user", id)),
                    detail: json!({ "method": method, "reason": reason }),
                },
            )
            .await?;
        Ok(())
    }

    /// Replaces the user's recovery codes (the old ones stop working).
    /// Callers require a recent second step (step-up).
    pub async fn regenerate_recovery_codes(
        &self,
        user: &User,
        origin: &Origin,
    ) -> Result<Vec<String>, AccountError> {
        let (codes, hashes) = totp::new_recovery_codes().map_err(|e| AccountError::Random(e.to_string()))?;
        let mut tx = self.store.pool().begin().await.map_err(StoreError::from)?;
        mfa::replace_recovery_codes(&mut tx, user.id, &hashes).await?;
        audit::audit(
            &mut tx,
            &Actor::user(user.id, &user.username),
            origin,
            &AuditEvent {
                action: "auth.recovery_codes_regenerated",
                outcome: Outcome::Success,
                target: Some(("user", &user.id.to_string())),
                detail: json!({}),
            },
        )
        .await?;
        tx.commit().await.map_err(StoreError::from)?;
        Ok(codes)
    }
}
