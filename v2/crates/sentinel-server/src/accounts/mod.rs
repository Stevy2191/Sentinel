//! Local accounts: creating them, password rules, checking a password at
//! sign-in with lockout, and changing a password.
//!
//! Sessions (B2), MFA (B3) and roles (B6) build on this. Every outcome is
//! audited; failed sign-ins included. Developer notes:
//! `v2/docs/dev/accounts.md`; user-facing: `v2/help/local-accounts.md`.

pub mod address_limit;
pub mod breach;
pub mod links;
pub mod local;
pub mod mfa;
pub mod passkeys;
pub mod password;
pub mod preferences;
pub mod totp;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use secrecy::{ExposeSecret, SecretString};
use sentinel_store::audit::{self, Actor, ActorKind, AuditEvent, Change, ChangeAction, Origin, Outcome};
use sentinel_store::users::{self, EMAIL_TAKEN, NewLocalUser, USERNAME_TAKEN, User};
use sentinel_store::{Store, StoreError};
use serde_json::json;

use crate::directory::ActiveDirectory;
use crate::directory::sign_in::Answer;
use crate::mail::{Email, MailError, Mailer};
use crate::microsoft::Microsoft;
use crate::settings::{SettingDef, Settings};
use address_limit::{AddressLimit, Attempt, Blocked, FAILURES, WINDOW};
use breach::{BreachChecker, BreachStatus};
use password::{HashError, Hasher, PasswordProblem, local_problems};

/// Failed passwords in a row that lock an account.
pub const LOCK_AFTER_FAILURES: i32 = 10;
/// How long a lockout lasts.
pub const LOCK_SECONDS: i64 = 15 * 60;
/// For a local account outside of its networks.
const NOT_FROM_HERE: &str = "Local accounts cannot sign in from this network.";
/// With Active Directory, every "no" takes at least this long.
const SLOW_NO: std::time::Duration = std::time::Duration::from_secs(1);
/// A new password may not be any of this many recent ones (current included).
pub const PASSWORD_HISTORY: i64 = 5;

/// Why an account change was refused. Messages are shown to people.
#[derive(Debug, thiserror::Error)]
pub enum AccountError {
    /// The new password breaks a rule.
    #[error("The password does not meet the rules.")]
    Password(Vec<PasswordProblem>),
    /// User names are 1 to 64 letters, digits, `.`, `_`, `@` or `-`.
    #[error(
        "Use 1 to 64 letters, digits, dots, dashes, underscores or @ for the user name, \
         starting with a letter or digit."
    )]
    InvalidUsername,
    /// Not an email address.
    #[error("Enter an email address such as name@example.org.")]
    InvalidEmail,
    /// Display names are at most 128 characters.
    #[error("Use at most 128 characters for the name.")]
    InvalidDisplayName,
    /// Another account has this user name.
    #[error("Another account already uses this user name.")]
    UsernameTaken,
    /// Another account has this email.
    #[error("Another account already uses this email address.")]
    EmailTaken,
    /// No such user.
    #[error("The account was not found.")]
    NotFound,
    /// The account signs in through Active Directory or Microsoft.
    #[error("This account signs in through its directory; its password is not kept in Sentinel.")]
    NotLocal,
    /// A second step is already set up; pass it instead of adding one.
    #[error("A second step is already set up for this account. Use it to sign in.")]
    SecondStepExists,
    /// The name is nobody's here, and Active Directory cannot be asked.
    #[error("Active Directory cannot be reached right now. Try again in a while.")]
    DirectoryDown,
    /// Database failure.
    #[error(transparent)]
    Store(#[from] StoreError),
    /// Reading a setting failed.
    #[error(transparent)]
    Settings(#[from] crate::settings::SettingsError),
    /// Hashing failure.
    #[error(transparent)]
    Hash(#[from] HashError),
    /// Randomness or sealing failed.
    #[error("generating or sealing a secret failed: {0}")]
    Random(String),
    /// Reading a file failed.
    #[error("reading the file failed: {0}")]
    Io(#[from] std::io::Error),
}

/// What a password check at sign-in found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PasswordSignIn {
    /// The password is right. MFA (B3) comes next.
    Ok(User),
    /// Wrong user name or password. Say only that.
    Failed,
    /// Locked after too many failures; for this many more seconds.
    Locked(i64),
    /// The password is right but the account is disabled.
    Disabled,
    /// The password is right but Active Directory, or a rule here, does not
    /// let them in; says why.
    Refused(&'static str),
}

/// A new local account.
#[derive(Debug)]
pub struct NewAccount<'a> {
    /// Sign-in name.
    pub username: &'a str,
    /// Name shown in the UI (may be empty).
    pub display_name: &'a str,
    /// Email, if any.
    pub email: Option<&'a str>,
    /// The first password.
    pub password: &'a SecretString,
    /// Ask for a new password at the first sign-in (set by an admin).
    pub must_change_password: bool,
}

/// Checks a user name: 1 to 64 of `A-Z a-z 0-9 . _ @ -`, starting with a
/// letter or digit (the database checks the same).
pub fn valid_username(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphanumeric())
        && name.len() <= 64
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '@' | '-'))
}

