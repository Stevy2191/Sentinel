//! What encryption Sentinel agrees to. Old switches only have what is broken
//! or close to it today; a person allows that for one device or folder.

use std::borrow::Cow;

use russh::keys::Algorithm;
use russh::keys::ssh_key::{EcdsaCurve, HashAlg};
use russh::{AlgorithmKind, Preferred, cipher, compression, kex, mac};

use crate::{HostKey, SshError};

const KEX: [kex::Name; 11] = [
    kex::MLKEM768X25519_SHA256,
    kex::CURVE25519,
    kex::CURVE25519_PRE_RFC_8731,
    kex::ECDH_SHA2_NISTP256,
    kex::ECDH_SHA2_NISTP384,
    kex::ECDH_SHA2_NISTP521,
    kex::DH_GEX_SHA256,
    kex::DH_G16_SHA512,
    kex::DH_G14_SHA256,
    kex::EXTENSION_SUPPORT_AS_CLIENT,
    kex::EXTENSION_OPENSSH_STRICT_KEX_AS_CLIENT,
];
const OLD_KEX: [kex::Name; 3] = [kex::DH_G14_SHA1, kex::DH_GEX_SHA1, kex::DH_G1_SHA1];
const CIPHERS: [cipher::Name; 6] = [
    cipher::CHACHA20_POLY1305,
    cipher::AES_256_GCM,
    cipher::AES_128_GCM,
    cipher::AES_256_CTR,
    cipher::AES_192_CTR,
    cipher::AES_128_CTR,
];
const OLD_CIPHERS: [cipher::Name; 4] = [
    cipher::AES_256_CBC,
    cipher::AES_192_CBC,
    cipher::AES_128_CBC,
    cipher::TRIPLE_DES_CBC,
];
const MACS: [mac::Name; 4] = [
    mac::HMAC_SHA512_ETM,
    mac::HMAC_SHA256_ETM,
    mac::HMAC_SHA512,
    mac::HMAC_SHA256,
];
const OLD_MACS: [mac::Name; 2] = [mac::HMAC_SHA1_ETM, mac::HMAC_SHA1];
const KEYS: [Algorithm; 6] = [
    Algorithm::Ed25519,
    Algorithm::Ecdsa {
        curve: EcdsaCurve::NistP256,
    },
    Algorithm::Ecdsa {
        curve: EcdsaCurve::NistP384,
    },
    Algorithm::Ecdsa {
        curve: EcdsaCurve::NistP521,
    },
    Algorithm::Rsa {
        hash: Some(HashAlg::Sha512),
    },
    Algorithm::Rsa {
        hash: Some(HashAlg::Sha256),
    },
];
const OLD_KEYS: [Algorithm; 1] = [Algorithm::Rsa { hash: None }];

fn both<T: Clone>(new: &[T], old: &[T], allowed: bool) -> Vec<T> {
    let old = if allowed { old } else { &[] };
    new.iter().chain(old).cloned().collect()
}

/// What to offer. The kind of key that is known comes first: a device that
/// learns to make a second kind has not changed its identity.
pub(crate) fn preferred(old: bool, known: Option<&HostKey>) -> Preferred {
    let mut key = both(&KEYS, &OLD_KEYS, old);
    if let Some(known) = known {
        key.sort_by_key(|a| kind(a) != known.kind);
    }
    Preferred {
        kex: Cow::Owned(both(&KEX, &OLD_KEX, old)),
        key: Cow::Owned(key),
        host_key_certificates: Cow::Borrowed(&[]),
        cipher: Cow::Owned(both(&CIPHERS, &OLD_CIPHERS, old)),
        mac: Cow::Owned(both(&MACS, &OLD_MACS, old)),
        compression: Cow::Borrowed(&[compression::NONE]),
    }
}

/// The kind of a key, whatever it signs with.
pub(crate) fn kind(a: &Algorithm) -> String {
    match a {
        Algorithm::Rsa { .. } => "ssh-rsa".to_owned(),
        other => other.as_str().to_owned(),
    }
}

/// What to say when the two have nothing in common.
pub(crate) fn nothing_in_common(of: &AlgorithmKind, theirs: &[String], old: bool) -> SshError {
    let known: Vec<&str> = match of {
        AlgorithmKind::Kex => OLD_KEX.iter().map(AsRef::as_ref).collect(),
        AlgorithmKind::Key => vec!["ssh-rsa"],
        AlgorithmKind::Cipher => OLD_CIPHERS.iter().map(AsRef::as_ref).collect(),
        AlgorithmKind::Mac => OLD_MACS.iter().map(AsRef::as_ref).collect(),
        AlgorithmKind::Compression => vec![],
    };
    // Names come from the device.
    let clean = |s: &String| -> String {
        s.chars()
            .filter(|c| c.is_ascii_alphanumeric() || "-@.".contains(*c))
            .take(60)
            .collect()
    };
    let ours: Vec<String> = theirs
        .iter()
        .filter(|t| known.contains(&t.as_str()))
        .map(clean)
        .collect();
    if !old && !ours.is_empty() {
        return SshError::OldEncryption(ours.join(", "));
    }
    SshError::NothingInCommon(theirs.iter().take(10).map(clean).collect::<Vec<_>>().join(", "))
}
