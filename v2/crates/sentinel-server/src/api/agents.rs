//! `/api/v2/agents`: what people do with agents and install tokens (phase 5,
//! B1). An agent that waits is on no site yet, and a token lets in servers, so
//! both are for those who may change hosts on every site. Trusting and
//! revoking need a recent second step. Developer notes: `v2/docs/dev/agent.md`.

use std::collections::HashMap;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{delete, get, post};
use axum::{Extension, Json, Router};
use sentinel_core::agent::files::{self, Found};
use sentinel_core::agent::messages::{Outcome, What};
use sentinel_core::agent::programs::{MAX_LISTED, Running};
use sentinel_store::agents::{self as store, Agent, Token};
use sentinel_store::hosts;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use super::auth::{Caller, field_error};
use super::security::ClientInfo;
use super::{ApiError, ApiJson, AppState};
use crate::access::Permission;
use crate::agents::updates::{Ours, Update};
use crate::agents::{AgentError, Agents, Place, install, silence, tokens};
use crate::hosts::HostError;
use crate::rules::Evaluator;

/// Routes merged into `/api/v2`.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/agents", get(list))
        .route("/agents/{id}/approve", post(approve))
        .route("/agents/{id}/revoke", post(revoke))
        .route("/agents/{id}/new-key", post(new_key))
        .route("/agents/update", post(update))
        .route("/hosts/{id}/agent/look", post(look))
        .route("/hosts/{id}/agent/programs", post(programs))
        .route("/agents/tokens", get(tokens).post(create_token))
        .route("/agents/tokens/{id}", delete(revoke_token))
}

fn agent_error(e: AgentError) -> ApiError {
    match e {
        AgentError::Invalid(field, text) => field_error(field, &text),
        AgentError::NotFound | AgentError::TokenNotFound | AgentError::Host(HostError::NotFound) => {
            ApiError::NotFound(e.to_string())
        }
        AgentError::NotNow(_) => ApiError::Conflict(e.to_string()),
        AgentError::Host(HostError::Invalid(field, text)) => field_error(field, &text),
        AgentError::Host(HostError::NameTaken) => field_error("name", &e.to_string()),
        AgentError::Host(HostError::NotYours) => ApiError::Forbidden,
        e => ApiError::internal(e),
    }
}

fn need(caller: &Caller) -> Result<(), ApiError> {
    caller.require_all_sites(Permission::InventoryEdit)
}

/// Who may take away an agent's trust: whoever may change its host.
async fn need_for(state: &AppState, caller: &Caller, id: i64) -> Result<(), ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let agent = store::list(&mut conn, Some(id))
        .await
        .map_err(ApiError::internal)?
        .pop();
    drop(conn);
    match agent.and_then(|a| a.host_id) {
        Some(host) => {
            caller
                .require_on_host(&state.store, Permission::InventoryEdit, host)
                .await
        }
        None => need(caller),
    }
}

/// A host by its id and name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct AgentHost {
    pub id: i64,
    pub name: String,
}

/// The host that an agent which waits may be.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct AgentMatch {
    pub host: AgentHost,
    /// What says so: `token` (made for that host), `uuid`, `mac`,
    /// `name_address`, or only its `name` or its `address`.
    pub by: String,
}

