//! `/api/v2/pending-changes`: changes that wait until somebody has looked
//! at what they do, and are activated together. The handlers of what can
//! wait call [`hold`]. Developer notes: `v2/docs/dev/pending-changes.md`.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use sentinel_store::audit::{self, Actor, ActorKind, AuditEvent, AuditFilter, Origin, Outcome};
use sentinel_store::pending_changes::{self as store, Waiting};
use sentinel_store::{StoreError, hosts, locks, services};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::{Connection as _, PgConnection};
use utoipa::ToSchema;

use super::audit::AuditView;
use super::auth::{Caller, Via};
use super::{ApiError, ApiJson, AppState};
use super::{alerts, folders, host_groups, hosts as host_api, rules, tags, time_periods};
use crate::access::Permission;
use crate::alerts::{actions, channels, templates};
use crate::bulk::{self, BulkEdit, BulkEdits};
use crate::folders::{FolderInput, Folders};
use crate::host_groups::{HostGroupInput, HostGroups};
use crate::mail::Mailer;
use crate::rules::{Check, Evaluator, RuleInput, Rules, is_for};
use crate::settings::SettingDef;
use crate::tags::{GroupInput, Tags};
use crate::time_periods::{TimePeriodInput, TimePeriods};
use crate::versions;

/// Most that wait at once.
const MAX_WAITING: usize = 100;
/// Most entries shown of one change, and most hosts.
const MAX_SHOWN: usize = 200;
/// What their contents are sealed for.
const CONTEXT: &str = "pending change";

/// The routes.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/", get(list))
        .route("/preview", post(preview))
        .route("/activate", post(activate))
        .route("/{id}", delete(discard))
}

/// A change that can wait, as the request that asked for it. New kinds can
/// be added; one that waits has to stay readable after an update.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub(super) enum Op {
    Hosts {
        edit: BulkEdit,
    },
    CreateRule {
        set: String,
        input: RuleInput,
    },
    UpdateRule {
        id: i64,
        input: RuleInput,
    },
    DeleteRule {
        id: i64,
    },
    OrderRules {
        set: String,
        ids: Vec<i64>,
    },
    CreateFolder {
        parent: i64,
        input: FolderInput,
    },
    UpdateFolder {
        id: i64,
        input: FolderInput,
    },
    MoveFolder {
        id: i64,
        parent: i64,
    },
    DeleteFolder {
        id: i64,
    },
    SetFolderSetting {
        id: i64,
        key: String,
        value: Value,
    },
    UnsetFolderSetting {
        id: i64,
        key: String,
    },
    TagFolder {
        id: i64,
        group: i64,
        choice: Option<i64>,
    },
    SaveTagGroup {
        id: Option<i64>,
        input: GroupInput,
    },
    DeleteTagGroup {
        id: i64,
    },
    ResetTags,
    SaveHostGroup {
        id: Option<i64>,
        input: HostGroupInput,
    },
    DeleteHostGroup {
        id: i64,
    },
    SaveTimePeriod {
        id: Option<i64>,
        input: TimePeriodInput,
    },
    DeleteTimePeriod {
        id: i64,
    },
    SaveChannel {
        id: Option<i64>,
        input: channels::ChannelInput,
    },
    DeleteChannel {
        id: i64,
    },
    SaveTemplate {
        event: String,
        input: templates::TemplateInput,
    },
    ResetTemplate {
        event: String,
        channel: Option<i64>,
    },
    SaveAction {
        id: Option<i64>,
        input: actions::ActionInput,
    },
    DeleteAction {
        id: i64,
    },
}

