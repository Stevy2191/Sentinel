//! `/api/v2/wall-jacks`: which switch port is patched to which wall jack
//! (phase 4, F2). Developer notes: `v2/docs/dev/wall-jacks.md`.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use axum::extract::rejection::QueryRejection;
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use sentinel_store::audit::{self, Change, ChangeAction};
use sentinel_store::hosts::{self, Host};
use sentinel_store::jacks::{self as store, Jack};
use sentinel_store::{StoreError, discovery, maps};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::PgConnection;
use utoipa::{IntoParams, ToSchema};

use super::auth::{Caller, field_error};
use super::ports::PortRef;
use super::status::HostRef;
use super::{ApiError, ApiJson, AppState};
use crate::access::Permission;
use crate::connections::jacks::{self as rules, Ports};
use crate::devices::neighbors::short;

/// Largest list (bytes).
const MAX_LIST: usize = 4 * 1024 * 1024;
/// Most lines of each kind in one answer.
const MOST_SHOWN: usize = 500;

/// What the audit log calls a whole list; one jack has the id of its port.
const LIST: &str = "list";

/// The routes.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/", get(list).post(import))
        .route("/read", post(read))
        .route("/{port}", put(set))
        .layer(DefaultBodyLimit::max(MAX_LIST))
}

/// A wall jack. One of the two can be empty, never both.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct WallJack {
    /// The room, as people call it.
    pub room: String,
    /// What is written on the jack.
    pub jack: String,
}

/// A wall jack and the port it is patched to.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct JackView {
    /// The switch.
    pub host: HostRef,
    /// Its port.
    pub port: PortRef,
    /// The room, as people call it.
    pub room: String,
    /// What is written on the jack.
    pub jack: String,
}

impl From<Jack> for JackView {
    fn from(j: Jack) -> Self {
        Self {
            host: HostRef {
                id: j.host_id,
                name: j.host,
            },
            port: PortRef {
                id: j.port_id,
                name: j.port,
            },
            room: j.room,
            jack: j.jack,
        }
    }
}

/// Which wall jacks.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct JackParams {
    /// Only those of this switch.
    pub host: Option<i64>,
}

/// A list, as typed, pasted or uploaded.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct JackList {
    /// A table with the columns switch, port, room and jack, with commas,
    /// semicolons or tabs between them. At most 20,000 lines.
    pub text: String,
    /// The list is complete for the switches in it: jacks that it does not
    /// have are forgotten.
    #[serde(default)]
    pub complete: bool,
}

/// A line of a list that is new, changes something or cannot be used.
#[derive(Debug, Serialize, ToSchema)]
pub struct ReadJack {
    /// Its line, from 1.
    pub line: usize,
    /// The switch as written, or its name in Sentinel.
    pub switch: String,
    /// The port as written, or as the switch calls it.
    pub port: String,
    /// The room.
    pub room: String,
    /// What is written on the jack.
    pub jack: String,
    /// What was written down for this port before.
    pub was: Option<WallJack>,
    /// Why this line cannot be used.
    pub error: Option<String>,
}

/// What a list would change.
#[derive(Debug, Serialize, ToSchema)]
pub struct ReadJacks {
    /// Lines that cannot be used first, then those that change something, at
    /// most 500 of each.
    pub lines: Vec<ReadJack>,
    /// How many jacks are new.
    pub new: usize,
    /// How many change.
    pub changed: usize,
    /// How many stay as they are.
    pub same: usize,
    /// How many jacks of these switches are not in the list.
    pub missing: usize,
    /// How many lines cannot be used.
    pub wrong: usize,
}

/// What an import did.
#[derive(Debug, Serialize, ToSchema)]
pub struct SavedJacks {
    /// Jacks that are new.
    pub new: usize,
    /// Jacks that changed.
    pub changed: usize,
    /// Jacks that were forgotten.
    pub forgotten: usize,
}

