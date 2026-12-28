//! HTTP(S): one request, the status, the time it took, and up to 1 MiB of
//! the answer for keyword and JSON checks. Judging the answer (accepted
//! status codes, keyword, JSON path, time limits) is the server's job.

use std::time::{Duration, Instant};

use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use reqwest::{Client, Method, redirect};
use serde_json::Value;

use zeroize::Zeroizing;

use crate::millis;
use crate::names::ExactNames;

/// Most bytes of an answer kept.
pub const BODY_LIMIT: usize = 1024 * 1024;

/// Most redirects followed.
pub const MAX_REDIRECTS: usize = 10;

/// What to ask.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpRequest {
    /// `http://` or `https://` URL.
    pub url: String,
    /// GET, HEAD, POST, PUT, PATCH, DELETE or OPTIONS.
    pub method: String,
    /// Extra headers.
    pub headers: Vec<(String, String)>,
    /// Request body.
    pub body: Option<String>,
    /// Follow redirects (up to [`MAX_REDIRECTS`]).
    pub follow_redirects: bool,
    /// Check the certificate. Off only for self-signed devices.
    pub tls_verify: bool,
    /// Whole request, connect to last byte.
    pub timeout: Duration,
    /// Sign-in, if any. Sent only over https (the server refuses it in
    /// settings for http://), and dropped by redirects to another host.
    pub auth: Option<HttpAuth>,
    /// Client certificate and its private key (PEM), if any.
    pub identity: Option<ClientIdentity>,
}

/// How to sign in.
#[derive(Clone, PartialEq, Eq)]
pub enum HttpAuth {
    /// `Authorization: Basic`.
    Basic {
        /// User name.
        username: String,
        /// Password.
        password: Zeroizing<String>,
    },
    /// `Authorization: Bearer`.
    Bearer(Zeroizing<String>),
}

impl std::fmt::Debug for HttpAuth {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Basic { username, .. } => f
                .debug_struct("Basic")
                .field("username", username)
                .finish_non_exhaustive(),
            Self::Bearer(_) => f.write_str("Bearer(..)"),
        }
    }
}

/// A client certificate (PEM, may include its chain) and its private key
/// (PEM).
#[derive(Clone, PartialEq, Eq)]
pub struct ClientIdentity {
    /// Certificate(s).
    pub cert_pem: String,
    /// Private key.
    pub key_pem: Zeroizing<String>,
}

impl std::fmt::Debug for ClientIdentity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClientIdentity").finish_non_exhaustive()
    }
}

impl ClientIdentity {
    fn reqwest(&self) -> Result<reqwest::Identity, HttpError> {
        let mut both = Zeroizing::new(Vec::with_capacity(self.cert_pem.len() + self.key_pem.len() + 1));
        both.extend_from_slice(self.key_pem.as_bytes());
        both.push(b'\n');
        both.extend_from_slice(self.cert_pem.as_bytes());
        reqwest::Identity::from_pem(&both).map_err(|_| {
            HttpError::Invalid("The client certificate or its key could not be read.".to_owned())
        })
    }
}

/// Checks a PEM certificate list: at least one certificate, and nothing
/// else that looks like a private key.
pub fn check_cert_pem(pem: &str) -> Result<(), String> {
    use rustls::pki_types::CertificateDer;
    use rustls::pki_types::pem::PemObject;
    if pem.contains("PRIVATE KEY") {
        return Err("This is a private key: paste it in the client key field instead.".to_owned());
    }
    let certs: Result<Vec<_>, _> = CertificateDer::pem_slice_iter(pem.as_bytes()).collect();
    match certs {
        Ok(c) if !c.is_empty() => Ok(()),
        _ => Err("Paste a PEM certificate (-----BEGIN CERTIFICATE-----).".to_owned()),
    }
}

/// Checks a PEM private key.
pub fn check_key_pem(pem: &str) -> Result<(), String> {
    use rustls::pki_types::PrivateKeyDer;
    use rustls::pki_types::pem::PemObject;
    PrivateKeyDer::from_pem_slice(pem.as_bytes())
        .map(|_| ())
        .map_err(|_| "Paste a PEM private key (-----BEGIN PRIVATE KEY-----), without a password.".to_owned())
}

