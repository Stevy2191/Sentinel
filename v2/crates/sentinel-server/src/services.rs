//! Services: the checks on a host (task D5b). Adding, editing, pausing and
//! removing them, with their settings checked by the probe they use, every
//! change in the audit log and change history, and the latest result.
//! Developer notes: `v2/docs/dev/services.md`; user-facing:
//! `v2/help/services.md`.

use std::collections::BTreeMap;
use std::sync::Arc;

use secrecy::ExposeSecret;
use sentinel_store::audit::{self, Actor, ActorKind, Change, ChangeAction, Origin};
use sentinel_store::services::{self, NAME_TAKEN, Service};
use sentinel_store::{Store, StoreError, agents, device_offers, hosts, interfaces, problems};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use utoipa::ToSchema;

use crate::access::Scope;
use crate::agents::own::{self, Own};
use crate::agents::silence;
use crate::devices::{self, is_answers};
use crate::hosts::HostState;
use crate::media;
use crate::probes::{HTTP_SECRETS, HttpParams, ParamErrors, check_params, secret_context, secret_label};
use crate::scheduler::ProbeKind;
use crate::secrets::KeyRing;
use crate::virt;

/// The one secret of a media server or a cluster.
const KEY: &str = media::KEY;

/// What runs a service.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ServiceKind {
    /// Ping.
    Icmp,
    /// TCP port.
    Tcp,
    /// Website (D6).
    Http,
    /// TLS certificate (D6).
    Tls,
    /// DNS lookup (D7).
    Dns,
    /// Domain expiry (D7).
    Domain,
    /// Reports in by itself (D8); never polled.
    Push,
    /// Read from a device over SNMP ([`crate::devices`]): one poll answers
    /// all of a host's.
    Snmp,
    /// Days until a date in a custom field ([`crate::custom_fields`]),
    /// which adds and removes it; cannot be added by hand.
    Date,
    /// How a redundancy group is ([`crate::redundancy`]), which adds and
    /// removes it; cannot be added by hand.
    Group,
    /// Which servers of one site run at another ([`crate::moved`]), which
    /// adds and removes it; cannot be added by hand.
    Moved,
    /// Pings all through the minute, for the Latency page
    /// ([`crate::probes::LatencyParams`]).
    Latency,
    /// What a vendor says about its own service
    /// ([`crate::outside::check::VendorParams`]).
    Vendor,
    /// How the copies of a device's configuration do ([`crate::configs`]),
    /// which adds and removes it; cannot be added by hand.
    Config,
    /// What an agent on the host says ([`crate::agents::silence`]). Sentinel
    /// adds it with the agent; cannot be added by hand.
    Agent,
    /// What a media server says of itself ([`crate::media`]). The one with
    /// `part` = `answers` has its address and key.
    Media,
    /// What a hypervisor says of a cluster, a node or a machine
    /// ([`crate::virt`]). The one with `part` = `answers` has the address and
    /// the token of the cluster.
    Virt,
    /// A part of Sentinel, judged by the server itself
    /// ([`crate::health`]). Only on Sentinel's own host; cannot be added.
    #[serde(rename = "self")]
    SelfCheck,
}

impl ServiceKind {
    /// The stored word.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Icmp => "icmp",
            Self::Tcp => "tcp",
            Self::Http => "http",
            Self::Tls => "tls",
            Self::Dns => "dns",
            Self::Domain => "domain",
            Self::Push => "push",
            Self::Snmp => "snmp",
            Self::Date => "date",
            Self::Group => "group",
            Self::Moved => "moved",
            Self::Latency => "latency",
            Self::Vendor => "vendor",
            Self::Config => "config",
            Self::Agent => "agent",
            Self::Media => "media",
            Self::Virt => "virt",
            Self::SelfCheck => "self",
        }
    }

    pub(crate) fn parse(word: &str) -> Option<Self> {
        serde_json::from_value(Value::String(word.to_owned())).ok()
    }
}

/// The latest result of a check.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct CheckStatus {
    /// `OK`, `WARNING`, `CRITICAL`, `UNKNOWN` (host checks: `UP`, `DOWN`,
    /// `UNREACHABLE`).
    pub state: String,
    /// `soft` (still confirming) or `hard`.
    pub state_type: String,
    /// What the check said.
    pub output: String,
    /// When it last ran (RFC 3339, UTC).
    pub last_check: Option<String>,
}

/// A service as the API shows it.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct ServiceView {
    /// Id.
    pub id: i64,
    /// Host.
    pub host_id: i64,
    /// Name, unique on the host.
    pub name: String,
    /// What runs it.
    pub kind: ServiceKind,
    /// Probe settings (see the Help article of the check).
    #[schema(value_type = Object)]
    pub params: Value,
    /// Enabled, disabled or paused.
    pub state: HostState,
    /// Why it was disabled or paused.
    pub state_note: String,
    /// The latest result; `None` until it has run (PENDING).
    pub status: Option<CheckStatus>,
    /// Which secrets are stored (names only; values are never shown).
    pub secrets_set: Vec<String>,
    /// Push checks: the last ping, and the URL token right after it was
    /// made.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub push: Option<PushInfo>,
}

/// A push check's details.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct PushInfo {
    /// When the last ping arrived (RFC 3339, UTC); `None` before the first.
    pub last_ping: Option<String>,
    /// The token, shown only in the answer that made it (it is stored
    /// hashed and cannot be shown again).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
    /// The path to call, with the token (`/api/v2/push/<token>`); only
    /// with `token`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

/// A new push token.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct PushToken {
    /// The token. Shown once: it is stored hashed.
    pub token: String,
    /// The path to call (`/api/v2/push/<token>`).
    pub path: String,
}

/// Secret changes: a value sets the field, `null` clears it, a field that
/// is not mentioned keeps its stored value. Write-only: values are sealed
/// and never returned.
pub type SecretChanges = BTreeMap<String, Option<String>>;

/// A new service.
#[derive(Clone, Deserialize, ToSchema)]
pub struct ServiceInput {
    /// Name (1 to 128 characters, unique on the host in any case).
    pub name: String,
    /// What runs it. Cannot be changed later.
    pub kind: ServiceKind,
    /// Probe settings; `{}` takes every default.
    #[serde(default = "empty")]
    #[schema(value_type = Object)]
    pub params: Value,
    /// Secrets (website checks: `password`, `token`, `client_key`).
    #[serde(default)]
    #[schema(value_type = Object)]
    pub secrets: SecretChanges,
}

