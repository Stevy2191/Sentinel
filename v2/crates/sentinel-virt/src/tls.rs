//! Whether to believe that a hypervisor is the one it says it is. Proxmox
//! makes its certificates itself, so a person compares the fingerprint once,
//! and from then on only that certificate will do.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, PoisonError};

use rustls::client::WebPkiServerVerifier;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, aws_lc_rs, verify_tls12_signature, verify_tls13_signature};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, DigitallySignedStruct, RootCertStore, SignatureScheme};
use sha2::{Digest, Sha256};
use x509_parser::prelude::{FromDer, X509Certificate};

/// The SHA-256 of a certificate.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Fingerprint([u8; 32]);

impl Fingerprint {
    fn of(der: &CertificateDer<'_>) -> Self {
        Self(Sha256::digest(der).into())
    }

    /// Reads `7C:1E:...`, as Proxmox shows it.
    pub fn parse(text: &str) -> Option<Self> {
        let hex: Vec<u8> = text.bytes().filter(|b| *b != b':').collect();
        if hex.len() != 64 || !hex.iter().all(u8::is_ascii_hexdigit) {
            return None;
        }
        let mut out = [0; 32];
        for (to, two) in out.iter_mut().zip(hex.chunks(2)) {
            *to = u8::from_str_radix(std::str::from_utf8(two).ok()?, 16).ok()?;
        }
        Some(Self(out))
    }
}

impl std::fmt::Display for Fingerprint {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for (n, b) in self.0.iter().enumerate() {
            write!(f, "{}{b:02X}", if n == 0 { "" } else { ":" })?;
        }
        Ok(())
    }
}

impl std::fmt::Debug for Fingerprint {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self}")
    }
}

/// A certificate that nobody vouches for, for a person to look at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unknown {
    /// What to compare.
    pub fingerprint: Fingerprint,
    /// The name in it.
    pub subject: String,
    /// When it ends (Unix seconds).
    pub ends_at: i64,
}

/// The certificate that was refused.
pub(crate) type Refused = Arc<Mutex<Option<Unknown>>>;

/// TLS that believes these certificates, and those the system does.
pub(crate) fn config(pinned: BTreeSet<Fingerprint>, refused: Refused) -> Result<ClientConfig, String> {
    let provider = Arc::new(aws_lc_rs::default_provider());
    let mut roots = RootCertStore::empty();
    roots.add_parsable_certificates(rustls_native_certs::load_native_certs().certs);
    // Without any, only what was pinned is believed.
    let known = if roots.is_empty() {
        None
    } else {
        let made = WebPkiServerVerifier::builder_with_provider(Arc::new(roots), provider.clone()).build();
        Some(made.map_err(|e| e.to_string())?)
    };
    let verifier = Verifier {
        known,
        pinned,
        refused,
        provider: provider.clone(),
    };
    Ok(ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| e.to_string())?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(verifier))
        .with_no_client_auth())
}

#[derive(Debug)]
struct Verifier {
    known: Option<Arc<WebPkiServerVerifier>>,
    pinned: BTreeSet<Fingerprint>,
    refused: Refused,
    provider: Arc<CryptoProvider>,
}

impl ServerCertVerifier for Verifier {
    fn verify_server_cert(
        &self,
        server: &CertificateDer<'_>,
        between: &[CertificateDer<'_>],
        name: &ServerName<'_>,
        ocsp: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let fingerprint = Fingerprint::of(server);
        if self.pinned.contains(&fingerprint) {
            return Ok(ServerCertVerified::assertion());
        }
        let checked = match &self.known {
            Some(known) => known.verify_server_cert(server, between, name, ocsp, now),
            None => Err(rustls::CertificateError::UnknownIssuer.into()),
        };
        checked.inspect_err(|_| {
            let (subject, ends_at) = match X509Certificate::from_der(server) {
                Ok((_, c)) => {
                    let name = c
                        .subject()
                        .iter_common_name()
                        .next()
                        .and_then(|n| n.as_str().ok());
                    let name = name.map_or_else(|| c.subject().to_string(), ToOwned::to_owned);
                    (crate::clean(&name), c.validity().not_after.timestamp())
                }
                Err(_) => (String::new(), 0),
            };
            *self.refused.lock().unwrap_or_else(PoisonError::into_inner) = Some(Unknown {
                fingerprint,
                subject,
                ends_at,
            });
        })
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls12_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fingerprints_are_read_as_proxmox_shows_them() {
        let text = (0..32).map(|n| format!("{n:02X}")).collect::<Vec<_>>().join(":");
        let read = Fingerprint::parse(&text);
        assert_eq!(read.map(|f| f.to_string()), Some(text.clone()));
        assert_eq!(Fingerprint::parse(&text.replace(':', "").to_lowercase()), read);
        assert_eq!(Fingerprint::parse("7C:1E"), None);
        assert_eq!(Fingerprint::parse(&"é".repeat(32)), None);
    }
}
