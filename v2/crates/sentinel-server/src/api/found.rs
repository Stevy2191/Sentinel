//! The inbox of devices that scans found (phase 4, E4): add them as hosts,
//! ignore them, or take them off the list until a scan finds them again. Developer notes: `v2/docs/dev/discovery.md`.

use std::collections::{BTreeMap, HashMap};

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
use super::devices::{DeviceFacts, ProfileName};
use super::{ApiError, ApiJson, AppState};
use crate::access::Permission;
use crate::bulk::{BulkEdit, BulkEdits, LabelChange, SettingChange, TagChange};
use crate::connections::maker;
use crate::credentials::Named;
use crate::discovery::inbox::{self, FoundCheck, Wish, as_host, checks_of, folder_of, name_of};
use crate::discovery::policy;
use crate::hosts::{HostError, HostInput, HostKind, Hosts};
use crate::parents::{self, RelativesRequest};
use crate::services::{ServiceInput, ServiceKind, Services};
use crate::triggers::now;

/// Most devices added or ignored in one request.
const AT_ONCE: usize = 100;

/// Routes merged into `/api/v2`.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/discovery/found", get(list))
        .route("/discovery/found/add", post(add))
        .route("/discovery/found/ignore", post(ignore))
        .route("/discovery/found/restore", post(restore))
        .route("/discovery/found/remove", post(remove))
}

/// Why nobody wants a device.
#[derive(Debug, Serialize, ToSchema)]
#[schema(as = FoundIgnored)]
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
    /// Why it could not be read over SNMP, when it answers but gives no
    /// data.
    pub snmp: Option<String>,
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
    /// Why a rule that adds by itself matches it and did not add it.
    pub not_added: Option<String>,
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

fn view(r: Row, names: &Names) -> FoundView {
    let (name, folder, checks) = (name_of(&r.found), folder_of(&r), checks_of(&r));
    let f = r.found;
    let mut facts = f.facts;
    let (description, snmp, ssh, web) = (
        facts.remove("description"),
        facts.remove("snmp"),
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
        snmp,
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
        not_added: r.not_added,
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
    /// Tags to set on the host itself. Other groups are filled in as for
    /// every new host.
    #[serde(default)]
    pub tags: Vec<FoundTag>,
    /// Labels.
    #[serde(default)]
    pub labels: BTreeMap<String, String>,
    /// Settings to override on the host, by key.
    #[serde(default)]
    #[schema(value_type = Object)]
    pub settings: BTreeMap<String, Value>,
    /// The hosts it is reached through (at most 20).
    #[serde(default)]
    pub parents: Vec<i64>,
}

/// A tag for a new host.
#[derive(Debug, Clone, Copy, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct FoundTag {
    /// The tag group.
    pub group_id: i64,
    /// The choice.
    pub choice_id: i64,
}

impl AddFound {
    /// What is set on the host once it is there; `None` when nothing is.
    fn as_edit(&self, host: i64) -> Option<BulkEdit> {
        if self.tags.is_empty() && self.labels.is_empty() && self.settings.is_empty() {
            return None;
        }
        let tag = |t: &FoundTag| TagChange {
            group_id: t.group_id,
            choice_id: Some(t.choice_id),
        };
        let label = |(key, value): (&String, &String)| LabelChange {
            key: key.clone(),
            value: value.clone(),
        };
        let setting = |(key, value): (&String, &Value)| SettingChange {
            key: key.clone(),
            value: Some(value.clone()),
        };
        Some(BulkEdit {
            host_ids: vec![host],
            tags: self.tags.iter().map(tag).collect(),
            set_labels: self.labels.iter().map(label).collect(),
            settings: self.settings.iter().map(setting).collect(),
            ..BulkEdit::default()
        })
    }

    fn as_wish(&self) -> Wish<'_> {
        Wish {
            name: self.name.as_deref(),
            kind: self.kind,
            checks: self.checks.as_deref(),
        }
    }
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

