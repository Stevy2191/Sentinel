//! What an assistant sees: a few tools instead of an API of hundreds of
//! operations. `overview`, `host_report` and `problem_report` answer the
//! usual questions in one go; the rest finds, describes and uses any
//! operation, as far as [`catalog`](super::catalog) lets it.

use std::fmt::Write as _;
use std::net::IpAddr;
use std::time::Duration;

use futures_util::future::join_all;
use sentinel_store::audit::Outcome;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

use super::catalog::Class;
use super::dispatch::{Answer, Ask, ask};
use super::proposals::{self, Refused, Step};
use super::spec::{Operation, SPEC};
use super::{assistant, everyday, help, may_ask, note};
use crate::api::AppState;
use crate::api::auth::Caller;

/// What an assistant should know before it starts.
pub const INSTRUCTIONS: &str = include_str!("instructions.md");
/// The settings of checks.
const CHECKS: &str = include_str!("checks.md");
/// Pings, traces and looks at any address.
pub const NETWORK_TOOL: &str = "POST /tools/runs";
/// Longest answer, in bytes. More fills the assistant's memory for little.
const MAX_TEXT: usize = 60_000;
/// How long a test may take before the assistant has to look again.
const PATIENCE: Duration = Duration::from_secs(25);
/// Where a person decides.
const PAGE: &str = "/config/integrations/mcp";

/// What a tool answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Said {
    /// The text.
    pub text: String,
    /// It did not work.
    pub error: bool,
}

impl Said {
    fn ok(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            error: false,
        }
    }

    fn no(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            error: true,
        }
    }
}

/// An assistant that asks.
#[derive(Debug, Clone, Copy)]
pub struct Assistant<'a> {
    /// The server.
    pub state: &'a AppState,
    /// Whom it works for, narrowed to what an assistant may do.
    pub caller: &'a Caller,
    /// What the program calls itself, if it says so.
    pub program: Option<&'a str>,
}

fn path_schema(about: &str) -> Value {
    json!({ "type": "string", "description": about })
}

/// The tools, as MCP lists them. In a fixed order: assistants keep the list.
pub fn list() -> Value {
    let looks = json!({ "readOnlyHint": true, "destructiveHint": false, "openWorldHint": false });
    let tool = |name: &str, title: &str, about: &str, hints: &Value, schema: Value| json!({ "name": name, "title": title, "description": about, "annotations": hints, "inputSchema": schema });
    let object = |properties: Value, required: &[&str]| {
        json!({
            "type": "object", "properties": properties, "required": required, "additionalProperties": false
        })
    };
    let query = json!({
        "type": "object", "additionalProperties": true,
        "description": "Query parameters, such as {\"limit\": 50}."
    });
    json!([
        tool(
            "overview",
            "Overview",
            "Start here: who you work for, what you may do, how many hosts and checks are in which state, \
             and what is in trouble now.",
            &looks,
            object(json!({}), &[]),
        ),
        tool(
            "host_report",
            "Look at a host",
            "Everything about one host: what it is, its checks with their latest results, open problems, \
             tags, and for a server what its agent says.",
            &looks,
            object(
                json!({ "host": { "type": ["string", "integer"],
                    "description": "Its id, name, address or DNS name, or a part of the name." } }),
                &["host"],
            ),
        ),
        tool(
            "problem_report",
            "Look at a problem",
            "Everything about one problem: what the check says, what happened, what it causes, who is told, \
             and the runbook. For the list use read with /problems and {\"state\": \"open\"}.",
            &looks,
            object(
                json!({ "id": { "type": "integer", "description": "The problem's id." } }),
                &["id"]
            ),
        ),
        tool(
            "find_operations",
            "Find what Sentinel can do",
            "Finds operations of Sentinel's API by words, such as \"downtime\", or the name of a switch or a button \
             on a page. Use it before you say that something cannot be done. Each says whether you may use it with read, run_test or propose_changes, or can only explain it.",
            &looks,
            object(
                json!({ "search": { "type": "string", "description": "A few words." } }),
                &["search"],
            ),
        ),
        tool(
            "describe_operation",
            "See what an operation takes",
            "What an operation takes and answers, field by field. Use it before the first propose_changes \
             of a kind.",
            &looks,
            object(
                json!({ "operation": { "type": "string",
                    "description": "Such as \"PUT /hosts/{id}\", as find_operations names it." } }),
                &["operation"],
            ),
        ),
        tool(
            "read",
            "Read from Sentinel",
            "Reads anything that you may look at, such as /problems, /hosts/12/services or /folders. \
             Changes nothing.",
            &looks,
            object(
                json!({
                    "path": path_schema("Below /api/v2, with real ids: /hosts/12/services."),
                    "query": query,
                    "body": { "type": "object", "description": "For the few that take one (POST)." },
                    "fields": { "type": "array", "items": { "type": "string" },
                        "description": "Only these fields of each item, such as [\"id\", \"name\", \"host.name\"]." },
                    "find": { "type": "string",
                        "description": "For a long text, such as the saved configuration of a device: only the \
                                        sections with a line that has all these words, such as vpn ipsec." },
                    "from_line": { "type": "integer", "minimum": 1,
                        "description": "For a long text: start at this line." }
                }),
                &["path"],
            ),
        ),
        tool(
            "run_test",
            "Run a test",
            "Asks a device or an address something now: ping, traceroute, MTR, DNS, ports, a certificate \
             (/tools/runs), one SNMP value (/hosts/{id}/tools/snmp). Changes nothing. See \
             describe_operation for the body.",
            &json!({ "readOnlyHint": true, "destructiveHint": false, "openWorldHint": true }),
            object(
                json!({
                    "path": path_schema("Such as /tools/runs."),
                    "body": { "type": "object", "description": "Such as {\"tool\": \"ping\", \"target\": \"core-sw-01\"}." }
                }),
                &["path"],
            ),
        ),
        tool(
            "propose_changes",
            "Propose changes",
            "Proposes a plan of one or more changes. Nothing changes until the person says yes in \
             Sentinel. Everything is checked first, and the answer says what is wrong.",
            &json!({ "readOnlyHint": false, "destructiveHint": false, "idempotentHint": false,
                     "openWorldHint": false }),
            object(
                json!({
                    "title": { "type": "string", "description": "What it does, in a few words." },
                    "why": { "type": "string",
                        "description": "What you saw and what this will do, for somebody who has not read the \
                                        conversation." },
                    "steps": {
                        "type": "array", "minItems": 1, "maxItems": proposals::MAX_STEPS,
                        "description": "The changes, in order. {step1.id} stands for the id that step 1 makes.",
                        "items": object(
                            json!({
                                "method": { "type": "string", "enum": ["POST", "PUT", "PATCH", "DELETE"] },
                                "path": path_schema("Such as /hosts/12, or /hosts/{step1.id}/services."),
                                "query": query,
                                "body": { "type": "object", "description": "As describe_operation says." }
                            }),
                            &["method", "path"],
                        )
                    }
                }),
                &["title", "why", "steps"],
            ),
        ),
        tool(
            "check_proposal",
            "Look at proposals",
            "Whether the person said yes or no, how each step went, and in `result` what a step found out, such \
             as whether a device accepts a credential. Without an id: the latest ones, without results.",
            &looks,
            object(
                json!({ "id": { "type": "integer", "description": "The proposal's id." } }),
                &[]
            ),
        ),
        tool(
            "withdraw_proposal",
            "Take back a proposal",
            "Takes back a proposal of yours that still waits, such as before you propose a better version of \
             it. What the person already answered stays.",
            &json!({ "readOnlyHint": false, "destructiveHint": false, "idempotentHint": false,
                     "openWorldHint": false }),
            object(
                json!({ "id": { "type": "integer", "description": "The proposal's id." } }),
                &["id"]
            ),
        ),
        tool(
            "search_help",
            "Search the Help",
            "Finds articles in Sentinel's Help: how to do something, and what things mean.",
            &looks,
            object(
                json!({ "search": { "type": "string", "description": "A few words." } }),
                &["search"]
            ),
        ),
        tool(
            "read_help",
            "Read a Help article",
            "An article of the Help, as search_help names it.",
            &looks,
            object(
                json!({ "article": { "type": "string", "description": "Such as \"website-checks\"." } }),
                &["article"]
            ),
        ),
    ])
}

