//! Rules that add found devices by themselves (phase 4, E5). They make
//! hosts anywhere, so they need the same right as scans. Developer notes:
//! `v2/docs/dev/discovery.md`.

use std::collections::{BTreeMap, HashMap};

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use sentinel_store::audit::ChangeAction;
use sentinel_store::auto_add::{self as store, Rule, RuleFields};
use sentinel_store::discovery::{self as found, Which};
use sentinel_store::{StoreError, users};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::PgConnection;
use utoipa::ToSchema;

use super::auth::{Caller, field_error};
use super::discovery::{lines, name, need, record};
use super::found::{Names, named};
use super::{ApiError, ApiJson, AppState};
use crate::credentials::Named;
use crate::discovery::auto::{DAY, Match};
use crate::discovery::inbox::name_of;
use crate::discovery::ranges::{Ranges, Wrong};
use crate::triggers::now;

/// Most rules, and ranges in one.
const MAX_RULES: usize = 50;
const MAX_RANGES: usize = 256;
/// How far back the list of what was added goes, and how long it gets.
const SHOWN: i64 = 90 * DAY;
const MOST: i64 = 500;

/// Routes merged into `/api/v2`.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/discovery/auto-add", get(list).post(create))
        .route("/discovery/auto-add/{id}", put(update).delete(remove))
        .route("/discovery/auto-add/matches", post(matches))
        .route("/discovery/added", get(added))
}

/// A rule that adds found devices by itself.
#[derive(Debug, Serialize, ToSchema)]
pub struct AutoAddView {
    /// Id.
    pub id: i64,
    /// Name.
    pub name: String,
    /// Whether it adds anything.
    pub enabled: bool,
    /// Ranges the address must be in, as typed; empty: any.
    pub ranges: Vec<String>,
    /// Part of the maker's name; empty: any.
    pub maker: String,
    /// What the name looks like, with `*` for anything; empty: any.
    pub name_like: String,
    /// Where they go; `null`: where the inbox proposes it.
    pub folder: Option<Named>,
    /// At most so many in 24 hours. The others wait in the inbox.
    pub daily_limit: i32,
    /// Who gets an email about what it added.
    pub tell: Option<Named>,
    /// So many in the last 24 hours.
    pub added: i64,
}

/// What to write down about a rule. A device must have everything that is
/// asked for, and at least one thing is.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct AutoAddRequest {
    /// 1 to 100 characters, one of a kind.
    pub name: String,
    /// Whether it adds anything.
    pub enabled: bool,
    /// Written as in a scan.
    #[serde(default)]
    pub ranges: Vec<String>,
    /// Part of the maker's name, in any case.
    #[serde(default)]
    pub maker: String,
    /// The whole name, in any case; `*` stands for anything.
    #[serde(default)]
    pub name_like: String,
    /// Where they go; `null`: where the inbox proposes it.
    #[serde(default)]
    pub folder_id: Option<i64>,
    /// 1 to 500 in 24 hours.
    pub daily_limit: i32,
    /// Who gets an email about it: yourself, or who gets it now.
    #[serde(default)]
    pub tell: Option<i64>,
}

fn not_found() -> ApiError {
    ApiError::NotFound("The rule was not found.".to_owned())
}

fn taken(e: StoreError) -> ApiError {
    if e.unique_violation() == Some(store::RULE_TAKEN) {
        field_error("name", "There is a rule with that name already.")
    } else {
        ApiError::internal(e)
    }
}

async fn rule_of(conn: &mut PgConnection, id: i64) -> Result<Rule, ApiError> {
    let all = store::rules(conn).await.map_err(ApiError::internal)?;
    all.into_iter().find(|r| r.id == id).ok_or_else(not_found)
}

