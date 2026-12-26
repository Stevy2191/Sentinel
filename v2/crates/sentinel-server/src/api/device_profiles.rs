//! `/api/v2/device-profiles`: what is known about kinds of devices, and
//! people's own profiles (phase 3, C6). Everyone reads; changing and trying
//! needs `settings.manage`. Developer notes: `v2/docs/dev/device-profiles.md`.

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use sentinel_profiles::format::{BuiltIn, Recommend};
use sentinel_profiles::{Library, Profile};
use sentinel_snmp::Limits;
use sentinel_store::audit::{self, AuditEvent, Outcome};
use sentinel_store::device_profiles::{self as store, OwnProfile};
use sentinel_store::snmp_devices;
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::sync::Semaphore;
use utoipa::ToSchema;

use super::auth::{Caller, field_error};
use super::devices::{Offer, ProfileName, offer};
use super::{ApiError, ApiJson, AppState};
use crate::access::Permission;
use crate::credentials;
use crate::devices::health::Health;
use crate::devices::profiles;

/// People's own profiles, at most.
const MOST: i64 = 200;
/// Hosts that a preview names.
const NAMED: usize = 50;
/// Tries at the same time.
static TRIES: Semaphore = Semaphore::const_new(2);
/// How long one takes at most.
const LONGEST: Duration = Duration::from_secs(25);

/// The routes.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/", get(list))
        .route("/preview", post(preview))
        .route("/test", post(test))
        .route("/{id}", get(read).put(save).delete(remove))
}

/// A device profile.
#[derive(Debug, Serialize, ToSchema)]
pub struct DeviceProfile {
    /// Its id, which never changes.
    pub id: String,
    /// Its name.
    pub name: String,
    /// What it is for.
    pub about: String,
    /// The profile it builds on.
    pub extends: Option<ProfileName>,
    /// Someone added it; otherwise it came with Sentinel.
    pub own: bool,
    /// No device gets it by itself: it is being tried out.
    pub hidden: bool,
    /// Which devices get it: any of these.
    pub matches: Vec<ProfileMatch>,
    /// How many hosts have it now.
    pub hosts: i64,
    /// Why it does not work. It is not used then.
    pub problem: Option<String>,
    /// Who saved it last.
    pub saved_by: Option<String>,
    /// When (Unix seconds).
    pub saved_at: Option<i64>,
}

/// Which devices get a profile: all that is given has to fit.
#[derive(Debug, Serialize, ToSchema)]
pub struct ProfileMatch {
    /// `sysObjectID` is this or below it.
    pub object_id: Option<String>,
    /// `sysDescr` contains this, in upper or lower case.
    pub description: Option<String>,
    /// The device has a value here.
    pub answers: Option<String>,
}

/// A device profile with all that is in it.
#[derive(Debug, Serialize, ToSchema)]
pub struct DeviceProfileDetail {
    /// The profile.
    #[serde(flatten)]
    pub profile: DeviceProfile,
    /// What it offers, with what it takes over from the one it builds on.
    pub checks: Vec<ProfileCheck>,
    /// The file (YAML), for export or as the start of a copy.
    pub source: String,
}

/// Something that can be watched on devices with this profile.
#[derive(Debug, Serialize, ToSchema)]
pub struct ProfileCheck {
    /// Its id in the profile.
    pub id: String,
    /// Its name; `{label}` stands for which one.
    pub name: String,
    /// Metric; empty for what Sentinel reads in its own way.
    pub metric: String,
    /// Unit.
    pub unit: String,
    /// `watch`, `graph` or `offer`.
    pub recommend: String,
    /// `{"high": {"warning": 80, "critical": 90}, "low": null, "for_minutes": 5}`
    #[schema(value_type = Option<Object>)]
    pub thresholds: Option<serde_json::Value>,
    /// The state comes from the device itself, not from a number.
    pub states: bool,
    /// `answers`, `restart`, `ports`, `sensors`, `printer` or `supplies`, for
    /// what Sentinel reads in its own way.
    pub built_in: Option<String>,
    /// What is asked for.
    pub reads: Vec<String>,
}

/// A profile that is not saved yet.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ProfileFile {
    /// The file (YAML), 64 KB at most.
    pub source: String,
    /// No device gets it by itself. It can be tried on a host.
    #[serde(default)]
    pub hidden: bool,
}