/// An agent.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct AgentView {
    pub id: i64,
    /// `waiting` for approval, `trusted`, `revoked`, or `renew`: it must make
    /// a new key and then waits with that one.
    pub state: String,
    /// Why. Waiting: `no_token`, `unknown_token`, `revoked_token`,
    /// `used_token`, `expired_token`, `wrong_address`, `same_name`,
    /// `same_address`, `host_has_agent`, `several_hosts`, `other_host`, `no_name`, `copy` or `clone`.
    /// Renew: `clone` or `asked`. Revoked: `by_person` or `replaced`.
    pub reason: String,
    /// RFC 3339, UTC.
    pub state_since: String,
    /// The host it reports for.
    pub host: Option<AgentHost>,
    /// That host was in Sentinel before the agent.
    pub joined: bool,
    /// While it waits: the host it may be.
    pub may_be: Option<AgentMatch>,
    /// What the machine calls itself.
    pub hostname: String,
    /// `linux`, `windows` or `unknown`.
    pub os: String,
    /// Such as `Debian GNU/Linux 13 (trixie)`.
    pub os_name: String,
    pub kernel: String,
    pub arch: String,
    /// Version of the agent.
    pub version: String,
    /// Where its last message came from.
    pub address: Option<String>,
    /// The address that the server has itself, as its agent says.
    pub own_address: Option<String>,
    /// Where it was heard from lately. For a clone these are the two machines.
    pub addresses: Vec<String>,
    /// The install token it came with, also when a person had to let it in.
    pub token_id: Option<i64>,
    /// RFC 3339, UTC.
    pub first_seen_at: String,
    /// RFC 3339, UTC.
    pub last_seen_at: String,
    /// It is trusted, and was not heard from for longer than it may be quiet.
    pub silent: bool,
    /// Its own use of the processor, in percent of one core.
    pub cpu_percent: Option<f64>,
    /// Its own memory.
    pub memory_bytes: Option<f64>,
    /// Reports that wait on the host.
    pub waiting: Option<f64>,
    /// How it stands to the release of the agent that this server has; nothing
    /// when that is not known.
    pub update: Option<Update>,
    /// Why its last update did not work.
    pub update_failed: Option<String>,
}

/// Agents, those that wait for approval first. Those without a host are only
/// shown to people who may let them in.
#[utoipa::path(get, path = "/api/v2/agents", tag = "agents",
    responses((status = 200, body = [AgentView]), (status = 401, body = super::ErrorBody)))]
pub async fn list(State(state): State<AppState>, caller: Caller) -> Result<Json<Vec<AgentView>>, ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let seen: HashMap<i64, String> = hosts::list(&mut conn)
        .await
        .map_err(ApiError::internal)?
        .into_iter()
        .filter(|h| caller.access.scope.sees_folder(h.folder_id))
        .map(|h| (h.id, h.name))
        .collect();
    let named = |id: i64| {
        seen.get(&id).map(|name| AgentHost {
            id,
            name: name.clone(),
        })
    };
    let all = need(&caller).is_ok();
    let own = store::own_use(&mut conn).await.map_err(ApiError::internal)?;
    let own: HashMap<i64, store::Own> = own.into_iter().map(|o| (o.host_id, o)).collect();
    let eval = Evaluator::load(&mut conn).await.map_err(ApiError::internal)?;
    let now = jiff::Timestamp::now().as_second();
    let ours = Ours::read(state.web_dir.as_deref()).await;
    let mut views = Vec::new();
    for agent in store::list(&mut conn, None).await.map_err(ApiError::internal)? {
        let host = agent.host_id.and_then(named);
        if host.is_none() && !all {
            continue;
        }
        let may_be = agent
            .match_host_id
            .and_then(named)
            .zip(agent.match_by.clone())
            .map(|(host, by)| AgentMatch { host, by });
        let addresses = if agent.state == "renew" {
            store::addresses(&mut conn, agent.id)
                .await
                .map_err(ApiError::internal)?
        } else {
            Vec::new()
        };
        let update = state.push.calls.updates().look(ours.as_ref(), &agent);
        let mut view = view(agent, host, may_be, addresses);
        if view.state == "trusted" {
            (view.update, view.update_failed) = update;
        }
        if let Some(host) = view.host.as_ref().filter(|_| view.state == "trusted") {
            let seen = view.last_seen_at.parse().map(jiff::Timestamp::as_second);
            view.silent = seen.is_ok_and(|seen| now - seen >= silence::after(&eval, host.id));
            if let Some(own) = own.get(&host.id).filter(|_| !view.silent) {
                view.cpu_percent = own.cpu_percent;
                view.memory_bytes = own.memory_bytes;
                view.waiting = own.waiting;
            }
        }
        views.push(view);
    }
    Ok(Json(views))
}

