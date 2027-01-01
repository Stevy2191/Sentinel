//! `/api/v2/hosts`: hosts, their state (enabled, disabled, paused) and
//! settings overridden on a host. Everyone signed in reads the hosts in
//! their scope; changes need the `inventory.edit` permission. Developer notes:
//! `v2/docs/dev/hosts.md`.

use axum::extract::rejection::QueryRejection;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use sentinel_core::agent::messages::What;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::{IntoParams, ToSchema};

use super::auth::{Caller, field_error};
use super::changes::{Op, hold};
use super::{ApiError, ApiJson, AppState};
use crate::access::Permission;
use crate::bulk::{BulkEdit, BulkEdits, BulkError, BulkResult};
use crate::connections::around::{self as near_by, Around, AroundRequest};
use crate::folders::EffectiveSetting;
use crate::hosts::{
    CheckMode, CheckTarget, CloneInput, HostError, HostFilter, HostInput, HostKind, HostState, HostView,
    Hosts, Link, PauseView,
};
use crate::parents::{self, ParentError, RelativeChoicesView, RelativesRequest, RelativesView};
use crate::services::{ServiceInput, ServiceView, Services};

/// The `/api/v2/hosts` routes.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/", get(list).post(create))
        .route("/bulk/preview", post(bulk_preview))
        .route("/bulk/apply", post(bulk_apply))
        .route("/{id}", get(read).put(update).delete(remove))
        .route("/{id}/clone", post(clone_host))
        .route("/{id}/move", post(move_host))
        .route("/{id}/state", post(set_state))
        .route("/{id}/check-now", post(check_now))
        .route("/{id}/pauses", get(pauses))
        .route("/{id}/alerts", put(set_alerts))
        .route("/{id}/relatives", get(relatives).put(set_relatives))
        .route("/{id}/around", get(around).put(set_around))
        .route("/{id}/relatives/choices", get(relative_choices))
        .route("/{id}/settings", get(settings))
        .route("/{id}/settings/{key}", put(set_setting).delete(unset_setting))
        .merge(super::devices::host_routes())
        .merge(super::offers::host_routes())
        .merge(super::ports::host_routes())
        .merge(super::server_page::host_routes())
        .merge(super::media::host_routes())
        .merge(super::virt::host_routes())
        .merge(super::connected::host_routes())
        .merge(super::configs::host_routes())
        .merge(super::tunnels::host_routes())
        .merge(super::ip_sla::host_routes())
        .merge(super::maps::host_routes())
        .merge(super::tags::host_routes())
        .merge(super::custom_fields::host_routes())
        .merge(super::retired::host_routes())
        .merge(super::host_groups::host_routes())
        .merge(super::rules::host_routes())
}

pub(super) fn parent_error(e: ParentError) -> ApiError {
    match e {
        ParentError::NotFound => ApiError::NotFound(e.to_string()),
        ParentError::Invalid(field, msg) => field_error(field, &msg),
        ParentError::Store(e) => ApiError::internal(e),
    }
}

/// Whether people are told.
#[derive(Debug, Deserialize, ToSchema)]
pub struct AlertsRequest {
    /// `false`: the host is checked and counted as always, but nobody is
    /// told about its problems.
    pub on: bool,
}

/// Turns alerts of a host on or off. Problems that are open when they are
/// turned on are told then.
#[utoipa::path(
    put, path = "/api/v2/hosts/{id}/alerts", tag = "hosts",
    params(("id" = i64, Path, description = "Host id")),
    request_body = AlertsRequest,
    responses(
        (status = 204, description = "Done"),
        (status = 403, description = "Needs inventory.edit on the host", body = super::ErrorBody),
        (status = 404, description = "No such host", body = super::ErrorBody),
    )
)]
pub async fn set_alerts(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
    ApiJson(body): ApiJson<AlertsRequest>,
) -> Result<StatusCode, ApiError> {
    caller
        .require_on_host(&state.store, Permission::InventoryEdit, id)
        .await?;
    parents::set_alerts(&state.store, id, body.on, &caller.actor(), &caller.origin())
        .await
        .map_err(parent_error)?;
    Ok(StatusCode::NO_CONTENT)
}