/// What a file would do.
#[derive(Debug, Serialize, ToSchema)]
pub struct ProfilePreview {
    /// Its id.
    pub id: String,
    /// Its name.
    pub name: String,
    /// What it is for, as it says.
    pub about: String,
    /// It takes the place of one of people's own with this id.
    pub replaces: bool,
    /// Which devices get it.
    pub matches: Vec<ProfileMatch>,
    /// What it reads. A file can only read, it has no commands.
    pub checks: Vec<ProfileCheck>,
    /// Hosts that would get it (50 at most), and what they have now.
    pub hosts: Vec<ProfileHost>,
    /// How many hosts would get it.
    pub hosts_total: i64,
    /// Some devices are told by what they answer (`answers`). Which ones is
    /// only known after the next look at them.
    pub more_possible: bool,
}

/// A host in a preview.
#[derive(Debug, Serialize, ToSchema)]
pub struct ProfileHost {
    /// The host.
    pub id: i64,
    /// Its name.
    pub name: String,
    /// The profile it has now.
    pub profile: Option<ProfileName>,
}

/// Try a profile on a host.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ProfileTest {
    /// The host. Its device has to have answered over SNMP before.
    pub host_id: i64,
    /// A saved profile, or ...
    pub id: Option<String>,
    /// ... a file that is not saved.
    pub source: Option<String>,
}

/// What a profile gets from a device.
#[derive(Debug, Serialize, ToSchema)]
pub struct ProfileTestReply {
    /// The device answered to the end.
    pub ok: bool,
    /// How it went.
    pub message: String,
    /// What it gave. A check of the profile that is not here has nothing to
    /// read on this device.
    pub values: Vec<Offer>,
}

fn recommend(r: Recommend) -> &'static str {
    match r {
        Recommend::Watch => "watch",
        Recommend::Graph => "graph",
        Recommend::Offer => "offer",
    }
}

fn matches(p: &Profile) -> Vec<ProfileMatch> {
    p.matches
        .iter()
        .map(|m| ProfileMatch {
            object_id: m.object_id.as_ref().map(ToString::to_string),
            description: m.description.clone(),
            answers: m.answers.as_ref().map(ToString::to_string),
        })
        .collect()
}

fn checks(p: &Profile) -> Vec<ProfileCheck> {
    p.checks
        .iter()
        .map(|(id, c)| ProfileCheck {
            id: id.clone(),
            name: c.name.clone(),
            metric: c.metric.clone(),
            unit: c.unit.clone(),
            recommend: recommend(c.recommend).to_owned(),
            thresholds: c.thresholds.map(|t| json!(t)),
            states: c.snmp.as_ref().is_some_and(|r| !r.states.is_empty()),
            built_in: c.built_in.map(|b| {
                match b {
                    BuiltIn::Answers => "answers",
                    BuiltIn::Restart => "restart",
                    BuiltIn::Ports => "ports",
                    BuiltIn::DefaultRoute => "default_route",
                    BuiltIn::FortinetTunnels => "tunnels",
                    BuiltIn::CiscoIpSla => "ip_sla",
                    BuiltIn::CiscoQos => "qos",
                    BuiltIn::Sensors | BuiltIn::CiscoSensors => "sensors",
                    BuiltIn::PrinterState => "printer",
                    BuiltIn::PrinterSupplies | BuiltIn::BrotherSupplies => "supplies",
                }
                .to_owned()
            }),
            reads: c
                .snmp
                .iter()
                .flat_map(|r| r.oids())
                .map(ToString::to_string)
                .collect(),
        })
        .collect()
}

fn view(p: &Profile, library: &Library, own: Option<&OwnProfile>, hosts: i64) -> DeviceProfile {
    DeviceProfile {
        id: p.id.clone(),
        name: p.name.clone(),
        about: p.about.clone(),
        extends: p.extends.clone().map(|id| ProfileName {
            name: library.get(&id).map_or_else(|| id.clone(), |p| p.name.clone()),
            id,
        }),
        own: own.is_some(),
        hidden: own.is_some_and(|o| o.hidden),
        matches: matches(p),
        hosts,
        problem: None,
        saved_by: own.map(|o| o.saved_by.clone()),
        saved_at: own.map(|o| o.saved_at),
    }
}

/// People's own that does not work, as far as it can be shown.
fn broken(own: &OwnProfile, problem: String, hosts: i64) -> DeviceProfile {
    DeviceProfile {
        id: own.id.clone(),
        name: own.id.clone(),
        about: String::new(),
        extends: None,
        own: true,
        hidden: own.hidden,
        matches: Vec::new(),
        hosts,
        problem: Some(problem),
        saved_by: Some(own.saved_by.clone()),
        saved_at: Some(own.saved_at),
    }
}

