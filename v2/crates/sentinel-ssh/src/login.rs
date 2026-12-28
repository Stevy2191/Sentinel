use russh::keys::ssh_key::HashAlg;
use russh::keys::{PrivateKey, PublicKey, decode_secret_key};
use secrecy::{ExposeSecret, SecretString};

use crate::SshError;
use crate::algorithms::kind;

/// How to sign in.
#[derive(Debug, Clone)]
pub struct Login {
    /// The user name.
    pub user: String,
    /// The password, or the private key as the text of its file.
    pub by: By,
    /// What the device asks for before it shows its configuration.
    pub enable: Option<SecretString>,
}

/// With what.
#[derive(Debug, Clone)]
pub enum By {
    /// A password.
    Password(SecretString),
    /// A private key without a passphrase.
    Key(SecretString),
}

impl Login {
    /// With a password.
    pub fn password(user: &str, password: &str) -> Self {
        Self {
            user: user.to_owned(),
            by: By::Password(password.into()),
            enable: None,
        }
    }

    /// With a private key.
    pub fn key(user: &str, key: &str) -> Self {
        Self {
            user: user.to_owned(),
            by: By::Key(key.into()),
            enable: None,
        }
    }

    /// And with an enable password.
    #[must_use]
    pub fn enable(mut self, password: &str) -> Self {
        self.enable = Some(password.into());
        self
    }

    /// What it is called in messages.
    pub(crate) fn word(&self) -> &'static str {
        match self.by {
            By::Password(_) => "password",
            By::Key(_) => "key",
        }
    }
}

/// Reads a private key.
pub(crate) fn private_key(text: &SecretString) -> Result<PrivateKey, SshError> {
    let text = text.expose_secret().trim();
    let read = decode_secret_key(text, None).map_err(|e| match e {
        russh::keys::Error::KeyIsEncrypted => {
            SshError::BadKey("it has a passphrase; save it without one".to_owned())
        }
        _ => SshError::BadKey("it is not a private key in a form Sentinel knows".to_owned()),
    })?;
    if read.is_encrypted() {
        return Err(SshError::BadKey(
            "it has a passphrase; save it without one".to_owned(),
        ));
    }
    Ok(read)
}

/// The public half of a private key, as it is put on devices.
pub fn public_key(private: &SecretString) -> Result<String, SshError> {
    private_key(private)?
        .public_key()
        .to_openssh()
        .map_err(|_| SshError::BadKey("it has no public half".to_owned()))
}

/// The identity of a device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostKey {
    /// Such as `ssh-ed25519` or `ssh-rsa`.
    pub kind: String,
    /// `SHA256:...`, as `ssh-keygen -l` shows it.
    pub fingerprint: String,
}

impl HostKey {
    pub(crate) fn of(key: &PublicKey) -> Self {
        Self {
            kind: kind(&key.algorithm()),
            fingerprint: key.fingerprint(HashAlg::Sha256).to_string(),
        }
    }
}