pub(super) fn few(n: usize) -> Result<(), ApiError> {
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

/// Makes one a host with all that was chosen for it, and takes it off the list:
/// all of it or nothing. Says why it cannot, or what broke.
async fn make(
    state: &AppState,
    caller: &Caller,
    (r, wish): (&Row, &AddFound),
    host: &HostInput,
    services: &[ServiceInput],
) -> Result<Named, Result<String, ApiError>> {
    let broken = |e: sqlx::Error| Err(ApiError::internal(e));
    let maker = Services::new(state.store.clone(), state.settings.key_ring());
    let (actor, origin) = (caller.actor(), caller.origin());
    let read = services.iter().any(|s| s.kind == ServiceKind::Snmp);
    let mut tx = state.store.pool().begin().await.map_err(broken)?;
    let (host, _) = Hosts::new(state.store.clone())
        .create_with_services_in(
            &mut tx,
            &caller.access,
            wish.folder_id.unwrap_or_else(|| folder_of(r)),
            host,
            ((&maker, services), r.found.credential_id.filter(|_| read)),
            (&actor, &origin),
        )
        .await
        .map_err(refused)?;
    if let Some(edit) = wish.as_edit(host.id) {
        BulkEdits::apply_in(&mut tx, &caller.access, &edit, &actor, &origin)
            .await
            .map_err(|e| in_words(super::hosts::bulk_error(e)))?;
    }
    if !wish.parents.is_empty() {
        let next = RelativesRequest {
            parents: Some(wish.parents.clone()),
            children: None,
        };
        parents::set_in(&mut tx, &caller.access.scope, host.id, &next, &actor, &origin)
            .await
            .map_err(|e| in_words(super::hosts::parent_error(e)))?;
    }
    store::forget(&mut tx, &[wish.id])
        .await
        .map_err(|e| Err(ApiError::internal(e)))?;
    tx.commit().await.map_err(broken)?;
    Ok(Named {
        id: host.id,
        name: host.name,
    })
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
    let shared = inbox::shared(&mut conn).await.map_err(ApiError::internal)?;
    drop(conn);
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
        let (host, services) = match as_host(&r, wish.as_wish(), &shared) {
            Ok(h) => h,
            Err(why) => {
                failed(why);
                continue;
            }
        };
        match make(&state, &caller, (&r, wish), &host, &services).await {
            Ok(host) => out.added.push(AddedHost { id: wish.id, host }),
            Err(why) => failed(why?),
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
#[schema(as = FoundRestoreRequest)]
pub struct RestoreRequest {
    /// 100 at most.
    pub ids: Vec<i64>,
}

/// Devices to take off the list.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct RemoveRequest {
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

/// Takes found devices off the list. Unlike ignored ones, they are back when
/// a scan finds them again. Ignored devices are left alone, because that would
/// propose them again.
#[utoipa::path(post, path = "/api/v2/discovery/found/remove", tag = "discovery", request_body = RemoveRequest,
    responses((status = 200, body = ChangedReply), (status = 400, body = super::ErrorBody),
              (status = 403, body = super::ErrorBody)))]
pub async fn remove(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(body): ApiJson<RemoveRequest>,
) -> Result<Json<ChangedReply>, ApiError> {
    caller.require(Permission::InventoryEdit)?;
    few(body.ids.len())?;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let mut rows = rows(&mut conn, &caller, &body.ids).await?;
    rows.retain(|r| r.ignored_at.is_none());
    let mine: Vec<i64> = rows.iter().map(|r| r.id).collect();
    store::forget(&mut conn, &mine)
        .await
        .map_err(ApiError::internal)?;
    drop(conn);
    if !rows.is_empty() {
        let addresses: Vec<&str> = rows.iter().map(|r| r.found.is.address.as_str()).collect();
        let event = AuditEvent {
            action: "discovery.remove",
            outcome: Outcome::Success,
            target: None,
            detail: json!({ "name": addresses.join(", ") }),
        };
        state
            .store
            .audit(&caller.actor(), &caller.origin(), &event)
            .await
            .map_err(ApiError::internal)?;
    }
    Ok(Json(ChangedReply { changed: rows.len() }))
}
