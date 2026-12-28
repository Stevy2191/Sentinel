//! A release of the agent (P5-C3): which files belong to it, signed with a key
//! that no Sentinel server has. An agent that updates itself takes nothing else,
//! so whoever breaks into a server cannot send programs to every host.
//!
//! `release.txt` lies beside the packages:
//!
//! ```text
//! Sentinel agent release 1
//! number 1798417027
//! version 2.0.0
//! 9f86d08...  sentinel-agent_amd64.deb
//! 60303ae...  linux-amd64/sentinel-agent
//! ```
//!
//! The number goes up with every release, so that an old one, whose signature
//! stays good, is known as old. A name with a system in front is the program
//! inside the packages for it. `release.sig` holds a signature on each line, one
//! for each key. `scripts/sign-agent-release.sh` makes both.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use ed25519_dalek::{Signature, VerifyingKey};

use super::PublicKey;

/// The keys that a release may be signed with: the one in use, and while it is
/// replaced also the next. How to replace it: `docs/dev/agent.md`.
pub const RELEASE_KEYS: &[&str] = &["77b8NesDoErq40g640SKFkEFNbmjHhvDRvDZY1NzYgA"];

const FIRST_LINE: &str = "Sentinel agent release 1";
/// A list of a dozen files is far smaller.
const MAX: usize = 16 * 1024;

/// What is wrong with a release.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ReleaseError {
    #[error("it is not signed with a key of Sentinel's releases")]
    Signature,
    #[error("its list of files cannot be read")]
    List,
}

/// The files of a release, by name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    /// Higher is newer.
    pub number: u64,
    pub version: String,
    files: Vec<(String, [u8; 32])>,
}

impl Release {
    /// Reads `release.txt` when one of `keys` signed it.
    pub fn open(text: &[u8], signatures: &[u8], keys: &[PublicKey]) -> Result<Self, ReleaseError> {
        if text.len() > MAX || signatures.len() > MAX {
            return Err(ReleaseError::List);
        }
        let signatures = std::str::from_utf8(signatures).map_err(|_| ReleaseError::Signature)?;
        let signed = signatures
            .lines()
            .filter_map(|line| STANDARD.decode(line.trim()).ok())
            .filter_map(|bytes| Signature::from_slice(&bytes).ok())
            .any(|signature| {
                keys.iter()
                    .filter_map(|key| VerifyingKey::from_bytes(&key.0).ok())
                    .any(|key| key.verify_strict(text, &signature).is_ok())
            });
        if !signed {
            return Err(ReleaseError::Signature);
        }
        Self::read(text).ok_or(ReleaseError::List)
    }

    /// Reads it without asking who signed it: for a server, which only shows
    /// what it has.
    pub fn read(text: &[u8]) -> Option<Self> {
        let mut lines = std::str::from_utf8(text).ok()?.lines();
        if lines.next()? != FIRST_LINE {
            return None;
        }
        let number = lines.next()?.strip_prefix("number ")?.parse().ok()?;
        let version = lines.next()?.strip_prefix("version ")?.to_owned();
        let files = lines.map(file).collect::<Option<Vec<_>>>()?;
        Some(Self {
            number,
            version,
            files,
        })
    }

    /// Its packages, without the programs in them.
    pub fn packages(&self) -> impl Iterator<Item = (&str, &[u8; 32])> {
        self.files
            .iter()
            .filter(|(name, _)| !name.contains('/'))
            .map(|(name, sum)| (name.as_str(), sum))
    }

    /// The SHA-256 that a file of this release has.
    pub fn sha256(&self, name: &str) -> Option<&[u8; 32]> {
        self.files.iter().find(|(n, _)| n == name).map(|(_, sum)| sum)
    }
}

/// The keys of [`RELEASE_KEYS`], and those in `more`, one on a line.
pub fn keys(more: &str) -> Vec<PublicKey> {
    let more = more.lines().map(str::trim);
    RELEASE_KEYS
        .iter()
        .copied()
        .chain(more)
        .filter_map(|key| key.parse().ok())
        .collect()
}

