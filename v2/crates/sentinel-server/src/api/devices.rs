//! What a device is (phase 3, C2): `/api/v2/devices/detect` for Add host,
//! and `/api/v2/hosts/{id}/device` for its page. Developer notes:
//! `v2/docs/dev/devices.md`.

use std::net::SocketAddr;
use std::time::Duration;

use axum::extract::{Path, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use sentinel_probes::dns::{DnsQuery, lookup, record_type};
use sentinel_profiles::format::{HostKind, Recommend};
use sentinel_snmp::{Device, Limits, SnmpError};
use sentinel_state::ServiceState;
use sentinel_state::threshold::Memory;
use sentinel_store::audit::{AuditEvent, Outcome};
use sentinel_store::host_inventory::{self, Facts, ITSELF};
use sentinel_store::{credentials as saved, snmp_devices};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::sync::Semaphore;
use utoipa::ToSchema;

use super::auth::{Caller, field_error};
use super::{ApiError, ApiJson, AppState};
use crate::access::Permission;
use crate::access::Scope;
use crate::connections::around::{self as near_by, Around};
use crate::credentials::{self, Allowed, At, Named, Use};
use crate::devices::health::{Health, Sample};
use crate::devices::look::{self, Found};
use crate::devices::{ANSWERS, ANSWERS_NAME, RESTART, RESTART_NAME, uptime};
use crate::devices::{iftable, neighbors, profiles};
use crate::folders::Folders;
use crate::tools::targets;

/// Looks at once, for everyone together.
static LOOKS: Semaphore = Semaphore::const_new(8);
/// Credentials that are tried at most, and for how long all together.
const MOST_TRIES: usize = 6;
const LONGEST: Duration = Duration::from_secs(20);
/// Changes shown with a device.
const CHANGES: i64 = 50;

/// Routes merged into `/api/v2`.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/devices/detect", post(detect))
        .route("/devices/around", post(around))
}

/// Routes of one host.
pub fn host_routes() -> Router<AppState> {
    Router::new()
        .route("/{id}/device", get(of_host))
        .route("/{id}/inventory", get(inventory))
}

/// The profile of a device.
#[derive(Debug, Serialize, ToSchema)]
pub struct ProfileName {
    /// Its id.
    pub id: String,
    /// Its name.
    pub name: String,
}

impl ProfileName {
    pub(super) fn of(id: String) -> Self {
        let name = profiles::current()
            .get(&id)
            .map_or_else(|| id.clone(), |p| p.name.clone());
        Self { id, name }
    }
}

/// What a device says it is. Everything in it is text from the device.
#[derive(Debug, Default, Serialize, ToSchema)]
pub struct DeviceFacts {
    /// Who made it.
    pub vendor: Option<String>,
    /// Model.
    pub model: Option<String>,
    /// Operating system or firmware.
    pub os: Option<String>,
    /// Its version.
    pub version: Option<String>,
    /// Serial number.
    pub serial: Option<String>,
    /// The name that is set on it.
    pub name: Option<String>,
    /// The location that is set on it.
    pub location: Option<String>,
    /// The contact that is set on it.
    pub contact: Option<String>,
}

impl From<Facts> for DeviceFacts {
    fn from(mut f: Facts) -> Self {
        let mut take = |k: &str| f.remove(k);
        Self {
            vendor: take("vendor"),
            model: take("model"),
            os: take("os"),
            version: take("version"),
            serial: take("serial"),
            name: take("name"),
            location: take("location"),
            contact: take("contact"),
        }
    }
}

/// Which device to look at.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct DetectInput {
    /// Address or DNS name.
    pub address: String,
    /// The folder it will be in: it decides which credentials may be tried.
    pub folder_id: i64,
    /// Only these credentials, in this order. Without them, those that the
    /// folder says, or else all that may be used in it.
    #[serde(default)]
    pub credential_ids: Vec<i64>,
    /// The port, when it is not the folder's.
    #[serde(default)]
    #[schema(minimum = 1)]
    pub port: Option<u16>,
}

/// Which device to ask for its neighbors, after `/devices/detect` found it.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct AroundInput {
    /// Address or DNS name.
    pub address: String,
    /// The folder it will be in.
    pub folder_id: i64,
    /// The credential it accepts.
    pub credential_id: i64,
    /// The port, when it is not the folder's.
    #[serde(default)]
    #[schema(minimum = 1)]
    pub port: Option<u16>,
    /// Others can be behind it. `false` for an access point, a printer or
    /// a server.
    #[serde(default = "yes")]
    pub leads: bool,
}

