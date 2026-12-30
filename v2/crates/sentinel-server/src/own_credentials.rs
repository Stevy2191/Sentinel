//! SSH sign-ins that belong to one person. Only that person sees them, and
//! they are used only for what that person starts: a ping, a traceroute, a
//! copy of a configuration. Nothing that runs by itself can reach them.
//!
//! No place limits where one is sent, as with the shared ones
//! ([`crate::credentials`]). Instead its owner says for every device once that
//! it may get the password ([`meet`]). That is remembered by the device's SSH
//! key, so a host that somebody points at their own computer has to ask again.
//!
//! Developer notes: `v2/docs/dev/credentials.md`; user-facing:
//! `v2/help/your-credentials.md`.

use sentinel_ssh::{HostKey, Limits, Login, SshError};
use sentinel_store::audit::{self, Actor, AuditEvent, Origin, Outcome};
use sentinel_store::user_credentials::{self as store, UserCredential};
use sentinel_store::{Store, StoreError};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::PgConnection;
use tokio::sync::Semaphore;
use utoipa::ToSchema;

use crate::configs::plan::Plans;
use crate::configs::session;
use crate::credentials::{self, CredentialError, CredentialInput, LastUse, Named, Object, wrong};
use crate::secrets::{KeyRing, SecretsError};
use crate::settings::Settings;
use crate::ssh::Before;

/// Most of one person.
const MAX: i64 = 20;
/// Devices that are asked who they are at once, for everyone together.
static ASKING: Semaphore = Semaphore::const_new(4);

/// What a person sets for one of theirs.
#[derive(Clone, Default, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct OwnInput {
    /// Name (1 to 64 characters; unique among theirs, any case).
    pub name: String,
    /// The user name on the device.
    pub user: String,
    /// How it signs in: `password` (default) or `key`.
    #[serde(default)]
    pub sign_in: Option<String>,
    /// A secret: leave it out to keep the saved one.
    #[serde(default)]
    pub password: Option<String>,
    /// The private key, as the text of its file and without a passphrase. A
    /// secret: leave it out to keep the saved one.
    #[serde(default)]
    pub private_key: Option<String>,
    /// The device asks for an enable password.
    #[serde(default)]
    pub enable: bool,
    /// That one. A secret: leave it out to keep the saved one.
    #[serde(default)]
    pub enable_password: Option<String>,
}

// Without the secrets, should anyone log it.
impl std::fmt::Debug for OwnInput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OwnInput").finish_non_exhaustive()
    }
}

impl OwnInput {
    fn check(&self, saved: &Object) -> Result<credentials::Checked, CredentialError> {
        let input = CredentialInput {
            name: self.name.clone(),
            kind: "ssh".to_owned(),
            user: Some(self.user.clone()),
            sign_in: self.sign_in.clone(),
            password: self.password.clone(),
            private_key: self.private_key.clone(),
            enable: self.enable,
            enable_password: self.enable_password.clone(),
            // Only shared ones have places; they are not kept.
            folders: vec![1],
            ..CredentialInput::default()
        };
        credentials::check(&input, saved)
    }
}

/// One of a person's, without its secrets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct OwnCredential {
    /// Id.
    pub id: i64,
    /// Name.
    pub name: String,
    /// The user name on the device.
    pub user: String,
    /// `password` or `key`.
    pub sign_in: String,
    /// The public half of its key, to put on devices.
    pub public_key: Option<String>,
    /// Which secrets are saved: `password`, `private_key`,
    /// `enable_password`.
    pub secrets_set: Vec<String>,
    /// The last time it was used, and what went wrong.
    pub last_used: Option<LastUse>,
}

fn context(user: i64, id: i64) -> String {
    format!("user-credential:{user}:{id}")
}

fn unseal(keys: &KeyRing, c: &UserCredential) -> Result<Object, SecretsError> {
    let Some(sealed) = c.secrets.as_deref() else {
        return Ok(Object::new());
    };
    let plain = keys.open(&context(c.user_id, c.id), sealed)?;
    serde_json::from_slice(&plain).map_err(|_| SecretsError::Open("not a credential"))
}

