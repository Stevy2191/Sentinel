//! `/api/v2/configs` and `/api/v2/hosts/{id}/config`: copies of the
//! configurations of network devices, and what they must have (phase 4, G3
//! and G4). Developer notes: `v2/docs/dev/config-backup.md`.
//!
//! Who sees a host sees its configuration with the secrets hidden. The text
//! as the device has it needs `configs.view` and a person, not an API token.

use std::collections::HashMap;
use std::time::Duration;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use sentinel_configs::{Hunk, diff};
use sentinel_store::audit::{AuditEvent, Outcome};
use sentinel_store::config_rules::{self, ConfigRule, RuleOutcome};
use sentinel_store::device_configs::{self as store, CopyHost, CopyRow};
use sentinel_store::ssh_keys;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::PgConnection;
use utoipa::{IntoParams, ToSchema};

use super::auth::{Caller, field_error};
use super::status::HostRef;
use super::{ApiError, ApiJson, AppState};
use crate::access::Permission;
use crate::configs::plan::{CopyState, Plans};
use crate::configs::rules::{self, FoundLine, RuleError, RuleInput, RuleState, is_for};
use crate::configs::{ConfigError, kept, wake};
use crate::host_groups::{GroupRef, HostGroups};
use crate::ingest::rfc3339;

/// Versions of one device in an answer.
const MOST_VERSIONS: i64 = 500;

/// Routes merged into `/api/v2/configs`.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/", get(list))
        .route("/copy", post(copy_all))
        .route("/changes", get(changes))
        .route("/rules", get(rule_list).post(rule_create))
        .route("/rules/{id}", put(rule_update).delete(rule_delete))
}

/// Routes of one host.
pub fn host_routes() -> Router<AppState> {
    Router::new()
        .route("/{id}/config", get(of_host))
        .route("/{id}/config/copy", post(copy_one))
        .route("/{id}/config/key", post(accept_key))
        .route("/{id}/config/{version}/changes", get(compare))
        .route("/{id}/config/{version}/text", get(text))
        .route("/{id}/config/{version}/original", post(original))
}

/// A rule that a device breaks.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct BrokenRule {
    /// Id.
    pub id: i64,
    /// Name.
    pub name: String,
}

/// How the copies of a device are doing.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct DeviceCopy {
    /// The host.
    pub host: HostRef,
    /// The folder it is in.
    pub folder: String,
    /// What it runs: `cisco_ios`, `fortigate`, `edgeswitch` or
    /// `fortiswitch`; null when Sentinel cannot copy it.
    pub system: Option<String>,
    /// How it is doing.
    pub state: CopyState,
    /// The last copy that worked (RFC 3339).
    pub copied_at: Option<String>,
    /// The last try.
    pub tried_at: Option<String>,
    /// Why the last try failed.
    pub error: Option<String>,
    /// The last change; null when it never changed.
    pub changed_at: Option<String>,
    /// How many versions there are.
    pub versions: i64,
    /// How many rules are for it.
    pub rules: usize,
    /// Those that it breaks.
    pub broken: Vec<BrokenRule>,
}

/// A configuration, each time it was another one.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct ConfigVersion {
    /// Id.
    pub id: i64,
    /// When it was seen first (RFC 3339).
    pub at: String,
    /// When it was seen last.
    pub seen_at: String,
    /// Lines.
    pub lines: i32,
    /// Lines that are new against the one before.
    pub added: i32,
    /// Lines that are gone.
    pub removed: i32,
    /// There is none before it.
    pub first: bool,
}

impl ConfigVersion {
    fn of(v: &store::Version, first: bool) -> Self {
        Self {
            id: v.id,
            at: rfc3339(v.at),
            seen_at: rfc3339(v.seen_at),
            lines: v.lines,
            added: v.added.unwrap_or(0),
            removed: v.removed.unwrap_or(0),
            first: first || v.added.is_none(),
        }
    }
}