/// The hosts that the caller sees, by what people call them.
struct Switches {
    hosts: HashMap<i64, Host>,
    addresses: BTreeMap<String, i64>,
    names: HashMap<String, Vec<i64>>,
    short: HashMap<String, Vec<i64>>,
}

impl Switches {
    async fn load(conn: &mut PgConnection, caller: &Caller) -> Result<Self, StoreError> {
        let mut out = Self {
            hosts: HashMap::new(),
            addresses: discovery::host_addresses(conn).await?,
            names: HashMap::new(),
            short: HashMap::new(),
        };
        for h in hosts::list(conn).await? {
            if !caller.access.scope.sees_folder(h.folder_id) {
                continue;
            }
            let said: BTreeSet<String> = [Some(&h.name), h.dns_name.as_ref()]
                .into_iter()
                .flatten()
                .map(|n| n.trim().to_lowercase())
                .collect();
            for name in &said {
                out.names.entry(name.clone()).or_default().push(h.id);
            }
            for name in said.iter().map(|n| short(n)).collect::<BTreeSet<_>>() {
                out.short.entry(name).or_default().push(h.id);
            }
            out.hosts.insert(h.id, h);
        }
        Ok(out)
    }

    fn find(&self, text: &str) -> Result<&Host, String> {
        if text.is_empty() {
            return Err("The switch is missing.".to_owned());
        }
        let name = text.to_lowercase();
        let ids = self.names.get(&name).or_else(|| self.short.get(&short(&name)));
        let ids = match (ids, self.addresses.get(&name)) {
            (Some(ids), _) => ids.as_slice(),
            (None, Some(id)) => std::slice::from_ref(id),
            (None, None) => &[],
        };
        match ids {
            [id] => self.hosts.get(id),
            [] => None,
            _ => return Err(format!("More than one host could be {text}.")),
        }
        .ok_or_else(|| format!("There is no host {text} in Sentinel."))
    }
}

/// What a list says, beside what is written down.
#[derive(Default)]
struct Plan {
    wrong: Vec<ReadJack>,
    changes: Vec<ReadJack>,
    save: Vec<(i64, String, String)>,
    same: usize,
    /// Ports of the switches in the list whose jack it does not have.
    missing: Vec<i64>,
}

async fn plan(conn: &mut PgConnection, caller: &Caller, text: &str) -> Result<Plan, ApiError> {
    let rows = rules::read(text).map_err(|why| field_error("text", &why))?;
    let switches = Switches::load(conn, caller).await.map_err(ApiError::internal)?;
    let mut ports: HashMap<i64, Ports> = HashMap::new();
    for p in store::ports(conn).await.map_err(ApiError::internal)? {
        ports.entry(p.host_id).or_default().push(p);
    }
    let was: HashMap<i64, Jack> = store::list(conn)
        .await
        .map_err(ApiError::internal)?
        .into_iter()
        .map(|j| (j.port_id, j))
        .collect();
    let mut out = Plan::default();
    let mut lines: HashMap<i64, usize> = HashMap::new();
    let mut named: BTreeSet<i64> = BTreeSet::new();
    for r in rows {
        let host = switches.find(&r.switch);
        let port = match &host {
            Ok(h) => {
                named.insert(h.id);
                match ports.get(&h.id) {
                    Some(all) => all.find(&r.port).map(|p| (p.id, p.name.clone())),
                    None => Err(format!("Sentinel does not know the ports of {}.", h.name)),
                }
            }
            Err(why) => Err(why.clone()),
        };
        // Most lists have the free ports, too.
        if r.room.is_empty() && r.jack.is_empty() {
            continue;
        }
        let (switch, port_name) = (host.map_or(r.switch, |h| h.name.clone()), r.port);
        let port = port.and_then(|(id, name)| match lines.insert(id, r.line) {
            Some(n) => Err(format!("{name} is on line {n} already.")),
            None => Ok((id, name)),
        });
        let too_long = rules::wrong(&r.room).or_else(|| rules::wrong(&r.jack));
        let mut view = ReadJack {
            line: r.line,
            switch,
            port: port_name,
            room: r.room,
            jack: r.jack,
            was: None,
            error: too_long.or_else(|| port.as_ref().err().cloned()),
        };
        let Some((id, name)) = port.ok().filter(|_| view.error.is_none()) else {
            out.wrong.push(view);
            continue;
        };
        view.port = name;
        view.was = was.get(&id).map(|w| WallJack {
            room: w.room.clone(),
            jack: w.jack.clone(),
        });
        if view
            .was
            .as_ref()
            .is_some_and(|w| w.room == view.room && w.jack == view.jack)
        {
            out.same += 1;
        } else {
            out.save.push((id, view.room.clone(), view.jack.clone()));
            out.changes.push(view);
        }
    }
    out.missing = was
        .values()
        .filter(|w| named.contains(&w.host_id) && !lines.contains_key(&w.port_id))
        .map(|w| w.port_id)
        .collect();
    Ok(out)
}

