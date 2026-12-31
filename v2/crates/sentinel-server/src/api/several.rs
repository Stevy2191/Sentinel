//! Add several hosts from a list (phase 4, E6): read the list, look at each
//! of its devices, try it out, and add them. Developer notes:
//! `v2/docs/dev/discovery.md`.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::net::{IpAddr, Ipv4Addr};
use std::time::Duration;

use axum::extract::State;
use axum::routing::post;
use axum::{Json, Router};
use sentinel_store::audit::{AuditEvent, Outcome};
use sentinel_store::{StoreError, discovery as store};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::PgConnection;
use tokio::sync::Semaphore;
use utoipa::ToSchema;

use super::auth::{Caller, field_error};
use super::devices::{DeviceFacts, ProfileName, to_try};
use super::found::{Names, in_words, named, refused};
use super::hosts::NewHostRequest;
use super::{ApiError, ApiJson, AppState};
use crate::access::{Permission, Scope};
use crate::credentials::{self, Named};
use crate::discovery::inbox::{FoundCheck, name_of};
use crate::discovery::probe::Task;
use crate::discovery::{ScanError, Scanner, policy};
use crate::folders::Folders;
use crate::hosts::Hosts;
use crate::labels::Labels;
use crate::services::Services;
use crate::several;
use crate::tools::targets;

/// Most hosts added in one request.
const AT_ONCE: usize = 100;
/// Devices looked at at the same time, for everyone together.
static LOOKS: Semaphore = Semaphore::const_new(8);

/// Routes nested at `/api/v2/hosts/several`.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/read", post(read))
        .route("/look", post(look))
        .route("/add", post(add))
}

/// A list as typed, pasted or uploaded.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ListRequest {
    /// One address, name or small range on each line, or a CSV file with the
    /// columns name, address, site and labels. 500 hosts at most.
    pub text: String,
}

/// One host of the list.
#[derive(Debug, Serialize, ToSchema)]
pub struct ListedHost {
    /// Its line, from 1.
    pub line: usize,
    /// Its name, if the list has one.
    pub name: Option<String>,
    /// Its address, or its DNS name, or both.
    pub address: Option<String>,
    /// See `address`.
    pub dns_name: Option<String>,
    /// Where it goes: the site in the list, or the one with its network.
    pub folder: Option<Named>,
    /// Labels.
    pub labels: BTreeMap<String, String>,
    /// The host that has this address, DNS name or name already.
    pub host: Option<Named>,
    /// What is wrong with the line.
    pub error: Option<String>,
}

/// Folders in the scope, by what people call them: the path, or the
/// name when only one has it.
fn by_name(names: &Names, scope: &Scope) -> HashMap<String, Option<i64>> {
    let mut out: HashMap<String, Option<i64>> = HashMap::new();
    for (id, path) in &names.folders {
        if !scope.sees_folder(*id) {
            continue;
        }
        let last = path.rsplit(" / ").next().unwrap_or(path);
        if last != path {
            out.entry(last.to_lowercase())
                .and_modify(|e| *e = None)
                .or_insert(Some(*id));
        }
    }
    // A full path is never in doubt.
    for (id, path) in &names.folders {
        if scope.sees_folder(*id) {
            out.insert(path.to_lowercase(), Some(*id));
        }
    }
    out
}

/// The site with the smallest network that has an address.
fn site_of(sites: &[(i64, ipnet::IpNet)], address: &str) -> Option<i64> {
    let ip: IpAddr = address.parse().ok()?;
    let has = sites.iter().filter(|(_, n)| n.contains(&ip));
    has.max_by_key(|(id, n)| (n.prefix_len(), std::cmp::Reverse(*id)))
        .map(|(id, _)| *id)
}

/// Reads a list of hosts. Nothing is contacted or saved.
#[utoipa::path(post, path = "/api/v2/hosts/several/read", tag = "hosts", request_body = ListRequest,
    responses((status = 200, body = [ListedHost]), (status = 403, body = super::ErrorBody),
              (status = 422, description = "There is nothing in it, or too much", body = super::ErrorBody)))]
pub async fn read(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(body): ApiJson<ListRequest>,
) -> Result<Json<Vec<ListedHost>>, ApiError> {
    caller.require(Permission::InventoryEdit)?;
    let lines = several::read(&body.text).map_err(|why| field_error("text", &why))?;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let out = place(&mut conn, &caller.access.scope, lines).await;
    Ok(Json(out.map_err(ApiError::internal)?))
}

