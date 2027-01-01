//! One value of a device as a check of its own (phase 3, G3): someone names
//! an OID and says what is good. It is read with everything else in the poll.
//! User-facing: `v2/help/snmp-values.md`.

use std::collections::{BTreeMap, HashMap};
use std::time::{Duration, Instant};

use regex::{Regex, RegexBuilder};
use sentinel_profiles::format::{Limits, Pair};
use sentinel_snmp::{Device, Oid, SnmpError, Value as Read};
use sentinel_state::threshold::{Memory, Sample};
use sentinel_state::{ServiceState, Timestamp};
use sentinel_store::metrics::Kind;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::traffic::{Count, Moved, moved};
use crate::ingest::Measured;
use crate::probes::ParamErrors;

/// The part that is one value: `oid` says which.
pub const VALUE: &str = "value";

/// Longest text that is shown.
const SHOWN: usize = 200;
/// Two readings closer together make no rate.
const SHORTEST: Duration = Duration::from_secs(5);

/// How a text is compared.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Compare {
    /// It is in it.
    #[default]
    Contains,
    /// It is not in it.
    ContainsNot,
    /// It is the same.
    Is,
    /// It is another.
    IsNot,
    /// A regular expression fits.
    Matches,
    /// None fits.
    MatchesNot,
}

/// The settings of such a check.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Settings {
    /// `value`.
    pub part: String,
    /// Which value: `1.3.6.1.2.1.1.3.0`.
    pub oid: String,
    /// Unit of the number.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub unit: String,
    /// The number times this.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scale: Option<f64>,
    /// It is a counter: how much it goes up in a second.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub per_second: bool,
    /// WARNING from this value up.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub warn_high: Option<f64>,
    /// CRITICAL from this value up.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub crit_high: Option<f64>,
    /// WARNING from this value down.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub warn_low: Option<f64>,
    /// CRITICAL from this value down.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub crit_low: Option<f64>,
    /// The text it should be; CRITICAL otherwise.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub expect: String,
    /// What it means when it is not: `The line is down`. It becomes the title
    /// of the problem.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub means: String,
    /// How it is compared.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub compare: Option<Compare>,
    /// Large and small letters are the same.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub any_case: bool,
}

/// An OID in numbers.
pub fn numbers(oid: &str) -> Option<Vec<u32>> {
    let parts: Vec<u32> = oid
        .split('.')
        .map(|p| {
            p.bytes()
                .all(|b| b.is_ascii_digit())
                .then(|| p.parse().ok())
                .flatten()
        })
        .collect::<Option<_>>()?;
    let known = (3..=128).contains(&parts.len()) && parts[0] <= 2 && (parts[0] == 2 || parts[1] < 40);
    known.then_some(parts)
}

fn pattern(s: &Settings) -> Result<Regex, regex::Error> {
    RegexBuilder::new(&s.expect)
        .case_insensitive(s.any_case)
        .size_limit(1 << 20)
        .build()
}

impl Settings {
    /// Reads and checks them.
    pub fn parse(params: &Value) -> Result<Self, ParamErrors> {
        let wrong = |key: &str, why: &str| ParamErrors::from([(key.to_owned(), why.to_owned())]);
        // Said at the field, not with the words of the JSON reader.
        for key in ["scale", "warn_high", "crit_high", "warn_low", "crit_low"] {
            if params.get(key).is_some_and(|v| !v.is_null() && !v.is_number()) {
                return Err(wrong(key, "Enter a number."));
            }
        }
        let s: Self = serde_json::from_value(params.clone()).map_err(|e| wrong("", &format!("{e}.")))?;
        let mut errors = ParamErrors::new();
        let mut say = |key: &str, why: &str| {
            errors.entry(key.to_owned()).or_insert_with(|| why.to_owned());
        };
        match numbers(&s.oid) {
            None => say(
                "oid",
                "Enter its number, such as 1.3.6.1.2.1.1.3.0, or a name from a MIB file.",
            ),
            Some(o) if sentinel_profiles::format::secret(&o).is_some() => {
                say("oid", "This may be a password, so Sentinel does not show it.");
            }
            Some(_) => {}
        }
        if s.unit.chars().count() > 20 || s.unit.chars().any(char::is_control) {
            say("unit", "At most 20 characters.");
        }
        if s.scale.is_some_and(|x| x == 0.0) {
            say("scale", "It cannot be 0.");
        }
        let both = |low: Option<f64>, high: Option<f64>| matches!((low, high), (Some(l), Some(h)) if l >= h);
        if both(s.warn_high, s.crit_high) && s.warn_high != s.crit_high {
            say("crit_high", "It must be higher than the one for a warning.");
        }
        if both(s.crit_low, s.warn_low) && s.warn_low != s.crit_low {
            say("crit_low", "It must be lower than the one for a warning.");
        }
        let high = [s.warn_high, s.crit_high].into_iter().flatten().reduce(f64::min);
        let low = [s.warn_low, s.crit_low].into_iter().flatten().reduce(f64::max);
        if both(low, high) {
            say(
                if s.warn_low.is_some() {
                    "warn_low"
                } else {
                    "crit_low"
                },
                "Every value would be a problem.",
            );
        }
        let levels = high.is_some() || low.is_some();
        if s.expect.len() > 500 {
            say("expect", "At most 500 characters.");
        } else if !s.expect.is_empty() && (levels || s.per_second) {
            say("expect", "Choose limits for a number or a text, not both.");
        } else if matches!(s.compare, Some(Compare::Matches | Compare::MatchesNot)) && pattern(&s).is_err() {
            say("expect", "This is not a regular expression.");
        }
        if s.means.chars().count() > 300 || s.means.chars().any(char::is_control) {
            say("means", "At most 300 characters, on one line.");
        } else if !s.means.is_empty() && s.expect.is_empty() {
            say("means", "Say which text it should be first.");
        }
        if errors.is_empty() { Ok(s) } else { Err(errors) }
    }

