//! Changes that an assistant proposes. One proposal is a plan of steps, each
//! a request to Sentinel's API. It waits until the person that the assistant
//! works for says yes, in the web app; then the steps run in order, as that
//! person, until one fails.
//!
//! What the person decides on is worked out here from the request itself:
//! what it does, to what, and what each field was. The assistant's own words
//! are shown beside it, as its words.

use std::collections::BTreeMap;

use sentinel_store::assistants::{self as store, NewProposal, Proposal};
use sentinel_store::audit::{Outcome, redact};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use utoipa::ToSchema;

use super::catalog::Class;
use super::dispatch::{Answer, Ask, ask, fill, fill_path};
use super::links::{self, Link, Links, RELATIVES};
use super::spec::{Operation, SPEC, Spec, reference};
use super::{assistant, note};
use crate::access::Access;
use crate::api::auth::Caller;
use crate::api::request::{current_request_id, with_id};
use crate::api::{ApiError, AppState};
use crate::scheduler::ProbeKind;

/// Most steps of one proposal.
pub const MAX_STEPS: usize = 40;
/// Most proposals of one person that wait.
pub const MAX_WAITING: i64 = 20;
/// Longest a step's body may be, as text.
const MAX_BODY: usize = 64 * 1024;
/// What the steps are sealed for.
const CONTEXT: &str = "assistant proposal";
/// Fields with which a request would use what is a person's own.
const PERSONAL: [&str; 2] = ["own_credential", "device_key"];
/// Where to find the name of what a field of a body points at.
const POINTERS: [(&str, &str); 6] = [
    ("hosts", "/hosts"),
    ("host_id", "/hosts"),
    ("host_ids", "/hosts"),
    ("folder_id", "/folders"),
    ("host_group_id", "/host-groups"),
    ("time_period_id", "/time-periods"),
];
/// Turns off or on one thing that hosts report, on several of them.
const SEVERAL_OFFERS: &str = "POST /devices/offers";
/// The same on one host, and adds checks.
const HOST_OFFERS: &str = "POST /hosts/{id}/offers";
/// Operations whose answer is what the assistant asked for, or says what was
/// left out. It is kept for the assistant. Only these: the person who says yes
/// may see more than an assistant, so an answer that shows people, media
/// servers or a new key must not be here.
const ANSWERS: [&str; 19] = [
    "POST /configs/copy",
    "POST /devices/around",
    "POST /devices/detect",
    "POST /discovery/certificates/watch",
    "POST /discovery/found/add",
    "POST /hosts/bulk/apply",
    "POST /hosts/several/add",
    "POST /hosts/several/look",
    "POST /hosts/{id}/check-now",
    "POST /hosts/{id}/config/copy",
    "POST /maps/address-search",
    "POST /outside/check-now",
    "POST /outside/look",
    "POST /parents/found/accept",
    "POST /parents/found/decline",
    "POST /problems/actions",
    "POST /snmp-checks/profile",
    "POST /tags/needs-a-look/accept",
    "POST /wall-jacks",
];
/// The longest answer that is kept, in bytes.
const MAX_RESULT: usize = 200_000;
/// Most names looked up for one step.
const MAX_NAMES: usize = 20;

/// One request of a proposal.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    /// `POST`, `PUT`, `PATCH` or `DELETE`.
    pub method: String,
    /// Such as `/hosts/12`, below `/api/v2`.
    pub path: String,
    /// The query.
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub query: Map<String, Value>,
    /// The body.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<Value>,
}

/// Something a step is about.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[schema(as = AssistantAbout)]
pub struct About {
    /// `host`, `folder`, `service`, ...
    pub kind: String,
    /// Its id.
    pub id: String,
    /// Its name.
    pub name: String,
}

/// A field that a step sets.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[schema(as = AssistantField)]
pub struct Field {
    /// The field.
    pub field: String,
    /// What it was when this was proposed, where Sentinel knows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<Value>,
    /// What it will be; `{step1.id}` is what step 1 makes.
    pub after: Value,
}

/// A step, for the person who decides.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[schema(as = AssistantStep)]
pub struct StepView {
    /// What it does, in Sentinel's words.
    pub does: String,
    /// The request, such as `PUT /hosts/12`.
    pub request: String,
    /// What it is about.
    pub about: Vec<About>,
    /// What it sets. Fields that stay the same are left out.
    pub fields: Vec<Field>,
    /// Fields that have something now and that the request could not keep, so
    /// they may be emptied.
    pub left_out: Vec<Field>,
    /// Links between hosts that it takes away, such as `ups-01 behind
    /// core-sw-01`, counting what the steps before it do.
    #[serde(default)]
    pub takes_away: Vec<String>,
}

/// How a step went.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[schema(as = AssistantOutcome)]
pub struct StepOutcome {
    /// The request.
    #[serde(default)]
    pub request: String,
    /// It worked.
    pub ok: bool,
    /// The change waits under Review changes, because every change does.
    #[serde(default)]
    pub held: bool,
    /// The id of what it made or changed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    /// Why not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// What it answered, for the few that are proposed for their answer, such
    /// as whether a device accepts a credential. Not in a list of proposals.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(value_type = Option<Object>)]
    pub result: Option<Value>,
}

