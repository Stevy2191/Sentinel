//! `/api/v2/audit`: reading the audit log, for the Audit log page. Needs
//! `audit.view`, and an account that is not limited to sites: the log is
//! about the whole server. Developer notes: `v2/docs/dev/audit-log.md`.

use std::collections::BTreeMap;

use axum::extract::rejection::QueryRejection;
use axum::extract::{Query, State};
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Json, Router};
use sentinel_store::audit::{self, AuditEntry, AuditEvent, AuditFilter, Outcome};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use utoipa::{IntoParams, ToSchema};

use super::auth::Caller;
use super::{ApiError, AppState};
use crate::access::{Permission, Scope};
use crate::csv::Csv;

/// The `/api/v2/audit` routes.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/", get(list))
        .route("/export.csv", get(export))
        .route("/verify", post(verify))
}

/// The most entries in one download.
const MAX_EXPORT: i64 = 100_000;

fn may_read(caller: &Caller) -> Result<(), ApiError> {
    caller.require(Permission::AuditView)?;
    match caller.access.scope {
        Scope::All => Ok(()),
        Scope::Folders { .. } => Err(ApiError::Forbidden),
    }
}

/// What entries are about: the first parts of their actions. A new kind of
/// action needs a place here, or it shows only under "everything".
fn actions(kind: &str) -> Option<&'static [&'static str]> {
    Some(match kind {
        "sign_in" => &["auth"],
        "people" => &[
            "user",
            "user_access",
            "user_group",
            "user_media",
            "role",
            "invitation",
            "microsoft_group",
            "directory_group",
            "api_token",
        ],
        "hosts" => &[
            "host",
            "hosts",
            "agent",
            "agent_token",
            "host_setting",
            "host_bulk_edit",
            "service",
            "port",
            "trigger",
            "labels",
            "custom_fields",
            "discovery",
            "tools",
            "problem",
            "downtime",
        ],
        "organizing" => &[
            "folder",
            "folder_setting",
            "map",
            "circuit",
            "redundancy_group",
            "host_group",
            "tags",
            "custom_field",
            "front_panel",
            "device_profile",
            "mib",
            "detection_policy",
            "scan",
            "subnet",
            "auto_add_rule",
            "wall_jacks",
            "outside_service",
            "rule",
            "rule_set",
            "pending_change",
        ],
        "server" => &[
            "assistant",
            "help_article",
            "config_version",
            "place",
            "setting",
            "time_period",
            "alert_action",
            "alert_template",
            "alert_channel",
            "on_call",
            "on_call_cover",
            "webhook",
            "report",
            "report_setup",
            "follow_up",
            "credential",
            "ssh",
            "configuration",
            "config_rule",
            "service_desk",
            "setup",
            "secrets",
            "backup",
            "security",
            "audit",
        ],
        _ => return None,
    })
}

/// Which entries.
#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
#[serde(default)]
pub struct AuditParams {
    /// Text in who, what, the object or the address.
    pub search: Option<String>,
    /// `sign_in`, `people`, `hosts`, `organizing` or `server`.
    pub kind: Option<String>,
    /// Only what failed or was refused.
    pub refused: Option<bool>,
    /// Only the last this many hours.
    pub hours: Option<i64>,
    /// Only entries before this one (`seq`), for the next page.
    pub before: Option<i64>,
    /// Column to sort by: `at`, `who`, `action`, `object` or `from`. Without it the newest come first.
    pub sort: Option<String>,
    /// `asc` (default) or `desc`.
    pub dir: Option<String>,
    /// Entries to skip, for the next page of a sorted log.
    pub offset: Option<i64>,
    /// Entries, 1 to 200 (default 100).
    pub limit: Option<i64>,
}