/// Finds what the lines of a list speak of: the site, and the host that is
/// here already.
pub(crate) async fn place(
    conn: &mut PgConnection,
    scope: &Scope,
    lines: Vec<several::Line>,
) -> Result<Vec<ListedHost>, StoreError> {
    let names = Names::load(&mut *conn).await?;
    let sites = store::site_networks(&mut *conn).await?;
    let addresses = store::host_addresses(&mut *conn).await?;
    let hosts = sentinel_store::hosts::list(&mut *conn).await?;
    let folders = by_name(&names, scope);
    let mut known: HashMap<String, usize> = HashMap::new();
    for (n, h) in hosts.iter().enumerate() {
        for text in [Some(&h.name), h.dns_name.as_ref()].into_iter().flatten() {
            known.insert(text.to_lowercase(), n);
        }
    }
    let by_id: HashMap<i64, usize> = hosts.iter().enumerate().map(|(n, h)| (h.id, n)).collect();
    let find = |l: &several::Line| {
        let by_address = l.address.as_ref().and_then(|a| addresses.get(a)?.into());
        let by_text = || {
            let said = [&l.dns_name, &l.name];
            said.into_iter()
                .flatten()
                .find_map(|t| known.get(&t.to_lowercase()).copied())
        };
        by_address
            .and_then(|id: &i64| by_id.get(id).copied())
            .or_else(by_text)
            .and_then(|n| hosts.get(n))
    };
    let out = lines
        .into_iter()
        .map(|l| {
            let host = find(&l).map(|h| {
                if scope.sees_folder(h.folder_id) {
                    Named {
                        id: h.id,
                        name: h.name.clone(),
                    }
                } else {
                    // That it exists is all they may know.
                    Named {
                        id: 0,
                        name: "A host at another site".to_owned(),
                    }
                }
            });
            let mut error = l.error;
            let folder = match l.site.as_deref().map(|s| (s, folders.get(&s.to_lowercase()))) {
                Some((_, Some(Some(id)))) => Some(*id),
                Some((s, found)) => {
                    let why = if found.is_some() {
                        format!("There is more than one {s}. Write its path, such as Texas / {s}.")
                    } else {
                        format!("There is no site or folder {s}.")
                    };
                    error.get_or_insert(why);
                    None
                }
                None => l
                    .address
                    .as_deref()
                    .and_then(|a| site_of(&sites, a))
                    .filter(|id| scope.sees_folder(*id)),
            };
            ListedHost {
                line: l.line,
                name: l.name,
                address: l.address,
                dns_name: l.dns_name,
                folder: folder.map(|id| named(&names.folders, id)),
                labels: l.labels,
                host,
                error,
            }
        })
        .collect();
    Ok(out)
}

/// One device to look at.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = SeveralLookRequest)]
pub struct LookRequest {
    /// An address or a DNS name.
    pub address: String,
    /// The folder it goes to: its credentials are tried.
    pub folder_id: i64,
    /// Other credentials to try, 6 at most.
    #[serde(default)]
    pub credential_ids: Vec<i64>,
    /// What to look for (a detection policy). Left out: everything.
    #[serde(default)]
    pub policy_id: Option<i64>,
}

/// What a device is, and what it can be watched for.
#[derive(Debug, Serialize, ToSchema)]
pub struct Looked {
    /// `found`; `silent`: nothing answers there; `unknown`: the name leads
    /// nowhere.
    pub result: String,
    /// What happened, in words.
    pub message: String,
    /// The address that was looked at.
    pub address: Option<String>,
    /// A name for the host.
    pub name: Option<String>,
    /// `device`, `network`, `ups` or `printer`.
    pub kind: String,
    /// Its profile, when it answers over SNMP.
    pub profile: Option<ProfileName>,
    /// What it says of itself over SNMP.
    pub facts: DeviceFacts,
    /// Why it could not be read over SNMP, when it answers but gives no
    /// data.
    pub snmp: Option<String>,
    /// The title of its web page.
    pub web: Option<String>,
    /// The credential it accepts.
    pub credential: Option<Named>,
    /// What can be watched.
    pub checks: Vec<FoundCheck>,
    /// The port that answers, for a device that does not answer to a ping.
    pub check_port: Option<u16>,
}

fn nothing(result: &str, message: String, address: Option<String>) -> Looked {
    Looked {
        result: result.to_owned(),
        message,
        address,
        name: None,
        kind: "device".to_owned(),
        profile: None,
        facts: BTreeMap::new().into(),
        snmp: None,
        web: None,
        credential: None,
        checks: Vec::new(),
        check_port: None,
    }
}

