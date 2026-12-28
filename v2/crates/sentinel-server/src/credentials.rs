//! Sign-ins for devices (phase 3, B1; phase 4, G1): SNMP communities,
//! SNMPv3 users and SSH users, later web sign-ins. Two things decide what a
//! host gets:
//!
//! - the settings `snmp.credentials` and `ssh.credentials`, ordered lists to try, inherited like
//!   every other setting;
//! - the **places** of a credential, the folders and host groups it may be
//!   used in. [`Places::usable`] drops the others from the list, and
//!   nothing is ever sent past it. Otherwise whoever can add a host could
//!   point it at their own computer and read the community.
//!
//! Secrets are sealed for `credential:<id>` and never leave the server
//! again. Developer notes: `v2/docs/dev/credentials.md`; user-facing:
//! `v2/help/credentials.md`.

use std::collections::{BTreeMap, HashMap, HashSet};

use jiff::Timestamp;
use sentinel_snmp::{Auth, Login, Privacy, SnmpError};
use sentinel_store::audit::{self, Actor, Change, ChangeAction, Origin};
use sentinel_store::credentials::{self as store, Credential, Fields};
use sentinel_store::{Store, StoreError, folders, host_groups, hosts};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sqlx::{Connection as _, PgConnection};
use utoipa::ToSchema;

use crate::access::Scope;
use crate::host_groups::HostFacts;
use crate::rules::Evaluator;
use crate::secrets::{KeyRing, SecretsError};
use crate::settings::Settings;

/// The inherited setting: credentials to try over SNMP, in order.
pub const SETTING: &str = "snmp.credentials";
/// The same for SSH.
pub const SSH_SETTING: &str = "ssh.credentials";
/// Both.
pub const SETTINGS: [&str; 2] = [SETTING, SSH_SETTING];

/// Whether a setting holds credentials.
pub fn is_setting(key: &str) -> bool {
    SETTINGS.contains(&key)
}

/// What a credential is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Use {
    /// Reading devices.
    #[default]
    Snmp,
    /// Signing in to devices, to read their configuration.
    Ssh,
}

impl Use {
    fn of(kind: &str) -> Option<Self> {
        match kind {
            "snmp_v1" | "snmp_v2c" | "snmp_v3" => Some(Self::Snmp),
            "ssh" => Some(Self::Ssh),
            _ => None,
        }
    }

    fn of_setting(key: &str) -> Self {
        if key == SSH_SETTING { Self::Ssh } else { Self::Snmp }
    }
}

/// Most credentials.
const MAX: usize = 200;
/// Longest private key, as text. One of 8192 bits has about 6,400.
const MAX_KEY: usize = 16 * 1024;
/// Most places of one.
const MAX_PLACES: usize = 100;

/// How an SNMPv3 user proves who it is.
const AUTH: [&str; 5] = ["sha1", "sha224", "sha256", "sha384", "sha512"];
/// How its messages are encrypted. `aes192c` and `aes256c` are Cisco's way
/// to make the longer keys.
const PRIVACY: [&str; 6] = ["none", "aes128", "aes192", "aes256", "aes192c", "aes256c"];

pub(crate) type Object = Map<String, Value>;

/// Why something was refused. Messages are shown to people.
#[derive(Debug, thiserror::Error)]
pub enum CredentialError {
    /// No such credential.
    #[error("The credential was not found.")]
    NotFound,
    /// Fields are wrong.
    #[error("Some fields need attention.")]
    Invalid(BTreeMap<String, String>),
    /// It cannot be done now.
    #[error("{0}")]
    NotNow(String),
    /// Sealing failed.
    #[error(transparent)]
    Secrets(#[from] SecretsError),
    /// Database failure.
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl From<sqlx::Error> for CredentialError {
    fn from(e: sqlx::Error) -> Self {
        Self::Store(e.into())
    }
}

pub(crate) fn wrong(field: &str, why: &str) -> CredentialError {
    CredentialError::Invalid(BTreeMap::from([(field.to_owned(), why.to_owned())]))
}

/// What people set for a credential.
#[derive(Clone, Default, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CredentialInput {
    /// Name (1 to 64 characters; unique, any case).
    pub name: String,
    /// `snmp_v1`, `snmp_v2c`, `snmp_v3` or `ssh`.
    pub kind: String,
    /// The community, for `snmp_v1` and `snmp_v2c`. A secret: leave it out
    /// to keep the saved one.
    #[serde(default)]
    pub community: Option<String>,
    /// The user name, for `snmp_v3` and `ssh`.
    #[serde(default)]
    pub user: Option<String>,
    /// `sha1`, `sha224`, `sha256`, `sha384` or `sha512`.
    #[serde(default)]
    pub auth: Option<String>,
    /// At least 8 characters. A secret: leave it out to keep the saved one.
    #[serde(default)]
    pub auth_password: Option<String>,
    /// `none`, `aes128`, `aes192`, `aes256`, or `aes192c` and `aes256c` for
    /// devices that make the longer keys Cisco's way.
    #[serde(default)]
    pub privacy: Option<String>,
    /// At least 8 characters. A secret: leave it out to keep the saved one.
    #[serde(default)]
    pub privacy_password: Option<String>,
    /// How it signs in over `ssh`: `password` (default) or `key`.
    #[serde(default)]
    pub sign_in: Option<String>,
    /// The password, for `ssh`. A secret: leave it out to keep the saved
    /// one.
    #[serde(default)]
    pub password: Option<String>,
    /// The private key, for `ssh`, as the text of its file and without a
    /// passphrase. A secret: leave it out to keep the saved one.
    #[serde(default)]
    pub private_key: Option<String>,
    /// The device asks for an enable password (`ssh`).
    #[serde(default)]
    pub enable: bool,
    /// That one. A secret: leave it out to keep the saved one.
    #[serde(default)]
    pub enable_password: Option<String>,
    /// Folders it may be used in, with everything below them. Folder 1 is
    /// everywhere.
    #[serde(default)]
    pub folders: Vec<i64>,
    /// Host groups it may be used on. It needs one place at least.
    #[serde(default)]
    pub host_groups: Vec<i64>,
}

// Without the secrets, should anyone log it.
impl std::fmt::Debug for CredentialInput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CredentialInput")
            .field("name", &self.name)
            .field("kind", &self.kind)
            .finish_non_exhaustive()
    }
}

