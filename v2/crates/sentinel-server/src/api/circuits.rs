//! Internet lines and other links of a site (phase 3, F1). Who sees the
//! site sees them; changing them needs what changing the site needs.
//! Developer notes: `v2/docs/dev/redundancy.md`.

use std::collections::BTreeMap;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, put};
use axum::{Json, Router};
use sentinel_store::audit::{self, Change, ChangeAction};
use sentinel_store::circuits::{self, Circuit, CircuitFields, CircuitPort};
use sentinel_store::{StoreError, folders};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::PgConnection;
use utoipa::ToSchema;

use super::auth::Caller;
use super::{ApiError, ApiJson, AppState};
use crate::access::{Permission, Scope};

/// More links than any site has.
const MAX: i64 = 100;
/// 10 Tb/s: more than anyone orders.
const MAX_BPS: i64 = 10_000_000_000_000;

/// Routes merged into `/api/v2`.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/folders/{id}/circuits", get(list).post(create))
        .route("/circuits", get(choices))
        .route("/circuits/{id}", put(update).delete(remove))
}

/// Where a circuit is plugged in.
#[derive(Debug, Serialize, ToSchema)]
pub struct CircuitPortView {
    /// Port id.
    pub id: i64,
    /// Its name.
    pub name: String,
    /// Its device.
    pub host_id: i64,
    /// The name of that.
    pub host_name: String,
}

/// A circuit: an internet line, or a link to another site.
#[derive(Debug, Serialize, ToSchema)]
pub struct CircuitView {
    /// Id.
    pub id: i64,
    /// Name.
    pub name: String,
    /// Who it is bought from; empty for a line of one's own.
    pub provider: String,
    /// Circuit or account number.
    pub reference: String,
    /// Where to call when it is down.
    pub phone: String,
    /// `primary` or `backup`.
    pub used_for: String,
    /// `up`, `down`, `off` (the port is turned off on purpose) or `unknown`
    /// (no port chosen, or its device does not answer).
    pub state: String,
    /// Its port; `null` when none is chosen or you may not see its device.
    pub port: Option<CircuitPortView>,
    /// It has a port, on a device that you may not see.
    pub port_hidden: bool,
    /// The site at the other end; `null` for the internet, or one that you
    /// may not see.
    pub leads_to: Option<i64>,
    /// What was ordered toward the site (bits per second).
    pub down_bps: Option<i64>,
    /// And away from it, when that differs.
    pub up_bps: Option<i64>,
    /// What counts: what was ordered, else the speed of the port.
    pub speed_bps: Option<i64>,
    /// Bits per second into the port now.
    pub in_bps: Option<f64>,
    /// Bits per second out of the port now.
    pub out_bps: Option<f64>,
    /// How busy it is, in percent, in the busier direction.
    pub load_pct: Option<f64>,
    /// Notes.
    pub notes: String,
}

/// What to write down about a circuit.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CircuitRequest {
    /// 1 to 100 characters, one of a kind on the site.
    pub name: String,
    /// See the circuit.
    #[serde(default)]
    pub provider: String,
    /// See the circuit.
    #[serde(default)]
    pub reference: String,
    /// See the circuit.
    #[serde(default)]
    pub phone: String,
    /// `primary` or `backup`.
    pub used_for: String,
    /// The id of its port, on any device that you may see; `null` for none.
    #[serde(default)]
    pub port_id: Option<i64>,
    /// The site at the other end; `null` for the internet.
    #[serde(default)]
    pub leads_to: Option<i64>,
    /// See the circuit.
    #[serde(default)]
    pub down_bps: Option<i64>,
    /// See the circuit.
    #[serde(default)]
    pub up_bps: Option<i64>,
    /// Up to 2,000 characters.
    #[serde(default)]
    pub notes: String,
}

/// How a circuit is, from its port.
pub(crate) fn state(port: Option<&CircuitPort>) -> &'static str {
    match port {
        Some(p) if !p.known || p.gone => "unknown",
        Some(p) if p.admin_status == "down" => "off",
        Some(p) => match p.oper_status.as_str() {
            "up" | "dormant" => "up",
            "down" | "lower_layer_down" | "not_present" => "down",
            _ => "unknown",
        },
        None => "unknown",
    }
}

/// How busy, in percent: `in` is toward the site when the port is on a
/// device there, which is where a circuit is plugged in.
pub(super) fn load(f: &CircuitFields, p: &CircuitPort) -> Option<f64> {
    let down = f.down_bps.or(p.speed_bps).filter(|b| *b > 0)?;
    let up = f.up_bps.unwrap_or(down);
    #[allow(clippy::cast_precision_loss)]
    let part = |rate: Option<f64>, of: i64| rate.map(|r| r / of as f64 * 100.0);
    let busier = [part(p.in_bps, down), part(p.out_bps, up)]
        .into_iter()
        .flatten()
        .reduce(f64::max)?;
    Some((busier * 10.0).round() / 10.0)
}