/// The hosts a host is reached through, and those right behind it.
#[utoipa::path(
    get, path = "/api/v2/hosts/{id}/relatives", tag = "hosts",
    params(("id" = i64, Path, description = "Host id")),
    responses(
        (status = 200, description = "Parents and children", body = RelativesView),
        (status = 404, description = "No such host", body = super::ErrorBody),
    )
)]
pub async fn relatives(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<Json<RelativesView>, ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    parents::get(&mut conn, &caller.access.scope, id)
        .await
        .map(Json)
        .map_err(parent_error)
}

/// What to leave out when choosing a host's parents or children: hosts that
/// would be behind themselves, and hosts that are behind another already.
#[utoipa::path(
    get, path = "/api/v2/hosts/{id}/relatives/choices", tag = "hosts",
    params(("id" = i64, Path, description = "Host id")),
    responses(
        (status = 200, description = "What to leave out", body = RelativeChoicesView),
        (status = 404, description = "No such host", body = super::ErrorBody),
    )
)]
pub async fn relative_choices(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<Json<RelativeChoicesView>, ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    parents::choices(&mut conn, &caller.access.scope, id)
        .await
        .map(Json)
        .map_err(parent_error)
}

/// Sets a host's parents, its children, or both. When all of a host's
/// parents are down it is UNREACHABLE instead of DOWN, and problems on it
/// are symptoms nobody is told about.
#[utoipa::path(
    put, path = "/api/v2/hosts/{id}/relatives", tag = "hosts",
    params(("id" = i64, Path, description = "Host id")),
    request_body = RelativesRequest,
    responses(
        (status = 200, description = "Parents and children", body = RelativesView),
        (status = 403, description = "Needs inventory.edit on every host whose parents change", body = super::ErrorBody),
        (status = 404, description = "No such host", body = super::ErrorBody),
        (status = 422, description = "A host was not found, or would be behind itself", body = super::ErrorBody),
    )
)]
pub async fn set_relatives(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
    ApiJson(body): ApiJson<RelativesRequest>,
) -> Result<Json<RelativesView>, ApiError> {
    caller.require(Permission::InventoryEdit)?;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    parents::get(&mut conn, &caller.access.scope, id)
        .await
        .map_err(parent_error)?;
    let edited: Vec<i64> = parents::changed(&mut conn, &caller.access.scope, id, &body)
        .await
        .map_err(parent_error)?
        .into_iter()
        .collect();
    drop(conn);
    caller
        .require_on_hosts(&state.store, Permission::InventoryEdit, &edited)
        .await?;
    parents::set(
        &state.store,
        &caller.access.scope,
        id,
        &body,
        &caller.actor(),
        &caller.origin(),
    )
    .await
    .map(Json)
    .map_err(parent_error)
}

/// How a device is connected: the neighbors it is reached through and those
/// behind it, as they are set, or else as Sentinel proposes.
#[utoipa::path(
    get, path = "/api/v2/hosts/{id}/around", tag = "hosts",
    params(("id" = i64, Path, description = "Host id")),
    responses(
        (status = 200, description = "Its neighbors and where they are", body = Around),
        (status = 404, description = "No such host", body = super::ErrorBody),
    )
)]
pub async fn around(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<Json<Around>, ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    near_by::of_host(&mut conn, &caller.access.scope, id)
        .await
        .map(Json)
        .map_err(parent_error)
}

/// Says how a device is connected. Sentinel keeps it up to date when a cable
/// moves, unless it is against what the links say.
#[utoipa::path(
    put, path = "/api/v2/hosts/{id}/around", tag = "hosts",
    params(("id" = i64, Path, description = "Host id")),
    request_body = AroundRequest,
    responses(
        (status = 200, description = "Its neighbors and where they are", body = Around),
        (status = 403, description = "Needs inventory.edit on every host whose parents change", body = super::ErrorBody),
        (status = 404, description = "No such host", body = super::ErrorBody),
        (status = 422, description = "One would be behind itself, or is there twice", body = super::ErrorBody),
    )
)]
pub async fn set_around(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
    ApiJson(body): ApiJson<AroundRequest>,
) -> Result<Json<Around>, ApiError> {
    caller.require(Permission::InventoryEdit)?;
    if body.near.len() > near_by::MOST {
        return Err(field_error("near", "Choose 1,000 hosts at most."));
    }
    let scope = &caller.access.scope;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    for n in &body.near {
        sentinel_store::hosts::get(&mut conn, n.host_id, false)
            .await
            .map_err(ApiError::internal)?
            .filter(|h| scope.sees_folder(h.folder_id))
            .ok_or_else(|| field_error("near", "A host was not found."))?;
    }
    let edited = near_by::edited(&mut conn, id, &body)
        .await
        .map_err(ApiError::internal)?;
    drop(conn);
    caller
        .require_on_hosts(&state.store, Permission::InventoryEdit, &edited)
        .await?;
    near_by::set(
        &state.store,
        id,
        &body,
        &caller.actor(),
        &caller.origin(),
        crate::triggers::now(),
    )
    .await
    .map_err(parent_error)?;
    around(State(state), caller, Path(id)).await
}