impl Op {
    /// Refuses unless this person may do it now, like the handler of the
    /// change itself.
    async fn may(&self, state: &AppState, caller: &Caller) -> Result<(), ApiError> {
        match self {
            Self::Hosts { edit } => {
                caller.require(Permission::InventoryEdit)?;
                caller
                    .require_on_hosts(&state.store, Permission::InventoryEdit, &edit.host_ids)
                    .await
            }
            Self::CreateRule { .. }
            | Self::UpdateRule { .. }
            | Self::DeleteRule { .. }
            | Self::OrderRules { .. }
            | Self::CreateFolder { .. }
            | Self::UpdateFolder { .. }
            | Self::MoveFolder { .. }
            | Self::DeleteFolder { .. }
            | Self::SetFolderSetting { .. }
            | Self::UnsetFolderSetting { .. }
            | Self::TagFolder { .. }
            | Self::SaveHostGroup { .. }
            | Self::DeleteHostGroup { .. } => caller.require_everywhere(Permission::InventoryEdit),
            Self::SaveTagGroup { .. }
            | Self::DeleteTagGroup { .. }
            | Self::ResetTags
            | Self::SaveTimePeriod { .. }
            | Self::DeleteTimePeriod { .. } => caller.require(Permission::SettingsManage),
            Self::SaveChannel { .. }
            | Self::DeleteChannel { .. }
            | Self::SaveTemplate { .. }
            | Self::ResetTemplate { .. }
            | Self::SaveAction { .. }
            | Self::DeleteAction { .. } => alerts::may_manage(caller),
        }
    }

    /// The hosts it changes one by one.
    fn hosts(&self) -> &[i64] {
        match self {
            Self::Hosts { edit } => &edit.host_ids,
            _ => &[],
        }
    }

    /// Doing it by hand asks for the second step again.
    fn sensitive(&self) -> bool {
        matches!(self, Self::SaveChannel { .. } | Self::DeleteChannel { .. })
    }

