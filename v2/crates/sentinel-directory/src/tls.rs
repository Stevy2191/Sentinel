//! Whether to believe that a server is the one it says it is.

use std::sync::{Arc, Mutex, PoisonError};

use rustls::client::WebPkiServerVerifier;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, DigitallySignedStruct, RootCertStore, SignatureScheme};
use x509_parser::prelude::{FromDer, X509Certificate};

use crate::Error;

/// Reads the certificates someone pasted. An error says what is wrong.
pub fn check_certificates(pem: &str) -> Result<usize, Error> {
    read(pem).map(|c| c.len())
}

fn read(pem: &str) -> Result<Vec<CertificateDer<'static>>, Error> {
    let bad = || {
        Error::Config(
            "This is no certificate. Paste the text from -----BEGIN CERTIFICATE----- to -----END CERTIFICATE-----."
                .to_owned(),
        )
    };
    let certs: Vec<_> = CertificateDer::pem_slice_iter(pem.as_bytes())
        .collect::<Result<_, _>>()
        .map_err(|_| bad())?;
    if certs.is_empty() || certs.iter().any(|c| X509Certificate::from_der(c).is_err()) {
        return Err(bad());
    }
    Ok(certs)
}

/// What went wrong with the certificate, for a person.
pub(crate) type Complaint = Arc<Mutex<Option<String>>>;

/// TLS that believes the given certificates, or without any those that the
/// system does.
pub(crate) fn config(pem: Option<&str>, complaint: Complaint) -> Result<ClientConfig, Error> {
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let given = pem.map(read).transpose()?.unwrap_or_default();
    let mut roots = RootCertStore::empty();
    if given.is_empty() {
        roots.add_parsable_certificates(rustls_native_certs::load_native_certs().certs);
    } else {
        roots.add_parsable_certificates(given.iter().cloned());
    }
    let inner = WebPkiServerVerifier::builder_with_provider(Arc::new(roots), provider.clone())
        .build()
        .map_err(|e| Error::Config(format!("The certificate cannot be used: {e}.")))?;
    let verifier = Verifier {
        inner,
        given,
        complaint,
    };
    Ok(ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| Error::Config(e.to_string()))?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(verifier))
        .with_no_client_auth())
}

/// The usual check, which also takes a server whose own certificate was
/// pasted, and remembers in plain words why one was refused.
#[derive(Debug)]
struct Verifier {
    inner: Arc<WebPkiServerVerifier>,
    given: Vec<CertificateDer<'static>>,
    complaint: Complaint,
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
        let checked = self.inner.verify_server_cert(server, between, name, ocsp, now);
        // Exactly this certificate was pasted: a server that signed its own.
        if self.given.iter().any(|g| g == server) && in_time(server, now) {
            return Ok(ServerCertVerified::assertion());
        }
        checked.inspect_err(|e| {
            *self.complaint.lock().unwrap_or_else(PoisonError::into_inner) = Some(explain(e, server));
        })
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.inner.verify_tls12_signature(message, cert, dss)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.inner.verify_tls13_signature(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.inner.supported_verify_schemes()
    }
}

fn in_time(der: &CertificateDer<'_>, now: UnixTime) -> bool {
    let Ok((_, c)) = X509Certificate::from_der(der) else {
        return false;
    };
    let now = i64::try_from(now.as_secs()).unwrap_or(i64::MAX);
    (c.validity().not_before.timestamp()..=c.validity().not_after.timestamp()).contains(&now)
}

fn explain(e: &rustls::Error, server: &CertificateDer<'_>) -> String {
    use rustls::CertificateError as C;
    let rustls::Error::InvalidCertificate(why) = e else {
        return format!("Its certificate was not accepted: {e}.");
    };
    match why {
        C::Expired | C::ExpiredContext { .. } => "Its certificate has expired.".to_owned(),
        C::NotValidYet | C::NotValidYetContext { .. } => {
            "Its certificate is not valid yet. Is the clock right?".to_owned()
        }
        C::NotValidForName | C::NotValidForNameContext { .. } => {
            "Its certificate is for another name. Enter the server's full name, as in the certificate."
                .to_owned()
        }
        // A new authority with the name of the old one has another key.
        C::UnknownIssuer | C::BadSignature => {
            let issuer = X509Certificate::from_der(server).ok().and_then(|(_, c)| {
                c.issuer()
                    .iter_common_name()
                    .next()
                    .and_then(|n| n.as_str().ok().map(str::to_owned))
            });
            match issuer {
                Some(name) => format!(
                    "Its certificate was issued by \u{201c}{}\u{201d}, which is not the one in the \
                     certificate box. Paste the certificate of that authority.",
                    name.chars()
                        .filter(|c| !c.is_control())
                        .take(128)
                        .collect::<String>()
                ),
                None => {
                    "Its certificate was issued by someone Sentinel does not know. Paste the certificate of \
                         that authority."
                        .to_owned()
                }
            }
        }
        other => format!("Its certificate was not accepted: {other}."),
    }
}
