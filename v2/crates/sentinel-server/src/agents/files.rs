//! Checks of files and folders on a server (phase 5, D12). A person says
//! where to look and what is wrong there; the agent tells what it finds. Only
//! names, sizes and times: never what is in a file.

use sentinel_core::agent::catalog;
use sentinel_core::agent::files::check_path;
use sentinel_state::ServiceState;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::devices::remember::{self, Remembered};
use crate::devices::values::Reading;
use crate::probes::ParamErrors;
use crate::push::human;

/// Their `part`; other checks of an agent have another.
pub const PART: &str = "file";

/// What is wanted of a file or folder. That it is there always is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    /// `file`.
    pub part: String,
    /// The whole path on the server; `*` and `?` in the last part.
    pub path: String,
    /// WARNING when the newest file was changed longer ago (seconds).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub older_than: Option<u64>,
    /// WARNING when the newest file is smaller (bytes).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub smaller_than: Option<u64>,
    /// WARNING when all files together are larger (bytes).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total_over: Option<u64>,
    /// WARNING when there are more files.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count_over: Option<u64>,
}

/// Whether these are the settings of such a check.
pub fn is(params: &Value) -> bool {
    params.get("part").and_then(Value::as_str) == Some(PART)
}

impl Settings {
    /// Reads and checks them.
    pub fn parse(params: &Value) -> Result<Self, ParamErrors> {
        let wrong = |key: &str, why: String| ParamErrors::from([(key.to_owned(), why)]);
        // Said at the field, not with the words of the JSON reader. A number
        // beyond this would not be the same in a browser.
        for key in ["older_than", "smaller_than", "total_over", "count_over"] {
            let least = u64::from(key != "count_over");
            let fits = |n: u64| (least..1 << 53).contains(&n);
            if let Some(v) = params.get(key)
                && !v.is_null()
                && !v.as_u64().is_some_and(fits)
            {
                return Err(wrong(key, format!("Enter a whole number, {least} or more.")));
            }
        }
        let s: Self = serde_json::from_value(params.clone()).map_err(|e| wrong("", format!("{e}.")))?;
        check_path(&s.path).map_err(|e| wrong("path", format!("{e}.")))?;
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
            let fits = |r: &&Reading| r.measured.metric == metric.name && r.measured.instance == self.path;
            readings.iter().find(fits).map(|r| &r.measured)
        };
        let Some(word) = of(catalog::FILE_STATE).and_then(|m| m.text.as_deref()) else {
            let output = "The agent has not looked there. It may be older than this check: update it.";
            return remember::missed(&mut mem.missing, name)
                .then(|| (ServiceState::Unknown, output.to_owned()));
        };
        mem.missing.remove(name);
        let (word, all) = match word.split_once(',') {
            Some((word, _)) => (word, false),
            None => (word, true),
        };
        match word {
            "there" => {}
            "not there" => return Some((ServiceState::Critical, "It is not there.".to_owned())),
            "no access" => {
                let output = "The agent may not look there. Give its account access to the folder.";
                return Some((ServiceState::Unknown, output.to_owned()));
            }
            _ => {
                let output = "The disk or share gave no answer.";
                return Some((ServiceState::Unknown, output.to_owned()));
            }
        }
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "sizes, counts and ages; below 0 becomes 0"
        )]
        let number = |metric| of(metric).and_then(|m| m.value).map(|v| v as u64);
        let count = number(catalog::FILE_COUNT).unwrap_or_default();
        let total = number(catalog::FILE_TOTAL).unwrap_or_default();
        let newest = number(catalog::FILE_AGE).zip(number(catalog::FILE_SIZE));

        let mut wrong = Vec::new();
        // The newest may be one that the agent did not get to.
        let mut unsure = false;
        if let Some((age, bytes)) = newest {
            if let Some(most) = self.older_than.filter(|most| age > *most) {
                unsure |= !all;
                wrong.push(format!("the newest file is older than {}", time(most)));
            }
            if let Some(least) = self.smaller_than.filter(|least| bytes < *least) {
                unsure |= !all;
                wrong.push(format!("the newest file is smaller than {}", size(least)));
            }
        } else if self.older_than.or(self.smaller_than).is_some() {
            unsure |= !all;
            wrong.push("there is no file in it".to_owned());
        }
        let mut sure = false;
        if let Some(most) = self.total_over.filter(|most| total > *most) {
            sure = true;
            wrong.push(format!("it is larger than {}", size(most)));
        }
        if let Some(most) = self.count_over.filter(|most| count > *most) {
            sure = true;
            wrong.push(format!("it holds more than {most} files"));
        }

        let mut found = match count {
            0 => "No files".to_owned(),
            1 => "1 file".to_owned(),
            n => format!("{n} files"),
        };
        if !all {
            found.insert_str(0, "At least ");
        }
        if let Some((age, bytes)) = newest {
            let name = of(catalog::FILE_NEWEST).and_then(|m| m.text.as_deref());
            let name = name.unwrap_or_default();
            found = format!("{found}, newest {name}, {} old, {}", time(age), size(bytes));
        }
        let state = if wrong.is_empty() {
            return Some((ServiceState::Ok, format!("{found}.")));
        } else if unsure && !sure {
            found.push_str(". The agent could not look at all of it, so this may be wrong");
            ServiceState::Unknown
        } else {
            ServiceState::Warning
        };
        let mut why = wrong.join(", ");
        why.replace_range(..1, &why[..1].to_uppercase());
        Some((state, format!("{why}. {found}.")))
    }
}