/// Checks that a certificate and a key belong together (the key's public
/// part is the one in the first certificate).
pub fn check_identity(cert_pem: &str, key_pem: &str) -> Result<(), String> {
    use rustls::pki_types::pem::PemObject;
    use rustls::pki_types::{CertificateDer, PrivateKeyDer};
    let certs: Vec<CertificateDer<'static>> = CertificateDer::pem_slice_iter(cert_pem.as_bytes())
        .collect::<Result<_, _>>()
        .map_err(|_| "The client certificate could not be read.".to_owned())?;
    if certs.is_empty() {
        return Err("The client certificate could not be read.".to_owned());
    }
    let key = PrivateKeyDer::from_pem_slice(key_pem.as_bytes())
        .map_err(|_| "The private key could not be read.".to_owned())?;
    let provider = rustls::crypto::aws_lc_rs::default_provider();
    rustls::sign::CertifiedKey::from_der(certs, key, &provider)
        .map_err(|_| "This key does not belong to the client certificate.".to_owned())?
        .keys_match()
        .map_err(|_| "This key does not belong to the client certificate.".to_owned())?;
    ClientIdentity {
        cert_pem: cert_pem.to_owned(),
        key_pem: Zeroizing::new(key_pem.to_owned()),
    }
    .reqwest()
    .map(|_| ())
    .map_err(|e| e.to_string())
}

impl HttpRequest {
    /// A GET of `url` with the defaults.
    pub fn get(url: &str, timeout: Duration) -> Self {
        Self {
            url: url.to_owned(),
            method: "GET".to_owned(),
            headers: Vec::new(),
            body: None,
            follow_redirects: true,
            tls_verify: true,
            timeout,
            auth: None,
            identity: None,
        }
    }
}

/// What came back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpReport {
    /// Status code.
    pub status: u16,
    /// The URL that answered (after redirects).
    pub final_url: String,
    /// `Location` of a redirect that was not followed.
    pub location: Option<String>,
    /// Time to the last byte read (ms, whole).
    pub response_ms: u64,
    /// Bytes read (at most [`BODY_LIMIT`]).
    pub size: usize,
    /// The answer was longer than [`BODY_LIMIT`].
    pub truncated: bool,
    /// The answer (first [`BODY_LIMIT`] bytes).
    pub body: Vec<u8>,
    /// `Content-Type`, if any.
    pub content_type: Option<String>,
}

/// Why a request failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum HttpError {
    /// The request itself is wrong (URL, method, header).
    #[error("{0}")]
    Invalid(String),
    /// No answer in time.
    #[error("No answer within {0} seconds.")]
    Timeout(u64),
    /// Could not connect, or TLS failed.
    #[error("Could not connect: {0}")]
    Connect(String),
    /// Too many redirects.
    #[error("More than {MAX_REDIRECTS} redirects.")]
    Redirects,
    /// Anything else.
    #[error("The request failed: {0}")]
    Other(String),
}

/// The full error text, causes included (reqwest's own text is short).
fn chain(e: &dyn std::error::Error) -> String {
    let mut out = e.to_string();
    let mut src = e.source();
    while let Some(s) = src {
        let t = s.to_string();
        if !out.contains(&t) {
            out.push_str(": ");
            out.push_str(&t);
        }
        src = s.source();
    }
    out
}

/// Shared HTTP clients (one per verify/redirect choice), so connections
/// and TLS settings are reused across checks.
#[derive(Debug, Clone)]
pub struct HttpClient {
    clients: [Client; 4],
}

impl HttpClient {
    /// Builds the clients. Proxies from the environment are ignored:
    /// checks go straight to the target.
    pub fn new() -> Result<Self, HttpError> {
        let build = |verify: bool, follow: bool| {
            Self::builder(verify, follow)
                .build()
                .map_err(|e| HttpError::Other(chain(&e)))
        };
        Ok(Self {
            clients: [
                build(true, true)?,
                build(true, false)?,
                build(false, true)?,
                build(false, false)?,
            ],
        })
    }