/// Something with a name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct Named {
    /// Id.
    pub id: i64,
    /// Name; for a folder its path (`HQ / Server room`).
    pub name: String,
}

/// How it went the last time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct LastUse {
    /// When (RFC 3339).
    pub at: String,
    /// On which host, unless it is gone.
    pub host: Option<Named>,
    /// What went wrong.
    pub error: Option<String>,
}

/// A credential, without its secrets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct CredentialView {
    /// Id.
    pub id: i64,
    /// Name.
    pub name: String,
    /// `snmp_v1`, `snmp_v2c`, `snmp_v3` or `ssh`.
    pub kind: String,
    /// The user name (`snmp_v3`, `ssh`).
    pub user: Option<String>,
    /// How the user proves who it is (`snmp_v3`).
    pub auth: Option<String>,
    /// How messages are encrypted (`snmp_v3`).
    pub privacy: Option<String>,
    /// How it signs in (`ssh`): `password` or `key`.
    pub sign_in: Option<String>,
    /// The public half of its key, to put on devices (`ssh`).
    pub public_key: Option<String>,
    /// Others on the network cannot read what is sent: `ssh`, and `snmp_v3`
    /// with privacy.
    pub encrypted: bool,
    /// Which secrets are saved: `community`, `auth_password`,
    /// `privacy_password`, `password`, `private_key`, `enable_password`.
    pub secrets_set: Vec<String>,
    /// Folders it may be used in, with everything below them.
    pub folders: Vec<Named>,
    /// Host groups it may be used on.
    pub host_groups: Vec<Named>,
    /// Where it is chosen, in words, at most five: `the folder HQ`.
    pub used_by: Vec<String>,
    /// Hosts that try it.
    pub hosts: usize,
    /// When a device last accepted it.
    pub last_worked: Option<LastUse>,
    /// When it last failed.
    pub last_failed: Option<LastUse>,
}

/// Whether a credential may be used somewhere.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Allowed {
    /// On no host there.
    No,
    /// On some of the hosts there: those of a host group, or in a folder
    /// below.
    Some,
    /// On every host there.
    Yes,
}

/// A credential to choose, for people who set up hosts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct CredentialChoice {
    /// Id.
    pub id: i64,
    /// Name.
    pub name: String,
    /// `snmp_v1`, `snmp_v2c`, `snmp_v3` or `ssh`.
    pub kind: String,
    /// Whether it may be used at the folder or host asked about; without
    /// one, wherever the person may look.
    pub allowed: Allowed,
}

/// Where each credential may be used.
#[derive(Debug, Clone, Default)]
pub struct Places(HashMap<i64, (HashSet<i64>, HashSet<i64>)>);

impl Places {
    /// Reads them.
    pub async fn load(conn: &mut PgConnection) -> Result<Self, StoreError> {
        Ok(Self::of(&store::list(conn).await?))
    }

    fn of(all: &[Credential]) -> Self {
        let set = |v: &[i64]| v.iter().copied().collect();
        Self(
            all.iter()
                .map(|c| (c.id, (set(&c.folders), set(&c.host_groups))))
                .collect(),
        )
    }

    /// Whether this host may get this credential.
    pub fn allows(&self, credential: i64, host: &HostFacts) -> bool {
        self.0.get(&credential).is_some_and(|(folders, groups)| {
            host.folders.iter().any(|f| folders.contains(f)) || host.groups.iter().any(|g| groups.contains(g))
        })
    }

    /// Whether the hosts of a folder may get it. `up` is the folder and
    /// those it is in, `down` those below it.
    fn in_folder(&self, credential: i64, up: &[i64], down: &HashSet<i64>) -> Allowed {
        match self.0.get(&credential) {
            Some((folders, _)) if up.iter().any(|f| folders.contains(f)) => Allowed::Yes,
            Some((folders, groups)) if !groups.is_empty() || !folders.is_disjoint(down) => Allowed::Some,
            _ => Allowed::No,
        }
    }

    /// The credentials a host tries over SNMP, in order: what its setting
    /// says, less those that are not for it.
    pub fn usable(&self, eval: &Evaluator, host: i64) -> Vec<i64> {
        self.usable_of(eval, host, SETTING)
    }

    /// The same for one of [`SETTINGS`].
    pub fn usable_of(&self, eval: &Evaluator, host: i64, setting: &str) -> Vec<i64> {
        let Some(facts) = eval.facts(host) else {
            return Vec::new();
        };
        eval.value(host, setting)
            .as_ref()
            .map(ids_in)
            .unwrap_or_default()
            .into_iter()
            .filter(|c| self.allows(*c, facts))
            .collect()
    }
}

