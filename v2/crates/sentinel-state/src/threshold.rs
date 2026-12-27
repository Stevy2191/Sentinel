//! Values to states: upper and lower WARN/CRIT levels, absolute, percent
//! or rate, optional "for N minutes", recovery levels (hysteresis), and a
//! human check output such as "94 % used, CRIT at 90 %".

use serde::{Deserialize, Serialize};

use crate::machine::Timestamp;
use crate::state::ServiceState;

/// How a sample becomes the value that is compared.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum Measure {
    /// The value as it is.
    #[default]
    Absolute,
    /// The value as a percentage of the sample's total (disk used of size).
    Percent,
    /// Change per second since the previous sample (counters). A counter
    /// that goes down (reset or wrap) waits for the next sample.
    Rate,
}

/// WARN and CRIT levels on one side. On the upper side a value at or above
/// a level breaches it; on the lower side, at or below.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Levels {
    /// WARNING level.
    #[serde(default)]
    pub warn: Option<f64>,
    /// CRITICAL level.
    #[serde(default)]
    pub crit: Option<f64>,
    /// Once WARNING, stay until the value is back past this (hysteresis):
    /// open above 90, close below 80.
    #[serde(default)]
    pub recover_warn: Option<f64>,
    /// Once CRITICAL, stay until the value is back past this.
    #[serde(default)]
    pub recover_crit: Option<f64>,
}

/// Thresholds for one metric.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Thresholds {
    /// Absolute, percent or rate.
    #[serde(default)]
    pub measure: Measure,
    /// Too high.
    #[serde(default)]
    pub upper: Option<Levels>,
    /// Too low.
    #[serde(default)]
    pub lower: Option<Levels>,
    /// A level must be breached this long before the state changes
    /// ("for N minutes"); 0 = at once.
    #[serde(default)]
    pub for_seconds: u32,
    /// Shown after numbers, such as " %", " ms" or " days".
    #[serde(default)]
    pub unit: String,
    /// Shown after the value, such as " used" or " left".
    #[serde(default)]
    pub label: String,
}

/// One measurement.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Sample {
    /// When it was measured.
    pub at: Timestamp,
    /// The value.
    pub value: f64,
    /// The whole, for [`Measure::Percent`].
    #[serde(default)]
    pub total: Option<f64>,
}

/// What thresholds remember between samples (kept in the service status).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Memory {
    /// The previous raw sample, for rates.
    #[serde(default)]
    pub prev: Option<(Timestamp, f64)>,
    /// The state the levels gave last time, after hysteresis.
    #[serde(default)]
    pub level_state: Option<ServiceState>,
    /// Since when a level has been breached, for "for N minutes".
    #[serde(default)]
    pub breach_since: Option<Timestamp>,
}

/// A number for people: at most two decimals, no trailing zeros.
pub fn number(v: f64) -> String {
    let s = format!("{v:.2}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".to_owned() } else { s.to_owned() }
}

/// A size in the unit that is easy to read: `50 kb/s`, not `49988.99 bps`.
fn large(v: f64, units: [&str; 5]) -> String {
    let (mut size, mut at) = (v, 0);
    // 999,999 would be "1000 kb/s".
    while size.abs() >= 999.95 && at + 1 < units.len() {
        size /= 1000.0;
        at += 1;
    }
    format!("{} {}", number((size * 10.0).round() / 10.0), units[at])
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    Upper,
    Lower,
}

impl Side {
    fn breached(self, v: f64, level: f64) -> bool {
        match self {
            Self::Upper => v >= level,
            Self::Lower => v <= level,
        }
    }

    /// Still on the bad side of a recovery level.
    fn not_recovered(self, v: f64, recover: f64) -> bool {
        match self {
            Self::Upper => v > recover,
            Self::Lower => v < recover,
        }
    }
}