    async fn run(
        &self,
        conn: &mut PgConnection,
        state: &AppState,
        caller: &Caller,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<(), ApiError> {
        let scope = &caller.access.scope;
        let store = &state.store;
        let periods = TimePeriods {
            store,
            now: crate::health::now(),
        };
        match self {
            Self::Hosts { edit } => BulkEdits::apply_in(conn, &caller.access, edit, actor, origin)
                .await
                .map(drop)
                .map_err(host_api::bulk_error),
            Self::CreateRule { set, input } => Rules::new(store.clone())
                .create_in(conn, scope, set, input, actor, origin)
                .await
                .map(drop)
                .map_err(rules::rule_error),
            Self::UpdateRule { id, input } => Rules::new(store.clone())
                .update_in(conn, scope, *id, input, actor, origin)
                .await
                .map(drop)
                .map_err(rules::rule_error),
            Self::DeleteRule { id } => Rules::new(store.clone())
                .delete_in(conn, scope, *id, actor, origin)
                .await
                .map(drop)
                .map_err(rules::rule_error),
            Self::OrderRules { set, ids } => Rules::new(store.clone())
                .reorder_in(conn, scope, set, ids, actor, origin)
                .await
                .map(drop)
                .map_err(rules::rule_error),
            Self::CreateFolder { parent, input } => Folders::new(store.clone())
                .create_in(conn, scope, *parent, input, actor, origin)
                .await
                .map(drop)
                .map_err(folders::folder_error),
            Self::UpdateFolder { id, input } => Folders::new(store.clone())
                .update_in(conn, scope, *id, input, actor, origin)
                .await
                .map(drop)
                .map_err(folders::folder_error),
            Self::MoveFolder { id, parent } => Folders::new(store.clone())
                .move_to_in(conn, scope, *id, *parent, actor, origin)
                .await
                .map(drop)
                .map_err(folders::folder_error),
            Self::DeleteFolder { id } => Folders::new(store.clone())
                .delete_in(conn, scope, *id, actor, origin)
                .await
                .map(drop)
                .map_err(folders::folder_error),
            Self::SetFolderSetting { id, key, value } => Folders::new(store.clone())
                .set_setting_in(conn, scope, *id, key, value, actor, origin)
                .await
                .map(drop)
                .map_err(folders::folder_error),
            Self::UnsetFolderSetting { id, key } => Folders::new(store.clone())
                .unset_setting_in(conn, scope, *id, key, actor, origin)
                .await
                .map(drop)
                .map_err(folders::folder_error),
            Self::TagFolder { id, group, choice } => Tags::new(store.clone())
                .set_folder_tag_in(conn, scope, *id, *group, *choice, actor, origin)
                .await
                .map(drop)
                .map_err(tags::tag_error),
            Self::SaveTagGroup { id: None, input } => Tags::new(store.clone())
                .create_group_in(conn, input, actor, origin)
                .await
                .map(drop)
                .map_err(tags::tag_error),
            Self::SaveTagGroup { id: Some(id), input } => Tags::new(store.clone())
                .update_group_in(conn, *id, input, actor, origin)
                .await
                .map(drop)
                .map_err(tags::tag_error),
            Self::DeleteTagGroup { id } => Tags::new(store.clone())
                .delete_group_in(conn, *id, actor, origin)
                .await
                .map(drop)
                .map_err(tags::tag_error),
            Self::ResetTags => Tags::reset_built_ins_in(conn, actor, origin)
                .await
                .map_err(tags::tag_error),
            Self::SaveHostGroup { id: None, input } => HostGroups::new(store.clone())
                .create_in(conn, scope, input, actor, origin)
                .await
                .map(drop)
                .map_err(host_groups::group_error),
            Self::SaveHostGroup { id: Some(id), input } => HostGroups::new(store.clone())
                .update_in(conn, scope, *id, input, actor, origin)
                .await
                .map(drop)
                .map_err(host_groups::group_error),
            Self::DeleteHostGroup { id } => HostGroups::new(store.clone())
                .delete_in(conn, scope, *id, actor, origin)
                .await
                .map(drop)
                .map_err(host_groups::group_error),
            Self::SaveTimePeriod { id, input } => periods
                .save_in(conn, *id, input, actor, origin)
                .await
                .map(drop)
                .map_err(time_periods::failed),
            Self::DeleteTimePeriod { id } => periods
                .delete_in(conn, *id, actor, origin)
                .await
                .map_err(time_periods::failed),
            Self::SaveChannel { id, input } => {
                let mailer = Mailer::default();
                channels::save_in(conn, &state.settings, &mailer, *id, input, actor, origin)
                    .await
                    .map(drop)
                    .map_err(alerts::channel_error)
            }
            Self::DeleteChannel { id } => channels::delete_in(conn, &state.settings, *id, actor, origin)
                .await
                .map_err(alerts::channel_error),
            Self::SaveTemplate { event, input } => {
                templates::save_in(conn, event, input.channel_id, Some(input), actor, origin)
                    .await
                    .map_err(alerts::template_error)
            }
            Self::ResetTemplate { event, channel } => {
                templates::save_in(conn, event, *channel, None, actor, origin)
                    .await
                    .map_err(alerts::template_error)
            }
            Self::SaveAction { id, input } => actions::save_in(conn, *id, input, actor, origin)
                .await
                .map(drop)
                .map_err(alerts::action_error),
            Self::DeleteAction { id } => actions::delete_in(conn, *id, actor, origin)
                .await
                .map_err(alerts::action_error),
        }
    }
}

/// Keeps others from changing configuration until the end of the
/// transaction. Before the first audit entry (see [`locks`]), and these hosts
/// first, as a change of a host holds the host, then tags.
async fn keep_still(conn: &mut PgConnection, hosts: &[i64]) -> Result<(), ApiError> {
    sentinel_store::nagios::hold(conn, hosts, &[])
        .await
        .map_err(ApiError::internal)?;
    locks::configuration(conn).await.map_err(ApiError::internal)
}

/// Keeps a change for review instead of doing it, when the caller asked for
/// that (`x-sentinel-review`) or every change is reviewed. Then the answer
/// is [`ApiError::Held`], a 202. A change that cannot be done is refused
/// now, and one that changes nothing does not wait.
///
/// Call it after the permission checks, before anything is changed.
pub(super) async fn hold(
    state: &AppState,
    caller: &Caller,
    op: impl FnOnce() -> Op + Send,
) -> Result<(), ApiError> {
    if !caller.review {
        let def = SettingDef::find("changes.review_all")
            .ok_or_else(|| ApiError::internal("no setting changes.review_all"))?;
        let all = state.settings.get(def).await.map_err(ApiError::internal)?;
        if all != Value::Bool(true) {
            return Ok(());
        }
    }
    let op = op();
    let (actor, origin) = (caller.actor(), caller.origin());
    let mut tx = state.store.pool().begin().await.map_err(ApiError::internal)?;
    let mut trial = tx.begin().await.map_err(ApiError::internal)?;
    keep_still(&mut trial, op.hosts()).await?;
    let start = mark(&mut trial, &actor, &origin).await?;
    op.run(&mut trial, state, caller, &actor, &origin).await?;
    let (entries, _) = since(&mut trial, start).await?;
    trial.rollback().await.map_err(ApiError::internal)?;
    if entries.is_empty() {
        return Ok(());
    }
    store::lock(&mut tx).await.map_err(ApiError::internal)?;
    if store::waiting(&mut tx).await.map_err(ApiError::internal)?.len() >= MAX_WAITING {
        return Err(ApiError::Conflict(
            "Too many changes wait for review. Activate or discard some first.".to_owned(),
        ));
    }
    let text = serde_json::to_string(&op).map_err(ApiError::internal)?;
    let sealed = state
        .settings
        .keys()
        .seal_str(CONTEXT, &text)
        .map_err(ApiError::internal)?;
    let id = store::insert(&mut tx, &actor, &sealed)
        .await
        .map_err(ApiError::internal)?;
    note(&mut tx, &actor, &origin, "pending_change.add", id, json!({})).await?;
    tx.commit().await.map_err(ApiError::internal)?;
    Err(ApiError::Held(id))
}

async fn note(
    conn: &mut PgConnection,
    actor: &Actor,
    origin: &Origin,
    action: &str,
    id: i64,
    detail: Value,
) -> Result<(), ApiError> {
    let event = AuditEvent {
        action,
        outcome: Outcome::Success,
        target: Some(("pending_change", &id.to_string())),
        detail,
    };
    audit::audit(conn, actor, origin, &event)
        .await
        .map(drop)
        .map_err(ApiError::internal)
}

/// Starts a trial: from here on nobody else can add to the audit log until
/// the end of the transaction, so what follows are the trial's own entries.
/// The entry itself is undone with it.
async fn mark(conn: &mut PgConnection, actor: &Actor, origin: &Origin) -> Result<i64, ApiError> {
    note(conn, actor, origin, "pending_change.preview", 0, json!({})).await?;
    newest(conn).await
}

async fn newest(conn: &mut PgConnection) -> Result<i64, ApiError> {
    let rows = audit::list(conn, &AuditFilter::default(), 1)
        .await
        .map_err(ApiError::internal)?;
    Ok(rows.first().map_or(0, |e| e.seq))
}

/// What the audit log says since, oldest first, and how many more there are
/// than are shown.
async fn since(conn: &mut PgConnection, start: i64) -> Result<(Vec<AuditView>, usize), ApiError> {
    let count = newest(conn).await? - start;
    if count <= 0 {
        return Ok((Vec::new(), 0));
    }
    let mut rows = audit::list(conn, &AuditFilter::default(), count)
        .await
        .map_err(ApiError::internal)?;
    rows.reverse();
    let more = rows.len().saturating_sub(MAX_SHOWN);
    rows.truncate(MAX_SHOWN);
    let mut names = audit::names(conn, &rows).await.map_err(ApiError::internal)?;
    let views = rows
        .into_iter()
        .map(|e| AuditView {
            names: names.remove(&e.seq).unwrap_or_default(),
            ..e.into()
        })
        .collect();
    Ok((views, more))
}

/// A change that waits.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct WaitingView {
    /// Id.
    pub id: i64,
    /// Since when (Unix seconds).
    pub at: i64,
    /// Who left it.
    pub by: String,
    /// `user` or `api_token`.
    #[schema(value_type = String)]
    pub by_kind: ActorKind,
    /// The caller left it.
    pub mine: bool,
}