/// How a device does with a rule.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct RuleResult {
    /// The rule.
    pub id: i64,
    /// Its name.
    pub name: String,
    /// What a device that breaks it is.
    pub state: RuleState,
    /// It meets it.
    pub ok: bool,
    /// Lines that must not be there.
    pub found: Vec<FoundLine>,
    /// Lines that are missing.
    pub missing: Vec<String>,
}

/// The identity of a device on SSH.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct DeviceKey {
    /// Such as `ssh-ed25519`.
    pub kind: String,
    /// `SHA256:...`.
    pub fingerprint: String,
    /// Since when (RFC 3339).
    pub since: String,
}

/// The copies of a device's configuration.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct HostConfig {
    /// How they are doing.
    #[serde(flatten)]
    pub copy: DeviceCopy,
    /// The versions, the newest first; at most 500.
    pub latest: Vec<ConfigVersion>,
    /// The rules that are for it.
    pub results: Vec<RuleResult>,
    /// The SSH key that is known.
    pub key: Option<DeviceKey>,
    /// Another one that it showed since. No password is sent until a person
    /// accepts it.
    pub new_key: Option<DeviceKey>,
}

/// Everything the lists are made of.
struct Around {
    plans: Plans,
    rows: HashMap<i64, CopyRow>,
    rules: Vec<ConfigRule>,
    results: HashMap<(i64, i64), RuleOutcome>,
}

impl Around {
    async fn load(conn: &mut PgConnection, host: Option<i64>) -> Result<Self, ApiError> {
        let hosts = host.map(|h| vec![h]);
        let rows = store::copies(&mut *conn, hosts.as_deref()).await;
        let results = config_rules::results(&mut *conn, host).await;
        Ok(Self {
            rows: rows
                .map_err(ApiError::internal)?
                .into_iter()
                .map(|r| (r.host_id, r))
                .collect(),
            results: results
                .map_err(ApiError::internal)?
                .into_iter()
                .map(|r| ((r.host_id, r.rule_id), r))
                .collect(),
            rules: config_rules::list(&mut *conn, None)
                .await
                .map_err(ApiError::internal)?,
            plans: Plans::load(conn).await.map_err(ApiError::internal)?,
        })
    }

    /// The rules that are for a device, with how it does. One that was not
    /// checked yet is left out.
    fn results_of(&self, host: i64, system: &str) -> Vec<(&ConfigRule, &RuleOutcome)> {
        let Some(facts) = self.plans.eval.facts(host) else {
            return Vec::new();
        };
        let mine = self.rules.iter().filter(|r| is_for(r, system, facts));
        mine.filter_map(|r| Some((r, self.results.get(&(host, r.id))?)))
            .collect()
    }

    fn device(&self, h: &CopyHost, newest: Option<&(store::Version, i64)>) -> DeviceCopy {
        let plan = self.plans.of(h.id);
        let row = self.rows.get(&h.id);
        let system = newest
            .map(|(v, _)| v.system.clone())
            .filter(|_| plan.system.is_none())
            .or(plan.system.map(|s| s.key().to_owned()));
        let results = newest.map_or_else(Vec::new, |(v, _)| self.results_of(h.id, &v.system));
        DeviceCopy {
            host: HostRef {
                id: h.id,
                name: h.name.clone(),
            },
            folder: h.folder.clone(),
            state: if h.enabled {
                plan.state(row, h.unmet)
            } else {
                CopyState::Off
            },
            system,
            copied_at: row.and_then(|r| r.worked_at).map(rfc3339),
            tried_at: row.and_then(|r| r.tried_at).map(rfc3339),
            error: row.filter(|r| !r.error.is_empty()).map(|r| r.error.clone()),
            changed_at: newest
                .filter(|(v, _)| v.added.is_some())
                .map(|(v, _)| rfc3339(v.at)),
            versions: newest.map_or(0, |(_, n)| *n),
            rules: results.len(),
            broken: results
                .iter()
                .filter(|(_, o)| !o.ok)
                .map(|(r, _)| BrokenRule {
                    id: r.id,
                    name: r.fields.name.clone(),
                })
                .collect(),
        }
    }
}

