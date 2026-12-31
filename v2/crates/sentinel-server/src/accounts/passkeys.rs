//! Passkeys (WebAuthn, via webauthn-rs): adding one, using one as the
//! second step, and signing in with one alone. Any FIDO2 authenticator
//! works: Windows Hello, a phone, a password manager or a security key; a
//! hardware key is never required.
//!
//! Passkeys need Sentinel to be reached by a host name over HTTPS
//! (`localhost` is allowed for testing); the relying party is that host.
//! Developer notes: `v2/docs/dev/passkeys.md`.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use sentinel_store::StoreError;
use sentinel_store::audit::{self, Actor, ActorKind, AuditEvent, Origin, Outcome};
use sentinel_store::mfa;
use sentinel_store::passkeys as store;
use sentinel_store::users::{self, User};
use serde_json::{Value, json};
use sqlx::PgConnection;
use webauthn_rs::prelude::{
    DiscoverableAuthentication, Passkey, PasskeyAuthentication, PasskeyRegistration, PublicKeyCredential,
    RegisterPublicKeyCredential, Url, Webauthn, WebauthnBuilder,
};

use super::mfa::{LOCK_AFTER_MFA_FAILURES, MfaCheck};
use super::{AccountError, Accounts, LOCK_SECONDS, PasswordSignIn, totp};

/// How long the browser has to answer a challenge.
pub const CEREMONY_SECONDS: i64 = 5 * 60;

/// Why a passkey action did not happen. Messages are shown to people.
#[derive(Debug, thiserror::Error)]
pub enum PasskeyError {
    /// Passkeys cannot work at this address.
    #[error("{0}")]
    NotAvailable(String),
    /// The account belongs to a directory.
    #[error("Sign in with your password or with Microsoft first. Your passkey is only a second step here.")]
    NotLocal,
    /// The browser's answer did not verify, or the challenge expired.
    #[error("The passkey could not be verified. Try again.")]
    Rejected,
    /// This passkey is already registered.
    #[error("This passkey is already registered.")]
    Duplicate,
    /// Names are 1 to 64 characters.
    #[error("Give the passkey a name of 1 to 64 characters, such as \"Work laptop\".")]
    BadName,
    /// Removing it would leave the account without a second step.
    #[error("Set up another passkey or an authenticator app before removing this one.")]
    LastFactor,
    /// No such passkey, or none set up.
    #[error("No passkey was found.")]
    NotFound,
    /// Anything else.
    #[error(transparent)]
    Account(#[from] AccountError),
}

impl From<StoreError> for PasskeyError {
    fn from(e: StoreError) -> Self {
        Self::Account(e.into())
    }
}

/// A passkey as the API lists it.
#[derive(Debug, serde::Serialize, utoipa::ToSchema)]
pub struct PasskeyInfo {
    /// Id (for removing it).
    pub id: i64,
    /// Name the user gave it.
    pub name: String,
    /// When it was added (UTC).
    pub created_at: String,
    /// When it was last used (UTC).
    pub last_used_at: Option<String>,
}

/// The browser's answer to an "add a passkey" challenge.
#[derive(Debug, Clone, Copy)]
pub struct NewPasskey<'a> {
    /// The ceremony id from [`Accounts::passkey_register_start`].
    pub ceremony: &'a str,
    /// The name the user gave it.
    pub name: &'a str,
    /// The browser's answer.
    pub credential: &'a RegisterPublicKeyCredential,
    /// Added at sign-in by a session still waiting for its second step.
    pub during_sign_in: bool,
}

/// Builds the WebAuthn verifier for the address Sentinel was reached at.
pub fn webauthn(origin: &Url) -> Result<Webauthn, PasskeyError> {
    let Some(host) = origin.domain() else {
        return Err(PasskeyError::NotAvailable(
            "Passkeys need Sentinel to be reached by a name (such as monitor.example.org), not an \
             IP address."
                .to_owned(),
        ));
    };
    if origin.scheme() != "https" && host != "localhost" {
        return Err(PasskeyError::NotAvailable(
            "Passkeys need Sentinel to be reached over HTTPS.".to_owned(),
        ));
    }
    WebauthnBuilder::new(host, origin)
        .map(|b| b.rp_name("Sentinel"))
        .and_then(WebauthnBuilder::build)
        .map_err(|e| PasskeyError::NotAvailable(format!("Passkeys cannot be used at this address ({e}).")))
}

