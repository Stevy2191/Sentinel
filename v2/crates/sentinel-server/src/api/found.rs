//! The inbox of devices that scans found (phase 4, E4): add them as hosts,
//! or ignore them. Developer notes: `v2/docs/dev/discovery.md`.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use axum::extract::{Query, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use sentinel_store::audit::{AuditEvent, Outcome};
use sentinel_store::discovery::{self as store, Row, Which};
use sentinel_store::{credentials, folders};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::PgConnection;
use utoipa::{IntoParams, ToSchema};

use super::auth::{Caller, field_error};
use super::devices::{DeviceFacts, ProfileName, first_label};
use super::{ApiError, ApiJson, AppState};
use crate::access::Permission;
use crate::connections::maker;
use crate::credentials::Named;
use crate::discovery::policy;
use crate::hosts::{CheckMode, HostError, HostInput, HostKind, Hosts, MAX_ADDRESSES};
use crate::services::{ServiceInput, Services};
use crate::triggers::now;

/// Most devices added or ignored in one request.
const AT_ONCE: usize = 100;
/// The top folder.
const TOP: i64 = 1;

/// Routes merged into `/api/v2`.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/discovery/found", get(list))
        .route("/discovery/found/add", post(add))
        .route("/discovery/found/ignore", post(ignore))
        .route("/discovery/found/restore", post(restore))
}

/// A check that a found device gets when it is added.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct FoundCheck {
    /// Its name. The last part can be text from the device.
    pub name: String,
    /// What runs it, such as `icmp` or `snmp`.
    pub kind: String,
    /// Its settings.
    #[schema(value_type = Object)]
    pub params: Value,
}

/// Why nobody wants a device.
#[derive(Debug, Serialize, ToSchema)]
pub struct Ignored {
    /// Since when (Unix seconds).
    pub at: i64,
    /// Who said so.
    pub by: String,
    /// Why; may be empty.
    pub why: String,
}

/// A device that was found and is no host. All of its text comes from the
/// network.
#[derive(Debug, Serialize, ToSchema)]
pub struct FoundView {
    /// Id.
    pub id: i64,
    /// Where it answers.
    pub address: String,
    /// Its other addresses.
    pub addresses: Vec<String>,
    /// A name for the host: from DNS, its own, or the one for Windows. Else
    /// its address.
    pub name: String,
    /// Its name in DNS, when that leads to it.
    pub dns_name: Option<String>,
    /// What it calls itself over NetBIOS.
    pub netbios: Option<String>,
    /// Its MAC address, as routers know it.
    pub mac: Option<String>,
    /// Who made its network card.
    pub maker: Option<String>,
    /// What it says of itself over SNMP.
    pub facts: DeviceFacts,
    /// Its own description of itself.
    pub description: Option<String>,
    /// What its SSH server calls itself.
    pub ssh: Option<String>,
    /// The title of its web page.
    pub web: Option<String>,
    /// `device`, `network`, `ups` or `printer`.
    pub kind: String,
    /// Its profile, when it answers over SNMP.
    pub profile: Option<ProfileName>,
    /// The credential it accepts.
    pub credential: Option<Named>,
    /// Names of the services that answer.
    pub services: Vec<String>,
    /// What it will be watched for.
    pub checks: Vec<FoundCheck>,
    /// What gave it away: `ping`, `ports`, `snmp`, `lldp`, `cdp` or `arp`.
    pub via: Vec<String>,
    /// Where it would go: the site its address belongs to, or what its scan
    /// says.
    pub folder: Named,
    /// The scan that saw it last.
    pub scan: Option<Named>,
    /// When it was seen first (Unix seconds).
    pub first_seen: i64,
    /// And last.
    pub last_seen: i64,
    /// Set when someone ignored it.
    pub ignored: Option<Ignored>,
}

/// Names of what the rows point to.
pub(super) struct Names {
    pub(super) folders: HashMap<i64, String>,
    scans: HashMap<i64, String>,
    credentials: HashMap<i64, String>,
}

impl Names {
    pub(super) async fn load(conn: &mut PgConnection) -> Result<Self, sentinel_store::StoreError> {
        let folders = crate::folders::views(&folders::list(conn).await?)
            .into_iter()
            .map(|f| {
                let path = f.path.join(" / ");
                (f.id, if path.is_empty() { f.name } else { path })
            })
            .collect();
        let scans = store::scans(conn, None).await?;
        let credentials = credentials::list(conn).await?;
        Ok(Self {
            folders,
            scans: scans.into_iter().map(|s| (s.id, s.fields.name)).collect(),
            credentials: credentials.into_iter().map(|c| (c.id, c.name)).collect(),
        })
    }
}

pub(super) fn named(all: &HashMap<i64, String>, id: i64) -> Named {
    Named {
        id,
        name: all.get(&id).cloned().unwrap_or_default(),
    }
}