const fn yes() -> bool {
    true
}

/// A credential that did not work.
#[derive(Debug, Serialize, ToSchema)]
pub struct TriedCredential {
    /// Its id.
    pub id: i64,
    /// Its name.
    pub name: String,
    /// What happened.
    pub error: String,
}

/// What was found.
#[derive(Debug, Serialize, ToSchema)]
pub struct DetectReply {
    /// It can be read over SNMP.
    pub ok: bool,
    /// It answered over SNMP, if only to say no or to give no data.
    pub answered: bool,
    /// What happened, in words.
    pub message: String,
    /// The address that was asked.
    pub address: String,
    /// The credential it accepts.
    pub credential: Option<Named>,
    /// Those it did not accept.
    pub tried: Vec<TriedCredential>,
    /// A name for the host: from reverse DNS, or else the device's own.
    pub suggested_name: Option<String>,
    /// The kind of host: `network`, `ups` or `printer`; `null` when it
    /// cannot be told.
    pub kind: Option<String>,
    /// The Role tag it will get (the key of a built-in choice).
    pub role: Option<String>,
    /// Its profile.
    pub profile: Option<ProfileName>,
    /// What it is.
    pub facts: DeviceFacts,
    /// Its own description of itself.
    pub description: Option<String>,
    /// Seconds since it started.
    pub uptime_seconds: Option<i64>,
    /// What can be watched, "SNMP answers" first; empty when it does not answer.
    pub offers: Vec<Offer>,
}

/// Something of a device that can be watched. To watch it, add a service of
/// the kind `snmp` with this name and these settings.
#[derive(Debug, Serialize, ToSchema)]
pub struct Offer {
    /// A name for the check. Its last part can be text from the device.
    pub name: String,
    /// The settings of the check.
    #[schema(value_type = Object)]
    pub params: serde_json::Value,
    /// `watch`: checked when nobody chooses; `graph`: a graph is enough, and
    /// it is kept without a check; `offer`: for who wants it.
    pub recommend: String,
    /// How it is now, in words.
    pub now: String,
    /// `ok`, `warning`, `critical` or `unknown`: how a check would judge that.
    pub state: String,
    /// The number, when it is one.
    pub value: Option<f64>,
    /// Unit.
    pub unit: String,
}

pub(super) fn offer(s: &Sample) -> Offer {
    // Levels that need some minutes do not count yet.
    let (state, now) = s.judge(0, None, None, &mut Memory::default(), None);
    Offer {
        name: s.name.clone(),
        params: s.params(),
        recommend: match s.recommend {
            Recommend::Watch => "watch",
            Recommend::Graph => "graph",
            Recommend::Offer => "offer",
        }
        .to_owned(),
        now,
        state: match state {
            ServiceState::Ok | ServiceState::Pending => "ok",
            ServiceState::Warning => "warning",
            ServiceState::Critical => "critical",
            ServiceState::Unknown => "unknown",
        }
        .to_owned(),
        value: s.value,
        unit: s.unit.clone(),
    }
}

/// Everything that a device offers: whether it answers, then its health.
pub(crate) async fn offers(device: &mut Device, profile: &str, up: Option<i64>) -> Vec<Offer> {
    let own = |name: &str, part: &str, now: String| Offer {
        name: name.to_owned(),
        params: json!({ "part": part }),
        recommend: "watch".to_owned(),
        now,
        state: "ok".to_owned(),
        value: None,
        unit: String::new(),
    };
    let mut out = vec![own(ANSWERS_NAME, ANSWERS, "It answers.".to_owned())];
    if let Some(up) = up {
        out.push(own(
            RESTART_NAME,
            RESTART,
            format!("Up for {}.", uptime::long(up)),
        ));
    }
    if let Some(profile) = profiles::current().get(profile) {
        // What was read until the time was over is worth showing.
        let (samples, _) = Health::default().read(device, profile).await;
        out.extend(samples.iter().map(offer));
    }
    out
}

