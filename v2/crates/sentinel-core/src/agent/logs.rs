//! Log files on the host of an agent that a person wants searched (phase 5,
//! D10). The agent reads only in folders that somebody allowed on the host
//! itself (`sentinel-agent logs allow`); the server cannot change that.

use serde::{Deserialize, Serialize};

use super::files::check_path;
use super::messages::Unfit;

/// Log files that one agent searches, and texts of one kind for each.
pub const MAX_LOGS: usize = 20;
pub const MAX_TEXTS: usize = 20;
const MAX_LENGTH: usize = 200;

/// Where to search, and what for. A line with one of the texts counts, whether
/// it is written large or small; `*` in a text is anything.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Log {
    /// As [`check_path`] wants it. The agent answers by it.
    pub path: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warning: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub critical: Vec<String>,
    /// Lines with one of these never count.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ignore: Vec<String>,
}

impl Log {
    /// Whether an agent may be asked for it.
    pub fn check(&self) -> Result<(), Unfit> {
        check_path(&self.path)?;
        if self.warning.is_empty() && self.critical.is_empty() {
            return Err(Unfit("Say what to look for"));
        }
        for texts in [&self.warning, &self.critical, &self.ignore] {
            check_texts(texts)?;
        }
        Ok(())
    }
}

/// Whether these can be searched for.
pub fn check_texts(texts: &[String]) -> Result<(), Unfit> {
    if texts.len() > MAX_TEXTS {
        return Err(Unfit("Use at most 20 lines"));
    }
    for text in texts {
        if text.chars().count() > MAX_LENGTH {
            return Err(Unfit("Use at most 200 characters in one line"));
        }
        if text.chars().any(char::is_control) {
            return Err(Unfit("There are characters that nobody can see"));
        }
        if text.chars().all(|c| c == '*' || c.is_whitespace()) {
            return Err(Unfit("Enter a part of the text too: * alone is every line"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_can_be_searched_for() {
        let log = |path: &str, warning: &[&str]| Log {
            path: path.to_owned(),
            warning: warning.iter().map(|t| (*t).to_owned()).collect(),
            critical: Vec::new(),
            ignore: Vec::new(),
        };
        assert_eq!(log("/var/log/app.log", &["error", "time*out"]).check(), Ok(()));
        let long = "a".repeat(201);
        for bad in [
            log("app.log", &["error"]),
            log("/var/log/app.log", &[]),
            log("/var/log/app.log", &["*"]),
            log("/var/log/app.log", &["error", ""]),
            log("/var/log/app.log", &["a\tb"]),
            log("/var/log/app.log", &[&long]),
            log("/var/log/app.log", &["x"; 21]),
        ] {
            assert!(bad.check().is_err(), "{bad:?}");
        }
    }
}