/// The ids in a value of the setting.
pub(crate) fn ids_in(value: &Value) -> Vec<i64> {
    value
        .as_array()
        .map(|a| a.iter().filter_map(Value::as_i64).collect())
        .unwrap_or_default()
}

/// The folder and those it is in, nearest first, and those below it.
fn around(all: &[folders::Folder], id: i64) -> (Vec<i64>, HashSet<i64>) {
    let parents: HashMap<i64, Option<i64>> = all.iter().map(|f| (f.id, f.parent_id)).collect();
    let chain = |start: i64| {
        let mut out = vec![start];
        // Bounded, so a damaged tree cannot loop.
        while let Some(Some(up)) = out.last().and_then(|f| parents.get(f)).copied()
            && out.len() <= all.len()
        {
            out.push(up);
        }
        out
    };
    let below = all
        .iter()
        .filter(|f| f.id != id && chain(f.id).contains(&id))
        .map(|f| f.id)
        .collect();
    (chain(id), below)
}

fn context(id: i64) -> String {
    format!("credential:{id}")
}

/// The secrets of a credential.
pub(crate) fn unseal(keys: &KeyRing, c: &Credential) -> Result<Object, SecretsError> {
    open(keys, c.id, c.secrets.as_deref())
}

fn open(keys: &KeyRing, id: i64, sealed: Option<&[u8]>) -> Result<Object, SecretsError> {
    let Some(sealed) = sealed else {
        return Ok(Object::new());
    };
    let plain = keys.open(&context(id), sealed)?;
    serde_json::from_slice(&plain).map_err(|_| SecretsError::Open("not a credential"))
}

/// A sign-in for the SNMP reader.
pub(crate) fn login(kind: &str, settings: &Value, secrets: &Object) -> Result<Login, SnmpError> {
    let secret = |key: &str| secrets.get(key).and_then(Value::as_str).unwrap_or_default();
    let shown = |key: &str| settings.get(key).and_then(Value::as_str).unwrap_or_default();
    let unknown = |what: &str| SnmpError::Setup(format!("unknown {what}"));
    match kind {
        "snmp_v1" => Ok(Login::v1(secret("community"))),
        "snmp_v2c" => Ok(Login::v2c(secret("community"))),
        "snmp_v3" => {
            let auth = match shown("auth") {
                "sha1" => Auth::Sha1,
                "sha224" => Auth::Sha224,
                "sha256" => Auth::Sha256,
                "sha384" => Auth::Sha384,
                "sha512" => Auth::Sha512,
                _ => return Err(unknown("authentication")),
            };
            let privacy = match shown("privacy") {
                "none" => None,
                "aes128" => Some(Privacy::Aes128),
                "aes192" => Some(Privacy::Aes192),
                "aes256" => Some(Privacy::Aes256),
                "aes192c" => Some(Privacy::Aes192Cisco),
                "aes256c" => Some(Privacy::Aes256Cisco),
                _ => return Err(unknown("privacy")),
            };
            Login::v3(
                shown("user"),
                (auth, secret("auth_password")),
                privacy.map(|p| (p, secret("privacy_password"))),
            )
        }
        _ => Err(unknown("kind")),
    }
}

/// [`login`] from what is saved.
pub(crate) fn login_of(keys: &KeyRing, c: &store::Sealed) -> Result<Login, SnmpError> {
    let secrets = open(keys, c.id, c.secrets.as_deref()).map_err(|e| SnmpError::Setup(e.to_string()))?;
    login(&c.kind, &c.settings, &secrets)
}

/// A sign-in for the SSH reader.
pub(crate) fn ssh_login(settings: &Value, secrets: &Object) -> sentinel_ssh::Login {
    let secret = |key: &str| secrets.get(key).and_then(Value::as_str).unwrap_or_default();
    let user = settings.get("user").and_then(Value::as_str).unwrap_or_default();
    let login = if settings.get("sign_in").and_then(Value::as_str) == Some("key") {
        sentinel_ssh::Login::key(user, secret("private_key"))
    } else {
        sentinel_ssh::Login::password(user, secret("password"))
    };
    if secrets.contains_key("enable_password") {
        login.enable(secret("enable_password"))
    } else {
        login
    }
}

/// The sign-in of a stored SSH credential.
pub fn ssh_login_of(keys: &KeyRing, c: &store::Sealed) -> Result<sentinel_ssh::Login, SecretsError> {
    Ok(ssh_login(&c.settings, &open(keys, c.id, c.secrets.as_deref())?))
}

/// A sign-in of either sort.
pub enum SignIn {
    /// For the SNMP reader.
    Snmp(Login),
    /// For the SSH reader.
    Ssh(sentinel_ssh::Login),
}

fn sign_in(kind: &str, settings: &Value, secrets: &Object) -> Result<SignIn, SnmpError> {
    match Use::of(kind) {
        Some(Use::Ssh) => Ok(SignIn::Ssh(ssh_login(settings, secrets))),
        _ => login(kind, settings, secrets).map(SignIn::Snmp),
    }
}

/// A sign-in to try on a host, and where to.
pub struct Trial<L = Login> {
    /// Ready to use.
    pub login: L,
    /// The address or DNS name of the host, never one from the request.
    pub to: String,
    /// The host's port for it.
    pub port: u16,
    /// Its name.
    pub name: String,
}