fn args<T: DeserializeOwned>(args: Value) -> Result<T, Said> {
    serde_json::from_value(args).map_err(|e| Said::no(format!("These arguments do not fit: {e}.")))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Nothing {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OfHost {
    host: Value,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OfProblem {
    id: i64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Search {
    search: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Describe {
    operation: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Read {
    path: String,
    #[serde(default)]
    query: Map<String, Value>,
    #[serde(default)]
    body: Option<Value>,
    #[serde(default)]
    fields: Vec<String>,
    #[serde(default)]
    find: Option<String>,
    #[serde(default)]
    from_line: Option<usize>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Test {
    path: String,
    #[serde(default)]
    body: Option<Value>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Plan {
    title: String,
    why: String,
    steps: Vec<Step>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OneProposal {
    id: i64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OfProposal {
    #[serde(default)]
    id: Option<i64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Article {
    article: String,
}

impl Assistant<'_> {
    /// Uses a tool; `None` when there is none with this name.
    pub async fn call(&self, name: &str, with: Value) -> Option<Said> {
        if !assistant(self.caller).is_some_and(|(id, _)| may_ask(self.state, id)) {
            return Some(Said::no("Too many questions in a minute. Wait a little."));
        }
        let with = if with.is_null() { json!({}) } else { with };
        Some(self.answer(name, with).await?.unwrap_or_else(|no| no))
    }

    async fn answer(&self, name: &str, with: Value) -> Option<Result<Said, Said>> {
        Some(match name {
            "overview" => match args::<Nothing>(with) {
                Ok(_) => self.overview().await,
                Err(no) => Err(no),
            },
            "host_report" => match args(with) {
                Ok(a) => self.host_report(a).await,
                Err(no) => Err(no),
            },
            "problem_report" => match args(with) {
                Ok(a) => self.problem_report(a).await,
                Err(no) => Err(no),
            },
            "find_operations" => args(with).map(|a| find_operations(&a)),
            "describe_operation" => args(with).and_then(|a| describe(&a)),
            "read" => match args(with) {
                Ok(a) => self.read(a).await,
                Err(no) => Err(no),
            },
            "run_test" => match args(with) {
                Ok(a) => self.test(a).await,
                Err(no) => Err(no),
            },
            "propose_changes" => match args(with) {
                Ok(a) => self.propose(a).await,
                Err(no) => Err(no),
            },
            "check_proposal" => match args(with) {
                Ok(a) => self.proposals(a).await,
                Err(no) => Err(no),
            },
            "withdraw_proposal" => match args(with) {
                Ok(a) => self.withdraw(a).await,
                Err(no) => Err(no),
            },
            "search_help" => args(with).map(|a| search_help(&a)),
            "read_help" => args(with).and_then(|a| read_help(&a)),
            _ => return None,
        })
    }

    /// Writes down what it asked. Sentinel does not answer what it cannot
    /// write down.
    async fn note(&self, action: &str, outcome: Outcome, request: &str) -> Result<(), Said> {
        let mut detail = json!({ "app": self.caller.user.username, "request": request });
        if let Some(program) = self.program {
            detail["program"] = json!(program);
        }
        note(self.state, self.caller, action, outcome, None, detail)
            .await
            .map_err(|e| {
                tracing::warn!(error = %e, "could not write what an assistant did to the audit log");
                Said::no("Something went wrong on the server.")
            })
    }

    async fn get(&self, path: String) -> Option<Value> {
        let a = ask(self.state, self.caller, &Ask::get(path)).await;
        a.ok().then_some(a.body).filter(|v| !v.is_null())
    }

    /// Several things at once; what is not there is left out.
    async fn together(&self, of: &[(&str, String)]) -> Map<String, Value> {
        let all = join_all(of.iter().map(|(_, path)| self.get(path.clone()))).await;
        of.iter()
            .zip(all)
            .filter_map(|((name, _), v)| Some(((*name).to_owned(), v?)))
            .collect()
    }

    fn more_than_looks(&self) -> bool {
        assistant(self.caller).is_some_and(|(_, may_propose)| may_propose)
    }

    /// Refuses what one that only looks may not do, and writes that down.
    async fn needs_more(&self, request: &str) -> Result<(), Said> {
        if self.more_than_looks() {
            return Ok(());
        }
        self.note("assistant.refused", Outcome::Denied, request).await?;
        Err(Said::no(
            "You only look here. An administrator can let you test and propose, in Sentinel on the page AI \
             assistants.",
        ))
    }

    async fn overview(&self) -> Result<Said, Said> {
        self.note("assistant.read", Outcome::Success, "overview").await?;
        let mut out = self
            .together(&[
                ("now", "/overview?hours=24".to_owned()),
                ("sentinel", "/system/about".to_owned()),
            ])
            .await;
        if let Some(now) = out.get_mut("now").and_then(Value::as_object_mut) {
            // A drawing for people.
            now.remove("trend");
        }
        let open = ask(
            self.state,
            self.caller,
            &Ask::get("/problems").with("state", "open").with("limit", 20),
        )
        .await;
        if open.ok() {
            out.insert("open_problems".to_owned(), open.body);
        }
        out.insert(
            "you".to_owned(),
            json!({
                "name": self.caller.user.username,
                "may": if self.more_than_looks() {
                    "look, test, and propose changes that wait for a yes"
                } else {
                    "only look; an administrator can let you test and propose, in Sentinel on the page AI assistants"
                },
            }),
        );
        Ok(Said::ok(shown(Value::Object(out), &[])))
    }

    async fn host_report(&self, a: OfHost) -> Result<Said, Said> {
        let id = self.host(&a.host).await?;
        self.note("assistant.read", Outcome::Success, &format!("host_report {id}"))
            .await?;
        let of = |what: &str| format!("/hosts/{id}{what}");
        let out = self
            .together(&[
                ("host", of("")),
                ("checks", of("/services")),
                ("problems", of("/problems?limit=20")),
                ("device", of("/device")),
                ("server", of("/server")),
                ("tags", of("/tags")),
                ("labels", of("/labels")),
                ("depends_on", of("/relatives")),
                ("could_also_watch", of("/offers")),
            ])
            .await;
        if !out.contains_key("host") {
            return Err(Said::no("The host was not found."));
        }
        Ok(Said::ok(shown(Value::Object(out), &[])))
    }

    /// The id of a host that somebody named.
    async fn host(&self, host: &Value) -> Result<i64, Said> {
        let text = match host {
            Value::Number(n) => n.to_string(),
            Value::String(s) => s.trim().to_owned(),
            _ => String::new(),
        };
        if let Ok(id) = text.parse() {
            return Ok(id);
        }
        if text.is_empty() {
            return Err(Said::no("Which host? Give its id, name or address."));
        }
        let found = ask(
            self.state,
            self.caller,
            &Ask::get("/hosts").with("q", text.as_str()),
        )
        .await;
        let hosts = found.body.as_array().cloned().unwrap_or_default();
        let hit = match hosts.as_slice() {
            [one] => Some(one),
            _ => hosts.iter().find(|h| is_called(h, &text)),
        };
        if let Some(id) = hit.and_then(|h| h["id"].as_i64()) {
            return Ok(id);
        }
        let names: Vec<String> = hosts
            .iter()
            .take(25)
            .map(|h| format!("{} (id {})", h["name"].as_str().unwrap_or_default(), h["id"]))
            .collect();
        Err(Said::no(if names.is_empty() {
            format!("No host is called {text}.")
        } else {
            format!("Several hosts fit {text}: {}.", names.join(", "))
        }))
    }

    async fn problem_report(&self, a: OfProblem) -> Result<Said, Said> {
        let id = a.id;
        self.note(
            "assistant.read",
            Outcome::Success,
            &format!("problem_report {id}"),
        )
        .await?;
        let of = |what: &str| format!("/problems/{id}{what}");
        let out = self
            .together(&[
                ("problem", of("")),
                ("happened", of("/events")),
                ("causes", of("/symptoms")),
                ("told", of("/alerts")),
                ("runbook", of("/runbook")),
                ("ticket", of("/ticket")),
            ])
            .await;
        if !out.contains_key("problem") {
            return Err(Said::no("The problem was not found."));
        }
        Ok(Said::ok(shown(Value::Object(out), &[])))
    }

    /// The operation, when it is of this class; says what to use instead.
    async fn of_class(&self, method: &str, path: &str, class: Class) -> Result<&'static Operation, Said> {
        let Some(op) = SPEC.find(method, path) else {
            return Err(Said::no(format!(
                "There is no {method} {path}. Look with find_operations; ids are numbers, such as /hosts/12."
            )));
        };
        if op.class == class {
            return Ok(op);
        }
        self.note("assistant.refused", Outcome::Denied, &format!("{method} {path}"))
            .await?;
        Err(Said::no(format!("{}: {}", op.key, how(op))))
    }

    async fn asked(&self, action: &str, a: &Ask) -> Result<Answer, Said> {
        let answer = ask(self.state, self.caller, a).await;
        let outcome = match answer.status.as_u16() {
            200..=299 => Outcome::Success,
            403 => Outcome::Denied,
            _ => Outcome::Failure,
        };
        self.note(action, outcome, &format!("{} {}", a.method, a.path))
            .await?;
        if answer.ok() {
            Ok(answer)
        } else {
            Err(Said::no(answer.why()))
        }
    }

    async fn read(&self, mut a: Read) -> Result<Said, Said> {
        // Some write the query into the path.
        if let Some((path, query)) = a.path.clone().split_once('?') {
            for (k, v) in url::form_urlencoded::parse(query.as_bytes()) {
                a.query.insert(k.into_owned(), Value::String(v.into_owned()));
            }
            path.clone_into(&mut a.path);
        }
        let method = if a.body.is_some() { "POST" } else { "GET" };
        let op = self.of_class(method, &a.path, Class::Look).await?;
        let step = Step {
            method: method.to_owned(),
            path: a.path,
            query: a.query,
            body: a.body,
        };
        fits(op, &step)?;
        let ask = Ask {
            method: step.method,
            path: step.path,
            query: step.query,
            body: step.body,
        };
        let mut answer = self.asked("assistant.read", &ask).await?;
        let find = a.find.as_deref().map(str::trim).filter(|f| !f.is_empty());
        if find.is_none() && a.from_line.is_none() {
            return Ok(Said::ok(shown(answer.body, &a.fields)));
        }
        // The text itself, not its HTML twin.
        drop_html(&mut answer.body);
        let Some((_, text)) = long_text(&answer.body) else {
            return Err(Said::no(
                "find and from_line are for texts of several lines, and this answer has none. Use query or fields.",
            ));
        };
        Ok(Said::ok(match find {
            Some(words) => sections(text, words, a.from_line.unwrap_or(1)),
            None => lines_from(text, a.from_line.unwrap_or(1)),
        }))
    }

    async fn test(&self, a: Test) -> Result<Said, Said> {
        self.needs_more(&format!("POST {}", a.path)).await?;
        let op = self.of_class("POST", &a.path, Class::Test).await?;
        let step = Step {
            method: "POST".to_owned(),
            path: a.path,
            query: Map::new(),
            body: a.body,
        };
        fits(op, &step)?;
        if op.key == NETWORK_TOOL && self.asks_a_stranger(step.body.as_ref()).await {
            self.note("assistant.refused", Outcome::Denied, NETWORK_TOOL)
                .await?;
            return Err(Said::no(
                "You may test hosts in Sentinel and plain addresses by yourself. For another name, or another IPv6 \
                 address of the internet, put the same \
                 request into propose_changes, and read /tools/runs/{id} after the yes.",
            ));
        }
        let ask = Ask {
            method: step.method,
            path: step.path,
            query: Map::new(),
            body: step.body,
        };
        let mut answer = self.asked("assistant.test", &ask).await?;
        if op.key == NETWORK_TOOL
            && let Some(id) = answer.body["id"].as_i64()
        {
            answer.body = self.wait_for(id).await.unwrap_or(answer.body);
        }
        Ok(Said::ok(shown(answer.body, &[])))
    }

    /// A name (or an IPv6 address of the internet) that nobody gave
    /// Sentinel. Looking it up tells whoever owns it,
    /// so a text from a device could make an assistant tell them anything.
    async fn asks_a_stranger(&self, body: Option<&Value>) -> bool {
        let target = body.and_then(|b| b["target"].as_str()).unwrap_or_default().trim();
        let server = body.and_then(|b| b["options"]["server"].as_str());
        for name in [Some(target), server].into_iter().flatten() {
            // Half of an IPv6 address on the internet is free to choose, so
            // it can tell its owner something, as a name can.
            match name.parse::<IpAddr>().map(|ip| ip.to_canonical()) {
                Ok(IpAddr::V4(_)) => continue,
                Ok(IpAddr::V6(ip))
                    if ip.is_loopback() || ip.is_unique_local() || ip.is_unicast_link_local() =>
                {
                    continue;
                }
                _ => {}
            }
            let found = ask(self.state, self.caller, &Ask::get("/hosts").with("q", name)).await;
            let known = found
                .body
                .as_array()
                .is_some_and(|hosts| hosts.iter().any(|h| is_called(h, name)));
            if !known {
                return true;
            }
        }
        false
    }

    async fn wait_for(&self, run: i64) -> Option<Value> {
        let until = tokio::time::Instant::now() + PATIENCE;
        loop {
            let now = self.get(format!("/tools/runs/{run}")).await?;
            if now["run"]["status"] != "running" || tokio::time::Instant::now() >= until {
                return Some(now);
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    }

    async fn propose(&self, a: Plan) -> Result<Said, Said> {
        self.needs_more("propose_changes").await?;
        let done = proposals::propose(self.state, self.caller, &a.title, &a.why, a.steps).await;
        let p = match done {
            Ok(p) => p,
            Err(Refused::Wrong(wrong)) => {
                return Err(Said::no(format!(
                    "Nothing was proposed.\n- {}",
                    wrong.join("\n- ")
                )));
            }
            Err(Refused::Failed(e)) => {
                tracing::warn!(error = %e, "an assistant's proposal failed");
                return Err(Said::no("Something went wrong on the server."));
            }
        };
        let base = crate::alerts::text_setting(&self.state.settings, "general.external_url")
            .await
            .unwrap_or_default();
        let next = format!(
            "It waits. Ask the person to look at plan {} and to say yes or no in Sentinel: {base}{PAGE}. Then use \
             check_proposal.",
            p.id
        );
        let mut out = json!({ "proposal": p.id, "state": "waiting", "next": next });
        if !p.notes.is_empty() {
            out["look_again"] = json!(p.notes);
        }
        Ok(Said::ok(out.to_string()))
    }

    async fn withdraw(&self, a: OneProposal) -> Result<Said, Said> {
        let p = proposals::withdraw(self.state, self.caller, a.id)
            .await
            .map_err(|e| Said::no(e.to_string()))?;
        Ok(Said::ok(
            json!({ "proposal": p.id, "title": p.title, "state": p.state, "answer": p.answer }).to_string(),
        ))
    }

    async fn proposals(&self, a: OfProposal) -> Result<Said, Said> {
        let failed = |e: crate::api::ApiError| Said::no(e.to_string());
        let list = match a.id {
            Some(id) => vec![
                proposals::get(self.state, self.caller, id)
                    .await
                    .map_err(failed)?,
            ],
            None => proposals::list(self.state, self.caller, false, 10)
                .await
                .map_err(failed)?,
        };
        let brief = |p: proposals::ProposalView| {
            json!({
                "proposal": p.id, "title": p.title, "state": p.state, "proposed": p.created_at,
                "decided": p.decided_at, "waits_until": (p.state == "waiting").then_some(p.expires_at),
                "requests": p.steps.iter().map(|s| s.request.as_str()).collect::<Vec<_>>(),
                "steps": p.outcome, "answer": p.answer,
            })
        };
        let list: Vec<Value> = list.into_iter().map(brief).collect();
        Ok(Said::ok(shown(json!(list), &[])))
    }
}

fn is_called(host: &Value, name: &str) -> bool {
    ["name", "address", "dns_name"]
        .iter()
        .any(|k| host[*k].as_str().is_some_and(|v| v.eq_ignore_ascii_case(name)))
}

fn fits(op: &Operation, step: &Step) -> Result<(), Said> {
    let wrong = proposals::wrong_with(op, step);
    if wrong.is_empty() {
        Ok(())
    } else {
        Err(Said::no(format!("{}\n- {}", op.key, wrong.join("\n- "))))
    }
}

/// What an assistant does with an operation.
fn how(op: &Operation) -> &'static str {
    match op.class {
        Class::Look => "use read",
        Class::Test => "use run_test",
        Class::Change => "use propose_changes",
        Class::Explain => "only a person does this, in the web app; explain how with read_help",
    }
}

fn find_operations(a: &Search) -> Said {
    let words = help::words(&a.search);
    let mut hits: Vec<(usize, &Operation)> = SPEC
        .operations
        .values()
        .filter_map(|op| {
            let (key, summary) = (op.key.to_lowercase().replace('-', " "), op.summary.to_lowercase());
            let more = format!("{} {}", op.tag, op.about).to_lowercase();
            let score: usize = words
                .iter()
                .map(|w| {
                    4 * usize::from(key.contains(w))
                        + 3 * usize::from(summary.contains(w))
                        + usize::from(more.contains(w))
                })
                .sum();
            (score > 0).then_some((score, op))
        })
        .collect();
    hits.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.path.cmp(&b.1.path)));
    let mut out = String::new();
    let known = everyday::search(&a.search, 4);
    if !known.is_empty() {
        out.push_str("What people often do:\n");
        for e in known {
            let _ = writeln!(
                out,
                "- {}\n  propose_changes: {} {}\n  {}",
                e.called, e.key, e.body, e.how
            );
        }
        out.push_str("\nEverything that fits:\n");
    }
    for (_, op) in hits.iter().take(30) {
        let _ = writeln!(out, "{}: {} [{}]", op.key, op.summary, how(op));
    }
    if out.is_empty() {
        "Nothing fits. Try another word: host, folder, service, problem, downtime, rule, tag, alert, discovery, \
         map, graph, profile, setting."
            .clone_into(&mut out);
    } else if hits.len() > 30 {
        let _ = writeln!(out, "... and {} more; use more words.", hits.len() - 30);
    }
    Said::ok(out)
}

fn describe(a: &Describe) -> Result<Said, Said> {
    let key = a.operation.trim();
    let key = key.replacen("/api/v2", "", 1);
    let op = SPEC
        .operations
        .get(&key)
        .or_else(|| SPEC.find(key.split_once(' ')?.0, key.split_once(' ')?.1))
        .ok_or_else(|| Said::no(format!("There is no {key}. Look with find_operations.")))?;
    let mut out = format!("{}\n[{}]", SPEC.describe(op), how(op));
    for e in everyday::of(&op.key) {
        let _ = write!(out, "\n\nTo {}:\n{}\n{}", e.called, e.body, e.how);
    }
    if matches!(
        op.key.as_str(),
        "POST /hosts/{id}/services" | "PUT /services/{id}"
    ) {
        out.push_str("\n\n");
        out.push_str(CHECKS);
    }
    Ok(Said::ok(cut(out)))
}

fn search_help(a: &Search) -> Said {
    let hits = help::search(&a.search, 8);
    if hits.is_empty() {
        return Said::ok("No article fits. Try another word.");
    }
    let mut out = String::new();
    for h in hits {
        let _ = writeln!(out, "{}: {}\n  {}", h.slug, h.title, h.line);
    }
    out.push_str("Articles that people here wrote themselves: read with /help/articles.");
    Said::ok(out)
}

fn read_help(a: &Article) -> Result<Said, Said> {
    let name = a.article.trim().trim_end_matches(".md");
    help::article(name)
        .map(|text| Said::ok(cut(text.to_owned())))
        .ok_or_else(|| Said::no(format!("There is no article {name}. Look with search_help.")))
}

fn cut(mut text: String) -> String {
    if text.len() > MAX_TEXT {
        let mut at = MAX_TEXT;
        while !text.is_char_boundary(at) {
            at -= 1;
        }
        text.truncate(at);
        text.push_str("\n... cut here.");
    }
    text
}

/// The longest text of several lines in an answer, and where it is.
fn long_text(value: &Value) -> Option<(String, &str)> {
    match value {
        Value::String(s) => s.contains('\n').then(|| (String::new(), s.as_str())),
        Value::Array(items) => items
            .iter()
            .enumerate()
            .filter_map(|(i, v)| long_text(v).map(|(at, s)| (format!("/{i}{at}"), s)))
            .max_by_key(|(_, s)| s.len()),
        Value::Object(map) => map
            .iter()
            .filter_map(|(k, v)| {
                let k = k.replace('~', "~0").replace('/', "~1");
                long_text(v).map(|(at, s)| (format!("/{k}{at}"), s))
            })
            .max_by_key(|(_, s)| s.len()),
        _ => None,
    }
}

/// As many of these lines (from 0) as fit in one answer, and the first that
/// did not.
fn fitting(lines: &[&str], which: impl Iterator<Item = usize>, numbers: bool) -> (String, Option<usize>) {
    let mut out = String::new();
    for i in which {
        let line = lines.get(i).copied().unwrap_or_default();
        if out.len() + line.len() + 12 > MAX_TEXT {
            if !out.is_empty() {
                return (out, Some(i));
            }
            // One endless line.
            out = cut(line.to_owned());
            out.push('\n');
            continue;
        }
        if numbers {
            let _ = write!(out, "{}: ", i + 1);
        }
        out.push_str(line);
        out.push('\n');
    }
    (out, None)
}

/// A long text from a line (from 1) on.
fn lines_from(text: &str, first: usize) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let first = first.max(1);
    if first > lines.len() {
        return format!("The text has only {} lines.", lines.len());
    }
    let (out, next) = fitting(&lines, first - 1..lines.len(), false);
    let last = next.unwrap_or(lines.len());
    let more = next.map_or_else(String::new, |n| {
        format!(
            " Go on with from_line {}, or look for a section with find.",
            n + 1
        )
    });
    format!("Lines {first} to {last} of {}.{more}\n{out}", lines.len())
}

/// The sections of a configuration in which a line has all the words: what it
/// is in, the line, and what belongs to it by its indent.
fn sections(text: &str, words: &str, first: usize) -> String {
    let words: Vec<String> = words.split_whitespace().map(str::to_lowercase).collect();
    let lines: Vec<&str> = text.lines().collect();
    let indent = |l: &str| l.len() - l.trim_start().len();
    let mut shown = vec![false; lines.len()];
    // The lines that the current one is in.
    let mut within: Vec<usize> = Vec::new();
    let mut found = 0_usize;
    // The indent of the line whose section goes on.
    let mut open: Option<usize> = None;
    for (i, line) in lines.iter().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let deep = indent(line);
        while within.last().is_some_and(|w| indent(lines[*w]) >= deep) {
            within.pop();
        }
        if let Some(of) = open {
            let ends = deep == of && matches!(line.trim(), "end" | "next" | "exit" | "}" | "};");
            shown[i] = deep > of || ends;
            if deep <= of {
                open = None;
            }
        }
        let low = line.to_lowercase();
        if i + 1 >= first && words.iter().all(|w| low.contains(w)) {
            found += 1;
            shown[i] = true;
            for w in &within {
                shown[*w] = true;
            }
            open = Some(open.map_or(deep, |o| o.min(deep)));
        }
        within.push(i);
    }
    let words = words.join(" ");
    if found == 0 {
        return format!(
            "No line has \"{words}\" (from line {first} of {}). Try fewer or other words.",
            lines.len()
        );
    }
    let which = (0..lines.len()).filter(|i| shown[*i]);
    let (out, next) = fitting(&lines, which, true);
    let more = next.map_or_else(String::new, |n| {
        format!(
            " Not all fit: go on with from_line {}, with find or without.",
            n + 1
        )
    });
    format!(
        "{found} of {} lines have \"{words}\". Here with their sections.{more}\n{out}",
        lines.len()
    )
}

/// An answer as text: only the fields asked for, without the HTML twins of
/// texts, and not longer than an assistant can use.
fn shown(mut value: Value, fields: &[String]) -> String {
    drop_html(&mut value);
    if !fields.is_empty() {
        value = pick(&value, fields);
    }
    let mut cuts: Vec<String> = Vec::new();
    while value.to_string().len() > MAX_TEXT {
        let Some((path, of)) = longest(&value) else {
            let Some((at, text)) = long_text(&value) else {
                return cut(value.to_string());
            };
            let mut out = lines_from(text, 1);
            // What else it says, such as a name.
            if let Some(v) = value.pointer_mut(&at) {
                *v = json!("See below.");
            }
            let rest = value.to_string();
            if value.as_object().is_some_and(|o| o.len() > 1) && rest.len() < MAX_TEXT / 4 {
                out = format!("{rest}\n{out}");
            }
            return out;
        };
        let Some(list) = value.pointer_mut(&path).and_then(Value::as_array_mut) else {
            break;
        };
        list.truncate(of / 2);
        let name = if path.is_empty() {
            "the list"
        } else {
            path.as_str()
        };
        let (start, now) = (format!("{name}: "), of / 2);
        match cuts.iter_mut().find(|c| c.starts_with(&start)) {
            // Keep how many there were at first.
            Some(c) => {
                let all = c.rsplit(' ').next().unwrap_or_default().to_owned();
                *c = format!("{start}{now} of {all}");
            }
            None => cuts.push(format!("{start}{now} of {of}")),
        }
    }
    let text = value.to_string();
    if cuts.is_empty() {
        text
    } else {
        format!(
            "Too long, so only the first of {}. Use fields, a filter or a limit.\n{text}",
            cuts.join("; ")
        )
    }
}

fn drop_html(value: &mut Value) {
    match value {
        Value::Object(map) => {
            map.retain(|k, _| !k.ends_with("_html"));
            map.values_mut().for_each(drop_html);
        }
        Value::Array(items) => items.iter_mut().for_each(drop_html),
        _ => {}
    }
}

/// The list that takes the most room, as a JSON pointer, and its length.
fn longest(value: &Value) -> Option<(String, usize)> {
    fn walk(v: &Value, at: &str, best: &mut Option<(usize, String, usize)>) {
        match v {
            Value::Array(items) => {
                let size = v.to_string().len();
                if items.len() > 1 && best.as_ref().is_none_or(|(s, ..)| size > *s) {
                    *best = Some((size, at.to_owned(), items.len()));
                }
                // One long item: look inside.
                if items.len() == 1 {
                    walk(&items[0], &format!("{at}/0"), best);
                }
            }
            Value::Object(map) => {
                for (k, v) in map {
                    let k = k.replace('~', "~0").replace('/', "~1");
                    walk(v, &format!("{at}/{k}"), best);
                }
            }
            _ => {}
        }
    }
    let mut best = None;
    walk(value, "", &mut best);
    best.map(|(_, path, n)| (path, n))
}

/// Only these fields of an object, of each in a list, or of each in a page
/// of `items`.
fn pick(value: &Value, fields: &[String]) -> Value {
    match value {
        Value::Array(items) => Value::Array(items.iter().map(|v| pick(v, fields)).collect()),
        Value::Object(map) if map.get("items").is_some_and(Value::is_array) => {
            let mut out = map.clone();
            out.insert("items".to_owned(), pick(&map["items"], fields));
            Value::Object(out)
        }
        Value::Object(_) => {
            let mut out = Map::new();
            for f in fields {
                let found = f.split('.').try_fold(value, |v, k| v.get(k));
                if let Some(v) = found {
                    out.insert(f.clone(), v.clone());
                }
            }
            Value::Object(out)
        }
        other => other.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn operations_are_found_and_described() {
        let find = |s: &str| find_operations(&Search { search: s.to_owned() }).text;
        assert!(
            find("schedule downtime").contains("POST /downtimes:"),
            "{}",
            find("schedule downtime")
        );
        assert!(find("delete host").contains("DELETE /hosts/{id}: "));
        assert!(find("xyzzy").starts_with("Nothing fits"));
        let d = |s: &str| {
            describe(&Describe {
                operation: s.to_owned(),
            })
        };
        // In the words of the page, and what it says about the operation.
        assert!(find("monitor switch").contains("service_state"));
        assert!(
            d("POST /devices/offers").is_ok_and(|s| s.text.contains("goes on for all others")),
            "the guide belongs to the operation"
        );
        for key in [
            "POST /hosts/{id}/services",
            "POST /hosts/12/services",
            "POST /api/v2/hosts/{id}/services",
        ] {
            let text = d(key).map(|s| s.text).unwrap_or_default();
            assert!(
                text.contains("propose_changes") && text.contains("value_pattern"),
                "{text}"
            );
        }
        assert!(d("GET /nothing").is_err());
        assert!(d("nothing").is_err());
    }

    #[test]
    fn the_guide_to_checks_is_true() {
        use crate::scheduler::ProbeKind;
        // Each setting it names has to be one that the check knows.
        let Ok(names) = regex::Regex::new(r"[a-z]+_[a-z_]+") else {
            panic!("the pattern is wrong");
        };
        for line in CHECKS.lines() {
            let Some((kind, rest)) = line.split_once(", ") else {
                continue;
            };
            let Some(kind) = ProbeKind::parse(kind).filter(|k| *k != ProbeKind::Snmp) else {
                continue;
            };
            for key in names.find_iter(rest).map(|m| m.as_str().to_owned()) {
                let params = json!({ key.as_str(): [[]] });
                let e = crate::probes::check_params(kind, &params)
                    .err()
                    .unwrap_or_default();
                let why = e.get(&key).cloned().unwrap_or_default();
                assert!(
                    !why.is_empty() && !why.contains("nknown"),
                    "{kind:?} {key}: {e:?}"
                );
            }
        }
    }

    #[test]
    fn a_long_configuration_is_read_in_parts() {
        let line = "    set comment \"what this one is for, in many words\"\n";
        let text = format!(
            "config system global\n{}end\nconfig vpn ipsec phase1-interface\n    edit \"to-annex\"\n        \
             set psksecret <hidden>\n    next\nend\nconfig router static\n    edit 1\n        \
             set device \"to-annex\"\n        set gateway 10.20.0.1\n    next\nend\n",
            line.repeat(3000)
        );
        let all = text.lines().count();
        let first = shown(json!({ "text": text, "version": 7 }), &[]);
        assert!(
            first.len() < MAX_TEXT + 300 && first.starts_with("{\"text\":\"See below.\""),
            "{}",
            &first[..99]
        );
        // Every line comes once.
        let (mut at, mut got) = (1, 0);
        while at <= all {
            let part = lines_from(&text, at);
            let n = part.lines().count() - 1;
            assert!(part.len() < MAX_TEXT + 200 && n > 0);
            got += n;
            at += n;
        }
        assert_eq!(got, all);
        assert!(lines_from(&text, all + 1).starts_with("The text has only"));

        let vpn = sections(&text, "VPN ipsec", 1);
        assert_eq!(
            vpn.lines().skip(1).collect::<Vec<_>>(),
            [
                "3003: config vpn ipsec phase1-interface",
                "3004:     edit \"to-annex\"",
                "3005:         set psksecret <hidden>",
                "3006:     next",
                "3007: end",
            ]
        );
        // What it is in, not what is beside it.
        let inside = sections(&text, "device to-annex", 1);
        assert_eq!(
            inside.lines().skip(1).collect::<Vec<_>>(),
            [
                "3008: config router static",
                "3009:     edit 1",
                "3010:         set device \"to-annex\"",
            ]
        );
        assert!(sections(&text, "vpn", 3004).starts_with("No line has"));
        let long = sections(&text, "system global", 1);
        assert!(long.contains("Not all fit: go on with from_line") && long.len() < MAX_TEXT + 200);
        assert!(lines_from(&"x".repeat(MAX_TEXT * 2), 1).contains("cut here."));
    }

    #[test]
    fn long_answers_are_cut_where_it_hurts_least() {
        let many: Vec<Value> = (0..5000)
            .map(|i| json!({"id": i, "name": "core-sw-01", "notes_html": "<p>"}))
            .collect();
        let text = shown(json!({"total": 5000, "items": many}), &[]);
        assert!(text.len() < MAX_TEXT + 200);
        assert!(
            text.starts_with("Too long, so only the first of /items: 1250 of 5000."),
            "{}",
            &text[..100]
        );
        assert!(!text.contains("_html"));
        let few = shown(
            json!({"total": 1, "items": [{"id": 1, "host": {"name": "a"}, "x": 2}]}),
            &["id".into(), "host.name".into()],
        );
        assert_eq!(few, r#"{"items":[{"host.name":"a","id":1}],"total":1}"#);
        assert!(shown(Value::String("ä".repeat(MAX_TEXT)), &[]).ends_with("cut here."));
    }

    #[test]
    fn the_tools_are_well_formed() {
        let tools = list();
        let names: Vec<_> = tools
            .as_array()
            .into_iter()
            .flatten()
            .map(|t| t["name"].clone())
            .collect();
        assert_eq!(names.len(), 12);
        for t in tools.as_array().into_iter().flatten() {
            assert_eq!(t["inputSchema"]["type"], "object", "{t}");
            assert!(t["description"].as_str().is_some_and(|d| d.len() > 20));
        }
    }
}
