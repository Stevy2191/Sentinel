//! `/api/v2/mibs`: files that give SNMP values their names (phase 3, G1).
//! Everyone reads; adding and deleting needs `settings.manage`. Developer
//! notes: `v2/docs/dev/mibs.md`.

use std::collections::BTreeSet;

use axum::extract::{DefaultBodyLimit, FromRequest, Path, Query, Request, State};
use axum::http::StatusCode;
use axum::routing::{delete, get};
use axum::{Json, Router};
use base64::Engine;
use sentinel_mibs::{Entry, Kind, Limits, Mibs, Module, Problem, Unpacked};
use sentinel_store::audit::{self, AuditEvent, Outcome};
use sentinel_store::mib_files::{self as store, MibSource};
use serde::{Deserialize, Serialize};
use serde_json::json;
use utoipa::{IntoParams, ToSchema};

use super::auth::{Caller, field_error};
use super::{ApiError, ApiJson, AppState};
use crate::access::Permission;
use crate::mibs::{self, MibError};

/// An upload, in base64.
const MAX_UPLOAD: usize = 48 << 20;
/// What one may hold.
const LIMITS: Limits = Limits {
    files: 500,
    file: 4 << 20,
    total: 32 << 20,
};
/// Files in the library.
const MOST: usize = 2_000;
/// Bytes of all of them. In memory they take about ten times that.
const ALL: i64 = 32 << 20;
/// Entries in an answer.
const SHOWN: usize = 2_000;

/// The routes.
pub fn routes() -> Router<AppState> {
    let upload = DefaultBodyLimit::max(MAX_UPLOAD);
    Router::new()
        .route("/", get(list).post(add).layer(upload))
        .route("/tree", get(tree))
        .route("/search", get(search))
        .route("/modules/{name}", get(module))
        .route("/{id}", delete(remove))
        .route("/{id}/problems", get(problems))
}

/// All MIB files.
#[derive(Debug, Serialize, ToSchema)]
pub struct MibLibrary {
    /// Those that people added, by name.
    pub files: Vec<MibFile>,
    /// The modules that came with Sentinel.
    pub shipped: Vec<MibModule>,
}

/// A file that someone added.
#[derive(Debug, Serialize, ToSchema)]
pub struct MibFile {
    /// Its id. Adding it again makes a new one.
    pub id: i64,
    /// What it was called.
    pub file: String,
    /// What is in it.
    pub modules: Vec<MibModule>,
    /// Its length in bytes.
    pub bytes: i64,
    /// Who added it.
    pub added_by: String,
    /// When (Unix seconds).
    pub added_at: i64,
}

/// A module: what a MIB file defines under one name.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct MibModule {
    /// Its name, such as `UPS-MIB`.
    pub name: String,
    /// Values that a device can be asked for.
    pub values: usize,
    /// Traps.
    pub traps: usize,
    /// Modules that it needs and that are not there. Add the files with
    /// them too, or some of its values have no place.
    pub missing: Vec<String>,
}

/// Files to add.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct MibUpload {
    /// The files, or zips of them.
    pub files: Vec<MibUploadFile>,
}

/// A file to add.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct MibUploadFile {
    /// What it is called.
    pub name: String,
    /// The content in base64.
    pub content: String,
}

/// What became of a file.
#[derive(Debug, Serialize, ToSchema)]
pub struct MibAdded {
    /// The file.
    pub file: String,
    /// `added`, `replaced`, `shipped` (came with Sentinel, nothing to do) or
    /// `refused`.
    pub result: String,
    /// Why it was refused.
    pub message: Option<String>,
    /// What is in it.
    pub modules: Vec<MibModule>,
    /// What is not as it should be, the serious things first (50 at most).
    /// The rest of the file is of use anyway.
    pub problems: Vec<MibProblem>,
}

/// Something in a MIB file that is not as it should be.
#[derive(Debug, Serialize, ToSchema)]
pub struct MibProblem {
    /// The module.
    pub module: String,
    /// Line of the file, from 1.
    pub line: Option<u32>,
    /// What it is.
    pub text: String,
    /// Something is likely to be missing for it.
    pub serious: bool,
}