/// [`trial_of_any`] with a saved credential for SNMP.
pub async fn trial(
    conn: &mut PgConnection,
    settings: &Settings,
    host: i64,
    id: i64,
) -> Result<Trial, CredentialError> {
    let t = trial_of_any(conn, settings, host, Some(id), None).await?;
    let SignIn::Snmp(login) = t.login else {
        return Err(wrong("credential_id", "Choose an SNMP credential."));
    };
    Ok(Trial {
        login,
        to: t.to,
        port: t.port,
        name: t.name,
    })
}

/// Gets a try ready: a saved credential, or one that is being typed in
/// (`input`, whose missing secrets come from the saved one). Like a poll,
/// it goes only where the credential may be used.
pub async fn trial_of_any(
    conn: &mut PgConnection,
    settings: &Settings,
    host: i64,
    id: Option<i64>,
    input: Option<&CredentialInput>,
) -> Result<Trial<SignIn>, CredentialError> {
    let to = hosts::get(conn, host, false)
        .await?
        .ok_or_else(|| wrong("host_id", "The host was not found."))?;
    let eval = Evaluator::load(conn).await?;
    let saved = match id {
        Some(id) => Some(find(conn, id).await?),
        None => None,
    };
    let secrets = match &saved {
        Some(c) => unseal(settings.keys(), c),
        None => Ok(Object::new()),
    };
    let (credential, login) = match (input, saved) {
        (Some(input), _) => {
            // It needs no name yet.
            let named = CredentialInput {
                name: "test".to_owned(),
                ..input.clone()
            };
            // Unreadable ones (another key) have to be entered again anyway.
            let c = check(&named, &secrets.unwrap_or_default())?;
            let login = sign_in(&input.kind, &c.settings, &c.secrets);
            (
                Credential {
                    id: 0,
                    name: input.name.trim().to_owned(),
                    kind: input.kind.clone(),
                    settings: c.settings,
                    secrets: None,
                    folders: c.folders,
                    host_groups: c.host_groups,
                    last_worked_at: None,
                    last_worked_host: None,
                    last_failed_at: None,
                    last_failed_host: None,
                    last_error: None,
                },
                login,
            )
        }
        (None, Some(c)) => {
            let login = sign_in(&c.kind, &c.settings, &secrets?);
            (c, login)
        }
        (None, None) => return Err(wrong("credential_id", "Choose a credential.")),
    };
    let places = Places::of(std::slice::from_ref(&credential));
    if !eval.facts(host).is_some_and(|f| places.allows(credential.id, f)) {
        return Err(wrong(
            "host_id",
            &format!(
                "The credential is not meant for {}. Add a place it is in.",
                to.name
            ),
        ));
    }
    let login = login.map_err(|e| CredentialError::NotNow(e.to_string()))?;
    let (port, usual) = match login {
        SignIn::Snmp(_) => ("snmp.port", 161),
        SignIn::Ssh(_) => ("ssh.port", 22),
    };
    Ok(Trial {
        login,
        port: eval
            .value(host, port)
            .and_then(|v| v.as_u64())
            .and_then(|p| u16::try_from(p).ok())
            .unwrap_or(usual),
        to: to
            .address
            .map(|a| a.addr().to_string())
            .or(to.dns_name)
            .ok_or_else(|| CredentialError::NotNow("The host has no address or DNS name.".to_owned()))?,
        name: to.name,
    })
}

pub(crate) fn text(settings: &Value, key: &str) -> Option<String> {
    settings.get(key).and_then(Value::as_str).map(str::to_owned)
}

pub(crate) fn when(seconds: i64) -> String {
    Timestamp::from_second(seconds)
        .unwrap_or(Timestamp::UNIX_EPOCH)
        .to_string()
}

/// What [`view`] needs of the rest of the configuration.
struct Around {
    folders: HashMap<i64, String>,
    groups: HashMap<i64, String>,
    hosts: HashMap<i64, String>,
    /// How many hosts try each credential.
    tried: HashMap<i64, usize>,
}

impl Around {
    async fn load(conn: &mut PgConnection, all: &[Credential]) -> Result<Self, StoreError> {
        let folders = crate::folders::views(&folders::list(conn).await?)
            .into_iter()
            .map(|f| {
                let name = if f.path.is_empty() {
                    f.name
                } else {
                    f.path.join(" / ")
                };
                (f.id, name)
            })
            .collect();
        let groups = host_groups::list(conn)
            .await?
            .into_iter()
            .map(|g| (g.id, g.name))
            .collect();
        let host_names: HashMap<i64, String> = hosts::list(conn)
            .await?
            .into_iter()
            .map(|h| (h.id, h.name))
            .collect();
        let eval = Evaluator::load(conn).await?;
        let places = Places::of(all);
        let mut tried = HashMap::new();
        for host in host_names.keys() {
            for setting in SETTINGS {
                for c in places.usable_of(&eval, *host, setting) {
                    *tried.entry(c).or_default() += 1;
                }
            }
        }
        Ok(Self {
            folders,
            groups,
            hosts: host_names,
            tried,
        })
    }
}