/// Where it goes: its folder may be gone since.
fn folder_of(r: &Row) -> i64 {
    r.found.folder_id.unwrap_or(TOP)
}

fn checks_of(r: &Row) -> Vec<FoundCheck> {
    serde_json::from_value(r.found.checks.clone()).unwrap_or_default()
}

/// What it is called by default.
pub(super) fn name_of(f: &store::Found) -> String {
    let said = [f.dns.as_deref(), f.facts.get("name").map(String::as_str)];
    said.into_iter()
        .flatten()
        .find_map(first_label)
        .or_else(|| f.netbios.clone())
        .unwrap_or_else(|| f.is.address.clone())
}

fn view(r: Row, names: &Names) -> FoundView {
    let (name, folder, checks) = (name_of(&r.found), folder_of(&r), checks_of(&r));
    let f = r.found;
    let mut facts = f.facts;
    let (description, ssh, web) = (
        facts.remove("description"),
        facts.remove("ssh"),
        facts.remove("web"),
    );
    FoundView {
        id: r.id,
        name,
        address: f.is.address,
        addresses: f.is.addresses.into_iter().collect(),
        dns_name: f.dns,
        netbios: f.netbios,
        maker: f.is.mac.as_deref().and_then(maker::maker).map(|m| m.to_string()),
        mac: f.is.mac,
        facts: facts.into(),
        description,
        ssh,
        web,
        kind: f.kind,
        profile: f.profile.map(ProfileName::of),
        credential: f
            .credential_id
            .filter(|id| names.credentials.contains_key(id))
            .map(|id| named(&names.credentials, id)),
        services: f
            .services
            .iter()
            .filter_map(|k| policy::find(k))
            .map(|l| l.name.to_owned())
            .collect(),
        checks,
        via: f.via,
        folder: named(&names.folders, folder),
        scan: r.scan_id.map(|id| named(&names.scans, id)),
        first_seen: r.first_seen,
        last_seen: r.last_seen,
        ignored: r.ignored_at.map(|at| Ignored {
            at,
            by: r.ignored_by,
            why: r.ignored_why,
        }),
    }
}

/// Which devices.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct FoundParams {
    /// Those that someone ignored, instead of the new ones.
    #[serde(default)]
    pub ignored: bool,
}

/// Devices that scans found and that are no hosts, the newest first.
/// Someone limited to some sites sees those that would go there.
#[utoipa::path(get, path = "/api/v2/discovery/found", tag = "discovery", params(FoundParams),
    responses((status = 200, body = [FoundView]), (status = 403, body = super::ErrorBody)))]
pub async fn list(
    State(state): State<AppState>,
    caller: Caller,
    Query(params): Query<FoundParams>,
) -> Result<Json<Vec<FoundView>>, ApiError> {
    caller.require(Permission::InventoryEdit)?;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let which = Which {
        open: true,
        ..Which::default()
    };
    let rows = store::found(&mut conn, &which)
        .await
        .map_err(ApiError::internal)?;
    let names = Names::load(&mut conn).await.map_err(ApiError::internal)?;
    Ok(Json(
        rows.into_iter()
            .filter(|r| r.ignored_at.is_some() == params.ignored)
            .filter(|r| caller.access.scope.sees_folder(folder_of(r)))
            .map(|r| view(r, &names))
            .collect(),
    ))
}

/// A device to add, and what to do otherwise than proposed.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct AddFound {
    /// Its id.
    pub id: i64,
    /// Another name.
    #[serde(default)]
    pub name: Option<String>,
    /// Another folder.
    #[serde(default)]
    pub folder_id: Option<i64>,
    /// Another type of host.
    #[serde(default)]
    pub kind: Option<HostKind>,
    /// Only the checks with these names.
    #[serde(default)]
    pub checks: Option<Vec<String>>,
}

/// Devices to add.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct AddFoundRequest {
    /// 100 at most.
    pub devices: Vec<AddFound>,
}

/// One that is a host now.
#[derive(Debug, Serialize, ToSchema)]
pub struct AddedHost {
    /// The id it had here.
    pub id: i64,
    /// The new host.
    pub host: Named,
}

/// One that could not be added.
#[derive(Debug, Serialize, ToSchema)]
pub struct NotAdded {
    /// Its id.
    pub id: i64,
    /// Why, in words.
    pub error: String,
}

/// What became of them.
#[derive(Debug, Serialize, ToSchema)]
pub struct AddFoundReply {
    /// Hosts now.
    pub added: Vec<AddedHost>,
    /// Still in the inbox.
    pub failed: Vec<NotAdded>,
}

fn few(n: usize) -> Result<(), ApiError> {
    if n == 0 || n > AT_ONCE {
        return Err(ApiError::BadRequest(format!("1 to {AT_ONCE} devices at once.")));
    }
    Ok(())
}