/// Every profile, and how many of the hosts that the caller sees have each.
async fn all(state: &AppState, caller: &Caller) -> Result<(Vec<DeviceProfile>, Vec<OwnProfile>), ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let own = store::list(&mut conn).await.map_err(ApiError::internal)?;
    let mut count: BTreeMap<String, i64> = BTreeMap::new();
    for h in store::hosts(&mut conn).await.map_err(ApiError::internal)? {
        if let (Some(p), true) = (h.profile, caller.access.scope.sees_folder(h.folder_id)) {
            *count.entry(p).or_default() += 1;
        }
    }
    let hosts = |id: &str| count.get(id).copied().unwrap_or_default();
    let (library, wrong) = profiles::with(&own);
    let mut out: Vec<DeviceProfile> = library
        .all()
        .map(|(p, shipped)| {
            let mine = own.iter().find(|o| !shipped && o.id == p.id);
            view(p, &library, mine, hosts(&p.id))
        })
        .collect();
    for o in &own {
        if out.iter().any(|p| p.own && p.id == o.id) {
            continue;
        }
        let why = wrong.iter().find(|b| b.id == o.id).map(|b| b.error.clone());
        out.push(broken(
            o,
            why.unwrap_or_else(|| "It cannot be read.".to_owned()),
            hosts(&o.id),
        ));
    }
    out.sort_by_key(|p| p.name.to_lowercase());
    Ok((out, own))
}

/// All device profiles, by name.
#[utoipa::path(get, path = "/api/v2/device-profiles", tag = "device-profiles",
    responses((status = 200, body = [DeviceProfile]), (status = 401, body = super::ErrorBody)))]
pub async fn list(
    State(state): State<AppState>,
    caller: Caller,
) -> Result<Json<Vec<DeviceProfile>>, ApiError> {
    Ok(Json(all(&state, &caller).await?.0))
}

/// A device profile with its file.
#[utoipa::path(get, path = "/api/v2/device-profiles/{id}", tag = "device-profiles",
    params(("id" = String, Path, description = "The profile's id")),
    responses((status = 200, body = DeviceProfileDetail), (status = 404, body = super::ErrorBody)))]
pub async fn read(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<String>,
) -> Result<Json<DeviceProfileDetail>, ApiError> {
    let (all, own) = all(&state, &caller).await?;
    // One of people's own that shares its id with one that ships is broken;
    // it is shown, so that it can be put right.
    let profile = all
        .into_iter()
        .filter(|p| p.id == id)
        .max_by_key(|p| p.own)
        .ok_or_else(not_found)?;
    let source = if profile.own {
        own.iter().find(|o| o.id == id).map(|o| o.source.clone())
    } else {
        Library::shipped_source(&id).map(ToOwned::to_owned)
    };
    let (library, _) = profiles::with(&own);
    let checks = library.get(&id).filter(|_| profile.problem.is_none()).map(checks);
    Ok(Json(DeviceProfileDetail {
        checks: checks.unwrap_or_default(),
        source: source.unwrap_or_default(),
        profile,
    }))
}

fn not_found() -> ApiError {
    ApiError::NotFound("The profile was not found.".to_owned())
}

/// Puts a file among people's own. Returns the library with it and its id;
/// an error when it does not work, or when another one would stop to.
pub(super) fn tried(own: &[OwnProfile], source: &str, hidden: bool) -> Result<(Library, String), ApiError> {
    let wrong = |e: String| field_error("source", &e);
    // By itself first: that names what is wrong best.
    let id = sentinel_profiles::library::id_of(source).map_err(|e| wrong(e.to_string()))?;
    let mut next: Vec<OwnProfile> = own.iter().filter(|o| o.id != id).cloned().collect();
    let (_, before) = profiles::with(own);
    next.push(OwnProfile {
        id: id.clone(),
        source: source.to_owned(),
        hidden,
        saved_by: String::new(),
        saved_at: 0,
    });
    let (library, after) = profiles::with(&next);
    if let Some(b) = after.iter().find(|b| b.id == id) {
        return Err(wrong(format!("{}.", b.error.trim_end_matches('.'))));
    }
    if let Some(b) = after.iter().find(|b| !before.iter().any(|a| a.id == b.id)) {
        return Err(wrong(format!(
            "The profile {} builds on it and would not work any more: {}.",
            b.id,
            b.error.trim_end_matches('.')
        )));
    }
    Ok((library, id))
}

/// What a file would do, without saving it.
#[utoipa::path(post, path = "/api/v2/device-profiles/preview", tag = "device-profiles", request_body = ProfileFile,
    responses((status = 200, body = ProfilePreview), (status = 403, body = super::ErrorBody),
              (status = 422, description = "It does not work; `fields.source` says why", body = super::ErrorBody)))]