pub(crate) fn valid_email(email: &str) -> bool {
    email.len() <= 254
        && !email.chars().any(char::is_whitespace)
        && email
            .split_once('@')
            .is_some_and(|(a, b)| !a.is_empty() && !b.is_empty() && !b.contains('@'))
}

/// A sign-in nobody here belongs to. The name typed is kept only if it looks
/// like one, so a password typed into the wrong box does not land in the log.
fn nobody(typed: &str) -> Actor {
    let name = typed.rsplit_once('\\').map_or(typed, |(_, n)| n);
    Actor {
        kind: ActorKind::User,
        id: None,
        name: if valid_username(name) {
            typed.chars().filter(|c| !c.is_control()).take(128).collect()
        } else {
            "(not a user name)".to_owned()
        },
    }
}

/// Whose password is being looked at. One try at a time for an account:
/// tries sent at once would otherwise all be looked at before the first wrong
/// one counts. Waiting holds no database connection.
#[derive(Debug, Clone, Default)]
struct Turns(Arc<Mutex<HashMap<i64, Arc<tokio::sync::Mutex<()>>>>>);

impl Turns {
    async fn take(&self, user: i64) -> tokio::sync::OwnedMutexGuard<()> {
        let one = self
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry(user)
            .or_default()
            .clone();
        one.lock_owned().await
    }
}

/// The account service.
#[derive(Debug, Clone)]
pub struct Accounts {
    store: Store,
    settings: Settings,
    hasher: Hasher,
    breach: BreachChecker,
    mailer: Mailer,
    addresses: AddressLimit,
    turns: Turns,
    microsoft: Microsoft,
    directory: ActiveDirectory,
}

impl Accounts {
    /// The service with the standard hasher and the public breach API.
    pub fn new(store: Store, settings: Settings) -> Self {
        Self::with(store, settings, Hasher::default(), BreachChecker::default())
    }

    /// The service with a given hasher and breach checker (tests).
    pub fn with(store: Store, settings: Settings, hasher: Hasher, breach: BreachChecker) -> Self {
        Self {
            microsoft: Microsoft::new(store.clone(), settings.clone()),
            directory: ActiveDirectory::new(store.clone(), settings.clone()),
            store,
            settings,
            hasher,
            breach,
            mailer: Mailer::default(),
            addresses: AddressLimit::default(),
            turns: Turns::default(),
        }
    }

    /// Sign in with Microsoft.
    pub fn microsoft(&self) -> &Microsoft {
        &self.microsoft
    }

    /// Sign-in with Active Directory.
    pub fn directory(&self) -> &ActiveDirectory {
        &self.directory
    }

    /// The same service with another address for Microsoft (tests).
    #[must_use]
    pub fn with_microsoft_at(mut self, authority: &str) -> Self {
        self.microsoft = self.microsoft.at(authority);
        self
    }

    /// Sends one email with the saved mail settings.
    pub async fn send_mail(&self, email: Email) -> Result<(), MailError> {
        self.mailer.send(&self.settings, email).await
    }

    /// The same service sending email through `mailer` (tests capture it).
    #[must_use]
    pub fn with_mailer(mut self, mailer: Mailer) -> Self {
        self.mailer = mailer;
        self
    }

