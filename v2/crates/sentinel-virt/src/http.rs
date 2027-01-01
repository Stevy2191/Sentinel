//! Asking a hypervisor something, always over HTTPS: whoever has the token can
//! read the whole cluster.

use std::collections::BTreeSet;
use std::sync::PoisonError;
use std::time::Duration;

use reqwest::header::{ACCEPT, AUTHORIZATION, HeaderMap, HeaderValue};
use reqwest::{Url, redirect};
use sentinel_probes::names::ExactNames;
use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::tls::{self, Fingerprint, Refused};
use crate::{Login, VirtError};

/// Longest answer that is read. A cluster with thousands of machines says
/// about 2 MiB at once.
const MAX_BODY: usize = 16 * 1024 * 1024;
/// Longest wait for one answer.
const WAIT: Duration = Duration::from_secs(10);

/// The address of a hypervisor: `https://pve-01.example.org:8006`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Address(Url);

impl Address {
    /// Reads what a person entered. Without a port it is `port`.
    pub fn parse(text: &str, port: u16) -> Result<Self, String> {
        let text = text.trim();
        let url = Url::parse(text).ok();
        let url = url.filter(|u| matches!(u.scheme(), "http" | "https") && u.host_str().is_some());
        let mut url = url.ok_or("Enter an address that starts with https://.")?;
        if url.scheme() != "https" {
            return Err("Use https://, so that nobody on the way can read the token.".to_owned());
        }
        if !url.username().is_empty() || url.password().is_some() {
            return Err("Leave the user name and password out of the address.".to_owned());
        }
        // Somebody behind a proxy writes the :443 that `Url` leaves out.
        let says_443 = text.split('/').nth(2).is_some_and(|at| at.ends_with(":443"));
        if url.port().is_none() && !says_443 {
            let _ = url.set_port(Some(port));
        }
        url.set_query(None);
        url.set_fragment(None);
        url.set_path("");
        Ok(Self(url))
    }

    /// The server a token belongs to: name and port.
    pub fn server(&self) -> String {
        self.0.origin().ascii_serialization()
    }

    /// The same port at another node.
    pub fn at(&self, ip: std::net::IpAddr) -> Self {
        let mut url = self.0.clone();
        let _ = url.set_ip_host(ip);
        Self(url)
    }

    /// Its name or IP address.
    pub fn host(&self) -> &str {
        let host = self.0.host_str().unwrap_or_default();
        host.trim_start_matches('[').trim_end_matches(']')
    }
}

impl std::fmt::Display for Address {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.server())
    }
}

/// Asks one cluster. It keeps its connections; the certificates it believes
/// are fixed.
#[derive(Clone)]
pub struct Client {
    http: reqwest::Client,
    refused: Refused,
}

impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Client")
    }
}

/// Every answer of Proxmox is in `data`.
#[derive(Deserialize)]
struct Data<T> {
    data: T,
}

impl Client {
    /// One that believes these certificates, and those the system does.
    pub fn new(pinned: BTreeSet<Fingerprint>) -> Result<Self, VirtError> {
        let refused = Refused::default();
        let config = tls::config(pinned, refused.clone()).map_err(VirtError::Quiet)?;
        let http = reqwest::Client::builder()
            .user_agent(concat!("Sentinel/", env!("CARGO_PKG_VERSION"), " (monitoring)"))
            .tls_backend_preconfigured(config)
            .dns_resolver(ExactNames)
            .no_proxy()
            // The token is for this server, and no other.
            .redirect(redirect::Policy::none())
            .connect_timeout(Duration::from_secs(5))
            .timeout(WAIT)
            .pool_idle_timeout(Duration::from_secs(90))
            .build()
            .map_err(|e| VirtError::Quiet(why(&e)))?;
        Ok(Self { http, refused })
    }

    /// Reads `path` below the API of Proxmox.
    pub(crate) async fn get<T: DeserializeOwned>(
        &self,
        address: &Address,
        login: &Login,
        path: &[&str],
        query: &[(&str, &str)],
    ) -> Result<T, VirtError> {
        let mut url = address.0.clone();
        if let Ok(mut parts) = url.path_segments_mut() {
            // Names of nodes come from outside: this escapes them.
            parts.clear().extend(["api2", "json"]).extend(path);
        }
        if !query.is_empty() {
            url.query_pairs_mut().extend_pairs(query);
        }
        let key = zeroize::Zeroizing::new(format!("PVEAPIToken={}={}", login.id, login.secret.as_str()));
        let mut key = HeaderValue::from_str(&key)
            .map_err(|_| VirtError::Address("The token has characters that no token has.".to_owned()))?;
        key.set_sensitive(true);
        let mut headers = HeaderMap::new();
        headers.insert(AUTHORIZATION, key);
        headers.insert(ACCEPT, HeaderValue::from_static("application/json"));
        self.refused.lock().unwrap_or_else(PoisonError::into_inner).take();
        let sent = self.http.get(url).headers(headers).send().await;
        let quiet = |e: reqwest::Error| VirtError::Quiet(why(&e));
        let mut answer = match sent {
            Ok(answer) => answer,
            Err(e) => {
                let cert = self.refused.lock().unwrap_or_else(PoisonError::into_inner).take();
                return Err(cert.map_or_else(|| quiet(e), |c| VirtError::Certificate(Box::new(c))));
            }
        };
        match answer.status().as_u16() {
            200 => {}
            300..=399 => {
                return Err(VirtError::Odd(
                    "It sends us to another address. Enter that one instead.".to_owned(),
                ));
            }
            401 => return Err(VirtError::Refused),
            403 => return Err(VirtError::Forbidden),
            404 | 501 => return Err(VirtError::Missing),
            other => return Err(VirtError::Status(other)),
        }
        let mut body = Vec::new();
        while let Some(chunk) = answer.chunk().await.map_err(quiet)? {
            if body.len() + chunk.len() > MAX_BODY {
                return Err(VirtError::Odd("Its answer is too long.".to_owned()));
            }
            body.extend_from_slice(&chunk);
        }
        serde_json::from_slice::<Data<T>>(&body)
            .map(|d| d.data)
            .map_err(|_| VirtError::Odd("Its answer is not what Proxmox says.".to_owned()))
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
    let text = text.split(" for url (").next().unwrap_or_default();
    text.trim_end_matches('.').to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_read_as_people_write_them() {
        let read = |text: &str| Address::parse(text, 8006).map(|a| a.to_string());
        let is = |text: &str, want: &str| assert_eq!(read(text).as_deref(), Ok(want), "{text}");
        is("https://pve-01.example.org", "https://pve-01.example.org:8006");
        is(" https://10.20.0.5:8006/#v1:0:18 ", "https://10.20.0.5:8006");
        // Behind a proxy.
        is("https://pve.example.org:443/", "https://pve.example.org");
        is("https://[fd00::5]", "https://[fd00::5]:8006");
        for wrong in [
            "pve-01",
            "http://10.20.0.5:8006",
            "ftp://x",
            "https://me:pw@pve-01",
        ] {
            assert!(read(wrong).is_err(), "{wrong}");
        }
        let a = Address::parse("https://pve-01.example.org", 8006).unwrap_or_else(|e| panic!("{e}"));
        let b = a.at([10, 20, 0, 6].into());
        assert_eq!(
            (b.to_string().as_str(), b.host()),
            ("https://10.20.0.6:8006", "10.20.0.6")
        );
    }
}