    fn limits(&self) -> Limits {
        let pair = |warning: Option<f64>, critical: Option<f64>| {
            (warning.is_some() || critical.is_some()).then_some(Pair {
                warning,
                critical,
                ok: None,
            })
        };
        Limits {
            high: pair(self.warn_high, self.crit_high),
            low: pair(self.warn_low, self.crit_low),
            ..Limits::default()
        }
    }

    /// Whether the text is as it should be.
    fn fits(&self, text: &str) -> bool {
        let same = |s: &str| {
            if self.any_case {
                s.to_lowercase()
            } else {
                s.to_owned()
            }
        };
        let (text_, want) = (same(text), same(&self.expect));
        match self.compare.unwrap_or_default() {
            Compare::Contains => text_.contains(&want),
            Compare::ContainsNot => !text_.contains(&want),
            Compare::Is => text_ == want,
            Compare::IsNot => text_ != want,
            Compare::Matches => pattern(self).is_ok_and(|r| r.is_match(text)),
            Compare::MatchesNot => pattern(self).is_ok_and(|r| !r.is_match(text)),
        }
    }

    fn wanted(&self) -> String {
        let how = match self.compare.unwrap_or_default() {
            Compare::Contains => "contain",
            Compare::ContainsNot => "not contain",
            Compare::Is => "be",
            Compare::IsNot => "not be",
            Compare::Matches => "match",
            Compare::MatchesNot => "not match",
        };
        format!("it should {how} \"{}\"", self.expect)
    }
}

/// What one of them came to.
#[derive(Debug, Clone, PartialEq)]
pub enum Got {
    /// Its number.
    Number(f64),
    /// Its text.
    Text(String),
    /// The device has nothing there.
    Nothing,
    /// A rate needs a second reading.
    NotYet,
}

/// Counters between polls, by the name of the check.
pub type Counters = HashMap<String, (String, Count, Instant)>;

/// Text as people see it; bytes that are no text as numbers.
fn text(v: &Read) -> String {
    let shown = match v {
        Read::Oid(o) => o.to_string(),
        Read::Ip(a) => a.to_string(),
        Read::Float(f) => f.to_string(),
        Read::Bytes(b) if b.iter().any(|c| *c < 0x20 && !matches!(c, 0 | 9 | 10 | 13)) => {
            b.iter().map(|x| format!("{x:02x}")).collect::<Vec<_>>().join(":")
        }
        v => v
            .int()
            .map(|n| n.to_string())
            .or_else(|| v.text())
            .or_else(|| v.counter().map(|n| n.to_string()))
            .unwrap_or_default(),
    };
    shown.chars().take(2_000).collect()
}

/// Reads the values of these checks. A name without a number at the end
/// means the only one there is: `sysDescr` is `sysDescr.0`.
pub async fn read(
    device: &mut Device,
    checks: &[(String, Settings)],
    counters: &mut Counters,
) -> Result<HashMap<String, Got>, SnmpError> {
    counters.retain(|name, _| checks.iter().any(|(n, _)| n == name));
    let ways = |s: &Settings| {
        let own = numbers(&s.oid).unwrap_or_default();
        let mut only = own.clone();
        only.push(0);
        let ends = own.last() == Some(&0);
        [own, only]
            .into_iter()
            .take(if ends { 1 } else { 2 })
            .filter(|o| o.len() <= 128)
    };
    let mut ask: Vec<Oid> = checks
        .iter()
        .flat_map(|(_, s)| ways(s))
        .map(|o| Oid::from_slice(&o))
        .collect();
    ask.sort_unstable();
    ask.dedup();
    if ask.is_empty() {
        return Ok(HashMap::new());
    }
    let all: BTreeMap<Oid, Read> = device.get(&ask).await?;
    let now = Instant::now();
    let mut out = HashMap::with_capacity(checks.len());
    for (name, s) in checks {
        let found = ways(s).find_map(|o| all.get(&Oid::from_slice(&o)));
        out.insert(
            name.clone(),
            match found {
                None => Got::Nothing,
                Some(v) => got(name, s, v, now, counters),
            },
        );
    }
    Ok(out)
}

