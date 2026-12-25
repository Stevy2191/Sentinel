//! TLS certificates: one handshake that keeps the server's certificate
//! chain and records whether the chain is trusted and valid for the name,
//! then reads the leaf certificate (expiry, names, issuer, key, signature).
//! Judging (days-left limits, weak flags) is the server's job.
//!
//! The handshake never fails on the certificate itself: a [`Capture`]
//! verifier asks the real verifier, keeps its answer, and lets the
//! handshake go on, so an expired or self-signed certificate can still be
//! read and reported. Handshake signatures are always checked, so the
//! server proved it holds the key. Nothing is sent after the handshake.

use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use rustls::client::WebPkiServerVerifier;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{CertificateError, ClientConfig, DigitallySignedStruct, RootCertStore, SignatureScheme};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;
use x509_parser::prelude::{FromDer, GeneralName, X509Certificate};
use x509_parser::public_key::PublicKey;

use crate::millis;

/// Which authorities to trust.
#[derive(Debug, Clone, Default)]
pub enum Trust {
    /// The operating system's trusted authorities.
    #[default]
    Platform,
    /// Only these (tests, or a private authority later).
    Roots(Arc<RootCertStore>),
}

/// How to check a certificate.
#[derive(Debug, Clone)]
pub struct CertOptions {
    /// Port (443 for HTTPS).
    pub port: u16,
    /// Name to ask for (SNI) and check the certificate against; the
    /// target name, or its address, when `None`.
    pub server_name: Option<String>,
    /// Connect and handshake.
    pub timeout: Duration,
    /// Authorities to trust.
    pub trust: Trust,
}

impl CertOptions {
    /// Defaults for `port`.
    pub fn new(port: u16, timeout: Duration) -> Self {
        Self {
            port,
            server_name: None,
            timeout,
            trust: Trust::Platform,
        }
    }
}

/// What the handshake and the certificate showed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CertReport {
    /// Where it connected.
    pub address: SocketAddr,
    /// The name checked.
    pub name: String,
    /// Connect plus handshake (ms, whole).
    pub handshake_ms: u64,
    /// `TLS 1.3` or `TLS 1.2`.
    pub protocol: String,
    /// Why the chain or name is not trusted; `None` when it is.
    pub chain_error: Option<String>,
    /// Certificates the server sent (leaf first).
    pub chain_len: usize,
    /// Start of validity (Unix seconds).
    pub not_before: i64,
    /// End of validity (Unix seconds).
    pub not_after: i64,
    /// End of validity as `YYYY-MM-DD` (UTC).
    pub expires_on: String,
    /// Subject common name, or the whole subject.
    pub subject: String,
    /// Issuer common name, or the whole issuer.
    pub issuer: String,
    /// DNS names and addresses the certificate is for.
    pub names: Vec<String>,
    /// `RSA 2048`, `EC 256`, ...
    pub key: String,
    /// Signature algorithm name (`sha256WithRSAEncryption`, ...).
    pub signature: String,
    /// Weak things about the leaf, in plain words.
    pub weak: Vec<String>,
    /// Subject equals issuer.
    pub self_signed: bool,
}

impl CertReport {
    /// Whole days until expiry at `now` (Unix seconds); negative once
    /// expired.
    pub fn days_left(&self, now: i64) -> i64 {
        (self.not_after - now).div_euclid(86_400)
    }
}

/// Why a check failed before a certificate could be read.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CertError {
    /// Nothing listens.
    #[error("Port {0} refused the connection.")]
    Refused(u16),
    /// No connection or handshake in time.
    #[error("No TLS answer on port {port} within {seconds} seconds.")]
    Timeout {
        /// Port.
        port: u16,
        /// Limit.
        seconds: u64,
    },
    /// Connection problem.
    #[error("Could not connect to port {port}: {reason}.")]
    Network {
        /// Port.
        port: u16,
        /// The error.
        reason: String,
    },
    /// The handshake failed (not TLS, no shared protocol, bad signature).
    #[error("The TLS handshake on port {port} failed: {reason}.")]
    Handshake {
        /// Port.
        port: u16,
        /// The error.
        reason: String,
    },
    /// The name is not a valid DNS name or address.
    #[error("{0} is not a valid name for TLS.")]
    Name(String),
    /// The certificate could not be read.
    #[error("The certificate could not be read: {0}.")]
    Parse(String),
}

