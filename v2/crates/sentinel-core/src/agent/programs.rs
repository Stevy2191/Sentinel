//! Programs on the host of an agent that a person wants checked (phase 5,
//! D9): only their names and what they use, never their command lines, which
//! may have passwords in them.

use serde::{Deserialize, Serialize};

use super::messages::Unfit;

/// Names that one agent counts.
pub const MAX_WATCHED: usize = 50;
/// Names in the list of what runs now.
pub const MAX_LISTED: usize = 500;
const MAX_LENGTH: usize = 100;

/// Whether an agent may be asked to count these: the name of a program, with
/// `*` and `?` for any characters.
pub fn check_name(name: &str) -> Result<(), Unfit> {
    if name.is_empty() || name.trim() != name {
        return Err(Unfit(
            "Enter the name of a program, such as nginx or sqlservr.exe",
        ));
    }
    if name.chars().count() > MAX_LENGTH {
        return Err(Unfit("Use a name of at most 100 characters"));
    }
    if name.chars().any(char::is_control) {
        return Err(Unfit("The name has characters that nobody can see"));
    }
    if name.contains('\\') || name.starts_with('/') {
        return Err(Unfit("Enter only the program's name, without its folder"));
    }
    if name.chars().all(|c| matches!(c, '*' | '?')) {
        return Err(Unfit("Enter a part of the name too: * alone is every program"));
    }
    Ok(())
}

/// A program that runs, perhaps more than once.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Running {
    pub name: String,
    pub count: u64,
    /// Bytes, of all of them together.
    pub memory: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_only_a_name() {
        for good in ["nginx", "sqlservr.exe", "php-fpm*", "kworker/0:1", "My App"] {
            assert_eq!(check_name(good), Ok(()), "{good}");
        }
        for bad in [
            "",
            " nginx",
            "/usr/sbin/nginx",
            "C:\\app.exe",
            "*",
            "a\nb",
            &"a".repeat(101),
        ] {
            assert!(check_name(bad).is_err(), "{bad}");
        }
    }
}