fn view(keys: &KeyRing, c: &UserCredential) -> OwnCredential {
    let text = |key| credentials::text(&c.settings, key);
    OwnCredential {
        id: c.id,
        name: c.name.clone(),
        user: text("user").unwrap_or_default(),
        sign_in: text("sign_in").unwrap_or_default(),
        public_key: text("public_key"),
        // Those that cannot be read (another key) have to be entered again.
        secrets_set: unseal(keys, c).unwrap_or_default().keys().cloned().collect(),
        last_used: c.last_used_at.map(|at| LastUse {
            at: credentials::when(at),
            host: c
                .last_used_host
                .zip(c.last_used_name.clone())
                .map(|(id, name)| Named { id, name }),
            error: c.last_error.clone(),
        }),
    }
}

/// Those of a person, by name.
pub async fn list(
    conn: &mut PgConnection,
    keys: &KeyRing,
    user: i64,
) -> Result<Vec<OwnCredential>, StoreError> {
    let all = store::list(conn, user).await?;
    Ok(all.iter().map(|c| view(keys, c)).collect())
}

/// One of a person's; that of another is not found.
async fn find(conn: &mut PgConnection, user: i64, id: i64) -> Result<UserCredential, CredentialError> {
    store::list(conn, user)
        .await?
        .into_iter()
        .find(|c| c.id == id)
        .ok_or(CredentialError::NotFound)
}

/// Whether it is one of this person's.
pub async fn is_of(conn: &mut PgConnection, user: i64, id: i64) -> Result<bool, StoreError> {
    Ok(store::sealed(conn, id).await?.is_some_and(|c| c.user_id == user))
}

/// Writes down that a person made, changed or deleted one: administrators
/// read the audit log, so it does not say which.
async fn record(
    conn: &mut PgConnection,
    action: &str,
    user: i64,
    actor: &Actor,
    origin: &Origin,
) -> Result<(), StoreError> {
    let event = AuditEvent {
        action,
        outcome: Outcome::Success,
        target: Some(("user", &user.to_string())),
        detail: json!({}),
    };
    audit::audit(conn, actor, origin, &event).await.map(drop)
}

/// Makes one (`id` `None`) or changes one of this person's.
pub async fn save(
    store_: &Store,
    settings: &Settings,
    user: i64,
    id: Option<i64>,
    input: &OwnInput,
    actor: &Actor,
    origin: &Origin,
) -> Result<OwnCredential, CredentialError> {
    let mut tx = store_.pool().begin().await?;
    let saved = match id {
        Some(id) => unseal(settings.keys(), &find(&mut tx, user, id).await?).unwrap_or_default(),
        None if store::count(&mut tx, user).await? >= MAX => {
            return Err(CredentialError::NotNow(format!(
                "You have {MAX} credentials. Delete one you no longer need first."
            )));
        }
        None => Object::new(),
    };
    let c = input.check(&saved)?;
    let done = match id {
        Some(id) => store::update(&mut tx, user, id, &c.name, &c.settings)
            .await
            .map(|()| id),
        None => store::insert(&mut tx, user, &c.name, &c.settings).await,
    };
    let saved_id = done.map_err(|e| match e.unique_violation() {
        Some(store::NAME_TAKEN) => wrong("name", "You already have a credential with this name."),
        _ => e.into(),
    })?;
    if c.secrets != saved {
        let plain = zeroize::Zeroizing::new(serde_json::to_string(&c.secrets).unwrap_or_default());
        let sealed = settings.keys().seal(&context(user, saved_id), plain.as_bytes())?;
        store::set_secrets(&mut tx, user, saved_id, &sealed).await?;
    }
    let action = if id.is_some() {
        "own_credential.update"
    } else {
        "own_credential.create"
    };
    record(&mut tx, action, user, actor, origin).await?;
    let made = view(settings.keys(), &find(&mut tx, user, saved_id).await?);
    tx.commit().await?;
    Ok(made)
}