/// Something that a MIB file names.
#[derive(Debug, Serialize, ToSchema)]
pub struct MibEntry {
    /// Its number.
    pub oid: String,
    /// Its name.
    pub name: String,
    /// The module that defines it.
    pub module: Option<String>,
    /// `folder`, `value`, `table`, `row`, `column` or `trap`.
    pub kind: String,
    /// How much is directly below it.
    pub children: usize,
    /// A device can be asked for it.
    pub readable: bool,
    /// It is a setting that the device lets be changed. Sentinel only reads.
    pub writable: bool,
    /// Its type as the file calls it.
    pub type_name: String,
    /// The SNMP type below that, such as `Integer32` or `OCTET STRING`.
    pub base: String,
    /// Its unit.
    pub units: String,
    /// What its numbers mean.
    pub words: Vec<MibWord>,
    /// What tells the rows of its table apart.
    pub index: Vec<String>,
    /// What the file says about it.
    pub description: String,
}

/// What a number means.
#[derive(Debug, Serialize, ToSchema)]
pub struct MibWord {
    /// The number.
    pub value: i64,
    /// The word.
    pub word: String,
}

/// A place in the tree.
#[derive(Debug, Serialize, ToSchema)]
pub struct MibPlace {
    /// What is here.
    pub entry: MibEntry,
    /// What it is below, from the top.
    pub above: Vec<MibEntry>,
    /// What is directly below it.
    pub below: Vec<MibEntry>,
}

/// A module with what is in it.
#[derive(Debug, Serialize, ToSchema)]
pub struct MibModuleDetail {
    /// Values that a device can be asked for (2,000 at most).
    pub values: Vec<MibEntry>,
    /// Its traps.
    pub traps: Vec<MibEntry>,
}

/// Where in the tree.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct MibTreeParams {
    /// A number or a name: `1.3.6.1.2.1`, `ifTable`, `IF-MIB::ifDescr`.
    /// Left out: the top.
    #[serde(default)]
    pub at: String,
}

/// What to look for.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct MibSearchParams {
    /// Part of a name, or a number.
    pub q: String,
}

pub(super) fn failed(e: MibError) -> ApiError {
    match e {
        MibError::Slow => ApiError::Unavailable(
            "Reading the MIB files takes too long. Try again in a minute, or add fewer.".to_owned(),
        ),
        MibError::Read(e) => ApiError::Conflict(e),
        MibError::Store(e) => ApiError::internal(e),
    }
}

fn shown(m: Module) -> MibModule {
    MibModule {
        name: m.name,
        values: m.values,
        traps: m.traps,
        missing: m.missing,
    }
}

fn problem(p: Problem) -> MibProblem {
    MibProblem {
        module: p.module,
        line: p.line,
        text: p.text,
        serious: p.serious,
    }
}

fn entry(e: Entry) -> MibEntry {
    let kind = match e.kind {
        Kind::Folder => "folder",
        Kind::Value => "value",
        Kind::Table => "table",
        Kind::Row => "row",
        Kind::Column => "column",
        Kind::Trap => "trap",
    };
    MibEntry {
        oid: e.oid,
        name: e.name,
        module: e.module,
        kind: kind.to_owned(),
        children: e.children,
        readable: e.readable,
        writable: e.writable,
        type_name: e.type_name,
        base: e.base,
        units: e.units,
        words: e
            .words
            .into_iter()
            .map(|(value, word)| MibWord { value, word })
            .collect(),
        index: e.index,
        description: e.description,
    }
}

/// Modules by name, in this order; those that could not be read are left
/// out.
fn of(modules: &[Module], names: &[String]) -> Vec<MibModule> {
    names
        .iter()
        .filter_map(|n| modules.iter().find(|m| m.name == *n).cloned())
        .map(shown)
        .collect()
}

/// All MIB files, with what each defines and what it still needs.
#[utoipa::path(get, path = "/api/v2/mibs", tag = "mibs",
    responses((status = 200, body = MibLibrary), (status = 401, body = super::ErrorBody),
              (status = 503, body = super::ErrorBody)))]