pub(super) fn host_error(e: HostError) -> ApiError {
    match e {
        HostError::NotFound | HostError::UnknownSetting(_) => ApiError::NotFound(e.to_string()),
        HostError::Invalid(field, msg) => field_error(field, &msg),
        HostError::NameTaken => ApiError::Conflict(e.to_string()),
        HostError::NotYours => ApiError::Forbidden,
        HostError::Services(fields) => ApiError::Validation(fields),
        HostError::Service(why) => ApiError::internal(why),
        HostError::Store(e) => ApiError::internal(e),
    }
}

/// Which hosts to list.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ListParams {
    /// Only hosts in this folder (and, unless `subfolders=false`, in the
    /// folders below it).
    pub folder_id: Option<i64>,
    /// Include hosts in subfolders of `folder_id` (default true).
    pub subfolders: Option<bool>,
    /// Text in the name, DNS name or an address.
    pub q: Option<String>,
    /// Only hosts in this state.
    pub state: Option<HostState>,
}

/// A host's editable fields.
#[derive(Debug, Deserialize, ToSchema)]
pub struct HostRequest {
    /// Name (1 to 128 characters; unique, any case).
    pub name: String,
    /// What it is; its page shows what fits. Left out: `device` for a new
    /// host, unchanged for an existing one.
    #[serde(default)]
    pub kind: Option<HostKind>,
    /// DNS name, such as `core-sw-01.example.org`.
    #[serde(default)]
    pub dns_name: Option<String>,
    /// Primary address (IPv4 or IPv6).
    #[serde(default)]
    pub address: Option<String>,
    /// More addresses (other interfaces, IPv6), at most 32.
    #[serde(default)]
    pub addresses: Vec<String>,
    /// How Sentinel decides the host is up (default `icmp`).
    #[serde(default)]
    pub check_mode: CheckMode,
    /// Port, for `tcp`.
    #[serde(default)]
    pub check_port: Option<u16>,
    /// What the host check reaches; default: the address if there is
    /// one, else the DNS name.
    #[serde(default)]
    pub check_target: Option<CheckTarget>,
    /// Notes (Markdown).
    #[serde(default)]
    pub notes: String,
    /// Links (at most 20; `http` or `https`).
    #[serde(default)]
    pub links: Vec<Link>,
}

impl From<HostRequest> for HostInput {
    fn from(r: HostRequest) -> Self {
        Self {
            name: r.name,
            kind: r.kind,
            dns_name: r.dns_name,
            address: r.address,
            addresses: r.addresses,
            check_mode: r.check_mode,
            check_port: r.check_port,
            check_target: r.check_target,
            notes: r.notes,
            links: r.links,
        }
    }
}

/// A new host.
#[derive(Debug, Deserialize, ToSchema)]
pub struct NewHostRequest {
    /// The folder to create it in (default 1, "All hosts").
    #[serde(default = "root")]
    pub folder_id: i64,
    /// Its fields.
    #[serde(flatten)]
    pub host: HostRequest,
    /// The credential that its device accepts, as `/devices/detect` found it.
    /// Kept as a setting of the host, unless its folder tries it anyway.
    #[serde(default)]
    pub credential_id: Option<i64>,
    /// Services to add with it, at most 200. All or nothing: when one is
    /// wrong, `services.<n>.<field>` says what, and nothing is added.
    #[serde(default)]
    pub services: Vec<ServiceInput>,
}

/// A new host with its services.
#[derive(Debug, Serialize, ToSchema)]
pub struct NewHostView {
    /// The host.
    #[serde(flatten)]
    pub host: HostView,
    /// The services added with it. A push check's address is only here.
    pub services: Vec<ServiceView>,
}

fn root() -> i64 {
    sentinel_store::folders::ROOT
}

/// Where to move a host.
#[derive(Debug, Deserialize, ToSchema)]
pub struct MoveHostRequest {
    /// The folder to move it into.
    pub folder_id: i64,
}