    /// Starts a sign-in from the client's address, before anything
    /// expensive: refused after too many failures from it. The first
    /// refusal is audited. Call [`Attempt::forgive`] when the sign-in
    /// works.
    pub async fn begin_sign_in(&self, origin: &Origin) -> Result<Result<Attempt, Blocked>, StoreError> {
        let begun = self.addresses.begin(origin.ip);
        if begun.as_ref().is_err_and(|b| b.first) {
            self.store
                .audit(
                    &Actor::system("sign-in"),
                    origin,
                    &AuditEvent {
                        action: "auth.address_blocked",
                        outcome: Outcome::Denied,
                        target: None,
                        detail: json!({ "failures": FAILURES, "minutes": WINDOW.as_secs() / 60 }),
                    },
                )
                .await?;
        }
        Ok(begun)
    }

    async fn online_check(&self) -> bool {
        let Some(def) = SettingDef::find("security.breached_password_check_online") else {
            return true;
        };
        // On a database error, try online: the stricter choice.
        self.settings
            .get(def)
            .await
            .ok()
            .and_then(|v| v.as_bool())
            .unwrap_or(true)
    }

    /// Checks a new password against every rule but reuse. The returned
    /// status says whether the breach lists could be checked, so the UI can
    /// say "not checked" when they could not.
    pub async fn check_new_password(
        &self,
        username: &str,
        password: &SecretString,
    ) -> (Vec<PasswordProblem>, BreachStatus) {
        let mut problems = local_problems(username, password.expose_secret());
        if problems.contains(&PasswordProblem::TooLong) {
            return (problems, BreachStatus::NotChecked);
        }
        let status = self
            .breach
            .check(&self.store, password, self.online_check().await)
            .await;
        if status == BreachStatus::Breached {
            problems.push(PasswordProblem::Breached);
        }
        (problems, status)
    }

    /// Creates a local account. Returns it and whether the password could
    /// be checked against the breach lists.
    pub async fn create_local(
        &self,
        new: &NewAccount<'_>,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<(User, BreachStatus), AccountError> {
        self.create_with_access(new, None, actor, origin).await
    }

    /// Like [`Accounts::create_local`], with roles and a scope (folder ids)
    /// given in the same step. The caller checked who may give them.
    pub async fn create_with_access(
        &self,
        new: &NewAccount<'_>,
        access: Option<(&[i64], &[i64])>,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<(User, BreachStatus), AccountError> {
        let username = new.username.trim();
        if !valid_username(username) {
            return Err(AccountError::InvalidUsername);
        }
        let email = new.email.map(str::trim).filter(|e| !e.is_empty());
        if email.is_some_and(|e| !valid_email(e)) {
            return Err(AccountError::InvalidEmail);
        }
        let display_name = new.display_name.trim();
        if display_name.chars().count() > 128 {
            return Err(AccountError::InvalidDisplayName);
        }
        let (problems, status) = self.check_new_password(username, new.password).await;
        if !problems.is_empty() {
            return Err(AccountError::Password(problems));
        }
        let hash = self.hasher.hash(new.password).await?;

        let mut tx = self.store.pool().begin().await.map_err(StoreError::from)?;
        let inserted = users::insert_local(
            &mut tx,
            &NewLocalUser {
                username,
                display_name,
                email,
                password_hash: &hash,
                must_change_password: new.must_change_password,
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
                });
            }
        };
        let user = users::get(&mut tx, id).await?.ok_or(AccountError::NotFound)?;
        audit::record_change(
            &mut tx,
            actor,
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
        if let Some((roles, scope)) = access {
            sentinel_store::roles::set_new_user_access(&mut tx, id, roles, scope).await?;
            audit::record_change(
                &mut tx,
                actor,
                origin,
                &Change {
                    object_type: "user_access",
                    object_id: &id.to_string(),
                    action: ChangeAction::Create,
                    before: None,
                    after: Some(json!({ "role_ids": roles, "scope": scope })),
                },
            )
            .await?;
        }
        tx.commit().await.map_err(StoreError::from)?;
        Ok((user, status))
    }

