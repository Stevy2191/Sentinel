//! The install token: one text that a person copies to an installer. It holds
//! a secret, which lets the agent in, and the server's public key, so that the
//! agent knows from its first message on whom to believe.

use std::fmt;
use std::str::FromStr;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use zeroize::Zeroizing;

use super::frame::PublicKey;

/// Every install token starts with this, so that secret scanners can spot one.
pub const PREFIX: &str = "snta_";
const SECRET: usize = 32;

/// This is not an install token, or a part of it is missing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("this is not an install token; copy it again, all of it")]
pub struct NotAToken;

/// What an install token says.
#[derive(Clone, PartialEq, Eq)]
pub struct InstallToken {
    secret: Zeroizing<[u8; SECRET]>,
    /// The server that made it.
    pub server: PublicKey,
}

impl InstallToken {
    /// A new one, from the system's random numbers.
    pub fn generate(server: PublicKey) -> Result<Self, getrandom::Error> {
        let mut secret = Zeroizing::new([0; SECRET]);
        getrandom::fill(secret.as_mut())?;
        Ok(Self { secret, server })
    }

    /// The text to copy.
    pub fn text(&self) -> Zeroizing<String> {
        let bytes = Zeroizing::new([self.secret.as_slice(), &self.server.0].concat());
        Zeroizing::new(format!("{PREFIX}{}", URL_SAFE_NO_PAD.encode(&*bytes)))
    }
}

/// Never the secret.
impl fmt::Debug for InstallToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "InstallToken(for {})", self.server)
    }
}

impl FromStr for InstallToken {
    type Err = NotAToken;

    fn from_str(text: &str) -> Result<Self, NotAToken> {
        let text = text.trim().strip_prefix(PREFIX).ok_or(NotAToken)?;
        let bytes = Zeroizing::new(URL_SAFE_NO_PAD.decode(text).map_err(|_| NotAToken)?);
        let (secret, server) = bytes.split_first_chunk::<SECRET>().ok_or(NotAToken)?;
        Ok(Self {
            secret: Zeroizing::new(*secret),
            server: PublicKey(server.try_into().map_err(|_| NotAToken)?),
        })
    }
}