/// What a change that waits does.
#[derive(Debug, Serialize, ToSchema)]
pub struct WaitingChange {
    /// Which.
    #[serde(flatten)]
    pub waiting: WaitingView,
    /// What the audit log will say, as `/api/v2/audit` has it.
    pub entries: Vec<AuditView>,
    /// How many entries there are besides.
    pub more: usize,
    /// Why it cannot be done now; none when it can.
    pub why: Option<String>,
}

/// A setting that is another one for a host.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct SettingBecomes {
    /// The check of the host that it is about, when it is only that one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub check: Option<String>,
    /// Setting key.
    pub key: String,
    /// Now.
    #[schema(value_type = Object)]
    pub before: Value,
    /// Then.
    #[schema(value_type = Object)]
    pub after: Value,
}

/// A host that gets other settings, from wherever they come.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct HostBecomes {
    /// Host id.
    pub host_id: i64,
    /// Its name.
    pub name: String,
    /// Its settings that change.
    pub settings: Vec<SettingBecomes>,
}

/// What activating changes would do. It was tried out and undone, so this
/// is what really happens.
#[derive(Debug, Serialize, ToSchema)]
pub struct PendingPlan {
    /// The changes, oldest first.
    pub changes: Vec<WaitingChange>,
    /// Hosts that get other settings, by name (at most 200).
    pub hosts: Vec<HostBecomes>,
    /// How many hosts get other settings.
    pub hosts_changed: usize,
    /// Say this when activating: it is refused when something else changed
    /// meanwhile.
    pub based_on: String,
}