/// A proposal, for the person who decides.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[schema(as = AssistantProposal)]
pub struct ProposalView {
    /// Id.
    pub id: i64,
    /// The assistant: the name of its token.
    pub app: String,
    /// What it is about, in the assistant's words.
    pub title: String,
    /// Why, in the assistant's words.
    pub why: String,
    /// `waiting`, `running`, `done`, `failed`, `rejected` or `expired`.
    pub state: String,
    /// When it was proposed (RFC 3339, UTC).
    pub created_at: String,
    /// Until when it waits (RFC 3339, UTC).
    pub expires_at: String,
    /// When it was decided (RFC 3339, UTC).
    pub decided_at: Option<String>,
    /// What it does. Empty once decided.
    pub steps: Vec<StepView>,
    /// How each step went; those after a failure did not run.
    pub outcome: Vec<StepOutcome>,
    /// What the person said with a no.
    pub answer: Option<String>,
}

/// A step as it is kept.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Kept {
    step: Step,
    view: StepView,
    /// The fields that the request can set, as they were.
    #[serde(default)]
    before: Option<BTreeMap<String, Value>>,
    /// The fields that the assistant named itself. The others stay as they
    /// are when the step runs.
    #[serde(default)]
    named: Option<Vec<String>>,
    /// The links between hosts that the person was told it takes away.
    #[serde(default)]
    gone: Vec<Link>,
}

/// What became of something an assistant proposed.
#[derive(Debug, Clone, Serialize)]
pub struct Proposed {
    /// Its id.
    pub id: i64,
    /// What the assistant should look at again.
    pub notes: Vec<String>,
}

/// Why something could not be proposed.
#[derive(Debug)]
pub enum Refused {
    /// What is wrong with it.
    Wrong(Vec<String>),
    /// Sentinel could not do it.
    Failed(ApiError),
}

impl From<ApiError> for Refused {
    fn from(e: ApiError) -> Self {
        Self::Failed(e)
    }
}

fn internal(e: impl std::fmt::Display) -> ApiError {
    ApiError::internal(e)
}

/// What a proposal may be made of. A network tool is a test, but not every
/// target is one that an assistant may pick alone (`tools::asks_a_stranger`).
fn may_propose(op: &Operation) -> bool {
    op.class == Class::Change || op.key == super::tools::NETWORK_TOOL
}

/// Text to show, without what could make it look like something else.
fn plain(text: &str) -> String {
    text.trim()
        .chars()
        .filter(|c| (!c.is_control() || *c == '\n') && !hidden(*c))
        .collect()
}