fn got(name: &str, s: &Settings, v: &Read, now: Instant, counters: &mut Counters) -> Got {
    if !s.expect.is_empty() {
        return Got::Text(text(v));
    }
    let scale = s.scale.unwrap_or(1.0);
    if s.per_second {
        let Some(value) = v.counter() else {
            return Got::Text(text(v));
        };
        let count = Count {
            value,
            wide: !matches!(v, Read::Counter32(_)),
        };
        let before = counters.get(name).filter(|(oid, ..)| *oid == s.oid).cloned();
        if let Some((_, _, at)) = &before
            && now.duration_since(*at) < SHORTEST
        {
            return Got::NotYet;
        }
        counters.insert(name.to_owned(), (s.oid.clone(), count, now));
        let Some((_, last, at)) = before else {
            return Got::NotYet;
        };
        let passed = now.duration_since(at);
        return match moved(last, count, passed) {
            #[allow(clippy::cast_precision_loss)]
            Moved::On(d) | Moved::Around(d) => Got::Number(d as f64 / passed.as_secs_f64() * scale),
            Moved::Back => Got::NotYet,
        };
    }
    // Some devices write numbers as text.
    let number = v.number().or_else(|| v.text()?.parse().ok());
    match number.map(|n| n * scale).filter(|n| n.is_finite()) {
        Some(n) => Got::Number(n),
        None => Got::Text(text(v)),
    }
}