    /// Checks a user name and password at sign-in, with lockout: after
    /// [`LOCK_AFTER_FAILURES`] wrong passwords in a row the account is
    /// locked for [`LOCK_SECONDS`]. Unknown names take as long as known
    /// ones. Every outcome is audited.
    pub async fn check_password(
        &self,
        username: &str,
        password: &SecretString,
        origin: &Origin,
    ) -> Result<PasswordSignIn, AccountError> {
        let begun = tokio::time::Instant::now();
        let answer = self.password_answer(username, password, origin).await?;
        // Asking the directory takes longer than looking here, which would
        // tell who has a local account.
        if matches!(answer, PasswordSignIn::Failed | PasswordSignIn::Locked(_))
            && self.directory_is_on().await
        {
            tokio::time::sleep_until(begun + SLOW_NO).await;
        }
        Ok(answer)
    }

    async fn password_answer(
        &self,
        username: &str,
        password: &SecretString,
        origin: &Origin,
    ) -> Result<PasswordSignIn, AccountError> {
        let username = username.trim();
        let connect = async || self.store.pool().acquire().await.map_err(StoreError::from);
        // No connection is kept while hashing or while another is taken for
        // the audit log: a flood of sign-ins would use up the pool.
        let record = if valid_username(username) {
            users::sign_in_record(&mut *connect().await?, username).await?
        } else {
            None
        };
        let Some(record) = record.filter(|r| r.password_hash.is_some()) else {
            if self.directory_is_on().await {
                return self.check_with_directory(username, password, origin).await;
            }
            self.hasher.verify_dummy(password).await?;
            let actor = nobody(username);
            self.audit_sign_in(&actor, origin, Outcome::Failure, "unknown_user", json!({}))
                .await?;
            return Ok(PasswordSignIn::Failed);
        };
        let user = record.user;
        let actor = Actor::user(user.id, &user.username);
        // The lock is read again once it is this try's turn: the tries
        // before it may have locked the account.
        let turn = self.turns.take(user.id).await;
        let locked = users::locked_for_seconds(&mut *connect().await?, user.id).await?;
        if let Some(seconds) = locked {
            drop(turn);
            // Same time as a wrong password, so a lockout does not show
            // that the name exists.
            self.hasher.verify_dummy(password).await?;
            self.audit_sign_in(&actor, origin, Outcome::Denied, "locked", json!({}))
                .await?;
            return Ok(PasswordSignIn::Locked(seconds));
        }
        let stored = record.password_hash.unwrap_or_default();
        let verified = self.hasher.verify(password, &stored).await?;
        if !verified.ok {
            let count = users::record_password_failure(
                &mut *connect().await?,
                user.id,
                LOCK_AFTER_FAILURES,
                LOCK_SECONDS,
            )
            .await?;
            drop(turn);
            self.audit_sign_in(&actor, origin, Outcome::Failure, "wrong_password", json!({}))
                .await?;
            if let Some(seconds) = count.locked_for_seconds {
                self.audit_lockout(&actor, user.id, origin, LOCK_AFTER_FAILURES, seconds)
                    .await?;
            }
            return Ok(PasswordSignIn::Failed);
        }
        drop(turn);
        if user.disabled {
            self.audit_sign_in(&actor, origin, Outcome::Denied, "disabled", json!({}))
                .await?;
            return Ok(PasswordSignIn::Disabled);
        }
        if !self.local_may_come_from(origin.ip).await? {
            self.audit_sign_in(&actor, origin, Outcome::Denied, "network", json!({}))
                .await?;
            return Ok(PasswordSignIn::Refused(NOT_FROM_HERE));
        }
        if verified.needs_rehash {
            let new = self.hasher.hash(password).await?;
            users::upgrade_password_hash(&mut *connect().await?, user.id, &stored, &new).await?;
        }
        if !users::record_sign_in(&mut *connect().await?, user.id).await? {
            self.audit_sign_in(&actor, origin, Outcome::Denied, "locked", json!({}))
                .await?;
            return Ok(PasswordSignIn::Locked(LOCK_SECONDS));
        }
        self.audit_sign_in(&actor, origin, Outcome::Success, "password", json!({}))
            .await?;
        Ok(PasswordSignIn::Ok(user))
    }

    /// Whether names that are not local go to Active Directory.
    async fn directory_is_on(&self) -> bool {
        self.directory.is_on().await.unwrap_or_else(|e| {
            tracing::error!(error = %e, "reading the settings of Active Directory failed");
            false
        })
    }