/// A character that shows nothing, or turns the direction of what follows:
/// a person would say yes to something else than they read.
pub(super) fn hidden(c: char) -> bool {
    matches!(c,
        '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}'
        | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{e0000}'..='\u{e007f}')
}

/// Goes through every text and every field name in a value.
fn each(value: &Value, on: &mut impl FnMut(Option<&str>, &Value)) {
    match value {
        Value::Object(map) => {
            for (k, v) in map {
                on(Some(k), v);
                each(v, on);
            }
        }
        Value::Array(items) => items.iter().for_each(|v| each(v, on)),
        _ => on(None, value),
    }
}

/// What is wrong with a request, whoever asks for it.
pub(super) fn wrong_with(op: &Operation, step: &Step) -> Vec<String> {
    let mut wrong = Spec::check_query(op, &step.query);
    match (&op.body, &step.body) {
        (Some(schema), Some(body)) => {
            wrong.extend(SPEC.check(schema, body));
            if body.to_string().len() > MAX_BODY {
                wrong.push("the body is too large".to_owned());
            }
        }
        (Some(_), None) if op.needs_body => wrong.push("a body is needed".to_owned()),
        (None, Some(_)) => wrong.push("it takes no body".to_owned()),
        _ => {}
    }
    if let Some(body) = &step.body {
        if redact(body) != *body {
            wrong.push(
                "leave out passwords, keys and other secrets: the person types those into Sentinel"
                    .to_owned(),
            );
        }
        each(body, &mut |name, v| {
            // Texts come without a name, each once.
            if name.or(v.as_str()).is_some_and(|t| t.chars().any(hidden)) {
                wrong.push("leave out characters that cannot be seen".to_owned());
            }
            if name.is_some_and(|n| PERSONAL.contains(&n)) && !v.is_null() {
                wrong.push("a person's own sign-in is not for an assistant".to_owned());
            }
        });
    }
    wrong
}

/// The settings of a check, which the API's description does not know.
fn wrong_check(kind: Option<&Value>, params: Option<&Value>) -> Vec<String> {
    let (Some(kind), Some(params)) = (kind.and_then(Value::as_str), params) else {
        return Vec::new();
    };
    match ProbeKind::parse(kind) {
        // Names of values become numbers first.
        None | Some(ProbeKind::Snmp) => Vec::new(),
        Some(kind) => crate::probes::check_params(kind, params)
            .err()
            .into_iter()
            .flatten()
            .map(|(field, why)| format!("params.{field}: {why}"))
            .collect(),
    }
}

/// What a step turns off, on or into a check, of what hosts report: the names,
/// and what is wrong with it. The API skips what a host does not have, so a
/// person would say yes to nothing.
#[derive(Debug, Default)]
struct Offers {
    off: Vec<String>,
    on: Vec<String>,
    watch: Vec<String>,
    wrong: Vec<String>,
}

async fn offers(state: &AppState, who: &Caller, op: &Operation, step: &Step) -> Option<Offers> {
    let body = step.body.as_ref()?;
    let list = |field: &str| body[field].as_array().cloned().unwrap_or_default();
    let (hosts, asked) = match op.key.as_str() {
        SEVERAL_OFFERS => {
            let field = if body["ignore"] == true {
                "ignore"
            } else {
                "restore"
            };
            let hosts = list("hosts").iter().filter_map(Value::as_i64).collect();
            (hosts, vec![(field, body["offer"].clone())])
        }
        HOST_OFFERS => {
            let id = step.path.split('/').nth(2).and_then(|s| s.parse().ok());
            let all = ["ignore", "restore", "watch"].into_iter();
            let asked = all.flat_map(|f| list(f).into_iter().map(move |o| (f, o)));
            (Vec::from_iter(id), asked.collect())
        }
        _ => return None,
    };
    // One that an earlier step makes has nothing yet.
    let known: Vec<i64> = hosts.into_iter().take(MAX_NAMES).collect();
    let mut there = Vec::new();
    for id in &known {
        let a = ask(state, who, &Ask::get(format!("/hosts/{id}/offers"))).await;
        there.extend(a.body["offers"].as_array().cloned().unwrap_or_default());
    }
    let mut out = Offers::default();
    for (field, o) in asked {
        let kind = o["kind"].as_str().unwrap_or("snmp");
        let same = |t: &&Value| {
            t["kind"] == kind
                && t["metric"] == o["metric"]
                && t["instance"].as_str() == Some(o["instance"].as_str().unwrap_or_default())
        };
        let Some(found) = there.iter().find(same) else {
            if !known.is_empty() {
                out.wrong.push(format!(
                    "no such thing on this host: kind {kind}, metric {}, instance {}. Take all three as they \
                     are in GET /hosts/{{id}}/offers",
                    o["metric"], o["instance"]
                ));
            }
            continue;
        };
        let name = plain(found["name"].as_str().unwrap_or_default());
        match field {
            "ignore" => out.off.push(name),
            "restore" => out.on.push(name),
            _ => out.watch.push(name),
        }
    }
    Some(out)
}

impl Offers {
    /// What it does, for a person.
    fn does(&self) -> Option<String> {
        let say = |what: &str, names: &[String]| {
            (!names.is_empty()).then(|| {
                let shown: Vec<String> = names
                    .iter()
                    .take(MAX_NAMES)
                    .map(|n| format!("\u{201c}{n}\u{201d}"))
                    .collect();
                let more = names.len() - shown.len();
                let more = if more == 0 {
                    String::new()
                } else {
                    format!(" and {more} more")
                };
                format!("{what} {}{more}", shown.join(", "))
            })
        };
        let parts: Vec<String> = [
            say("Turns monitoring off for", &self.off),
            say("Turns monitoring on again for", &self.on),
            say("Adds a check of", &self.watch),
        ]
        .into_iter()
        .flatten()
        .collect();
        (!parts.is_empty()).then(|| parts.join(". "))
    }
}

/// What a switch does, by the side it is turned to.
fn switched(op: &Operation, body: Option<&Value>) -> Option<String> {
    let body = body?;
    let what = match op.key.as_str() {
        "POST /hosts/{id}/state" => "all checks of a host",
        "POST /services/{id}/state" => "a check",
        "PUT /hosts/{id}/alerts" => {
            let side = if body["on"].as_bool()? { "on" } else { "off" };
            return Some(format!("Turns alerts of a host {side}"));
        }
        _ => return None,
    };
    let does = match body["state"].as_str()? {
        "disabled" => "Disables",
        "paused" => "Pauses",
        "enabled" => "Turns on",
        _ => return None,
    };
    Some(format!("{does} {what}"))
}

/// The steps before this one that it uses, when one of them is not before.
fn wrong_reference(step: &Step, i: usize) -> Option<String> {
    let mut late = None;
    let mut look = |text: &str| {
        if let Some((n, _)) = reference(text).filter(|(n, _)| *n > i) {
            late = Some(format!("{{step{n}...}} is not a step before this one"));
        }
    };
    step.path.split('/').for_each(&mut look);
    let mut values = |v: &Value| {
        each(v, &mut |_, v| {
            if let Some(s) = v.as_str() {
                look(s);
            }
        });
    };
    step.query.values().for_each(&mut values);
    step.body.iter().for_each(&mut values);
    late
}

/// Reads one thing: from its own address, or from the list it is in.
pub(super) async fn one(state: &AppState, who: &Caller, path: &str) -> Option<Value> {
    let looks = |p: &str| SPEC.find("GET", p).is_some_and(|o| o.class == Class::Look);
    if path.split('/').any(|s| reference(s).is_some()) {
        return None;
    }
    if looks(path) {
        let a = ask(state, who, &Ask::get(path)).await;
        return (a.ok() && a.body.is_object()).then_some(a.body);
    }
    let (list, id) = path.rsplit_once('/')?;
    if !looks(list) {
        return None;
    }
    let a = ask(state, who, &Ask::get(list)).await;
    let items = a.body.as_array()?;
    let is = |v: &&Value| {
        ["id", "key", "group_id", "slug"].iter().any(|k| match &v[*k] {
            Value::String(s) => s == id,
            Value::Number(n) => n.to_string() == id,
            _ => false,
        })
    };
    items.iter().find(is).cloned()
}

fn name_of(v: &Value) -> Option<String> {
    ["name", "title", "display_name", "label"]
        .iter()
        .find_map(|k| v[*k].as_str())
        .map(str::to_owned)
}

/// `hosts` becomes `host`.
fn singular(word: &str) -> String {
    let word = word.replace('-', " ");
    word.strip_suffix("ies").map_or_else(
        || word.strip_suffix('s').unwrap_or(&word).to_owned(),
        |w| format!("{w}y"),
    )
}

/// The names of what a request points at.
async fn about(state: &AppState, who: &Caller, op: &Operation, step: &Step) -> Vec<About> {
    let mut out: Vec<About> = Vec::new();
    let mut at = String::new();
    let mut before = "";
    for (name, s) in op.path.split('/').zip(step.path.split('/')).skip(1) {
        at.push('/');
        at.push_str(s);
        if name.starts_with('{')
            && let Some(name) = one(state, who, &at).await.as_ref().and_then(name_of)
        {
            out.push(About {
                kind: singular(before),
                id: s.to_owned(),
                name,
            });
        }
        before = s;
    }
    let mut points = Vec::new();
    if let Some(body) = &step.body {
        for (field, list) in POINTERS {
            match &body[field] {
                Value::Array(ids) => points.extend(ids.iter().map(|id| (list, id.clone()))),
                id => points.push((list, id.clone())),
            }
        }
        if step.path.starts_with("/folders") {
            points.push(("/folders", body["parent_id"].clone()));
        }
    }
    for (list, id) in points
        .into_iter()
        .filter_map(|(l, id)| Some((l, id.as_i64()?)))
        .take(MAX_NAMES)
    {
        if let Some(name) = one(state, who, &format!("{list}/{id}"))
            .await
            .as_ref()
            .and_then(name_of)
        {
            out.push(About {
                kind: singular(list.trim_start_matches('/')),
                id: id.to_string(),
                name,
            });
        }
    }
    out
}

/// The fields that a request can set, as they are now.
async fn before(
    state: &AppState,
    who: &Caller,
    op: &Operation,
    step: &Step,
) -> Option<BTreeMap<String, Value>> {
    if !matches!(op.method.as_str(), "PUT" | "PATCH") {
        return None;
    }
    let settable = SPEC.fields(op.body.as_ref()?);
    let now = one(state, who, &step.path).await?;
    let mut now = now
        .as_object()?
        .iter()
        .filter(|(k, _)| settable.contains_key(*k))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    if op.key == RELATIVES {
        links::only_ids(&mut now);
    }
    Some(now)
}

fn is_empty(v: &Value) -> bool {
    match v {
        Value::Null => true,
        Value::Bool(b) => !b,
        Value::String(s) => s.is_empty(),
        Value::Array(a) => a.is_empty(),
        Value::Object(o) => o.is_empty(),
        Value::Number(_) => false,
    }
}

/// A PUT replaces everything. What the assistant did not mention should stay
/// as it is, so it goes into the request, where it fits.
fn keep_the_rest(op: &Operation, step: &mut Step, now: &BTreeMap<String, Value>) {
    let (Some(schema), Some(Value::Object(body))) = (&op.body, &mut step.body) else {
        return;
    };
    // Links that are not named stay by themselves.
    if op.method != "PUT" || op.key == RELATIVES {
        return;
    }
    let settable = SPEC.fields(schema);
    for (field, was) in now {
        if !body.contains_key(field)
            && !was.is_null()
            && redact(&json!({ field: was })) == json!({ field: was })
            && settable.get(field).is_some_and(|s| SPEC.check(s, was).is_empty())
        {
            body.insert(field.clone(), was.clone());
        }
    }
}

/// The fields that a body names.
fn named(step: &Step) -> Vec<String> {
    let body = step.body.as_ref().and_then(Value::as_object);
    body.into_iter().flat_map(|b| b.keys().cloned()).collect()
}

/// What the body of a `PUT` leaves out although it has something, so it may
/// be emptied.
fn may_be_emptied(op: &Operation, step: &Step, now: Option<&BTreeMap<String, Value>>) -> Vec<Field> {
    let Some(Value::Object(body)) = &step.body else {
        return Vec::new();
    };
    if op.method != "PUT" || op.key == RELATIVES {
        return Vec::new();
    }
    now.into_iter()
        .flatten()
        .filter(|(field, was)| !body.contains_key(*field) && !is_empty(was))
        .map(|(field, was)| Field {
            field: field.clone(),
            before: Some(redact(was)),
            after: Value::Null,
        })
        .collect()
}

/// A step just before it runs, after others of its plan. They may have
/// changed what it does not name, and that stays.
async fn as_it_is_now(
    state: &AppState,
    who: &Caller,
    k: &Kept,
    ask: Ask,
    made: &[Value],
) -> Result<Ask, String> {
    let Some(op) = SPEC.find(&ask.method, &ask.path) else {
        return Ok(ask);
    };
    let mut step = Step {
        method: ask.method,
        path: ask.path,
        query: ask.query,
        body: ask.body,
    };
    if op.key == RELATIVES {
        links::only_what_was_shown(state, who, &step, &k.gone, made).await?;
    } else if op.method == "PUT"
        && !made.is_empty()
        && let Some(named) = &k.named
        && let Some(now) = before(state, who, op, &step).await
    {
        if let Some(Value::Object(body)) = &mut step.body {
            body.retain(|field, _| named.contains(field));
        }
        keep_the_rest(op, &mut step, &now);
        let more: Vec<String> = may_be_emptied(op, &step, Some(&now))
            .into_iter()
            .map(|f| f.field)
            .filter(|f| !k.view.left_out.iter().any(|l| l.field == *f))
            .collect();
        if !more.is_empty() {
            return Err(format!(
                "This might also empty {}, which the plan did not show. Look again, and propose the rest anew.",
                more.join(", ")
            ));
        }
    }
    Ok(Ask {
        method: step.method,
        path: step.path,
        query: step.query,
        body: step.body,
    })
}

/// What the API's description says, for a person: without what is in
/// brackets, and what is not mentioned stays, so nothing is "replaced".
fn in_short(summary: &str) -> String {
    let short = summary.split(" (").next().unwrap_or(summary);
    match short.strip_prefix("Replaces ") {
        Some(what) => format!("Changes {what}"),
        None => short.to_owned(),
    }
}

/// What a step finds.
#[derive(Default)]
struct Now {
    /// The fields that it can set, as they are.
    before: Option<BTreeMap<String, Value>>,
    /// The same after the steps before it.
    then: Option<BTreeMap<String, Value>>,
    /// Those that the assistant named.
    named: Vec<String>,
}

/// A step, worked out for the person who decides.
async fn work_out(
    state: &AppState,
    who: &Caller,
    op: &Operation,
    step: Step,
    now: Now,
    links: &mut Links,
) -> Kept {
    let mut fields: Vec<Field> = Vec::new();
    let mut gone = Vec::new();
    let left_out = may_be_emptied(op, &step, now.then.as_ref());
    match &step.body {
        Some(_) if op.key == RELATIVES => (fields, gone) = links.take(&step),
        Some(Value::Object(body)) => {
            for (field, after) in body {
                let was = now.then.as_ref().and_then(|n| n.get(field));
                if was != Some(after) {
                    fields.push(Field {
                        field: field.clone(),
                        before: was.map(redact),
                        after: after.clone(),
                    });
                }
            }
        }
        Some(body) => fields.push(Field {
            field: String::new(),
            before: None,
            after: body.clone(),
        }),
        None => {}
    }
    for (field, after) in &step.query {
        fields.push(Field {
            field: field.clone(),
            before: None,
            after: after.clone(),
        });
    }
    let does = match offers(state, who, op, &step).await {
        Some(o) => o.does(),
        None if op.key == RELATIVES => Some("Changes which hosts are behind which".to_owned()),
        None => switched(op, step.body.as_ref()),
    };
    Kept {
        view: StepView {
            does: does.unwrap_or_else(|| in_short(&op.summary)),
            request: format!("{} {}", step.method, step.path),
            about: about(state, who, op, &step).await,
            fields,
            left_out,
            takes_away: gone.iter().map(|l| links.say(l)).collect(),
        },
        before: now.before,
        named: Some(now.named),
        gone,
        step,
    }
}

/// What an assistant can see, whoever asks: the same at the proposal and at
/// the yes.
fn as_assistant(caller: &Caller) -> Caller {
    Caller {
        access: Access::assistant(),
        ..caller.clone()
    }
}

/// Checks a plan and keeps it until an administrator decides.
pub async fn propose(
    state: &AppState,
    caller: &Caller,
    title: &str,
    why: &str,
    mut steps: Vec<Step>,
) -> Result<Proposed, Refused> {
    let (title, why) = (plain(title).replace('\n', " "), plain(why));
    let Some((assistant_id, true)) = assistant(caller) else {
        return Err(Refused::Wrong(vec!["you only look".to_owned()]));
    };
    let mut wrong = Vec::new();
    if !(1..=200).contains(&title.chars().count()) {
        wrong.push("title: 1 to 200 characters".to_owned());
    }
    if !(1..=4000).contains(&why.chars().count()) {
        wrong.push("why: 1 to 4000 characters".to_owned());
    }
    if !(1..=MAX_STEPS).contains(&steps.len()) {
        wrong.push(format!("steps: 1 to {MAX_STEPS} of them"));
    }
    let who = as_assistant(caller);
    let mut ops = Vec::new();
    let mut nows = Vec::new();
    // What the steps so far set, by path.
    let mut set: BTreeMap<String, Map<String, Value>> = BTreeMap::new();
    for (i, step) in steps.iter_mut().enumerate() {
        let mut of = Vec::new();
        let mut now = Now::default();
        match SPEC.find(&step.method, &step.path) {
            None => of.push(format!(
                "there is no {} {}; look with find_operations",
                step.method, step.path
            )),
            Some(op) => {
                ops.push(op);
                match op.class {
                    _ if may_propose(op) => {
                        now.named = named(step);
                        now.before = before(state, &who, op, step).await;
                        now.then = now.before.clone().map(|mut now| {
                            now.extend(set.get(&step.path).cloned().into_iter().flatten());
                            now
                        });
                        if matches!(op.method.as_str(), "PUT" | "PATCH")
                            && let Some(Value::Object(body)) = &step.body
                        {
                            let set = set.entry(step.path.clone()).or_default();
                            set.extend(body.clone());
                        }
                        if let Some(now) = &now.then {
                            keep_the_rest(op, step, now);
                        }
                        of.extend(wrong_with(op, step));
                        of.extend(wrong_reference(step, i));
                        let body = step.body.as_ref();
                        let params = body.and_then(|b| b.get("params"));
                        if of.is_empty() && op.key == "POST /hosts/{id}/services" {
                            of.extend(wrong_check(body.map(|b| &b["kind"]), params));
                        } else if of.is_empty() && op.key == "PUT /services/{id}" {
                            let now = one(state, &who, &step.path).await;
                            of.extend(wrong_check(now.as_ref().map(|n| &n["kind"]), params));
                        } else if of.is_empty()
                            && let Some(offers) = offers(state, &who, op, step).await
                        {
                            of.extend(offers.wrong);
                        }
                    }
                    Class::Change | Class::Explain => of.push(
                        "only a person does this, in the web app: explain how, with read_help".to_owned(),
                    ),
                    Class::Look => of.push("this changes nothing: use read".to_owned()),
                    Class::Test => of.push("this changes nothing: use run_test".to_owned()),
                }
            }
        }
        nows.push(now);
        wrong.extend(of.into_iter().map(|w| format!("step {}: {w}", i + 1)));
    }
    if !wrong.is_empty() {
        return Err(Refused::Wrong(wrong));
    }

    let mut kept = Vec::new();
    let mut notes = Vec::new();
    let of_links: Vec<&Step> = steps
        .iter()
        .zip(&ops)
        .filter(|(_, op)| op.key == RELATIVES)
        .map(|(step, _)| step)
        .collect();
    let mut links = Links::of(state, &who, &of_links).await;
    for (i, ((step, op), now)) in steps.into_iter().zip(ops).zip(nows).enumerate() {
        let k = work_out(state, &who, op, step, now, &mut links).await;
        if !k.view.takes_away.is_empty() {
            notes.push(format!(
                "step {}: this takes away {}. If they should stay, propose it again: name them in the list, or \
                 leave out the list, which keeps it.",
                i + 1,
                k.view.takes_away.join(", ")
            ));
        }
        if !k.view.left_out.is_empty() {
            let names: Vec<&str> = k.view.left_out.iter().map(|f| f.field.as_str()).collect();
            notes.push(format!(
                "step {}: this replaces everything and leaves out {}, which have something now. If they should \
                 stay, propose it again with them.",
                i + 1,
                names.join(", ")
            ));
        }
        kept.push(k);
    }
    let requests: Vec<&str> = kept.iter().map(|k| k.view.request.as_str()).collect();
    let detail = json!({ "app": caller.user.username, "title": title, "requests": requests });
    let sealed = state
        .settings
        .keys()
        .seal_str(CONTEXT, &serde_json::to_string(&kept).map_err(internal)?)
        .map_err(internal)?;
    let mut tx = state.store.pool().begin().await.map_err(internal)?;
    let Some(waiting) = store::lock_waiting(&mut tx, assistant_id)
        .await
        .map_err(internal)?
    else {
        return Err(Refused::Wrong(vec!["you may not propose any more".to_owned()]));
    };
    if waiting >= MAX_WAITING {
        return Err(Refused::Wrong(vec![format!(
            "{MAX_WAITING} proposals wait already; an administrator has to decide those first"
        )]));
    }
    let id = store::insert(
        &mut tx,
        &NewProposal {
            assistant_id,
            app: &caller.user.username,
            title: &title,
            why: &why,
            steps: &sealed,
        },
    )
    .await
    .map_err(internal)?;
    tx.commit().await.map_err(internal)?;
    note(
        state,
        caller,
        "assistant.propose",
        Outcome::Success,
        Some(id),
        detail,
    )
    .await?;

    Ok(Proposed { id, notes })
}

/// Takes a proposal that waits and does it. Goes on when whoever asked stops
/// listening.
async fn carry_out(state: &AppState, caller: &Caller, p: &Proposal, kept: Vec<Kept>) -> Result<(), ApiError> {
    let id = p.id;
    let mut conn = state.store.pool().acquire().await.map_err(internal)?;
    if !store::start(&mut conn, id).await.map_err(internal)? {
        return Err(decided_already());
    }
    drop(conn);
    let (state, caller) = (state.clone(), caller.clone());
    let (app, title) = (p.app.clone(), p.title.clone());
    let work = async move {
        let outcome = run(&state, &caller, &kept).await;
        let ok = outcome.len() == kept.len() && outcome.iter().all(|o| o.ok);
        let mut conn = state.store.pool().acquire().await.map_err(internal)?;
        store::finish(
            &mut conn,
            id,
            ok,
            &serde_json::to_value(&outcome).map_err(internal)?,
        )
        .await
        .map_err(internal)?;
        drop(conn);
        let done = outcome.iter().filter(|o| o.ok).count();
        note(
            &state,
            &caller,
            "assistant.approve",
            if ok { Outcome::Success } else { Outcome::Failure },
            Some(id),
            json!({
                "app": app,
                "title": title,
                "requests": kept.iter().map(|k| k.view.request.as_str()).collect::<Vec<_>>(),
                "done": done,
            }),
        )
        .await
    };
    tokio::spawn(with_id(current_request_id(), work))
        .await
        .map_err(internal)?
}

async fn run(state: &AppState, caller: &Caller, kept: &[Kept]) -> Vec<StepOutcome> {
    let mut out: Vec<StepOutcome> = Vec::new();
    let mut made: Vec<Value> = Vec::new();
    let who = as_assistant(caller);
    for k in kept {
        let request = k.view.request.clone();
        let ready = match ready(&k.step, &made) {
            Ok(a) => as_it_is_now(state, &who, k, a, &made).await,
            Err(why) => Err(why),
        };
        let answer = match ready {
            Ok(a) => ask(state, caller, &a).await,
            Err(why) => {
                out.push(StepOutcome {
                    request,
                    ok: false,
                    held: false,
                    id: None,
                    message: Some(why),
                    result: None,
                });
                break;
            }
        };
        let step = outcome_of(request, &k.step, &answer);
        // What waits for review is not there yet, so nothing can build on it.
        made.push(if step.held { Value::Null } else { answer.body });
        let go_on = step.ok;
        out.push(step);
        if !go_on {
            break;
        }
    }
    out
}

/// The answer of a step, if it is one of [`ANSWERS`], without secrets.
fn result_of(step: &Step, answer: &Answer) -> Option<Value> {
    let op = SPEC.find(&step.method, &step.path)?;
    if !answer.ok() || !ANSWERS.contains(&op.key.as_str()) {
        return None;
    }
    let result = redact(&answer.body);
    Some(if result.to_string().len() > MAX_RESULT {
        json!("The answer was too long to keep.")
    } else {
        result
    })
}

fn outcome_of(request: String, step: &Step, answer: &Answer) -> StepOutcome {
    StepOutcome {
        result: result_of(step, answer),
        request,
        ok: answer.ok(),
        held: answer.body.get("held").is_some_and(Value::is_i64) && answer.status.as_u16() == 202,
        id: answer.body.get("id").filter(|v| !v.is_null()).cloned(),
        message: (!answer.ok()).then(|| answer.why()),
    }
}

/// A step with what the ones before it made. It has to be the same operation
/// still.
fn ready(step: &Step, made: &[Value]) -> Result<Ask, String> {
    let planned = SPEC.find(&step.method, &step.path);
    let path = fill_path(&step.path, made)?;
    let op = SPEC
        .find(&step.method, &path)
        .filter(|op| may_propose(op))
        .filter(|op| planned.is_some_and(|p| p.key == op.key));
    if op.is_none() {
        return Err("An assistant may not propose this any more.".to_owned());
    }
    let Value::Object(query) = fill(&Value::Object(step.query.clone()), made)? else {
        return Err("The query is not readable.".to_owned());
    };
    Ok(Ask {
        method: step.method.clone(),
        path,
        query,
        body: step.body.as_ref().map(|b| fill(b, made)).transpose()?,
    })
}

fn decided_already() -> ApiError {
    ApiError::Conflict("This does not wait for an answer any more.".to_owned())
}

fn not_found() -> ApiError {
    ApiError::NotFound("The proposal was not found.".to_owned())
}

fn open(state: &AppState, p: &Proposal) -> Result<Vec<Kept>, ApiError> {
    use secrecy::ExposeSecret as _;
    let Some(sealed) = &p.steps else {
        return Ok(Vec::new());
    };
    let text = state
        .settings
        .keys()
        .open_str(CONTEXT, sealed)
        .map_err(internal)?;
    serde_json::from_str(text.expose_secret()).map_err(internal)
}

fn view(state: &AppState, p: Proposal) -> Result<ProposalView, ApiError> {
    let steps = open(state, &p)?;
    let at = crate::ingest::rfc3339;
    Ok(ProposalView {
        steps: steps.into_iter().map(|k| k.view).collect(),
        id: p.id,
        app: p.app,
        title: p.title,
        why: p.why,
        state: p.state,
        created_at: at(p.created_at),
        expires_at: at(p.expires_at),
        decided_at: p.decided_at.map(at),
        outcome: p
            .outcome
            .map(serde_json::from_value)
            .transpose()
            .map_err(internal)?
            .unwrap_or_default(),
        answer: p.answer,
    })
}

/// An assistant sees its own, and an administrator those of all.
fn whose(caller: &Caller) -> Result<Option<i64>, ApiError> {
    match assistant(caller) {
        Some((id, _)) => Ok(Some(id)),
        None if caller.access.admin => Ok(None),
        None => Err(ApiError::Forbidden),
    }
}

/// Proposals, newest first.
pub async fn list(
    state: &AppState,
    caller: &Caller,
    waiting: bool,
    limit: i64,
) -> Result<Vec<ProposalView>, ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(internal)?;
    store::list(&mut conn, whose(caller)?, waiting, limit)
        .await
        .map_err(internal)?
        .into_iter()
        .map(|p| {
            let mut p = view(state, p)?;
            p.outcome.iter_mut().for_each(|o| o.result = None);
            Ok(p)
        })
        .collect()
}