/// A service's editable fields.
#[derive(Clone, Deserialize, ToSchema)]
pub struct ServiceUpdate {
    /// Name.
    pub name: String,
    /// Probe settings (replaces them all).
    #[serde(default = "empty")]
    #[schema(value_type = Object)]
    pub params: Value,
    /// Secret changes; fields not mentioned are kept.
    #[serde(default)]
    #[schema(value_type = Object)]
    pub secrets: SecretChanges,
}

impl std::fmt::Debug for ServiceInput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ServiceInput")
            .field("name", &self.name)
            .field("kind", &self.kind)
            .field("params", &self.params)
            .field("secrets", &self.secrets.keys().collect::<Vec<_>>())
            .finish()
    }
}

impl std::fmt::Debug for ServiceUpdate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ServiceUpdate")
            .field("name", &self.name)
            .field("params", &self.params)
            .field("secrets", &self.secrets.keys().collect::<Vec<_>>())
            .finish()
    }
}

fn empty() -> Value {
    json!({})
}

/// Why a service change failed.
#[derive(Debug, thiserror::Error)]
pub enum ServiceError {
    /// No such service or host (or not in the caller's scope).
    #[error("The service was not found.")]
    NotFound,
    /// Fields are wrong (field -> message; settings are `params.<key>`).
    #[error("Some fields need attention.")]
    Invalid(ParamErrors),
    /// The host already has a service by this name.
    #[error("This host already has a service with this name.")]
    NameTaken,
    /// It comes from a custom field.
    #[error(
        "This reminder comes from a custom field. Change the date on the host, or the field under Tags and labels."
    )]
    FromField,
    /// It is that of a redundancy group.
    #[error("This check belongs to a redundancy group. Change or delete the group on the page of its site.")]
    FromGroup,
    /// It tells of servers that run at another site.
    #[error(
        "Sentinel adds this check while servers run at another site. To hear nothing of it, change \"Tell when it runs at another site\" under Thresholds and settings."
    )]
    FromMoved,
    /// It is about the copies of a configuration.
    #[error("Sentinel adds this check by itself. Pause it, or turn configuration backup off for this host.")]
    FromConfig,
    /// It is about the host's agent.
    #[error("Sentinel adds this check to every host with an agent. Pause it, or revoke the agent.")]
    FromAgent,
    /// Others are read from the device too, and need this one.
    #[error("Other checks of this host are read with this one and need it. Remove them first.")]
    Needed,
    /// A secret could not be sealed.
    #[error("A secret could not be stored: {0}")]
    Sealing(String),
    /// Database failure.
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl From<sqlx::Error> for ServiceError {
    fn from(e: sqlx::Error) -> Self {
        Self::Store(e.into())
    }
}

fn taken(e: StoreError) -> ServiceError {
    match e.unique_violation() {
        Some(NAME_TAKEN) => ServiceError::NameTaken,
        Some(services::ANSWERS_TAKEN) => ServiceError::Invalid(ParamErrors::from([(
            "kind".to_owned(),
            "This host has a check for this already.".to_owned(),
        )])),
        Some(services::MEDIA_TAKEN) => ServiceError::Invalid(ParamErrors::from([(
            "kind".to_owned(),
            "This host has a media server already. Add the other one as a host of its own.".to_owned(),
        )])),
        Some(services::VIRT_TAKEN) => ServiceError::Invalid(ParamErrors::from([(
            "kind".to_owned(),
            "This host has a hypervisor already. Add the other one as a host of its own.".to_owned(),
        )])),
        _ => e.into(),
    }
}

/// The agent answers by the file, so there is one check for each.
async fn one_for_a_log(
    conn: &mut sqlx::PgConnection,
    host: i64,
    kind: ServiceKind,
    params: &Value,
    but: Option<i64>,
) -> Result<(), ServiceError> {
    let own = Own::parse(params).filter(|_| kind == ServiceKind::Agent);
    if let Some(Ok(Own::Log(log))) = own
        && let Some(name) = agents::log_check(conn, host, &log.path, but).await?
    {
        let why = format!("The check \"{name}\" searches this file already. Add your words there.");
        return Err(ServiceError::Invalid(ParamErrors::from([(
            "params.path".to_owned(),
            why,
        )])));
    }
    Ok(())
}

fn check_name(name: &str, errors: &mut ParamErrors) -> String {
    let name = name.trim().to_owned();
    if name.is_empty() || name.chars().count() > 128 {
        errors.insert(
            "name".to_owned(),
            "Enter a name of 1 to 128 characters.".to_owned(),
        );
    } else if name.chars().any(char::is_control) {
        errors.insert(
            "name".to_owned(),
            "The name cannot contain control characters.".to_owned(),
        );
    } else if name.starts_with('@') {
        // `@device` has what was measured of the device itself (B4).
        errors.insert("name".to_owned(), "The name cannot start with @.".to_owned());
    }
    name
}

fn check_settings(kind: ServiceKind, params: &Value, errors: &mut ParamErrors) {
    if matches!(
        kind,
        ServiceKind::SelfCheck | ServiceKind::Group | ServiceKind::Moved | ServiceKind::Config
    ) || silence::is(kind.as_str(), params)
    {
        // Only which part or group it is: `update` refuses to change it.
        return;
    }
    let result = match ProbeKind::parse(kind.as_str()) {
        Some(probe) => check_params(probe, params),
        None if kind == ServiceKind::Agent => match Own::parse(params) {
            Some(own) => own.map(drop),
            None => devices::check_health(params),
        },
        None => crate::push::PushParams::parse(params).map(|_| ()),
    };
    if let Err(e) = result {
        for (k, v) in e {
            let key = if k.is_empty() {
                "params".to_owned()
            } else {
                format!("params.{k}")
            };
            errors.insert(key, v);
        }
    }
}

fn secret_limit(field: &str) -> usize {
    match field {
        "password" => 1_000,
        "token" => 8_000,
        _ => 16_000,
    }
}