/// The credentials to try on a device of a folder, in this order: those that
/// were asked for, or what its setting `own` says, or all that may be used.
pub(super) async fn to_try(
    conn: &mut sqlx::PgConnection,
    scope: &Scope,
    (folder, own): (i64, Option<&serde_json::Value>),
    wanted: &[i64],
) -> Result<Vec<Named>, ApiError> {
    let here: Vec<_> = credentials::choices(conn, scope, At::Folder(folder), Use::Snmp)
        .await
        .map_err(ApiError::internal)?
        .into_iter()
        .filter(|c| c.allowed == Allowed::Yes)
        .collect();
    let find = |id: &i64| here.iter().find(|c| c.id == *id);
    if wanted.iter().any(|id| find(id).is_none()) {
        return Err(field_error(
            "credential_ids",
            "A credential is not meant for this folder. Add a place it is in.",
        ));
    }
    let mut ids = wanted.to_vec();
    if ids.is_empty() {
        ids = own.map(credentials::ids_in).unwrap_or_default();
        ids.retain(|id| find(id).is_some());
    }
    if ids.is_empty() {
        ids = here.iter().map(|c| c.id).collect();
    }
    ids.truncate(MOST_TRIES);
    Ok(ids
        .iter()
        .filter_map(find)
        .map(|c| Named {
            id: c.id,
            name: c.name.clone(),
        })
        .collect())
}

fn asked_address(address: &str) -> Result<&str, ApiError> {
    let address = address.trim();
    if address.is_empty() || address.len() > 253 || address.chars().any(char::is_whitespace) {
        return Err(field_error("address", "Enter an address or a DNS name."));
    }
    Ok(address)
}

fn too_many() -> ApiError {
    ApiError::Unavailable("Other devices are being looked at. Try again in a few seconds.".to_owned())
}

fn port_of(asked: Option<u16>, set: Option<&serde_json::Value>) -> u16 {
    asked
        .or_else(|| set?.as_u64()?.try_into().ok())
        .filter(|p| *p > 0)
        .unwrap_or(161)
}

async fn resolved(address: &str) -> Result<std::net::IpAddr, ApiError> {
    let ip = sentinel_probes::resolve(address, Duration::from_secs(5))
        .await
        .map_err(|e| ApiError::Conflict(format!("{e}.")))?;
    if targets::never(ip) {
        return Err(field_error("address", "Sentinel does not ask this address."));
    }
    Ok(ip)
}

/// Asks a device that is not a host yet for its neighbors, and proposes which
/// of them it is reached through and which are behind it. It only reads.
#[utoipa::path(post, path = "/api/v2/devices/around", tag = "devices", request_body = AroundInput,
    responses((status = 200, description = "Its neighbors; none when it does not tell", body = Around),
              (status = 403, body = super::ErrorBody), (status = 404, body = super::ErrorBody),
              (status = 409, description = "The name was not found, or the device did not answer", body = super::ErrorBody),
              (status = 422, body = super::ErrorBody),
              (status = 503, description = "Too many at once", body = super::ErrorBody)))]
pub async fn around(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(body): ApiJson<AroundInput>,
) -> Result<Json<Around>, ApiError> {
    caller.require(Permission::InventoryEdit)?;
    let address = asked_address(&body.address)?;
    let _slot = LOOKS.try_acquire().map_err(|_| too_many())?;
    let scope = &caller.access.scope;
    let set = Folders::new(state.store.clone())
        .effective_settings(scope, body.folder_id)
        .await
        .map_err(super::folders::folder_error)?;
    let port = port_of(
        body.port,
        set.iter().find(|s| s.key == "snmp.port").map(|s| &s.value),
    );
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let wanted = [body.credential_id];
    to_try(&mut conn, scope, (body.folder_id, None), &wanted).await?;
    let sealed = saved::sealed(&mut conn, &wanted)
        .await
        .map_err(ApiError::internal)?;
    drop(conn);
    let to = SocketAddr::new(resolved(address).await?, port);
    let read = async {
        let Some(c) = sealed.first() else {
            return Err(SnmpError::Setup("the credential is gone".to_owned()));
        };
        let login = credentials::login_of(state.settings.keys(), c)?;
        let limits = Limits {
            deadline: LONGEST,
            ..Limits::quick()
        };
        let mut device = state.snmp.device(to, &login, limits).await?;
        let ports = iftable::names(&mut device).await?;
        let said = neighbors::read(&mut device, &ports).await?;
        Ok((ports, said))
    };
    let read = read.await;
    state
        .store
        .audit(
            &caller.actor(),
            &caller.origin(),
            &AuditEvent {
                action: "credential.detect",
                outcome: if read.is_ok() {
                    Outcome::Success
                } else {
                    Outcome::Failure
                },
                target: Some(("folder", &body.folder_id.to_string())),
                detail: json!({ "to": to.to_string(), "credential_id": body.credential_id }),
            },
        )
        .await
        .map_err(ApiError::internal)?;
    let (ports, said) = read.map_err(|e| ApiError::Conflict(e.to_string()))?;
    let ports = ports.into_values().map(|p| (p.id, p.seen.name)).collect();
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let near = near_by::of_new(&mut conn, scope, said.heard, &ports, body.leads)
        .await
        .map_err(ApiError::internal)?;
    Ok(Json(Around { first: false, near }))
}

