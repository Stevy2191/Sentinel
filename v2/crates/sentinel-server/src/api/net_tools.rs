//! `/api/v2/tools`: the network tools (phase 4, F3). Developer notes:
//! `v2/docs/dev/network-tools.md`.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::net::IpAddr;
use std::time::Duration;

use axum::extract::rejection::QueryRejection;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use sentinel_store::audit::{AuditEvent, Outcome};
use sentinel_store::tool_runs::{self, Meant, NewRun, Run, Which};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::PgConnection;
use tokio::sync::oneshot;
use utoipa::{IntoParams, ToSchema};

use super::auth::Caller;
use super::status::HostRef;
use super::{ApiError, ApiJson, AppState};
use crate::access::Permission;
use crate::connections::maker;
use crate::settings::SettingDef;
use crate::tools::found::Found;
use crate::tools::job::{self, Options, Tool};
use crate::tools::run::Whom;
use crate::tools::targets::{self, Targets};
use crate::tools::{CannotStart, Ended};

const PAGE: i64 = 50;
const MOST_MACS: usize = 200;

/// Routes nested under `/api/v2/tools`.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/runs", get(list).post(start))
        .route("/runs/{id}", get(read))
        .route("/runs/{id}/stop", post(stop))
        .route("/makers", get(makers))
}

/// A tool to run.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ToolAsk {
    /// Which.
    pub tool: Tool,
    /// A host in Sentinel, an address or a DNS name. For a DNS lookup the
    /// name to look up, or an address for PTR.
    pub target: String,
    /// How it runs.
    #[serde(default)]
    pub options: Options,
}

/// A run, briefly.
#[derive(Debug, Serialize, ToSchema)]
pub struct ToolRun {
    /// Id.
    pub id: i64,
    /// `ping`, `mtr`, `traceroute`, `dns`, `ports` or `certificate`.
    pub tool: String,
    /// `running`, `done`, `stopped`, `failed`, or `interrupted` when
    /// Sentinel was stopped meanwhile.
    pub status: String,
    /// Who started it.
    pub by: String,
    /// The caller started it.
    pub mine: bool,
    /// Where it ran: `server`.
    pub from: String,
    /// As it was typed.
    pub target: String,
    /// The address that was asked.
    pub address: Option<String>,
    /// The host it belongs to, when the caller may see it.
    pub host: Option<HostRef>,
    /// How it ran.
    #[schema(value_type = Options)]
    pub options: Value,
    /// What came of it in a few words.
    pub summary: String,
    /// Why it failed.
    pub error: Option<String>,
    /// Unix seconds.
    pub started_at: i64,
    /// Unix seconds; null while it runs.
    pub finished_at: Option<i64>,
}

/// A run and what it found, so far.
#[derive(Debug, Serialize, ToSchema)]
pub struct ToolRunDetails {
    /// The run.
    pub run: ToolRun,
    /// What it found.
    #[schema(value_type = Option<Found>)]
    pub found: Option<Value>,
    /// Hosts in Sentinel among the addresses it found.
    pub hosts: BTreeMap<String, HostRef>,
}

/// The run that was started.
#[derive(Debug, Serialize, ToSchema)]
pub struct ToolStarted {
    /// Its id.
    pub id: i64,
}

/// Which runs to list.
#[derive(Debug, Deserialize, IntoParams)]
#[serde(deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct RunParams {
    /// Only this tool.
    pub tool: Option<Tool>,
    /// Only with this in the target, the address or the name of the person.
    pub q: Option<String>,
    /// Only those before the run with this id.
    pub before: Option<i64>,
}

/// Runs, the newest first.
#[derive(Debug, Serialize, ToSchema)]
pub struct ToolRuns {
    /// At most 50.
    pub items: Vec<ToolRun>,
    /// There are older ones.
    pub more: bool,
}

/// MAC addresses to look up.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct MakerParams {
    /// MAC addresses in any form, or their first 6 characters, separated by
    /// spaces, commas or new lines.
    pub q: String,
}