async fn task(conn: &mut PgConnection, id: Option<i64>) -> Result<Task, ApiError> {
    let every = || policy::LOOKS.iter().map(|l| l.key.to_owned()).collect();
    let Some(id) = id else {
        return Ok(Task {
            look_for: every(),
            watch: every(),
            nearby: false,
        });
    };
    let all = store::policies(conn).await.map_err(ApiError::internal)?;
    let of = all.into_iter().find(|p| p.id == id);
    let of = of.ok_or_else(|| field_error("policy_id", "This policy is gone. Choose another one."))?;
    Ok(Task {
        look_for: of.look_for,
        watch: of.watch,
        nearby: false,
    })
}

/// Looks at one device of a list: what it is, and what it can be watched
/// for. It only reads.
#[utoipa::path(post, path = "/api/v2/hosts/several/look", tag = "hosts", request_body = LookRequest,
    responses((status = 200, body = Looked), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody), (status = 422, body = super::ErrorBody)))]
pub async fn look(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(body): ApiJson<LookRequest>,
) -> Result<Json<Looked>, ApiError> {
    // As much as adding the host would take: that sends credentials too.
    caller.require(Permission::InventoryEdit)?;
    let address = body.address.trim();
    if address.is_empty() || address.len() > 253 || address.chars().any(char::is_whitespace) {
        return Err(field_error("address", "Enter an address or a DNS name."));
    }
    let scope = &caller.access.scope;
    let set = Folders::new(state.store.clone())
        .effective_settings(scope, body.folder_id)
        .await
        .map_err(super::folders::folder_error)?;
    let own = set
        .iter()
        .find(|s| s.key == credentials::SETTING)
        .map(|s| &s.value);
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let logins = to_try(&mut conn, scope, (body.folder_id, own), &body.credential_ids).await?;
    let task = task(&mut conn, body.policy_id).await?;
    drop(conn);
    let _slot = LOOKS.acquire().await.map_err(ApiError::internal)?;
    let ip = match sentinel_probes::resolve(address, Duration::from_secs(5)).await {
        Ok(ip) => ip,
        Err(e) => return Ok(Json(nothing("unknown", format!("{e}."), None))),
    };
    if targets::never(ip) {
        return Err(field_error("address", "Sentinel does not ask this address."));
    }
    let to = ip.to_string();
    let IpAddr::V4(v4) = ip.to_canonical() else {
        let why = "Sentinel cannot look at IPv6 addresses yet.".to_owned();
        return Ok(Json(nothing("silent", why, Some(to))));
    };
    let ids: Vec<i64> = logins.iter().map(|c| c.id).collect();
    let scanner = Scanner::new(
        state.store.clone(),
        state.settings.key_ring(),
        state.snmp.clone(),
        None,
    );
    let seen = one(&scanner, v4, body.folder_id, &ids, &task).await?;
    state
        .store
        .audit(
            &caller.actor(),
            &caller.origin(),
            &AuditEvent {
                action: "credential.detect",
                outcome: if seen.is_some() {
                    Outcome::Success
                } else {
                    Outcome::Failure
                },
                target: Some(("folder", &body.folder_id.to_string())),
                detail: json!({
                    "to": to,
                    "credential_id": seen.as_ref().and_then(|f| f.credential_id),
                    "tried": ids,
                }),
            },
        )
        .await
        .map_err(ApiError::internal)?;
    let Some(mut f) = seen else {
        let why = "Nothing answers at this address.".to_owned();
        return Ok(Json(nothing("silent", why, Some(to))));
    };
    let web = f.facts.remove("web");
    let snmp = f.facts.remove("snmp");
    f.facts.retain(|k, _| k != "ssh" && k != "description");
    let named = Some(name_of(&f)).filter(|n| *n != to);
    let ports = f.via.iter().any(|v| v == "ports");
    let port = f.services.iter().filter(|s| *s != policy::SNMP);
    let port = port.filter_map(|s| policy::find(s)).map(|l| l.port).next();
    Ok(Json(Looked {
        result: "found".to_owned(),
        message: "It answers.".to_owned(),
        address: Some(to),
        name: named,
        kind: f.kind,
        profile: f.profile.map(ProfileName::of),
        facts: f.facts.into(),
        snmp,
        web,
        credential: logins.into_iter().find(|c| Some(c.id) == f.credential_id),
        checks: serde_json::from_value(f.checks).unwrap_or_default(),
        check_port: port.filter(|_| ports),
    }))
}

