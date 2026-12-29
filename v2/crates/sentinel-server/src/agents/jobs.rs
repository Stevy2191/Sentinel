//! Checks of jobs that a server runs by a plan (phase 5, D13): how the last run
//! went, and whether there was one lately.

use sentinel_core::agent::catalog;
use sentinel_state::ServiceState;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::devices::remember::{self, Remembered};
use crate::devices::values::Reading;
use crate::probes::ParamErrors;
use crate::push::human;

/// Their `part`; other checks of an agent have another.
pub const PART: &str = "job";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    /// `job`.
    pub part: String,
    /// Its name, as the agent says it.
    pub job: String,
    /// WARNING when it began longer ago (seconds).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub older_than: Option<u64>,
}

impl Settings {
    /// Reads and checks them.
    pub fn parse(params: &Value) -> Result<Self, ParamErrors> {
        let wrong = |key: &str, why: String| ParamErrors::from([(key.to_owned(), why)]);
        if let Some(v) = params.get("older_than")
            && !v.is_null()
            && !v.as_u64().is_some_and(|n| (1..1 << 53).contains(&n))
        {
            return Err(wrong("older_than", "Enter a whole number, 1 or more.".to_owned()));
        }
        let s: Self = serde_json::from_value(params.clone()).map_err(|e| wrong("", format!("{e}.")))?;
        if s.job.is_empty() || s.job.chars().count() > 256 || s.job.chars().any(char::is_control) {
            return Err(wrong("job", "Choose a job.".to_owned()));
        }
        Ok(s)
    }

    /// What a report says about it; `None` when it does not say yet.
    pub(super) fn judge(
        &self,
        name: &str,
        readings: &[Reading],
        mem: &mut Remembered,
    ) -> Option<(ServiceState, String)> {
        let of = |metric: catalog::Metric| {
            let fits = |r: &&Reading| r.measured.metric == metric.name && r.measured.instance == self.job;
            readings.iter().find(fits).map(|r| &r.measured)
        };
        let Some(word) = of(catalog::JOB_STATE).and_then(|m| m.text.as_deref()) else {
            let output = "The server does not have this job any more, or its agent is older than this check.";
            return remember::missed(&mut mem.missing, name)
                .then(|| (ServiceState::Unknown, output.to_owned()));
        };
        mem.missing.remove(name);
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "seconds; below 0 becomes 0"
        )]
        let age = of(catalog::JOB_AGE).and_then(|m| m.value).map(|v| v as u64);
        let time = |s: u64| human(i64::try_from(s).unwrap_or(i64::MAX));
        let ago = age.map_or_else(
            || "It has not run yet.".to_owned(),
            |s| format!("It began {} ago.", time(s)),
        );
        let late = self.older_than.filter(|most| age.is_some_and(|age| age > *most));
        Some(match word.split(',').next() {
            Some("failed") => {
                let why = word.strip_prefix("failed, ").map(|w| format!(": {w}"));
                let output = format!("The last run failed{}. {ago}", why.unwrap_or_default());
                (ServiceState::Critical, output)
            }
            Some("turned off") => (
                ServiceState::Warning,
                format!("Its timer is turned off, so it does not run. {ago}"),
            ),
            Some("worked" | "running" | "not run yet") => match late {
                Some(most) => (
                    ServiceState::Warning,
                    format!("It has not begun for more than {}. {ago}", time(most)),
                ),
                None if word == "running" => (ServiceState::Ok, format!("It runs right now. {ago}")),
                None if word == "worked" => (ServiceState::Ok, format!("The last run worked. {ago}")),
                None => (ServiceState::Ok, ago),
            },
            _ => (ServiceState::Unknown, format!("{word}. {ago}")),
        })
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn settings_are_checked() {
        let bad = |params: Value| {
            let errors = Settings::parse(&params).expect_err("it is wrong");
            errors.into_keys().next().unwrap_or_default()
        };
        assert_eq!(bad(json!({"part": "job", "job": ""})), "job");
        assert_eq!(
            bad(json!({"part": "job", "job": "a", "older_than": 0})),
            "older_than"
        );
        assert_eq!(bad(json!({"part": "job", "job": "a", "path": "/"})), "");
        assert!(Settings::parse(&json!({"part": "job", "job": "backup"})).is_ok());
    }

    #[test]
    fn how_it_went_is_judged() {
        use ServiceState::{Critical, Ok, Unknown, Warning};
        let settings = Settings {
            part: PART.to_owned(),
            job: "backup".to_owned(),
            older_than: Some(90_000),
        };
        let is = |word: &str, age: Option<f64>, state, text: &str| {
            let mut readings = vec![
                Reading::text("job_state", "other", "failed"),
                Reading::text("job_state", "backup", word),
            ];
            readings.extend(age.map(|age| Reading::gauge("job_age", "backup", "s", age)));
            let found = settings.judge("Backup", &readings, &mut Remembered::default());
            assert_eq!(found, Some((state, text.to_owned())));
        };
        is(
            "worked",
            Some(3600.0),
            Ok,
            "The last run worked. It began 1 h ago.",
        );
        is(
            "running",
            Some(60.0),
            Ok,
            "It runs right now. It began 1 min ago.",
        );
        is("not run yet", None, Ok, "It has not run yet.");
        is(
            "worked",
            Some(90_001.0),
            Warning,
            "It has not begun for more than 1 d 1 h. It began 1 d 1 h ago.",
        );
        is(
            "failed, exit code 3",
            Some(90_001.0),
            Critical,
            "The last run failed: exit code 3. It began 1 d 1 h ago.",
        );
        is(
            "turned off",
            Some(60.0),
            Warning,
            "Its timer is turned off, so it does not run. It began 1 min ago.",
        );
        is("odd", None, Unknown, "odd. It has not run yet.");

        let mut mem = Remembered::default();
        assert_eq!(settings.judge("Backup", &[], &mut mem), None);
        assert_eq!(settings.judge("Backup", &[], &mut mem), None);
        let gone = settings.judge("Backup", &[], &mut mem).map(|j| j.0);
        assert_eq!(gone, Some(Unknown));
    }
}