/// Looks at a device that is not a host yet. It only reads.
#[utoipa::path(post, path = "/api/v2/devices/detect", tag = "devices", request_body = DetectInput,
    responses((status = 200, description = "What it is; `ok` says whether it answered", body = DetectReply),
              (status = 403, body = super::ErrorBody), (status = 404, body = super::ErrorBody),
              (status = 409, description = "The name was not found, or there is nothing to try", body = super::ErrorBody),
              (status = 422, body = super::ErrorBody),
              (status = 503, description = "Too many at once", body = super::ErrorBody)))]
pub async fn detect(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(body): ApiJson<DetectInput>,
) -> Result<Json<DetectReply>, ApiError> {
    // As much as adding the host would take: that sends credentials too.
    caller.require(Permission::InventoryEdit)?;
    let address = asked_address(&body.address)?;
    let _slot = LOOKS.try_acquire().map_err(|_| too_many())?;
    let scope = &caller.access.scope;
    let set = Folders::new(state.store.clone())
        .effective_settings(scope, body.folder_id)
        .await
        .map_err(super::folders::folder_error)?;
    let setting = |key: &str| set.iter().find(|s| s.key == key).map(|s| &s.value);
    let port = port_of(body.port, setting("snmp.port"));
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let own = setting(credentials::SETTING);
    let here = to_try(&mut conn, scope, (body.folder_id, own), &body.credential_ids).await?;
    let ids: Vec<i64> = here.iter().map(|c| c.id).collect();
    if ids.is_empty() {
        return Err(ApiError::Conflict(
            "There is no credential that may be used in this folder.".to_owned(),
        ));
    }
    let sealed = saved::sealed(&mut conn, &ids).await.map_err(ApiError::internal)?;
    drop(conn);
    let ip = resolved(address).await?;
    let to = SocketAddr::new(ip, port);
    let name = |id: i64| {
        here.iter()
            .find(|c| c.id == id)
            .map_or_else(String::new, |c| c.name.clone())
    };

    let mut tried = Vec::new();
    let mut offered = Vec::new();
    let mut found: Option<(i64, Found)> = None;
    let mut why: Option<SnmpError> = None;
    let started = std::time::Instant::now();
    for id in ids {
        let Some(c) = sealed.iter().find(|c| c.id == id) else {
            continue;
        };
        let left = LONGEST.saturating_sub(started.elapsed());
        if left < Duration::from_secs(1) {
            break;
        }
        let limits = Limits {
            deadline: left.min(Limits::default().deadline),
            ..Limits::quick()
        };
        let got = match credentials::login_of(state.settings.keys(), c) {
            Ok(login) => match state.snmp.device(to, &login, limits).await {
                Ok(mut device) => match look::look(&mut device, &profiles::current(), false).await {
                    Ok(f) => {
                        offered = offers(&mut device, &f.profile, f.uptime).await;
                        Ok(f)
                    }
                    Err(e) => Err(e),
                },
                Err(e) => Err(e),
            },
            Err(e) => Err(e),
        };
        match got {
            Ok(f) => {
                found = Some((id, f));
                break;
            }
            Err(e) => {
                tried.push(TriedCredential {
                    id,
                    name: name(id),
                    error: e.to_string(),
                });
                // What a device said beats the silence that a wrong
                // community gets.
                if why.as_ref().is_none_or(|w| !w.answered()) {
                    why = Some(e);
                }
            }
        }
    }
    let ok = found.is_some();
    state
        .store
        .audit(
            &caller.actor(),
            &caller.origin(),
            &AuditEvent {
                action: "credential.detect",
                outcome: if ok { Outcome::Success } else { Outcome::Failure },
                target: Some(("folder", &body.folder_id.to_string())),
                detail: json!({
                    "to": to.to_string(),
                    "credential_id": found.as_ref().map(|(id, _)| id),
                    "tried": tried.iter().map(|t| t.id).collect::<Vec<_>>(),
                }),
            },
        )
        .await
        .map_err(ApiError::internal)?;
    let reverse = if ok { reverse_name(ip).await } else { None };
    let answered = ok || why.as_ref().is_some_and(SnmpError::answered);
    let message = match (&found, why) {
        (Some(_), _) => "It answers over SNMP.".to_owned(),
        (None, Some(e)) => e.to_string(),
        (None, None) => "None of the credentials could be used.".to_owned(),
    };
    let (credential, f) = found.map_or_else(|| (None, Found::default()), |(id, f)| (Some(id), f));
    let mut facts = DeviceFacts::from(f.facts);
    (facts.name, facts.location, facts.contact) = (f.name, f.location, f.contact);
    Ok(Json(DetectReply {
        ok,
        answered,
        message,
        address: to.to_string(),
        credential: credential.map(|id| Named { id, name: name(id) }),
        tried,
        suggested_name: reverse.or_else(|| facts.name.as_deref().and_then(first_label)),
        kind: f.kind.map(|k| kind_word(k).to_owned()),
        role: f.role,
        profile: ok.then(|| ProfileName::of(f.profile)),
        facts,
        description: f.description,
        uptime_seconds: f.uptime,
        offers: offered,
    }))
}