/// A new state.
#[derive(Debug, Deserialize, ToSchema)]
pub struct StateRequest {
    /// Enabled, disabled or paused.
    pub state: HostState,
    /// Why (shown on the host; at most 500 characters; dropped when
    /// enabling).
    #[serde(default)]
    pub note: String,
}

/// A setting's new value on a host.
#[derive(Debug, Deserialize, ToSchema)]
pub struct HostSettingRequest {
    /// The value.
    pub value: Value,
}

/// Hosts, by name.
#[utoipa::path(
    get, path = "/api/v2/hosts", tag = "hosts",
    params(ListParams),
    responses(
        (status = 200, description = "Matching hosts", body = [HostView]),
        (status = 400, description = "A parameter is wrong", body = super::ErrorBody),
        (status = 401, description = "Not signed in", body = super::ErrorBody),
    )
)]
pub async fn list(
    State(state): State<AppState>,
    caller: Caller,
    params: Result<Query<ListParams>, QueryRejection>,
) -> Result<Json<Vec<HostView>>, ApiError> {
    let Query(p) = params.map_err(|e| ApiError::BadRequest(e.body_text()))?;
    let filter = HostFilter {
        folder_id: p.folder_id,
        subfolders: p.subfolders.unwrap_or(true),
        search: p.q,
        state: p.state,
    };
    Ok(Json(
        Hosts::new(state.store)
            .list(&caller.access.scope, &filter)
            .await
            .map_err(host_error)?,
    ))
}

/// Creates a host.
#[utoipa::path(
    post, path = "/api/v2/hosts", tag = "hosts",
    request_body = NewHostRequest,
    responses(
        (status = 201, description = "Created, with its services", body = NewHostView),
        (status = 409, description = "Name taken", body = super::ErrorBody),
        (status = 422, description = "A field is wrong", body = super::ErrorBody),
    )
)]
pub async fn create(
    State(state): State<AppState>,
    user: Caller,
    ApiJson(body): ApiJson<NewHostRequest>,
) -> Result<(StatusCode, Json<NewHostView>), ApiError> {
    user.require(Permission::InventoryEdit)?;
    let maker = Services::new(state.store.clone(), state.settings.key_ring());
    let (host, services) = Hosts::new(state.store.clone())
        .create_with_services(
            &user.access,
            body.folder_id,
            &body.host.into(),
            ((&maker, &body.services), body.credential_id),
            &user.actor(),
            &user.origin(),
        )
        .await
        .map_err(host_error)?;
    // Its first results should not wait for the next reload.
    super::services::nudge(&state).await;
    Ok((StatusCode::CREATED, Json(NewHostView { host, services })))
}

/// One host.
#[utoipa::path(
    get, path = "/api/v2/hosts/{id}", tag = "hosts",
    params(("id" = i64, Path, description = "Host id")),
    responses(
        (status = 200, description = "The host", body = HostView),
        (status = 404, description = "No such host", body = super::ErrorBody),
    )
)]
pub async fn read(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<Json<HostView>, ApiError> {
    Ok(Json(
        Hosts::new(state.store)
            .get(&caller.access.scope, id)
            .await
            .map_err(host_error)?,
    ))
}

/// Replaces a host's fields (not its folder or state).
#[utoipa::path(
    put, path = "/api/v2/hosts/{id}", tag = "hosts",
    params(("id" = i64, Path, description = "Host id")),
    request_body = HostRequest,
    responses(
        (status = 200, description = "Updated", body = HostView),
        (status = 404, description = "No such host", body = super::ErrorBody),
        (status = 409, description = "Name taken", body = super::ErrorBody),
        (status = 422, description = "A field is wrong", body = super::ErrorBody),
    )
)]
pub async fn update(
    State(state): State<AppState>,
    user: Caller,
    Path(id): Path<i64>,
    ApiJson(body): ApiJson<HostRequest>,
) -> Result<Json<HostView>, ApiError> {
    user.require_on_host(&state.store, Permission::InventoryEdit, id)
        .await?;
    Ok(Json(
        Hosts::new(state.store)
            .update(
                &user.access.scope,
                id,
                &body.into(),
                &user.actor(),
                &user.origin(),
            )
            .await
            .map_err(host_error)?,
    ))
}

