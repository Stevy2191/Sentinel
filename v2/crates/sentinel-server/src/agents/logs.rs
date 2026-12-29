//! Checks of log files on a server (phase 5, D10): a problem when a line with
//! certain words appears. The agent searches, and only in folders that somebody
//! allowed on the server itself.

use sentinel_core::agent::catalog;
use sentinel_core::agent::files::check_path;
use sentinel_core::agent::logs::{Log, check_texts};
use sentinel_state::ServiceState;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::devices::remember::{self, Remembered};
use crate::devices::values::Reading;
use crate::probes::ParamErrors;
use crate::push::human;

/// Their `part`; other checks of an agent have another.
pub const PART: &str = "log";
/// How long a line is a problem.
const HOLD: u64 = 3_600;
/// The agent looks once a minute, and a check wants to see it more than once.
const SHORTEST: u64 = 300;
const LONGEST: u64 = 30 * 86_400;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    /// `log`.
    pub part: String,
    /// The whole path on the server; `*` and `?` in the last part.
    pub path: String,
    /// WARNING when a line has one of these. `*` is anything.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warning: Vec<String>,
    /// CRITICAL when a line has one of these.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub critical: Vec<String>,
    /// Lines with one of these never count.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ignore: Vec<String>,
    /// How long it stays a problem after the last such line (seconds). One
    /// hour when nothing is said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hold: Option<u64>,
}

impl Settings {
    /// Reads and checks them.
    pub fn parse(params: &Value) -> Result<Self, ParamErrors> {
        let wrong = |key: &str, why: String| ParamErrors::from([(key.to_owned(), why)]);
        if let Some(v) = params.get("hold")
            && !v.is_null()
            && !v.as_u64().is_some_and(|n| (SHORTEST..=LONGEST).contains(&n))
        {
            return Err(wrong("hold", "Enter 5 minutes to 30 days.".to_owned()));
        }
        let s: Self = serde_json::from_value(params.clone()).map_err(|e| wrong("", format!("{e}.")))?;
        check_path(&s.path).map_err(|e| wrong("path", format!("{e}.")))?;
        for (key, texts) in [
            ("warning", &s.warning),
            ("critical", &s.critical),
            ("ignore", &s.ignore),
        ] {
            check_texts(texts).map_err(|e| wrong(key, format!("{e}.")))?;
        }
        if s.warning.is_empty() && s.critical.is_empty() {
            let why = "Enter what to look for, here or under Critical.";
            return Err(wrong("warning", why.to_owned()));
        }
        Ok(s)
    }

    /// What the agent has to know of it.
    pub fn log(self) -> Log {
        Log {
            path: self.path,
            warning: self.warning,
            critical: self.critical,
            ignore: self.ignore,
        }
    }