/// Who made a device.
#[derive(Debug, Serialize, ToSchema)]
pub struct MacMaker {
    /// As it was typed.
    pub asked: String,
    /// `3c:22:fb:9a:10:4e`, or its first half; null when it is no MAC
    /// address.
    pub mac: Option<String>,
    /// Who made it; null when the first half is on no list.
    pub maker: Option<String>,
    /// The device made its address up, as phones do on Wi-Fi.
    pub made_up: bool,
    /// It stands for many devices at once (multicast), or all of them.
    pub group: bool,
}

/// What a run asks.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Aim {
    address: IpAddr,
    /// The DNS name, for the certificate.
    name: Option<String>,
    host_id: Option<i64>,
}

fn field(name: &str, text: impl Into<String>) -> ApiError {
    ApiError::Validation(BTreeMap::from([(name.to_owned(), text.into())]))
}

/// The hosts with one of these names or addresses on which the caller may
/// use tools.
async fn own_hosts(state: &AppState, caller: &Caller, texts: &[String]) -> Result<Vec<Meant>, ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let mut all = tool_runs::hosts_called(&mut conn, texts)
        .await
        .map_err(ApiError::internal)?;
    all.retain(|h| caller.access.scope.sees_folder(h.folder_id));
    if !all.is_empty() && !caller.access.can_everywhere(Permission::ToolsUse) {
        let members = crate::host_groups::HostGroups::membership(&mut conn)
            .await
            .map_err(ApiError::internal)?;
        all.retain(|h| caller.access.allows_host(Permission::ToolsUse, h.id, &members));
    }
    Ok(all)
}

async fn resolve(name: &str) -> Result<IpAddr, String> {
    sentinel_probes::resolve(name, Duration::from_secs(5))
        .await
        .map(|ip| ip.to_canonical())
        .map_err(|e| format!("{e}."))
}

/// Finds out whom to ask and whether the caller may: hosts on which they may
/// use tools always, and anything else with the permission everywhere. A tool
/// that connects to services needs the target in Settings, too. The name is
/// looked up here and once: what was checked is what is asked.
async fn aim(state: &AppState, caller: &Caller, typed: &str, tool: Tool, of: &str) -> Result<Aim, ApiError> {
    let text = typed.trim_start_matches('[').trim_end_matches(']').to_lowercase();
    let typed_ip = text.parse::<IpAddr>().ok().map(|ip| ip.to_canonical());
    let text = typed_ip.map_or(text, |ip| ip.to_string());
    let hosts = own_hosts(state, caller, std::slice::from_ref(&text)).await?;
    // A host by its name; by an address or a DNS name, that is what is asked.
    let by_name = hosts.iter().find(|h| h.name.to_lowercase() == text);
    let name = match (typed_ip, by_name) {
        (Some(_), _) => None,
        (None, Some(h)) => h.dns_name.clone(),
        (None, None) => crate::hosts::dns_name(Some(&text))
            .map_err(|_| field(of, "Enter a host, an address or a DNS name."))?,
    };
    let stored = by_name
        .and_then(|h| h.address.as_deref())
        .and_then(|a| a.parse::<IpAddr>().ok());
    let address = match (typed_ip.or(stored), &name) {
        (Some(ip), _) => ip,
        (None, Some(name)) => resolve(name).await.map_err(|e| field(of, e))?,
        (None, None) => return Err(field(of, "This host has no address or DNS name.")),
    };
    let host = match hosts.first() {
        Some(h) => Some(by_name.unwrap_or(h).id),
        None => own_hosts(state, caller, &[address.to_string()])
            .await?
            .first()
            .map(|h| h.id),
    };
    if targets::never(address) {
        return Err(field(
            of,
            format!("{address} is an address that tools never ask."),
        ));
    }
    if host.is_none() {
        if caller.require_all_sites(Permission::ToolsUse).is_err() {
            return Err(field(
                of,
                "You can use tools on your hosts, and this is none of them.",
            ));
        }
        if address.is_loopback() {
            return Err(field(of, "That is the Sentinel server itself."));
        }
        if tool.connects() {
            let setting = SettingDef::find(targets::SETTING)
                .ok_or_else(|| ApiError::internal("the setting is not registered"))?;
            let list = state.settings.get(setting).await.map_err(ApiError::internal)?;
            let list = Targets::read(list.as_str().unwrap_or_default()).unwrap_or_default();
            if !list.has(name.as_deref().unwrap_or_default(), address) {
                return Err(field(
                    of,
                    "This tool only asks hosts in Sentinel, and what an administrator allows under Admin > Settings > Network tools.",
                ));
            }
        }
    }
    Ok(Aim {
        address,
        name,
        host_id: host,
    })
}