/// Checks secret changes on their own (names, sizes, key format).
fn check_secrets(kind: ServiceKind, params: &Value, changes: &SecretChanges, errors: &mut ParamErrors) {
    let known: &[&str] = match kind {
        ServiceKind::Http => &HTTP_SECRETS,
        ServiceKind::Media | ServiceKind::Virt if is_answers(params) => &[KEY],
        _ => &[],
    };
    if known.is_empty() && !changes.is_empty() {
        errors.insert(
            "secrets".to_owned(),
            "This kind of check has no secrets.".to_owned(),
        );
        return;
    }
    for (field, value) in changes {
        let key = format!("secrets.{field}");
        if !known.contains(&field.as_str()) {
            errors.insert(key, "Not a secret of this check.".to_owned());
            continue;
        }
        let Some(v) = value else { continue };
        let pem = field == "client_key";
        if v.trim().is_empty() {
            errors.insert(key, "Enter a value, or send null to remove it.".to_owned());
        } else if v.len() > secret_limit(field) {
            errors.insert(key, format!("At most {} characters.", secret_limit(field)));
        } else if !pem && v.chars().any(char::is_control) {
            errors.insert(key, "Control characters are not allowed.".to_owned());
        } else if pem && let Err(why) = sentinel_probes::http::check_key_pem(v) {
            errors.insert(key, why);
        }
    }
}

/// A stored password or token goes only to the server it was typed for.
/// Otherwise someone could read it by pointing the check at their own. One
/// that the new settings do not use goes, or turning the sign-in off and on
/// again would get around this. Returns the changes with those removals.
fn check_server(was: &Service, input: &ServiceUpdate, errors: &mut ParamErrors) -> SecretChanges {
    let mut changes = input.secrets.clone();
    let moved = match was.kind.as_str() {
        device_offers::MEDIA => {
            let server = |params: &Value| media::Settings::parse(params).map(|s| s.address.server()).ok();
            Some(server(&was.params) != server(&input.params))
        }
        device_offers::VIRT => Some(!virt::same_server(&was.params, &input.params)),
        _ => None,
    };
    if let Some(moved) = moved {
        if moved && was.secrets.get(KEY).is_some() && !changes.contains_key(KEY) {
            errors.insert(
                format!("secrets.{KEY}"),
                "Enter the key again, since the address is on another server.".to_owned(),
            );
        }
        return changes;
    }
    let Ok(new) = HttpParams::parse(&input.params) else {
        return changes;
    };
    if HttpParams::parse(&was.params).is_ok_and(|old| old.server() == new.server()) {
        return changes;
    }
    // A certificate's key is never sent.
    for field in HTTP_SECRETS.into_iter().filter(|f| *f != "client_key") {
        if was.secrets.get(field).is_none() || changes.contains_key(field) {
            continue;
        }
        if new.secrets_needed().contains(&field) {
            errors.insert(
                format!("secrets.{field}"),
                format!(
                    "Enter the {} again, since the address is on another server.",
                    secret_label(field)
                ),
            );
        } else {
            changes.insert(field.to_owned(), None);
        }
    }
    changes
}

/// The secret names stored after `changes`.
fn merged_names(stored: &Value, changes: &SecretChanges) -> Vec<String> {
    let mut names: Vec<String> = stored
        .as_object()
        .map(|m| m.keys().cloned().collect())
        .unwrap_or_default();
    for (field, value) in changes {
        names.retain(|n| n != field);
        if value.is_some() {
            names.push(field.clone());
        }
    }
    names.sort();
    names
}

/// The service operations.
#[derive(Debug, Clone)]
pub struct Services {
    store: Store,
    keys: Arc<KeyRing>,
}

impl Services {
    /// Over this database; `keys` seals secrets.
    pub fn new(store: Store, keys: Arc<KeyRing>) -> Self {
        Self { store, keys }
    }

    /// After the settings and secret changes are valid on their own: the
    /// secrets the settings need are there, and a client certificate
    /// matches its key. Then seals the changes into `stored`.
    fn apply_secrets(
        &self,
        id: i64,
        kind: ServiceKind,
        params: &Value,
        stored: &Value,
        changes: &SecretChanges,
        errors: &mut ParamErrors,
    ) -> Result<Value, ServiceError> {
        let names = merged_names(stored, changes);
        if matches!(kind, ServiceKind::Media | ServiceKind::Virt)
            && is_answers(params)
            && !names.iter().any(|n| n == KEY)
        {
            errors
                .entry(format!("secrets.{KEY}"))
                .or_insert_with(|| "Enter the key.".to_owned());
        }
        if kind == ServiceKind::Http
            && let Ok(p) = HttpParams::parse(params)
        {
            for need in p.secrets_needed() {
                if !names.iter().any(|n| n == need) {
                    errors.insert(
                        format!("secrets.{need}"),
                        format!("Enter the {}.", secret_label(need)),
                    );
                }
            }
            if let Some(cert) = &p.client_cert
                && !errors.contains_key("secrets.client_key")
            {
                let key = match changes.get("client_key") {
                    Some(Some(k)) => Some(zeroize::Zeroizing::new(k.clone())),
                    _ => stored
                        .get("client_key")
                        .and_then(Value::as_str)
                        .and_then(|b64| self.keys.open_str(&secret_context(id, "client_key"), b64).ok())
                        .map(|k| zeroize::Zeroizing::new(k.expose_secret().to_owned())),
                };
                match key {
                    Some(k) => {
                        if sentinel_probes::http::check_identity(cert, &k).is_err() {
                            errors.insert(
                                "secrets.client_key".to_owned(),
                                "This key does not belong to the client certificate.".to_owned(),
                            );
                        }
                    }
                    None => {
                        errors.insert(
                            "secrets.client_key".to_owned(),
                            "The stored key could not be opened: enter it again.".to_owned(),
                        );
                    }
                }
            }
        }
        if !errors.is_empty() {
            return Err(ServiceError::Invalid(std::mem::take(errors)));
        }
        let mut out = stored.as_object().cloned().unwrap_or_default();
        for (field, value) in changes {
            match value {
                Some(v) => {
                    let sealed = self
                        .keys
                        .seal_str(&secret_context(id, field), v)
                        .map_err(|e| ServiceError::Sealing(e.to_string()))?;
                    out.insert(field.clone(), Value::String(sealed));
                }
                None => {
                    out.remove(field);
                }
            }
        }
        Ok(Value::Object(out))
    }