/// `core-sw-01.example.org` is called `core-sw-01`.
pub(crate) fn first_label(name: &str) -> Option<String> {
    let label = name.split('.').next()?.trim();
    let fits = !label.is_empty() && label.len() <= 63 && !label.chars().all(|c| c.is_ascii_digit());
    fits.then(|| label.to_owned())
}

async fn reverse_name(ip: std::net::IpAddr) -> Option<String> {
    let query = DnsQuery {
        name: ip.to_string(),
        rtype: record_type("PTR")?,
        server: None,
        timeout: Duration::from_secs(2),
    };
    first_label(lookup(&query).await.ok()?.answers.first()?)
}

/// What is known of a host's device.
#[derive(Debug, Serialize, ToSchema)]
pub struct HostDevice {
    /// `null` until it was read over SNMP once.
    pub device: Option<KnownDevice>,
    /// What changed about it and its parts, newest first (50 at most).
    pub changes: Vec<DeviceChange>,
}

/// The type of a host, as hosts have it.
pub(crate) const fn kind_word(kind: HostKind) -> &'static str {
    match kind {
        HostKind::Network => "network",
        HostKind::Ups => "ups",
        HostKind::Printer => "printer",
    }
}

/// A device that was read.
#[derive(Debug, Serialize, ToSchema)]
pub struct KnownDevice {
    /// The type of host it is, as its profile says: `network`, `ups` or
    /// `printer`. The host itself may have been added as another.
    pub kind: Option<String>,
    /// Its profile.
    pub profile: Option<ProfileName>,
    /// The credential it accepts.
    pub credential: Option<Named>,
    /// What it is.
    pub facts: DeviceFacts,
    /// Its own description of itself.
    pub description: Option<String>,
    /// Its `sysObjectID`.
    pub object_id: Option<String>,
    /// When it started (Unix seconds).
    pub booted_at: Option<i64>,
    /// Its last restart that Sentinel noticed (Unix seconds).
    pub restarted_at: Option<i64>,
    /// When this was read (Unix seconds).
    pub looked_at: Option<i64>,
}

/// One change.
#[derive(Debug, Serialize, ToSchema)]
pub struct DeviceChange {
    /// The part; `device` is the device itself.
    pub item: String,
    /// What changed, such as `version`; empty when the part came or went.
    pub field: String,
    /// Before; `null` when the part is new.
    pub before: Option<String>,
    /// After; `null` when the part is gone.
    pub after: Option<String>,
    /// When it was noticed (Unix seconds).
    pub at: i64,
}

/// What a host's device is, as read over SNMP.
#[utoipa::path(get, path = "/api/v2/hosts/{id}/device", tag = "devices",
    params(("id" = i64, Path, description = "Host id")),
    responses((status = 200, body = HostDevice), (status = 404, body = super::ErrorBody)))]