impl AuditParams {
    fn filter(&self) -> Result<AuditFilter, ApiError> {
        let kinds = match self.kind.as_deref().filter(|k| !k.is_empty()) {
            None => None,
            Some(k) => Some(
                actions(k)
                    .ok_or_else(|| ApiError::BadRequest("There is no such kind of entry.".to_owned()))?
                    .iter()
                    .map(|a| (*a).to_owned())
                    .collect(),
            ),
        };
        let since = self.hours.map(|h| {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0));
            crate::ingest::rfc3339(now - h.clamp(1, 24 * 3650) * 3600)
        });
        let (sort, desc) = super::sorting(self.sort.as_deref(), self.dir.as_deref(), audit::SORTS)?;
        Ok(AuditFilter {
            sort: sort.map(str::to_owned),
            desc,
            offset: self.offset.unwrap_or(0).max(0),
            search: self.search.clone(),
            kinds,
            refused: self.refused.unwrap_or(false),
            since,
            before: self.before,
        })
    }
}

/// An audit entry.
#[derive(Debug, Serialize, ToSchema)]
pub struct AuditView {
    /// Position in the log; higher is newer.
    pub seq: i64,
    /// When (RFC 3339, UTC).
    pub at: String,
    /// `user`, `token`, `system`…
    pub actor_kind: String,
    /// Who, by the name they had then.
    pub actor: String,
    /// What, e.g. `host.update`.
    pub action: String,
    /// `success`, `failure` or `denied`.
    pub outcome: String,
    /// Kind of object, e.g. `host`.
    pub target_type: Option<String>,
    /// Its id.
    pub target_id: Option<String>,
    /// Its name then, if known.
    pub target_name: Option<String>,
    /// The address it came from.
    pub source_ip: Option<String>,
    /// More about it.
    #[schema(value_type = Object)]
    pub detail: Value,
    /// What changed: `[{"path", "before", "after"}]`.
    #[schema(value_type = Vec<Object>)]
    pub diff: Value,
    /// Names for the ids in `detail` and `diff`, as they were then, e.g.
    /// `{"folder:6": "Services"}`. Ids without a known name are left out.
    pub names: BTreeMap<String, String>,
}

impl From<AuditEntry> for AuditView {
    fn from(e: AuditEntry) -> Self {
        Self {
            seq: e.seq,
            at: e.at,
            actor_kind: e.actor_kind,
            actor: e.actor,
            action: e.action,
            outcome: e.outcome,
            target_type: e.target_type,
            target_id: e.target_id,
            target_name: e.target_name,
            source_ip: e.source_ip,
            detail: e.detail,
            diff: e.diff,
            names: BTreeMap::new(),
        }
    }
}

/// Whether the log is whole.
#[derive(Debug, Serialize, ToSchema)]
pub struct VerifyView {
    /// No entry was changed, removed or slipped in.
    pub intact: bool,
    /// The first entry that is wrong.
    pub broken_at: Option<i64>,
    /// `gap` (an entry is missing), `link` (it does not follow the one
    /// before) or `hash` (it was changed).
    pub problem: Option<String>,
    /// How many entries there are.
    pub entries: i64,
    /// Fingerprint of the newest, to note down somewhere else.
    pub newest_hash: Option<String>,
}

type Params = Result<Query<AuditParams>, QueryRejection>;

fn given(params: Params) -> Result<AuditParams, ApiError> {
    params
        .map(|Query(p)| p)
        .map_err(|e| ApiError::BadRequest(e.body_text()))
}

/// The audit log, newest first unless sorted otherwise.
#[utoipa::path(get, path = "/api/v2/audit", tag = "audit", params(AuditParams),
    responses((status = 200, body = [AuditView]), (status = 400, body = super::ErrorBody),
              (status = 403, body = super::ErrorBody)))]
pub async fn list(
    State(state): State<AppState>,
    caller: Caller,
    params: Params,
) -> Result<Json<Vec<AuditView>>, ApiError> {
    may_read(&caller)?;
    let p = given(params)?;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let rows = audit::list(&mut conn, &p.filter()?, p.limit.unwrap_or(100).clamp(1, 200))
        .await
        .map_err(ApiError::internal)?;
    let mut names = audit::names(&mut conn, &rows).await.map_err(ApiError::internal)?;
    Ok(Json(
        rows.into_iter()
            .map(|e| AuditView {
                names: names.remove(&e.seq).unwrap_or_default(),
                ..e.into()
            })
            .collect(),
    ))
}