fn ceremony_id() -> Result<String, PasskeyError> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| AccountError::Random(e.to_string()))?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

fn to_json<T: serde::Serialize>(v: &T) -> Result<Value, PasskeyError> {
    serde_json::to_value(v).map_err(|e| AccountError::Random(e.to_string()).into())
}

fn from_json<T: serde::de::DeserializeOwned>(v: Value) -> Result<T, PasskeyError> {
    serde_json::from_value(v).map_err(|_| PasskeyError::Rejected)
}

fn valid_name(name: &str) -> Option<String> {
    let name = name.trim();
    let n = name.chars().count();
    ((1..=64).contains(&n) && !name.chars().any(char::is_control)).then(|| name.to_owned())
}

impl Accounts {
    /// The user's passkeys.
    pub async fn passkeys(&self, user_id: i64) -> Result<Vec<PasskeyInfo>, PasskeyError> {
        let mut conn = self.store.pool().acquire().await.map_err(StoreError::from)?;
        Ok(store::list(&mut conn, user_id)
            .await?
            .into_iter()
            .map(|r| PasskeyInfo {
                id: r.id,
                name: r.name,
                created_at: r.created_at,
                last_used_at: r.last_used_at,
            })
            .collect())
    }

    async fn stored_passkeys(
        &self,
        conn: &mut PgConnection,
        user_id: i64,
    ) -> Result<Vec<(i64, Passkey)>, PasskeyError> {
        store::list(conn, user_id)
            .await?
            .into_iter()
            .map(|r| Ok((r.id, from_json::<Passkey>(r.credential)?)))
            .collect()
    }

    /// Starts adding a passkey. Returns the ceremony id and the options for
    /// `navigator.credentials.create()`.
    pub async fn passkey_register_start(
        &self,
        user: &User,
        origin: &Url,
    ) -> Result<(String, Value), PasskeyError> {
        let webauthn = webauthn(origin)?;
        let mut conn = self.store.pool().acquire().await.map_err(StoreError::from)?;
        let uuid = store::webauthn_id(&mut conn, user.id)
            .await?
            .ok_or(PasskeyError::NotFound)?;
        let existing = self.stored_passkeys(&mut conn, user.id).await?;
        let exclude = existing.iter().map(|(_, p)| p.cred_id().clone()).collect();
        let display = if user.display_name.is_empty() {
            &user.username
        } else {
            &user.display_name
        };
        let (options, state) = webauthn
            .start_passkey_registration(uuid, &user.username, display, Some(exclude))
            .map_err(|e| PasskeyError::NotAvailable(format!("Passkeys cannot be used here ({e}).")))?;
        let mut options = to_json(&options)?;
        // Ask for a discoverable passkey where the device can make one, so
        // "Sign in with a passkey" works without typing a user name.
        options["publicKey"]["authenticatorSelection"]["residentKey"] = json!("preferred");
        let id = ceremony_id()?;
        store::save_ceremony(
            &mut conn,
            &id,
            "register",
            Some(user.id),
            &to_json(&state)?,
            CEREMONY_SECONDS,
        )
        .await?;
        Ok((id, options))
    }