/// Writes a run, or that it was refused, to the audit log.
async fn note(
    state: &AppState,
    caller: &Caller,
    tool: Tool,
    host: Option<i64>,
    outcome: Outcome,
    detail: Value,
) -> Result<(), ApiError> {
    let id = host.map(|h| h.to_string());
    state
        .store
        .audit(
            &caller.actor(),
            &caller.origin(),
            &AuditEvent {
                action: tool.action(),
                outcome,
                target: id.as_deref().map(|id| ("host", id)),
                detail,
            },
        )
        .await
        .map_err(ApiError::internal)?;
    Ok(())
}

/// Checks, writes down and starts a run.
pub async fn begin(
    state: &AppState,
    caller: &Caller,
    ask: &ToolAsk,
) -> Result<(i64, oneshot::Receiver<Ended>), ApiError> {
    caller.require(Permission::ToolsUse)?;
    let typed = ask.target.trim();
    if typed.is_empty() || typed.chars().count() > 253 || typed.chars().any(char::is_control) {
        return Err(field("target", "Enter a host, an address or a DNS name."));
    }
    let (job, options) = job::job(ask.tool, &ask.options).map_err(|(f, why)| field(f, why))?;
    let options = serde_json::to_value(&options).unwrap_or_default();
    let aimed = if ask.tool == Tool::Dns {
        let name = crate::hosts::dns_name(Some(typed))
            .ok()
            .flatten()
            .or_else(|| typed.parse::<IpAddr>().ok().map(|ip| ip.to_string()))
            .ok_or_else(|| field("target", "Enter a DNS name, or an address for PTR."))?;
        match options["server"].as_str() {
            None => Ok((
                Whom {
                    address: None,
                    name: Some(name),
                },
                None,
            )),
            Some(server) => aim(state, caller, server, ask.tool, "server").await.map(|a| {
                let whom = Whom {
                    address: Some(a.address),
                    name: Some(name),
                };
                (whom, a.host_id)
            }),
        }
    } else {
        aim(state, caller, typed, ask.tool, "target").await.map(|a| {
            let whom = Whom {
                address: Some(a.address),
                name: a.name,
            };
            (whom, a.host_id)
        })
    };
    let (whom, host_id) = match aimed {
        Ok(a) => a,
        Err(e) => {
            let mut detail = json!({ "to": typed, "options": options });
            if let ApiError::Validation(why) = &e {
                detail["why"] = json!(why.values().next());
            }
            note(state, caller, ask.tool, None, Outcome::Denied, detail).await?;
            return Err(e);
        }
    };
    let new = NewRun {
        tool: ask.tool.key(),
        user_id: caller.user.id,
        user_name: &caller.user.username,
        target: typed,
        address: whom.address,
        host_id,
        options: &options,
    };
    let started = state
        .tools
        .start(&state.store, &new, job, whom)
        .await
        .map_err(|e| match e {
            CannotStart::TooMany(why) => ApiError::Unavailable(why.to_owned()),
            CannotStart::Store(e) => ApiError::internal(e),
        })?;
    let detail = json!({ "to": typed, "run": started.0, "options": options });
    note(state, caller, ask.tool, host_id, Outcome::Success, detail).await?;
    Ok(started)
}

/// Starts a tool on the Sentinel server.
#[utoipa::path(post, path = "/api/v2/tools/runs", tag = "tools", request_body = ToolAsk,
    responses((status = 201, body = ToolStarted),
              (status = 403, description = "Needs tools.use", body = super::ErrorBody),
              (status = 422, description = "The target or an option is not right, or not allowed", body = super::ErrorBody),
              (status = 503, description = "Too many tools running", body = super::ErrorBody)))]