/// Which changes.
#[derive(Debug, Default, Deserialize, ToSchema)]
#[serde(default)]
pub struct PreviewRequest {
    /// Their ids; left out: all you may activate.
    pub ids: Option<Vec<i64>>,
}

/// Goes ahead.
#[derive(Debug, Deserialize, ToSchema)]
pub struct ActivateRequest {
    /// The changes of the preview.
    pub ids: Vec<i64>,
    /// `based_on` of the preview.
    pub based_on: String,
}

struct Loaded {
    view: WaitingView,
    /// None when it cannot be read any more (the secrets key was replaced).
    op: Option<Op>,
}

/// What waits, as far as the caller may see it: their own, and what they
/// could do themselves.
async fn load(conn: &mut PgConnection, state: &AppState, caller: &Caller) -> Result<Vec<Loaded>, ApiError> {
    let me = caller.actor();
    let everything = caller.require_everywhere(Permission::InventoryEdit).is_ok()
        && caller.require_everywhere(Permission::SettingsManage).is_ok();
    let mut out = Vec::new();
    for w in store::waiting(conn).await.map_err(ApiError::internal)? {
        let op = read(state, &w);
        let mine = me.kind == w.by_kind && me.id == w.by_id;
        let may = match &op {
            Some(op) => match op.may(state, caller).await {
                Ok(()) => true,
                Err(ApiError::Internal(e)) => return Err(ApiError::Internal(e)),
                Err(_) => false,
            },
            None => everything,
        };
        if mine || may {
            out.push(Loaded {
                view: WaitingView {
                    id: w.id,
                    at: w.at,
                    by: w.by_name,
                    by_kind: w.by_kind,
                    mine,
                },
                op,
            });
        }
    }
    Ok(out)
}