    async fn check_with_directory(
        &self,
        typed: &str,
        password: &SecretString,
        origin: &Origin,
    ) -> Result<PasswordSignIn, AccountError> {
        let answer = match self.directory.sign_in(typed, password).await {
            Ok(a) => a,
            Err(crate::directory::DirectoryError::Store(e)) => return Err(e.into()),
            Err(e) => {
                tracing::warn!(error = %e, "Active Directory could not check a password");
                self.audit_sign_in(
                    &nobody(typed),
                    origin,
                    Outcome::Failure,
                    "directory_unavailable",
                    json!({}),
                )
                .await?;
                return Err(AccountError::DirectoryDown);
            }
        };
        let who = |user: &User| Actor::user(user.id, &user.username);
        let denied = async |user: &User, reason: &str| {
            self.audit_sign_in(&who(user), origin, Outcome::Denied, reason, json!({}))
                .await
        };
        match answer {
            Answer::No { user, reason, locked } => {
                let actor = user.as_ref().map_or_else(|| nobody(typed), who);
                self.audit_sign_in(&actor, origin, Outcome::Failure, &reason, json!({}))
                    .await?;
                if let (Some(user), Some((failures, seconds))) = (user, locked) {
                    self.audit_lockout(&actor, user.id, origin, failures, seconds)
                        .await?;
                }
                Ok(PasswordSignIn::Failed)
            }
            Answer::Tell { user, reason, text } => {
                denied(&user, reason).await?;
                Ok(PasswordSignIn::Refused(text))
            }
            Answer::Yes(user) if user.disabled => {
                denied(&user, "disabled").await?;
                Ok(PasswordSignIn::Disabled)
            }
            Answer::Yes(user) => {
                if self.must_use_microsoft(user.id).await? {
                    denied(&user, "use_microsoft").await?;
                    return Ok(PasswordSignIn::Refused(
                        "Sign in with Microsoft, as you did before. To use your password here too, set up an \
                         authenticator app or passkey in your profile first.",
                    ));
                }
                let mut conn = self.store.pool().acquire().await.map_err(StoreError::from)?;
                let counts = users::record_sign_in(&mut conn, user.id).await?;
                drop(conn);
                if !counts {
                    denied(&user, "locked").await?;
                    return Ok(PasswordSignIn::Locked(LOCK_SECONDS));
                }
                self.audit_sign_in(
                    &who(&user),
                    origin,
                    Outcome::Success,
                    "password",
                    json!({ "method": "directory" }),
                )
                .await?;
                Ok(PasswordSignIn::Ok(user))
            }
        }
    }

    /// Someone who signs in with Microsoft has their second step there. A
    /// password alone must not be enough to set up another one here.
    async fn must_use_microsoft(&self, user: i64) -> Result<bool, AccountError> {
        let mut conn = self.store.pool().acquire().await.map_err(StoreError::from)?;
        let known_there = sentinel_store::directory::microsoft_id(&mut conn, user)
            .await?
            .is_some();
        drop(conn);
        if !known_there {
            return Ok(false);
        }
        let mine = self.mfa_status(user).await?;
        Ok(!mine.authenticator && mine.passkeys == 0 && self.microsoft.is_on().await.unwrap_or(true))
    }

    async fn audit_lockout(
        &self,
        actor: &Actor,
        user: i64,
        origin: &Origin,
        failures: i32,
        seconds: i64,
    ) -> Result<(), StoreError> {
        self.store
            .audit(
                actor,
                origin,
                &AuditEvent {
                    action: "auth.lockout",
                    outcome: Outcome::Success,
                    target: Some(("user", &user.to_string())),
                    detail: json!({ "failures": failures, "seconds": seconds }),
                },
            )
            .await?;
        Ok(())
    }

    async fn audit_sign_in(
        &self,
        actor: &Actor,
        origin: &Origin,
        outcome: Outcome,
        reason: &str,
        mut detail: serde_json::Value,
    ) -> Result<(), StoreError> {
        detail["reason"] = json!(reason);
        let target = actor.id.map(|id| id.to_string());
        self.store
            .audit(
                actor,
                origin,
                &AuditEvent {
                    action: "auth.password",
                    outcome,
                    target: target.as_deref().map(|id| ("user", id)),
                    detail,
                },
            )
            .await?;
        Ok(())
    }