fn view(caller: &Caller, c: Circuit) -> CircuitView {
    let state = state(c.port.as_ref());
    let seen = |p: &CircuitPort| caller.access.scope.sees_folder(p.folder_id);
    let live = c.port.as_ref().filter(|_| matches!(state, "up" | "unknown"));
    CircuitView {
        id: c.id,
        state: state.to_owned(),
        leads_to: c.fields.leads_to.filter(|f| caller.access.scope.sees_folder(*f)),
        port_hidden: c.port.as_ref().is_some_and(|p| !seen(p)),
        speed_bps: c.fields.down_bps.or(c.port.as_ref().and_then(|p| p.speed_bps)),
        in_bps: live.and_then(|p| p.in_bps),
        out_bps: live.and_then(|p| p.out_bps),
        load_pct: live.and_then(|p| load(&c.fields, p)),
        port: c.port.as_ref().filter(|p| seen(p)).map(|p| CircuitPortView {
            id: p.id,
            name: p.name.clone(),
            host_id: p.host_id,
            host_name: p.host_name.clone(),
        }),
        name: c.fields.name,
        provider: c.fields.provider,
        reference: c.fields.reference,
        phone: c.fields.phone,
        used_for: c.fields.used_for,
        down_bps: c.fields.down_bps,
        up_bps: c.fields.up_bps,
        notes: c.fields.notes,
    }
}

/// The body as fields, or what is wrong with it.
fn fields(body: CircuitRequest) -> Result<CircuitFields, ApiError> {
    let mut wrong: BTreeMap<String, String> = BTreeMap::new();
    let mut no = |field: &str, why: String| {
        wrong.entry(field.to_owned()).or_insert(why);
    };
    let mut line = |field: &str, text: &str, max: usize| {
        let text = text.trim().to_owned();
        if text.chars().count() > max || text.chars().any(char::is_control) {
            no(field, format!("At most {max} characters, on one line."));
        }
        text
    };
    let name = line("name", &body.name, 100);
    let provider = line("provider", &body.provider, 100);
    let reference = line("reference", &body.reference, 100);
    let phone = line("phone", &body.phone, 50);
    let notes = body.notes.trim().to_owned();
    if name.is_empty() {
        no("name", "Give it a name.".to_owned());
    }
    if notes.chars().count() > 2000 {
        no("notes", "At most 2,000 characters.".to_owned());
    }
    if !matches!(body.used_for.as_str(), "primary" | "backup") {
        no("used_for", "It is primary or backup.".to_owned());
    }
    for (field, bps) in [("down_bps", body.down_bps), ("up_bps", body.up_bps)] {
        if bps.is_some_and(|b| !(1..=MAX_BPS).contains(&b)) {
            no(field, "Between 1 bit/s and 10 Tb/s.".to_owned());
        }
    }
    if body.up_bps.is_some() && body.down_bps.is_none() {
        no("down_bps", "Give the speed toward the site as well.".to_owned());
    }
    if !wrong.is_empty() {
        return Err(ApiError::Validation(wrong));
    }
    Ok(CircuitFields {
        name,
        provider,
        reference,
        phone,
        used_for: body.used_for,
        down_bps: body.down_bps,
        up_bps: body.up_bps,
        interface_id: body.port_id,
        leads_to: body.leads_to,
        notes,
    })
}

fn not_found() -> ApiError {
    ApiError::NotFound("The circuit was not found.".to_owned())
}

fn taken(e: StoreError) -> ApiError {
    if e.unique_violation() == Some("circuits_name") {
        ApiError::Conflict("This site has a circuit with that name already.".to_owned())
    } else {
        ApiError::internal(e)
    }
}

/// Fails when the caller may not see this folder, or it is no site.
pub(super) async fn site(conn: &mut PgConnection, caller: &Caller, folder: i64) -> Result<(), ApiError> {
    let found = folders::get(conn, folder).await.map_err(ApiError::internal)?;
    match found.filter(|f| caller.access.scope.sees_folder(f.id)) {
        None => Err(ApiError::NotFound("The site was not found.".to_owned())),
        Some(f) if !f.is_site => Err(ApiError::Conflict(
            "This folder is not a site. Make it one in Folders and sites first.".to_owned(),
        )),
        Some(_) => Ok(()),
    }
}