impl Thresholds {
    fn sides(&self) -> impl Iterator<Item = (Side, &Levels)> {
        [(Side::Upper, &self.upper), (Side::Lower, &self.lower)]
            .into_iter()
            .filter_map(|(s, l)| l.as_ref().map(|l| (s, l)))
    }

    fn fmt(&self, v: f64) -> String {
        match self.unit.trim() {
            "bps" => large(v, ["b/s", "kb/s", "Mb/s", "Gb/s", "Tb/s"]),
            "B" => large(v, ["B", "kB", "MB", "GB", "TB"]),
            "B/s" => large(v, ["B/s", "kB/s", "MB/s", "GB/s", "TB/s"]),
            _ => format!("{}{}", number(v), self.unit),
        }
    }

    /// The value the levels compare, or the state and output when there is
    /// none to compare.
    fn value(&self, sample: Sample, mem: &mut Memory) -> Result<f64, (ServiceState, String)> {
        if !sample.value.is_finite() {
            return Err((ServiceState::Unknown, "The value is not a number.".to_owned()));
        }
        match self.measure {
            Measure::Absolute => Ok(sample.value),
            Measure::Percent => match sample.total {
                Some(t) if t.is_finite() && t > 0.0 => Ok(sample.value / t * 100.0),
                _ => Err((
                    ServiceState::Unknown,
                    "No total to take a percentage of.".to_owned(),
                )),
            },
            Measure::Rate => {
                let prev = mem.prev.replace((sample.at, sample.value));
                match prev {
                    None => Err((
                        ServiceState::Pending,
                        "Waiting for a second sample to work out the rate.".to_owned(),
                    )),
                    Some((at, _)) if sample.at.0 <= at.0 => Err((
                        ServiceState::Unknown,
                        "Two samples with the same time; cannot work out the rate.".to_owned(),
                    )),
                    Some((_, v)) if sample.value < v => Err((
                        ServiceState::Pending,
                        "The counter went back (reset or wrap); waiting for the next sample.".to_owned(),
                    )),
                    #[allow(clippy::cast_precision_loss)]
                    Some((at, v)) => Ok((sample.value - v) / (sample.at.0 - at.0) as f64),
                }
            }
        }
    }

    /// The state and check output for a sample. `mem` is updated.
    pub fn evaluate(&self, sample: Sample, mem: &mut Memory) -> (ServiceState, String) {
        let v = match self.value(sample, mem) {
            Ok(v) => v,
            Err(out) => return out,
        };
        let shown = format!("{}{}", self.fmt(v), self.label);

        // Raw state from the levels: CRIT first, then WARN.
        let mut state = ServiceState::Ok;
        let mut why = String::new();
        'levels: for (word, pick, st) in [
            (
                "CRIT",
                (|l: &Levels| l.crit) as fn(&Levels) -> Option<f64>,
                ServiceState::Critical,
            ),
            ("WARN", |l: &Levels| l.warn, ServiceState::Warning),
        ] {
            for (side, levels) in self.sides() {
                if let Some(level) = pick(levels)
                    && side.breached(v, level)
                {
                    state = st;
                    why = self.level_text(word, side, level);
                    break 'levels;
                }
            }
        }

        // Hysteresis: once bad, stay until past the recovery level.
        let held = mem.level_state.unwrap_or(ServiceState::Ok);
        for (word, pick, st) in [
            (
                "CRIT",
                (|l: &Levels| l.recover_crit) as fn(&Levels) -> Option<f64>,
                ServiceState::Critical,
            ),
            ("WARN", |l: &Levels| l.recover_warn, ServiceState::Warning),
        ] {
            if held.rank() >= st.rank() && state.rank() < st.rank() {
                for (side, levels) in self.sides() {
                    if let Some(recover) = pick(levels)
                        && side.not_recovered(v, recover)
                    {
                        state = st;
                        let past = if side == Side::Upper { "below" } else { "above" };
                        why = format!("still {word} until {past} {}", self.fmt(recover));
                        break;
                    }
                }
            }
        }
        mem.level_state = Some(state);