/// The devices whose configuration can be copied.
#[utoipa::path(get, path = "/api/v2/configs", tag = "configurations",
    responses((status = 200, body = [DeviceCopy]), (status = 401, body = super::ErrorBody)))]
pub async fn list(State(state): State<AppState>, caller: Caller) -> Result<Json<Vec<DeviceCopy>>, ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let around = Around::load(&mut conn, None).await?;
    let newest = store::newest(&mut conn).await.map_err(ApiError::internal)?;
    let newest: HashMap<i64, _> = newest.into_iter().map(|n| (n.0.host_id, n)).collect();
    let hosts = store::hosts(&mut conn).await.map_err(ApiError::internal)?;
    let all = hosts
        .iter()
        .filter(|h| caller.access.scope.sees_folder(h.folder_id))
        .map(|h| around.device(h, newest.get(&h.id)))
        .filter(|d| d.system.is_some());
    Ok(Json(all.collect()))
}

/// How many devices are copied now.
#[derive(Debug, Serialize, ToSchema)]
pub struct Asked {
    /// Devices.
    pub devices: usize,
}

/// Copies every device now that the caller may work on.
#[utoipa::path(post, path = "/api/v2/configs/copy", tag = "configurations",
    responses((status = 202, body = Asked), (status = 403, body = super::ErrorBody)))]
pub async fn copy_all(
    State(state): State<AppState>,
    caller: Caller,
) -> Result<(StatusCode, Json<Asked>), ApiError> {
    caller.require(Permission::ProblemsAct)?;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let around = Around::load(&mut conn, None).await?;
    let members = HostGroups::membership(&mut conn)
        .await
        .map_err(ApiError::internal)?;
    let hosts = store::hosts(&mut conn).await.map_err(ApiError::internal)?;
    let ids: Vec<i64> = hosts
        .iter()
        // One that a rule added is asked for the first time on its own page.
        .filter(|h| h.enabled && !h.unmet && caller.access.scope.sees_folder(h.folder_id))
        .filter(|h| caller.access.allows_host(Permission::ProblemsAct, h.id, &members))
        .filter(|h| {
            let state = around.plans.of(h.id).state(around.rows.get(&h.id), h.unmet);
            !matches!(state, CopyState::Off | CopyState::NoSignIn | CopyState::Running)
        })
        .map(|h| h.id)
        .collect();
    store::ask(&mut conn, &ids).await.map_err(ApiError::internal)?;
    wake();
    Ok((StatusCode::ACCEPTED, Json(Asked { devices: ids.len() })))
}

async fn host(conn: &mut PgConnection, caller: &Caller, id: i64) -> Result<CopyHost, ApiError> {
    super::ports::seen(&mut *conn, caller, id).await?;
    let one = store::hosts(conn).await.map_err(ApiError::internal)?;
    one.into_iter()
        .find(|h| h.id == id)
        .ok_or_else(|| ApiError::NotFound("The host is turned off.".to_owned()))
}

/// The copies of a device: how they are doing, its versions and the rules.
#[utoipa::path(get, path = "/api/v2/hosts/{id}/config", tag = "configurations",
    params(("id" = i64, Path, description = "Host id")),
    responses((status = 200, body = HostConfig), (status = 404, body = super::ErrorBody)))]