    /// Finishes adding a passkey. Returns its id and, when it is the
    /// account's first second step, new recovery codes to show once.
    /// `during_sign_in` (a session still waiting for its second step) is
    /// refused unless the account has no second step yet.
    pub async fn passkey_register_finish(
        &self,
        user: &User,
        new: &NewPasskey<'_>,
        origin_url: &Url,
        origin: &Origin,
    ) -> Result<(i64, Option<Vec<String>>), PasskeyError> {
        let NewPasskey {
            ceremony,
            name,
            credential,
            during_sign_in,
        } = *new;
        let name = valid_name(name).ok_or(PasskeyError::BadName)?;
        let webauthn = webauthn(origin_url)?;
        let mut tx = self.store.pool().begin().await.map_err(StoreError::from)?;
        users::lock(&mut tx, user.id).await?;
        let (owner, state) = store::take_ceremony(&mut tx, ceremony, "register")
            .await?
            .ok_or(PasskeyError::Rejected)?;
        if owner != Some(user.id) {
            return Err(PasskeyError::Rejected);
        }
        let state: PasskeyRegistration = from_json(state)?;
        let passkey = webauthn
            .finish_passkey_registration(credential, &state)
            .map_err(|_| PasskeyError::Rejected)?;
        let first = !mfa::totp(&mut tx, user.id).await?.is_some_and(|t| t.confirmed)
            && store::count(&mut tx, user.id).await? == 0;
        if during_sign_in && !first {
            // At sign-in, a passkey may only be the first second step;
            // otherwise adding one would skip the existing one.
            return Err(PasskeyError::Account(AccountError::SecondStepExists));
        }
        let cred_id: &[u8] = passkey.cred_id().as_ref();
        let id = match store::insert(&mut tx, user.id, cred_id, &name, &to_json(&passkey)?).await {
            Ok(id) => id,
            Err(e) if e.unique_violation().is_some() => return Err(PasskeyError::Duplicate),
            Err(e) => return Err(e.into()),
        };
        let codes = if first {
            let (codes, hashes) =
                totp::new_recovery_codes().map_err(|e| AccountError::Random(e.to_string()))?;
            mfa::replace_recovery_codes(&mut tx, user.id, &hashes).await?;
            super::mfa::require_from_now_on(&mut tx, user.id, &Actor::user(user.id, &user.username), origin)
                .await?;
            Some(codes)
        } else {
            None
        };
        audit::audit(
            &mut tx,
            &Actor::user(user.id, &user.username),
            origin,
            &AuditEvent {
                action: "auth.passkey_added",
                outcome: Outcome::Success,
                target: Some(("user", &user.id.to_string())),
                detail: json!({ "passkey_id": id, "name": name }),
            },
        )
        .await?;
        tx.commit().await.map_err(StoreError::from)?;
        Ok((id, codes))
    }

    /// Removes one of the user's passkeys, unless it is their only second
    /// step and they need one.
    pub async fn passkey_remove(&self, user: &User, id: i64, origin: &Origin) -> Result<(), PasskeyError> {
        let mut tx = self.store.pool().begin().await.map_err(StoreError::from)?;
        // Lock the user row so two removals cannot both pass the check.
        users::lock(&mut tx, user.id).await?;
        let has_totp = mfa::totp(&mut tx, user.id).await?.is_some_and(|t| t.confirmed);
        // The audit log says which one it was: afterwards nothing can.
        let name = store::list(&mut tx, user.id)
            .await?
            .into_iter()
            .find(|p| p.id == id)
            .map(|p| p.name);
        let required = users::get(&mut tx, user.id)
            .await?
            .is_none_or(|u| u.second_step_required);
        if required && !has_totp && store::count(&mut tx, user.id).await? <= 1 {
            return Err(PasskeyError::LastFactor);
        }
        if !store::delete(&mut tx, user.id, id).await? {
            return Err(PasskeyError::NotFound);
        }
        audit::audit(
            &mut tx,
            &Actor::user(user.id, &user.username),
            origin,
            &AuditEvent {
                action: "auth.passkey_removed",
                outcome: Outcome::Success,
                target: Some(("user", &user.id.to_string())),
                detail: json!({ "passkey_id": id, "name": name }),
            },
        )
        .await?;
        tx.commit().await.map_err(StoreError::from)?;
        Ok(())
    }

    /// Starts a passkey check for a known user (second step).
    pub async fn passkey_verify_start(
        &self,
        user: &User,
        origin: &Url,
    ) -> Result<(String, Value), PasskeyError> {
        let webauthn = webauthn(origin)?;
        let mut conn = self.store.pool().acquire().await.map_err(StoreError::from)?;
        let keys: Vec<Passkey> = self
            .stored_passkeys(&mut conn, user.id)
            .await?
            .into_iter()
            .map(|(_, p)| p)
            .collect();
        if keys.is_empty() {
            return Err(PasskeyError::NotFound);
        }
        let (options, state) = webauthn
            .start_passkey_authentication(&keys)
            .map_err(|e| PasskeyError::NotAvailable(format!("Passkeys cannot be used here ({e}).")))?;
        let id = ceremony_id()?;
        store::save_ceremony(
            &mut conn,
            &id,
            "verify",
            Some(user.id),
            &to_json(&state)?,
            CEREMONY_SECONDS,
        )
        .await?;
        Ok((id, to_json(&options)?))
    }