pub async fn list(State(state): State<AppState>, _caller: Caller) -> Result<Json<MibLibrary>, ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let files = store::list(&mut conn).await.map_err(ApiError::internal)?;
    drop(conn);
    let modules = mibs::current(&state.store).await.map_err(failed)?.modules();
    Ok(Json(MibLibrary {
        files: files
            .into_iter()
            .map(|f| MibFile {
                id: f.id,
                modules: of(&modules, &f.modules),
                file: f.file_name,
                bytes: f.bytes,
                added_by: f.added_by,
                added_at: f.added_at,
            })
            .collect(),
        shipped: modules.into_iter().filter(|m| m.shipped).map(shown).collect(),
    }))
}

/// A file of an upload while it is looked at.
enum Seen {
    New(MibSource),
    Shipped(String, Vec<String>),
    Refused(String, String),
}

/// Takes an upload apart and looks at each file by itself.
fn look(upload: Vec<MibUploadFile>) -> Vec<Seen> {
    let mut out = Unpacked::default();
    for f in upload {
        match base64::engine::general_purpose::STANDARD.decode(&f.content) {
            Ok(content) => sentinel_mibs::unpack(&f.name, content, LIMITS, &mut out),
            Err(_) => out
                .refused
                .push((f.name, "It did not arrive in one piece.".to_owned())),
        }
    }
    let mut taken: BTreeSet<String> = BTreeSet::new();
    let mut seen: Vec<Seen> = Vec::new();
    for (file, content) in out.files {
        let read = sentinel_mibs::text(&content)
            .and_then(|text| sentinel_mibs::modules_in(&text).map(|modules| (text, modules)));
        seen.push(match read {
            Err(e) => Seen::Refused(file, e.to_string()),
            Ok((_, modules)) if modules.iter().all(|m| sentinel_mibs::shipped(m)) => {
                Seen::Shipped(file, modules)
            }
            Ok((source, modules)) => {
                if let Some(m) = modules.iter().find(|m| taken.contains(*m)) {
                    Seen::Refused(file, format!("{m} is in another of these files too."))
                } else {
                    taken.extend(modules.iter().cloned());
                    Seen::New(MibSource {
                        file_name: file,
                        modules,
                        source,
                    })
                }
            }
        });
    }
    seen.extend(out.refused.into_iter().map(|(f, why)| Seen::Refused(f, why)));
    seen
}

/// Adds MIB files, or zips of them. A file takes the place of one with the
/// same modules. Each file has its own result; what is not a MIB is refused
/// and does not hold up the others.
#[utoipa::path(post, path = "/api/v2/mibs", tag = "mibs", request_body = MibUpload,
    responses((status = 200, body = [MibAdded]), (status = 403, body = super::ErrorBody),
              (status = 409, description = "They cannot be read together with the others", body = super::ErrorBody),
              (status = 413, body = super::ErrorBody), (status = 422, body = super::ErrorBody),
              (status = 503, description = "Reading them takes too long", body = super::ErrorBody)))]
