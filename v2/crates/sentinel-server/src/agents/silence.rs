//! "Agent reports" (phase 5, B6): one check that says whether the agent is
//! there. What the agent finds depends on it, so an agent that goes silent is
//! one problem. A host without another host check is up while its agent
//! reports.

use sentinel_core::agent::messages::Why;
use sentinel_state::{HostState, ServiceState};
use sentinel_store::{StoreError, agents as store, device_offers};
use serde_json::{Value, json};
use sqlx::PgConnection;

use super::intake::REPORT_SECONDS;
use crate::devices::remember;
use crate::ingest::{CheckResult, Verdict};
use crate::rules::Evaluator;

/// Name of the check.
pub const NAME: &str = "Agent reports";
/// Its `part`; other checks of an agent have another.
pub const PART: &str = "reports";
/// Reports that may be missing.
const MISSING: i64 = 3;
/// An agent is not silent before this, however often it reports: a server
/// that starts again needs a moment too (seconds).
pub const AT_LEAST: i64 = 90;

/// The check's settings.
pub fn params() -> Value {
    json!({ "part": PART })
}

/// Whether a check is this one.
pub fn is(kind: &str, params: &Value) -> bool {
    kind == "agent" && params.get("part").and_then(Value::as_str) == Some(PART)
}

/// Seconds without a report after which an agent is silent.
pub(crate) fn after(eval: &Evaluator, host: i64) -> i64 {
    let every = eval
        .value(host, "agent.report_interval_seconds")
        .and_then(|v| v.as_i64())
        .unwrap_or(REPORT_SECONDS.into());
    (MISSING * every).max(AT_LEAST)
}

/// Whether the trusted agent of a host is gone: silent, or stopped on the host,
/// as when it is removed. A host that restarts comes back.
pub(super) async fn gone(conn: &mut PgConnection, host: i64) -> Result<bool, StoreError> {
    let Some((seconds, why)) = store::last_heard(conn, host).await? else {
        return Ok(false);
    };
    Ok(why.as_deref() == Some(word(Why::Stopped)) || seconds >= after(&Evaluator::load(conn).await?, host))
}

/// What a report says about the host by coming at all.
pub(crate) async fn here(
    conn: &mut PgConnection,
    host: i64,
    check_mode: &str,
    now: i64,
) -> Result<Vec<CheckResult>, StoreError> {
    let of = |service: String, verdict| CheckResult {
        host_id: host,
        service,
        at: now,
        verdict,
        output: "The agent reports.".to_owned(),
        values: Vec::new(),
        passive: true,
    };
    let mut found = Vec::new();
    if check_mode == "agent" {
        found.push(of(String::new(), Verdict::Host(HostState::Up)));
    }
    if let Some(name) = store::reports_check(conn, host).await? {
        let gone = device_offers::gone(conn, host).await?;
        let gone = gone.iter().filter(|g| g.kind == device_offers::AGENT);
        let gone: Vec<&str> = gone.map(|g| g.name.as_str()).collect();
        let mut said = of(name, Verdict::Service(ServiceState::Ok));
        if !gone.is_empty() {
            said.verdict = Verdict::Service(ServiceState::Warning);
            said.output = format!(
                "The agent reports. Not there any more: {}.",
                remember::named(gone)
            );
        }
        found.push(said);
    }
    Ok(found)
}

/// Why nothing comes any more, as far as anybody said.
pub(crate) async fn why(conn: &mut PgConnection, host: i64, silent: i64) -> Result<String, StoreError> {
    let silent = crate::push::human(silent);
    let Some(agent) = store::silent(conn, host).await? else {
        return Ok(format!(
            "No report for {silent}. No agent is trusted for this host."
        ));
    };
    Ok(match (agent.state.as_str(), agent.reason.as_str()) {
        ("renew", "clone") => {
            "Two machines use the key of this agent. Approve the right one under Agents.".to_owned()
        }
        ("renew", _) => "The agent was asked for a new key. Approve it under Agents.".to_owned(),
        _ => match agent.left_why.as_deref() {
            Some("shutdown") => format!("{SHUT_DOWN} No report for {silent}."),
            Some(_) => format!("{STOPPED} No report for {silent}."),
            None => format!(
                "No report for {silent}. The host is down, cannot reach Sentinel, or the agent does not run."
            ),
        },
    })
}

/// How the host check begins when only the agent is known to be stopped. The
/// title of the problem goes by it (also in `web/src/problems/problems.ts`).
pub const STOPPED: &str = "Someone stopped the agent on the host.";

/// What is said of one that went down on purpose.
pub const SHUT_DOWN: &str = "The host was shut down or restarted on purpose.";

/// What the agent of a host that is down said before, for its other checks.
pub(crate) async fn because(
    conn: &mut PgConnection,
    host: i64,
    output: String,
) -> Result<String, StoreError> {
    let agent = store::silent(conn, host).await?;
    Ok(
        if agent.is_some_and(|a| a.left_why.as_deref() == Some("shutdown")) {
            format!("{SHUT_DOWN} {output}")
        } else {
            output
        },
    )
}

/// The word that is kept.
pub fn word(why: Why) -> &'static str {
    match why {
        Why::Shutdown => "shutdown",
        Why::Stopped => "stopped",
    }
}