    /// What a report says about it; `None` when it does not say yet.
    pub(super) fn judge(
        &self,
        name: &str,
        readings: &[Reading],
        mem: &mut Remembered,
    ) -> Option<(ServiceState, String)> {
        let of = |metric: catalog::Metric| {
            let fits = |r: &&Reading| r.measured.metric == metric.name && r.measured.instance == self.path;
            readings.iter().find(fits).map(|r| &r.measured)
        };
        let Some(word) = of(catalog::LOG_STATE).and_then(|m| m.text.as_deref()) else {
            let output =
                "The agent does not search this file yet. It may be older than this check: update it.";
            return remember::missed(&mut mem.missing, name)
                .then(|| (ServiceState::Unknown, output.to_owned()));
        };
        mem.missing.remove(name);
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "seconds; below 0 becomes 0"
        )]
        let age = |metric| of(metric).and_then(|m| m.value).map(|v| v as u64);
        // In whole minutes: the agent looks once in one.
        let time = |s: u64| match s / 60 {
            0 => "less than a minute".to_owned(),
            m => human(i64::try_from(m * 60).unwrap_or(i64::MAX)),
        };
        let hold = self.hold.unwrap_or(HOLD);
        let critical = age(catalog::LOG_CRITICAL_AGE);
        let warning = age(catalog::LOG_WARNING_AGE);
        for (state, age, line) in [
            (ServiceState::Critical, critical, catalog::LOG_CRITICAL_LINE),
            (ServiceState::Warning, warning, catalog::LOG_WARNING_LINE),
        ] {
            if let Some(age) = age.filter(|age| *age < hold) {
                let line = of(line).and_then(|m| m.text.as_deref()).unwrap_or_default();
                return Some((state, format!("Found {} ago:\n{line}", time(age))));
            }
        }
        let unknown = |why: &str| Some((ServiceState::Unknown, why.to_owned()));
        match word {
            "there" | "there, not all of it" => {}
            "not there" => return unknown("There is no such file."),
            "not allowed" => {
                return unknown(
                    "The agent may not read log files in this folder. Allow it on the server: \
                     sentinel-agent logs allow, and then the folder.",
                );
            }
            "no access" => {
                return unknown(
                    "The agent's account may not read this file. The help page \"Watch a log file\" says how to let it.",
                );
            }
            "not a file" => {
                return unknown("This is a folder, not a file. Add the name of the file, or *.log.");
            }
            _ => return unknown("The disk or share gave no answer."),
        }
        let mut output = match critical.into_iter().chain(warning).min() {
            Some(age) => format!("Nothing new. The last such line was found {} ago.", time(age)),
            None => "Nothing found.".to_owned(),
        };
        if word != "there" {
            output.push_str(" A part could not be read, or was too much to read.");
        }
        Some((ServiceState::Ok, output))
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn settings_are_checked() {
        let bad = |more: Value| {
            let mut params = json!({"part": "log", "path": "/var/log/app.log", "warning": ["error"]});
            for (key, value) in more.as_object().into_iter().flatten() {
                params[key] = value.clone();
            }
            let errors = Settings::parse(&params).expect_err("it is wrong");
            errors.into_keys().next().unwrap_or_default()
        };
        assert_eq!(bad(json!({"path": "app.log"})), "path");
        assert_eq!(bad(json!({"warning": []})), "warning");
        assert_eq!(bad(json!({"critical": ["*"]})), "critical");
        assert_eq!(bad(json!({"ignore": [""]})), "ignore");
        assert_eq!(bad(json!({"hold": 60})), "hold");
        assert_eq!(bad(json!({"other": 1})), "");
        let good = json!({"part": "log", "path": "/var/log/*.log", "critical": ["disk*full"], "hold": 300});
        assert!(Settings::parse(&good).is_ok());
    }

    #[test]
    fn what_was_found_is_judged() {
        use ServiceState::{Critical, Ok, Unknown, Warning};
        let at = "/var/log/app.log";
        let settings =
            Settings::parse(&json!({"part": "log", "path": at, "warning": ["error"], "critical": ["full"]}))
                .expect("good settings");
        let is = |word: &str, warning: Option<f64>, critical: Option<f64>, state, text: &str| {
            let mut readings = vec![Reading::text("log_state", at, word)];
            readings.extend(warning.map(|a| Reading::gauge("log_warning_age", at, "s", a)));
            readings.extend(critical.map(|a| Reading::gauge("log_critical_age", at, "s", a)));
            readings.push(Reading::text("log_warning_line", at, "> an error"));
            readings.push(Reading::text("log_critical_line", at, "> full"));
            let found = settings.judge("App", &readings, &mut Remembered::default());
            let (is, output) = found.expect("it says something");
            assert_eq!(is, state, "{output}");
            assert!(output.starts_with(text), "{output}");
        };
        is("there", None, None, Ok, "Nothing found.");
        is(
            "there",
            Some(120.0),
            None,
            Warning,
            "Found 2 min ago:\n> an error",
        );
        is(
            "there",
            Some(1.0),
            Some(3_599.0),
            Critical,
            "Found 59 min ago:\n> full",
        );
        is(
            "there",
            Some(7_200.0),
            Some(3_600.0),
            Ok,
            "Nothing new. The last such line was found 1 h ago.",
        );
        is(
            "not there",
            Some(120.0),
            None,
            Warning,
            "Found 2 min ago:\n> an error",
        );
        is("not there", None, None, Unknown, "There is no such file.");
        is("not allowed", None, None, Unknown, "The agent may not read");
        is("no access", None, None, Unknown, "The agent's account");
    }
}
