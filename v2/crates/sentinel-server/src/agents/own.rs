//! Checks of an agent that a person set up from nothing, by their `part`. The
//! others come from what a profile or a server offers.

use sentinel_core::agent::files::MAX_PATHS;
use sentinel_core::agent::logs::MAX_LOGS;
use sentinel_core::agent::programs::MAX_WATCHED;
use sentinel_state::ServiceState;
use serde_json::Value;

use super::{files, jobs, logs, programs};
use crate::devices::remember::Remembered;
use crate::devices::values::Reading;
use crate::probes::ParamErrors;

/// What such a check watches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Own {
    File(files::Settings),
    Job(jobs::Settings),
    Program(programs::Settings),
    Log(logs::Settings),
}

/// Whether a `part` is one of them.
pub fn is(part: Option<&str>) -> bool {
    matches!(part, Some(files::PART | jobs::PART | programs::PART | logs::PART))
}

impl Own {
    /// How many of its kind a server can have, and what they are; the agent
    /// has to be told of each.
    pub fn most(&self) -> Option<(&'static str, &'static str, usize)> {
        match self {
            Self::File(_) => Some((files::PART, "path", MAX_PATHS)),
            Self::Program(_) => Some((programs::PART, "program", MAX_WATCHED)),
            Self::Log(_) => Some((logs::PART, "path", MAX_LOGS)),
            Self::Job(_) => None,
        }
    }

    /// Reads and checks the settings; `None` when they are of another check.
    pub fn parse(params: &Value) -> Option<Result<Self, ParamErrors>> {
        match params.get("part").and_then(Value::as_str)? {
            files::PART => Some(files::Settings::parse(params).map(Self::File)),
            jobs::PART => Some(jobs::Settings::parse(params).map(Self::Job)),
            programs::PART => Some(programs::Settings::parse(params).map(Self::Program)),
            logs::PART => Some(logs::Settings::parse(params).map(Self::Log)),
            _ => None,
        }
    }

    pub(super) fn judge(
        &self,
        name: &str,
        readings: &[Reading],
        mem: &mut Remembered,
    ) -> Option<(ServiceState, String)> {
        match self {
            Self::File(s) => s.judge(name, readings, mem),
            Self::Job(s) => s.judge(name, readings, mem),
            Self::Program(s) => s.judge(name, readings, mem),
            Self::Log(s) => s.judge(name, readings, mem),
        }
    }
}
