//! Device profiles: what a kind of device is, how its facts are found, and
//! what of it can be watched. They are YAML files; a file can only say what
//! is read, never run anything. No I/O here.
//! Developer notes: `v2/docs/dev/device-profiles.md`.

pub mod format;
pub mod library;
pub mod vendors;

pub use format::{Check, Facts, Limits, Match, Oid, Profile, Read, Recommend, Source, State};
pub use library::{Library, Picked};

/// Why a profile cannot be used. The text is for people.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{profile}: {what}")]
pub struct ProfileError {
    /// The profile's id, or `file` before it is known.
    pub profile: String,
    /// What is wrong, and where.
    pub what: String,
}

impl ProfileError {
    fn new(profile: &str, what: impl Into<String>) -> Self {
        Self {
            profile: profile.to_owned(),
            what: what.into(),
        }
    }
}