pub async fn preview(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(body): ApiJson<ProfileFile>,
) -> Result<Json<ProfilePreview>, ApiError> {
    caller.require(Permission::SettingsManage)?;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let own = store::list(&mut conn).await.map_err(ApiError::internal)?;
    let read = store::hosts(&mut conn).await.map_err(ApiError::internal)?;
    drop(conn);
    // As if it were not hidden: that is what the preview is for.
    let (library, id) = tried(&own, &body.source, false)?;
    let p = library.get(&id).ok_or_else(not_found)?;
    let hosts: Vec<ProfileHost> = read
        .into_iter()
        .filter(|h| caller.access.scope.sees_folder(h.folder_id))
        .filter(|h| {
            let object = h.object_id.as_deref().and_then(|o| o.parse().ok());
            let text = h.description.as_deref().unwrap_or_default();
            library
                .pick(object.as_ref(), text, &[])
                .is_some_and(|got| got.profile.id == id)
        })
        .map(|h| ProfileHost {
            id: h.id,
            name: h.name,
            profile: h.profile.map(ProfileName::of),
        })
        .collect();
    Ok(Json(ProfilePreview {
        name: p.name.clone(),
        about: p.about.clone(),
        replaces: own.iter().any(|o| o.id == id),
        matches: matches(p),
        checks: checks(p),
        hosts_total: i64::try_from(hosts.len()).unwrap_or(i64::MAX),
        hosts: hosts.into_iter().take(NAMED).collect(),
        more_possible: p.matches.iter().any(|m| m.answers.is_some()),
        id,
    }))
}

/// Saves a profile, new or in place of the one with this id. Devices get it
/// at their next poll.
#[utoipa::path(put, path = "/api/v2/device-profiles/{id}", tag = "device-profiles", request_body = ProfileFile,
    params(("id" = String, Path, description = "The id that is in the file")),
    responses((status = 204), (status = 403, body = super::ErrorBody), (status = 409, body = super::ErrorBody),
              (status = 422, description = "It does not work; `fields.source` says why", body = super::ErrorBody)))]
pub async fn save(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<String>,
    ApiJson(body): ApiJson<ProfileFile>,
) -> Result<StatusCode, ApiError> {
    caller.require(Permission::SettingsManage)?;
    let mut tx = state.store.pool().begin().await.map_err(ApiError::internal)?;
    store::lock(&mut tx).await.map_err(ApiError::internal)?;
    let own = store::list(&mut tx).await.map_err(ApiError::internal)?;
    let (_, in_file) = tried(&own, &body.source, body.hidden)?;
    if in_file != id {
        return Err(field_error(
            "source",
            &format!(
                "The id in the file is {in_file}, not {id}. An id never changes: save it as a new profile."
            ),
        ));
    }
    let new = !own.iter().any(|o| o.id == id);
    if !store::save(
        &mut tx,
        (&id, &body.source),
        body.hidden,
        &caller.user.username,
        MOST,
    )
    .await
    .map_err(ApiError::internal)?
    {
        return Err(ApiError::Conflict(format!(
            "There are {MOST} own profiles already."
        )));
    }
    let action = if new {
        "device_profile.create"
    } else {
        "device_profile.update"
    };
    record(&mut tx, &caller, action, &id, json!({ "hidden": body.hidden })).await?;
    tx.commit().await.map_err(ApiError::internal)?;
    profiles::reload(&state.store).await.map_err(ApiError::internal)?;
    Ok(StatusCode::NO_CONTENT)
}

/// Deletes one of people's own. Its devices get the next best profile.
#[utoipa::path(delete, path = "/api/v2/device-profiles/{id}", tag = "device-profiles",
    params(("id" = String, Path, description = "The profile's id")),
    responses((status = 204), (status = 403, body = super::ErrorBody), (status = 404, body = super::ErrorBody),
              (status = 409, description = "Another profile builds on it", body = super::ErrorBody)))]
