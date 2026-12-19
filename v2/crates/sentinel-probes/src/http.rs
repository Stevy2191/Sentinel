//! HTTP(S): one request, the status, the time it took, and up to 1 MiB of
//! the answer for keyword and JSON checks. Judging the answer (accepted
//! status codes, keyword, JSON path, time limits) is the server's job.

use std::time::{Duration, Instant};

use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use reqwest::{Client, Method, redirect};
use serde_json::Value;

use crate::millis;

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
            Client::builder()
                .user_agent(concat!("Sentinel/", env!("CARGO_PKG_VERSION"), " (monitoring)"))
                .no_proxy()
                .tls_danger_accept_invalid_certs(!verify)
                .redirect(if follow {
                    redirect::Policy::limited(MAX_REDIRECTS)
                } else {
                    redirect::Policy::none()
                })
                .pool_idle_timeout(Duration::from_secs(30))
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
        let mut builder = self
            .client(req.tls_verify, req.follow_redirects)
            .request(method, url)
            .headers(headers)
            .timeout(req.timeout);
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
}