pub async fn of_host(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<Json<HostConfig>, ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let h = host(&mut conn, &caller, id).await?;
    let around = Around::load(&mut conn, Some(id)).await?;
    let versions = store::versions(&mut conn, id, MOST_VERSIONS)
        .await
        .map_err(ApiError::internal)?;
    let key = ssh_keys::get(&mut conn, id).await.map_err(ApiError::internal)?;
    let many = i64::try_from(versions.len()).unwrap_or(i64::MAX);
    let newest = versions.first().cloned().map(|v| (v, many));
    let results = newest
        .as_ref()
        .map_or_else(Vec::new, |(v, _)| around.results_of(id, &v.system));
    let last = versions.len().saturating_sub(1);
    let new_key = key.as_ref().and_then(|k| {
        Some(DeviceKey {
            kind: k.new_kind.clone()?,
            fingerprint: k.new_fingerprint.clone()?,
            since: rfc3339(k.new_seen_at?),
        })
    });
    Ok(Json(HostConfig {
        copy: around.device(&h, newest.as_ref()),
        latest: versions
            .iter()
            .enumerate()
            .map(|(i, v)| ConfigVersion::of(v, i == last && many < MOST_VERSIONS))
            .collect(),
        results: results
            .into_iter()
            .map(|(r, o)| RuleResult {
                id: r.id,
                name: r.fields.name.clone(),
                state: RuleState::parse(&r.fields.state),
                ok: o.ok,
                found: serde_json::from_value(o.found.clone()).unwrap_or_default(),
                missing: o.missing.clone(),
            })
            .collect(),
        key: key.map(|k| DeviceKey {
            kind: k.kind,
            fingerprint: k.fingerprint,
            since: rfc3339(k.first_seen_at),
        }),
        new_key,
    }))
}

/// How to copy a device now.
#[derive(Debug, Default, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CopyAsk {
    /// A credential of the caller's own to sign in with, instead of the
    /// shared ones.
    #[serde(default)]
    pub own_credential: Option<i64>,
    /// The fingerprint from an `unknown_device` answer: this device may get
    /// the caller's password.
    #[serde(default)]
    pub device_key: Option<String>,
}

/// Copies a device now. Without a body it signs in with the shared
/// credentials.
#[utoipa::path(post, path = "/api/v2/hosts/{id}/config/copy", tag = "configurations",
    request_body = Option<CopyAsk>,
    params(("id" = i64, Path, description = "Host id")),
    responses((status = 202, body = Asked), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody), (status = 409, body = super::ErrorBody)))]
pub async fn copy_one(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
    body: axum::body::Bytes,
) -> Result<(StatusCode, Json<Asked>), ApiError> {
    let how: CopyAsk = if body.is_empty() {
        CopyAsk::default()
    } else {
        serde_json::from_slice(&body).map_err(|_| {
            ApiError::BadRequest("The request body does not have the expected fields.".to_owned())
        })?
    };
    caller
        .require_on_host(&state.store, Permission::ProblemsAct, id)
        .await?;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let h = host(&mut conn, &caller, id).await?;
    let plans = Plans::load(&mut conn).await.map_err(ApiError::internal)?;
    let not_now = |why: &str| Err(ApiError::Conflict(why.to_owned()));
    if !h.enabled {
        return not_now("The host is paused.");
    }
    match plans.of(id).state(None, h.unmet) {
        CopyState::Off => return not_now("Sentinel does not copy the configuration of this host."),
        CopyState::NoSignIn if how.own_credential.is_none() => {
            return not_now("No SSH credential is meant for this host.");
        }
        _ => {}
    }
    if let Some(own) = how.own_credential {
        // Asking the device who it is takes a while.
        drop(conn);
        super::own_credentials::allow(&state, &caller, own, id, how.device_key.as_deref()).await?;
        let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
        store::ask_with(&mut conn, id, own)
            .await
            .map_err(ApiError::internal)?;
        super::own_credentials::note_copy(&state, &caller, id).await?;
    } else {
        store::ask(&mut conn, &[id]).await.map_err(ApiError::internal)?;
    }
    wake();
    Ok((StatusCode::ACCEPTED, Json(Asked { devices: 1 })))
}

/// The key a person looked at.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct AcceptKey {
    /// Its fingerprint, so that no other one is accepted by mistake.
    pub fingerprint: String,
}

/// Accepts another SSH key of a device, and copies it. Asks for a recent
/// second step: the next sign-in sends the password there.
#[utoipa::path(post, path = "/api/v2/hosts/{id}/config/key", tag = "configurations", request_body = AcceptKey,
    params(("id" = i64, Path, description = "Host id")),
    responses((status = 204, description = "Accepted"), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody), (status = 409, body = super::ErrorBody)))]