/// One of them.
pub async fn get(state: &AppState, caller: &Caller, id: i64) -> Result<ProposalView, ApiError> {
    view(state, stored(state, caller, id).await?)
}

async fn stored(state: &AppState, caller: &Caller, id: i64) -> Result<Proposal, ApiError> {
    let mut conn = state.store.pool().acquire().await.map_err(internal)?;
    store::get(&mut conn, whose(caller)?, id)
        .await
        .map_err(internal)?
        .ok_or_else(not_found)
}

/// Yes: does it, as the person who says so.
pub async fn approve(state: &AppState, caller: &Caller, id: i64) -> Result<ProposalView, ApiError> {
    super::access::require(caller)?;
    let p = stored(state, caller, id).await?;
    if p.state != "waiting" {
        return Err(decided_already());
    }
    let kept = open(state, &p)?;
    // The person said yes to what they saw.
    let who = as_assistant(caller);
    for (i, k) in kept.iter().enumerate() {
        let Some(was) = &k.before else { continue };
        let now = match SPEC.find(&k.step.method, &k.step.path) {
            Some(op) => before(state, &who, op, &k.step).await,
            None => None,
        };
        if now.as_ref() != Some(was) {
            return Err(ApiError::Conflict(format!(
                "What step {} changes is not what it was when this was proposed. Say no, and let the \
                 assistant look again.",
                i + 1
            )));
        }
    }
    carry_out(state, caller, &p, kept).await?;
    get(state, caller, id).await
}

