//! Copies of backups somewhere else: on a Windows share or a NAS (SMB 2 and
//! 3), or in S3 storage. It knows nothing about backups but their names; the
//! files are encrypted before they get here. Developer notes:
//! `v2/docs/dev/backups.md`.

use std::path::Path;

mod s3;
mod smb;

pub use reqwest::Client;
pub use s3::S3;
pub use smb::Smb;

/// Where the copies go.
#[derive(Debug, Clone)]
pub enum Place {
    /// A share.
    Smb(Smb),
    /// A bucket.
    S3(S3),
}

/// Why something did not work, for the administrator. Holds no secrets.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct OffsiteError(String);

impl OffsiteError {
    /// With these words.
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

impl From<std::io::Error> for OffsiteError {
    fn from(e: std::io::Error) -> Self {
        Self(format!("reading the backup failed: {e}"))
    }
}

/// A file over there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Copy {
    /// Its name, without the folder.
    pub name: String,
    /// Bytes.
    pub bytes: u64,
}

impl Place {
    /// What it is, in a few words: `\\nas\backups\sentinel`.
    pub fn describe(&self) -> String {
        match self {
            Self::Smb(p) => p.describe(),
            Self::S3(p) => p.describe(),
        }
    }

    /// The files in the folder. A folder that is not there yet is empty.
    pub async fn list(&self) -> Result<Vec<Copy>, OffsiteError> {
        match self {
            Self::Smb(p) => p.list().await,
            Self::S3(p) => p.list().await,
        }
    }

    /// Puts a file there. It has its name only once all of it is there.
    pub async fn put(&self, name: &str, file: &Path) -> Result<(), OffsiteError> {
        match self {
            Self::Smb(p) => p.put(name, file).await,
            Self::S3(p) => p.put(name, file).await,
        }
    }

    /// Removes a file.
    pub async fn remove(&self, name: &str) -> Result<(), OffsiteError> {
        match self {
            Self::Smb(p) => p.remove(name).await,
            Self::S3(p) => p.remove(name).await,
        }
    }
}

/// A folder as people write it, with one `/` between its parts.
fn folder(text: &str) -> String {
    let parts: Vec<&str> = text
        .split(['/', '\\'])
        .map(str::trim)
        .filter(|p| !p.is_empty() && *p != "." && *p != "..")
        .collect();
    parts.join("/")
}

#[cfg(test)]
mod tests {
    use super::folder;

    #[test]
    fn folders_however_they_are_written() {
        assert_eq!(folder(r"\sentinel\ backups \"), "sentinel/backups");
        assert_eq!(folder("a//b/../c/"), "a/b/c");
        assert_eq!(folder(" "), "");
    }
}
