//! TCP: connect time, optionally a TLS handshake, then optionally send a
//! line and look for expected text in the answer (like Nagios check_tcp).

use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, DigitallySignedStruct, SignatureScheme};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;

use crate::millis;

/// Most bytes read while looking for the expected text.
pub const READ_LIMIT: usize = 8 * 1024;

/// How to check a port.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TcpOptions {
    /// Port.
    pub port: u16,
    /// Whole check, connect to last byte read.
    pub timeout: Duration,
    /// Start TLS after connecting.
    pub tls: bool,
    /// Check the certificate (chain and name). Off only for self-signed
    /// devices; certificates are checked in depth by the TLS check (D6).
    pub tls_verify: bool,
    /// Name for TLS (SNI and certificate check); the target when `None`.
    pub server_name: Option<String>,
    /// Text to send after connecting (`\r`, `\n`, `\t`, `\\` understood).
    pub send: Option<String>,
    /// Text the answer must contain.
    pub expect: Option<String>,
}

impl TcpOptions {
    /// Connect only, with a timeout.
    pub fn new(port: u16, timeout: Duration) -> Self {
        Self {
            port,
            timeout,
            tls: false,
            tls_verify: true,
            server_name: None,
            send: None,
            expect: None,
        }
    }
}

/// What a TCP check found.
#[derive(Debug, Clone, PartialEq)]
pub struct TcpReport {
    /// Address connected to.
    pub address: SocketAddr,
    /// Time to connect (ms).
    pub connect_ms: f64,
    /// Time for the TLS handshake (ms), if TLS.
    pub tls_ms: Option<f64>,
    /// Time from connect (or handshake) to the expected text or the end of
    /// the answer (ms), if anything was sent or expected.
    pub response_ms: Option<f64>,
    /// The expected text was found; `None` when nothing was expected.
    pub expect_found: Option<bool>,
    /// The start of the answer (printable characters only, at most 200).
    pub answer: String,
}

/// Why a TCP check failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TcpError {
    /// Nothing listens on the port (or a firewall rejects).
    #[error("Connection refused on port {0}.")]
    Refused(u16),
    /// No answer within the time limit.
    #[error("No answer on port {port} within {seconds} seconds ({stage}).")]
    Timeout {
        /// Port.
        port: u16,
        /// Seconds allowed.
        seconds: u64,
        /// Where it stopped: connecting, TLS handshake, reading.
        stage: &'static str,
    },
    /// The TLS handshake failed.
    #[error("TLS failed on port {port}: {reason}")]
    Tls {
        /// Port.
        port: u16,
        /// Why (certificate, protocol).
        reason: String,
    },
    /// Any other network error.
    #[error("Port {port}: {reason}")]
    Network {
        /// Port.
        port: u16,
        /// The error.
        reason: String,
    },
}

/// Turns `\r`, `\n`, `\t` and `\\` into the characters.
pub fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('r') => out.push('\r'),
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('\\') => out.push('\\'),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}

/// Printable characters of untrusted device text, at most `max`.
pub fn printable(bytes: &[u8], max: usize) -> String {
    String::from_utf8_lossy(bytes)
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(max)
        .collect()
}

fn tls_config(verify: bool) -> Result<Arc<ClientConfig>, String> {
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let builder = ClientConfig::builder_with_provider(provider.clone())
        .with_safe_default_protocol_versions()
        .map_err(|e| e.to_string())?;
    let config = if verify {
        use rustls_platform_verifier::BuilderVerifierExt;
        builder
            .with_platform_verifier()
            .map_err(|e| e.to_string())?
            .with_no_client_auth()
    } else {
        builder
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(AcceptAny(provider)))
            .with_no_client_auth()
    };
    Ok(Arc::new(config))
}

/// Accepts any certificate (signatures are still checked, so the
/// handshake is real). Only when the person turned verification off.
#[derive(Debug)]
struct AcceptAny(Arc<rustls::crypto::CryptoProvider>);