fn view(a: Agent, host: Option<AgentHost>, may_be: Option<AgentMatch>, addresses: Vec<String>) -> AgentView {
    AgentView {
        id: a.id,
        state: a.state,
        reason: a.reason,
        state_since: a.state_since,
        host,
        may_be,
        hostname: a.hostname,
        os: a.os,
        os_name: a.os_name,
        kernel: a.kernel,
        arch: a.arch,
        version: a.version,
        address: a.address.map(|ip| ip.addr().to_string()),
        own_address: a.own_address.map(|ip| ip.addr().to_string()),
        addresses,
        token_id: a.token_id,
        joined: a.joined,
        first_seen_at: a.first_seen_at,
        last_seen_at: a.last_seen_at,
        silent: false,
        cpu_percent: None,
        memory_bytes: None,
        waiting: None,
        update: None,
        update_failed: None,
    }
}

/// Which host an agent reports for: one that is there, or a new one.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ApproveRequest {
    /// A host that is there. Its agent, if it has one, is replaced.
    #[serde(default)]
    pub host_id: Option<i64>,
    /// For a new host: its folder.
    #[serde(default)]
    pub folder_id: Option<i64>,
    /// For a new host: its name; what the machine calls itself when left out.
    #[serde(default)]
    pub name: Option<String>,
}

/// The host that an agent now reports for.
#[derive(Debug, Serialize, ToSchema)]
pub struct ApprovedView {
    pub host_id: i64,
}

/// Lets in an agent that waits. Needs a recent second step.
#[utoipa::path(post, path = "/api/v2/agents/{id}/approve", tag = "agents", request_body = ApproveRequest,
    params(("id" = i64, Path, description = "Agent id")),
    responses((status = 200, body = ApprovedView), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody), (status = 409, body = super::ErrorBody),
              (status = 422, body = super::ErrorBody)))]
pub async fn approve(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
    ApiJson(body): ApiJson<ApproveRequest>,
) -> Result<Json<ApprovedView>, ApiError> {
    need(&caller)?;
    caller.require_recent_mfa()?;
    let place = match (body.host_id, body.folder_id) {
        (Some(host), None) if body.name.is_none() => Place::Host(host),
        (None, Some(folder)) => Place::New {
            folder,
            name: body.name.filter(|n| !n.trim().is_empty()),
        },
        _ => {
            return Err(field_error(
                "host_id",
                "Choose a host, or a folder for a new one.",
            ));
        }
    };
    let host_id = Agents::new(state.store)
        .approve(&caller.access, id, &place, (&caller.actor(), &caller.origin()))
        .await
        .map_err(agent_error)?;
    // The host's old agent, if it had one, is out.
    state.push.calls.trust_changed().await;
    Ok(Json(ApprovedView { host_id }))
}

/// Takes away an agent's trust, or turns away one that waits. Its next message
/// is refused. The checks of its host that come from it are deleted, and a host
/// that only the agent watched is pinged if it answers. Needs a recent second
/// step.
#[utoipa::path(post, path = "/api/v2/agents/{id}/revoke", tag = "agents",
    params(("id" = i64, Path, description = "Agent id")),
    responses((status = 204), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody), (status = 409, body = super::ErrorBody)))]
pub async fn revoke(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    need_for(&state, &caller, id).await?;
    caller.require_recent_mfa()?;
    let host = Agents::new(state.store)
        .revoke(id, (&caller.actor(), &caller.origin()))
        .await
        .map_err(agent_error)?;
    if let Some(host) = host {
        state.push.reports.forget(host);
    }
    state.push.calls.trust_changed().await;
    Ok(StatusCode::NO_CONTENT)
}

/// Has a trusted agent make a new key; it then waits for approval. Needs a
/// recent second step.
#[utoipa::path(post, path = "/api/v2/agents/{id}/new-key", tag = "agents",
    params(("id" = i64, Path, description = "Agent id")),
    responses((status = 204), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody), (status = 409, body = super::ErrorBody)))]