pub async fn add(
    State(state): State<AppState>,
    caller: Caller,
    request: Request,
) -> Result<Json<Vec<MibAdded>>, ApiError> {
    // Before reading something this large.
    caller.require(Permission::SettingsManage)?;
    let ApiJson(body) = ApiJson::<MibUpload>::from_request(request, &state).await?;
    if body.files.is_empty() {
        return Err(field_error("files", "Pick at least one file."));
    }
    let seen = tokio::task::spawn_blocking(move || look(body.files))
        .await
        .map_err(ApiError::internal)?;
    let mut tx = state.store.pool().begin().await.map_err(ApiError::internal)?;
    store::lock(&mut tx).await.map_err(ApiError::internal)?;
    let mut there = store::list(&mut tx).await.map_err(ApiError::internal)?;
    let mut out: Vec<(MibAdded, Vec<String>)> = Vec::new();
    let mut names: Vec<String> = Vec::new();
    for s in seen {
        let (file, result, message, modules) = match s {
            Seen::Refused(file, why) => (file, "refused", Some(why), Vec::new()),
            Seen::Shipped(file, modules) => (file, "shipped", None, modules),
            Seen::New(new) => {
                let shares = |f: &store::MibFile| f.modules.iter().any(|m| new.modules.contains(m));
                let within = |f: &store::MibFile| f.modules.iter().all(|m| new.modules.contains(m));
                if let Some(other) = there.iter().find(|f| shares(f) && !within(f)) {
                    let why = format!(
                        "{} has some of the same modules, and others too. Delete it first.",
                        other.file_name
                    );
                    (new.file_name, "refused", Some(why), Vec::new())
                } else {
                    let old: Vec<i64> = there.iter().filter(|f| shares(f)).map(|f| f.id).collect();
                    for id in &old {
                        store::delete(&mut tx, *id).await.map_err(ApiError::internal)?;
                    }
                    there.retain(|f| !old.contains(&f.id));
                    let id = store::add(&mut tx, &new, &caller.user.username)
                        .await
                        .map_err(ApiError::internal)?;
                    names.push(new.file_name.clone());
                    there.push(store::MibFile {
                        id,
                        file_name: new.file_name.clone(),
                        modules: new.modules.clone(),
                        bytes: i64::try_from(new.source.len()).unwrap_or(i64::MAX),
                        added_by: String::new(),
                        added_at: 0,
                    });
                    let result = if old.is_empty() { "added" } else { "replaced" };
                    (new.file_name, result, None, new.modules)
                }
            }
        };
        out.push((
            MibAdded {
                file,
                result: result.to_owned(),
                message,
                modules: Vec::new(),
                problems: Vec::new(),
            },
            modules,
        ));
    }
    if there.len() > MOST || there.iter().map(|f| f.bytes).sum::<i64>() > ALL {
        return Err(ApiError::Conflict(format!(
            "Sentinel keeps {MOST} MIB files with {} MB at most. Delete those you do not need.",
            ALL >> 20
        )));
    }
    let library = if names.is_empty() {
        mibs::current(&state.store).await.map_err(failed)?
    } else {
        let (stamp, library) = mibs::after(&mut tx).await.map_err(failed)?;
        let count = names.len();
        names.truncate(100);
        record(
            &mut tx,
            &caller,
            "mib.add",
            None,
            json!({ "files": names, "count": count }),
        )
        .await?;
        tx.commit().await.map_err(ApiError::internal)?;
        mibs::keep(stamp, library.clone());
        library
    };
    let modules = library.modules();
    Ok(Json(
        out.into_iter()
            .map(|(added, names)| MibAdded {
                modules: of(&modules, &names),
                problems: if added.result == "shipped" || names.is_empty() {
                    Vec::new()
                } else {
                    library.problems(&names).into_iter().map(problem).collect()
                },
                ..added
            })
            .collect(),
    ))
}

/// Deletes a file. Checks and profiles go on: they know numbers, not names.
#[utoipa::path(delete, path = "/api/v2/mibs/{id}", tag = "mibs",
    params(("id" = i64, Path, description = "The file")),
    responses((status = 204), (status = 403, body = super::ErrorBody), (status = 404, body = super::ErrorBody)))]
pub async fn remove(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    caller.require(Permission::SettingsManage)?;
    let mut tx = state.store.pool().begin().await.map_err(ApiError::internal)?;
    let name = store::delete(&mut tx, id)
        .await
        .map_err(ApiError::internal)?
        .ok_or_else(not_found)?;
    record(&mut tx, &caller, "mib.delete", Some(&name), json!({})).await?;
    tx.commit().await.map_err(ApiError::internal)?;
    Ok(StatusCode::NO_CONTENT)
}

/// What is not as it should be in a file.
#[utoipa::path(get, path = "/api/v2/mibs/{id}/problems", tag = "mibs",
    params(("id" = i64, Path, description = "The file")),
    responses((status = 200, body = [MibProblem]), (status = 404, body = super::ErrorBody)))]
pub async fn problems(
    State(state): State<AppState>,
    _caller: Caller,
    Path(id): Path<i64>,
) -> Result<Json<Vec<MibProblem>>, ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(ApiError::internal)?;
    let files = store::list(&mut conn).await.map_err(ApiError::internal)?;
    drop(conn);
    let file = files.into_iter().find(|f| f.id == id).ok_or_else(not_found)?;
    let library = mibs::current(&state.store).await.map_err(failed)?;
    let found = library.problems(&file.modules);
    Ok(Json(found.into_iter().map(problem).collect()))
}