/// No, with a word for the assistant.
pub async fn reject(
    state: &AppState,
    caller: &Caller,
    id: i64,
    answer: Option<&str>,
) -> Result<ProposalView, ApiError> {
    super::access::require(caller)?;
    let answer = answer.map(plain).filter(|a| !a.is_empty());
    if answer.as_ref().is_some_and(|a| a.chars().count() > 1000) {
        return Err(crate::api::auth::field_error(
            "answer",
            "Use at most 1,000 characters.",
        ));
    }
    let p = stored(state, caller, id).await?;
    let mut conn = state.store.pool().acquire().await.map_err(internal)?;
    if !store::reject(&mut conn, id, answer.as_deref())
        .await
        .map_err(internal)?
    {
        return Err(decided_already());
    }
    drop(conn);
    note(
        state,
        caller,
        "assistant.reject",
        Outcome::Success,
        Some(id),
        json!({ "app": p.app, "title": p.title }),
    )
    .await?;
    get(state, caller, id).await
}

/// An assistant takes back a proposal of its own that still waits.
pub async fn withdraw(state: &AppState, caller: &Caller, id: i64) -> Result<ProposalView, ApiError> {
    if assistant(caller).is_none() {
        return Err(not_found());
    }
    // Only finds its own.
    let p = stored(state, caller, id).await?;
    let mut conn = state.store.pool().acquire().await.map_err(internal)?;
    if !store::reject(&mut conn, id, Some("Taken back by the assistant."))
        .await
        .map_err(internal)?
    {
        return Err(decided_already());
    }
    drop(conn);
    note(
        state,
        caller,
        "assistant.withdraw",
        Outcome::Success,
        Some(id),
        json!({ "app": p.app, "title": p.title }),
    )
    .await?;
    get(state, caller, id).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(method: &str, path: &str, body: Value) -> Step {
        Step {
            method: method.to_owned(),
            path: path.to_owned(),
            query: Map::new(),
            body: (!body.is_null()).then_some(body),
        }
    }

    fn wrong(s: &Step) -> Vec<String> {
        SPEC.find(&s.method, &s.path)
            .map_or_else(|| vec!["nothing".to_owned()], |op| wrong_with(op, s))
    }

    #[test]
    fn what_a_person_cannot_see_is_refused() {
        for text in ["core\u{202e}10-ws", "a\u{200b}b", "a\u{2066}b", "a\u{e0041}b"] {
            let s = step("POST", "/hosts/1/comments", json!({ "text": text }));
            assert_eq!(
                wrong(&s),
                ["leave out characters that cannot be seen"],
                "{text:?}"
            );
        }
        assert_eq!(plain(" Fan\u{202e} is\u{200b} loud\u{7} "), "Fan is loud");
    }

    #[test]
    fn secrets_and_own_sign_ins_are_refused() {
        let s = step(
            "POST",
            "/hosts/1/services",
            json!({"name": "Web", "kind": "http", "params": {"url": "/"}, "secrets": {"password": "x"}}),
        );
        assert!(wrong(&s)[0].contains("leave out passwords"), "{:?}", wrong(&s));
        let s = step(
            "POST",
            "/tools/runs",
            json!({"tool": "ping", "target": "10.20.0.1", "from": {"host": 1, "own_credential": 2}}),
        );
        assert_eq!(wrong(&s), ["a person's own sign-in is not for an assistant"]);
    }

    #[test]
    fn only_answers_without_secrets_are_kept() {
        for key in ANSWERS {
            assert!(SPEC.operations.get(key).is_some_and(may_propose), "{key}");
        }
        let answer = |body: Value| Answer {
            status: axum::http::StatusCode::OK,
            body,
        };
        let look = step("POST", "/devices/detect", json!({}));
        let kept = |s: &Step, body: Value| outcome_of(String::new(), s, &answer(body)).result;
        assert_eq!(
            kept(
                &look,
                json!({"ok": true, "credential": {"id": 3, "name": "HQ read"}, "near": [{"community": "c1"}]})
            ),
            Some(
                json!({"ok": true, "credential": {"id": 3, "name": "HQ read"}, "near": [{"community": "[redacted]"}]})
            )
        );
        let long = kept(&look, json!("x".repeat(MAX_RESULT)));
        assert_eq!(long, Some(json!("The answer was too long to keep.")));
        // A new check can come with the address that a job reports to.
        let check = step("POST", "/hosts/1/services", json!({}));
        assert_eq!(kept(&check, json!({"id": 5, "push_url": "https://x"})), None);
    }

    #[test]
    fn only_steps_before_can_be_used() {
        let s = step(
            "POST",
            "/hosts/{step1.id}/services",
            json!({"name": "{step2.name}"}),
        );
        assert_eq!(wrong_reference(&s, 2), None);
        assert!(wrong_reference(&s, 1).is_some());
        assert!(wrong_reference(&s, 0).is_some());
    }

    #[test]
    fn what_a_step_made_cannot_make_it_another() {
        let s = step("POST", "/hosts/{step1.id}/state", json!({"state": "enabled"}));
        assert!(ready(&s, &[json!({"id": 5})]).is_ok());
        // `retired` would be another operation, or none.
        assert!(
            ready(
                &step("PUT", "/hosts/{step1.id}", json!({})),
                &[json!({"id": "retired"})]
            )
            .is_ok()
        );
        assert!(
            ready(
                &step("PUT", "/services/{step1.id}", json!({})),
                &[json!({"id": "a/b"})]
            )
            .is_err()
        );
        assert!(ready(&step("DELETE", "/hosts/5", Value::Null), &[]).is_err());
    }

    #[test]
    fn what_is_not_mentioned_stays() {
        let mut s = step("PUT", "/hosts/5", json!({"name": "a", "address": null}));
        let Some(op) = SPEC.find("PUT", "/hosts/5") else {
            panic!("no such operation");
        };
        let now = [
            ("address", json!("10.20.0.1")),
            ("notes", json!("Rack 1")),
            ("check_port", json!(null)),
            ("links", json!("not a list")),
        ];
        let now = now.into_iter().map(|(k, v)| (k.to_owned(), v)).collect();
        keep_the_rest(op, &mut s, &now);
        assert_eq!(
            s.body,
            Some(json!({"name": "a", "address": null, "notes": "Rack 1"}))
        );
    }

    #[test]
    fn texts_are_plain() {
        assert_eq!(plain(" a\u{202e}b\u{7}\nc "), "ab\nc");
        assert_eq!(singular("time-periods"), "time period");
        assert_eq!(singular("policies"), "policy");
    }
}