pub async fn accept_key(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
    ApiJson(body): ApiJson<AcceptKey>,
) -> Result<StatusCode, ApiError> {
    caller.require_all_sites(Permission::CredentialsManage)?;
    caller.require_person()?;
    let mut tx = state.store.pool().begin().await.map_err(ApiError::internal)?;
    host(&mut tx, &caller, id).await?;
    let before = ssh_keys::accept(&mut tx, id, &body.fingerprint)
        .await
        .map_err(ApiError::internal)?
        .ok_or_else(|| ApiError::Conflict("The device shows another key by now. Look again.".to_owned()))?;
    let event = AuditEvent {
        action: "ssh.key_accepted",
        outcome: Outcome::Success,
        target: Some(("host", &id.to_string())),
        detail: json!({ "before": before, "fingerprint": body.fingerprint }),
    };
    sentinel_store::audit::audit(&mut tx, &caller.actor(), &caller.origin(), &event)
        .await
        .map_err(ApiError::internal)?;
    store::ask(&mut tx, &[id]).await.map_err(ApiError::internal)?;
    tx.commit().await.map_err(ApiError::internal)?;
    wake();
    Ok(StatusCode::NO_CONTENT)
}

fn cannot(e: ConfigError) -> ApiError {
    match e {
        ConfigError::Store(e) => ApiError::internal(e),
        e => ApiError::Conflict(e.to_string()),
    }
}

async fn one(conn: &mut PgConnection, host: i64, version: i64) -> Result<store::Kept, ApiError> {
    store::kept(conn, host, Some(version))
        .await
        .map_err(ApiError::internal)?
        .ok_or_else(|| ApiError::NotFound("This copy was not found.".to_owned()))
}

/// Runs what can take a moment for a large firewall.
async fn beside<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, ConfigError> + Send + 'static,
) -> Result<T, ApiError> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(ApiError::internal)?
        .map_err(cannot)
}

/// Compared with which one.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct From {
    /// An earlier version; without it, the one before.
    pub from: Option<i64>,
}

/// What is different between two versions. Secrets are hidden.
#[derive(Debug, Serialize, ToSchema)]
pub struct ConfigDiff {
    /// The earlier one; null when there is none.
    pub from: Option<ConfigVersion>,
    /// The later one.
    pub to: ConfigVersion,
    /// The changes, from top to bottom.
    pub hunks: Vec<Hunk>,
}

/// Compares a version with the one before, or with another.
#[utoipa::path(get, path = "/api/v2/hosts/{id}/config/{version}/changes", tag = "configurations",
    params(("id" = i64, Path, description = "Host id"), ("version" = i64, Path, description = "Version id"), From),
    responses((status = 200, body = ConfigDiff), (status = 404, body = super::ErrorBody),
              (status = 409, body = super::ErrorBody)))]
pub async fn compare(
    State(state): State<AppState>,
    caller: Caller,
    Path((id, version)): Path<(i64, i64)>,
    Query(from): Query<From>,
) -> Result<Json<ConfigDiff>, ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    super::ports::seen(&mut conn, &caller, id).await?;
    let to = one(&mut conn, id, version).await?;
    let before = store::before(&mut conn, id, version)
        .await
        .map_err(ApiError::internal)?;
    let from = match from.from.or(before) {
        Some(f) => Some(one(&mut conn, id, f).await?),
        None => None,
    };
    let all = store::versions(&mut conn, id, i64::MAX)
        .await
        .map_err(ApiError::internal)?;
    drop(conn);
    let view = |of: i64| {
        let i = all.iter().position(|v| v.id == of)?;
        Some(ConfigVersion::of(&all[i], i + 1 == all.len()))
    };
    let gone = || ApiError::NotFound("This copy was not found.".to_owned());
    let (from_view, to_view) = (
        from.as_ref().and_then(|f| view(f.id)),
        view(to.id).ok_or_else(gone)?,
    );
    let keys = state.settings.key_ring();
    let hunks = match from {
        None => Vec::new(),
        Some(from) => {
            beside(move || {
                let (a, b) = (kept::read(&keys, id, &from)?, kept::read(&keys, id, &to)?);
                Ok(diff(&a, &b).hunks)
            })
            .await?
        }
    };
    Ok(Json(ConfigDiff {
        from: from_view,
        to: to_view,
        hunks,
    }))
}