/// The wall jacks on switches that the caller may see.
#[utoipa::path(get, path = "/api/v2/wall-jacks", tag = "devices", params(JackParams),
    responses((status = 200, body = [JackView]), (status = 400, body = super::ErrorBody)))]
pub async fn list(
    State(state): State<AppState>,
    caller: Caller,
    params: Result<Query<JackParams>, QueryRejection>,
) -> Result<Json<Vec<JackView>>, ApiError> {
    let Query(p) = params.map_err(|e| ApiError::BadRequest(e.body_text()))?;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let all = store::list(&mut conn).await.map_err(ApiError::internal)?;
    let seen = all
        .into_iter()
        .filter(|j| p.host.is_none_or(|h| h == j.host_id) && caller.access.scope.sees_folder(j.folder_id));
    Ok(Json(seen.map(JackView::from).collect()))
}

/// Reads a list of wall jacks and says what it would change. Nothing is saved.
#[utoipa::path(post, path = "/api/v2/wall-jacks/read", tag = "devices", request_body = JackList,
    responses((status = 200, body = ReadJacks), (status = 403, body = super::ErrorBody),
              (status = 422, description = "Nobody can tell its columns, or there is too much", body = super::ErrorBody)))]
pub async fn read(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(body): ApiJson<JackList>,
) -> Result<Json<ReadJacks>, ApiError> {
    caller.require_everywhere(Permission::InventoryEdit)?;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let mut plan = plan(&mut conn, &caller, &body.text).await?;
    let changed = plan.changes.iter().filter(|c| c.was.is_some()).count();
    let (new, wrong) = (plan.changes.len() - changed, plan.wrong.len());
    plan.changes.truncate(MOST_SHOWN);
    let mut lines = plan.wrong;
    lines.truncate(MOST_SHOWN);
    lines.extend(plan.changes);
    Ok(Json(ReadJacks {
        lines,
        new,
        changed,
        same: plan.same,
        missing: plan.missing.len(),
        wrong,
    }))
}

/// Saves a list of wall jacks. Lines that cannot be used are left out.
#[utoipa::path(post, path = "/api/v2/wall-jacks", tag = "devices", request_body = JackList,
    responses((status = 200, body = SavedJacks), (status = 403, body = super::ErrorBody),
              (status = 422, description = "Nobody can tell its columns, or there is too much", body = super::ErrorBody)))]