fn read(state: &AppState, w: &Waiting) -> Option<Op> {
    use secrecy::ExposeSecret as _;
    let text = state.settings.keys().open_str(CONTEXT, &w.op).ok()?;
    serde_json::from_str(text.expose_secret()).ok()
}

/// What stands before the first change: the configuration, and the hosts
/// that are edited.
async fn fingerprint(conn: &mut PgConnection, picked: &[Loaded]) -> Result<String, ApiError> {
    let mut text = versions::state(conn).await.map_err(ApiError::internal)?;
    for l in picked {
        text += &format!(" {}", l.view.id);
        if let Some(Op::Hosts { edit }) = &l.op {
            text += &bulk::as_they_are(conn, &edit.host_ids)
                .await
                .map_err(ApiError::internal)?;
        }
    }
    Ok(Sha256::digest(text.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

/// Every host's settings.
type HostSettings = HashMap<i64, BTreeMap<String, Value>>;

fn host_settings(all: &Evaluator, ids: &[i64]) -> HostSettings {
    ids.iter()
        .map(|id| {
            let settings = all.settings(*id).unwrap_or_default();
            (*id, settings.into_iter().map(|s| (s.key, s.value)).collect())
        })
        .collect()
}

/// What single checks get, by host, where it is not what their host gets.
async fn check_settings(
    conn: &mut PgConnection,
    before: &Evaluator,
    after: &Evaluator,
) -> Result<HashMap<i64, Vec<SettingBecomes>>, StoreError> {
    let mut out: HashMap<i64, Vec<SettingBecomes>> = HashMap::new();
    let keys: BTreeSet<&String> = before.check_keys().chain(after.check_keys()).collect();
    if keys.is_empty() {
        return Ok(out);
    }
    for s in services::schedule(conn).await?.1 {
        let check = Some(Check {
            name: &s.name,
            kind: &s.kind,
            port_role: s.port_role.as_deref(),
        });
        for key in keys.iter().filter(|k| is_for(k, &s.params)) {
            let of = |eval: &Evaluator, check| eval.value_of(s.host_id, check, key).unwrap_or(Value::Null);
            let (was, is) = (of(before, check), of(after, check));
            if was != is && (was != of(before, None) || is != of(after, None)) {
                out.entry(s.host_id).or_default().push(SettingBecomes {
                    check: Some(s.name.clone()),
                    key: (*key).clone(),
                    before: was,
                    after: is,
                });
            }
        }
    }
    Ok(out)
}

fn why(e: &ApiError) -> String {
    match e {
        ApiError::Validation(fields) => fields.values().next().cloned().unwrap_or_default(),
        e => e.to_string(),
    }
}

/// Does them, in order, each one on its own: one that is refused leaves
/// nothing behind, and the others go on.
async fn run(
    conn: &mut PgConnection,
    state: &AppState,
    caller: &Caller,
    picked: Vec<Loaded>,
) -> Result<PendingPlan, ApiError> {
    let (actor, origin) = (caller.actor(), caller.origin());
    let touched: Vec<i64> = picked
        .iter()
        .filter_map(|l| l.op.as_ref())
        .flat_map(|op| op.hosts().iter().copied())
        .collect();
    keep_still(conn, &touched).await?;
    let based_on = fingerprint(conn, &picked).await?;
    let known: Vec<_> = hosts::list(conn)
        .await
        .map_err(ApiError::internal)?
        .into_iter()
        .filter(|h| caller.access.scope.sees_folder(h.folder_id))
        .collect();
    let ids: Vec<i64> = known.iter().map(|h| h.id).collect();
    let eval_before = Evaluator::load(conn).await.map_err(ApiError::internal)?;
    let before = host_settings(&eval_before, &ids);
    let mut changes = Vec::with_capacity(picked.len());
    for l in picked {
        let start = newest(conn).await?;
        let refused = match &l.op {
            None => Some("It cannot be read any more. Discard it and make the change again.".to_owned()),
            Some(op) => {
                let mut step = conn.begin().await.map_err(ApiError::internal)?;
                // Their roles may have changed since they left it.
                let done = match op.may(state, caller).await {
                    Ok(()) => op.run(&mut step, state, caller, &actor, &origin).await,
                    Err(e) => Err(e),
                };
                match done {
                    Ok(()) => {
                        step.commit().await.map_err(ApiError::internal)?;
                        None
                    }
                    Err(ApiError::Internal(e)) => return Err(ApiError::Internal(e)),
                    Err(e) => {
                        step.rollback().await.map_err(ApiError::internal)?;
                        Some(why(&e))
                    }
                }
            }
        };
        let (entries, more) = since(conn, start).await?;
        changes.push(WaitingChange {
            waiting: l.view,
            entries,
            more,
            why: refused,
        });
    }
    let eval_after = Evaluator::load(conn).await.map_err(ApiError::internal)?;
    let after = host_settings(&eval_after, &ids);
    let mut checks = check_settings(conn, &eval_before, &eval_after)
        .await
        .map_err(ApiError::internal)?;
    let mut hosts: Vec<HostBecomes> = known
        .into_iter()
        .filter_map(|h| {
            let (was, is) = (before.get(&h.id)?, after.get(&h.id)?);
            let keys: BTreeSet<&String> = was.keys().chain(is.keys()).collect();
            let mut settings: Vec<_> = keys
                .into_iter()
                .filter(|k| was.get(*k) != is.get(*k))
                .map(|k| SettingBecomes {
                    check: None,
                    key: k.clone(),
                    before: was.get(k).cloned().unwrap_or(Value::Null),
                    after: is.get(k).cloned().unwrap_or(Value::Null),
                })
                .collect();
            settings.extend(checks.remove(&h.id).unwrap_or_default());
            (!settings.is_empty()).then_some(HostBecomes {
                host_id: h.id,
                name: h.name,
                settings,
            })
        })
        .collect();
    hosts.sort_by_key(|h| h.name.to_lowercase());
    let hosts_changed = hosts.len();
    hosts.truncate(MAX_SHOWN);
    Ok(PendingPlan {
        changes,
        hosts,
        hosts_changed,
        based_on,
    })
}

/// The picked ones, in the order in which they were left.
fn pick(all: Vec<Loaded>, ids: Option<&[i64]>) -> Vec<Loaded> {
    all.into_iter()
        .filter(|l| ids.is_none_or(|ids| ids.contains(&l.view.id)))
        .collect()
}

/// Changes that wait for review: your own, and those you may activate.
/// Oldest first.
#[utoipa::path(get, path = "/api/v2/pending-changes", tag = "pending changes",
    responses((status = 200, body = [WaitingView]), (status = 401, body = super::ErrorBody)))]
pub async fn list(State(state): State<AppState>, caller: Caller) -> Result<Json<Vec<WaitingView>>, ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let all = load(&mut conn, &state, &caller).await?;
    Ok(Json(all.into_iter().map(|l| l.view).collect()))
}