/// The verifier for `trust` (the platform one is built once).
fn inner(
    trust: &Trust,
    provider: &Arc<rustls::crypto::CryptoProvider>,
) -> Result<Arc<dyn ServerCertVerifier>, String> {
    static PLATFORM: OnceLock<Result<Arc<dyn ServerCertVerifier>, String>> = OnceLock::new();
    match trust {
        Trust::Platform => PLATFORM
            .get_or_init(|| {
                rustls_platform_verifier::Verifier::new(provider.clone())
                    .map(|v| Arc::new(v) as Arc<dyn ServerCertVerifier>)
                    .map_err(|e| e.to_string())
            })
            .clone(),
        Trust::Roots(roots) => WebPkiServerVerifier::builder_with_provider(roots.clone(), provider.clone())
            .build()
            .map(|v| v as Arc<dyn ServerCertVerifier>)
            .map_err(|e| e.to_string()),
    }
}

/// Asks the real verifier, keeps its answer and the chain, and lets the
/// handshake continue. Signatures go to the real verifier.
#[derive(Debug)]
struct Capture {
    inner: Arc<dyn ServerCertVerifier>,
    seen: Mutex<Option<(Vec<CertificateDer<'static>>, Option<rustls::Error>)>>,
}

impl ServerCertVerifier for Capture {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp_response: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let verdict = self
            .inner
            .verify_server_cert(end_entity, intermediates, server_name, ocsp_response, now)
            .err();
        let mut chain = vec![end_entity.clone().into_owned()];
        chain.extend(intermediates.iter().map(|c| c.clone().into_owned()));
        if let Ok(mut seen) = self.seen.lock() {
            *seen = Some((chain, verdict));
        }
        Ok(ServerCertVerified::assertion())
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

/// Plain words for a verifier error.
fn why(e: &rustls::Error, name: &str) -> String {
    use CertificateError as C;
    match e {
        rustls::Error::InvalidCertificate(c) => match c {
            C::Expired | C::ExpiredContext { .. } => "the certificate has expired".to_owned(),
            C::NotValidYet | C::NotValidYetContext { .. } => "the certificate is not valid yet".to_owned(),
            C::NotValidForName | C::NotValidForNameContext { .. } => {
                format!("the certificate is not for {name}")
            }
            C::UnknownIssuer => {
                "it is not signed by a trusted authority (self-signed, or an intermediate certificate is missing)"
                    .to_owned()
            }
            C::Revoked => "the certificate has been revoked".to_owned(),
            C::BadSignature => "the certificate's signature is not valid".to_owned(),
            C::InvalidPurpose | C::InvalidPurposeContext { .. } => {
                "the certificate is not meant for a server".to_owned()
            }
            other => format!("the certificate was refused ({other:?})"),
        },
        other => other.to_string(),
    }
}

/// Connects to `address:options.port`, does a TLS handshake and reads the
/// certificate. `name` is the DNS name the address came from, if any.
pub async fn check(
    address: IpAddr,
    name: Option<&str>,
    options: &CertOptions,
) -> Result<CertReport, CertError> {
    let port = options.port;
    let name = options
        .server_name
        .clone()
        .or_else(|| name.map(str::to_owned))
        .unwrap_or_else(|| address.to_string());
    let server_name = ServerName::try_from(name.clone()).map_err(|_| CertError::Name(name.clone()))?;
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let capture = Arc::new(Capture {
        inner: inner(&options.trust, &provider).map_err(|reason| CertError::Handshake {
            port,
            reason: format!("the certificate checker could not start: {reason}"),
        })?,
        seen: Mutex::new(None),
    });
    let config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| CertError::Handshake {
            port,
            reason: e.to_string(),
        })?
        .dangerous()
        .with_custom_certificate_verifier(capture.clone())
        .with_no_client_auth();
    let socket = SocketAddr::new(address, port);
    let timeout = CertError::Timeout {
        port,
        seconds: options.timeout.as_secs().max(1),
    };
    let start = Instant::now();
    let handshake = async {
        let stream = match TcpStream::connect(socket).await {
            Ok(s) => s,
            Err(e) if e.kind() == std::io::ErrorKind::ConnectionRefused => {
                return Err(CertError::Refused(port));
            }
            Err(e) => {
                return Err(CertError::Network {
                    port,
                    reason: e.to_string(),
                });
            }
        };
        TlsConnector::from(Arc::new(config))
            .connect(server_name, stream)
            .await
            .map_err(|e| CertError::Handshake {
                port,
                reason: e.to_string(),
            })
    };
    // One that breaks off after the certificate came still showed it: old
    // devices with a weak key, or a server that wants one of ours.
    let (tls, failed) = match tokio::time::timeout(options.timeout, handshake)
        .await
        .map_err(|_| timeout)?
    {
        Ok(tls) => (Some(tls), None),
        Err(e @ CertError::Handshake { .. }) => (None, Some(e)),
        Err(e) => return Err(e),
    };
    let handshake_ms = millis(start.elapsed()).round() as u64;
    let protocol = match tls.as_ref().and_then(|t| t.get_ref().1.protocol_version()) {
        Some(rustls::ProtocolVersion::TLSv1_3) => "TLS 1.3".to_owned(),
        Some(rustls::ProtocolVersion::TLSv1_2) => "TLS 1.2".to_owned(),
        Some(other) => format!("{other:?}"),
        None => "TLS".to_owned(),
    };
    drop(tls);
    let seen = capture.seen.lock().ok().and_then(|mut s| s.take());
    let Some((chain, verdict)) = seen else {
        let nothing = || CertError::Parse("the server sent no certificate".to_owned());
        return Err(failed.unwrap_or_else(nothing));
    };
    let leaf = chain
        .first()
        .ok_or_else(|| CertError::Parse("the server sent no certificate".to_owned()))?;
    let mut report = read(leaf)?;
    report.address = socket;
    report.chain_len = chain.len();
    report.handshake_ms = handshake_ms;
    report.protocol = protocol;
    report.chain_error = match failed {
        Some(CertError::Handshake { reason, .. }) => Some(format!("the handshake failed: {reason}")),
        _ => verdict.map(|e| why(&e, &name)),
    };
    report.name = name;
    Ok(report)
}

/// Bits in an RSA modulus (leading zero bytes and bits do not count).
fn rsa_bits(modulus: &[u8]) -> usize {
    let m: &[u8] = match modulus.iter().position(|b| *b != 0) {
        Some(i) => &modulus[i..],
        None => return 0,
    };
    (m.len() - 1) * 8 + (8 - m[0].leading_zeros() as usize)
}

/// Curve size from an EC point (uncompressed `04 || x || y`, or
/// compressed `02/03 || x`).
fn ec_bits(point: &[u8]) -> usize {
    let coordinate = match point.first() {
        Some(4) => (point.len().saturating_sub(1)) / 2,
        Some(2 | 3) => point.len().saturating_sub(1),
        _ => 0,
    };
    match coordinate {
        66 => 521,
        n => n * 8,
    }
}

/// Reads a certificate (the parts that do not need a connection).
pub fn read(der: &CertificateDer<'_>) -> Result<CertReport, CertError> {
    let (_, cert) = X509Certificate::from_der(der.as_ref()).map_err(|e| CertError::Parse(e.to_string()))?;
    let cn = |n: &x509_parser::x509::X509Name<'_>| {
        n.iter_common_name()
            .next()
            .and_then(|a| a.as_str().ok())
            .map(str::to_owned)
            .unwrap_or_else(|| n.to_string())
    };
    let validity = cert.validity();
    let end = validity.not_after.to_datetime();
    let mut names = Vec::new();
    if let Ok(Some(san)) = cert.subject_alternative_name() {
        for n in &san.value.general_names {
            match n {
                GeneralName::DNSName(d) => names.push((*d).to_owned()),
                GeneralName::IPAddress(b) => {
                    if let Ok(a) = <[u8; 4]>::try_from(*b) {
                        names.push(IpAddr::from(a).to_string());
                    } else if let Ok(a) = <[u8; 16]>::try_from(*b) {
                        names.push(IpAddr::from(a).to_string());
                    }
                }
                _ => {}
            }
        }
    }
    let (kind, bits) = match cert.public_key().parsed() {
        Ok(PublicKey::RSA(k)) => ("RSA", rsa_bits(k.modulus)),
        Ok(PublicKey::EC(p)) => ("EC", ec_bits(p.data())),
        Ok(PublicKey::DSA(_)) => ("DSA", 0),
        Ok(_) | Err(_) => {
            let oid = cert.public_key().algorithm.algorithm.to_id_string();
            match oid.as_str() {
                "1.3.101.112" => ("Ed25519", 256),
                "1.3.101.113" => ("Ed448", 456),
                _ => ("Other", 0),
            }
        }
    };
    let key = if bits > 0 {
        format!("{kind} {bits}")
    } else {
        kind.to_owned()
    };
    let sig_oid = cert.signature_algorithm.algorithm.to_id_string();
    let signature = x509_parser::objects::oid2sn(
        &cert.signature_algorithm.algorithm,
        x509_parser::objects::oid_registry(),
    )
    .map(str::to_owned)
    .unwrap_or_else(|_| sig_oid.clone());
    let mut weak = Vec::new();
    match kind {
        "RSA" if bits < 2048 => weak.push(format!("an RSA key of {bits} bits (2048 or more is safe)")),
        "EC" if bits < 256 => weak.push(format!("an EC key of {bits} bits (256 or more is safe)")),
        "DSA" => weak.push("a DSA key".to_owned()),
        _ => {}
    }
    // MD2, MD5 and SHA-1 signatures (RSA, DSA, ECDSA).
    if matches!(
        sig_oid.as_str(),
        "1.2.840.113549.1.1.2"
            | "1.2.840.113549.1.1.4"
            | "1.2.840.113549.1.1.5"
            | "1.3.14.3.2.29"
            | "1.2.840.10040.4.3"
            | "1.2.840.10045.4.1"
    ) {
        weak.push(format!("a {signature} signature (MD5 and SHA-1 are broken)"));
    }
    Ok(CertReport {
        address: SocketAddr::from(([0, 0, 0, 0], 0)),
        name: String::new(),
        handshake_ms: 0,
        protocol: String::new(),
        chain_error: None,
        chain_len: 1,
        not_before: validity.not_before.timestamp(),
        not_after: validity.not_after.timestamp(),
        expires_on: format!("{:04}-{:02}-{:02}", end.year(), u8::from(end.month()), end.day()),
        subject: cn(cert.subject()),
        issuer: cn(cert.issuer()),
        names,
        key,
        signature,
        weak,
        self_signed: cert.subject() == cert.issuer(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use rcgen::{BasicConstraints, CertificateParams, IsCa, Issuer, KeyPair};
    use tokio::net::TcpListener;

    /// A test authority, and a server certificate from it for `names`
    /// that ends `days` from now.
    struct Pki {
        ca: CertificateDer<'static>,
        issuer: Issuer<'static, KeyPair>,
    }

    impl Pki {
        fn new() -> Result<Self, Box<dyn std::error::Error>> {
            let mut params = CertificateParams::new(Vec::<String>::new())?;
            params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
            params
                .distinguished_name
                .push(rcgen::DnType::CommonName, "Test Lab CA");
            let key = KeyPair::generate()?;
            let ca = params.self_signed(&key)?;
            Ok(Self {
                ca: CertificateDer::from(ca.der().to_vec()),
                issuer: Issuer::new(params, key),
            })
        }

        fn leaf(
            &self,
            names: &[&str],
            days: i64,
        ) -> Result<(CertificateDer<'static>, KeyPair), Box<dyn std::error::Error>> {
            let mut params =
                CertificateParams::new(names.iter().map(|n| (*n).to_owned()).collect::<Vec<_>>())?;
            params
                .distinguished_name
                .push(rcgen::DnType::CommonName, names.first().copied().unwrap_or("x"));
            let now = time::OffsetDateTime::now_utc();
            params.not_before = now - time::Duration::days(30);
            // Half a day past, so whole-day counts are stable.
            params.not_after = now + time::Duration::days(days) + time::Duration::hours(12);
            let key = KeyPair::generate()?;
            let cert = params.signed_by(&key, &self.issuer)?;
            Ok((CertificateDer::from(cert.der().to_vec()), key))
        }

        fn trust(&self) -> Result<Trust, Box<dyn std::error::Error>> {
            let mut roots = RootCertStore::empty();
            roots.add(self.ca.clone())?;
            Ok(Trust::Roots(Arc::new(roots)))
        }
    }

    async fn serve(
        cert: CertificateDer<'static>,
        key: &KeyPair,
    ) -> Result<SocketAddr, Box<dyn std::error::Error>> {
        let key = rustls::pki_types::PrivateKeyDer::try_from(key.serialize_der())?;
        let config = rustls::ServerConfig::builder_with_provider(Arc::new(
            rustls::crypto::aws_lc_rs::default_provider(),
        ))
        .with_safe_default_protocol_versions()?
        .with_no_client_auth()
        .with_single_cert(vec![cert], key)?;
        let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(config));
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;
        tokio::spawn(async move {
            while let Ok((s, _)) = listener.accept().await {
                let acceptor = acceptor.clone();
                tokio::spawn(async move {
                    let _ = acceptor.accept(s).await;
                });
            }
        });
        Ok(addr)
    }

    fn options(addr: SocketAddr, name: &str, trust: Trust) -> CertOptions {
        CertOptions {
            port: addr.port(),
            server_name: Some(name.to_owned()),
            timeout: Duration::from_secs(3),
            trust,
        }
    }

    #[tokio::test]
    async fn reads_a_trusted_certificate() -> Result<(), Box<dyn std::error::Error>> {
        let pki = Pki::new()?;
        let (cert, key) = pki.leaf(&["web-01.example.org", "10.20.0.10"], 45)?;
        let addr = serve(cert, &key).await?;
        let r = check(
            addr.ip(),
            None,
            &options(addr, "web-01.example.org", pki.trust()?),
        )
        .await?;
        assert_eq!(r.chain_error, None, "{r:?}");
        assert_eq!(r.protocol, "TLS 1.3");
        assert_eq!(r.subject, "web-01.example.org");
        assert_eq!(r.issuer, "Test Lab CA");
        assert_eq!(r.names, vec!["web-01.example.org", "10.20.0.10"]);
        assert_eq!(r.key, "EC 384", "rcgen makes P-384 keys");
        assert!(r.weak.is_empty(), "{:?}", r.weak);
        assert!(!r.self_signed);
        let now = time::OffsetDateTime::now_utc().unix_timestamp();
        assert_eq!(r.days_left(now), 45, "a partial day does not count");
        assert_eq!(r.expires_on.len(), 10);
        Ok(())
    }

    #[tokio::test]
    async fn a_handshake_that_fails_later_still_shows_it() -> Result<(), Box<dyn std::error::Error>> {
        let pki = Pki::new()?;
        let (cert, key) = pki.leaf(&["web-01.example.org"], 45)?;
        // It wants a certificate of ours, and says so after its own.
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let mut roots = RootCertStore::empty();
        roots.add(pki.ca.clone())?;
        let ours =
            rustls::server::WebPkiClientVerifier::builder_with_provider(Arc::new(roots), provider.clone())
                .build()?;
        let key = rustls::pki_types::PrivateKeyDer::try_from(key.serialize_der())?;
        let config = rustls::ServerConfig::builder_with_provider(provider)
            .with_protocol_versions(&[&rustls::version::TLS12])?
            .with_client_cert_verifier(ours)
            .with_single_cert(vec![cert], key)?;
        let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(config));
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;
        tokio::spawn(async move {
            while let Ok((s, _)) = listener.accept().await {
                let _ = acceptor.accept(s).await;
            }
        });
        let r = check(
            addr.ip(),
            None,
            &options(addr, "web-01.example.org", pki.trust()?),
        )
        .await?;
        assert_eq!(r.subject, "web-01.example.org");
        assert!(
            r.chain_error
                .as_deref()
                .is_some_and(|e| e.starts_with("the handshake failed")),
            "{r:?}"
        );
        Ok(())
    }

    #[tokio::test]
    async fn untrusted_wrong_name_and_expired_are_still_read() -> Result<(), Box<dyn std::error::Error>> {
        let pki = Pki::new()?;
        let (cert, key) = pki.leaf(&["web-01.example.org"], 45)?;
        let addr = serve(cert, &key).await?;
        // Not one of the platform's authorities.
        let r = check(
            addr.ip(),
            None,
            &options(addr, "web-01.example.org", Trust::Platform),
        )
        .await?;
        assert!(
            r.chain_error
                .as_deref()
                .is_some_and(|e| e.contains("trusted authority")),
            "{r:?}"
        );
        assert_eq!(r.subject, "web-01.example.org");
        // Wrong name.
        let r = check(addr.ip(), None, &options(addr, "mail.example.org", pki.trust()?)).await?;
        assert_eq!(
            r.chain_error.as_deref(),
            Some("the certificate is not for mail.example.org")
        );

        let (cert, key) = pki.leaf(&["old.example.org"], -3)?;
        let addr = serve(cert, &key).await?;
        let r = check(addr.ip(), None, &options(addr, "old.example.org", pki.trust()?)).await?;
        assert_eq!(r.chain_error.as_deref(), Some("the certificate has expired"));
        let now = time::OffsetDateTime::now_utc().unix_timestamp();
        assert_eq!(r.days_left(now), -3);
        Ok(())
    }

    #[tokio::test]
    async fn not_tls_and_refused() -> Result<(), Box<dyn std::error::Error>> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;
        tokio::spawn(async move {
            use tokio::io::AsyncWriteExt;
            while let Ok((mut s, _)) = listener.accept().await {
                let _ = s.write_all(b"SSH-2.0-OpenSSH_9.9\r\n").await;
            }
        });
        let o = options(addr, "x.example.org", Trust::Platform);
        assert!(matches!(
            check(addr.ip(), None, &o).await,
            Err(CertError::Handshake { .. })
        ));
        let free = TcpListener::bind("127.0.0.1:0").await?.local_addr()?;
        let o = options(free, "x.example.org", Trust::Platform);
        assert_eq!(
            check(free.ip(), None, &o).await,
            Err(CertError::Refused(free.port()))
        );
        Ok(())
    }

    #[test]
    fn weak_keys_are_flagged() -> Result<(), Box<dyn std::error::Error>> {
        // A 1024-bit RSA certificate, signed with SHA-1, made by openssl:
        // `openssl req -x509 -newkey rsa:1024 -sha1 -subj /CN=old-ups ...`
        let pem = include_str!("../tests/data/weak-rsa1024-sha1.pem");
        let der = rustls::pki_types::pem::PemObject::from_pem_slice(pem.as_bytes())
            .map_err(|e| format!("{e:?}"))?;
        let r = read(&der)?;
        assert_eq!(r.key, "RSA 1024");
        assert_eq!(r.subject, "old-ups");
        assert!(r.self_signed);
        assert_eq!(r.weak.len(), 2, "{:?}", r.weak);
        assert!(r.weak[1].contains("sha1WithRSAEncryption"), "{:?}", r.weak);
        Ok(())
    }
}
