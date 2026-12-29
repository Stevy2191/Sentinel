//! Asking a server something. A key may go over `http://` only inside a
//! private network: the name is looked up when connecting, and addresses on
//! the internet are left out.

use std::io;
use std::net::{IpAddr, Ipv6Addr, SocketAddr};
use std::time::Duration;

use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use reqwest::header::{ACCEPT, HeaderMap, HeaderValue};
use reqwest::{Url, redirect};
use sentinel_probes::names::{ExactNames, lookup};
use serde::de::DeserializeOwned;

use crate::MediaError;

/// Longest answer that is read.
const MAX_BODY: usize = 4 * 1024 * 1024;
/// Longest wait for one answer.
const WAIT: Duration = Duration::from_secs(10);
/// What people are told when the key would cross the internet in the open.
const NEEDS_HTTPS: &str =
    "This address is on the internet, and without https:// others could read the key. Use https://.";

/// The address of a media server: `https://media.example.org`, with a port or
/// a path if it needs one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Address(Url);

impl Address {
    /// Reads what a person entered.
    pub fn parse(text: &str) -> Result<Self, String> {
        let url = Url::parse(text.trim()).ok();
        let url = url.filter(|u| matches!(u.scheme(), "http" | "https") && u.host_str().is_some());
        let mut url = url.ok_or("Enter an address that starts with https:// or http://.")?;
        if !url.username().is_empty() || url.password().is_some() {
            return Err("Leave the user name and password out of the address.".to_owned());
        }
        url.set_query(None);
        url.set_fragment(None);
        // People copy it from their browser.
        let path = url.path().trim_end_matches('/').to_owned();
        url.set_path(&path);
        if url.scheme() == "http" && literal(&url).is_some_and(|ip| !private(ip)) {
            return Err(NEEDS_HTTPS.to_owned());
        }
        Ok(Self(url))
    }

    /// The key goes there in the open.
    pub fn in_the_open(&self) -> bool {
        self.0.scheme() == "http"
    }

    /// The server a key belongs to: scheme, name and port.
    pub fn server(&self) -> String {
        self.0.origin().ascii_serialization()
    }

    fn at(&self, path: &str) -> Result<Url, MediaError> {
        let base = self.0.as_str().trim_end_matches('/');
        Url::parse(&format!("{base}/{path}"))
            .map_err(|_| MediaError::Address("This is not an address.".into()))
    }
}

impl std::fmt::Display for Address {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0.as_str().trim_end_matches('/'))
    }
}

/// The IP address in a URL without a name.
fn literal(url: &Url) -> Option<IpAddr> {
    let host = url.host_str()?;
    host.trim_start_matches('[').trim_end_matches(']').parse().ok()
}

/// An address that is not on the internet. `100.64.0.0/10` is what private
/// networks between homes use, such as Tailscale.
fn private(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(a) => {
            let [first, second, ..] = a.octets();
            a.is_private() || a.is_loopback() || (first == 100 && (64..128).contains(&second))
        }
        IpAddr::V6(a) => a == Ipv6Addr::LOCALHOST || a.is_unique_local(),
    }
}

/// Finds only addresses that are not on the internet.
#[derive(Debug, Clone, Copy)]
struct Nearby;

impl Resolve for Nearby {
    fn resolve(&self, name: Name) -> Resolving {
        Box::pin(async move {
            let mut found = lookup(name.as_str()).await?;
            found.retain(|ip| private(*ip));
            if found.is_empty() {
                return Err(io::Error::new(io::ErrorKind::PermissionDenied, NEEDS_HTTPS).into());
            }
            let all: Addrs = Box::new(found.into_iter().map(|ip| SocketAddr::new(ip, 0)));
            Ok(all)
        })
    }
}

/// Asks media servers. Clones share their connections.
#[derive(Debug, Clone)]
pub struct Client {
    checked: reqwest::Client,
    unchecked: reqwest::Client,
    nearby: reqwest::Client,
}

impl Client {
    /// With connections of its own.
    pub fn new() -> Result<Self, MediaError> {
        let base = || {
            reqwest::Client::builder()
                .user_agent(concat!("Sentinel/", env!("CARGO_PKG_VERSION"), " (monitoring)"))
                .no_proxy()
                // The key is for this server, and no other.
                .redirect(redirect::Policy::none())
                .connect_timeout(Duration::from_secs(5))
                .timeout(WAIT)
                .pool_idle_timeout(Duration::from_secs(90))
        };
        let build = |b: reqwest::ClientBuilder| b.build().map_err(|e| MediaError::Quiet(why(&e)));
        Ok(Self {
            checked: build(base().dns_resolver(ExactNames))?,
            unchecked: build(
                base()
                    .dns_resolver(ExactNames)
                    .tls_danger_accept_invalid_certs(true),
            )?,
            nearby: build(base().dns_resolver(Nearby))?,
        })
    }