pub async fn remove(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    caller.require(Permission::SettingsManage)?;
    let mut tx = state.store.pool().begin().await.map_err(ApiError::internal)?;
    store::lock(&mut tx).await.map_err(ApiError::internal)?;
    let own = store::list(&mut tx).await.map_err(ApiError::internal)?;
    let (library, _) = profiles::with(&own);
    let above: Vec<&str> = library
        .all()
        .filter(|(p, _)| p.extends.as_deref() == Some(id.as_str()))
        .map(|(p, _)| p.name.as_str())
        .collect();
    if own.iter().any(|o| o.id == id) && !above.is_empty() {
        return Err(ApiError::Conflict(format!(
            "Other profiles build on it: {}.",
            above.join(", ")
        )));
    }
    if !store::delete(&mut tx, &id).await.map_err(ApiError::internal)? {
        return Err(if library.get(&id).is_some() {
            ApiError::Conflict("It came with Sentinel and cannot be deleted.".to_owned())
        } else {
            not_found()
        });
    }
    record(&mut tx, &caller, "device_profile.delete", &id, json!({})).await?;
    tx.commit().await.map_err(ApiError::internal)?;
    profiles::reload(&state.store).await.map_err(ApiError::internal)?;
    Ok(StatusCode::NO_CONTENT)
}

/// Reads a host's device as a profile says, and shows what comes back.
/// Nothing is kept.
#[utoipa::path(post, path = "/api/v2/device-profiles/test", tag = "device-profiles", request_body = ProfileTest,
    responses((status = 200, body = ProfileTestReply), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody),
              (status = 409, description = "The device never answered over SNMP", body = super::ErrorBody),
              (status = 422, body = super::ErrorBody),
              (status = 503, description = "Too many at once", body = super::ErrorBody)))]
pub async fn test(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(body): ApiJson<ProfileTest>,
) -> Result<Json<ProfileTestReply>, ApiError> {
    caller.require(Permission::SettingsManage)?;
    let _slot = TRIES.try_acquire().map_err(|_| {
        ApiError::Unavailable("Other tests are still running. Try again in a few seconds.".to_owned())
    })?;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    sentinel_store::hosts::get(&mut conn, body.host_id, false)
        .await
        .map_err(ApiError::internal)?
        .filter(|h| caller.access.scope.sees_folder(h.folder_id))
        .ok_or_else(|| ApiError::NotFound("The host was not found.".to_owned()))?;
    let (library, id) = match (&body.id, &body.source) {
        (Some(id), None) => (profiles::current(), id.clone()),
        (None, Some(source)) => {
            let own = store::list(&mut conn).await.map_err(ApiError::internal)?;
            let (library, id) = tried(&own, source, false)?;
            (Arc::new(library), id)
        }
        _ => return Err(field_error("source", "Give a profile's id or a file.")),
    };
    let profile = library.get(&id).ok_or_else(not_found)?;
    let credential = snmp_devices::credential(&mut conn, body.host_id)
        .await
        .map_err(ApiError::internal)?
        .ok_or_else(|| {
            ApiError::Conflict("The device of this host has not answered over SNMP yet.".to_owned())
        })?;
    let trial = credentials::trial(&mut conn, &state.settings, body.host_id, Some(credential), None)
        .await
        .map_err(super::credentials::error)?;
    audit::audit(
        &mut conn,
        &caller.actor(),
        &caller.origin(),
        &AuditEvent {
            action: "device_profile.test",
            outcome: Outcome::Success,
            target: Some(("host", &body.host_id.to_string())),
            detail: json!({ "profile": id }),
        },
    )
    .await
    .map_err(ApiError::internal)?;
    drop(conn);
    let address = sentinel_probes::resolve(&trial.to, Duration::from_secs(5))
        .await
        .map_err(|e| ApiError::Conflict(format!("{e}.")))?;
    let limits = Limits {
        deadline: LONGEST,
        ..Limits::quick()
    };
    let to = SocketAddr::new(address, trial.port);
    let (samples, error) = match state.snmp.device(to, &trial.login, limits).await {
        Ok(mut device) => {
            let (samples, done) = Health::default().read(&mut device, profile).await;
            (samples, done.err())
        }
        Err(e) => (Vec::new(), Some(e)),
    };
    let message = match &error {
        Some(e) => e.to_string(),
        None if samples.is_empty() => {
            "The device answered, but it has nothing of what this profile reads.".to_owned()
        }
        None => format!("{} gave {} values.", trial.name, samples.len()),
    };
    Ok(Json(ProfileTestReply {
        ok: error.is_none(),
        message,
        values: samples.iter().map(offer).collect(),
    }))
}

async fn record(
    conn: &mut sqlx::PgConnection,
    caller: &Caller,
    action: &str,
    id: &str,
    detail: serde_json::Value,
) -> Result<(), ApiError> {
    audit::audit(
        conn,
        &caller.actor(),
        &caller.origin(),
        &AuditEvent {
            action,
            outcome: Outcome::Success,
            target: Some(("device_profile", id)),
            detail,
        },
    )
    .await
    .map(|_| ())
    .map_err(ApiError::internal)
}