    /// Finishes a passkey check for a known user. Failures count toward the
    /// same lockout as wrong codes.
    pub async fn passkey_verify_finish(
        &self,
        user: &User,
        ceremony: &str,
        credential: &PublicKeyCredential,
        origin_url: &Url,
        origin: &Origin,
    ) -> Result<MfaCheck, PasskeyError> {
        let actor = Actor::user(user.id, &user.username);
        // One try at a time per account, as for codes.
        let mut tx = self.store.pool().begin().await.map_err(StoreError::from)?;
        users::lock(&mut tx, user.id).await?;
        if let Some(seconds) = users::locked_for_seconds(&mut tx, user.id).await? {
            audit_passkey(&mut tx, &actor, origin, Outcome::Denied, "auth.mfa", "locked").await?;
            tx.commit().await.map_err(StoreError::from)?;
            return Ok(MfaCheck::Locked(seconds));
        }
        let verified = match store::take_ceremony(&mut tx, ceremony, "verify").await? {
            Some((Some(owner), state)) if owner == user.id => {
                let state: PasskeyAuthentication = from_json(state)?;
                webauthn(origin_url)?
                    .finish_passkey_authentication(credential, &state)
                    .ok()
            }
            _ => None,
        };
        let Some(result) = verified else {
            let count =
                users::record_mfa_failure(&mut tx, user.id, LOCK_AFTER_MFA_FAILURES, LOCK_SECONDS).await?;
            audit_passkey(
                &mut tx,
                &actor,
                origin,
                Outcome::Failure,
                "auth.mfa",
                "not_verified",
            )
            .await?;
            tx.commit().await.map_err(StoreError::from)?;
            return Ok(match count.locked_for_seconds {
                Some(s) => MfaCheck::Locked(s),
                None => MfaCheck::Failed,
            });
        };
        for (id, mut key) in self.stored_passkeys(&mut tx, user.id).await? {
            if let Some(changed) = key.update_credential(&result) {
                let updated = if changed { Some(to_json(&key)?) } else { None };
                store::record_use(&mut tx, id, updated.as_ref()).await?;
            }
        }
        users::record_mfa_success(&mut tx, user.id).await?;
        audit_passkey(&mut tx, &actor, origin, Outcome::Success, "auth.mfa", "ok").await?;
        tx.commit().await.map_err(StoreError::from)?;
        Ok(MfaCheck::Ok)
    }

    /// Starts "Sign in with a passkey": no user name; the browser offers the
    /// passkeys it has for this site.
    pub async fn passkey_sign_in_start(&self, origin: &Url) -> Result<(String, Value), PasskeyError> {
        let (options, state) = webauthn(origin)?
            .start_discoverable_authentication()
            .map_err(|e| PasskeyError::NotAvailable(format!("Passkeys cannot be used here ({e}).")))?;
        let mut options = to_json(&options)?;
        // webauthn-rs asks for conditional mediation (autofill). The button
        // flow wants the normal passkey picker; the page sets mediation
        // itself when it uses autofill.
        if let Some(o) = options.as_object_mut() {
            o.remove("mediation");
        }
        let id = ceremony_id()?;
        let mut conn = self.store.pool().acquire().await.map_err(StoreError::from)?;
        store::save_ceremony(
            &mut conn,
            &id,
            "sign_in",
            None,
            &to_json(&state)?,
            CEREMONY_SECONDS,
        )
        .await?;
        Ok((id, options))
    }