/// What is wrong with the conditions goes into `wrong`.
fn conditions(body: &AutoAddRequest, wrong: &mut BTreeMap<String, String>) -> RuleFields {
    let ranges = lines(&body.ranges);
    let (maker, name_like) = (body.maker.trim(), body.name_like.trim());
    if ranges.len() > MAX_RANGES {
        wrong.insert("ranges".to_owned(), format!("At most {MAX_RANGES} ranges."));
    } else if !ranges.is_empty()
        && let Err(Wrong::Ranges(why) | Wrong::Exclusions(why)) = Ranges::read(&ranges, &[])
    {
        wrong.insert("ranges".to_owned(), why);
    }
    for (field, text) in [("maker", maker), ("name_like", name_like)] {
        if text.chars().count() > 100 || text.chars().any(char::is_control) {
            wrong.insert(field.to_owned(), "At most 100 characters.".to_owned());
        }
    }
    if name_like.chars().all(|c| c == '*') && !name_like.is_empty() {
        wrong.insert("name_like".to_owned(), "Every name looks like that.".to_owned());
    }
    if ranges.is_empty() && maker.is_empty() && name_like.is_empty() {
        let why = "Say which devices: by range, maker or name.";
        wrong.insert("ranges".to_owned(), why.to_owned());
    }
    RuleFields {
        ranges,
        maker: maker.to_owned(),
        name_like: name_like.to_owned(),
        ..RuleFields::default()
    }
}

/// The body as fields, or everything that is wrong with it. `was` gets the
/// email now.
async fn fields(
    conn: &mut PgConnection,
    caller: &Caller,
    body: &AutoAddRequest,
    names: &Names,
    was: Option<i64>,
) -> Result<RuleFields, ApiError> {
    let mut wrong = BTreeMap::new();
    let conditions = conditions(body, &mut wrong);
    let mut no = |field: &str, why: &str| {
        wrong.insert(field.to_owned(), why.to_owned());
    };
    let name = name(&body.name, 100).unwrap_or_else(|why| {
        no("name", &why);
        String::new()
    });
    if body.folder_id.is_some_and(|f| !names.folders.contains_key(&f)) {
        no("folder_id", "The folder was not found.");
    }
    if !(1..=500).contains(&body.daily_limit) {
        no("daily_limit", "1 to 500 hosts.");
    }
    if let Some(who) = body.tell.filter(|t| Some(*t) != was) {
        if who != caller.access.user_id {
            no("tell", "People ask for this email themselves.");
        } else if users::get(conn, who)
            .await
            .map_err(ApiError::internal)?
            .is_none_or(|u| u.email.is_none())
        {
            no("tell", "Your account has no email address.");
        }
    }
    if !wrong.is_empty() {
        return Err(ApiError::Validation(wrong));
    }
    Ok(RuleFields {
        name,
        enabled: body.enabled,
        folder_id: body.folder_id,
        daily_limit: body.daily_limit,
        tell_user_id: body.tell,
        ..conditions
    })
}

/// Rules as people see them.
async fn views(
    conn: &mut PgConnection,
    rules: Vec<Rule>,
    names: &Names,
) -> Result<Vec<AutoAddView>, ApiError> {
    let counts = store::counts(conn, now() - DAY)
        .await
        .map_err(ApiError::internal)?;
    let mut people: HashMap<i64, String> = HashMap::new();
    for id in rules.iter().filter_map(|r| r.fields.tell_user_id) {
        if let Some(u) = users::get(conn, id).await.map_err(ApiError::internal)? {
            let shown = if u.display_name.is_empty() {
                u.username
            } else {
                u.display_name
            };
            people.insert(id, shown);
        }
    }
    Ok(rules
        .into_iter()
        .map(|r| {
            let f = r.fields;
            AutoAddView {
                id: r.id,
                name: f.name,
                enabled: f.enabled,
                ranges: f.ranges,
                maker: f.maker,
                name_like: f.name_like,
                folder: f.folder_id.map(|id| named(&names.folders, id)),
                daily_limit: f.daily_limit,
                tell: f.tell_user_id.map(|id| named(&people, id)),
                added: counts.get(&r.id).copied().unwrap_or(0),
            }
        })
        .collect())
}