        // "For N minutes": the state changes only once breached that long.
        if state == ServiceState::Ok {
            mem.breach_since = None;
        } else if self.for_seconds > 0 {
            let since = *mem.breach_since.get_or_insert(sample.at);
            let lasted = sample.at.0.saturating_sub(since.0);
            if lasted < i64::from(self.for_seconds) {
                return (
                    ServiceState::Ok,
                    format!(
                        "{shown}, {why} (for {} of {} min so far)",
                        lasted / 60,
                        self.for_seconds.div_ceil(60)
                    ),
                );
            }
        }
        if why.is_empty() {
            (state, shown)
        } else {
            (state, format!("{shown}, {why}"))
        }
    }

    fn level_text(&self, word: &str, side: Side, level: f64) -> String {
        match side {
            Side::Upper => format!("{word} at {}", self.fmt(level)),
            Side::Lower => format!("{word} at {} or less", self.fmt(level)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: i64) -> Timestamp {
        Timestamp(s)
    }

    #[test]
    fn sizes_are_easy_to_read() {
        let shown = |v, unit: &str| {
            let t = Thresholds {
                unit: unit.to_owned(),
                ..Thresholds::default()
            };
            t.fmt(v)
        };
        assert_eq!(shown(49_988.99, " bps"), "50 kb/s");
        assert_eq!(shown(0.0, " bps"), "0 b/s");
        assert_eq!(shown(999_960.0, " bps"), "1 Mb/s");
        assert_eq!(shown(1_234_567_890.0, " B"), "1.2 GB");
        assert_eq!(shown(2_500_000.0, " B/s"), "2.5 MB/s");
        assert_eq!(shown(12.81, " %"), "12.81 %");
    }

    fn sample(s: i64, value: f64) -> Sample {
        Sample {
            at: at(s),
            value,
            total: None,
        }
    }

    fn disk() -> Thresholds {
        Thresholds {
            measure: Measure::Percent,
            upper: Some(Levels {
                warn: Some(80.0),
                crit: Some(90.0),
                ..Levels::default()
            }),
            unit: " %".to_owned(),
            label: " used".to_owned(),
            ..Thresholds::default()
        }
    }

    #[test]
    fn upper_levels_with_human_output() {
        let t = disk();
        let mut m = Memory::default();
        let s = |v: f64| Sample {
            total: Some(200.0),
            ..sample(0, v)
        };
        assert_eq!(
            t.evaluate(s(188.0), &mut m),
            (ServiceState::Critical, "94 % used, CRIT at 90 %".to_owned())
        );
        assert_eq!(
            t.evaluate(s(170.0), &mut m),
            (ServiceState::Warning, "85 % used, WARN at 80 %".to_owned())
        );
        assert_eq!(
            t.evaluate(s(100.0), &mut m),
            (ServiceState::Ok, "50 % used".to_owned())
        );
        // The level is included: exactly 90 % is CRIT.
        assert_eq!(t.evaluate(s(180.0), &mut m).0, ServiceState::Critical);
        assert_eq!(
            t.evaluate(
                Sample {
                    total: Some(0.0),
                    ..s(1.0)
                },
                &mut m
            )
            .0,
            ServiceState::Unknown
        );
        assert_eq!(t.evaluate(s(f64::NAN), &mut m).0, ServiceState::Unknown);
    }

    #[test]
    fn lower_levels() {
        let t = Thresholds {
            lower: Some(Levels {
                warn: Some(14.0),
                crit: Some(5.0),
                ..Levels::default()
            }),
            unit: " days".to_owned(),
            label: " left".to_owned(),
            ..Thresholds::default()
        };
        let mut m = Memory::default();
        assert_eq!(
            t.evaluate(sample(0, 3.0), &mut m),
            (
                ServiceState::Critical,
                "3 days left, CRIT at 5 days or less".to_owned()
            )
        );
        assert_eq!(t.evaluate(sample(0, 10.0), &mut m).0, ServiceState::Warning);
        assert_eq!(
            t.evaluate(sample(0, 89.5), &mut m),
            (ServiceState::Ok, "89.5 days left".to_owned())
        );
    }

    #[test]
    fn recovery_levels_hold_the_state() {
        let t = Thresholds {
            upper: Some(Levels {
                warn: Some(80.0),
                crit: Some(90.0),
                recover_warn: Some(70.0),
                recover_crit: Some(85.0),
            }),
            unit: " %".to_owned(),
            ..Thresholds::default()
        };
        let mut m = Memory::default();
        let mut run = |v| t.evaluate(sample(0, v), &mut m);
        assert_eq!(run(75.0).0, ServiceState::Ok, "not yet WARN");
        assert_eq!(run(92.0).0, ServiceState::Critical);
        assert_eq!(
            run(87.0),
            (
                ServiceState::Critical,
                "87 %, still CRIT until below 85 %".to_owned()
            )
        );
        assert_eq!(
            run(84.0).0,
            ServiceState::Warning,
            "past CRIT recovery, still above WARN"
        );
        assert_eq!(run(75.0).0, ServiceState::Warning, "held until below 70");
        assert_eq!(run(69.0).0, ServiceState::Ok);
        assert_eq!(run(75.0).0, ServiceState::Ok, "re-armed: 75 is under WARN");
    }

    #[test]
    fn rates_need_two_samples_and_survive_resets() {
        let t = Thresholds {
            measure: Measure::Rate,
            upper: Some(Levels {
                crit: Some(100.0),
                ..Levels::default()
            }),
            unit: "/s".to_owned(),
            ..Thresholds::default()
        };
        let mut m = Memory::default();
        assert_eq!(t.evaluate(sample(0, 1000.0), &mut m).0, ServiceState::Pending);
        assert_eq!(
            t.evaluate(sample(60, 4000.0), &mut m),
            (ServiceState::Ok, "50/s".to_owned())
        );
        assert_eq!(
            t.evaluate(sample(120, 16_000.0), &mut m).0,
            ServiceState::Critical
        );
        assert_eq!(
            t.evaluate(sample(180, 10.0), &mut m).0,
            ServiceState::Pending,
            "reset"
        );
        assert_eq!(
            t.evaluate(sample(240, 610.0), &mut m),
            (ServiceState::Ok, "10/s".to_owned())
        );
        assert_eq!(t.evaluate(sample(240, 700.0), &mut m).0, ServiceState::Unknown);
    }

    #[test]
    fn for_n_minutes_waits_before_changing() {
        let t = Thresholds {
            for_seconds: 300,
            ..disk()
        };
        let t = Thresholds {
            measure: Measure::Absolute,
            ..t
        };
        let mut m = Memory::default();
        assert_eq!(
            t.evaluate(sample(0, 95.0), &mut m),
            (
                ServiceState::Ok,
                "95 % used, CRIT at 90 % (for 0 of 5 min so far)".to_owned()
            )
        );
        assert_eq!(t.evaluate(sample(240, 95.0), &mut m).0, ServiceState::Ok);
        assert_eq!(
            t.evaluate(sample(300, 85.0), &mut m).0,
            ServiceState::Warning,
            "still breached"
        );
        assert_eq!(t.evaluate(sample(360, 50.0), &mut m).0, ServiceState::Ok);
        assert_eq!(
            t.evaluate(sample(420, 95.0), &mut m).0,
            ServiceState::Ok,
            "starts over"
        );
    }

    #[test]
    fn numbers_read_plainly() {
        assert_eq!(number(94.0), "94");
        assert_eq!(number(1.0 / 3.0), "0.33");
        assert_eq!(number(-0.001), "0");
        assert_eq!(number(12.50), "12.5");
    }
}