    /// Reads one thing. `key` is the header that lets us in.
    pub(crate) async fn get<T: DeserializeOwned>(
        &self,
        server: &crate::Server,
        path: &str,
        (header, key): (&'static str, &str),
    ) -> Result<T, MediaError> {
        let url = server.address.at(path)?;
        let mut key = HeaderValue::from_str(key)
            .map_err(|_| MediaError::Address("The key has characters that no key has.".to_owned()))?;
        key.set_sensitive(true);
        let mut headers = HeaderMap::new();
        headers.insert(header, key);
        headers.insert(ACCEPT, HeaderValue::from_static("application/json"));
        let client = match (server.address.in_the_open(), server.tls_verify) {
            (true, _) => &self.nearby,
            (false, true) => &self.checked,
            (false, false) => &self.unchecked,
        };
        let quiet = |e: reqwest::Error| MediaError::Quiet(why(&e));
        let mut answer = client.get(url).headers(headers).send().await.map_err(quiet)?;
        let status = answer.status();
        match status.as_u16() {
            200 => {}
            300..=399 => {
                return Err(MediaError::Odd(
                    "It sends us to another address. Enter that one instead.".to_owned(),
                ));
            }
            401 => return Err(MediaError::Refused),
            403 => return Err(MediaError::Forbidden),
            404 | 405 | 410 => return Err(MediaError::Missing),
            other => return Err(MediaError::Status(other)),
        }
        let mut body = Vec::new();
        while let Some(chunk) = answer.chunk().await.map_err(quiet)? {
            if body.len() + chunk.len() > MAX_BODY {
                return Err(MediaError::Odd("Its answer is too long.".to_owned()));
            }
            body.extend_from_slice(&chunk);
        }
        serde_json::from_slice(&body)
            .map_err(|_| MediaError::Odd("Its answer is not what this media server says.".to_owned()))
    }
}

/// Why there was no answer, in the words of the innermost error, which are
/// the ones that help.
fn why(e: &reqwest::Error) -> String {
    if e.is_timeout() {
        return "it took too long".to_owned();
    }
    let mut inner: &dyn std::error::Error = e;
    while let Some(source) = inner.source() {
        inner = source;
    }
    let text = inner.to_string();
    // reqwest names the address, which is said elsewhere.
    text.split(" for url (")
        .next()
        .unwrap_or_default()
        .trim_end_matches('.')
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_read_as_people_write_them() {
        let read = |text: &str| Address::parse(text).map(|a| a.to_string());
        assert_eq!(
            read(" https://media.example.org/ ").as_deref(),
            Ok("https://media.example.org")
        );
        assert_eq!(
            read("http://10.20.0.8:8096/web/?a=1#home").as_deref(),
            Ok("http://10.20.0.8:8096/web")
        );
        assert!(read("media.example.org").is_err());
        assert!(read("ftp://media.example.org").is_err());
        assert!(read("https://me:secret@media.example.org").is_err());
        let a = Address::parse("https://media.example.org/silo").unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(a.server(), "https://media.example.org");
        assert_eq!(
            a.at("api/v2/x?y=1").map(String::from).as_deref(),
            Ok("https://media.example.org/silo/api/v2/x?y=1")
        );
    }

    #[test]
    fn a_key_crosses_the_internet_only_with_https() {
        for near in [
            "http://10.20.0.8",
            "http://192.168.1.5:32400",
            "http://100.100.1.1",
            "http://[fd00::5]:8096",
            "http://127.0.0.1",
            // By name it is found out when connecting.
            "http://media.example.org",
        ] {
            assert!(Address::parse(near).is_ok(), "{near}");
        }
        for far in [
            "http://203.0.113.5",
            "http://[2001:db8::5]",
            "http://[::ffff:203.0.113.5]",
        ] {
            assert!(Address::parse(far).is_err(), "{far}");
            assert!(Address::parse(&far.replace("http:", "https:")).is_ok());
        }
    }

    #[tokio::test]
    async fn names_on_the_internet_are_not_used_without_https() {
        use std::str::FromStr;
        let name = |n: &str| Name::from_str(n).unwrap_or_else(|e| panic!("{e}"));
        assert!(Nearby.resolve(name("localhost")).await.is_ok());
        let refused = Nearby
            .resolve(name("203.0.113.5"))
            .await
            .err()
            .map(|e| e.to_string());
        assert_eq!(refused.as_deref(), Some(NEEDS_HTTPS));
    }
}