async fn view(conn: &mut PgConnection, rule: Rule, names: &Names) -> Result<AutoAddView, ApiError> {
    views(conn, vec![rule], names).await?.pop().ok_or_else(not_found)
}

fn logged(r: &Rule, names: &Names) -> Value {
    let f = &r.fields;
    json!({
        "name": f.name, "enabled": f.enabled, "ranges": f.ranges, "maker": f.maker, "name_like": f.name_like,
        "folder": f.folder_id.map(|id| names.folders.get(&id)), "daily_limit": f.daily_limit, "tell": f.tell_user_id,
    })
}

/// The rules that add found devices by themselves.
#[utoipa::path(get, path = "/api/v2/discovery/auto-add", tag = "discovery",
    responses((status = 200, body = [AutoAddView]), (status = 403, body = super::ErrorBody)))]
pub async fn list(State(state): State<AppState>, caller: Caller) -> Result<Json<Vec<AutoAddView>>, ApiError> {
    need(&caller)?;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let names = Names::load(&mut conn).await.map_err(ApiError::internal)?;
    let rules = store::rules(&mut conn).await.map_err(ApiError::internal)?;
    Ok(Json(views(&mut conn, rules, &names).await?))
}

/// Adds a rule. It looks at what scans find from now on.
#[utoipa::path(post, path = "/api/v2/discovery/auto-add", tag = "discovery", request_body = AutoAddRequest,
    responses((status = 201, body = AutoAddView), (status = 403, body = super::ErrorBody),
              (status = 409, body = super::ErrorBody), (status = 422, body = super::ErrorBody)))]
pub async fn create(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(body): ApiJson<AutoAddRequest>,
) -> Result<(StatusCode, Json<AutoAddView>), ApiError> {
    need(&caller)?;
    let mut tx = state.store.pool().begin().await.map_err(ApiError::internal)?;
    let names = Names::load(&mut tx).await.map_err(ApiError::internal)?;
    let fields = fields(&mut tx, &caller, &body, &names, None).await?;
    if store::rules(&mut tx).await.map_err(ApiError::internal)?.len() >= MAX_RULES {
        return Err(ApiError::Conflict(format!(
            "There are at most {MAX_RULES} rules."
        )));
    }
    let id = store::save(&mut tx, None, &fields).await.map_err(taken)?;
    let rule = Rule { id, fields };
    let change = (None, Some(logged(&rule, &names)));
    record(
        &mut tx,
        &caller,
        ("auto_add_rule", id),
        ChangeAction::Create,
        change,
    )
    .await?;
    let view = view(&mut tx, rule, &names).await?;
    tx.commit().await.map_err(ApiError::internal)?;
    Ok((StatusCode::CREATED, Json(view)))
}

/// Changes a rule.
#[utoipa::path(put, path = "/api/v2/discovery/auto-add/{id}", tag = "discovery", request_body = AutoAddRequest,
    params(("id" = i64, Path, description = "Rule id")),
    responses((status = 200, body = AutoAddView), (status = 403, body = super::ErrorBody),
              (status = 404, body = super::ErrorBody), (status = 422, body = super::ErrorBody)))]
pub async fn update(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
    ApiJson(body): ApiJson<AutoAddRequest>,
) -> Result<Json<AutoAddView>, ApiError> {
    need(&caller)?;
    let mut tx = state.store.pool().begin().await.map_err(ApiError::internal)?;
    let was = rule_of(&mut tx, id).await?;
    let names = Names::load(&mut tx).await.map_err(ApiError::internal)?;
    let fields = fields(&mut tx, &caller, &body, &names, was.fields.tell_user_id).await?;
    store::save(&mut tx, Some(id), &fields).await.map_err(taken)?;
    let rule = Rule { id, fields };
    let change = (Some(logged(&was, &names)), Some(logged(&rule, &names)));
    record(
        &mut tx,
        &caller,
        ("auto_add_rule", id),
        ChangeAction::Update,
        change,
    )
    .await?;
    let view = view(&mut tx, rule, &names).await?;
    tx.commit().await.map_err(ApiError::internal)?;
    Ok(Json(view))
}