/// A port that is new for a circuit has to be on a device the caller sees.
async fn port_is_seen(conn: &mut PgConnection, caller: &Caller, port: Option<i64>) -> Result<(), ApiError> {
    let Some(port) = port else { return Ok(()) };
    let host = circuits::port_host(conn, port)
        .await
        .map_err(ApiError::internal)?;
    if host.is_some_and(|(_, folder)| caller.access.scope.sees_folder(folder)) {
        return Ok(());
    }
    Err(super::auth::field_error("port_id", "There is no such port."))
}

/// The other end has to be another site that the caller sees.
async fn end_is_seen(
    conn: &mut PgConnection,
    caller: &Caller,
    from: i64,
    to: Option<i64>,
) -> Result<(), ApiError> {
    let Some(to) = to else { return Ok(()) };
    if to == from {
        return Err(super::auth::field_error("leads_to", "Choose another site."));
    }
    let found = folders::get(conn, to).await.map_err(ApiError::internal)?;
    if found.is_some_and(|f| f.is_site && caller.access.scope.sees_folder(f.id)) {
        return Ok(());
    }
    Err(super::auth::field_error("leads_to", "There is no such site."))
}

/// As the audit log has it.
fn logged(c: &Circuit) -> Value {
    let f = &c.fields;
    json!({
        "site": c.folder_id, "name": f.name, "provider": f.provider, "reference": f.reference, "phone": f.phone,
        "used_for": f.used_for, "down_bps": f.down_bps, "up_bps": f.up_bps, "notes": f.notes, "leads_to": f.leads_to,
        "port": c.port.as_ref().map(|p| format!("{} {}", p.host_name, p.name)),
    })
}

async fn one(conn: &mut PgConnection, folder: i64, id: i64) -> Result<Circuit, ApiError> {
    let all = circuits::list(conn, Some(folder), Some(id))
        .await
        .map_err(ApiError::internal)?;
    all.into_iter().next().ok_or_else(not_found)
}

async fn record(
    conn: &mut PgConnection,
    caller: &Caller,
    id: i64,
    action: ChangeAction,
    (before, after): (Option<Value>, Option<Value>),
) -> Result<(), ApiError> {
    let change = Change {
        object_type: "circuit",
        object_id: &id.to_string(),
        action,
        before,
        after,
    };
    audit::record_change(conn, &caller.actor(), &caller.origin(), &change)
        .await
        .map_err(ApiError::internal)?;
    Ok(())
}

/// A circuit to choose.
#[derive(Debug, Serialize, ToSchema)]
pub struct CircuitChoice {
    /// Id.
    pub id: i64,
    /// Name.
    pub name: String,
    /// Name of its site.
    pub site: String,
    /// The device it is plugged into, when you may see it.
    pub host_id: Option<i64>,
}

/// The circuits of every site you may see.
#[utoipa::path(get, path = "/api/v2/circuits", tag = "folders",
    responses((status = 200, body = [CircuitChoice]), (status = 401, body = super::ErrorBody)))]
pub async fn choices(
    State(state): State<AppState>,
    caller: Caller,
) -> Result<Json<Vec<CircuitChoice>>, ApiError> {
    let scope = &caller.access.scope;
    let folders: Option<Vec<i64>> = match scope {
        Scope::All => None,
        Scope::Folders { visible, .. } => Some(visible.iter().copied().collect()),
    };
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let all = circuits::choices(&mut conn, folders.as_deref())
        .await
        .map_err(ApiError::internal)?;
    let view = |c: circuits::Choice| CircuitChoice {
        id: c.id,
        name: c.name,
        site: c.site,
        host_id: c
            .host_id
            .filter(|_| c.host_folder_id.is_some_and(|f| scope.sees_folder(f))),
    };
    Ok(Json(all.into_iter().map(view).collect()))
}

/// The circuits of a site and how they are, the primary ones first.
#[utoipa::path(get, path = "/api/v2/folders/{id}/circuits", tag = "folders",
    params(("id" = i64, Path, description = "Id of the site")),
    responses((status = 200, body = [CircuitView]), (status = 404, body = super::ErrorBody),
              (status = 409, description = "The folder is no site", body = super::ErrorBody)))]
pub async fn list(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<Json<Vec<CircuitView>>, ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    site(&mut conn, &caller, id).await?;
    let all = circuits::list(&mut conn, Some(id), None)
        .await
        .map_err(ApiError::internal)?;
    Ok(Json(all.into_iter().map(|c| view(&caller, c)).collect()))
}