impl ServerCertVerifier for AcceptAny {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(message, cert, dss, &self.0.signature_verification_algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.0.signature_verification_algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

/// Connects to `address:port`, then does what `options` asks. `name` is
/// the DNS name the address came from, if any (for TLS).
pub async fn check(address: IpAddr, name: Option<&str>, options: &TcpOptions) -> Result<TcpReport, TcpError> {
    let deadline = Instant::now() + options.timeout;
    let port = options.port;
    let timeout_err = |stage| TcpError::Timeout {
        port,
        seconds: options.timeout.as_secs().max(1),
        stage,
    };
    let left = || deadline.saturating_duration_since(Instant::now());
    let socket = SocketAddr::new(address, port);
    let start = Instant::now();
    let stream = match tokio::time::timeout(left(), TcpStream::connect(socket)).await {
        Err(_) => return Err(timeout_err("connecting")),
        Ok(Err(e)) if e.kind() == std::io::ErrorKind::ConnectionRefused => {
            return Err(TcpError::Refused(port));
        }
        Ok(Err(e)) => {
            return Err(TcpError::Network {
                port,
                reason: e.to_string(),
            });
        }
        Ok(Ok(s)) => s,
    };
    let connect_ms = millis(start.elapsed());
    let _ = stream.set_nodelay(true);

    if !options.tls {
        let (response_ms, expect_found, answer) = converse(stream, options, deadline, timeout_err).await?;
        return Ok(TcpReport {
            address: socket,
            connect_ms,
            tls_ms: None,
            response_ms,
            expect_found,
            answer,
        });
    }

    let config = tls_config(options.tls_verify).map_err(|reason| TcpError::Tls { port, reason })?;
    let sni = options
        .server_name
        .clone()
        .or_else(|| name.map(str::to_owned))
        .map_or_else(
            || ServerName::IpAddress(address.into()),
            |n| ServerName::try_from(n.clone()).unwrap_or(ServerName::IpAddress(address.into())),
        );
    let tls_start = Instant::now();
    let tls = match tokio::time::timeout(left(), TlsConnector::from(config).connect(sni, stream)).await {
        Err(_) => return Err(timeout_err("TLS handshake")),
        Ok(Err(e)) => {
            return Err(TcpError::Tls {
                port,
                reason: e.to_string(),
            });
        }
        Ok(Ok(s)) => s,
    };
    let tls_ms = Some(millis(tls_start.elapsed()));
    let (response_ms, expect_found, answer) = converse(tls, options, deadline, timeout_err).await?;
    Ok(TcpReport {
        address: socket,
        connect_ms,
        tls_ms,
        response_ms,
        expect_found,
        answer,
    })
}

async fn converse<S, F>(
    mut stream: S,
    options: &TcpOptions,
    deadline: Instant,
    timeout_err: F,
) -> Result<(Option<f64>, Option<bool>, String), TcpError>
where
    S: AsyncRead + AsyncWrite + Unpin,
    F: Fn(&'static str) -> TcpError,
{
    let port = options.port;
    let net = |e: std::io::Error| TcpError::Network {
        port,
        reason: e.to_string(),
    };
    if options.send.is_none() && options.expect.is_none() {
        let _ = stream.shutdown().await;
        return Ok((None, None, String::new()));
    }
    let left = || deadline.saturating_duration_since(Instant::now());
    let start = Instant::now();
    if let Some(send) = &options.send {
        let bytes = unescape(send);
        match tokio::time::timeout(left(), stream.write_all(bytes.as_bytes())).await {
            Err(_) => return Err(timeout_err("sending")),
            Ok(r) => r.map_err(net)?,
        }
        let _ = stream.flush().await;
    }
    let expect = options.expect.as_deref().map(unescape);
    let mut buf = Vec::with_capacity(1024);
    let mut chunk = [0_u8; 1024];
    let mut found = None;
    loop {
        if let Some(e) = &expect
            && String::from_utf8_lossy(&buf).contains(e.as_str())
        {
            found = Some(true);
            break;
        }
        if buf.len() >= READ_LIMIT {
            break;
        }
        match tokio::time::timeout(left(), stream.read(&mut chunk)).await {
            Err(_) => {
                if expect.is_none() && !buf.is_empty() {
                    break; // something came back; that is the answer
                }
                if expect.is_some() {
                    break; // judged below: not found in time
                }
                return Err(timeout_err("reading"));
            }
            Ok(Ok(0)) => break,
            Ok(Ok(n)) => buf.extend_from_slice(&chunk[..n.min(READ_LIMIT - buf.len())]),
            Ok(Err(e)) => {
                if buf.is_empty() {
                    return Err(net(e));
                }
                break;
            }
        }
    }
    if expect.is_some() && found.is_none() {
        found = Some(false);
    }
    let _ = stream.shutdown().await;
    Ok((Some(millis(start.elapsed())), found, printable(&buf, 200)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;

    #[test]
    fn escapes() {
        assert_eq!(unescape(r"QUIT\r\n"), "QUIT\r\n");
        assert_eq!(unescape(r"a\\b\q"), "a\\b\\q");
        assert_eq!(
            printable(b"220 mail\r\n\x1b[31m ready\x00", 200),
            "220 mail [31m ready"
        );
        assert_eq!(printable("é".repeat(300).as_bytes(), 5), "ééééé");
    }

    async fn server(reply: &'static [u8]) -> std::io::Result<SocketAddr> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;
        tokio::spawn(async move {
            while let Ok((mut s, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let mut got = [0_u8; 64];
                    let _ = tokio::time::timeout(Duration::from_millis(100), s.read(&mut got)).await;
                    let _ = s.write_all(reply).await;
                    let _ = s.shutdown().await;
                });
            }
        });
        Ok(addr)
    }

    #[tokio::test]
    async fn connects_sends_and_expects() -> Result<(), Box<dyn std::error::Error>> {
        let addr = server(b"220 smtp.example.org ESMTP ready\r\n").await?;
        let mut o = TcpOptions::new(addr.port(), Duration::from_secs(2));
        let r = check(addr.ip(), None, &o).await?;
        assert!(r.connect_ms >= 0.0);
        assert_eq!((r.response_ms, r.expect_found), (None, None));

        o.send = Some(r"EHLO sentinel\r\n".to_owned());
        o.expect = Some("ESMTP".to_owned());
        let r = check(addr.ip(), None, &o).await?;
        assert_eq!(r.expect_found, Some(true));
        assert_eq!(r.answer, "220 smtp.example.org ESMTP ready");
        assert!(r.response_ms.is_some());

        o.expect = Some("IMAP".to_owned());
        assert_eq!(check(addr.ip(), None, &o).await?.expect_found, Some(false));
        Ok(())
    }

    #[tokio::test]
    async fn refused_and_silent_ports() -> Result<(), Box<dyn std::error::Error>> {
        // A port that was just free: refused.
        let free = TcpListener::bind("127.0.0.1:0").await?.local_addr()?;
        let o = TcpOptions::new(free.port(), Duration::from_secs(2));
        assert_eq!(
            check(free.ip(), None, &o).await,
            Err(TcpError::Refused(free.port()))
        );

        // Accepts but never answers: the expect times out as "not found".
        let quiet = TcpListener::bind("127.0.0.1:0").await?;
        let addr = quiet.local_addr()?;
        tokio::spawn(async move {
            let mut held = Vec::new();
            while let Ok((s, _)) = quiet.accept().await {
                held.push(s);
            }
        });
        let mut o = TcpOptions::new(addr.port(), Duration::from_millis(300));
        o.expect = Some("+OK".to_owned());
        assert_eq!(check(addr.ip(), None, &o).await?.expect_found, Some(false));
        // Sending without expecting: no answer at all is a timeout.
        o.expect = None;
        o.send = Some("hello".to_owned());
        assert!(matches!(
            check(addr.ip(), None, &o).await,
            Err(TcpError::Timeout { stage: "reading", .. })
        ));
        Ok(())
    }

    #[tokio::test]
    async fn tls_handshake_with_and_without_verification() -> Result<(), Box<dyn std::error::Error>> {
        let cert = rcgen::generate_simple_self_signed(vec!["device.example.org".to_owned()])?;
        let der = CertificateDer::from(cert.cert.der().to_vec());
        let key = rustls::pki_types::PrivateKeyDer::try_from(cert.signing_key.serialize_der())?;
        let config = rustls::ServerConfig::builder_with_provider(Arc::new(
            rustls::crypto::aws_lc_rs::default_provider(),
        ))
        .with_safe_default_protocol_versions()?
        .with_no_client_auth()
        .with_single_cert(vec![der], key)?;
        let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(config));
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;
        tokio::spawn(async move {
            while let Ok((s, _)) = listener.accept().await {
                let acceptor = acceptor.clone();
                tokio::spawn(async move {
                    if let Ok(mut tls) = acceptor.accept(s).await {
                        let _ = tls.write_all(b"* OK IMAP ready\r\n").await;
                        let _ = tls.shutdown().await;
                    }
                });
            }
        });
        let mut o = TcpOptions::new(addr.port(), Duration::from_secs(3));
        o.tls = true;
        o.server_name = Some("device.example.org".to_owned());
        // Self-signed: refused while verifying ...
        assert!(matches!(
            check(addr.ip(), None, &o).await,
            Err(TcpError::Tls { .. })
        ));
        // ... accepted when the person turned verification off.
        o.tls_verify = false;
        o.expect = Some("OK".to_owned());
        let r = check(addr.ip(), None, &o).await?;
        assert!(r.tls_ms.is_some());
        assert_eq!(r.expect_found, Some(true));
        Ok(())
    }
}
