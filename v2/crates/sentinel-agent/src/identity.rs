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
/// The UUID of the machine that the key was made on; `COPIED` below it until
/// the agent of a copy is let in.
const MACHINE: &str = "agent.machine";
const COPIED: &str = "copied";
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
    /// The key was made because this machine is a copy, and nobody let it in yet.
    pub copied: bool,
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
            copied: false,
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
            copied: self.copied,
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

    /// Compares this machine with the one that the key was made on. Copied with
    /// the agent in it, it is another one: then it gets a key of its own, so
    /// that the original goes on. Returns whether it did. Without a UUID
    /// nobody can tell, and the server notices two that report.
    pub fn is_on(&mut self, uuid: Option<&str>) -> Result<bool, IdentityError> {
        let path = self.dir.join(MACHINE);
        let known = read(&path)?.map(|b| String::from_utf8_lossy(&b).into_owned());
        let mut lines = known.iter().flat_map(|t| t.lines());
        let before = lines.next();
        self.copied = lines.next() == Some(COPIED);
        let Some(uuid) = uuid else { return Ok(false) };
        match before {
            Some(before) if same_uuid(before, uuid) => return Ok(false),
            Some(_) => {
                // The key first: cut off between the two, it makes another one.
                self.renew()?;
                self.copied = true;
                write(&path, format!("{uuid}\n{COPIED}\n").as_bytes())?;
            }
            None => write(&path, format!("{uuid}\n").as_bytes())?,
        }
        Ok(before.is_some())
    }

    /// Someone let it in: it is no copy any more, but a server like others.
    pub fn settled(&mut self) {
        if !std::mem::take(&mut self.copied) {
            return;
        }
        let path = self.dir.join(MACHINE);
        let kept = read(&path).and_then(|text| {
            let text = String::from_utf8_lossy(text.as_deref().map_or(&[], |t| t)).into_owned();
            write(
                &path,
                format!("{}\n", text.lines().next().unwrap_or_default()).as_bytes(),
            )
        });
        if let Err(e) = kept {
            tracing::warn!("{e}");
        }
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

/// Systems and hypervisors do not agree on the order of the bytes in its first
/// half, and an update may change it.
fn same_uuid(a: &str, b: &str) -> bool {
    let plain = |t: &str| t.trim().to_ascii_lowercase().replace('-', "");
    let (a, b) = (plain(a), plain(b));
    let swapped = |t: &str| {
        let mut at = [3, 2, 1, 0, 5, 4, 7, 6].iter().map(|i| t.get(i * 2..i * 2 + 2));
        let first: Option<String> = at.by_ref().collect();
        Some(first? + t.get(16..)?)
    };
    a == b || swapped(&a).is_some_and(|a| a == b)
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

    #[test]
    fn a_copy_gets_its_own_key_and_the_original_keeps_its() -> Outcome {
        const HERE: &str = "4c4c4544-0051-3010-8052-b4c04f4b3132";
        const THERE: &str = "4c4c4544-0051-3010-8052-b4c04f4b3133";
        let dir = tempfile::tempdir()?;
        with_token(dir.path())?;
        let mut me = Identity::open(dir.path())?;
        let key = me.key.public();
        // Installed by an older version, it is where it always was.
        for uuid in [
            None,
            Some(HERE),
            Some(HERE),
            None,
            Some("44454C4C-5100-1030-8052-B4C04F4B3132\n"),
        ] {
            assert!(!me.is_on(uuid)?, "{uuid:?}");
        }
        assert_eq!((me.key.public(), me.copied), (key, false));

        assert!(me.is_on(Some(THERE))?);
        assert_ne!(me.key.public(), key);
        // Once, and it remembers what it is until it is let in.
        let mut again = Identity::open(dir.path())?;
        assert!(!again.is_on(Some(THERE))? && again.copied);
        assert_eq!(again.key.public(), me.key.public());
        again.settled();
        let mut again = Identity::open(dir.path())?;
        assert!(!again.is_on(Some(THERE))? && !again.copied);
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