/// Adds a circuit to a site.
#[utoipa::path(post, path = "/api/v2/folders/{id}/circuits", tag = "folders", request_body = CircuitRequest,
    params(("id" = i64, Path, description = "Id of the site")),
    responses((status = 201, body = CircuitView), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody),
              (status = 409, description = "The name is taken, or the folder is no site", body = super::ErrorBody),
              (status = 422, body = super::ErrorBody)))]
pub async fn create(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
    ApiJson(body): ApiJson<CircuitRequest>,
) -> Result<(StatusCode, Json<CircuitView>), ApiError> {
    caller.require_everywhere(Permission::InventoryEdit)?;
    let mut tx = state.store.pool().begin().await.map_err(ApiError::internal)?;
    site(&mut tx, &caller, id).await?;
    let fields = fields(body)?;
    port_is_seen(&mut tx, &caller, fields.interface_id).await?;
    end_is_seen(&mut tx, &caller, id, fields.leads_to).await?;
    let new = circuits::insert(&mut tx, id, &fields, MAX)
        .await
        .map_err(taken)?
        .ok_or_else(|| ApiError::Conflict(format!("A site has at most {MAX} circuits.")))?;
    let c = one(&mut tx, id, new).await?;
    record(
        &mut tx,
        &caller,
        new,
        ChangeAction::Create,
        (None, Some(logged(&c))),
    )
    .await?;
    tx.commit().await.map_err(ApiError::internal)?;
    Ok((StatusCode::CREATED, Json(view(&caller, c))))
}

/// The circuit as it is, locked, when the caller sees its site.
async fn locked(conn: &mut PgConnection, caller: &Caller, id: i64) -> Result<Circuit, ApiError> {
    let folder = circuits::site(conn, id)
        .await
        .map_err(ApiError::internal)?
        .filter(|f| caller.access.scope.sees_folder(*f))
        .ok_or_else(not_found)?;
    one(conn, folder, id).await
}

/// Changes a circuit. Everything is replaced by what is given, except that a
/// port on a device that you may not see stays when `port_id` is `null`.
#[utoipa::path(put, path = "/api/v2/circuits/{id}", tag = "folders", request_body = CircuitRequest,
    params(("id" = i64, Path, description = "Circuit id")),
    responses((status = 200, body = CircuitView), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody), (status = 409, body = super::ErrorBody),
              (status = 422, body = super::ErrorBody)))]
pub async fn update(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
    ApiJson(body): ApiJson<CircuitRequest>,
) -> Result<Json<CircuitView>, ApiError> {
    caller.require_everywhere(Permission::InventoryEdit)?;
    let mut tx = state.store.pool().begin().await.map_err(ApiError::internal)?;
    let was = locked(&mut tx, &caller, id).await?;
    let mut fields = fields(body)?;
    let hidden = |p: &&CircuitPort| !caller.access.scope.sees_folder(p.folder_id);
    if let (None, Some(p)) = (fields.interface_id, was.port.as_ref().filter(hidden)) {
        fields.interface_id = Some(p.id);
    }
    if fields.interface_id != was.fields.interface_id {
        port_is_seen(&mut tx, &caller, fields.interface_id).await?;
    }
    if fields.leads_to.is_none() {
        // One that the caller does not see stays.
        fields.leads_to = was
            .fields
            .leads_to
            .filter(|f| !caller.access.scope.sees_folder(*f));
    } else if fields.leads_to != was.fields.leads_to {
        end_is_seen(&mut tx, &caller, was.folder_id, fields.leads_to).await?;
    }
    circuits::update(&mut tx, id, &fields).await.map_err(taken)?;
    let now = one(&mut tx, was.folder_id, id).await?;
    let change = (Some(logged(&was)), Some(logged(&now)));
    record(&mut tx, &caller, id, ChangeAction::Update, change).await?;
    tx.commit().await.map_err(ApiError::internal)?;
    Ok(Json(view(&caller, now)))
}

/// Deletes a circuit.
#[utoipa::path(delete, path = "/api/v2/circuits/{id}", tag = "folders",
    params(("id" = i64, Path, description = "Circuit id")),
    responses((status = 204), (status = 403, body = super::ErrorBody), (status = 404, body = super::ErrorBody)))]
pub async fn remove(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    caller.require_everywhere(Permission::InventoryEdit)?;
    let mut tx = state.store.pool().begin().await.map_err(ApiError::internal)?;
    let was = locked(&mut tx, &caller, id).await?;
    circuits::delete(&mut tx, id).await.map_err(ApiError::internal)?;
    record(
        &mut tx,
        &caller,
        id,
        ChangeAction::Delete,
        (Some(logged(&was)), None),
    )
    .await?;
    tx.commit().await.map_err(ApiError::internal)?;
    Ok(StatusCode::NO_CONTENT)
}
