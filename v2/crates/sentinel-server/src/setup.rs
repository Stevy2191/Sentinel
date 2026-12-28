//! First-run setup: on a new server, `/setup` creates the first admin (a
//! local account; never Active Directory) and signs them in. That account
//! needs only its password; a second step can be turned on later, as for
//! everyone in Users and roles. The remaining steps (server basics, first
//! devices, alerts) can each be skipped.
//!
//! Creating the admin needs the **setup code** the server prints to its
//! log while no account exists, so whoever reaches a fresh server first
//! cannot claim it. The code is replaced after five wrong tries (the new
//! one is logged), and `sentinel-server setup-code` prints a fresh one.
//! Developer notes: `v2/docs/dev/first-run-setup.md`; user-facing:
//! `v2/help/first-run-setup.md`.

use secrecy::SecretString;
use sentinel_store::audit::{self, Actor, AuditEvent, Origin, Outcome};
use sentinel_store::first_run;
use sentinel_store::users::User;
use sentinel_store::{Store, StoreError};
use serde::Serialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use utoipa::ToSchema;

use crate::accounts::{AccountError, Accounts, NewAccount};
use crate::folders::{FolderError, Folders};
use crate::settings::{SettingDef, Settings, SettingsError};

/// Wrong setup codes before the code is replaced.
pub const MAX_CODE_FAILURES: i32 = 5;

/// Letters for setup codes: no 0/O, 1/I/L, so they read back easily.
const ALPHABET: &[u8] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789";

/// Where setup stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum SetupStep {
    /// No account yet: create the first admin (needs the setup code).
    Account,
    /// The admin exists; the optional steps are not finished. Only that
    /// admin, signed in, can do them.
    Continue,
    /// Done: `/setup` is closed.
    Done,
}

