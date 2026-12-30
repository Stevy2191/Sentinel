//! Files and folders on the host of an agent that a person wants checked
//! (phase 5, D12): only names, sizes and times, never what is in a file.

use serde::{Deserialize, Serialize};

use super::messages::{MAX_NAME, Unfit};

/// Paths that one agent looks at.
pub const MAX_PATHS: usize = 50;

/// Whether an agent may be asked to look there: a whole path on the host
/// itself, with `*` and `?` only in its last part.
pub fn check_path(path: &str) -> Result<(), Unfit> {
    if path.chars().count() > MAX_NAME {
        return Err(Unfit("Use a path of at most 256 characters"));
    }
    if path.chars().any(char::is_control) {
        return Err(Unfit("The path has characters that nobody can see"));
    }
    let mut start = path.chars();
    let start = (start.next(), start.next(), start.next());
    let windows = matches!(start, (Some(drive), Some(':'), Some('\\' | '/')) if drive.is_ascii_alphabetic());
    // Two at the start are another server. Windows would sign in there, and
    // tell that server who the agent is.
    let linux = matches!(start, (Some('/'), next, _) if next != Some('/'));
    if !windows && !linux {
        return Err(Unfit(
            "Enter the whole path on this server, such as /srv/backup or D:\\Backup",
        ));
    }
    let parts = parts(path);
    if parts.contains(&"..") {
        return Err(Unfit("Leave out the .. in the path"));
    }
    if parts.iter().rev().skip(1).any(|p| p.contains(['*', '?'])) {
        return Err(Unfit("Use * and ? only in the last part of the path"));
    }
    // `C:\notes.txt:more` would be something else than a file.
    if windows && path.chars().skip(2).any(|c| c == ':') {
        return Err(Unfit("Use a colon only after the drive's letter"));
    }
    Ok(())
}

/// The parts between the separators. On Linux a name may have a `\` in it.
fn parts(path: &str) -> Vec<&str> {
    if path.starts_with('/') {
        path.split('/').collect()
    } else {
        path.split(['/', '\\']).collect()
    }
}

/// What an agent found in one place.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Found {
    pub state: State,
    /// How many files, also in the folders inside.
    #[serde(default)]
    pub files: u64,
    /// All of them together.
    #[serde(default)]
    pub bytes: u64,
    #[serde(default)]
    pub newest: Option<Newest>,
    /// There are more: too many to count, or in folders that the agent may
    /// not open.
    #[serde(default)]
    pub more: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    There,
    Missing,
    /// The agent's account may not look there.
    NoAccess,
    /// The disk gave no answer.
    #[serde(other)]
    NoAnswer,
}

impl State {
    /// As the value `file_state` says it.
    pub fn word(self) -> &'static str {
        match self {
            Self::There => "there",
            Self::Missing => "not there",
            Self::NoAccess => "no access",
            Self::NoAnswer => "no answer",
        }
    }
}

/// The file that was changed last.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Newest {
    pub name: String,
    /// Seconds since then.
    pub age: u64,
    pub bytes: u64,
}

impl Found {
    /// Where nothing was found.
    pub fn nothing(state: State) -> Self {
        Self {
            state,
            files: 0,
            bytes: 0,
            newest: None,
            more: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_whole_paths_on_the_host_itself() {
        for good in [
            "/",
            "/srv/backup",
            "/srv/backup/*.dump",
            "/srv/a?b",
            "/srv/a..b/c:d",
            "C:\\",
            "D:\\Backup\\*.bak",
            "d:/Backup",
        ] {
            assert_eq!(check_path(good), Ok(()), "{good}");
        }
        for bad in [
            "",
            "backup",
            "~/backup",
            "//server/share",
            "\\\\server\\share\\x",
            "\\\\?\\C:\\x",
            "C:",
            "C:backup",
            "/srv/../etc",
            "C:\\a\\..\\b",
            "/srv/*/x",
            "/srv/x\n",
            "C:\\notes.txt:more",
        ] {
            assert!(check_path(bad).is_err(), "{bad}");
        }
        assert!(check_path(&format!("/{}", "a".repeat(256))).is_err());
    }
}
