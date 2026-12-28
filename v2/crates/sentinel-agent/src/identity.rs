//! Who the agent is: its key, the server it believes, and the number that goes
//! up with every message. The private key never leaves this host.

use std::io;
use std::path::{Path, PathBuf};

use sentinel_core::agent::frame::{KeyPair, PublicKey, Stamp};
use sentinel_core::agent::token::InstallToken;
use zeroize::Zeroizing;

use crate::{clock, files};

const KEY: &str = "agent.key";
const SERVER: &str = "server.key";
/// The installer writes the token here. It is gone once the agent is trusted or turned away.
pub const TOKEN: &str = "install-token";

#[derive(Debug, thiserror::Error)]
pub enum IdentityError {
    #[error("{0}: {1}")]
    File(PathBuf, io::Error),
    #[error("{0} is damaged. Remove it and install the agent again.")]
    Damaged(PathBuf),
    #[error("There is no install token in {0}. Make one in Sentinel and install the agent with it.")]
    NoToken(PathBuf),
    #[error("The install token in {0} is not complete. Copy it from Sentinel again.")]
    NotAToken(PathBuf),
    #[error("The system gave no random numbers: {0}")]
    Random(#[from] getrandom::Error),
}

#[derive(Debug)]
pub struct Identity {
    dir: PathBuf,
    pub key: KeyPair,
    /// Only what this one signs is believed.
    pub server: PublicKey,
    /// Until the agent is trusted.
    pub token: Option<Zeroizing<String>>,
    run: u64,
    number: u64,
}

impl Identity {
    /// Reads who the agent is; makes its key at the first start.
    pub fn open(dir: &Path) -> Result<Self, IdentityError> {
        let token = read(&dir.join(TOKEN))?
            .map(|bytes| String::from_utf8(bytes.to_vec()).map(Zeroizing::new))
            .transpose()
            .map_err(|_| IdentityError::NotAToken(dir.join(TOKEN)))?;
        let server = match &token {
            // A new token may be of another server.
            Some(text) => {
                let token: InstallToken = text
                    .parse()
                    .map_err(|_| IdentityError::NotAToken(dir.join(TOKEN)))?;
                write(&dir.join(SERVER), &token.server.0)?;
                token.server
            }
            None => PublicKey(*key_in(&dir.join(SERVER))?.ok_or_else(|| IdentityError::NoToken(dir.into()))?),
        };
        let key = match key_in(&dir.join(KEY))? {
            Some(secret) => KeyPair::from_secret(&secret),
            None => new_key(dir)?,
        };
        let mut run = [0; 8];
        getrandom::fill(&mut run)?;
        Ok(Self {
            dir: dir.into(),
            key,
            server,
            token,
            run: u64::from_le_bytes(run),
            number: 0,
        })
    }

    /// The same agent for a second thread. The server counts the numbers of
    /// waiting requests apart, so the two do not have to agree.
    pub fn twin(&self) -> Self {
        Self {
            dir: self.dir.clone(),
            key: KeyPair::from_secret(&self.key.secret()),
            server: self.server,
            token: None,
            run: self.run,
            number: 0,
        }
    }

    /// The next message's number: the clock in milliseconds, so that nothing
    /// has to be remembered, or one more than the last.
    pub fn stamp(&mut self) -> Stamp {
        let now = clock::now();
        self.number = now.cast_unsigned().max(self.number.saturating_add(1));
        Stamp {
            run: self.run,
            number: self.number,
            time: now,
        }
    }

    /// The server has seen a higher number: this host's clock went back.
    pub fn above(&mut self, last: u64) {
        self.number = self.number.max(last);
    }

    /// Makes another key; the server asked for it.
    pub fn renew(&mut self) -> Result<(), IdentityError> {
        self.key = new_key(&self.dir)?;
        Ok(())
    }