    async fn host_in_scope(
        conn: &mut sqlx::PgConnection,
        scope: &Scope,
        host_id: i64,
        lock: bool,
    ) -> Result<(), ServiceError> {
        hosts::get(conn, host_id, lock)
            .await?
            .filter(|h| scope.sees_folder(h.folder_id))
            .map(|_| ())
            .ok_or(ServiceError::NotFound)
    }

    async fn service_in_scope(
        conn: &mut sqlx::PgConnection,
        scope: &Scope,
        id: i64,
        lock: bool,
    ) -> Result<Service, ServiceError> {
        let s = services::get(conn, id, lock)
            .await?
            .ok_or(ServiceError::NotFound)?;
        Self::host_in_scope(conn, scope, s.host_id, false).await?;
        Ok(s)
    }

    async fn view(conn: &mut sqlx::PgConnection, s: Service) -> Result<ServiceView, ServiceError> {
        let status = services::statuses(conn, s.host_id)
            .await?
            .into_iter()
            .find(|(name, ..)| *name == s.name)
            .map(|(_, state, state_type, output, last_check)| CheckStatus {
                state,
                state_type,
                output,
                last_check,
            });
        let push = Self::push_info(conn, &s).await?;
        Ok(to_view(s, status, push))
    }

    async fn push_info(conn: &mut sqlx::PgConnection, s: &Service) -> Result<Option<PushInfo>, ServiceError> {
        if s.kind != ServiceKind::Push.as_str() {
            return Ok(None);
        }
        Ok(Some(PushInfo {
            last_ping: services::push_last(conn, s.id).await?,
            token: None,
            path: None,
        }))
    }

    /// Makes a token and stores its hash; returns it.
    async fn make_push_token(conn: &mut sqlx::PgConnection, id: i64) -> Result<PushToken, ServiceError> {
        let token = crate::push::new_token().map_err(|e| ServiceError::Sealing(e.to_string()))?;
        let hash =
            crate::push::token_hash(&token).ok_or_else(|| ServiceError::Sealing("bad token".to_owned()))?;
        services::set_push_token(conn, id, &hash).await?;
        Ok(PushToken {
            path: crate::push::path_for(&token),
            token,
        })
    }