/// What it means, and what is kept as a graph. `None` when this poll cannot
/// say.
pub fn judge(
    s: &Settings,
    got: Option<&Got>,
    at: i64,
    mem: &mut Memory,
) -> Option<(ServiceState, String, Vec<Measured>)> {
    let plain = |state, text: String| Some((state, text, Vec::new()));
    match got {
        None | Some(Got::NotYet) => None,
        Some(Got::Nothing) => plain(
            ServiceState::Unknown,
            format!("The device has no value at {}.", s.oid),
        ),
        Some(Got::Text(t)) => {
            let shown: String = t.chars().take(SHOWN).collect();
            let shown = if shown.len() < t.len() {
                format!("{shown}…")
            } else {
                shown
            };
            if s.expect.is_empty() {
                let limits = s.limits();
                if s.per_second || limits.high.is_some() || limits.low.is_some() {
                    return plain(
                        ServiceState::Unknown,
                        format!("The device gives \"{shown}\", which is not a number."),
                    );
                }
                return plain(ServiceState::Ok, format!("\"{shown}\"."));
            }
            if s.fits(t) {
                plain(ServiceState::Ok, format!("\"{shown}\"."))
            } else {
                let gives = format!("The device gives \"{shown}\", but {}.", s.wanted());
                let means = s.means.trim().trim_end_matches('.');
                plain(
                    ServiceState::Critical,
                    if means.is_empty() {
                        gives
                    } else {
                        format!("{means}. {gives}")
                    },
                )
            }
        }
        Some(Got::Number(value)) => {
            let sample = Sample {
                at: Timestamp(at),
                value: *value,
                total: None,
            };
            let (state, text) = s.limits().thresholds(&s.unit).evaluate(sample, mem);
            let kept = Measured {
                metric: VALUE.to_owned(),
                instance: String::new(),
                kind: Kind::Gauge,
                unit: s.unit.clone(),
                value: Some(*value),
                text: None,
            };
            Some((state, format!("{text}."), vec![kept]))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn settings(more: &Value) -> Result<Settings, ParamErrors> {
        let mut all = json!({"part": "value", "oid": "1.3.6.1.4.1.9999.1.0"});
        for (k, v) in more.as_object().into_iter().flatten() {
            all[k] = v.clone();
        }
        Settings::parse(&all)
    }

    #[test]
    fn wrong_settings_are_said_at_the_field() {
        for (more, field) in [
            (json!({"oid": "sysUpTime.0"}), "oid"),
            (json!({"oid": "1.3"}), "oid"),
            (json!({"oid": "1.3.6.1.+4"}), "oid"),
            (json!({"oid": "1.3.6.1.6.3.18.1.1.1.2.1"}), "oid"),
            (json!({"warn_high": "x"}), "warn_high"),
            (json!({"warn_high": 90, "crit_high": 80}), "crit_high"),
            (json!({"warn_low": 5, "crit_low": 8}), "crit_low"),
            (json!({"warn_low": 50, "warn_high": 40}), "warn_low"),
            (json!({"scale": 0}), "scale"),
            (json!({"expect": "ok", "warn_high": 1}), "expect"),
            (json!({"expect": "(", "compare": "matches"}), "expect"),
            (json!({"color": "red"}), ""),
        ] {
            let e = settings(&more).expect_err("is refused");
            assert_eq!(e.keys().collect::<Vec<_>>(), [field], "{more}");
        }
        assert!(settings(&json!({"warn_high": 80, "crit_high": 90, "warn_low": 5})).is_ok());
        assert!(settings(&json!({"warn_low": 1, "warn_high": 3})).is_ok());
    }

    #[test]
    fn a_value_is_judged() {
        let say = |more: Value, v: Read| {
            let s = settings(&more).expect("settings");
            let got = got("x", &s, &v, Instant::now(), &mut Counters::new());
            judge(&s, Some(&got), 1_700_000_000, &mut Memory::default()).map(|(state, text, _)| (state, text))
        };
        let is = |state, text: &str| Some((state, text.to_owned()));
        let bytes = |t: &str| Read::Bytes(t.as_bytes().to_vec());
        assert_eq!(
            say(json!({"unit": "C", "scale": 0.1}), Read::Int(235)),
            is(ServiceState::Ok, "23.5 C.")
        );
        let (state, text) = say(json!({"warn_high": 20, "crit_high": 30}), Read::Gauge(30)).expect("says");
        assert_eq!(state, ServiceState::Critical, "{text}");
        assert_eq!(say(json!({}), bytes("42")), is(ServiceState::Ok, "42."));
        assert_eq!(say(json!({}), bytes("fine")), is(ServiceState::Ok, "\"fine\"."));
        assert_eq!(
            say(json!({"warn_high": 1}), bytes("fine")),
            is(
                ServiceState::Unknown,
                "The device gives \"fine\", which is not a number."
            )
        );
        let normal = json!({"expect": "normal", "any_case": true});
        assert_eq!(
            say(normal.clone(), bytes("Normal")),
            is(ServiceState::Ok, "\"Normal\".")
        );
        assert_eq!(
            say(normal, bytes("Failed")),
            is(
                ServiceState::Critical,
                "The device gives \"Failed\", but it should contain \"normal\"."
            )
        );
        assert_eq!(
            say(json!({"expect": "1", "compare": "is"}), Read::Int(1)),
            is(ServiceState::Ok, "\"1\".")
        );
        let not = json!({"expect": "^(2|3)$", "compare": "matches_not"});
        assert_eq!(say(not, Read::Int(2)).map(|s| s.0), Some(ServiceState::Critical));
        assert_eq!(
            say(json!({"per_second": true}), Read::Counter32(5)),
            None,
            "needs another"
        );
    }

    #[test]
    fn what_it_means_comes_first() {
        let s = settings(&json!({"expect": "0", "compare": "is", "means": "Line 2 is down. The firewall's own test of it fails."})).expect("is fine");
        let (_, says, _) =
            judge(&s, Some(&Got::Text("1".to_owned())), 0, &mut Memory::default()).expect("is fine");
        assert_eq!(
            says,
            "Line 2 is down. The firewall's own test of it fails. The device gives \"1\", but it should be \"0\"."
        );
        assert_eq!(
            crate::alerts::message::title_of("fw-01", "Line 2 works", "", &says),
            "fw-01: Line 2 is down"
        );
        assert!(
            settings(&json!({"means": "Line 2 is down"}))
                .expect_err("is refused")
                .contains_key("means")
        );
    }

    #[test]
    fn a_counter_becomes_a_rate() {
        let s = settings(&json!({"per_second": true, "scale": 8})).expect("settings");
        let (mut all, start) = (Counters::new(), Instant::now());
        let mut at = |after: u64, v: Read| got("x", &s, &v, start + Duration::from_secs(after), &mut all);
        assert_eq!(at(0, Read::Counter32(u32::MAX - 99)), Got::NotYet);
        assert_eq!(at(2, Read::Counter32(u32::MAX - 50)), Got::NotYet, "too soon");
        assert_eq!(at(10, Read::Counter32(900)), Got::Number(800.0), "it went around");
        assert_eq!(at(20, Read::Counter32(5)), Got::NotYet, "it began again");
    }
}