pub async fn start(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(ask): ApiJson<ToolAsk>,
) -> Result<(StatusCode, Json<ToolStarted>), ApiError> {
    let (id, _) = begin(&state, &caller, &ask).await?;
    Ok((StatusCode::CREATED, Json(ToolStarted { id })))
}

/// Those who may use tools everywhere see the runs of everyone, and the
/// others their own.
fn whose(caller: &Caller) -> Result<Option<i64>, ApiError> {
    caller.require(Permission::ToolsUse)?;
    let all = caller.require_all_sites(Permission::ToolsUse).is_ok();
    Ok((!all).then_some(caller.user.id))
}

/// The run, when the caller may see it.
async fn seen(conn: &mut PgConnection, caller: &Caller, id: i64) -> Result<(Run, Option<Value>), ApiError> {
    let whose = whose(caller)?;
    tool_runs::get(conn, id)
        .await
        .map_err(ApiError::internal)?
        .filter(|(r, _)| whose.is_none() || r.user_id == whose)
        .ok_or_else(|| ApiError::NotFound("The run was not found.".to_owned()))
}

async fn views(conn: &mut PgConnection, caller: &Caller, runs: Vec<Run>) -> Result<Vec<ToolRun>, ApiError> {
    let ids: BTreeSet<i64> = runs.iter().filter_map(|r| r.host_id).collect();
    let ids: Vec<i64> = ids.into_iter().collect();
    let hosts: HashMap<i64, String> = sentinel_store::find::host_names(conn, &ids)
        .await
        .map_err(ApiError::internal)?
        .into_iter()
        .filter(|(_, _, folder)| caller.access.scope.sees_folder(*folder))
        .map(|(id, name, _)| (id, name))
        .collect();
    Ok(runs
        .into_iter()
        .map(|r| ToolRun {
            host: r.host_id.and_then(|id| {
                Some(HostRef {
                    id,
                    name: hosts.get(&id)?.clone(),
                })
            }),
            mine: r.user_id == Some(caller.user.id),
            id: r.id,
            tool: r.tool,
            status: r.status,
            by: r.user_name,
            from: r.ran_from,
            target: r.target,
            address: r.address,
            options: r.options,
            summary: r.summary,
            error: r.error,
            started_at: r.started_at,
            finished_at: r.finished_at,
        })
        .collect())
}

/// What was run, the newest first. Kept for 90 days.
#[utoipa::path(get, path = "/api/v2/tools/runs", tag = "tools", params(RunParams),
    responses((status = 200, body = ToolRuns),
              (status = 403, description = "Needs tools.use", body = super::ErrorBody)))]
pub async fn list(
    State(state): State<AppState>,
    caller: Caller,
    params: Result<Query<RunParams>, QueryRejection>,
) -> Result<Json<ToolRuns>, ApiError> {
    let Query(p) = params.map_err(|e| ApiError::BadRequest(e.body_text()))?;
    let which = Which {
        user_id: whose(&caller)?,
        tool: p.tool.map(Tool::key),
        text: p.q.as_deref().map(str::trim).filter(|q| !q.is_empty()),
        before: p.before,
    };
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let mut runs = tool_runs::list(&mut conn, which, PAGE + 1)
        .await
        .map_err(ApiError::internal)?;
    let most = usize::try_from(PAGE).unwrap_or(usize::MAX);
    let more = runs.len() > most;
    runs.truncate(most);
    let items = views(&mut conn, &caller, runs).await?;
    Ok(Json(ToolRuns { items, more }))
}

/// A run and what it found. While it runs, ask again for more.
#[utoipa::path(get, path = "/api/v2/tools/runs/{id}", tag = "tools",
    params(("id" = i64, Path, description = "Run")),
    responses((status = 200, body = ToolRunDetails),
              (status = 403, description = "Needs tools.use", body = super::ErrorBody),
              (status = 404, body = super::ErrorBody)))]