async fn view(
    conn: &mut PgConnection,
    keys: &KeyRing,
    c: &Credential,
    around: &Around,
) -> Result<CredentialView, StoreError> {
    let named = |ids: &[i64], names: &HashMap<i64, String>| -> Vec<Named> {
        ids.iter()
            .map(|id| Named {
                id: *id,
                name: names.get(id).cloned().unwrap_or_default(),
            })
            .collect()
    };
    let last = |at: Option<i64>, host: Option<i64>, error: Option<&String>| {
        at.map(|at| LastUse {
            at: when(at),
            host: host.and_then(|id| {
                around.hosts.get(&id).map(|name| Named {
                    id,
                    name: name.clone(),
                })
            }),
            error: error.cloned(),
        })
    };
    let privacy = text(&c.settings, "privacy");
    Ok(CredentialView {
        id: c.id,
        name: c.name.clone(),
        kind: c.kind.clone(),
        user: text(&c.settings, "user"),
        auth: text(&c.settings, "auth"),
        sign_in: text(&c.settings, "sign_in"),
        public_key: text(&c.settings, "public_key"),
        encrypted: c.kind == "ssh" || privacy.as_deref().is_some_and(|p| p != "none"),
        privacy,
        // Those that cannot be read (another key) have to be entered again.
        secrets_set: unseal(keys, c).unwrap_or_default().keys().cloned().collect(),
        folders: named(&c.folders, &around.folders),
        host_groups: named(&c.host_groups, &around.groups),
        used_by: store::uses(conn, c.id).await?,
        hosts: around.tried.get(&c.id).copied().unwrap_or(0),
        last_worked: last(c.last_worked_at, c.last_worked_host, None),
        last_failed: last(c.last_failed_at, c.last_failed_host, c.last_error.as_ref()),
    })
}

/// Every credential, by name.
pub async fn list(conn: &mut PgConnection, settings: &Settings) -> Result<Vec<CredentialView>, StoreError> {
    let all = store::list(conn).await?;
    let around = Around::load(conn, &all).await?;
    let mut out = Vec::with_capacity(all.len());
    for c in &all {
        out.push(view(conn, settings.keys(), c, &around).await?);
    }
    Ok(out)
}

async fn find(conn: &mut PgConnection, id: i64) -> Result<Credential, CredentialError> {
    store::list(conn)
        .await?
        .into_iter()
        .find(|c| c.id == id)
        .ok_or(CredentialError::NotFound)
}

/// One credential.
pub async fn get(
    conn: &mut PgConnection,
    settings: &Settings,
    id: i64,
) -> Result<CredentialView, CredentialError> {
    list(conn, settings)
        .await?
        .into_iter()
        .find(|c| c.id == id)
        .ok_or(CredentialError::NotFound)
}

/// Where someone wants to choose credentials.
#[derive(Debug, Clone, Copy)]
pub enum At {
    /// For the hosts of a folder.
    Folder(i64),
    /// For a host.
    Host(i64),
    /// Anywhere, for a rule.
    Anywhere,
}

/// The credentials to choose from. Someone limited to some sites sees only
/// those that may be used there.
pub async fn choices(
    conn: &mut PgConnection,
    scope: &Scope,
    at: At,
    to: Use,
) -> Result<Vec<CredentialChoice>, StoreError> {
    let mut all = store::list(conn).await?;
    all.retain(|c| Use::of(&c.kind) == Some(to));
    let places = Places::of(&all);
    let tree = folders::list(conn).await?;
    let facts = match at {
        At::Host(_) => crate::host_groups::HostGroups::facts(conn)
            .await
            .map_err(store_error)?,
        _ => HashMap::new(),
    };
    let in_scope: Vec<_> = match scope {
        Scope::All => Vec::new(),
        Scope::Folders { roots, .. } => roots.iter().map(|r| around(&tree, *r)).collect(),
    };
    let here = match at {
        At::Folder(id) => Some(around(&tree, id)),
        _ => None,
    };
    let seen = |id: i64| match scope {
        Scope::All => Allowed::Yes,
        Scope::Folders { .. } => in_scope
            .iter()
            .map(|(up, down)| places.in_folder(id, up, down))
            .max()
            .unwrap_or(Allowed::No),
    };
    Ok(all
        .into_iter()
        .filter(|c| seen(c.id) != Allowed::No)
        .map(|c| CredentialChoice {
            allowed: match at {
                At::Anywhere => seen(c.id),
                At::Folder(_) => here
                    .as_ref()
                    .map_or(Allowed::No, |(up, down)| places.in_folder(c.id, up, down)),
                At::Host(h) => match facts.get(&h) {
                    Some(f) if places.allows(c.id, f) => Allowed::Yes,
                    _ => Allowed::No,
                },
            },
            id: c.id,
            name: c.name,
            kind: c.kind,
        })
        .collect())
}

fn store_error(e: crate::host_groups::HostGroupError) -> StoreError {
    match e {
        crate::host_groups::HostGroupError::Store(e) => e,
        other => sqlx::Error::Protocol(other.to_string()).into(),
    }
}

// ---------------------------------------------------------------------------
// The setting

/// Checks that the credentials of a value exist, and keeps them from being
/// deleted until the end of the transaction.
pub(crate) async fn check_value(
    conn: &mut PgConnection,
    key: &str,
    value: &Value,
) -> Result<Option<String>, StoreError> {
    let ids = ids_in(value);
    let found = store::keep(conn, &ids).await?;
    if ids.iter().any(|id| !found.iter().any(|(f, _)| f == id)) {
        return Ok(Some("One of the credentials was not found.".to_owned()));
    }
    let to = Use::of_setting(key);
    if found.iter().any(|(_, kind)| Use::of(kind) != Some(to)) {
        let why = match to {
            Use::Snmp => "Choose SNMP credentials.",
            Use::Ssh => "Choose SSH credentials.",
        };
        return Ok(Some(why.to_owned()));
    }
    Ok(None)
}

