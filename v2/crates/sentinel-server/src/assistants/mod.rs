//! AI assistants: what Claude and other apps that speak MCP can look at,
//! test and propose. Each is its own, with a name and a key, and is nobody's
//! account; an administrator lets it in, shuts it out and says yes or no to
//! every change.
//!
//! - [`access`] is which there are and what each may do.
//! - [`sign_in`] lets in an app that takes no key, such as Claude on the web.
//! - [`catalog`] says for each thing the API can do whether an assistant may
//!   do it alone, has to ask, or only explains it.
//! - [`everyday`] has the words of the pages for what people do every day.
//! - [`spec`] knows what each takes, from the API's own description.
//! - [`dispatch`] asks Sentinel's own API, so that permissions, sites, checks
//!   and the audit log are those of the API and not a second copy.
//! - [`proposals`] keeps what waits for a yes, and does it after one.
//! - [`tools`] is what an assistant sees.
//!
//! The protocol is `api::mcp`; the page of the web app uses
//! `api::assistants`. Developer notes: `v2/docs/dev/ai-assistants.md`;
//! user-facing: `v2/help/ai-assistants.md`.

pub mod access;
pub mod catalog;
pub(crate) mod dispatch;
pub mod everyday;
pub mod help;
pub mod links;
pub mod proposals;
pub mod sign_in;
pub mod spec;
pub(crate) mod tools;

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use sentinel_store::audit::{AuditEvent, Outcome};
use serde_json::Value;

use crate::api::auth::{Caller, Via};
use crate::api::{ApiError, AppState};
use crate::settings::{SettingDef, Settings, SettingsError};

/// Whether assistants may connect.
pub const ENABLED: &str = "assistants.enabled";
/// Most questions of one assistant in a minute.
const PER_MINUTE: u32 = 120;

async fn setting(settings: &Settings, key: &'static str) -> Result<Value, SettingsError> {
    let def = SettingDef::find(key).ok_or(SettingsError::Misuse(key))?;
    settings.get(def).await
}

/// Whether an administrator turned assistants on.
pub async fn enabled(settings: &Settings) -> Result<bool, SettingsError> {
    Ok(setting(settings, ENABLED).await? == true)
}

/// Which assistant asks: its id, and whether it may do more than look.
/// `None` for people and scripts.
pub(crate) fn assistant(caller: &Caller) -> Option<(i64, bool)> {
    match &caller.via {
        Via::Assistant { id, may_propose, .. } => Some((*id, *may_propose)),
        Via::Session { .. } | Via::Token { .. } => None,
    }
}

/// Writes what an assistant did, or what was decided about it.
pub(crate) async fn note(
    state: &AppState,
    caller: &Caller,
    action: &str,
    outcome: Outcome,
    proposal: Option<i64>,
    detail: Value,
) -> Result<(), ApiError> {
    let id = proposal.map(|id| id.to_string());
    state
        .store
        .audit(
            &caller.actor(),
            &caller.origin(),
            &AuditEvent {
                action,
                outcome,
                target: id.as_deref().map(|id| ("assistant_proposal", id)),
                detail,
            },
        )
        .await
        .map(drop)
        .map_err(ApiError::internal)
}

/// Whose questions, and of which database: tests have several.
type Who = (String, i64);

/// Counts a question; false when there were too many in the last minute. An
/// assistant that runs in circles should not slow down the monitoring.
pub(crate) fn may_ask(state: &AppState, assistant: i64) -> bool {
    static ASKED: LazyLock<Mutex<HashMap<Who, (Instant, u32)>>> = LazyLock::new(Mutex::default);
    let Ok(mut asked) = ASKED.lock() else {
        return false;
    };
    let now = Instant::now();
    asked.retain(|_, (since, _)| now.duration_since(*since) < Duration::from_secs(60));
    let (_, n) = asked
        .entry((state.settings.keys().key_id(), assistant))
        .or_insert((now, 0));
    *n += 1;
    *n <= PER_MINUTE
}