/// Deletes a host.
#[utoipa::path(
    delete, path = "/api/v2/hosts/{id}", tag = "hosts",
    params(("id" = i64, Path, description = "Host id")),
    responses(
        (status = 204, description = "Deleted"),
        (status = 404, description = "No such host", body = super::ErrorBody),
    )
)]
pub async fn remove(
    State(state): State<AppState>,
    user: Caller,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    user.require_on_host(&state.store, Permission::InventoryEdit, id)
        .await?;
    Hosts::new(state.store)
        .delete(&user.access.scope, id, &user.actor(), &user.origin())
        .await
        .map_err(host_error)?;
    Ok(StatusCode::NO_CONTENT)
}

/// Moves a host to another folder.
#[utoipa::path(
    post, path = "/api/v2/hosts/{id}/move", tag = "hosts",
    params(("id" = i64, Path, description = "Host id")),
    request_body = MoveHostRequest,
    responses(
        (status = 200, description = "Moved", body = HostView),
        (status = 404, description = "No such host", body = super::ErrorBody),
        (status = 422, description = "No such folder (`fields.folder_id`)", body = super::ErrorBody),
    )
)]
pub async fn move_host(
    State(state): State<AppState>,
    user: Caller,
    Path(id): Path<i64>,
    ApiJson(body): ApiJson<MoveHostRequest>,
) -> Result<Json<HostView>, ApiError> {
    user.require_on_host(&state.store, Permission::InventoryEdit, id)
        .await?;
    Ok(Json(
        Hosts::new(state.store)
            .move_to(
                &user.access.scope,
                id,
                body.folder_id,
                &user.actor(),
                &user.origin(),
            )
            .await
            .map_err(host_error)?,
    ))
}

/// Enables, disables or pauses a host.
#[utoipa::path(
    post, path = "/api/v2/hosts/{id}/state", tag = "hosts",
    params(("id" = i64, Path, description = "Host id")),
    request_body = StateRequest,
    responses(
        (status = 200, description = "The host in its new state", body = HostView),
        (status = 404, description = "No such host", body = super::ErrorBody),
        (status = 422, description = "Note too long", body = super::ErrorBody),
    )
)]
pub async fn set_state(
    State(state): State<AppState>,
    user: Caller,
    Path(id): Path<i64>,
    ApiJson(body): ApiJson<StateRequest>,
) -> Result<Json<HostView>, ApiError> {
    user.require_on_host(&state.store, Permission::InventoryEdit, id)
        .await?;
    Ok(Json(
        Hosts::new(state.store)
            .set_state(
                &user.access.scope,
                id,
                body.state,
                &body.note,
                &user.actor(),
                &user.origin(),
            )
            .await
            .map_err(host_error)?,
    ))
}

/// How many checks Check now queued.
#[derive(Debug, Serialize, ToSchema)]
pub struct CheckNowReply {
    /// Checks queued (the host check and its services, and one for a host
    /// whose agent is connected). Checks already
    /// running, and hosts that are paused or disabled, add nothing.
    pub queued: usize,
}

/// Runs a host's checks now (its own check and its services').
#[utoipa::path(
    post, path = "/api/v2/hosts/{id}/check-now", tag = "hosts",
    params(("id" = i64, Path, description = "Host id")),
    responses(
        (status = 202, description = "Checks queued", body = CheckNowReply),
        (status = 404, description = "No such host", body = super::ErrorBody),
        (status = 503, description = "The scheduler is not running", body = super::ErrorBody),
    )
)]
pub async fn check_now(
    State(state): State<AppState>,
    user: Caller,
    Path(id): Path<i64>,
) -> Result<(StatusCode, Json<CheckNowReply>), ApiError> {
    user.require_on_host(&state.store, Permission::ProblemsAct, id)
        .await?;
    let Some(checks) = &state.checks else {
        return Err(ApiError::Unavailable(
            "Checks are not running on this server.".to_owned(),
        ));
    };
    let mut queued = checks.check_now(id).await;
    // The agent looks too; what it finds comes as a report.
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let host = sentinel_store::hosts::get(&mut conn, id, false).await;
    let enabled = host
        .map_err(ApiError::internal)?
        .is_some_and(|h| h.state == "enabled");
    if enabled && state.push.calls.ask(id, What::CheckNow, 30).is_ok() {
        queued += 1;
    }
    Ok((StatusCode::ACCEPTED, Json(CheckNowReply { queued })))
}