/// Why a setup action was refused. Messages are shown to people.
#[derive(Debug, thiserror::Error)]
pub enum SetupError {
    /// The first admin already exists.
    #[error("This Sentinel is already set up. Sign in instead.")]
    Closed,
    /// The setup code is wrong (or was replaced).
    #[error(
        "The setup code is wrong. Find the current one in the server's log, or run \
         `sentinel-server setup-code`."
    )]
    WrongCode,
    /// Only the first admin finishes setup.
    #[error("Only the account created in setup can finish it.")]
    NotSetupAdmin,
    /// The account could not be created.
    #[error(transparent)]
    Account(#[from] AccountError),
    /// A value is wrong: (field, message).
    #[error("{1}")]
    Invalid(&'static str, String),
    /// Randomness failed.
    #[error("no randomness: {0}")]
    Random(String),
    /// Database failure.
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl From<sqlx::Error> for SetupError {
    fn from(e: sqlx::Error) -> Self {
        Self::Store(e.into())
    }
}

/// A new setup code, like `K7QM-3XPA`.
fn new_code() -> Result<String, SetupError> {
    let mut bytes = [0u8; 8];
    getrandom::fill(&mut bytes).map_err(|e| SetupError::Random(e.to_string()))?;
    let mut code = String::with_capacity(9);
    for (i, b) in bytes.iter().enumerate() {
        if i == 4 {
            code.push('-');
        }
        // 256 % 31 leaves a tiny bias; the code is short-lived and
        // tries are limited, so it does not matter.
        code.push(char::from(ALPHABET[usize::from(*b) % ALPHABET.len()]));
    }
    Ok(code)
}

/// The hash stored for a code: upper case, without spaces and dashes.
fn code_hash(code: &str) -> Vec<u8> {
    let normalized: String = code
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .map(|c| c.to_ascii_uppercase())
        .collect();
    Sha256::digest(normalized.as_bytes()).to_vec()
}

/// The first admin's details.
#[derive(Debug)]
pub struct AdminInput<'a> {
    /// The setup code from the server's log.
    pub code: &'a str,
    /// Sign-in name.
    pub username: &'a str,
    /// Name shown in the UI.
    pub display_name: &'a str,
    /// Email (for alerts and password reset).
    pub email: Option<&'a str>,
    /// Password.
    pub password: &'a SecretString,
}

/// Server basics (step 2); each value left out is not changed.
#[derive(Debug, Default)]
pub struct BasicsInput {
    /// Name shown in the title bar and in messages.
    pub server_name: Option<String>,
    /// The address people and agents use to reach Sentinel.
    pub external_url: Option<String>,
    /// Time zone for "All hosts" (folders and sites can differ).
    pub time_zone: Option<String>,
}

/// The setup service.
#[derive(Debug, Clone)]
pub struct Setup {
    store: Store,
}

fn actor() -> Actor {
    Actor::system("first-run setup")
}

impl Setup {
    /// The service on this database.
    pub fn new(store: Store) -> Self {
        Self { store }
    }

    /// Where setup stands.
    pub async fn step(&self) -> Result<SetupStep, SetupError> {
        let mut conn = self.store.pool().acquire().await?;
        let s = first_run::get(&mut conn, false).await?;
        Ok(if s.completed {
            SetupStep::Done
        } else if s.account_created || s.any_users {
            SetupStep::Continue
        } else {
            SetupStep::Account
        })
    }

    /// Makes a fresh setup code while no account exists, replacing the
    /// old one. Returns `None` once the first admin exists.
    pub async fn new_code(&self) -> Result<Option<String>, SetupError> {
        let mut tx = self.store.pool().begin().await?;
        let s = first_run::get(&mut tx, true).await?;
        if s.account_created || s.any_users {
            return Ok(None);
        }
        let code = new_code()?;
        first_run::set_code(&mut tx, &code_hash(&code)).await?;
        tx.commit().await?;
        Ok(Some(code))
    }

    /// Checks the setup code, and that there is no account yet; holds the row
    /// lock. A wrong code is audited as `action`.
    async fn with_code(
        &self,
        code: &str,
        action: &'static str,
        origin: &Origin,
    ) -> Result<sqlx::Transaction<'static, sqlx::Postgres>, SetupError> {
        let mut tx = self.store.pool().begin().await?;
        let s = first_run::get(&mut tx, true).await?;
        if s.account_created || s.any_users {
            return Err(SetupError::Closed);
        }
        let right = s
            .code_hash
            .as_deref()
            .is_some_and(|h| h == code_hash(code).as_slice());
        if right {
            return Ok(tx);
        }
        let failures = first_run::add_failed_code(&mut tx).await?;
        audit::audit(
            &mut tx,
            &actor(),
            origin,
            &AuditEvent {
                action,
                outcome: Outcome::Denied,
                target: None,
                detail: json!({ "reason": "wrong setup code" }),
            },
        )
        .await?;
        if failures >= MAX_CODE_FAILURES {
            let code = new_code()?;
            first_run::set_code(&mut tx, &code_hash(&code)).await?;
            tracing::warn!(
                setup_code = %code,
                "too many wrong setup codes; this is the new code for /setup"
            );
        }
        tx.commit().await?;
        Err(SetupError::WrongCode)
    }

    /// Whether whoever has `code` may restore a backup instead of creating
    /// the first admin. The same limits as for that.
    pub async fn may_restore(&self, code: &str, origin: &Origin) -> Result<(), SetupError> {
        let mut tx = self.with_code(code, "backup.upload", origin).await?;
        audit::audit(
            &mut tx,
            &actor(),
            origin,
            &AuditEvent {
                action: "backup.upload",
                outcome: Outcome::Success,
                target: None,
                detail: json!({}),
            },
        )
        .await?;
        tx.commit().await?;
        Ok(())
    }

    /// Refuses once there is an account.
    pub async fn still_empty(&self) -> Result<(), SetupError> {
        match self.step().await? {
            SetupStep::Account => Ok(()),
            _ => Err(SetupError::Closed),
        }
    }

    /// Creates the first admin. Refused once any account exists, or with
    /// a wrong setup code; after [`MAX_CODE_FAILURES`] wrong codes a new
    /// code replaces the current one and is written to the log.
    pub async fn create_admin(
        &self,
        accounts: &Accounts,
        input: &AdminInput<'_>,
        origin: &Origin,
    ) -> Result<User, SetupError> {
        // The row lock is held while the account is created, so a second
        // request waits and then finds setup closed.
        let mut tx = self.with_code(input.code, "setup.admin_create", origin).await?;
        let (mut user, _) = accounts
            .create_local(
                &NewAccount {
                    username: input.username,
                    display_name: input.display_name,
                    email: input.email,
                    password: input.password,
                    must_change_password: false,
                },
                &actor(),
                origin,
            )
            .await?;
        first_run::set_admin(&mut tx, user.id).await?;
        sentinel_store::users::set_second_step_required(&mut tx, user.id, false).await?;
        user.second_step_required = false;
        sentinel_store::roles::set_new_user_access(&mut tx, user.id, &[sentinel_store::roles::ADMIN], &[])
            .await?;
        audit::audit(
            &mut tx,
            &actor(),
            origin,
            &AuditEvent {
                action: "setup.admin_create",
                outcome: Outcome::Success,
                target: Some(("user", &user.id.to_string())),
                detail: json!({ "username": user.username, "second_step_required": false }),
            },
        )
        .await?;
        tx.commit().await?;
        Ok(user)
    }

    /// Checks that `user` may do the optional steps: setup is not done
    /// and they are the first admin.
    async fn check_admin(&self, user: &User) -> Result<(), SetupError> {
        let mut conn = self.store.pool().acquire().await?;
        let s = first_run::get(&mut conn, false).await?;
        if s.completed {
            return Err(SetupError::Closed);
        }
        if s.admin_user_id != Some(user.id) {
            return Err(SetupError::NotSetupAdmin);
        }
        Ok(())
    }

    /// Step 2: server name, address and time zone.
    pub async fn basics(
        &self,
        settings: &Settings,
        user: &User,
        input: &BasicsInput,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<(), SetupError> {
        self.check_admin(user).await?;
        let set = |key: &'static str, field: &'static str, value: &str| {
            let def = SettingDef::find(key).ok_or(SetupError::Invalid(field, format!("{key} is unknown")));
            let value = Value::String(value.trim().to_owned());
            async move {
                settings
                    .set(def?, &value, actor, origin)
                    .await
                    .map_err(|e| match e {
                        SettingsError::Invalid { why, .. } => SetupError::Invalid(field, why),
                        SettingsError::Store(e) => SetupError::Store(e),
                        other => SetupError::Invalid(field, other.to_string()),
                    })
            }
        };
        if let Some(name) = input.server_name.as_deref() {
            if name.trim().is_empty() {
                return Err(SetupError::Invalid(
                    "server_name",
                    "Give the server a name.".to_owned(),
                ));
            }
            set("general.server_name", "server_name", name).await?;
        }
        if let Some(url) = input.external_url.as_deref() {
            set("general.external_url", "external_url", url).await?;
        }
        if let Some(tz) = input.time_zone.as_deref() {
            Folders::new(self.store.clone())
                .set_setting(
                    &crate::access::Scope::All,
                    sentinel_store::folders::ROOT,
                    "time_zone",
                    &Value::String(tz.trim().to_owned()),
                    actor,
                    origin,
                )
                .await
                .map_err(|e| match e {
                    FolderError::Invalid(_, m) => SetupError::Invalid("time_zone", m),
                    FolderError::Store(e) => SetupError::Store(e),
                    other => SetupError::Invalid("time_zone", other.to_string()),
                })?;
        }
        Ok(())
    }

    /// Ends setup (after the last step, or when the rest is skipped).
    pub async fn finish(&self, user: &User, actor: &Actor, origin: &Origin) -> Result<(), SetupError> {
        self.check_admin(user).await?;
        let mut tx = self.store.pool().begin().await?;
        first_run::complete(&mut tx).await?;
        audit::audit(
            &mut tx,
            actor,
            origin,
            &AuditEvent {
                action: "setup.finish",
                outcome: Outcome::Success,
                target: None,
                detail: json!({}),
            },
        )
        .await?;
        tx.commit().await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_readable_and_forgiving() {
        let code = new_code().unwrap_or_default();
        assert_eq!(code.len(), 9);
        assert_eq!(code.as_bytes()[4], b'-');
        assert!(code.bytes().filter(|b| *b != b'-').all(|b| ALPHABET.contains(&b)));
        assert_eq!(code_hash("K7QM-3XPA"), code_hash(" k7qm3xpa "));
        assert_ne!(code_hash("K7QM-3XPA"), code_hash("K7QM-3XPB"));
    }
}