/// What activating changes that wait would do. Nothing is changed.
#[utoipa::path(post, path = "/api/v2/pending-changes/preview", tag = "pending changes",
    request_body = PreviewRequest,
    responses((status = 200, body = PendingPlan), (status = 401, body = super::ErrorBody)))]
pub async fn preview(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(body): ApiJson<PreviewRequest>,
) -> Result<Json<PendingPlan>, ApiError> {
    let mut tx = state.store.pool().begin().await.map_err(ApiError::internal)?;
    let picked = pick(load(&mut tx, &state, &caller).await?, body.ids.as_deref());
    let plan = if picked.is_empty() {
        Ok(PendingPlan {
            changes: Vec::new(),
            hosts: Vec::new(),
            hosts_changed: 0,
            based_on: String::new(),
        })
    } else {
        run(&mut tx, &state, &caller, picked).await
    };
    tx.rollback().await.map_err(ApiError::internal)?;
    plan.map(Json)
}

/// Activates changes together: all of them or none. Needs a person, and a
/// preview that still holds. Changes that were not left by a person, and
/// those of alert channels, need a second step of the last 5 minutes.
#[utoipa::path(post, path = "/api/v2/pending-changes/activate", tag = "pending changes",
    request_body = ActivateRequest,
    responses((status = 200, body = PendingPlan),
              (status = 403, description = "Pass the second step again first (`mfa_step_up_required`)", body = super::ErrorBody),
              (status = 404, body = super::ErrorBody),
              (status = 409, description = "Something changed since the preview, or one of them cannot be done", body = super::ErrorBody)))]