/// A line as `sha256sum` writes it.
fn file(line: &str) -> Option<(String, [u8; 32])> {
    let (sum, name) = line.split_once("  ")?;
    if sum.len() != 64 || !sum.is_ascii() || name.is_empty() {
        return None;
    }
    let mut bytes = [0; 32];
    for (byte, at) in bytes.iter_mut().zip((0..64).step_by(2)) {
        *byte = u8::from_str_radix(sum.get(at..at + 2)?, 16).ok()?;
    }
    Some((name.to_owned(), bytes))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use ed25519_dalek::{Signer, SigningKey};

    use super::*;

    const TEXT: &str = "Sentinel agent release 1\nnumber 7\nversion 2.0.0\n\
        9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08  sentinel-agent_amd64.deb\n\
        60303ae22b998861bce3b28f33eec1be758a213c86c93c076dbe9f558c11c752  linux-amd64/sentinel-agent\n";

    fn key(seed: u8) -> (SigningKey, PublicKey) {
        let key = SigningKey::from_bytes(&[seed; 32]);
        let public = PublicKey(key.verifying_key().to_bytes());
        (key, public)
    }

    fn sign(key: &SigningKey, text: &str) -> String {
        STANDARD.encode(key.sign(text.as_bytes()).to_bytes()) + "\n"
    }

    #[test]
    fn a_signed_release_is_read() {
        let (secret, public) = key(1);
        let release = Release::open(TEXT.as_bytes(), sign(&secret, TEXT).as_bytes(), &[public]).unwrap();
        assert_eq!((release.number, release.version.as_str()), (7, "2.0.0"));
        assert_eq!(
            release.sha256("sentinel-agent_amd64.deb").unwrap()[..2],
            [0x9f, 0x86]
        );
        assert_eq!(release.sha256("linux-amd64/sentinel-agent").unwrap()[31], 0x52);
        assert_eq!(release.sha256("sentinel-agent_arm64.deb"), None);
    }

    /// Made by `scripts/sign-agent-release.sh` with openssl, and a key that was
    /// thrown away.
    #[test]
    fn what_the_script_signs_is_read() {
        let text = "Sentinel agent release 1\nnumber 7\nversion 0.1.0\n\
            f238df2ae16f95a3461bb262b8db52df5808bb03a6f2d85471442835bb31c65b  sentinel-agent_amd64.deb\n\
            5f4020927dfd5ec578f48bb987486f40041d6894410b3c596d0579a9e623823a  linux-amd64/sentinel-agent\n";
        let signature =
            "ROTjmjRvtA4up9dqz6eq3Bo/6sToMhTkdaoEW/8uJByfQoLw14aRVCEawTXY4O39gkRMPY3lWrLEPP72rzafDQ==\n";
        let key = "Si6WfSfA_YspgjicxRyLAEdFbmFeZp7PWByEEezfPao".parse().unwrap();
        let release = Release::open(text.as_bytes(), signature.as_bytes(), &[key]).unwrap();
        assert_eq!(release.number, 7);
        assert_eq!(
            release.packages().map(|(name, _)| name).collect::<Vec<_>>(),
            ["sentinel-agent_amd64.deb"]
        );
    }

    #[test]
    fn what_someone_else_signed_or_changed_is_refused() {
        let (secret, public) = key(1);
        let (other, _) = key(2);
        let signature = sign(&secret, TEXT);
        let refused = |text: &str, signature: &str, keys: &[PublicKey]| {
            assert_eq!(
                Release::open(text.as_bytes(), signature.as_bytes(), keys),
                Err(ReleaseError::Signature)
            );
        };
        refused(TEXT, &sign(&other, TEXT), &[public]);
        refused(&TEXT.replace("number 7", "number 8"), &signature, &[public]);
        refused(&TEXT.replace("9f86", "9f87"), &signature, &[public]);
        refused(TEXT, "", &[public]);
        refused(TEXT, "not a signature\n", &[public]);
        refused(TEXT, &signature, &[]);
    }

    /// While the key is replaced, agents that know only one of the two take it.
    #[test]
    fn one_known_key_of_two_is_enough() {
        let ((old, old_public), (new, new_public)) = (key(1), key(2));
        let both = sign(&old, TEXT) + &sign(&new, TEXT);
        for keys in [&[old_public][..], &[new_public], &[old_public, new_public]] {
            assert!(Release::open(TEXT.as_bytes(), both.as_bytes(), keys).is_ok());
        }
    }

    #[test]
    fn a_list_that_is_not_one_is_refused() {
        let (secret, public) = key(1);
        for text in [
            "",
            "Sentinel agent release 2\nnumber 7\nversion 2.0.0\n",
            "Sentinel agent release 1\nnumber x\nversion 2.0.0\n",
            "Sentinel agent release 1\nnumber 7\nversion 2.0.0\nzz  a\n",
        ] {
            let signature = sign(&secret, text);
            assert_eq!(
                Release::open(text.as_bytes(), signature.as_bytes(), &[public]),
                Err(ReleaseError::List),
                "{text}"
            );
        }
    }

    #[test]
    fn the_keys_of_this_build_are_keys() {
        assert_eq!(keys("").len(), RELEASE_KEYS.len());
        assert_eq!(
            keys("# mine\nSi6WfSfA_YspgjicxRyLAEdFbmFeZp7PWByEEezfPao\n").len(),
            RELEASE_KEYS.len() + 1
        );
        assert!(
            keys("")
                .iter()
                .all(|key| VerifyingKey::from_bytes(&key.0).is_ok())
        );
    }
}