pub async fn new_key(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    need_for(&state, &caller, id).await?;
    caller.require_recent_mfa()?;
    Agents::new(state.store)
        .ask_new_key(id, (&caller.actor(), &caller.origin()))
        .await
        .map_err(agent_error)?;
    state.push.calls.trust_changed().await;
    Ok(StatusCode::NO_CONTENT)
}

/// Which agents to update.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateRequest {
    /// Their ids; all that can be updated when left out.
    #[serde(default)]
    pub agents: Option<Vec<i64>>,
}

/// What was begun.
#[derive(Debug, Serialize, ToSchema)]
pub struct UpdatesView {
    /// How many agents are being updated now. Others need nothing, or
    /// cannot be updated from here.
    pub started: usize,
}

/// Updates agents to the release that this server has: the first one alone, and
/// the others when it came back. Needs a recent second step.
#[utoipa::path(post, path = "/api/v2/agents/update", tag = "agents", request_body = UpdateRequest,
    responses((status = 202, body = UpdatesView), (status = 403, body = super::ErrorBody),
              (status = 409, body = super::ErrorBody)))]
pub async fn update(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(body): ApiJson<UpdateRequest>,
) -> Result<(StatusCode, Json<UpdatesView>), ApiError> {
    match body.agents.as_deref() {
        Some([one]) => need_for(&state, &caller, *one).await?,
        _ => need(&caller)?,
    }
    caller.require_recent_mfa()?;
    let ours = Ours::read(state.web_dir.as_deref()).await;
    let ours = ours.ok_or_else(|| ApiError::Conflict("This server has no agent to hand out.".to_owned()))?;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let mut agents = store::list(&mut conn, None).await.map_err(ApiError::internal)?;
    drop(conn);
    if let Some(ids) = &body.agents {
        agents.retain(|a| ids.contains(&a.id));
    }
    let calls = &state.push.calls;
    let who = (&caller.actor(), &caller.origin());
    let started = calls
        .updates()
        .start(&state.store, calls, ours, agents, who)
        .await
        .map_err(ApiError::internal)?;
    if started == 0 {
        return Err(ApiError::Conflict(
            "There is nothing to update from here.".to_owned(),
        ));
    }
    Ok((StatusCode::ACCEPTED, Json(UpdatesView { started })))
}

/// Seconds for an agent to look at a file or folder.
const LOOK_SECONDS: u32 = 30;

/// Where to look.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct LookRequest {
    /// The whole path on the server; `*` and `?` in the last part.
    pub path: String,
}

/// What the agent found there: names, sizes and times, never what is in a
/// file.
#[derive(Debug, Serialize, ToSchema)]
pub struct LookView {
    /// `there`, `missing`, `no_access` (the agent's account may not look
    /// there) or `no_answer` (the disk or share said nothing).
    #[schema(value_type = String)]
    pub state: files::State,
    /// How many files, also in the folders inside.
    pub files: u64,
    /// All of them together (bytes).
    pub bytes: u64,
    /// There are more: too many to count, or in folders that the agent may
    /// not open.
    pub more: bool,
    /// The file that was changed last.
    pub newest: Option<NewestFile>,
}

/// The file that was changed last.
#[derive(Debug, Serialize, ToSchema)]
pub struct NewestFile {
    pub name: String,
    /// Seconds since it was changed.
    pub age: u64,
    /// Its size.
    pub bytes: u64,
}

/// Asks the agent of a host what is at a path, before a check of it is added.
#[utoipa::path(post, path = "/api/v2/hosts/{id}/agent/look", tag = "agents", request_body = LookRequest,
    params(("id" = i64, Path, description = "Host id")),
    responses((status = 200, body = LookView), (status = 404, body = super::ErrorBody),
              (status = 409, description = "The agent is not connected, or too old", body = super::ErrorBody),
              (status = 422, body = super::ErrorBody)))]
