//! What a configuration must have, or must not (G4).

use regex::{Regex, RegexBuilder};

use crate::Config;

/// Most lines of a rule.
pub const MOST_LINES: usize = 20;
/// Longest one.
const LONGEST: usize = 200;
/// Most lines told that must not be there.
const MOST_FOUND: usize = 20;

/// Why a rule cannot be. Messages are shown to people.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleError(pub String);

/// A rule, ready to use.
#[derive(Debug, Clone)]
pub struct Rule {
    must: bool,
    lines: Vec<(String, Regex)>,
}

/// A line that must not be there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    /// Its number.
    pub line: usize,
    /// Its text, with secrets hidden.
    pub text: String,
}

/// How a configuration did.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Outcome {
    /// It meets the rule.
    pub ok: bool,
    /// Lines that must not be there, at most 20.
    pub found: Vec<Found>,
    /// Lines that must be there and are not, as the rule has them.
    pub missing: Vec<String>,
}

impl Rule {
    /// `must`: all of these lines have to be there; otherwise none may.
    /// Without `regex`, `*` stands for anything and the rest is taken as it
    /// is. Spaces around a line and capitals do not matter.
    pub fn new(must: bool, lines: &[String], regex: bool) -> Result<Self, RuleError> {
        let lines: Vec<&str> = lines.iter().map(|l| l.trim()).filter(|l| !l.is_empty()).collect();
        if lines.is_empty() || lines.len() > MOST_LINES {
            return Err(RuleError(format!("Enter 1 to {MOST_LINES} lines.")));
        }
        let mut out = Vec::with_capacity(lines.len());
        for l in lines {
            if l.len() > LONGEST || l.chars().any(char::is_control) {
                return Err(RuleError(format!("A line has at most {LONGEST} characters.")));
            }
            let pattern = if regex {
                format!("(?:{l})")
            } else {
                format!("^{}$", glob(l))
            };
            let made = RegexBuilder::new(&pattern)
                .case_insensitive(true)
                .size_limit(1 << 20)
                .build()
                .map_err(|_| RuleError(format!("This is not a regular expression: {l}")))?;
            out.push((l.to_owned(), made));
        }
        Ok(Self { must, lines: out })
    }

    /// Checks a configuration.
    pub fn check(&self, config: &Config) -> Outcome {
        let mut out = Outcome::default();
        if self.must {
            out.missing = self
                .lines
                .iter()
                .filter(|(_, r)| !config.lines.iter().any(|l| r.is_match(l.raw.trim())))
                .map(|(text, _)| text.clone())
                .collect();
        } else {
            out.found = config
                .lines
                .iter()
                .enumerate()
                .filter(|(_, l)| self.lines.iter().any(|(_, r)| r.is_match(l.raw.trim())))
                .take(MOST_FOUND)
                .map(|(i, l)| Found {
                    line: i + 1,
                    text: l.shown.trim().to_owned(),
                })
                .collect();
        }
        out.ok = out.missing.is_empty() && out.found.is_empty();
        out
    }
}

fn glob(line: &str) -> String {
    line.split('*').map(regex::escape).collect::<Vec<_>>().join(".*")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Dialect;
    use sentinel_simdevice::ssh::configs::CISCO_IOS;

    fn check(must: bool, lines: &[&str], regex: bool) -> Outcome {
        let lines: Vec<String> = lines.iter().map(|l| (*l).to_owned()).collect();
        Rule::new(must, &lines, regex)
            .expect("a rule")
            .check(&Config::read(Dialect::Cisco, CISCO_IOS))
    }

    #[test]
    fn must_and_must_not() {
        assert!(check(true, &["ntp server *", "service password-encryption"], false).ok);
        let r = check(true, &["ntp server *", "logging host 10.20.9.9"], false);
        assert_eq!(r.missing, ["logging host 10.20.9.9"]);
        assert!(check(false, &["transport input *telnet*", "transport input all"], false).ok);
        let r = check(false, &["snmp-server community example*"], false);
        assert_eq!(r.found.len(), 1);
        assert!(!r.found[0].text.contains("example"), "{:?}", r.found);
        // The whole line, unless it is a regular expression.
        assert!(check(false, &["ip http"], false).ok);
        assert!(!check(false, &["^ip http "], true).ok);
        assert!(check(true, &["  IP SSH VERSION 2 "], false).ok);
    }

    #[test]
    fn bad_rules() {
        let new = |l: &str, regex| Rule::new(true, &[l.to_owned()], regex);
        assert!(new("(", true).is_err());
        assert!(new("(", false).is_ok());
        assert!(new(" ", false).is_err());
        assert!(new("(a{999}){999}", true).is_err());
        assert!(new(&"x".repeat(201), false).is_err());
    }
}