fn time(seconds: u64) -> String {
    human(i64::try_from(seconds).unwrap_or(i64::MAX))
}

/// `812 MB`, `1.4 GB`, as on the pages.
fn size(bytes: u64) -> String {
    #[expect(clippy::cast_precision_loss, reason = "only one digit is shown")]
    let mut n = bytes as f64;
    let mut units = ["bytes", "KB", "MB", "GB", "TB", "PB"].into_iter();
    let mut unit = units.next().unwrap_or_default();
    while n >= 1023.5
        && let Some(next) = units.next()
    {
        n /= 1024.0;
        unit = next;
    }
    if n < 9.95 && n.fract() > 0.0 {
        let n = format!("{n:.1}");
        format!("{} {unit}", n.trim_end_matches(".0"))
    } else {
        format!("{n:.0} {unit}")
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
        assert_eq!(bad(json!({"part": "file", "path": "backup"})), "path");
        assert_eq!(
            bad(json!({"part": "file", "path": "/b", "older_than": 0})),
            "older_than"
        );
        assert_eq!(
            bad(json!({"part": "file", "path": "/b", "total_over": 1.5})),
            "total_over"
        );
        assert_eq!(bad(json!({"part": "file", "path": "/b", "older": 1})), "");
        let good = json!({"part": "file", "path": "/srv/*.dump", "older_than": 90_000, "count_over": 0});
        assert!(Settings::parse(&good).is_ok());
    }

    #[test]
    fn sizes_are_short() {
        let all = [0, 999, 1_434, 10_230, 812 << 20, (1 << 30) - 1].map(size);
        assert_eq!(all, ["0 bytes", "999 bytes", "1.4 KB", "10 KB", "812 MB", "1 GB"]);
    }

    fn found(word: &str, files: f64, newest: Option<(f64, f64)>) -> Vec<Reading> {
        let at = "/srv/*.dump";
        let mut all = vec![
            Reading::text("file_state", at, word),
            Reading::text("file_state", "/other", "not there"),
        ];
        if word.starts_with("there") {
            all.push(Reading::gauge("file_count", at, "", files));
            all.push(Reading::gauge("file_total", at, "B", 5e9));
        }
        if let Some((age, bytes)) = newest {
            all.push(Reading::text("file_newest", at, "a.dump"));
            all.push(Reading::gauge("file_age", at, "s", age));
            all.push(Reading::gauge("file_size", at, "B", bytes));
        }
        all
    }

    fn judge(params: Value, readings: &[Reading]) -> (ServiceState, String) {
        let mut all = json!({"part": "file", "path": "/srv/*.dump"});
        for (key, v) in params.as_object().expect("settings") {
            all[key] = v.clone();
        }
        let settings = Settings::parse(&all).expect("good settings");
        settings
            .judge("Backup", readings, &mut Remembered::default())
            .expect("it says something")
    }

    #[test]
    fn what_is_found_is_judged() {
        use ServiceState::{Critical, Ok, Unknown, Warning};
        let old = found("there", 14.0, Some((90_061.0, 851_443_712.0)));
        let is = |params, readings: &[Reading], state, text: &str| {
            assert_eq!(judge(params, readings), (state, text.to_owned()));
        };
        let what = "14 files, newest a.dump, 1 d 1 h old, 812 MB.";
        is(json!({}), &old, Ok, what);
        is(
            json!({"older_than": 90_061, "smaller_than": 851_443_712}),
            &old,
            Ok,
            what,
        );
        let late = format!("The newest file is older than 1 d. {what}");
        is(json!({"older_than": 86_400}), &old, Warning, &late);
        let both = format!("It is larger than 4 GB, it holds more than 13 files. {what}");
        is(
            json!({"total_over": 4_294_967_296_u64, "count_over": 13}),
            &old,
            Warning,
            &both,
        );
        let none = found("there", 0.0, None);
        is(json!({}), &none, Ok, "No files.");
        is(
            json!({"older_than": 60}),
            &none,
            Warning,
            "There is no file in it. No files.",
        );
        is(
            json!({}),
            &found("not there", 0.0, None),
            Critical,
            "It is not there.",
        );
        assert_eq!(judge(json!({}), &found("no access", 0.0, None)).0, Unknown);
        assert_eq!(judge(json!({}), &found("no answer", 0.0, None)).0, Unknown);

        // The newest may be among those that the agent did not see.
        let part = found("there, not all of it", 100_000.0, Some((90_061.0, 851_443_712.0)));
        assert_eq!(judge(json!({"older_than": 86_400}), &part).0, Unknown);
        assert_eq!(
            judge(json!({"older_than": 86_400, "count_over": 5}), &part).0,
            Warning
        );
        assert_eq!(judge(json!({}), &part).0, Ok);
    }

    #[test]
    fn an_agent_that_says_nothing_is_told_after_a_while() {
        let settings = Settings::parse(&json!({"part": "file", "path": "/a"})).expect("good");
        let mut mem = Remembered::default();
        assert_eq!(settings.judge("A", &[], &mut mem), None);
        assert_eq!(settings.judge("A", &[], &mut mem), None);
        let said = settings.judge("A", &[], &mut mem).map(|j| j.0);
        assert_eq!(said, Some(ServiceState::Unknown));
    }
}