fn not_for(name: &str, place: &str) -> String {
    format!(
        "The credential \"{name}\" is not meant for {place}. Someone who manages credentials can allow it."
    )
}

/// Why these credentials cannot be chosen on a folder, if they cannot.
pub(crate) async fn refused_in_folder(
    conn: &mut PgConnection,
    folder: i64,
    value: &Value,
) -> Result<Option<String>, StoreError> {
    let all = store::list(conn).await?;
    let places = Places::of(&all);
    let (up, down) = around(&folders::list(conn).await?, folder);
    Ok(ids_in(value)
        .into_iter()
        .find(|id| places.in_folder(*id, &up, &down) == Allowed::No)
        .and_then(|id| all.iter().find(|c| c.id == id))
        .map(|c| not_for(&c.name, "this folder")))
}

/// Why these credentials cannot be chosen on these hosts, if they cannot.
pub(crate) async fn refused_on_hosts(
    conn: &mut PgConnection,
    host_ids: &[i64],
    value: &Value,
) -> Result<Option<String>, StoreError> {
    let ids = ids_in(value);
    if ids.is_empty() {
        return Ok(None);
    }
    let all = store::list(conn).await?;
    let places = Places::of(&all);
    let facts = crate::host_groups::HostGroups::facts(conn)
        .await
        .map_err(store_error)?;
    for f in host_ids.iter().filter_map(|h| facts.get(h)) {
        if let Some(c) = ids
            .iter()
            .find(|id| !places.allows(**id, f))
            .and_then(|id| all.iter().find(|c| c.id == *id))
        {
            return Ok(Some(not_for(&c.name, &f.name)));
        }
    }
    Ok(None)
}

/// Names of credentials, for people.
pub(crate) async fn names(conn: &mut PgConnection) -> Result<HashMap<i64, String>, StoreError> {
    Ok(store::list(conn)
        .await?
        .into_iter()
        .map(|c| (c.id, c.name))
        .collect())
}

/// The setting in words: `network-ro, legacy-ro`.
pub(crate) fn in_words(value: &Value, names: &HashMap<i64, String>) -> String {
    let all: Vec<String> = ids_in(value)
        .into_iter()
        .map(|id| names.get(&id).cloned().unwrap_or_else(|| format!("#{id}")))
        .collect();
    if all.is_empty() {
        "(none)".to_owned()
    } else {
        all.join(", ")
    }
}

// ---------------------------------------------------------------------------
// Changing

pub(crate) struct Checked {
    pub(crate) name: String,
    pub(crate) settings: Value,
    pub(crate) secrets: Object,
    folders: Vec<i64>,
    host_groups: Vec<i64>,
}

fn printable(s: &str) -> bool {
    !s.chars().any(char::is_control)
}

/// The private key that was sent or is saved, and its public half.
fn private_key(given: Option<&str>, saved: &Object) -> Result<(String, String), String> {
    let text = given
        .or_else(|| saved.get("private_key").and_then(Value::as_str))
        .map(str::trim)
        .unwrap_or_default();
    if text.is_empty() {
        return Err("This is needed.".to_owned());
    }
    if text.len() > MAX_KEY {
        return Err("This is too long for a private key.".to_owned());
    }
    let public = sentinel_ssh::public_key(&text.into()).map_err(|e| e.to_string())?;
    Ok((text.to_owned(), public))
}