pub async fn of_host(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<Json<HostDevice>, ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    sentinel_store::hosts::get(&mut conn, id, false)
        .await
        .map_err(ApiError::internal)?
        .filter(|h| caller.access.scope.sees_folder(h.folder_id))
        .ok_or_else(|| ApiError::NotFound("The host was not found.".to_owned()))?;
    let known = snmp_devices::get(&mut conn, id)
        .await
        .map_err(ApiError::internal)?;
    let up = snmp_devices::uptime(&mut conn, id)
        .await
        .map_err(ApiError::internal)?;
    let parts = host_inventory::list(&mut conn, id)
        .await
        .map_err(ApiError::internal)?;
    let changes = host_inventory::changes(&mut conn, id, CHANGES)
        .await
        .map_err(ApiError::internal)?;
    let facts = parts.into_iter().find(|p| p.item == ITSELF).map(|p| p.facts);
    Ok(Json(HostDevice {
        device: known.map(|d| KnownDevice {
            kind: d
                .profile
                .as_deref()
                .and_then(|p| profiles::current().get(p)?.facts.kind)
                .map(|k| kind_word(k).to_owned()),
            profile: d.profile.map(ProfileName::of),
            credential: d.credential.map(|(id, name)| Named { id, name }),
            facts: facts.unwrap_or_default().into(),
            description: d.description,
            object_id: d.object_id,
            booted_at: d.booted_at,
            restarted_at: up.and_then(|u| u.restarted_at),
            looked_at: d.looked_at,
        }),
        changes: changes.into_iter().map(DeviceChange::from).collect(),
    }))
}

/// What a device consists of.
#[derive(Debug, Serialize, ToSchema)]
pub struct HostInventory {
    /// Its parts by name, those that are gone too. The device itself is in
    /// `/device`.
    pub parts: Vec<DevicePart>,
    /// What changed about the device and its parts, newest first (200 at
    /// most).
    pub changes: Vec<DeviceChange>,
}

/// A part of a device. All of its text comes from the device.
#[derive(Debug, Serialize, ToSchema)]
pub struct DevicePart {
    /// Its name on the device. For an optic often that of its port.
    pub name: String,
    /// `chassis`, `module`, `power_supply`, `fan` or `optic`.
    pub kind: String,
    /// What the device says of it besides its name.
    pub description: Option<String>,
    /// Who made it.
    pub maker: Option<String>,
    /// Its part number.
    pub model: Option<String>,
    /// Its serial number.
    pub serial: Option<String>,
    /// Hardware revision.
    pub hardware: Option<String>,
    /// Version of its firmware.
    pub firmware: Option<String>,
    /// Version of its software.
    pub version: Option<String>,
    /// When it was seen first (Unix seconds).
    pub first_seen: i64,
    /// Since when it is not there any more (Unix seconds).
    pub gone_at: Option<i64>,
}

impl From<host_inventory::Item> for DevicePart {
    fn from(i: host_inventory::Item) -> Self {
        let mut facts = i.facts;
        let mut take = |k: &str| facts.remove(k);
        Self {
            name: i.item,
            kind: take("kind").unwrap_or_else(|| "module".to_owned()),
            description: take("description"),
            maker: take("maker"),
            model: take("model"),
            serial: take("serial"),
            hardware: take("hardware"),
            firmware: take("firmware"),
            version: take("version"),
            first_seen: i.first_seen,
            gone_at: i.gone_at,
        }
    }
}

impl From<host_inventory::InventoryChange> for DeviceChange {
    fn from(c: host_inventory::InventoryChange) -> Self {
        Self {
            item: c.item,
            field: c.field,
            before: c.before,
            after: c.after,
            at: c.at,
        }
    }
}

/// Modules, power supplies, fans and optics of a host's device, with part and
/// serial numbers, and every change with its date.
#[utoipa::path(get, path = "/api/v2/hosts/{id}/inventory", tag = "devices",
    params(("id" = i64, Path, description = "Host id")),
    responses((status = 200, body = HostInventory), (status = 404, body = super::ErrorBody)))]
pub async fn inventory(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<Json<HostInventory>, ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    sentinel_store::hosts::get(&mut conn, id, false)
        .await
        .map_err(ApiError::internal)?
        .filter(|h| caller.access.scope.sees_folder(h.folder_id))
        .ok_or_else(|| ApiError::NotFound("The host was not found.".to_owned()))?;
    let parts = host_inventory::list(&mut conn, id)
        .await
        .map_err(ApiError::internal)?;
    let changes = host_inventory::changes(&mut conn, id, 200)
        .await
        .map_err(ApiError::internal)?;
    let parts = parts.into_iter().filter(|p| p.item != ITSELF);
    Ok(Json(HostInventory {
        parts: parts.map(DevicePart::from).collect(),
        changes: changes.into_iter().map(DeviceChange::from).collect(),
    }))
}

#[cfg(test)]
mod tests {
    use super::first_label;

    #[test]
    fn a_host_is_called_by_its_first_label() {
        assert_eq!(
            first_label("core-sw-01.example.org").as_deref(),
            Some("core-sw-01")
        );
        assert_eq!(first_label("10.20.0.5"), None);
        assert_eq!(first_label(""), None);
    }
}