    /// Sets a new password for a local account, after the caller checked
    /// who may do it (the user with their current password, or an admin).
    /// Applies every rule, including no reuse of the last
    /// [`PASSWORD_HISTORY`] passwords, and ends every session and token of
    /// the user. `must_change` makes the next sign-in ask for another one
    /// (an admin reset).
    pub async fn set_password(
        &self,
        user_id: i64,
        password: &SecretString,
        must_change: bool,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<BreachStatus, AccountError> {
        let mut conn = self.store.pool().acquire().await.map_err(StoreError::from)?;
        let user = users::get(&mut conn, user_id)
            .await?
            .ok_or(AccountError::NotFound)?;
        drop(conn);
        if user.source != "local" {
            return Err(AccountError::NotLocal);
        }
        let (mut problems, status) = self.check_new_password(&user.username, password).await;
        if !problems.is_empty() {
            return Err(AccountError::Password(problems));
        }
        let hash = self.hasher.hash(password).await?;

        let mut tx = self.store.pool().begin().await.map_err(StoreError::from)?;
        let recent = users::password_hashes_for_update(&mut tx, user_id, PASSWORD_HISTORY).await?;
        if self.hasher.matches_any(password, &recent).await? {
            problems.push(PasswordProblem::Reused);
            return Err(AccountError::Password(problems));
        }
        users::set_password(&mut tx, user_id, &hash, must_change, PASSWORD_HISTORY).await?;
        // Whoever chose it could sign in as this person, and use what is theirs.
        let by_self = actor.kind == ActorKind::User && actor.id == Some(user_id);
        if !by_self {
            sentinel_store::user_credentials::forget(&mut tx, user_id).await?;
        }
        // A link mailed earlier must not undo this.
        sentinel_store::links::end_resets(&mut tx, user_id).await?;
        audit::audit(
            &mut tx,
            actor,
            origin,
            &AuditEvent {
                action: "user.password_set",
                outcome: Outcome::Success,
                target: Some(("user", &user_id.to_string())),
                detail: json!({ "must_change": must_change, "by_self": actor.id == Some(user_id) }),
            },
        )
        .await?;
        tx.commit().await.map_err(StoreError::from)?;
        Ok(status)
    }
}

/// Loads SHA-1 hashes (one per line, `HASH` or `HASH:count`) into the
/// offline breached-password list. Returns (lines read, new hashes,
/// lines skipped).
pub async fn load_breached_list(
    store: &Store,
    reader: impl std::io::BufRead,
    actor: &Actor,
) -> Result<(u64, u64, u64), AccountError> {
    let mut read = 0u64;
    let mut added = 0u64;
    let mut skipped = 0u64;
    let mut batch = Vec::with_capacity(10_000);
    let mut conn = store.pool().acquire().await.map_err(StoreError::from)?;
    for line in reader.lines() {
        let line = line?;
        read += 1;
        match breach::parse_list_line(&line) {
            Some(h) => batch.push(h),
            None if line.trim().is_empty() => {}
            None => skipped += 1,
        }
        if batch.len() == 10_000 {
            added += users::add_breached(&mut conn, &batch).await?;
            batch.clear();
        }
    }
    if !batch.is_empty() {
        added += users::add_breached(&mut conn, &batch).await?;
    }
    audit::audit(
        &mut conn,
        actor,
        &Origin::default(),
        &AuditEvent {
            action: "security.breached_list_loaded",
            outcome: Outcome::Success,
            target: None,
            detail: json!({ "lines": read, "added": added, "skipped": skipped }),
        },
    )
    .await?;
    Ok((read, added, skipped))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_names_and_emails() {
        for ok in ["admin", "j.smith", "jsmith@example.org", "a", "svc-backup_01"] {
            assert!(valid_username(ok), "{ok}");
        }
        for bad in ["", ".admin", "j smith", "admin;drop", &"a".repeat(65), "é"] {
            assert!(!valid_username(bad), "{bad}");
        }
        assert!(valid_email("noc@example.org"));
        for bad in ["noc", "@example.org", "noc@", "a b@example.org", "a@b@c"] {
            assert!(!valid_email(bad), "{bad}");
        }
    }
}