/// Checks the input; `saved` are the secrets there are.
pub(crate) fn check(input: &CredentialInput, saved: &Object) -> Result<Checked, CredentialError> {
    let mut e = BTreeMap::new();
    let mut bad = |field: &str, why: &str| {
        e.entry(field.to_owned()).or_insert_with(|| why.to_owned());
    };
    let name = input.name.trim();
    if !(1..=64).contains(&name.chars().count()) || !printable(name) {
        bad("name", "Enter a name of 1 to 64 characters.");
    }
    if Use::of(&input.kind).is_none() {
        bad("kind", "Choose SNMPv1, SNMPv2c, SNMPv3 or SSH.");
    }
    let mut settings = Object::new();
    let mut secrets = Object::new();
    let mut secret = |key: &str, given: Option<&String>, least: usize, why: &str| {
        let value = given
            .map(String::as_str)
            .or_else(|| saved.get(key).and_then(Value::as_str))
            .unwrap_or_default();
        if value.is_empty() {
            Some("This is needed.".to_owned())
        } else if value.len() < least || value.len() > 255 || !printable(value) {
            Some(why.to_owned())
        } else {
            secrets.insert(key.to_owned(), json!(value));
            None
        }
    };
    if input.kind == "snmp_v3" {
        let user = input.user.as_deref().unwrap_or_default().trim();
        // RFC 3414: 1 to 32 bytes.
        if user.is_empty() || user.len() > 32 || !printable(user) {
            bad("user", "Enter a user name of 1 to 32 characters.");
        }
        let auth = input.auth.as_deref().unwrap_or("sha256");
        if !AUTH.contains(&auth) {
            bad("auth", "Choose one of the SHA methods.");
        }
        let privacy = input.privacy.as_deref().unwrap_or("aes128");
        if !PRIVACY.contains(&privacy) {
            bad("privacy", "Choose one of the AES methods, or none.");
        }
        let rule = "Use 8 to 255 characters.";
        if let Some(why) = secret("auth_password", input.auth_password.as_ref(), 8, rule) {
            bad("auth_password", &why);
        }
        if privacy != "none"
            && let Some(why) = secret("privacy_password", input.privacy_password.as_ref(), 8, rule)
        {
            bad("privacy_password", &why);
        }
        settings.insert("user".to_owned(), json!(user));
        settings.insert("auth".to_owned(), json!(auth));
        settings.insert("privacy".to_owned(), json!(privacy));
    } else if input.kind == "ssh" {
        let user = input.user.as_deref().unwrap_or_default().trim();
        if user.is_empty() || user.chars().count() > 64 || !printable(user) {
            bad("user", "Enter a user name of 1 to 64 characters.");
        }
        let by = input.sign_in.as_deref().unwrap_or("password");
        let rule = "Use at most 255 characters.";
        if input.enable
            && let Some(why) = secret("enable_password", input.enable_password.as_ref(), 1, rule)
        {
            bad("enable_password", &why);
        }
        settings.insert("user".to_owned(), json!(user));
        settings.insert("sign_in".to_owned(), json!(by));
        settings.insert("enable".to_owned(), json!(input.enable));
        match by {
            "password" => {
                if let Some(why) = secret("password", input.password.as_ref(), 1, rule) {
                    bad("password", &why);
                }
            }
            "key" => match private_key(input.private_key.as_deref(), saved) {
                Ok((private, public)) => {
                    secrets.insert("private_key".to_owned(), json!(private));
                    settings.insert("public_key".to_owned(), json!(public));
                }
                Err(why) => bad("private_key", &why),
            },
            _ => bad("sign_in", "Choose a password or a key."),
        }
    } else if let Some(why) = secret(
        "community",
        input.community.as_ref(),
        1,
        "Use at most 255 characters.",
    ) {
        bad("community", &why);
    }
    let unique = |ids: &[i64]| {
        let mut ids = ids.to_vec();
        ids.sort_unstable();
        ids.dedup();
        ids
    };
    let (folders, host_groups) = (unique(&input.folders), unique(&input.host_groups));
    if folders.is_empty() && host_groups.is_empty() {
        bad("folders", "Choose where it may be used.");
    }
    if folders.len() + host_groups.len() > MAX_PLACES {
        bad("folders", "Choose at most 100 places.");
    }
    if !e.is_empty() {
        return Err(CredentialError::Invalid(e));
    }
    Ok(Checked {
        name: name.to_owned(),
        settings: Value::Object(settings),
        secrets,
        folders,
        host_groups,
    })
}

/// For the audit log: no secret, but which there are.
fn recorded(c: &Credential, secrets: &Object) -> Value {
    let mut out = json!({
        "name": c.name,
        "kind": c.kind,
        "secrets_set": secrets.keys().collect::<Vec<_>>(),
        "folders": c.folders,
        "host_groups": c.host_groups,
    });
    for (k, v) in c.settings.as_object().into_iter().flatten() {
        out[k] = v.clone();
    }
    out
}

async fn record(
    conn: &mut PgConnection,
    id: i64,
    before: Option<Value>,
    after: Option<Value>,
    actor: &Actor,
    origin: &Origin,
) -> Result<(), StoreError> {
    let action = match (&before, &after) {
        (None, _) => ChangeAction::Create,
        (_, None) => ChangeAction::Delete,
        _ => ChangeAction::Update,
    };
    let change = Change {
        object_type: "credential",
        object_id: &id.to_string(),
        action,
        before,
        after,
    };
    audit::record_change(conn, actor, origin, &change).await.map(drop)
}

/// Makes a credential (`id` `None`) or changes one.
pub async fn save(
    store_: &Store,
    settings: &Settings,
    id: Option<i64>,
    input: &CredentialInput,
    actor: &Actor,
    origin: &Origin,
) -> Result<CredentialView, CredentialError> {
    let mut conn = store_.pool().acquire().await?;
    let id = save_in(&mut conn, settings, id, input, actor, origin).await?;
    get(&mut conn, settings, id).await
}

/// [`save`] on this connection, as part of its transaction if it has one.
pub(crate) async fn save_in(
    conn: &mut PgConnection,
    settings: &Settings,
    id: Option<i64>,
    input: &CredentialInput,
    actor: &Actor,
    origin: &Origin,
) -> Result<i64, CredentialError> {
    let mut tx = conn.begin().await?;
    let was = match id {
        Some(id) => {
            store::lock(&mut tx, id).await?;
            Some(find(&mut tx, id).await?)
        }
        None if store::list(&mut tx).await?.len() >= MAX => {
            return Err(CredentialError::NotNow(
                "There are 200 credentials. Delete one you no longer need first.".to_owned(),
            ));
        }
        None => None,
    };
    // Unreadable ones (another key) have to be entered again anyway.
    let saved = was
        .as_ref()
        .and_then(|c| unseal(settings.keys(), c).ok())
        .unwrap_or_default();
    let checked = check(input, &saved)?;
    folders::lock_tree(&mut tx).await?;
    host_groups::lock(&mut tx).await?;
    let known: HashSet<i64> = folders::list(&mut tx).await?.into_iter().map(|f| f.id).collect();
    if checked.folders.iter().any(|f| !known.contains(f)) {
        return Err(wrong("folders", "A folder was not found."));
    }
    let known: HashSet<i64> = host_groups::list(&mut tx)
        .await?
        .into_iter()
        .map(|g| g.id)
        .collect();
    if checked.host_groups.iter().any(|g| !known.contains(g)) {
        return Err(wrong("host_groups", "A host group was not found."));
    }
    let fields = Fields {
        name: &checked.name,
        kind: &input.kind,
        settings: &checked.settings,
        folders: &checked.folders,
        host_groups: &checked.host_groups,
    };
    let saved_id = match id {
        Some(id) => store::update(&mut tx, id, &fields).await.map(|()| id),
        None => store::insert(&mut tx, &fields).await,
    }
    .map_err(|e| match e.unique_violation() {
        Some(store::NAME_TAKEN) => wrong("name", "Another credential already has this name."),
        _ => e.into(),
    })?;
    let secrets_changed = checked.secrets != saved;
    if secrets_changed {
        let plain = zeroize::Zeroizing::new(serde_json::to_string(&checked.secrets).unwrap_or_default());
        let sealed = settings.keys().seal(&context(saved_id), plain.as_bytes())?;
        store::set_secrets(&mut tx, saved_id, &sealed).await?;
    }
    let mut after = recorded(&find(&mut tx, saved_id).await?, &checked.secrets);
    if was.is_some() && secrets_changed {
        after["secrets_changed"] = json!(true);
    }
    let before = was.as_ref().map(|c| recorded(c, &saved));
    record(&mut tx, saved_id, before, Some(after), actor, origin).await?;
    tx.commit().await?;
    Ok(saved_id)
}