/// A configuration.
#[derive(Debug, Serialize, ToSchema)]
pub struct ConfigText {
    /// All its lines.
    pub text: String,
}

/// A configuration with its secrets hidden.
#[utoipa::path(get, path = "/api/v2/hosts/{id}/config/{version}/text", tag = "configurations",
    params(("id" = i64, Path, description = "Host id"), ("version" = i64, Path, description = "Version id")),
    responses((status = 200, body = ConfigText), (status = 404, body = super::ErrorBody),
              (status = 409, body = super::ErrorBody)))]
pub async fn text(
    State(state): State<AppState>,
    caller: Caller,
    Path((id, version)): Path<(i64, i64)>,
) -> Result<Json<ConfigText>, ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    super::ports::seen(&mut conn, &caller, id).await?;
    let one = one(&mut conn, id, version).await?;
    drop(conn);
    let keys = state.settings.key_ring();
    let text = beside(move || Ok(kept::read(&keys, id, &one)?.shown())).await?;
    Ok(Json(ConfigText { text }))
}

/// A configuration as the device has it, with passwords and keys. Needs
/// *See secrets in configurations*; the audit log
/// has who looked.
#[utoipa::path(post, path = "/api/v2/hosts/{id}/config/{version}/original", tag = "configurations",
    params(("id" = i64, Path, description = "Host id"), ("version" = i64, Path, description = "Version id")),
    responses((status = 200, body = ConfigText), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody), (status = 409, body = super::ErrorBody)))]
pub async fn original(
    State(state): State<AppState>,
    caller: Caller,
    Path((id, version)): Path<(i64, i64)>,
) -> Result<Json<ConfigText>, ApiError> {
    caller
        .require_on_host(&state.store, Permission::ConfigsView, id)
        .await?;
    caller.require_person()?;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let one = one(&mut conn, id, version).await?;
    let keys = state.settings.key_ring();
    let text = beside(move || Ok(kept::open(&keys, id, &one)?.to_string())).await?;
    let event = AuditEvent {
        action: "configuration.secrets_shown",
        outcome: Outcome::Success,
        target: Some(("host", &id.to_string())),
        detail: json!({ "version": version }),
    };
    // Nobody sees it without a trace.
    sentinel_store::audit::audit(&mut conn, &caller.actor(), &caller.origin(), &event)
        .await
        .map_err(ApiError::internal)?;
    Ok(Json(ConfigText { text }))
}

/// A page of the changes.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ChangeParams {
    /// Text in the host's name or the parts that changed.
    pub q: Option<String>,
    /// Column to sort by: `at`, `host` or `delta` (lines). Without it the newest come first.
    pub sort: Option<String>,
    /// `asc` (default) or `desc`.
    pub dir: Option<String>,
    /// 1 to 500 (50).
    pub limit: Option<i64>,
    /// How many to leave out (0).
    pub offset: Option<i64>,
}

/// A change of a device.
#[derive(Debug, Serialize, ToSchema)]
#[schema(as = DeviceConfigChange)]
pub struct ConfigChange {
    /// The version that it made.
    #[serde(flatten)]
    pub version: ConfigVersion,
    /// The host.
    pub host: HostRef,
    /// The parts that changed.
    pub sections: Vec<String>,
}

/// Changes of all devices.
#[derive(Debug, Serialize, ToSchema)]
pub struct ConfigChanges {
    /// The newest first, unless sorted otherwise.
    pub items: Vec<ConfigChange>,
    /// How many there are.
    pub total: i64,
}