/// The rows with these ids that the caller may see.
async fn rows(conn: &mut PgConnection, caller: &Caller, ids: &[i64]) -> Result<Vec<Row>, ApiError> {
    let which = Which {
        ids: Some(ids),
        ..Which::default()
    };
    let mut rows = store::found(conn, &which).await.map_err(ApiError::internal)?;
    rows.retain(|r| caller.access.scope.sees_folder(folder_of(r)));
    Ok(rows)
}

/// A found device as a host, with its checks. `shared` are addresses that
/// others have too, such as those of containers inside.
fn as_host(
    r: &Row,
    wish: &AddFound,
    shared: &BTreeSet<String>,
) -> Result<(HostInput, Vec<ServiceInput>), String> {
    let mut checks = checks_of(r);
    if let Some(only) = &wish.checks {
        checks.retain(|c| only.contains(&c.name));
    }
    let services = checks
        .into_iter()
        .map(|c| serde_json::from_value(json!({"name": c.name, "kind": c.kind, "params": c.params})))
        .collect::<Result<Vec<ServiceInput>, _>>()
        .map_err(|e| e.to_string())?;
    let f = &r.found;
    // What does not answer to a ping is up as long as its port answers.
    let port = f
        .services
        .iter()
        .filter(|s| *s != policy::SNMP)
        .find_map(|s| policy::find(s));
    let port = port.filter(|_| f.via.iter().any(|v| v == "ports"));
    let kind = match f.kind.as_str() {
        "network" => HostKind::Network,
        "ups" => HostKind::Ups,
        "printer" => HostKind::Printer,
        _ => HostKind::Device,
    };
    let host = HostInput {
        name: wish.name.clone().unwrap_or_else(|| name_of(&r.found)),
        kind: Some(wish.kind.unwrap_or(kind)),
        dns_name: f.dns.clone(),
        address: Some(f.is.address.clone()),
        addresses: f
            .is
            .addresses
            .iter()
            .filter(|a| !shared.contains(*a))
            .take(MAX_ADDRESSES)
            .cloned()
            .collect(),
        check_mode: if port.is_some() {
            CheckMode::Tcp
        } else {
            CheckMode::Icmp
        },
        check_port: port.map(|l| l.port),
        ..HostInput::default()
    };
    Ok((host, services))
}

/// What an error says to a person, in a list of many.
pub(super) fn in_words(e: ApiError) -> Result<String, ApiError> {
    match e {
        ApiError::Validation(fields) => Ok(fields
            .into_iter()
            .map(|(k, v)| {
                if k.starts_with("services") {
                    format!("{k}: {v}")
                } else {
                    v
                }
            })
            .collect::<Vec<_>>()
            .join(" ")),
        ApiError::Conflict(why) | ApiError::NotFound(why) | ApiError::BadRequest(why) => Ok(why),
        ApiError::Forbidden => Ok("You may not add hosts there.".to_owned()),
        other => Err(other),
    }
}

/// Why a host was not added. One with a bad service does not end the list.
pub(super) fn refused(e: HostError) -> Result<String, ApiError> {
    match e {
        HostError::Service(why) => Ok(why),
        e => in_words(super::hosts::host_error(e)),
    }
}

/// Addresses that more than one device has.
async fn shared(conn: &mut PgConnection) -> Result<BTreeSet<String>, ApiError> {
    let mut times: BTreeMap<String, usize> = BTreeMap::new();
    let all = store::found(conn, &Which::default())
        .await
        .map_err(ApiError::internal)?;
    let hosts = store::host_addresses(conn).await.map_err(ApiError::internal)?;
    let of_found = all.into_iter().flat_map(|r| {
        let is = r.found.is;
        is.addresses.into_iter().chain([is.address])
    });
    for a in of_found.chain(hosts.into_keys()) {
        *times.entry(a).or_default() += 1;
    }
    Ok(times
        .into_iter()
        .filter(|(_, n)| *n > 1)
        .map(|(a, _)| a)
        .collect())
}

/// Adds found devices as hosts, each with the checks it is proposed for.
/// One that cannot be added does not hold up the others.
#[utoipa::path(post, path = "/api/v2/discovery/found/add", tag = "discovery", request_body = AddFoundRequest,
    responses((status = 200, body = AddFoundReply), (status = 400, body = super::ErrorBody),
              (status = 403, body = super::ErrorBody)))]