    /// Replaces a push check's URL token: the old URL stops working at
    /// once. The new token is shown only in this answer.
    pub async fn new_push_token(
        &self,
        scope: &Scope,
        id: i64,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<PushToken, ServiceError> {
        let mut tx = self.store.pool().begin().await?;
        let s = Self::service_in_scope(&mut tx, scope, id, true).await?;
        if s.kind != ServiceKind::Push.as_str() {
            return Err(ServiceError::Invalid(ParamErrors::from([(
                "kind".to_owned(),
                "Only push checks have a URL token.".to_owned(),
            )])));
        }
        let made = Self::make_push_token(&mut tx, id).await?;
        audit::record_change(
            &mut tx,
            actor,
            origin,
            &Change {
                object_type: "service",
                object_id: &id.to_string(),
                action: ChangeAction::Update,
                before: Some(json!({"name": s.name, "host_id": s.host_id, "push_url": "previous"})),
                after: Some(json!({"name": s.name, "host_id": s.host_id, "push_url": "replaced"})),
            },
        )
        .await?;
        tx.commit().await?;
        Ok(made)
    }

    /// A host's services, by name, with their latest results.
    pub async fn list(&self, scope: &Scope, host_id: i64) -> Result<Vec<ServiceView>, ServiceError> {
        let mut conn = self.store.pool().acquire().await?;
        Self::host_in_scope(&mut conn, scope, host_id, false).await?;
        let statuses = services::statuses(&mut conn, host_id).await?;
        let mut out = Vec::new();
        for s in services::for_host(&mut conn, host_id).await? {
            let status = statuses.iter().find(|(name, ..)| *name == s.name).map(
                |(_, state, state_type, output, last_check)| CheckStatus {
                    state: state.clone(),
                    state_type: state_type.clone(),
                    output: output.clone(),
                    last_check: last_check.clone(),
                },
            );
            let push = Self::push_info(&mut conn, &s).await?;
            out.push(to_view(s, status, push));
        }
        Ok(out)
    }

    /// One service.
    pub async fn get(&self, scope: &Scope, id: i64) -> Result<ServiceView, ServiceError> {
        let mut conn = self.store.pool().acquire().await?;
        let s = Self::service_in_scope(&mut conn, scope, id, false).await?;
        Self::view(&mut conn, s).await
    }

    /// Adds a service to a host.
    pub async fn create(
        &self,
        scope: &Scope,
        host_id: i64,
        input: &ServiceInput,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<ServiceView, ServiceError> {
        let mut tx = self.store.pool().begin().await?;
        Self::host_in_scope(&mut tx, scope, host_id, true).await?;
        let view = self.create_in(&mut tx, host_id, input, actor, origin).await?;
        tx.commit().await?;
        Ok(view)
    }

    /// [`Services::create`] inside a transaction; the caller has checked
    /// that the host may be changed, and locked it.
    pub(crate) async fn create_in(
        &self,
        tx: &mut sqlx::PgConnection,
        host_id: i64,
        input: &ServiceInput,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<ServiceView, ServiceError> {
        let mut errors = ParamErrors::new();
        let name = check_name(&input.name, &mut errors);
        let by_itself = match input.kind {
            ServiceKind::SelfCheck => Some("Sentinel adds these checks to its own host by itself."),
            ServiceKind::Group => Some("Add a redundancy group to the site; Sentinel adds the check."),
            ServiceKind::Moved => Some("Sentinel adds this check while servers run at another site."),
            ServiceKind::Config => {
                Some("Sentinel adds these checks to devices whose configuration it copies.")
            }
            ServiceKind::Agent if silence::is("agent", &input.params) => {
                Some("Sentinel adds this check when the host gets an agent.")
            }
            ServiceKind::Date => Some("Fill in a custom field that reminds; Sentinel adds the check."),
            _ => None,
        };
        if let Some(why) = by_itself {
            errors.insert("kind".to_owned(), why.to_owned());
        }
        check_settings(input.kind, &input.params, &mut errors);
        check_secrets(input.kind, &input.params, &input.secrets, &mut errors);
        if !errors.is_empty() {
            return Err(ServiceError::Invalid(errors));
        }
        if input.kind == ServiceKind::Agent
            && let Some(Ok(own)) = Own::parse(&input.params)
            && let Some((part, key, most)) = own.most()
        {
            let have = agents::own_checks(&mut *tx, host_id, part).await?;
            if usize::try_from(have).is_ok_and(|n| n >= most) {
                let why = format!("A server can have {most} checks of this kind.");
                errors.insert(format!("params.{key}"), why);
                return Err(ServiceError::Invalid(errors));
            }
        }
        one_for_a_log(&mut *tx, host_id, input.kind, &input.params, None).await?;
        if let Some(port) = devices::port_id(&input.params).filter(|_| input.kind == ServiceKind::Snmp) {
            // Sentinel itself leaves it open whether a person wants it.
            let there = if actor.kind == ActorKind::System {
                interfaces::list(&mut *tx, host_id)
                    .await?
                    .iter()
                    .any(|p| p.id == port)
            } else {
                interfaces::set_watch(&mut *tx, host_id, port, true).await?
            };
            if !there {
                errors.insert(
                    "instance".to_owned(),
                    "The host does not have this port.".to_owned(),
                );
                return Err(ServiceError::Invalid(errors));
            }
        }
        if let Some((metric, instance)) = devices::wants(&input.params).filter(|_| {
            matches!(
                input.kind,
                ServiceKind::Snmp | ServiceKind::Agent | ServiceKind::Media | ServiceKind::Virt
            )
        }) {
            device_offers::decided(&mut *tx, host_id, input.kind.as_str(), &metric, &instance).await?;
        }
        if input.kind == ServiceKind::Snmp && !is_answers(&input.params) {
            Self::add_answers(&mut *tx, host_id, actor, origin).await?;
        }
        if input.kind == ServiceKind::Media && !media::is_answers(&input.params) {
            let all = services::for_host(&mut *tx, host_id).await?;
            let there = all
                .iter()
                .any(|s| s.kind == ServiceKind::Media.as_str() && media::is_answers(&s.params));
            if !there {
                errors.insert(
                    "kind".to_owned(),
                    "This host has no media server yet: add its address and key first.".to_owned(),
                );
                return Err(ServiceError::Invalid(errors));
            }
        }
        if input.kind == ServiceKind::Virt
            && !is_answers(&input.params)
            && !virt::answered(&mut *tx, host_id, &input.params).await?
        {
            errors.insert(
                "kind".to_owned(),
                "No hypervisor says anything about this host. Add one, or link this host to its machine under Virtualization."
                    .to_owned(),
            );
            return Err(ServiceError::Invalid(errors));
        }
        let id = services::insert(&mut *tx, host_id, &name, input.kind.as_str(), &input.params)
            .await
            .map_err(taken)?;
        // Sealing needs the id (it is part of the context).
        let sealed = self.apply_secrets(
            id,
            input.kind,
            &input.params,
            &json!({}),
            &input.secrets,
            &mut errors,
        )?;
        if !input.secrets.is_empty() {
            services::set_secrets(&mut *tx, id, &sealed).await?;
        }
        let made = if input.kind == ServiceKind::Push {
            Some(Self::make_push_token(&mut *tx, id).await?)
        } else {
            None
        };
        let s = services::get(&mut *tx, id, false)
            .await?
            .ok_or(ServiceError::NotFound)?;
        let mut after = Self::view(&mut *tx, s).await?;
        record(
            &mut *tx,
            actor,
            origin,
            id,
            ChangeAction::Create,
            None,
            Some(&after),
            &input.secrets,
        )
        .await?;
        if let (Some(made), Some(push)) = (made, after.push.as_mut()) {
            push.token = Some(made.token);
            push.path = Some(made.path);
        }
        Ok(after)
    }

    /// Adds "SNMP answers" to a host without it. What is read from a device
    /// needs it: it is the one problem when the device goes quiet.
    async fn add_answers(
        tx: &mut sqlx::PgConnection,
        host_id: i64,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<(), ServiceError> {
        let all = services::for_host(&mut *tx, host_id).await?;
        if all.iter().any(|s| s.kind == "snmp" && is_answers(&s.params)) {
            return Ok(());
        }
        let params = json!({"part": devices::ANSWERS});
        Self::add_own(
            tx,
            (host_id, devices::ANSWERS_NAME, "snmp", &params),
            actor,
            origin,
        )
        .await
    }

    /// Adds "Agent reports" to a host without it. Does nothing when another
    /// check has the name.
    pub(crate) async fn add_agent_reports(
        tx: &mut sqlx::PgConnection,
        host_id: i64,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<(), ServiceError> {
        let all = services::for_host(&mut *tx, host_id).await?;
        if all.iter().any(|s| silence::is(&s.kind, &s.params)) {
            return Ok(());
        }
        let mut name = silence::NAME.to_owned();
        while all.iter().any(|s| s.name.eq_ignore_ascii_case(&name)) {
            name.push_str(" (Sentinel)");
        }
        Self::add_own(tx, (host_id, &name, "agent", &silence::params()), actor, origin).await
    }

    /// Removes all checks of a host's agent, which is gone for good.
    pub(crate) async fn remove_agent_checks(
        tx: &mut sqlx::PgConnection,
        host_id: i64,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<(), ServiceError> {
        let all = services::for_host(&mut *tx, host_id).await?;
        for s in all.into_iter().filter(|s| s.kind == device_offers::AGENT) {
            let (id, name) = (s.id, s.name.clone());
            let before = Self::view(&mut *tx, s).await?;
            remove_in(&mut *tx, id, host_id, &name, "The agent was removed").await?;
            let none = SecretChanges::new();
            record(
                &mut *tx,
                actor,
                origin,
                id,
                ChangeAction::Delete,
                Some(&before),
                None,
                &none,
            )
            .await?;
        }
        // With the next agent it starts as a new host does.
        device_offers::forget(tx, host_id, device_offers::AGENT).await?;
        Ok(())
    }

    /// Removes every check that only this cluster answers, on any host: nobody
    /// will ever answer them again. The one with its address stays.
    pub(crate) async fn remove_virt_checks(
        tx: &mut sqlx::PgConnection,
        cluster: i64,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<(), ServiceError> {
        for id in sentinel_store::virt::checks_elsewhere(&mut *tx, cluster).await? {
            Self::remove_virt_check(&mut *tx, id, actor, origin).await?;
        }
        Self::remove_virt_checks_of(tx, cluster, false, actor, origin).await
    }

    /// Removes the checks that a host has as a machine, or as a node or a
    /// cluster, because it is none.
    pub(crate) async fn remove_virt_checks_of(
        tx: &mut sqlx::PgConnection,
        host: i64,
        machine: bool,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<(), ServiceError> {
        let mut all = services::for_host(&mut *tx, host).await?;
        all.retain(|s| s.kind == device_offers::VIRT && !is_answers(&s.params));
        for s in all.iter().filter(|s| virt::of_machine(&s.params) == machine) {
            Self::remove_virt_check(&mut *tx, s.id, actor, origin).await?;
        }
        Ok(())
    }

    async fn remove_virt_check(
        tx: &mut sqlx::PgConnection,
        id: i64,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<(), ServiceError> {
        {
            let Some(s) = services::get(&mut *tx, id, true).await? else {
                return Ok(());
            };
            let (host, name) = (s.host_id, s.name.clone());
            let before = Self::view(&mut *tx, s).await?;
            remove_in(&mut *tx, id, host, &name, "The hypervisor was removed").await?;
            let none = SecretChanges::new();
            record(
                &mut *tx,
                actor,
                origin,
                id,
                ChangeAction::Delete,
                Some(&before),
                None,
                &none,
            )
            .await?;
        }
        Ok(())
    }

    /// Adds a check that Sentinel made: host, name, kind and settings.
    async fn add_own(
        tx: &mut sqlx::PgConnection,
        (host_id, name, kind, params): (i64, &str, &str, &Value),
        actor: &Actor,
        origin: &Origin,
    ) -> Result<(), ServiceError> {
        let id = services::insert(&mut *tx, host_id, name, kind, params)
            .await
            .map_err(taken)?;
        let s = services::get(&mut *tx, id, false)
            .await?
            .ok_or(ServiceError::NotFound)?;
        let after = Self::view(&mut *tx, s).await?;
        let none = SecretChanges::new();
        record(
            tx,
            actor,
            origin,
            id,
            ChangeAction::Create,
            None,
            Some(&after),
            &none,
        )
        .await?;
        Ok(())
    }

    /// Copies a host's services to a new host (Clone host): settings,
    /// secrets (when `with_secrets`: the caller may edit the source) and
    /// state. Settings that name the old host name the new one. A push
    /// check gets its own address, returned once as for a new one. A
    /// service that cannot run like that is copied paused, with a note
    /// saying what it needs. The caller has checked both hosts.
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn copy_in(
        &self,
        tx: &mut sqlx::PgConnection,
        from: i64,
        to: i64,
        repoint: &crate::repoint::Repoint,
        with_secrets: bool,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<Vec<ServiceView>, ServiceError> {
        let mut out = Vec::new();
        for s in services::for_host(&mut *tx, from).await? {
            let kind = ServiceKind::parse(&s.kind).ok_or(ServiceError::NotFound)?;
            // Sentinel's own parts are only on its own host; a warranty, a
            // redundancy group and copies are of one device, and a key is for
            // one media server or cluster.
            if matches!(
                kind,
                ServiceKind::SelfCheck
                    | ServiceKind::Date
                    | ServiceKind::Group
                    | ServiceKind::Moved
                    | ServiceKind::Config
                    | ServiceKind::Agent
                    | ServiceKind::Media
                    | ServiceKind::Virt
            ) {
                continue;
            }
            // Ports are of one device. The other finds its own.
            if kind == ServiceKind::Snmp && devices::port_id(&s.params).is_some() {
                continue;
            }
            let mut params = s.params.clone();
            if let Some(p) = params.as_object_mut() {
                p.remove(devices::USUAL);
            }
            let mut needs = repoint.params(kind, &mut params).err();
            let id = services::insert(&mut *tx, to, &s.name, &s.kind, &params)
                .await
                .map_err(taken)?;
            let mut secrets = serde_json::Map::new();
            for (field, sealed) in s.secrets.as_object().into_iter().flatten() {
                // Sealed for one service: open it and seal it for the copy.
                let value = sealed
                    .as_str()
                    .filter(|_| with_secrets)
                    .and_then(|b64| self.keys.open_str(&secret_context(s.id, field), b64).ok());
                let Some(value) = value else {
                    needs = Some("enter its sign-in secrets");
                    continue;
                };
                let sealed = self
                    .keys
                    .seal_str(&secret_context(id, field), value.expose_secret())
                    .map_err(|e| ServiceError::Sealing(e.to_string()))?;
                secrets.insert(field.clone(), Value::String(sealed));
            }
            if !secrets.is_empty() {
                services::set_secrets(&mut *tx, id, &Value::Object(secrets)).await?;
            }
            if s.state != "enabled" {
                services::set_state(&mut *tx, id, &s.state, &s.state_note).await?;
            } else if let Some(needs) = needs {
                let note = format!("Copied from another host: {needs}, then turn it on.");
                services::set_state(&mut *tx, id, "paused", &note).await?;
            }
            let made = if kind == ServiceKind::Push {
                Some(Self::make_push_token(&mut *tx, id).await?)
            } else {
                None
            };
            let copy = services::get(&mut *tx, id, false)
                .await?
                .ok_or(ServiceError::NotFound)?;
            let mut after = Self::view(&mut *tx, copy).await?;
            record(
                &mut *tx,
                actor,
                origin,
                id,
                ChangeAction::Create,
                None,
                Some(&after),
                &SecretChanges::new(),
            )
            .await?;
            if let (Some(made), Some(push)) = (made, after.push.as_mut()) {
                push.token = Some(made.token);
                push.path = Some(made.path);
            }
            out.push(after);
        }
        Ok(out)
    }

    /// Renames a service or changes its settings. A rename keeps its
    /// results, problems and graphs.
    pub async fn update(
        &self,
        scope: &Scope,
        id: i64,
        input: &ServiceUpdate,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<ServiceView, ServiceError> {
        let mut tx = self.store.pool().begin().await?;
        let s = Self::service_in_scope(&mut tx, scope, id, true).await?;
        let kind = ServiceKind::parse(&s.kind).ok_or(ServiceError::NotFound)?;
        if kind == ServiceKind::Date {
            return Err(ServiceError::FromField);
        }
        if kind == ServiceKind::Group {
            return Err(ServiceError::FromGroup);
        }
        if kind == ServiceKind::Moved {
            return Err(ServiceError::FromMoved);
        }
        let mut errors = ParamErrors::new();
        let name = check_name(&input.name, &mut errors);
        check_settings(kind, &input.params, &mut errors);
        // The levels of a device's value are not what it watches, nor is what
        // it usually is. Without that, the next poll says what is usual.
        let watched = |params: &Value| {
            let mut params = params.clone();
            if matches!(
                kind,
                ServiceKind::Snmp | ServiceKind::Agent | ServiceKind::Media | ServiceKind::Virt
            ) && let Some(p) = params.as_object_mut()
            {
                // It may move, but it stays the same media server or cluster.
                if matches!(kind, ServiceKind::Media | ServiceKind::Virt) && p.contains_key("app") {
                    p.retain(|k, _| k == "part" || k == "app");
                }
                p.remove("levels");
                p.remove(devices::USUAL);
                // One value, a file, a job: a person chose it, and may choose
                // another.
                let part = p.get("part").and_then(Value::as_str);
                if part == Some(devices::single::VALUE) || own::is(part) {
                    p.retain(|k, _| k == "part");
                }
            }
            params
        };
        if matches!(
            kind,
            ServiceKind::SelfCheck
                | ServiceKind::Snmp
                | ServiceKind::Config
                | ServiceKind::Agent
                | ServiceKind::Media
                | ServiceKind::Virt
        ) && watched(&input.params) != watched(&s.params)
        {
            errors.insert(
                "params".to_owned(),
                "What this check watches cannot be changed.".to_owned(),
            );
        }
        check_secrets(kind, &input.params, &input.secrets, &mut errors);
        if !errors.is_empty() {
            return Err(ServiceError::Invalid(errors));
        }
        one_for_a_log(&mut tx, s.host_id, kind, &input.params, Some(id)).await?;
        let secrets = if matches!(kind, ServiceKind::Http | ServiceKind::Media | ServiceKind::Virt) {
            check_server(&s, input, &mut errors)
        } else {
            input.secrets.clone()
        };
        let sealed = self.apply_secrets(id, kind, &input.params, &s.secrets, &secrets, &mut errors)?;
        if name == s.name && input.params == s.params && secrets.is_empty() {
            return Self::view(&mut tx, s).await;
        }
        let host_id = s.host_id;
        let old_name = s.name.clone();
        let before = Self::view(&mut tx, s).await?;
        services::update(&mut tx, id, &name, &input.params)
            .await
            .map_err(taken)?;
        if !secrets.is_empty() {
            services::set_secrets(&mut tx, id, &sealed).await?;
        }
        if name != old_name {
            services::rename_history(&mut tx, host_id, &old_name, &name).await?;
        }
        let s = services::get(&mut tx, id, false)
            .await?
            .ok_or(ServiceError::NotFound)?;
        let after = Self::view(&mut tx, s).await?;
        record(
            &mut tx,
            actor,
            origin,
            id,
            ChangeAction::Update,
            Some(&before),
            Some(&after),
            &secrets,
        )
        .await?;
        tx.commit().await?;
        Ok(after)
    }

    /// Gives a service the name that Sentinel has for it now, unless it has
    /// another one than `from` by now. Whether it did.
    pub(crate) async fn rename(
        &self,
        id: i64,
        from: &str,
        to: &str,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<bool, ServiceError> {
        let s = {
            let mut conn = self.store.pool().acquire().await?;
            services::get(&mut conn, id, false).await?
        };
        let Some(s) = s.filter(|s| s.name == from) else {
            return Ok(false);
        };
        let input = ServiceUpdate {
            name: to.to_owned(),
            params: s.params,
            secrets: SecretChanges::new(),
        };
        self.update(&Scope::All, id, &input, actor, origin).await?;
        Ok(true)
    }

    /// Enables, disables or pauses a service. Pausing or disabling closes
    /// its open problems with a note and drops its latest result (#30).
    pub async fn set_state(
        &self,
        scope: &Scope,
        id: i64,
        state: HostState,
        note: &str,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<ServiceView, ServiceError> {
        let note = note.trim();
        if note.chars().count() > 500 {
            return Err(ServiceError::Invalid(ParamErrors::from([(
                "note".to_owned(),
                "At most 500 characters.".to_owned(),
            )])));
        }
        let note = if state == HostState::Enabled { "" } else { note };
        let mut tx = self.store.pool().begin().await?;
        let s = Self::service_in_scope(&mut tx, scope, id, true).await?;
        let word = match state {
            HostState::Enabled => "enabled",
            HostState::Disabled => "disabled",
            HostState::Paused => "paused",
        };
        if s.state == word && s.state_note == note {
            return Self::view(&mut tx, s).await;
        }
        let (host_id, name, was) = (s.host_id, s.name.clone(), s.state.clone());
        let before = Self::view(&mut tx, s).await?;
        services::set_state(&mut tx, id, word, note).await?;
        if state != HostState::Enabled && was != word {
            let why = match (state, note.is_empty()) {
                (HostState::Paused, true) => "Service paused".to_owned(),
                (HostState::Paused, false) => format!("Service paused: {note}"),
                (_, true) => "Service disabled".to_owned(),
                (_, false) => format!("Service disabled: {note}"),
            };
            problems::close_service(&mut tx, host_id, &name, &why).await?;
            problems::clear_service_status(&mut tx, host_id, &name).await?;
        }
        let s = services::get(&mut tx, id, false)
            .await?
            .ok_or(ServiceError::NotFound)?;
        let after = Self::view(&mut tx, s).await?;
        record(
            &mut tx,
            actor,
            origin,
            id,
            ChangeAction::Update,
            Some(&before),
            Some(&after),
            &SecretChanges::new(),
        )
        .await?;
        tx.commit().await?;
        Ok(after)
    }

    /// Removes a service: its open problems close ("Service removed"), its
    /// latest result and graphs go. Closed problems stay in the history.
    pub async fn delete(
        &self,
        scope: &Scope,
        id: i64,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<(), ServiceError> {
        let mut tx = self.store.pool().begin().await?;
        let s = Self::service_in_scope(&mut tx, scope, id, true).await?;
        if s.kind == ServiceKind::Date.as_str() {
            return Err(ServiceError::FromField);
        }
        if s.kind == ServiceKind::Group.as_str() {
            return Err(ServiceError::FromGroup);
        }
        if s.kind == ServiceKind::Moved.as_str() {
            return Err(ServiceError::FromMoved);
        }
        if s.kind == ServiceKind::Config.as_str() {
            return Err(ServiceError::FromConfig);
        }
        if silence::is(&s.kind, &s.params) {
            return Err(ServiceError::FromAgent);
        }
        let (host_id, name) = (s.host_id, s.name.clone());
        if matches!(s.kind.as_str(), "snmp" | "media") && is_answers(&s.params) {
            let all = services::for_host(&mut tx, host_id).await?;
            if all.iter().any(|o| o.kind == s.kind && o.id != id) {
                return Err(ServiceError::Needed);
            }
        }
        if let Some(port) = devices::port_id(&s.params).filter(|_| s.kind == "snmp") {
            // So that it does not come back by itself.
            interfaces::set_watch(&mut tx, host_id, port, false).await?;
        }
        if s.kind == ServiceKind::Virt.as_str() && is_answers(&s.params) {
            Self::remove_virt_checks(&mut tx, host_id, actor, origin).await?;
        }
        let before = Self::view(&mut tx, s).await?;
        remove_in(&mut tx, id, host_id, &name, "Service removed").await?;
        record(
            &mut tx,
            actor,
            origin,
            id,
            ChangeAction::Delete,
            Some(&before),
            None,
            &SecretChanges::new(),
        )
        .await?;
        tx.commit().await?;
        Ok(())
    }
}

/// Removes a service and what hangs on it. Closed problems stay.
pub(crate) async fn remove_in(
    conn: &mut sqlx::PgConnection,
    id: i64,
    host_id: i64,
    name: &str,
    why: &str,
) -> Result<(), StoreError> {
    problems::close_service(conn, host_id, name, why).await?;
    problems::clear_service_status(conn, host_id, name).await?;
    services::forget_series(conn, host_id, name).await?;
    sentinel_store::triggers::delete_for_service(conn, host_id, name).await?;
    services::delete(conn, id).await?;
    Ok(())
}

fn to_view(s: Service, status: Option<CheckStatus>, push: Option<PushInfo>) -> ServiceView {
    let mut secrets_set: Vec<String> = s
        .secrets
        .as_object()
        .map(|m| m.keys().cloned().collect())
        .unwrap_or_default();
    secrets_set.sort();
    ServiceView {
        secrets_set,
        id: s.id,
        host_id: s.host_id,
        name: s.name,
        kind: ServiceKind::parse(&s.kind).unwrap_or(ServiceKind::Push),
        params: s.params,
        state: match s.state.as_str() {
            "disabled" => HostState::Disabled,
            "paused" => HostState::Paused,
            _ => HostState::Enabled,
        },
        state_note: s.state_note,
        status,
        push,
    }
}

#[allow(clippy::too_many_arguments)]
async fn record(
    conn: &mut sqlx::PgConnection,
    actor: &Actor,
    origin: &Origin,
    id: i64,
    action: ChangeAction,
    before: Option<&ServiceView>,
    after: Option<&ServiceView>,
    secrets: &SecretChanges,
) -> Result<(), ServiceError> {
    // The latest result is not configuration: keep it out of the history.
    // Secrets: only which fields were set or removed, never a value.
    let clean = |v: &ServiceView| {
        let mut j = json!(v);
        if let Some(o) = j.as_object_mut() {
            o.remove("status");
            o.remove("push");
        }
        j
    };
    let changed: Vec<Value> = secrets
        .iter()
        .map(|(k, v)| json!({"field": k, "change": if v.is_some() { "set" } else { "removed" }}))
        .collect();
    let after = after.map(|v| {
        let mut j = clean(v);
        if !changed.is_empty()
            && let Some(o) = j.as_object_mut()
        {
            o.insert("secrets_changed".to_owned(), Value::Array(changed.clone()));
        }
        j
    });
    audit::record_change(
        conn,
        actor,
        origin,
        &Change {
            object_type: "service",
            object_id: &id.to_string(),
            action,
            before: before.map(clean),
            after,
        },
    )
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_settings_are_checked() {
        let mut e = ParamErrors::new();
        assert_eq!(check_name("  SSH  ", &mut e), "SSH");
        assert_eq!(
            merged_names(
                &json!({"password": "x", "token": "y"}),
                &SecretChanges::from([
                    ("password".to_owned(), None),
                    ("client_key".to_owned(), Some("k".to_owned()))
                ])
            ),
            vec!["client_key", "token"]
        );
        check_name("", &mut e);
        check_settings(ServiceKind::Tcp, &json!({"port": 70000, "colour": "red"}), &mut e);
        check_settings(ServiceKind::Push, &json!([]), &mut e);
        assert_eq!(
            e.keys().map(String::as_str).collect::<Vec<_>>(),
            vec!["name", "params", "params.colour", "params.port"]
        );
        for k in [
            ServiceKind::Icmp,
            ServiceKind::Tcp,
            ServiceKind::Http,
            ServiceKind::Tls,
            ServiceKind::Dns,
            ServiceKind::Domain,
            ServiceKind::Latency,
            ServiceKind::Vendor,
            ServiceKind::Date,
            ServiceKind::Push,
            ServiceKind::Snmp,
            ServiceKind::Media,
            ServiceKind::Virt,
            ServiceKind::SelfCheck,
        ] {
            assert_eq!(ServiceKind::parse(k.as_str()), Some(k));
        }
    }
}