pub async fn activate(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(body): ApiJson<ActivateRequest>,
) -> Result<Json<PendingPlan>, ApiError> {
    if matches!(caller.via, Via::Token { .. }) {
        return Err(ApiError::Forbidden);
    }
    let gone = || {
        ApiError::NotFound(
            "One of these changes does not wait any more. Somebody else decided on it.".to_owned(),
        )
    };
    let wanted: BTreeSet<i64> = body.ids.iter().copied().collect();
    let mut tx = state.store.pool().begin().await.map_err(ApiError::internal)?;
    store::lock(&mut tx).await.map_err(ApiError::internal)?;
    let picked = pick(load(&mut tx, &state, &caller).await?, Some(&body.ids));
    if wanted.is_empty() || picked.len() != wanted.len() {
        return Err(gone());
    }
    if picked
        .iter()
        .any(|l| l.view.by_kind != ActorKind::User || l.op.as_ref().is_some_and(Op::sensitive))
    {
        caller.require_recent_mfa()?;
    }
    let from: BTreeSet<String> = picked.iter().map(|l| l.view.by.clone()).collect();
    let plan = run(&mut tx, &state, &caller, picked).await?;
    if plan.based_on != body.based_on {
        return Err(ApiError::Conflict(
            "Something changed since you looked. Look at the changes again.".to_owned(),
        ));
    }
    if let Some(c) = plan.changes.iter().find(|c| c.why.is_some()) {
        return Err(ApiError::Conflict(format!(
            "One of the changes cannot be done: {}",
            c.why.as_deref().unwrap_or_default()
        )));
    }
    let (actor, origin) = (caller.actor(), caller.origin());
    let ids: Vec<i64> = wanted.into_iter().collect();
    store::decide(&mut tx, &ids, true, &actor.name)
        .await
        .map_err(ApiError::internal)?;
    let detail = json!({ "changes": ids.len(), "from": from, "ids": ids });
    note(
        &mut tx,
        &actor,
        &origin,
        "pending_change.activate",
        ids[0],
        detail,
    )
    .await?;
    tx.commit().await.map_err(ApiError::internal)?;
    Ok(Json(plan))
}

/// Discards a change that waits: your own, or one you could activate.
#[utoipa::path(delete, path = "/api/v2/pending-changes/{id}", tag = "pending changes",
    params(("id" = i64, Path, description = "The change")),
    responses((status = 204), (status = 404, body = super::ErrorBody)))]
pub async fn discard(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    let mut tx = state.store.pool().begin().await.map_err(ApiError::internal)?;
    store::lock(&mut tx).await.map_err(ApiError::internal)?;
    let found = pick(load(&mut tx, &state, &caller).await?, Some(&[id]));
    let Some(l) = found.first() else {
        return Err(ApiError::NotFound(
            "This change does not wait any more.".to_owned(),
        ));
    };
    let (actor, origin) = (caller.actor(), caller.origin());
    store::decide(&mut tx, &[id], false, &actor.name)
        .await
        .map_err(ApiError::internal)?;
    let detail = json!({ "from": [l.view.by] });
    note(&mut tx, &actor, &origin, "pending_change.discard", id, detail).await?;
    tx.commit().await.map_err(ApiError::internal)?;
    Ok(StatusCode::NO_CONTENT)
}