pub async fn add(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(body): ApiJson<AddFoundRequest>,
) -> Result<Json<AddFoundReply>, ApiError> {
    caller.require(Permission::InventoryEdit)?;
    few(body.devices.len())?;
    let ids: Vec<i64> = body.devices.iter().map(|d| d.id).collect();
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let mut rows: HashMap<i64, Row> = rows(&mut conn, &caller, &ids)
        .await?
        .into_iter()
        .map(|r| (r.id, r))
        .collect();
    let shared = shared(&mut conn).await?;
    drop(conn);
    let maker = Services::new(state.store.clone(), state.settings.key_ring());
    let hosts = Hosts::new(state.store.clone());
    let mut out = AddFoundReply {
        added: Vec::new(),
        failed: Vec::new(),
    };
    for wish in &body.devices {
        let mut failed = |error: String| out.failed.push(NotAdded { id: wish.id, error });
        let Some(r) = rows.remove(&wish.id) else {
            failed("It is not in the inbox any more.".to_owned());
            continue;
        };
        let (host, services) = match as_host(&r, wish, &shared) {
            Ok(h) => h,
            Err(why) => {
                failed(why);
                continue;
            }
        };
        let read = services
            .iter()
            .any(|s| s.kind == crate::services::ServiceKind::Snmp);
        let made = hosts
            .create_with_services(
                &caller.access,
                wish.folder_id.unwrap_or_else(|| folder_of(&r)),
                &host,
                ((&maker, &services), r.found.credential_id.filter(|_| read)),
                &caller.actor(),
                &caller.origin(),
            )
            .await;
        match made {
            Ok((host, _)) => {
                let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
                store::forget(&mut conn, &[wish.id])
                    .await
                    .map_err(ApiError::internal)?;
                out.added.push(AddedHost {
                    id: wish.id,
                    host: Named {
                        id: host.id,
                        name: host.name,
                    },
                });
            }
            Err(e) => failed(refused(e)?),
        }
    }
    if !out.added.is_empty() {
        super::services::nudge(&state).await;
    }
    Ok(Json(out))
}

/// Devices that nobody wants.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct IgnoreRequest {
    /// 100 at most.
    pub ids: Vec<i64>,
    /// Why, up to 500 characters; may be empty.
    #[serde(default)]
    pub why: String,
}

/// Devices to propose again.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct RestoreRequest {
    /// 100 at most.
    pub ids: Vec<i64>,
}

/// How many changed.
#[derive(Debug, Serialize, ToSchema)]
pub struct ChangedReply {
    /// How many.
    pub changed: usize,
}

async fn set_ignored(
    state: &AppState,
    caller: &Caller,
    ids: &[i64],
    why: Option<&str>,
) -> Result<Json<ChangedReply>, ApiError> {
    caller.require(Permission::InventoryEdit)?;
    few(ids.len())?;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let rows = rows(&mut conn, caller, ids).await?;
    let mine: Vec<i64> = rows.iter().map(|r| r.id).collect();
    let actor = caller.actor();
    let by = why.map(|w| (actor.name.as_str(), w));
    let changed = store::ignore(&mut conn, &mine, by, now())
        .await
        .map_err(ApiError::internal)?;
    drop(conn);
    if !changed.is_empty() {
        let addresses: Vec<&str> = rows
            .iter()
            .filter(|r| changed.contains(&r.id))
            .map(|r| r.found.is.address.as_str())
            .collect();
        let event = AuditEvent {
            action: if why.is_some() {
                "discovery.ignore"
            } else {
                "discovery.restore"
            },
            outcome: Outcome::Success,
            target: None,
            detail: json!({ "name": addresses.join(", "), "why": why }),
        };
        state
            .store
            .audit(&actor, &caller.origin(), &event)
            .await
            .map_err(ApiError::internal)?;
    }
    Ok(Json(ChangedReply {
        changed: changed.len(),
    }))
}

/// Ignores found devices. They stay ignored when they are found again.
#[utoipa::path(post, path = "/api/v2/discovery/found/ignore", tag = "discovery", request_body = IgnoreRequest,
    responses((status = 200, body = ChangedReply), (status = 400, body = super::ErrorBody),
              (status = 403, body = super::ErrorBody), (status = 422, body = super::ErrorBody)))]
pub async fn ignore(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(body): ApiJson<IgnoreRequest>,
) -> Result<Json<ChangedReply>, ApiError> {
    let why = body.why.trim();
    if why.chars().count() > 500 {
        return Err(field_error("why", "At most 500 characters."));
    }
    set_ignored(&state, &caller, &body.ids, Some(why)).await
}

/// Puts ignored devices back into the inbox.
#[utoipa::path(post, path = "/api/v2/discovery/found/restore", tag = "discovery", request_body = RestoreRequest,
    responses((status = 200, body = ChangedReply), (status = 400, body = super::ErrorBody),
              (status = 403, body = super::ErrorBody)))]
pub async fn restore(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(body): ApiJson<RestoreRequest>,
) -> Result<Json<ChangedReply>, ApiError> {
    set_ignored(&state, &caller, &body.ids, None).await
}