    fn builder(verify: bool, follow: bool) -> reqwest::ClientBuilder {
        Client::builder()
            .user_agent(concat!("Sentinel/", env!("CARGO_PKG_VERSION"), " (monitoring)"))
            .no_proxy()
            .dns_resolver(ExactNames)
            .tls_danger_accept_invalid_certs(!verify)
            .redirect(if follow {
                redirect::Policy::limited(MAX_REDIRECTS)
            } else {
                redirect::Policy::none()
            })
            .pool_idle_timeout(Duration::from_secs(30))
    }

    fn client(&self, verify: bool, follow: bool) -> &Client {
        &self.clients[usize::from(!verify) * 2 + usize::from(!follow)]
    }

    /// Sends the request and reads the answer.
    pub async fn send(&self, req: &HttpRequest) -> Result<HttpReport, HttpError> {
        let url = reqwest::Url::parse(&req.url)
            .map_err(|e| HttpError::Invalid(format!("The URL is not valid: {e}.")))?;
        if !matches!(url.scheme(), "http" | "https") {
            return Err(HttpError::Invalid(
                "The URL must start with http:// or https://.".to_owned(),
            ));
        }
        let method = Method::from_bytes(req.method.to_ascii_uppercase().as_bytes())
            .map_err(|_| HttpError::Invalid(format!("{} is not an HTTP method.", req.method)))?;
        let mut headers = HeaderMap::new();
        for (k, v) in &req.headers {
            let name = HeaderName::from_bytes(k.as_bytes())
                .map_err(|_| HttpError::Invalid(format!("{k} is not a header name.")))?;
            let value = HeaderValue::from_str(v)
                .map_err(|_| HttpError::Invalid(format!("The value of {k} is not valid.")))?;
            headers.append(name, value);
        }
        if (req.auth.is_some() || req.identity.is_some()) && url.scheme() != "https" {
            return Err(HttpError::Invalid(
                "Sign-in is only sent over https://.".to_owned(),
            ));
        }
        // A client certificate needs its own client (not pooled with
        // other checks' connections).
        let own;
        let client = match &req.identity {
            Some(id) => {
                own = Self::builder(req.tls_verify, req.follow_redirects)
                    .identity(id.reqwest()?)
                    .pool_max_idle_per_host(0)
                    .build()
                    .map_err(|e| HttpError::Other(chain(&e)))?;
                &own
            }
            None => self.client(req.tls_verify, req.follow_redirects),
        };
        let mut builder = client.request(method, url).headers(headers).timeout(req.timeout);
        match &req.auth {
            Some(HttpAuth::Basic { username, password }) => {
                builder = builder.basic_auth(username, Some(password.as_str()));
            }
            Some(HttpAuth::Bearer(token)) => builder = builder.bearer_auth(token.as_str()),
            None => {}
        }
        if let Some(body) = &req.body {
            builder = builder.body(body.clone());
        }
        let start = Instant::now();
        let fail = |e: reqwest::Error| {
            if e.is_timeout() {
                HttpError::Timeout(req.timeout.as_secs().max(1))
            } else if e.is_redirect() {
                HttpError::Redirects
            } else if e.is_connect() {
                HttpError::Connect(
                    chain(&e)
                        .trim_start_matches("error sending request for url ")
                        .to_owned(),
                )
            } else {
                HttpError::Other(chain(&e))
            }
        };
        let mut res = builder.send().await.map_err(fail)?;
        let status = res.status().as_u16();
        let final_url = res.url().to_string();
        let location = res
            .headers()
            .get(reqwest::header::LOCATION)
            .and_then(|v| v.to_str().ok())
            .filter(|_| res.status().is_redirection())
            .map(str::to_owned);
        let content_type = res
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned);
        let mut body = Vec::new();
        let mut truncated = false;
        while let Some(chunk) = res.chunk().await.map_err(fail)? {
            let room = BODY_LIMIT - body.len();
            if chunk.len() > room {
                body.extend_from_slice(&chunk[..room]);
                truncated = true;
                break;
            }
            body.extend_from_slice(&chunk);
        }
        Ok(HttpReport {
            status,
            final_url,
            location,
            response_ms: millis(start.elapsed()).round() as u64,
            size: body.len(),
            truncated,
            body,
            content_type,
        })
    }
}