/// Deletes one of this person's.
pub async fn delete(
    store_: &Store,
    user: i64,
    id: i64,
    actor: &Actor,
    origin: &Origin,
) -> Result<(), CredentialError> {
    let mut tx = store_.pool().begin().await?;
    if !store::delete(&mut tx, user, id).await? {
        return Err(CredentialError::NotFound);
    }
    record(&mut tx, "own_credential.delete", user, actor, origin).await?;
    tx.commit().await?;
    Ok(())
}

/// A sign-in to try before it is saved: secrets that are left out are those
/// of `id`.
pub async fn login(
    conn: &mut PgConnection,
    keys: &KeyRing,
    user: i64,
    id: Option<i64>,
    input: Option<&OwnInput>,
) -> Result<Login, CredentialError> {
    let saved = match id {
        Some(id) => Some(find(conn, user, id).await?),
        None => None,
    };
    let secrets = saved.as_ref().map(|c| unseal(keys, c));
    match (input, &saved) {
        (Some(input), _) => {
            // It needs no name yet.
            let named = OwnInput {
                name: "test".to_owned(),
                ..input.clone()
            };
            let c = named.check(&secrets.and_then(Result::ok).unwrap_or_default())?;
            Ok(credentials::ssh_login(&c.settings, &c.secrets))
        }
        (None, Some(c)) => Ok(credentials::ssh_login(
            &c.settings,
            &secrets.transpose()?.unwrap_or_default(),
        )),
        (None, None) => Err(wrong("credential_id", "Choose a credential.")),
    }
}

/// A sign-in that its owner asked for, and the key that the device must have:
/// the one they said yes to.
pub(crate) async fn ready(
    conn: &mut PgConnection,
    keys: &KeyRing,
    id: i64,
    host: i64,
) -> Result<Result<(Login, HostKey), String>, StoreError> {
    let Some(c) = store::sealed(conn, id).await? else {
        return Ok(Err("The credential was deleted.".to_owned()));
    };
    let Some((kind, fingerprint)) = store::device(conn, c.user_id, host).await? else {
        return Ok(Err(
            "Nobody said that this device may get the password.".to_owned()
        ));
    };
    Ok(match unseal(keys, &c) {
        Ok(secrets) => Ok((
            credentials::ssh_login(&c.settings, &secrets),
            HostKey { kind, fingerprint },
        )),
        Err(e) => Err(e.to_string()),
    })
}

/// Notes how it went on a device.
pub(crate) async fn used(
    conn: &mut PgConnection,
    id: i64,
    host: i64,
    error: Option<&str>,
) -> Result<(), StoreError> {
    store::used(conn, id, host, error).await
}

/// How a person and a device stand.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Met {
    /// The person said that this device may get their password.
    Yes(HostKey),
    /// They have to say so first.
    No {
        /// Who the device is.
        key: HostKey,
        /// Where it answers.
        to: std::net::SocketAddr,
        /// They said so about another one that was there before.
        changed: bool,
    },
}

/// Whether a host's device may get this person's password. It is the one that
/// Sentinel knows; if it knows none, the device is asked who it is, without
/// signing in.
pub async fn meet(store_: &Store, user: i64, host: i64) -> Result<Met, CredentialError> {
    let not_now = CredentialError::NotNow;
    let (plans, before, met) = {
        let mut conn = store_.pool().acquire().await?;
        let plans = Plans::load(&mut conn).await?;
        let before = Before::load(&mut conn, &plans.eval, host).await?;
        let met = store::device(&mut conn, user, host).await?;
        (plans, before, met)
    };
    let to = session::address(store_, &plans, host).await?.map_err(not_now)?;
    let key = if let Some(known) = before.known() {
        known.clone()
    } else {
        let _slot = ASKING.try_acquire().map_err(|_| {
            not_now("Sentinel is asking other devices who they are. Try again in a few seconds.".to_owned())
        })?;
        sentinel_ssh::identity(&before.device(to, Limits::default()))
            .await
            .map_err(|e: SshError| not_now(e.to_string()))?
    };
    Ok(match met {
        Some((_, fingerprint)) if fingerprint == key.fingerprint => Met::Yes(key),
        met => Met::No {
            key,
            to,
            changed: met.is_some(),
        },
    })
}