/// A host's paused periods, newest first.
#[utoipa::path(
    get, path = "/api/v2/hosts/{id}/pauses", tag = "hosts",
    params(("id" = i64, Path, description = "Host id")),
    responses(
        (status = 200, description = "Paused periods", body = [PauseView]),
        (status = 404, description = "No such host", body = super::ErrorBody),
    )
)]
pub async fn pauses(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<Json<Vec<PauseView>>, ApiError> {
    Ok(Json(
        Hosts::new(state.store)
            .pauses(&caller.access.scope, id)
            .await
            .map_err(host_error)?,
    ))
}

/// Every inherited setting for this host: its value and where it comes
/// from (the host, a folder, or the global default).
#[utoipa::path(
    get, path = "/api/v2/hosts/{id}/settings", tag = "hosts",
    params(("id" = i64, Path, description = "Host id")),
    responses(
        (status = 200, description = "Settings and their sources", body = [EffectiveSetting]),
        (status = 404, description = "No such host", body = super::ErrorBody),
    )
)]
pub async fn settings(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<Json<Vec<EffectiveSetting>>, ApiError> {
    Ok(Json(
        Hosts::new(state.store)
            .effective_settings(&caller.access.scope, id)
            .await
            .map_err(host_error)?,
    ))
}

/// Overrides a setting on this host.
#[utoipa::path(
    put, path = "/api/v2/hosts/{id}/settings/{key}", tag = "hosts",
    params(
        ("id" = i64, Path, description = "Host id"),
        ("key" = String, Path, description = "Setting key, e.g. check.interval_seconds"),
    ),
    request_body = HostSettingRequest,
    responses(
        (status = 204, description = "Set"),
        (status = 404, description = "No such host or setting", body = super::ErrorBody),
        (status = 422, description = "Value not accepted (`fields.value`)", body = super::ErrorBody),
    )
)]
pub async fn set_setting(
    State(state): State<AppState>,
    user: Caller,
    Path((id, key)): Path<(i64, String)>,
    ApiJson(body): ApiJson<HostSettingRequest>,
) -> Result<StatusCode, ApiError> {
    user.require_on_host(&state.store, Permission::InventoryEdit, id)
        .await?;
    Hosts::new(state.store)
        .set_setting(
            &user.access.scope,
            id,
            &key,
            &body.value,
            &user.actor(),
            &user.origin(),
        )
        .await
        .map_err(host_error)?;
    Ok(StatusCode::NO_CONTENT)
}

/// Removes an override, so the host inherits the setting again.
#[utoipa::path(
    delete, path = "/api/v2/hosts/{id}/settings/{key}", tag = "hosts",
    params(
        ("id" = i64, Path, description = "Host id"),
        ("key" = String, Path, description = "Setting key"),
    ),
    responses(
        (status = 204, description = "Removed (or was not overridden)"),
        (status = 404, description = "No such setting", body = super::ErrorBody),
    )
)]
pub async fn unset_setting(
    State(state): State<AppState>,
    user: Caller,
    Path((id, key)): Path<(i64, String)>,
) -> Result<StatusCode, ApiError> {
    user.require_on_host(&state.store, Permission::InventoryEdit, id)
        .await?;
    Hosts::new(state.store)
        .unset_setting(&user.access.scope, id, &key, &user.actor(), &user.origin())
        .await
        .map_err(host_error)?;
    Ok(StatusCode::NO_CONTENT)
}

pub(super) fn bulk_error(e: BulkError) -> ApiError {
    match e {
        BulkError::Invalid(field, msg) => field_error(field, &msg),
        BulkError::NotFound => ApiError::NotFound(e.to_string()),
        BulkError::NotYours(_) => ApiError::Forbidden,
        BulkError::Stale => ApiError::Conflict(e.to_string()),
        BulkError::Store(e) => ApiError::internal(e),
    }
}

/// A bulk edit to apply, with the preview it was checked against.
#[derive(Debug, Deserialize, ToSchema)]
pub struct BulkApplyRequest {
    /// `preview_id` from the preview the person looked at.
    pub preview_id: String,
    /// The same edit as previewed.
    #[serde(flatten)]
    pub edit: BulkEdit,
}