/// What changed on any device, the newest first unless sorted otherwise.
#[utoipa::path(get, path = "/api/v2/configs/changes", tag = "configurations", params(ChangeParams),
    responses((status = 200, body = ConfigChanges), (status = 422, body = super::ErrorBody)))]
pub async fn changes(
    State(state): State<AppState>,
    caller: Caller,
    Query(page): Query<ChangeParams>,
) -> Result<Json<ConfigChanges>, ApiError> {
    let (limit, offset) = (page.limit.unwrap_or(50), page.offset.unwrap_or(0));
    if !(1..=500).contains(&limit) {
        return Err(field_error("limit", "Use 1 to 500."));
    }
    if offset < 0 {
        return Err(field_error("offset", "Use 0 or more."));
    }
    let folders: Option<Vec<i64>> = match &caller.access.scope {
        crate::access::Scope::All => None,
        crate::access::Scope::Folders { visible, .. } => Some(visible.iter().copied().collect()),
    };
    let (sort, desc) = super::sorting(page.sort.as_deref(), page.dir.as_deref(), store::CHANGE_SORTS)?;
    let f = store::ChangeFilter {
        scope: folders.as_deref(),
        search: page.q.as_deref(),
        sort,
        desc,
    };
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let (items, total) = store::changes(&mut conn, &f, limit, offset)
        .await
        .map_err(ApiError::internal)?;
    let items = items.into_iter().map(|c| ConfigChange {
        host: HostRef {
            id: c.version.host_id,
            name: c.host,
        },
        sections: c.version.sections.clone(),
        version: ConfigVersion::of(&c.version, false),
    });
    Ok(Json(ConfigChanges {
        items: items.collect(),
        total,
    }))
}

/// A rule, and how the devices do that the caller may see.
#[derive(Debug, Serialize, ToSchema)]
#[schema(as = ConfigRuleView)]
pub struct RuleView {
    /// Id.
    pub id: i64,
    /// Name.
    pub name: String,
    /// All of the lines have to be there; if false, none may.
    pub must: bool,
    /// The lines.
    pub lines: Vec<String>,
    /// They are regular expressions.
    pub regex: bool,
    /// Systems it is for.
    pub systems: Vec<String>,
    /// Only devices in one of these; empty: every device.
    pub host_groups: Vec<GroupRef>,
    /// What a device that breaks it is.
    pub state: RuleState,
    /// It counts.
    pub enabled: bool,
    /// Devices that were checked.
    pub devices: usize,
    /// Those that break it.
    pub broken: usize,
}

async fn views(state: &AppState, caller: &Caller, only: Option<i64>) -> Result<Vec<RuleView>, ApiError> {
    let groups = HostGroups::new(state.store.clone());
    let groups = groups
        .list(&caller.access.scope)
        .await
        .map_err(ApiError::internal)?;
    let names: HashMap<i64, String> = groups.into_iter().map(|g| (g.id, g.name)).collect();
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let around = Around::load(&mut conn, None).await?;
    let newest = store::newest(&mut conn).await.map_err(ApiError::internal)?;
    let hosts = store::hosts(&mut conn).await.map_err(ApiError::internal)?;
    let seen: HashMap<i64, &CopyHost> = hosts
        .iter()
        .filter(|h| caller.access.scope.sees_folder(h.folder_id))
        .map(|h| (h.id, h))
        .collect();
    let mut counts: HashMap<i64, (usize, usize)> = HashMap::new();
    for (v, _) in newest.iter().filter(|(v, _)| seen.contains_key(&v.host_id)) {
        for (rule, outcome) in around.results_of(v.host_id, &v.system) {
            let n = counts.entry(rule.id).or_default();
            n.0 += 1;
            n.1 += usize::from(!outcome.ok);
        }
    }
    let rules = around.rules.into_iter();
    Ok(rules
        .filter(|r| only.is_none_or(|id| r.id == id))
        .map(|r| {
            let (devices, broken) = counts.get(&r.id).copied().unwrap_or_default();
            let f = r.fields;
            RuleView {
                id: r.id,
                name: f.name,
                must: f.must,
                lines: f.lines,
                regex: f.regex,
                systems: f.systems,
                host_groups: f
                    .host_groups
                    .into_iter()
                    .map(|id| GroupRef {
                        id,
                        name: names.get(&id).cloned().unwrap_or_else(|| "?".to_owned()),
                    })
                    .collect(),
                state: RuleState::parse(&f.state),
                enabled: f.enabled,
                devices,
                broken,
            }
        })
        .collect())
}