/// Finds a value by a simple path: `status`, `data.items[0].name`,
/// `$.a.b` (a leading `$` or `$.` is ignored). Keys with dots or brackets
/// are not supported.
pub fn json_path<'a>(value: &'a Value, path: &str) -> Option<&'a Value> {
    let path = path.trim();
    let path = path
        .strip_prefix("$.")
        .or_else(|| path.strip_prefix('$'))
        .unwrap_or(path);
    let mut here = value;
    for part in path.split('.').filter(|p| !p.is_empty()) {
        let (key, mut rest) = match part.find('[') {
            Some(i) => (&part[..i], &part[i..]),
            None => (part, ""),
        };
        if !key.is_empty() {
            here = here.get(key)?;
        }
        while let Some(stripped) = rest.strip_prefix('[') {
            let end = stripped.find(']')?;
            let index: usize = stripped[..end].trim().parse().ok()?;
            here = here.get(index)?;
            rest = &stripped[end + 1..];
        }
        if !rest.is_empty() {
            return None;
        }
    }
    Some(here)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    #[test]
    fn paths() {
        let v = json!({"status": "ok", "data": {"items": [{"name": "a"}, {"name": "b", "n": [1, 2]}]}});
        assert_eq!(json_path(&v, "status"), Some(&json!("ok")));
        assert_eq!(json_path(&v, "$.data.items[1].name"), Some(&json!("b")));
        assert_eq!(json_path(&v, "data.items[1].n[1]"), Some(&json!(2)));
        assert_eq!(json_path(&v, "$"), Some(&v));
        assert_eq!(json_path(&v, "data.items[5]"), None);
        assert_eq!(json_path(&v, "data.items[x]"), None);
        assert_eq!(json_path(&v, "nope"), None);
    }

    /// A tiny HTTP server: answers each path from `routes`.
    async fn server(routes: &'static [(&'static str, &'static str)]) -> std::io::Result<String> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let base = format!("http://{}", listener.local_addr()?);
        tokio::spawn(async move {
            while let Ok((mut s, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let mut buf = vec![0_u8; 4096];
                    let n = s.read(&mut buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]).to_string();
                    let path = req.split_whitespace().nth(1).unwrap_or("/").to_owned();
                    let reply = routes
                        .iter()
                        .find(|(p, _)| *p == path)
                        .map_or("HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\n\r\n", |(_, r)| *r);
                    if path == "/echo" {
                        let body = req.split("\r\n\r\n").nth(1).unwrap_or_default().to_owned();
                        let head = req
                            .lines()
                            .find(|l| l.to_ascii_lowercase().starts_with("x-probe:"))
                            .unwrap_or("")
                            .to_owned();
                        let text = format!("{head}|{body}");
                        let _ = s
                            .write_all(
                                format!("HTTP/1.1 200 OK\r\ncontent-length: {}\r\n\r\n{text}", text.len())
                                    .as_bytes(),
                            )
                            .await;
                    } else {
                        let _ = s.write_all(reply.as_bytes()).await;
                    }
                    let _ = s.shutdown().await;
                });
            }
        });
        Ok(base)
    }

    #[tokio::test]
    async fn requests_and_redirects() -> Result<(), Box<dyn std::error::Error>> {
        let base = server(&[
            ("/", "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: 16\r\n\r\n{\"status\":\"ok\"}\n"),
            ("/old", "HTTP/1.1 301 Moved\r\nlocation: /\r\ncontent-length: 0\r\n\r\n"),
            ("/loop", "HTTP/1.1 302 Found\r\nlocation: /loop\r\ncontent-length: 0\r\n\r\n"),
        ])
        .await?;
        let http = HttpClient::new()?;
        let t = Duration::from_secs(3);

        let r = http.send(&HttpRequest::get(&format!("{base}/"), t)).await?;
        assert_eq!(r.status, 200);
        assert_eq!(r.content_type.as_deref(), Some("application/json"));
        assert_eq!(r.body, b"{\"status\":\"ok\"}\n");

        let r = http.send(&HttpRequest::get(&format!("{base}/old"), t)).await?;
        assert_eq!(
            (r.status, r.final_url.as_str()),
            (200, format!("{base}/").as_str())
        );
        let mut no_follow = HttpRequest::get(&format!("{base}/old"), t);
        no_follow.follow_redirects = false;
        let r = http.send(&no_follow).await?;
        assert_eq!((r.status, r.location.as_deref()), (301, Some("/")));
        assert_eq!(
            http.send(&HttpRequest::get(&format!("{base}/loop"), t)).await,
            Err(HttpError::Redirects)
        );

        let mut post = HttpRequest::get(&format!("{base}/echo"), t);
        post.method = "post".to_owned();
        post.headers = vec![("X-Probe".to_owned(), "yes".to_owned())];
        post.body = Some("hello".to_owned());
        let r = http.send(&post).await?;
        assert_eq!(
            String::from_utf8_lossy(&r.body).to_ascii_lowercase(),
            "x-probe: yes|hello"
        );

        assert!(matches!(
            http.send(&HttpRequest::get("ftp://example.org", t)).await,
            Err(HttpError::Invalid(_))
        ));
        let mut bad = HttpRequest::get(&format!("{base}/"), t);
        bad.headers = vec![("Bad Header".to_owned(), "x".to_owned())];
        assert!(matches!(http.send(&bad).await, Err(HttpError::Invalid(_))));
        Ok(())
    }

    #[tokio::test]
    async fn failures() -> Result<(), Box<dyn std::error::Error>> {
        let http = HttpClient::new()?;
        let free = TcpListener::bind("127.0.0.1:0").await?.local_addr()?;
        let r = http
            .send(&HttpRequest::get(
                &format!("http://{free}/"),
                Duration::from_secs(2),
            ))
            .await;
        assert!(matches!(r, Err(HttpError::Connect(_))), "{r:?}");

        let quiet = TcpListener::bind("127.0.0.1:0").await?;
        let addr = quiet.local_addr()?;
        tokio::spawn(async move {
            let mut held = Vec::new();
            while let Ok((s, _)) = quiet.accept().await {
                held.push(s);
            }
        });
        let r = http
            .send(&HttpRequest::get(
                &format!("http://{addr}/"),
                Duration::from_millis(300),
            ))
            .await;
        assert_eq!(r, Err(HttpError::Timeout(1)));
        Ok(())
    }

    /// An HTTPS server (self-signed for 127.0.0.1) that answers with the
    /// Authorization header it got and whether a client certificate from
    /// `client_ca` was shown. With `client_ca`, one is required.
    async fn tls_server(
        client_ca: Option<CertificateDerOwned>,
    ) -> Result<String, Box<dyn std::error::Error>> {
        use std::sync::Arc;
        let cert = rcgen::generate_simple_self_signed(vec!["127.0.0.1".to_owned()])?;
        let der = rustls::pki_types::CertificateDer::from(cert.cert.der().to_vec());
        let key = rustls::pki_types::PrivateKeyDer::try_from(cert.signing_key.serialize_der())?;
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let builder = rustls::ServerConfig::builder_with_provider(provider.clone())
            .with_safe_default_protocol_versions()?;
        let config = match client_ca {
            Some(ca) => {
                let mut roots = rustls::RootCertStore::empty();
                roots.add(ca)?;
                let verifier =
                    rustls::server::WebPkiClientVerifier::builder_with_provider(Arc::new(roots), provider)
                        .build()?;
                builder.with_client_cert_verifier(verifier)
            }
            None => builder.with_no_client_auth(),
        }
        .with_single_cert(vec![der], key)?;
        let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(config));
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let base = format!("https://{}", listener.local_addr()?);
        tokio::spawn(async move {
            while let Ok((s, _)) = listener.accept().await {
                let acceptor = acceptor.clone();
                tokio::spawn(async move {
                    let Ok(mut tls) = acceptor.accept(s).await else {
                        return;
                    };
                    let shown = tls.get_ref().1.peer_certificates().is_some_and(|c| !c.is_empty());
                    let mut buf = vec![0_u8; 4096];
                    let n = tls.read(&mut buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]).to_string();
                    let auth = req
                        .lines()
                        .find_map(|l| l.strip_prefix("authorization: "))
                        .unwrap_or("none")
                        .to_owned();
                    let text = format!("{auth}|cert={shown}");
                    let _ = tls
                        .write_all(
                            format!("HTTP/1.1 200 OK\r\ncontent-length: {}\r\n\r\n{text}", text.len())
                                .as_bytes(),
                        )
                        .await;
                    let _ = tls.shutdown().await;
                });
            }
        });
        Ok(base)
    }

    type CertificateDerOwned = rustls::pki_types::CertificateDer<'static>;

    fn body(r: &HttpReport) -> String {
        String::from_utf8_lossy(&r.body).to_string()
    }

    #[tokio::test]
    async fn sign_in_is_sent_only_over_https() -> Result<(), Box<dyn std::error::Error>> {
        let client = HttpClient::new()?;
        let base = tls_server(None).await?;
        let mut req = HttpRequest::get(&format!("{base}/"), Duration::from_secs(3));
        req.tls_verify = false;
        assert_eq!(body(&client.send(&req).await?), "none|cert=false");
        req.auth = Some(HttpAuth::Basic {
            username: "monitor".to_owned(),
            password: Zeroizing::new("s3cret".to_owned()),
        });
        // base64("monitor:s3cret")
        assert_eq!(
            body(&client.send(&req).await?),
            "Basic bW9uaXRvcjpzM2NyZXQ=|cert=false"
        );
        req.auth = Some(HttpAuth::Bearer(Zeroizing::new("tok-123".to_owned())));
        assert_eq!(body(&client.send(&req).await?), "Bearer tok-123|cert=false");
        assert!(
            !format!("{req:?}").contains("tok-123"),
            "secrets stay out of Debug"
        );

        req.url = "http://127.0.0.1:9/".to_owned();
        assert!(matches!(client.send(&req).await, Err(HttpError::Invalid(_))));
        Ok(())
    }

    #[tokio::test]
    async fn client_certificates() -> Result<(), Box<dyn std::error::Error>> {
        use rcgen::{BasicConstraints, CertificateParams, IsCa, Issuer, KeyPair};
        let mut ca_params = CertificateParams::new(Vec::<String>::new())?;
        ca_params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        let ca_key = KeyPair::generate()?;
        let ca = ca_params.self_signed(&ca_key)?;
        let issuer = Issuer::new(ca_params, ca_key);
        let client_key = KeyPair::generate()?;
        let client_cert = CertificateParams::new(vec!["sentinel.example.org".to_owned()])?
            .signed_by(&client_key, &issuer)?;
        let (cert_pem, key_pem) = (client_cert.pem(), client_key.serialize_pem());

        assert_eq!(check_cert_pem(&cert_pem), Ok(()));
        assert!(check_cert_pem(&key_pem).is_err());
        assert!(check_cert_pem("hello").is_err());
        assert_eq!(check_key_pem(&key_pem), Ok(()));
        assert!(check_key_pem(&cert_pem).is_err());
        assert_eq!(check_identity(&cert_pem, &key_pem), Ok(()));
        let stranger = KeyPair::generate()?.serialize_pem();
        assert!(
            check_identity(&cert_pem, &stranger).is_err(),
            "a key from another pair"
        );

        let base = tls_server(Some(rustls::pki_types::CertificateDer::from(ca.der().to_vec()))).await?;
        let client = HttpClient::new()?;
        let mut req = HttpRequest::get(&format!("{base}/"), Duration::from_secs(3));
        req.tls_verify = false;
        // Without a certificate the server ends the handshake.
        assert!(client.send(&req).await.is_err());
        req.identity = Some(ClientIdentity {
            cert_pem,
            key_pem: Zeroizing::new(key_pem),
        });
        assert_eq!(body(&client.send(&req).await?), "none|cert=true");
        Ok(())
    }
}