async fn one(
    scanner: &Scanner,
    a: Ipv4Addr,
    folder: i64,
    ids: &[i64],
    task: &Task,
) -> Result<Option<store::Found>, ApiError> {
    scanner.one(a, folder, ids, task).await.map_err(|e| match e {
        ScanError::Not(why) => ApiError::Unavailable(why),
        ScanError::Store(e) => ApiError::internal(e),
    })
}

/// A host to add, with its labels.
#[derive(Debug, Deserialize, ToSchema)]
pub struct SeveralHost {
    /// The host.
    #[serde(flatten)]
    pub host: NewHostRequest,
    /// Labels.
    #[serde(default)]
    pub labels: BTreeMap<String, String>,
}

/// Hosts to add.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SeveralRequest {
    /// 100 at most.
    pub hosts: Vec<SeveralHost>,
    /// Only say what would happen: nothing is saved.
    #[serde(default)]
    pub dry_run: bool,
}

/// What became of one, in the order of the request.
#[derive(Debug, Serialize, ToSchema)]
pub struct SeveralResult {
    /// The new host; `null` in a dry run, and when it was not added.
    pub host: Option<Named>,
    /// So many services it gets.
    pub services: usize,
    /// Why it cannot be added.
    pub error: Option<String>,
}

/// Adds hosts with their services, each on its own: one that cannot be added
/// does not hold up the others. With `dry_run`, all is checked in the same
/// way and nothing is saved.
#[utoipa::path(post, path = "/api/v2/hosts/several/add", tag = "hosts", request_body = SeveralRequest,
    responses((status = 200, body = [SeveralResult]), (status = 400, body = super::ErrorBody),
              (status = 403, body = super::ErrorBody)))]
pub async fn add(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(body): ApiJson<SeveralRequest>,
) -> Result<Json<Vec<SeveralResult>>, ApiError> {
    caller.require(Permission::InventoryEdit)?;
    if body.hosts.is_empty() || body.hosts.len() > AT_ONCE {
        return Err(ApiError::BadRequest(format!("1 to {AT_ONCE} hosts at once.")));
    }
    let mut out = Vec::new();
    let mut names = HashSet::new();
    for h in body.hosts {
        // A dry run keeps nothing, so the database would not see this.
        if !names.insert(h.host.host.name.trim().to_lowercase()) && body.dry_run {
            out.push(SeveralResult {
                host: None,
                services: 0,
                error: Some("Another host in the list has this name.".to_owned()),
            });
            continue;
        }
        let made = make(&state, &caller, h, body.dry_run).await;
        out.push(match made {
            Ok((host, services)) => SeveralResult {
                host: (!body.dry_run).then_some(host),
                services,
                error: None,
            },
            Err(e) => SeveralResult {
                host: None,
                services: 0,
                error: Some(e?),
            },
        });
    }
    if out.iter().any(|r| r.host.is_some()) {
        super::services::nudge(&state).await;
    }
    Ok(Json(out))
}

/// Makes one host in a transaction of its own, and takes it back in a dry
/// run. Says why it cannot, or what broke.
async fn make(
    state: &AppState,
    caller: &Caller,
    h: SeveralHost,
    dry_run: bool,
) -> Result<(Named, usize), Result<String, ApiError>> {
    let broken = |e: sqlx::Error| Err(ApiError::internal(e));
    let maker = Services::new(state.store.clone(), state.settings.key_ring());
    let (actor, origin) = (caller.actor(), caller.origin());
    let mut tx = state.store.pool().begin().await.map_err(broken)?;
    let services = h.host.services;
    let (host, made) = Hosts::new(state.store.clone())
        .create_with_services_in(
            &mut tx,
            &caller.access,
            h.host.folder_id,
            &h.host.host.into(),
            ((&maker, &services), h.host.credential_id),
            (&actor, &origin),
        )
        .await
        .map_err(refused)?;
    if !h.labels.is_empty() {
        let labels: Vec<(String, String)> = h.labels.into_iter().collect();
        Labels::set_in(&mut tx, &caller.access.scope, host.id, &labels, &actor, &origin)
            .await
            .map_err(|e| in_words(super::tags::tag_error(e)))?;
    }
    if dry_run {
        tx.rollback().await.map_err(broken)?;
    } else {
        tx.commit().await.map_err(broken)?;
    }
    let host = Named {
        id: host.id,
        name: host.name,
    };
    Ok((host, made.len()))
}
