//! Asks Active Directory who someone is, which groups they are in, and
//! whether a password is right.
//!
//! Over LDAPS only, with the server's certificate checked, and it never
//! writes. No database, no settings: the server decides what the answers
//! mean. Developer notes: `v2/docs/dev/active-directory.md`.

mod client;
mod entry;
mod tls;

pub use client::{Config, Connection, Directory, Lockout, PasswordAnswer};
pub use entry::{Entry, Kind, OutOfUse, Sid};
pub use tls::check_certificates;

/// What went wrong. The texts are shown to administrators.
#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub enum Error {
    /// Nothing answered, or not in time.
    #[error("{0}")]
    Unreachable(String),
    /// The certificate was not accepted.
    #[error("{0}")]
    Certificate(String),
    /// The account that looks people up was refused.
    #[error("The account to look people up with was refused: {0}")]
    Account(String),
    /// Something that is set makes no sense.
    #[error("{0}")]
    Config(String),
    /// The server answered something else than expected.
    #[error("{0}")]
    Answer(String),
    /// More people than Sentinel takes from one group.
    #[error("There are more than {0} people in it.")]
    TooMany(usize),
}