    /// Finishes "Sign in with a passkey". A passkey checks possession and
    /// the device's own PIN or biometric, so it is both steps at once.
    pub async fn passkey_sign_in_finish(
        &self,
        ceremony: &str,
        credential: &PublicKeyCredential,
        origin_url: &Url,
        origin: &Origin,
    ) -> Result<PasswordSignIn, PasskeyError> {
        let webauthn = webauthn(origin_url)?;
        let mut conn = self.store.pool().acquire().await.map_err(StoreError::from)?;
        let unknown = Actor {
            kind: ActorKind::User,
            id: None,
            name: "(passkey)".to_owned(),
        };
        let Some((_, state)) = store::take_ceremony(&mut conn, ceremony, "sign_in").await? else {
            audit_passkey(
                &mut conn,
                &unknown,
                origin,
                Outcome::Failure,
                "auth.passkey_sign_in",
                "no_challenge",
            )
            .await?;
            return Ok(PasswordSignIn::Failed);
        };
        let state: DiscoverableAuthentication = from_json(state)?;
        let (user, cred_id) = match webauthn.identify_discoverable_authentication(credential) {
            Ok((uuid, cred_id)) => (
                store::user_by_webauthn_id(&mut conn, uuid).await?,
                cred_id.to_vec(),
            ),
            Err(_) => (None, Vec::new()),
        };
        let Some(user) = user else {
            audit_passkey(
                &mut conn,
                &unknown,
                origin,
                Outcome::Failure,
                "auth.passkey_sign_in",
                "unknown_passkey",
            )
            .await?;
            return Ok(PasswordSignIn::Failed);
        };
        let actor = Actor::user(user.id, &user.username);
        let stored = self.stored_passkeys(&mut conn, user.id).await?;
        let matched = stored
            .into_iter()
            .find(|(_, p)| AsRef::<[u8]>::as_ref(p.cred_id()) == cred_id.as_slice());
        let verified = matched.and_then(|(id, key)| {
            webauthn
                .finish_discoverable_authentication_v2(credential, state, &key)
                .ok()
                .map(|result| (id, key, result))
        });
        let Some((key_id, mut key, result)) = verified else {
            audit_passkey(
                &mut conn,
                &actor,
                origin,
                Outcome::Failure,
                "auth.passkey_sign_in",
                "not_verified",
            )
            .await?;
            return Ok(PasswordSignIn::Failed);
        };
        // Their directory decides whether they may still come in, so a
        // passkey can only be their second step.
        if user.source != "local" {
            audit_passkey(
                &mut conn,
                &actor,
                origin,
                Outcome::Denied,
                "auth.passkey_sign_in",
                "not_local",
            )
            .await?;
            return Err(PasskeyError::NotLocal);
        }
        if let Some(seconds) = users::locked_for_seconds(&mut conn, user.id).await? {
            audit_passkey(
                &mut conn,
                &actor,
                origin,
                Outcome::Denied,
                "auth.passkey_sign_in",
                "locked",
            )
            .await?;
            return Ok(PasswordSignIn::Locked(seconds));
        }
        if user.disabled {
            audit_passkey(
                &mut conn,
                &actor,
                origin,
                Outcome::Denied,
                "auth.passkey_sign_in",
                "disabled",
            )
            .await?;
            return Ok(PasswordSignIn::Disabled);
        }
        if !self
            .local_may_come_from(origin.ip)
            .await
            .map_err(AccountError::from)?
        {
            audit_passkey(
                &mut conn,
                &actor,
                origin,
                Outcome::Denied,
                "auth.passkey_sign_in",
                "network",
            )
            .await?;
            return Ok(PasswordSignIn::Refused(super::NOT_FROM_HERE));
        }
        let changed = key.update_credential(&result).unwrap_or(false);
        let updated = if changed { Some(to_json(&key)?) } else { None };
        store::record_use(&mut conn, key_id, updated.as_ref()).await?;
        if !users::record_sign_in(&mut conn, user.id).await? {
            audit_passkey(
                &mut conn,
                &actor,
                origin,
                Outcome::Denied,
                "auth.passkey_sign_in",
                "locked",
            )
            .await?;
            return Ok(PasswordSignIn::Locked(super::LOCK_SECONDS));
        }
        audit_passkey(
            &mut conn,
            &actor,
            origin,
            Outcome::Success,
            "auth.passkey_sign_in",
            "ok",
        )
        .await?;
        Ok(PasswordSignIn::Ok(user))
    }
}

async fn audit_passkey(
    conn: &mut PgConnection,
    actor: &Actor,
    origin: &Origin,
    outcome: Outcome,
    action: &str,
    reason: &str,
) -> Result<(), StoreError> {
    let target = actor.id.map(|id| id.to_string());
    audit::audit(
        conn,
        actor,
        origin,
        &AuditEvent {
            action,
            outcome,
            target: target.as_deref().map(|id| ("user", id)),
            detail: json!({ "method": "passkey", "reason": reason }),
        },
    )
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passkeys_need_a_host_name_and_https() {
        let ok = |u: &str| Url::parse(u).map(|u| webauthn(&u).is_ok()).unwrap_or(false);
        assert!(ok("https://monitor.example.org"));
        assert!(ok("https://monitor.example.org:8443"));
        assert!(ok("http://localhost:3101"));
        assert!(!ok("http://monitor.example.org"));
        assert!(!ok("https://10.20.0.5"));
    }

    #[test]
    fn names_are_trimmed_and_limited() {
        assert_eq!(valid_name("  Work laptop "), Some("Work laptop".to_owned()));
        assert_eq!(valid_name(""), None);
        assert_eq!(valid_name(&"x".repeat(65)), None);
        assert_eq!(valid_name("a\u{7}b"), None);
    }
}