pub async fn read(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<Json<ToolRunDetails>, ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let (run, kept) = seen(&mut conn, &caller, id).await?;
    let found = kept.or_else(|| {
        let now = state.tools.found(id)?;
        serde_json::to_value(now).ok()
    });
    let mut addresses: BTreeSet<String> = run.address.iter().cloned().collect();
    let steps = found.as_ref().and_then(|f| f["steps"].as_array());
    for a in steps
        .into_iter()
        .flatten()
        .filter_map(|s| s["addresses"].as_array())
    {
        addresses.extend(a.iter().filter_map(Value::as_str).map(str::to_owned));
    }
    let addresses: Vec<String> = addresses.into_iter().collect();
    let hosts = tool_runs::hosts_called(&mut conn, &addresses)
        .await
        .map_err(ApiError::internal)?
        .into_iter()
        .filter(|h| caller.access.scope.sees_folder(h.folder_id))
        .filter_map(|h| {
            let (id, name) = (h.id, h.name);
            Some((h.address?, HostRef { id, name }))
        })
        .collect();
    let run = views(&mut conn, &caller, vec![run]).await?.remove(0);
    Ok(Json(ToolRunDetails { run, found, hosts }))
}

/// Stops a run and keeps what it found. People stop their own runs, and
/// those who may use tools everywhere also those of others.
#[utoipa::path(post, path = "/api/v2/tools/runs/{id}/stop", tag = "tools",
    params(("id" = i64, Path, description = "Run")),
    responses((status = 204, description = "It is over"),
              (status = 403, description = "Needs tools.use", body = super::ErrorBody),
              (status = 404, body = super::ErrorBody)))]
pub async fn stop(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    seen(&mut conn, &caller, id).await?;
    drop(conn);
    state.tools.stop(&state.store, id).await;
    Ok(StatusCode::NO_CONTENT)
}

/// Who made devices, by their MAC addresses. Asks nobody: the list is a part
/// of Sentinel.
#[utoipa::path(get, path = "/api/v2/tools/makers", tag = "tools", params(MakerParams),
    responses((status = 200, body = [MacMaker]), (status = 400, body = super::ErrorBody)))]
pub async fn makers(
    _caller: Caller,
    params: Result<Query<MakerParams>, QueryRejection>,
) -> Result<Json<Vec<MacMaker>>, ApiError> {
    let Query(p) = params.map_err(|e| ApiError::BadRequest(e.body_text()))?;
    Ok(Json(
        p.q.split(|c: char| c.is_whitespace() || matches!(c, ',' | ';'))
            .filter(|w| !w.is_empty())
            .take(MOST_MACS)
            .map(mac_maker)
            .collect(),
    ))
}

fn mac_maker(asked: &str) -> MacMaker {
    let digits: String = asked
        .chars()
        .filter(|c| !matches!(c, ':' | '-' | '.'))
        .collect::<String>()
        .to_lowercase();
    let whole = digits.len() == 12 || digits.len() == 6;
    let mac = (whole && digits.bytes().all(|b| b.is_ascii_hexdigit())).then(|| {
        digits
            .as_bytes()
            .chunks(2)
            .map(String::from_utf8_lossy)
            .collect::<Vec<_>>()
            .join(":")
    });
    let first = u8::from_str_radix(digits.get(..2).unwrap_or_default(), 16).unwrap_or(0);
    let group = mac.is_some() && first & 1 == 1;
    MacMaker {
        asked: asked.to_owned(),
        maker: mac.as_deref().and_then(maker::maker).map(str::to_owned),
        made_up: !group && mac.as_deref().is_some_and(maker::is_made_up),
        group,
        mac,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn makers_of_addresses_in_any_form() {
        let m = mac_maker("0006.5B10.2002");
        assert_eq!(m.mac.as_deref(), Some("00:06:5b:10:20:02"));
        assert_eq!(m.maker.as_deref(), Some("Dell Inc."));
        assert_eq!(mac_maker("00-06-5b").mac.as_deref(), Some("00:06:5b"));
        let phone = mac_maker("da:a1:19:00:00:01");
        assert!(phone.made_up && !phone.group);
        let all = mac_maker("ff:ff:ff:ff:ff:ff");
        assert!(all.group && !all.made_up);
        for no in ["hello", "00:06:5b:1", "é0065b"] {
            assert_eq!(mac_maker(no).mac, None, "{no}");
        }
    }
}