/// Deletes a credential that nothing chooses.
pub async fn delete(
    store_: &Store,
    settings: &Settings,
    id: i64,
    actor: &Actor,
    origin: &Origin,
) -> Result<(), CredentialError> {
    let mut tx = store_.pool().begin().await?;
    if !store::lock(&mut tx, id).await? {
        return Err(CredentialError::NotFound);
    }
    let was = find(&mut tx, id).await?;
    let uses = store::uses(&mut tx, id).await?;
    if !uses.is_empty() {
        return Err(CredentialError::NotNow(format!(
            "It is still used by {}. Choose another one there first.",
            uses.join(", ")
        )));
    }
    store::delete(&mut tx, id).await?;
    let secrets = unseal(settings.keys(), &was).unwrap_or_default();
    record(&mut tx, id, Some(recorded(&was, &secrets)), None, actor, origin).await?;
    tx.commit().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v3() -> CredentialInput {
        CredentialInput {
            name: " network-ro ".to_owned(),
            kind: "snmp_v3".to_owned(),
            user: Some("sentinel".to_owned()),
            auth_password: Some("authpass123".to_owned()),
            privacy_password: Some("privpass123".to_owned()),
            folders: vec![2, 1, 2],
            ..CredentialInput::default()
        }
    }

    fn fields(input: &CredentialInput) -> Vec<String> {
        match check(input, &Object::new()) {
            Err(CredentialError::Invalid(f)) => f.into_keys().collect(),
            _ => Vec::new(),
        }
    }

    #[test]
    fn input_is_checked() {
        let c = check(&v3(), &Object::new()).expect("valid");
        assert_eq!(c.name, "network-ro");
        assert_eq!(c.folders, [1, 2]);
        assert_eq!(
            c.settings,
            json!({"user": "sentinel", "auth": "sha256", "privacy": "aes128"})
        );
        // One that is not sent stays; one that is not needed goes.
        let kept = CredentialInput {
            auth_password: None,
            privacy: Some("none".to_owned()),
            privacy_password: None,
            ..v3()
        };
        let c = check(&kept, &c.secrets).expect("valid");
        assert_eq!(
            c.secrets,
            *json!({"auth_password": "authpass123"})
                .as_object()
                .expect("object")
        );

        let bad = CredentialInput {
            user: Some("x".repeat(33)),
            auth: Some("md5".to_owned()),
            privacy: Some("des".to_owned()),
            auth_password: Some("short".to_owned()),
            privacy_password: None,
            folders: vec![],
            ..v3()
        };
        assert_eq!(
            fields(&bad),
            [
                "auth",
                "auth_password",
                "folders",
                "privacy",
                "privacy_password",
                "user"
            ]
        );
        let bad = CredentialInput {
            kind: "web".to_owned(),
            ..v3()
        };
        assert!(fields(&bad).contains(&"kind".to_owned()));
        let v2 = CredentialInput {
            kind: "snmp_v2c".to_owned(),
            ..v3()
        };
        assert_eq!(fields(&v2), ["community"]);
        assert!(!format!("{:?}", v3()).contains("pass123"));
    }

    fn folder(id: i64, parent_id: Option<i64>) -> folders::Folder {
        folders::Folder {
            id,
            parent_id,
            name: String::new(),
            notes: String::new(),
            is_site: false,
            address: None,
            latitude: None,
            longitude: None,
            networks: Vec::new(),
        }
    }

    #[test]
    fn places_cover_what_is_below() {
        let tree = [
            folder(1, None),
            folder(2, Some(1)),
            folder(3, Some(2)),
            folder(4, Some(1)),
        ];
        let places = Places(HashMap::from([
            (7, (HashSet::from([2]), HashSet::new())),
            (8, (HashSet::new(), HashSet::from([5]))),
        ]));
        let at = |c, f| {
            let (up, down) = around(&tree, f);
            places.in_folder(c, &up, &down)
        };
        assert_eq!(at(7, 3), Allowed::Yes);
        assert_eq!(at(7, 2), Allowed::Yes);
        assert_eq!(at(7, 1), Allowed::Some);
        assert_eq!(at(7, 4), Allowed::No);
        assert_eq!(at(8, 4), Allowed::Some);
        assert_eq!(at(9, 1), Allowed::No);
    }
}
