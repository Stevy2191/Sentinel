//! A Windows share, or one of a NAS or Samba.

use std::fmt;
use std::path::Path;
use std::time::Duration;

use smb2::{ClientConfig, ErrorKind, SmbClient, Tree};
use tokio::io::AsyncReadExt;

use crate::{Copy, OffsiteError, folder};

/// A folder on a share, and who signs in there.
#[derive(Clone)]
pub struct Smb {
    server: String,
    share: String,
    folder: String,
    domain: String,
    user: String,
    password: String,
}

impl fmt::Debug for Smb {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Smb({})", self.describe())
    }
}

impl Smb {
    /// `path` as Windows writes it: `\\server\share\folder` (or with `/`).
    /// `user` may hold its domain: `EXAMPLE\backup`.
    pub fn new(path: &str, user: &str, password: &str) -> Result<Self, OffsiteError> {
        let whole = folder(path);
        let mut parts = whole.splitn(3, '/');
        let (server, share) = (parts.next().unwrap_or_default(), parts.next().unwrap_or_default());
        if server.is_empty() || share.is_empty() {
            return Err(OffsiteError::new(
                r"the share is written like \\server\share\folder",
            ));
        }
        let (domain, user) = user.split_once('\\').unwrap_or(("", user));
        if user.trim().is_empty() {
            return Err(OffsiteError::new("the share needs a user name"));
        }
        Ok(Self {
            server: server.to_owned(),
            share: share.to_owned(),
            folder: parts.next().unwrap_or_default().to_owned(),
            domain: domain.trim().to_owned(),
            user: user.trim().to_owned(),
            password: password.to_owned(),
        })
    }

    pub(crate) fn describe(&self) -> String {
        let mut out = format!(r"\\{}\{}", self.server, self.share);
        if !self.folder.is_empty() {
            out.push('\\');
            out.push_str(&self.folder.replace('/', r"\"));
        }
        out
    }

    fn at(&self, name: &str) -> String {
        if self.folder.is_empty() {
            name.to_owned()
        } else {
            format!("{}/{name}", self.folder)
        }
    }

    async fn open(&self) -> Result<(SmbClient, Tree), OffsiteError> {
        // `server`, `server:port` or `[address]:port`.
        let port = self
            .server
            .rsplit_once(':')
            .is_some_and(|(_, p)| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()));
        let config = ClientConfig {
            addr: if port {
                self.server.clone()
            } else {
                format!("{}:445", self.server)
            },
            timeout: Duration::from_secs(10),
            username: self.user.clone(),
            password: self.password.clone(),
            domain: self.domain.clone(),
            // The files are encrypted: nothing in them gets smaller.
            compression: false,
            ..ClientConfig::default()
        };
        let mut client = SmbClient::connect(config).await.map_err(|e| self.error(&e))?;
        let tree = client
            .connect_share(&self.share)
            .await
            .map_err(|e| self.error(&e))?;
        Ok((client, tree))
    }

    fn error(&self, e: &smb2::Error) -> OffsiteError {
        let at = self.describe();
        OffsiteError::new(match e.kind() {
            ErrorKind::AuthRequired | ErrorKind::GuestSessionRefused => {
                format!("{at} does not accept the user name or password")
            }
            ErrorKind::AccessDenied => format!("{at}: {} may not do that there", self.user),
            ErrorKind::NotFound => format!("{at} is not there"),
            ErrorKind::DiskFull => format!("{at} is full"),
            ErrorKind::HostLookupFailed => format!("there is no server named {}", self.server),
            _ => format!("{at}: {e}"),
        })
    }

    pub(crate) async fn list(&self) -> Result<Vec<Copy>, OffsiteError> {
        let (mut client, mut tree) = self.open().await?;
        let found = match client.list_directory(&mut tree, &self.folder).await {
            Ok(found) => found,
            Err(e) if e.kind() == ErrorKind::NotFound && !self.folder.is_empty() => Vec::new(),
            Err(e) => return Err(self.error(&e)),
        };
        Ok(found
            .into_iter()
            .filter(|f| !f.is_directory)
            .map(|f| Copy {
                name: f.name,
                bytes: f.size,
            })
            .collect())
    }

    pub(crate) async fn put(&self, name: &str, file: &Path) -> Result<(), OffsiteError> {
        let mut from = tokio::fs::File::open(file).await?;
        let (mut client, tree) = self.open().await?;
        let mut path = String::new();
        for part in self.folder.split('/').filter(|p| !p.is_empty()) {
            if !path.is_empty() {
                path.push('/');
            }
            path.push_str(part);
            match client.create_directory(&tree, &path).await {
                Ok(()) => {}
                // One that somebody else made may say either.
                Err(e) if matches!(e.kind(), ErrorKind::AlreadyExists | ErrorKind::AccessDenied) => {}
                Err(e) => return Err(self.error(&e)),
            }
        }
        let (part, whole) = (self.at(&format!("{name}.part")), self.at(name));
        let written = async {
            let mut to = client
                .create_file_writer(&tree, &part)
                .await
                .map_err(|e| self.error(&e))?;
            let mut buffer = vec![0; 1024 * 1024];
            loop {
                let n = from.read(&mut buffer).await?;
                if n == 0 {
                    break;
                }
                to.write_chunk(&buffer[..n]).await.map_err(|e| self.error(&e))?;
            }
            to.finish().await.map_err(|e| self.error(&e))?;
            Ok::<_, OffsiteError>(())
        }
        .await;
        let done = match written {
            Ok(()) => client
                .rename_with(
                    &tree,
                    &part,
                    &whole,
                    smb2::RenameOptions::new().replace_if_exists(true),
                )
                .await
                .map_err(|e| self.error(&e)),
            Err(e) => Err(e),
        };
        if done.is_err() {
            // Best effort: the next try writes over it.
            let _ = client.delete_file(&tree, &part).await;
        }
        done
    }

    pub(crate) async fn remove(&self, name: &str) -> Result<(), OffsiteError> {
        let (mut client, tree) = self.open().await?;
        match client.delete_file(&tree, &self.at(name)).await {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
            Err(e) => Err(self.error(&e)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn how_a_share_is_written() -> Result<(), OffsiteError> {
        for path in [r"\\nas\backups\sentinel\hq", "//nas/backups/sentinel/hq/"] {
            let s = Smb::new(path, r"EXAMPLE\backup", "secret")?;
            assert_eq!(s.describe(), r"\\nas\backups\sentinel\hq");
            assert_eq!((s.domain.as_str(), s.user.as_str()), ("EXAMPLE", "backup"));
            assert_eq!(s.at("x"), "sentinel/hq/x");
            assert!(!format!("{s:?}").contains("secret"));
        }
        assert_eq!(Smb::new(r"\\nas\backups", "backup", "")?.at("x"), "x");
        assert!(Smb::new(r"\\nas", "backup", "").is_err());
        assert!(Smb::new(r"\\nas\backups", "", "").is_err());
        Ok(())
    }
}
