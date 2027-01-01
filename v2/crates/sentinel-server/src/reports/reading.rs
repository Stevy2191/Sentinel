//! Reads what a check said back into its value and its limit: "Black toner:
//! 9 %, WARN at 10 % or less." Problems keep the words of their time, so this
//! is the limit that went then, not the one that goes now. Pure.

use std::sync::LazyLock;

use regex::Regex;

/// A value with its unit, and as the check wrote it.
#[derive(Debug, Clone, PartialEq)]
pub struct Amount {
    /// In the unit that values are kept in (bytes, not GB).
    pub value: f64,
    /// That unit: `%`, `ms`, `bps`.
    pub unit: String,
    /// `9 %`, `1.2 GB`.
    pub shown: String,
}

/// What a check read.
#[derive(Debug, Clone, PartialEq)]
pub struct Reading {
    /// The value.
    pub is: Amount,
    /// The limit it was over or under.
    pub limit: Option<Amount>,
    /// It is a problem when the value is lower, not higher.
    pub below: bool,
}

const LEVELS: &str = r"(-?\d+(?:\.\d+)?)( ?[^\s\d,.()]+)?(?: [a-z ]{1,20})?, (?:WARN|CRIT) at (-?\d+(?:\.\d+)?)( ?[^\s\d,.()]+)?( or less)?";
const IN_BRACKETS: &str = r"(-?\d+(?:\.\d+)?)( ?(?:ms|%|days?))[^()]*(?:\([^()]*\)[^()]*)*\(limit (-?\d+(?:\.\d+)?)( ?(?:ms|%|days?))\)";
const ALONE: &str = r"^(?:.*: )?(-?\d+(?:\.\d+)?)( ?[^\s\d,.()]+)?(?: used| left)?\.?$";

static LIMITED: LazyLock<Option<[Regex; 2]>> =
    LazyLock::new(|| Some([Regex::new(LEVELS).ok()?, Regex::new(IN_BRACKETS).ok()?]));
static PLAIN: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(ALONE).ok());

fn amount(number: &str, unit: &str) -> Option<Amount> {
    let value: f64 = number.parse().ok()?;
    let (times, kept) = match unit.trim() {
        "b/s" => (1.0, "bps"),
        "kb/s" => (1e3, "bps"),
        "Mb/s" => (1e6, "bps"),
        "Gb/s" => (1e9, "bps"),
        "Tb/s" => (1e12, "bps"),
        "B" => (1.0, "B"),
        "kB" => (1e3, "B"),
        "MB" => (1e6, "B"),
        "GB" => (1e9, "B"),
        "TB" => (1e12, "B"),
        "day" => (1.0, "days"),
        u => (1.0, u),
    };
    Some(Amount {
        value: value * times,
        unit: kept.to_owned(),
        // It never breaks between the two.
        shown: format!("{number}{unit}").trim().replace(' ', "\u{a0}"),
    })
}

/// What a check said, without the word for its state.
pub fn said(output: &str) -> &str {
    let text = output.trim();
    ["CRITICAL: ", "WARNING: ", "UNKNOWN: ", "OK: "]
        .iter()
        .find_map(|w| text.strip_prefix(w))
        .unwrap_or(text)
}

/// The value in what a check said, if it is there to read.
pub fn read(output: &str) -> Option<Reading> {
    let text = said(output);
    for (n, re) in LIMITED.as_ref()?.iter().enumerate() {
        let Some(c) = re.captures(text) else { continue };
        let group = |i: usize| c.get(i).map_or("", |m| m.as_str());
        // "WARN at 10 or less": that is no unit.
        let (unit, bare) = match group(4) {
            " or" => ("", true),
            u => (u, false),
        };
        let is = amount(group(1), group(2))?;
        let limit = amount(group(3), unit)?;
        let below = bare || (n == 0 && c.get(5).is_some()) || is.unit == "days";
        return Some(Reading {
            is,
            limit: Some(limit),
            below,
        });
    }
    let c = PLAIN.as_ref()?.captures(text)?;
    Some(Reading {
        is: amount(c.get(1)?.as_str(), c.get(2).map_or("", |m| m.as_str()))?,
        limit: None,
        below: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn short(text: &str) -> Option<(String, String, bool)> {
        let r = read(text)?;
        let plain = |a: Amount| a.shown.replace('\u{a0}', " ");
        Some((plain(r.is), r.limit.map(plain).unwrap_or_default(), r.below))
    }

    #[test]
    fn reads_values_and_limits_out_of_what_checks_say() {
        for (text, is, limit, below) in [
            ("Black toner: 9 %, WARN at 10 % or less.", "9 %", "10 %", true),
            (
                "/config: 96 %, CRIT at 95 %, full in about 2 days at the pace of the last days.",
                "96 %",
                "95 %",
                false,
            ),
            ("Volume 2: 94 % used, CRIT at 90 %", "94 %", "90 %", false),
            ("12 jobs, WARN at 10 or less", "12 jobs", "10", true),
            ("1.2 GB, WARN at 900 MB", "1.2 GB", "900 MB", false),
            (
                "WARNING: Round trip 150 ms (limit 100 ms). 5 of 5 answered.",
                "150 ms",
                "100 ms",
                false,
            ),
            (
                "WARNING: 15% lost (limit 10%). Typically 3 ms",
                "15%",
                "10%",
                false,
            ),
            (
                "WARNING: HTTP 200 in 120 ms (7 B) (limit 100 ms).",
                "120 ms",
                "100 ms",
                false,
            ),
            (
                "WARNING: Certificate for www.example.org expires in 12 days (2027-03-18), issued by R11, TLS 1.3 (limit 30 days).",
                "12 days",
                "30 days",
                true,
            ),
            ("Black toner: 100 %.", "100 %", "", false),
        ] {
            assert_eq!(
                short(text),
                Some((is.to_owned(), limit.to_owned(), below)),
                "{text}"
            );
        }
        for text in [
            "",
            "The port is down.",
            "CRITICAL: Port 25 refused.",
            "HTTP 503, but the expected status is 200.",
            "On battery, 40 % charged, 12 min left.",
        ] {
            assert_eq!(short(text), None, "{text}");
        }
        assert_eq!(read("1.2 GB, WARN at 900 MB").map(|r| r.is.value), Some(1.2e9));
    }
}