pub async fn look(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
    ApiJson(body): ApiJson<LookRequest>,
) -> Result<Json<LookView>, ApiError> {
    caller
        .require_on_host(&state.store, Permission::InventoryEdit, id)
        .await?;
    files::check_path(&body.path).map_err(|e| field_error("path", &format!("{e}.")))?;
    let found: Found = ask(&state, id, What::LookAt { path: body.path }).await?;
    Ok(Json(LookView {
        state: found.state,
        files: found.files,
        bytes: found.bytes,
        more: found.more,
        newest: found.newest.map(|n| NewestFile {
            name: n.name,
            age: n.age,
            bytes: n.bytes,
        }),
    }))
}

/// A program that runs on a server.
#[derive(Debug, Serialize, ToSchema)]
pub struct RunningProgram {
    /// As a check of it wants it.
    pub name: String,
    /// How often it runs.
    pub count: u64,
    /// Memory of all of them together (bytes).
    pub memory: u64,
}

/// Asks the agent of a host which programs run, before a check of one is
/// added: names and memory, never command lines.
#[utoipa::path(post, path = "/api/v2/hosts/{id}/agent/programs", tag = "agents",
    params(("id" = i64, Path, description = "Host id")),
    responses((status = 200, body = [RunningProgram]), (status = 404, body = super::ErrorBody),
              (status = 409, description = "The agent is not connected, or too old", body = super::ErrorBody)))]
pub async fn programs(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<Json<Vec<RunningProgram>>, ApiError> {
    caller
        .require_on_host(&state.store, Permission::InventoryEdit, id)
        .await?;
    let all: Vec<Running> = ask(&state, id, What::Programs).await?;
    let shown = all.into_iter().take(MAX_LISTED).map(|p| RunningProgram {
        name: p.name,
        count: p.count,
        memory: p.memory,
    });
    Ok(Json(shown.collect()))
}

/// Asks the agent of a host for something that takes a moment, and reads what
/// it says.
async fn ask<T: serde::de::DeserializeOwned>(state: &AppState, host: i64, what: What) -> Result<T, ApiError> {
    let conflict = |why: &str| ApiError::Conflict(why.to_owned());
    let asked = state.push.calls.ask(host, what, LOOK_SECONDS);
    let asked = asked.map_err(|e| ApiError::Conflict(e.to_string()))?;
    let wait = std::time::Duration::from_secs(LOOK_SECONDS.into());
    let text = match tokio::time::timeout(wait, asked).await {
        Ok(Ok(Outcome::Done { text })) => text,
        Ok(Ok(Outcome::Failed { why })) => {
            return Err(ApiError::Conflict(format!("The agent could not look: {why}")));
        }
        Ok(Ok(Outcome::Cannot)) => {
            return Err(conflict(
                "The agent on this server is too old for this. Update it first.",
            ));
        }
        Ok(Ok(Outcome::TooLong) | Err(_)) | Err(_) => {
            return Err(conflict("The agent did not answer in time. Try again."));
        }
    };
    serde_json::from_str(&text).map_err(|_| conflict("The agent gave an answer that nobody can read."))
}

// ---------------------------------------------------------------------------
// Install tokens

/// An install token (never the token itself).
#[derive(Debug, Serialize, ToSchema)]
pub struct InstallTokenView {
    pub id: i64,
    pub name: String,
    /// Its first characters, to recognize it.
    pub prefix: String,
    /// Where new hosts go.
    pub folder_id: i64,
    /// Only for this host.
    pub host_id: Option<i64>,
    /// How many servers it can add, and how many it has.
    pub max_uses: i32,
    pub uses: i32,
    /// Where it can be used from; empty for anywhere.
    pub networks: Vec<String>,
    pub created_by: String,
    /// RFC 3339, UTC.
    pub created_at: String,
    /// RFC 3339, UTC.
    pub expires_at: String,
    /// It still lets servers in.
    pub active: bool,
    /// Someone took it back, or the account of its maker is disabled.
    pub revoked: bool,
}

impl From<Token> for InstallTokenView {
    fn from(t: Token) -> Self {
        Self {
            active: !t.revoked && !t.expired && t.uses < t.max_uses,
            id: t.id,
            name: t.name,
            prefix: t.prefix,
            folder_id: t.folder_id,
            host_id: t.host_id,
            max_uses: t.max_uses,
            uses: t.uses,
            networks: t.networks.iter().map(ToString::to_string).collect(),
            created_by: t.created_by,
            created_at: t.created_at,
            expires_at: t.expires_at,
            revoked: t.revoked,
        }
    }
}

/// A new install token.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct InstallTokenRequest {
    /// Such as `Servers at HQ` (1 to 64 characters).
    pub name: String,
    /// Where new hosts go.
    pub folder_id: i64,
    /// Only for this host, which gets the agent.
    #[serde(default)]
    pub host_id: Option<i64>,
    /// How many servers it can add: 1 to 1,000 (default 1).
    #[serde(default)]
    pub max_uses: Option<i32>,
    /// How long it works: 1 to 2,160 hours (default 24).
    #[serde(default)]
    pub hours: Option<i32>,
    /// Where it can be used from, such as `10.20.0.0/16`; empty for anywhere.
    #[serde(default)]
    pub networks: Vec<String>,
}

