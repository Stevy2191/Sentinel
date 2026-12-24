//! How to sign in to a device.

use async_snmp::{Auth as Wire, AuthProtocol, MasterKeys, PrivProtocol, UsmConfig};

use crate::SnmpError;

/// How an SNMPv3 user proves who it is. MD5 is not offered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Auth {
    /// HMAC-SHA-96, for old devices.
    Sha1,
    /// HMAC-SHA-224.
    Sha224,
    /// HMAC-SHA-256.
    Sha256,
    /// HMAC-SHA-384.
    Sha384,
    /// HMAC-SHA-512.
    Sha512,
}

/// How SNMPv3 messages are encrypted. DES is not offered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Privacy {
    /// AES-128.
    Aes128,
    /// AES-192.
    Aes192,
    /// AES-256.
    Aes256,
    /// AES-192 with a key made Cisco's way.
    Aes192Cisco,
    /// AES-256 with a key made Cisco's way.
    Aes256Cisco,
}

/// A sign-in, ready to use. Making one for SNMPv3 takes a few milliseconds
/// (its keys are stretched from the passwords), so keep it and clone it.
#[derive(Clone)]
pub struct Login {
    pub(crate) wire: Wire,
    pub(crate) version: Version,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Version {
    V1,
    V2c,
    V3,
}

// Never the community or the keys.
impl std::fmt::Debug for Login {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self.version {
            Version::V1 => "Login(SNMPv1)",
            Version::V2c => "Login(SNMPv2c)",
            Version::V3 => "Login(SNMPv3)",
        })
    }
}

impl Login {
    /// SNMPv1 with a community.
    pub fn v1(community: &str) -> Self {
        Self {
            wire: Wire::v1(community),
            version: Version::V1,
        }
    }

    /// SNMPv2c with a community.
    pub fn v2c(community: &str) -> Self {
        Self {
            wire: Wire::v2c(community),
            version: Version::V2c,
        }
    }

    /// An SNMPv3 user with a password, and encryption if it has any.
    pub fn v3(
        user: &str,
        (auth, password): (Auth, &str),
        privacy: Option<(Privacy, &str)>,
    ) -> Result<Self, SnmpError> {
        let auth = match auth {
            Auth::Sha1 => AuthProtocol::Sha1,
            Auth::Sha224 => AuthProtocol::Sha224,
            Auth::Sha256 => AuthProtocol::Sha256,
            Auth::Sha384 => AuthProtocol::Sha384,
            Auth::Sha512 => AuthProtocol::Sha512,
        };
        let bad = |e: async_snmp::CryptoError| SnmpError::Setup(e.to_string());
        let mut keys = MasterKeys::new(auth, password.as_bytes()).map_err(bad)?;
        if let Some((method, password)) = privacy {
            let method = match method {
                Privacy::Aes128 => PrivProtocol::Aes128,
                Privacy::Aes192 => PrivProtocol::Aes192Blumenthal,
                Privacy::Aes256 => PrivProtocol::Aes256Blumenthal,
                Privacy::Aes192Cisco => PrivProtocol::Aes192Reeder,
                Privacy::Aes256Cisco => PrivProtocol::Aes256Reeder,
            };
            keys = keys.with_privacy(method, password.as_bytes()).map_err(bad)?;
        }
        let user = UsmConfig::new(user.to_owned())
            .with_master_keys(keys)
            .map_err(bad)?;
        Ok(Self {
            wire: user.into(),
            version: Version::V3,
        })
    }

    /// Nobody, only to see whether a device answers SNMPv3 at all.
    pub(crate) fn nobody() -> Self {
        Self {
            wire: UsmConfig::new("nobody").into(),
            version: Version::V3,
        }
    }

    /// The community with a VLAN added, Cisco's way to ask about one VLAN
    /// over v1 and v2c.
    pub(crate) fn community_in(&self, vlan: u16) -> Option<Self> {
        let Wire::Community { community, .. } = &self.wire else {
            return None;
        };
        let mut with = community.as_bytes().to_vec();
        with.extend_from_slice(format!("@{vlan}").as_bytes());
        Some(Self {
            wire: match self.version {
                Version::V1 => Wire::v1(with),
                _ => Wire::v2c(with),
            },
            version: self.version,
        })
    }
}
