//! Checks of programs on a server, by name (phase 5, D9): whether they run,
//! how many, and what they use together.

use sentinel_core::agent::catalog;
use sentinel_core::agent::programs::check_name;
use sentinel_state::ServiceState;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::files::size;
use crate::devices::remember::{self, Remembered};
use crate::devices::values::Reading;
use crate::probes::ParamErrors;

/// Their `part`; other checks of an agent have another.
pub const PART: &str = "program";

/// What is wanted of a program. That it runs always is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    /// `program`.
    pub part: String,
    /// Its name, with `*` and `?` for any characters.
    pub program: String,
    /// WARNING when fewer run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count_under: Option<u64>,
    /// WARNING when more run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count_over: Option<u64>,
    /// WARNING when they use more of all cores (percent).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu_over: Option<u64>,
    /// WARNING when they use more memory (bytes).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_over: Option<u64>,
}

impl Settings {
    /// Reads and checks them.
    pub fn parse(params: &Value) -> Result<Self, ParamErrors> {
        let wrong = |key: &str, why: String| ParamErrors::from([(key.to_owned(), why)]);
        for (key, most) in [
            ("count_under", 1 << 53),
            ("count_over", 1 << 53),
            ("cpu_over", 100),
            ("memory_over", 1 << 53),
        ] {
            if let Some(v) = params.get(key)
                && !v.is_null()
                && !v.as_u64().is_some_and(|n| (1..most).contains(&n))
            {
                let why = if key == "cpu_over" {
                    "Enter a whole number from 1 to 99."
                } else {
                    "Enter a whole number, 1 or more."
                };
                return Err(wrong(key, why.to_owned()));
            }
        }
        let s: Self = serde_json::from_value(params.clone()).map_err(|e| wrong("", format!("{e}.")))?;
        check_name(&s.program).map_err(|e| wrong("program", format!("{e}.")))?;
        if let (Some(least), Some(most)) = (s.count_under, s.count_over)
            && least > most
        {
            let why = "This is less than the number above, so there would always be a warning.";
            return Err(wrong("count_over", why.to_owned()));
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
            let fits = |r: &&Reading| r.measured.metric == metric.name && r.measured.instance == self.program;
            readings.iter().find(fits).and_then(|r| r.measured.value)
        };
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "counts and sizes; below 0 becomes 0"
        )]
        let whole = |metric| of(metric).map(|v| v as u64);
        let Some(count) = whole(catalog::PROGRAM_COUNT) else {
            let output = "The agent does not count this program. It may be older than this check: update it.";
            return remember::missed(&mut mem.missing, name)
                .then(|| (ServiceState::Unknown, output.to_owned()));
        };
        mem.missing.remove(name);
        if count == 0 {
            return Some((ServiceState::Critical, "It does not run.".to_owned()));
        }
        let memory = whole(catalog::PROGRAM_MEMORY).unwrap_or_default();
        // Not there at the first look after the agent started.
        let cpu = of(catalog::PROGRAM_CPU);

        let mut wrong = Vec::new();
        if let Some(least) = self.count_under.filter(|least| count < *least) {
            wrong.push(format!("fewer than {least} run"));
        }
        if let Some(most) = self.count_over.filter(|most| count > *most) {
            wrong.push(format!("more than {most} run"));
        }
        #[expect(clippy::cast_precision_loss, reason = "99 at most")]
        if let Some(most) = self.cpu_over.filter(|most| cpu.is_some_and(|n| n > *most as f64)) {
            wrong.push(format!("more than {most} % of the CPU is used"));
        }
        if let Some(most) = self.memory_over.filter(|most| memory > *most) {
            wrong.push(format!("more than {} of memory is used", size(most)));
        }
        let mut found = match count {
            1 => "It runs".to_owned(),
            n => format!("{n} run"),
        };
        if let Some(cpu) = cpu {
            found.push_str(&format!(", CPU {cpu:.1} %"));
        }
        found.push_str(&format!(", memory {}", size(memory)));
        if wrong.is_empty() {
            return Some((ServiceState::Ok, format!("{found}.")));
        }
        let mut why = wrong.join(", ");
        why.replace_range(..1, &why[..1].to_uppercase());
        Some((ServiceState::Warning, format!("{why}. {found}.")))
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn settings_are_checked() {
        let bad = |more: Value| {
            let mut params = json!({"part": "program", "program": "nginx"});
            for (key, value) in more.as_object().into_iter().flatten() {
                params[key] = value.clone();
            }
            let errors = Settings::parse(&params).expect_err("it is wrong");
            errors.into_keys().next().unwrap_or_default()
        };
        assert_eq!(bad(json!({"program": "/usr/sbin/nginx"})), "program");
        assert_eq!(bad(json!({"cpu_over": 100})), "cpu_over");
        assert_eq!(bad(json!({"memory_over": 1.5})), "memory_over");
        assert_eq!(bad(json!({"count_under": 3, "count_over": 2})), "count_over");
        assert_eq!(bad(json!({"path": "/"})), "");
        assert!(
            Settings::parse(&json!({"part": "program", "program": "php-fpm*", "count_under": 2})).is_ok()
        );
    }

    #[test]
    fn what_runs_is_judged() {
        use ServiceState::{Critical, Ok, Unknown, Warning};
        let settings = Settings {
            part: PART.to_owned(),
            program: "web*".to_owned(),
            count_under: Some(2),
            count_over: Some(4),
            cpu_over: Some(50),
            memory_over: Some(1 << 30),
        };
        let is = |count: f64, cpu: Option<f64>, memory: f64, state, text: &str| {
            let mut readings = vec![
                Reading::gauge("program_count", "other", "", 9.0),
                Reading::gauge("program_count", "web*", "", count),
                Reading::gauge("program_memory", "web*", "B", memory),
            ];
            readings.extend(cpu.map(|cpu| Reading::gauge("program_cpu_pct", "web*", "%", cpu)));
            let found = settings.judge("Web", &readings, &mut Remembered::default());
            assert_eq!(found, Some((state, text.to_owned())));
        };
        let mib = f64::from(1 << 20);
        is(
            3.0,
            Some(12.34),
            300.0 * mib,
            Ok,
            "3 run, CPU 12.3 %, memory 300 MB.",
        );
        is(2.0, None, 300.0 * mib, Ok, "2 run, memory 300 MB.");
        is(0.0, Some(0.0), 0.0, Critical, "It does not run.");
        is(
            1.0,
            Some(60.0),
            2048.0 * mib,
            Warning,
            "Fewer than 2 run, more than 50 % of the CPU is used, more than 1 GB of memory is used. \
             It runs, CPU 60.0 %, memory 2 GB.",
        );
        is(5.0, None, mib, Warning, "More than 4 run. 5 run, memory 1 MB.");

        let mut mem = Remembered::default();
        assert_eq!(settings.judge("Web", &[], &mut mem), None);
        assert_eq!(settings.judge("Web", &[], &mut mem), None);
        let gone = settings.judge("Web", &[], &mut mem).map(|j| j.0);
        assert_eq!(gone, Some(Unknown));
    }
}