/// Shows what a bulk edit would change on each host (folder, tags,
/// labels, settings, inherited values included). Changes nothing.
#[utoipa::path(
    post, path = "/api/v2/hosts/bulk/preview", tag = "hosts",
    request_body = BulkEdit,
    responses(
        (status = 200, description = "What would change", body = BulkResult),
        (status = 403, description = "Your roles do not reach every host, or hosts would leave your host groups", body = super::ErrorBody),
        (status = 404, description = "A host was not found", body = super::ErrorBody),
        (status = 422, description = "A field is wrong", body = super::ErrorBody),
    )
)]
pub async fn bulk_preview(
    State(state): State<AppState>,
    user: Caller,
    ApiJson(body): ApiJson<BulkEdit>,
) -> Result<Json<BulkResult>, ApiError> {
    user.require(Permission::InventoryEdit)?;
    if body.host_ids.len() <= crate::bulk::MAX_HOSTS {
        user.require_on_hosts(&state.store, Permission::InventoryEdit, &body.host_ids)
            .await?;
    }
    Ok(Json(
        BulkEdits::new(state.store)
            .preview(&user.access, &body)
            .await
            .map_err(bulk_error)?,
    ))
}

/// Applies a bulk edit exactly as previewed; 409 when the hosts changed
/// since the preview (preview again).
#[utoipa::path(
    post, path = "/api/v2/hosts/bulk/apply", tag = "hosts",
    request_body = BulkApplyRequest,
    responses(
        (status = 200, description = "Applied", body = BulkResult),
        (status = 403, description = "Your roles do not reach every host, or hosts would leave your host groups", body = super::ErrorBody),
        (status = 404, description = "A host was not found", body = super::ErrorBody),
        (status = 409, description = "Changed since the preview", body = super::ErrorBody),
        (status = 422, description = "A field is wrong", body = super::ErrorBody),
    )
)]
pub async fn bulk_apply(
    State(state): State<AppState>,
    user: Caller,
    ApiJson(body): ApiJson<BulkApplyRequest>,
) -> Result<Json<BulkResult>, ApiError> {
    user.require(Permission::InventoryEdit)?;
    if body.edit.host_ids.len() <= crate::bulk::MAX_HOSTS {
        user.require_on_hosts(&state.store, Permission::InventoryEdit, &body.edit.host_ids)
            .await?;
    }
    hold(&state, &user, || Op::Hosts {
        edit: body.edit.clone(),
    })
    .await?;
    Ok(Json(
        BulkEdits::new(state.store)
            .apply(
                &user.access,
                &body.edit,
                &body.preview_id,
                &user.actor(),
                &user.origin(),
            )
            .await
            .map_err(bulk_error)?,
    ))
}

/// What the clone gets of its own.
#[derive(Debug, Deserialize, ToSchema)]
pub struct CloneRequest {
    /// Name (1 to 128 characters; unique, any case).
    pub name: String,
    /// Primary address.
    #[serde(default)]
    pub address: Option<String>,
    /// DNS name.
    #[serde(default)]
    pub dns_name: Option<String>,
    /// Folder (default: the source's folder).
    #[serde(default)]
    pub folder_id: Option<i64>,
}

/// Clone host: a new host with this host's check mode, notes, links,
/// settings overridden on it, its own tags and labels, services and
/// triggers. What named this host's address or name names the new one's.
#[utoipa::path(
    post, path = "/api/v2/hosts/{id}/clone", tag = "hosts",
    params(("id" = i64, Path, description = "The host to copy")),
    request_body = CloneRequest,
    responses(
        (status = 201, description = "The new host, with its services", body = NewHostView),
        (status = 404, description = "No such host", body = super::ErrorBody),
        (status = 409, description = "Name taken", body = super::ErrorBody),
        (status = 422, description = "A field is wrong", body = super::ErrorBody),
    )
)]
pub async fn clone_host(
    State(state): State<AppState>,
    user: Caller,
    Path(id): Path<i64>,
    ApiJson(body): ApiJson<CloneRequest>,
) -> Result<(StatusCode, Json<NewHostView>), ApiError> {
    user.require(Permission::InventoryEdit)?;
    let clone = CloneInput {
        name: body.name,
        address: body.address,
        dns_name: body.dns_name,
        folder_id: body.folder_id,
    };
    let maker = Services::new(state.store.clone(), state.settings.key_ring());
    let (host, services) = Hosts::new(state.store.clone())
        .clone_host(&user.access, id, &clone, &maker, &user.actor(), &user.origin())
        .await
        .map_err(host_error)?;
    // Its first results should not wait for the next reload.
    super::services::nudge(&state).await;
    Ok((StatusCode::CREATED, Json(NewHostView { host, services })))
}