/// A token just made: the only time it is shown.
#[derive(Debug, Serialize, ToSchema)]
pub struct NewInstallToken {
    /// The token. Copy it now; Sentinel keeps only a hash.
    pub token: String,
    /// Where servers reach Sentinel, for the command that installs the agent:
    /// the address in the settings, or else the one this request used.
    pub address: Option<String>,
    #[serde(flatten)]
    pub details: InstallTokenView,
}

/// Install tokens, newest first; those that ended stay for 30 days.
#[utoipa::path(get, path = "/api/v2/agents/tokens", tag = "agents",
    responses((status = 200, body = [InstallTokenView]), (status = 403, body = super::ErrorBody)))]
pub async fn tokens(
    State(state): State<AppState>,
    caller: Caller,
) -> Result<Json<Vec<InstallTokenView>>, ApiError> {
    need(&caller)?;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let all = store::tokens(&mut conn, None).await.map_err(ApiError::internal)?;
    Ok(Json(all.into_iter().map(Into::into).collect()))
}

/// Makes an install token. Needs a recent second step.
#[utoipa::path(post, path = "/api/v2/agents/tokens", tag = "agents", request_body = InstallTokenRequest,
    responses((status = 201, body = NewInstallToken), (status = 403, body = super::ErrorBody),
              (status = 422, body = super::ErrorBody)))]
pub async fn create_token(
    State(state): State<AppState>,
    caller: Caller,
    client: Option<Extension<ClientInfo>>,
    ApiJson(body): ApiJson<InstallTokenRequest>,
) -> Result<(StatusCode, Json<NewInstallToken>), ApiError> {
    need(&caller)?;
    caller.require_recent_mfa()?;
    let wanted = tokens::Wanted {
        name: body.name,
        folder_id: body.folder_id,
        host_id: body.host_id,
        max_uses: body.max_uses.unwrap_or(1),
        hours: body.hours.unwrap_or(tokens::DEFAULT_HOURS),
        networks: body.networks,
    };
    let address = install::address(&state, client.as_ref().map(|Extension(c)| c))
        .await
        .map_err(ApiError::internal)?;
    let who = (&caller.actor(), &caller.origin());
    let (token, made) = tokens::create(&state.store, state.settings.keys(), &caller.access, &wanted, who)
        .await
        .map_err(agent_error)?;
    let made = NewInstallToken {
        token: token.to_string(),
        address,
        details: made.into(),
    };
    Ok((StatusCode::CREATED, Json(made)))
}

/// Takes a token back. Agents that came in with it stay.
#[utoipa::path(delete, path = "/api/v2/agents/tokens/{id}", tag = "agents",
    params(("id" = i64, Path, description = "Token id")),
    responses((status = 204), (status = 403, body = super::ErrorBody), (status = 404, body = super::ErrorBody)))]
pub async fn revoke_token(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    need(&caller)?;
    tokens::revoke(&state.store, id, (&caller.actor(), &caller.origin()))
        .await
        .map_err(agent_error)?;
    Ok(StatusCode::NO_CONTENT)
}