/// The matching entries as a CSV file. The download itself is recorded.
#[utoipa::path(get, path = "/api/v2/audit/export.csv", tag = "audit", params(AuditParams),
    responses((status = 200, description = "A CSV file (UTF-8, with a header line)", body = String, content_type = "text/csv"),
              (status = 403, body = super::ErrorBody)))]
pub async fn export(
    State(state): State<AppState>,
    caller: Caller,
    params: Params,
) -> Result<Response, ApiError> {
    may_read(&caller)?;
    let p = given(params)?;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let rows = audit::list(&mut conn, &p.filter()?, MAX_EXPORT)
        .await
        .map_err(ApiError::internal)?;
    let mut csv = Csv::new(&[
        "Entry",
        "When",
        "Who",
        "Action",
        "Outcome",
        "Object",
        "Object id",
        "Name",
        "From",
        "Detail",
        "Changes",
    ]);
    for e in &rows {
        csv.row(&[
            &e.seq.to_string(),
            &e.at,
            &e.actor,
            &e.action,
            &e.outcome,
            e.target_type.as_deref().unwrap_or_default(),
            e.target_id.as_deref().unwrap_or_default(),
            e.target_name.as_deref().unwrap_or_default(),
            e.source_ip.as_deref().unwrap_or_default(),
            &e.detail.to_string(),
            &e.diff.to_string(),
        ]);
    }
    audit::audit(
        &mut conn,
        &caller.actor(),
        &caller.origin(),
        &AuditEvent {
            action: "audit.export",
            outcome: Outcome::Success,
            target: None,
            detail: json!({ "entries": rows.len() }),
        },
    )
    .await
    .map_err(ApiError::internal)?;
    Ok(csv.download("audit-log.csv"))
}

/// Checks every entry's fingerprint against the one before it.
#[utoipa::path(post, path = "/api/v2/audit/verify", tag = "audit",
    responses((status = 200, body = VerifyView), (status = 403, body = super::ErrorBody)))]
pub async fn verify(State(state): State<AppState>, caller: Caller) -> Result<Json<VerifyView>, ApiError> {
    may_read(&caller)?;
    let head = state.store.audit_chain_head().await.map_err(ApiError::internal)?;
    let broken = state
        .store
        .verify_audit_chain()
        .await
        .map_err(ApiError::internal)?;
    Ok(Json(VerifyView {
        intact: broken.is_none(),
        broken_at: broken.as_ref().map(|b| b.chain_seq),
        problem: broken.map(|b| b.problem),
        entries: head.as_ref().map_or(0, |h| h.chain_seq),
        newest_hash: head.map(|h| h.hash),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every action in the source has a kind, so the page can filter it.
    #[test]
    fn every_action_has_a_kind() -> std::io::Result<()> {
        let known: Vec<&str> = ["sign_in", "people", "hosts", "organizing", "server"]
            .into_iter()
            .filter_map(actions)
            .flatten()
            .copied()
            .collect();
        let mut dirs = vec![std::path::PathBuf::from(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/src"
        ))];
        while let Some(dir) = dirs.pop() {
            for entry in std::fs::read_dir(dir)? {
                let path = entry?.path();
                if path.is_dir() {
                    dirs.push(path);
                    continue;
                }
                let text = std::fs::read_to_string(&path)?;
                for marker in ["action: \"", "object_type: \""] {
                    for part in text.split(marker).skip(1) {
                        let word = part.split(['.', '"']).next().unwrap_or_default();
                        if word.chars().all(|c| c.is_ascii_lowercase() || c == '_') && !word.is_empty() {
                            assert!(known.contains(&word), "{word} in {} has no kind", path.display());
                        }
                    }
                }
            }
        }
        Ok(())
    }
}