    /// The token has done its work: the agent is trusted, or was turned away.
    pub fn forget_token(&mut self) {
        if self.token.take().is_some()
            && let Err(e) = std::fs::remove_file(self.dir.join(TOKEN))
        {
            tracing::warn!(error = %e, "the install token could not be removed; please delete {TOKEN}");
        }
    }
}

/// Whether the agent in this folder was installed for some server.
pub fn knows_a_server(dir: &Path) -> bool {
    dir.join(SERVER).exists() || dir.join(TOKEN).exists()
}

fn new_key(dir: &Path) -> Result<KeyPair, IdentityError> {
    let key = KeyPair::generate()?;
    write(&dir.join(KEY), key.secret().as_slice())?;
    Ok(key)
}

fn key_in(path: &Path) -> Result<Option<Zeroizing<[u8; 32]>>, IdentityError> {
    let Some(bytes) = read(path)? else {
        return Ok(None);
    };
    let key = bytes.as_slice().try_into();
    key.map(|key| Some(Zeroizing::new(key)))
        .map_err(|_| IdentityError::Damaged(path.into()))
}

fn read(path: &Path) -> Result<Option<Zeroizing<Vec<u8>>>, IdentityError> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(Some(Zeroizing::new(bytes))),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(IdentityError::File(path.into(), e)),
    }
}

fn write(path: &Path, bytes: &[u8]) -> Result<(), IdentityError> {
    files::write_private(path, bytes).map_err(|e| IdentityError::File(path.into(), e))
}

#[cfg(test)]
mod tests {
    use super::*;

    type Outcome = Result<(), Box<dyn std::error::Error>>;

    fn with_token(dir: &Path) -> Result<PublicKey, Box<dyn std::error::Error>> {
        let server = KeyPair::generate()?.public();
        std::fs::write(dir.join(TOKEN), &*InstallToken::generate(server)?.text())?;
        Ok(server)
    }

    #[test]
    fn the_key_stays_and_the_token_goes() -> Outcome {
        let dir = tempfile::tempdir()?;
        assert!(matches!(
            Identity::open(dir.path()),
            Err(IdentityError::NoToken(_))
        ));
        let server = with_token(dir.path())?;
        let mut first = Identity::open(dir.path())?;
        assert_eq!(first.server, server);
        first.forget_token();
        assert!(!dir.path().join(TOKEN).exists());

        let mut again = Identity::open(dir.path())?;
        assert_eq!((again.key.public(), again.server), (first.key.public(), server));
        assert!(again.token.is_none() && again.run != first.run);
        again.renew()?;
        assert_ne!(again.key.public(), first.key.public());
        assert_eq!(Identity::open(dir.path())?.key.public(), again.key.public());

        // Installed again, for another server.
        let other = with_token(dir.path())?;
        assert_eq!(Identity::open(dir.path())?.server, other);
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn nobody_else_can_read_the_key() -> Outcome {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir()?;
        with_token(dir.path())?;
        std::fs::write(dir.path().join("agent.new"), "left over")?;
        Identity::open(dir.path())?;
        let mode = std::fs::metadata(dir.path().join(KEY))?.permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        Ok(())
    }

    #[test]
    fn a_damaged_key_is_not_replaced_in_silence() -> Outcome {
        let dir = tempfile::tempdir()?;
        with_token(dir.path())?;
        std::fs::write(dir.path().join(KEY), "short")?;
        assert!(matches!(
            Identity::open(dir.path()),
            Err(IdentityError::Damaged(_))
        ));
        Ok(())
    }

    #[test]
    fn numbers_only_go_up() -> Outcome {
        let dir = tempfile::tempdir()?;
        with_token(dir.path())?;
        let mut me = Identity::open(dir.path())?;
        let first = me.stamp().number;
        assert!(me.stamp().number > first);
        // The clock was years ahead once.
        me.above(first * 2);
        assert_eq!(me.stamp().number, first * 2 + 1);
        Ok(())
    }
}