/// What configurations must have, or must not, by name.
#[utoipa::path(get, path = "/api/v2/configs/rules", tag = "configurations",
    responses((status = 200, body = [RuleView]), (status = 401, body = super::ErrorBody)))]
pub async fn rule_list(
    State(state): State<AppState>,
    caller: Caller,
) -> Result<Json<Vec<RuleView>>, ApiError> {
    views(&state, &caller, None).await.map(Json)
}

fn rule_error(e: RuleError) -> ApiError {
    match e {
        RuleError::NotFound => ApiError::NotFound(e.to_string()),
        RuleError::Invalid(fields) => ApiError::Validation(fields),
        RuleError::Store(e) => ApiError::internal(e),
    }
}

/// Rules read the text with its secrets, so whoever writes one can find out
/// what a secret begins with.
fn may_change_rules(caller: &Caller) -> Result<(), ApiError> {
    caller.require_all_sites(Permission::SettingsManage)
}

/// Checks the devices with the rules as they are now. With many devices, the
/// rest is done in the background.
async fn check_now(state: &AppState) {
    let keys = state.settings.key_ring();
    let all = rules::check_all(&state.store, &keys);
    if let Ok(Err(e)) = tokio::time::timeout(Duration::from_secs(3), all).await {
        tracing::warn!(error = %e, "checking the configurations failed");
    }
    wake();
}

async fn rule_save(
    state: &AppState,
    caller: &Caller,
    id: Option<i64>,
    body: &RuleInput,
) -> Result<RuleView, ApiError> {
    may_change_rules(caller)?;
    let saved = rules::save(&state.store, id, body, &caller.actor(), &caller.origin())
        .await
        .map_err(rule_error)?;
    check_now(state).await;
    let mut all = views(state, caller, Some(saved)).await?;
    all.pop().ok_or_else(|| rule_error(RuleError::NotFound))
}

/// Makes a rule, and checks the devices with it.
#[utoipa::path(post, path = "/api/v2/configs/rules", tag = "configurations", request_body = RuleInput,
    responses((status = 201, body = RuleView), (status = 403, body = super::ErrorBody),
              (status = 422, body = super::ErrorBody)))]
pub async fn rule_create(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(body): ApiJson<RuleInput>,
) -> Result<(StatusCode, Json<RuleView>), ApiError> {
    let made = rule_save(&state, &caller, None, &body).await?;
    Ok((StatusCode::CREATED, Json(made)))
}

/// Changes a rule. The request replaces all of it.
#[utoipa::path(put, path = "/api/v2/configs/rules/{id}", tag = "configurations", request_body = RuleInput,
    params(("id" = i64, Path, description = "Rule id")),
    responses((status = 200, body = RuleView), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody), (status = 422, body = super::ErrorBody)))]
pub async fn rule_update(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
    ApiJson(body): ApiJson<RuleInput>,
) -> Result<Json<RuleView>, ApiError> {
    rule_save(&state, &caller, Some(id), &body).await.map(Json)
}

/// Deletes a rule.
#[utoipa::path(delete, path = "/api/v2/configs/rules/{id}", tag = "configurations",
    params(("id" = i64, Path, description = "Rule id")),
    responses((status = 204, description = "Deleted"), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody)))]
pub async fn rule_delete(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    may_change_rules(&caller)?;
    rules::delete(&state.store, id, &caller.actor(), &caller.origin())
        .await
        .map_err(rule_error)?;
    wake();
    Ok(StatusCode::NO_CONTENT)
}