pub async fn import(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(body): ApiJson<JackList>,
) -> Result<Json<SavedJacks>, ApiError> {
    caller.require_everywhere(Permission::InventoryEdit)?;
    let mut tx = state.store.pool().begin().await.map_err(ApiError::internal)?;
    let plan = plan(&mut tx, &caller, &body.text).await?;
    let changed = plan.changes.iter().filter(|c| c.was.is_some()).count();
    let done = SavedJacks {
        new: plan.changes.len() - changed,
        changed,
        forgotten: if body.complete { plan.missing.len() } else { 0 },
    };
    store::save(&mut tx, &plan.save)
        .await
        .map_err(ApiError::internal)?;
    if body.complete {
        store::forget(&mut tx, &plan.missing)
            .await
            .map_err(ApiError::internal)?;
    }
    if done.new + done.changed + done.forgotten > 0 {
        let after = json!({ "name": "A list of wall jacks", "new": done.new, "changed": done.changed, "forgotten": done.forgotten });
        record(&mut tx, &caller, LIST, (None, Some(after))).await?;
    }
    tx.commit().await.map_err(ApiError::internal)?;
    Ok(Json(done))
}

/// Writes down the wall jack of one port. With both texts empty it is
/// forgotten.
#[utoipa::path(put, path = "/api/v2/wall-jacks/{port}", tag = "devices", request_body = WallJack,
    params(("port" = i64, Path, description = "Port id")),
    responses((status = 204), (status = 403, body = super::ErrorBody), (status = 404, body = super::ErrorBody),
              (status = 422, body = super::ErrorBody)))]
pub async fn set(
    State(state): State<AppState>,
    caller: Caller,
    Path(port): Path<i64>,
    ApiJson(body): ApiJson<WallJack>,
) -> Result<StatusCode, ApiError> {
    let (room, jack) = (body.room.trim().to_owned(), body.jack.trim().to_owned());
    let wrong: BTreeMap<String, String> = [("room", &room), ("jack", &jack)]
        .into_iter()
        .filter_map(|(field, text)| Some((field.to_owned(), rules::wrong(text)?)))
        .collect();
    if !wrong.is_empty() {
        return Err(ApiError::Validation(wrong));
    }
    caller.require(Permission::InventoryEdit)?;
    let mut tx = state.store.pool().begin().await.map_err(ApiError::internal)?;
    let ports = maps::ports(&mut tx, &[port]).await.map_err(ApiError::internal)?;
    let not_found = || ApiError::NotFound("The port was not found.".to_owned());
    let of = ports.first().ok_or_else(not_found)?;
    match caller
        .require_on_host(&state.store, Permission::InventoryEdit, of.host_id)
        .await
    {
        Err(ApiError::NotFound(_)) => return Err(not_found()),
        other => other?,
    }
    let was = store::of_ports(&mut tx, &[port])
        .await
        .map_err(ApiError::internal)?;
    let view = |room: &str, jack: &str| json!({ "name": of.name, "host_id": of.host_id, "room": room, "jack": jack });
    let before = was.first().map(|(_, room, jack)| view(room, jack));
    let after = (!room.is_empty() || !jack.is_empty()).then(|| view(&room, &jack));
    if before == after {
        return Ok(StatusCode::NO_CONTENT);
    }
    let saved = if after.is_some() {
        store::save(&mut tx, &[(port, room, jack)]).await
    } else {
        store::forget(&mut tx, &[port]).await
    };
    saved.map_err(ApiError::internal)?;
    record(&mut tx, &caller, &port.to_string(), (before, after)).await?;
    tx.commit().await.map_err(ApiError::internal)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn record(
    conn: &mut PgConnection,
    caller: &Caller,
    id: &str,
    (before, after): (Option<Value>, Option<Value>),
) -> Result<(), ApiError> {
    let action = match (&before, &after) {
        (Some(_), None) => ChangeAction::Delete,
        (None, Some(_)) => ChangeAction::Create,
        _ => ChangeAction::Update,
    };
    let change = Change {
        object_type: "wall_jacks",
        object_id: id,
        action,
        before,
        after,
    };
    audit::record_change(conn, &caller.actor(), &caller.origin(), &change)
        .await
        .map_err(ApiError::internal)?;
    Ok(())
}
