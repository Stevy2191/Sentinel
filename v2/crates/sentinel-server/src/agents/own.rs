//! Checks of an agent that a person set up from nothing, by their `part`. The
//! others come from what a profile or a server offers.

use sentinel_state::ServiceState;
use serde_json::Value;

use super::{files, jobs};
use crate::devices::remember::Remembered;
use crate::devices::values::Reading;
use crate::probes::ParamErrors;

/// What such a check watches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Own {
    File(files::Settings),
    Job(jobs::Settings),
}

/// Whether a `part` is one of them.
pub fn is(part: Option<&str>) -> bool {
    matches!(part, Some(files::PART | jobs::PART))
}

impl Own {
    /// Reads and checks the settings; `None` when they are of another check.
    pub fn parse(params: &Value) -> Option<Result<Self, ParamErrors>> {
        match params.get("part").and_then(Value::as_str)? {
            files::PART => Some(files::Settings::parse(params).map(Self::File)),
            jobs::PART => Some(jobs::Settings::parse(params).map(Self::Job)),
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
        }
    }
}