/// Deletes a rule. The hosts that it added stay.
#[utoipa::path(delete, path = "/api/v2/discovery/auto-add/{id}", tag = "discovery",
    params(("id" = i64, Path, description = "Rule id")),
    responses((status = 204), (status = 403, body = super::ErrorBody), (status = 404, body = super::ErrorBody)))]
pub async fn remove(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    need(&caller)?;
    let mut tx = state.store.pool().begin().await.map_err(ApiError::internal)?;
    let was = rule_of(&mut tx, id).await?;
    let names = Names::load(&mut tx).await.map_err(ApiError::internal)?;
    store::delete(&mut tx, id).await.map_err(ApiError::internal)?;
    let change = (Some(logged(&was, &names)), None);
    record(
        &mut tx,
        &caller,
        ("auto_add_rule", id),
        ChangeAction::Delete,
        change,
    )
    .await?;
    tx.commit().await.map_err(ApiError::internal)?;
    Ok(StatusCode::NO_CONTENT)
}

/// A device in the inbox that a rule matches.
#[derive(Debug, Serialize, ToSchema)]
pub struct AutoAddMatch {
    /// Its id in the inbox.
    pub id: i64,
    /// Its name.
    pub name: String,
    /// Its address.
    pub address: String,
}

/// What a rule would match of what is in the inbox now. It adds nothing.
#[utoipa::path(post, path = "/api/v2/discovery/auto-add/matches", tag = "discovery", request_body = AutoAddRequest,
    responses((status = 200, body = [AutoAddMatch]), (status = 403, body = super::ErrorBody),
              (status = 422, body = super::ErrorBody)))]
pub async fn matches(
    State(state): State<AppState>,
    caller: Caller,
    ApiJson(body): ApiJson<AutoAddRequest>,
) -> Result<Json<Vec<AutoAddMatch>>, ApiError> {
    need(&caller)?;
    let mut wrong = BTreeMap::new();
    let fields = conditions(&body, &mut wrong);
    if !wrong.is_empty() {
        return Err(ApiError::Validation(wrong));
    }
    let Some(is) = Match::new(&fields) else {
        return Ok(Json(Vec::new()));
    };
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let open = Which {
        open: true,
        ..Which::default()
    };
    let rows = found::found(&mut conn, &open).await.map_err(ApiError::internal)?;
    Ok(Json(
        rows.into_iter()
            .filter(|r| r.ignored_at.is_none() && is.holds(r))
            .map(|r| AutoAddMatch {
                id: r.id,
                name: name_of(&r.found),
                address: r.found.is.address,
            })
            .collect(),
    ))
}

/// A host that a rule added.
#[derive(Debug, Serialize, ToSchema)]
pub struct AddedView {
    /// The rule's name at the time.
    pub rule: String,
    /// The host; `null` when someone deleted it.
    pub host_id: Option<i64>,
    /// Its name.
    pub host: String,
    /// Where it was found.
    pub address: String,
    /// When (Unix seconds).
    pub at: i64,
}

/// What rules added in the last 90 days, the newest first, 500 at most.
#[utoipa::path(get, path = "/api/v2/discovery/added", tag = "discovery",
    responses((status = 200, body = [AddedView]), (status = 403, body = super::ErrorBody)))]
pub async fn added(State(state): State<AppState>, caller: Caller) -> Result<Json<Vec<AddedView>>, ApiError> {
    need(&caller)?;
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let all = store::added(&mut conn, now() - SHOWN, MOST)
        .await
        .map_err(ApiError::internal)?;
    Ok(Json(
        all.into_iter()
            .map(|a| AddedView {
                rule: a.rule,
                host_id: a.host_id,
                host: a.host,
                address: a.address,
                at: a.at,
            })
            .collect(),
    ))
}
