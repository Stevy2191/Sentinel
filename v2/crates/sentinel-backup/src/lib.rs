//! Sentinel's backups, without the parts that need the server: the key they
//! are encrypted with ([`key`]), the file format ([`file`]), the folder they
//! are kept in and which of them to keep ([`shelf`]), and PostgreSQL's own
//! `pg_dump` and `pg_restore` ([`pg`]), the only programs Sentinel ever
//! starts. Developer notes: `v2/docs/dev/backups.md`.

pub mod file;
pub mod key;
pub mod pg;
pub mod shelf;

/// What went wrong with a backup, worded for an administrator. Messages never
/// hold a key, a password or a database address with one in it.
#[derive(Debug, thiserror::Error)]
pub enum BackupError {
    /// A file or folder.
    #[error("cannot {action} {path}: {source}")]
    Io {
        /// What we tried ("write", "read", ...).
        action: &'static str,
        /// The file or folder.
        path: String,
        /// The system's error.
        source: std::io::Error,
    },
    /// Not one of our files.
    #[error("this file is not a Sentinel backup")]
    NotABackup,
    /// Written by a newer Sentinel than this one.
    #[error("this backup was made by a newer Sentinel, in a format this version does not know")]
    TooNew,
    /// It does not decrypt.
    #[error("the backup does not open: it is damaged, or the backup key is not the one it was made with")]
    WrongKeyOrDamaged,
    /// Its end is missing.
    #[error("the backup is cut off: the end of the file is missing")]
    CutOff,
    /// The text is not a backup key.
    #[error("this is not a backup key: it has 56 letters and digits, in 14 groups of four; check for a typo")]
    BadKey,
    /// The system random number generator.
    #[error("the system random number generator failed: {0}")]
    Random(String),
    /// The database address.
    #[error("the database address cannot be used for a backup: {0}")]
    BadAddress(&'static str),
    /// A program is not there.
    #[error(
        "{0} is not installed; Sentinel's own image has it, elsewhere install the PostgreSQL client tools"
    )]
    NoProgram(&'static str),
    /// A program ran and failed.
    #[error("{program} failed: {why}")]
    Program {
        /// `pg_dump` or `pg_restore`.
        program: &'static str,
        /// The last lines it wrote, without its hints.
        why: String,
    },
    /// Took longer than allowed.
    #[error("{0} did not finish in time and was stopped")]
    TimedOut(&'static str),
}

impl BackupError {
    /// Wraps a system error with what was being done to which path.
    pub fn io(action: &'static str, path: &std::path::Path) -> impl FnOnce(std::io::Error) -> Self {
        let path = path.display().to_string();
        move |source| Self::Io { action, path, source }
    }
}