/// What a module defines: values that a device can be asked for, and traps.
#[utoipa::path(get, path = "/api/v2/mibs/modules/{name}", tag = "mibs",
    params(("name" = String, Path, description = "The module, such as `UPS-MIB`")),
    responses((status = 200, body = MibModuleDetail), (status = 404, body = super::ErrorBody)))]
pub async fn module(
    State(state): State<AppState>,
    _caller: Caller,
    Path(name): Path<String>,
) -> Result<Json<MibModuleDetail>, ApiError> {
    let library = mibs::current(&state.store).await.map_err(failed)?;
    if !library.modules().iter().any(|m| m.name == name) {
        return Err(ApiError::NotFound("There is no such MIB.".to_owned()));
    }
    let (values, traps) = library.of_module(&name);
    let all = |v: Vec<Entry>| v.into_iter().take(SHOWN).map(entry).collect();
    Ok(Json(MibModuleDetail {
        values: all(values),
        traps: all(traps),
    }))
}

/// A number, or the number of a name.
pub(crate) fn number(library: &Mibs, at: &str) -> Option<Vec<u32>> {
    let at = at.trim().trim_start_matches('.');
    if at.is_empty() {
        return Some(Vec::new());
    }
    if at.starts_with(|c: char| c.is_ascii_digit()) {
        let parts: Result<Vec<u32>, _> = at.split('.').map(str::parse).collect();
        return parts.ok().filter(|p| p.len() <= 128);
    }
    library.number(at)
}

/// A place in the tree with what is directly below it.
#[utoipa::path(get, path = "/api/v2/mibs/tree", tag = "mibs", params(MibTreeParams),
    responses((status = 200, body = MibPlace), (status = 404, body = super::ErrorBody)))]
pub async fn tree(
    State(state): State<AppState>,
    _caller: Caller,
    Query(params): Query<MibTreeParams>,
) -> Result<Json<MibPlace>, ApiError> {
    let library = mibs::current(&state.store).await.map_err(failed)?;
    let nothing = || ApiError::NotFound("No MIB names this.".to_owned());
    let oid = number(&library, &params.at).ok_or_else(nothing)?;
    let here = library.entry(&oid).ok_or_else(nothing)?;
    Ok(Json(MibPlace {
        entry: entry(here),
        above: (1..oid.len())
            .filter_map(|n| library.entry(oid.get(..n)?))
            .map(entry)
            .collect(),
        below: library
            .children(&oid)
            .into_iter()
            .take(SHOWN)
            .map(entry)
            .collect(),
    }))
}

/// Things with this in their name (100 at most), or what is at a number.
#[utoipa::path(get, path = "/api/v2/mibs/search", tag = "mibs", params(MibSearchParams),
    responses((status = 200, body = [MibEntry]), (status = 401, body = super::ErrorBody)))]
pub async fn search(
    State(state): State<AppState>,
    _caller: Caller,
    Query(params): Query<MibSearchParams>,
) -> Result<Json<Vec<MibEntry>>, ApiError> {
    let library = mibs::current(&state.store).await.map_err(failed)?;
    let q = params.q.trim();
    let digits = q
        .trim_start_matches('.')
        .starts_with(|c: char| c.is_ascii_digit());
    let found = if digits {
        let oid = number(&library, q).unwrap_or_default();
        library
            .entry(&oid)
            .filter(|_| !oid.is_empty())
            .into_iter()
            .collect()
    } else {
        library.search(q, 100)
    };
    Ok(Json(found.into_iter().map(entry).collect()))
}

fn not_found() -> ApiError {
    ApiError::NotFound("The MIB file was not found.".to_owned())
}

async fn record(
    conn: &mut sqlx::PgConnection,
    caller: &Caller,
    action: &str,
    file: Option<&str>,
    detail: serde_json::Value,
) -> Result<(), ApiError> {
    audit::audit(
        conn,
        &caller.actor(),
        &caller.origin(),
        &AuditEvent {
            action,
            outcome: Outcome::Success,
            target: Some(("mib", file.unwrap_or_default())),
            detail,
        },
    )
    .await
    .map(|_| ())
    .map_err(ApiError::internal)
}
