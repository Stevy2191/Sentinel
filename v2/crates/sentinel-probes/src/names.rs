//! Looking up names for checks that connect somewhere (ping, port,
//! website, certificate, RDAP and WHOIS).
//!
//! The system resolver adds the server's search domains to a name that has
//! no address of its own. With a wildcard record in that domain, a check of
//! `example.org` would quietly test `example.org.example.org` and report it
//! as up. So a name with a dot is looked up exactly as written; only a short
//! name such as `nas` gets the search domains.

use std::io;
use std::net::{IpAddr, SocketAddr};

use reqwest::dns::{Addrs, Name, Resolve, Resolving};

const HOSTS_FILE: &str = "/etc/hosts";

/// All addresses of `name` (an IP address passes through).
pub async fn lookup(name: &str) -> io::Result<Vec<IpAddr>> {
    if let Ok(ip) = name.parse::<IpAddr>() {
        return Ok(vec![ip]);
    }
    let Some(absolute) = absolute(name) else {
        return system(name).await;
    };
    // The final dot also hides the name from the hosts file (glibc
    // compares the text), so that is read first, as the system would.
    if let Ok(hosts) = tokio::fs::read_to_string(HOSTS_FILE).await {
        let found = in_hosts(&hosts, name);
        if !found.is_empty() {
            return Ok(found);
        }
    }
    system(&absolute).await
}

async fn system(name: &str) -> io::Result<Vec<IpAddr>> {
    Ok(tokio::net::lookup_host((name, 0))
        .await?
        .map(|a| a.ip())
        .collect())
}

/// `name` with a final dot, which turns search domains off; `None` when it
/// is a short name, or already ends with a dot.
fn absolute(name: &str) -> Option<String> {
    (name.contains('.') && !name.ends_with('.')).then(|| format!("{name}."))
}

/// The addresses a hosts file gives `name`.
fn in_hosts(hosts: &str, name: &str) -> Vec<IpAddr> {
    hosts
        .lines()
        .filter_map(|line| {
            let mut words = line.split('#').next()?.split_whitespace();
            let ip = words.next()?.parse().ok()?;
            words.any(|w| w.eq_ignore_ascii_case(name)).then_some(ip)
        })
        .collect()
}

/// [`lookup`] for reqwest clients, so redirects follow the same rule.
#[derive(Debug, Clone, Copy)]
pub struct ExactNames;

impl Resolve for ExactNames {
    fn resolve(&self, name: Name) -> Resolving {
        Box::pin(async move {
            let found = lookup(name.as_str()).await?;
            // Port 0: reqwest fills in the URL's port.
            let addrs: Addrs = Box::new(found.into_iter().map(|ip| SocketAddr::new(ip, 0)));
            Ok(addrs)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_short_names_get_search_domains() {
        assert_eq!(absolute("example.org").as_deref(), Some("example.org."));
        assert_eq!(absolute("www.example.org").as_deref(), Some("www.example.org."));
        assert_eq!(absolute("example.org."), None);
        assert_eq!(absolute("nas"), None);
    }

    #[test]
    fn the_hosts_file_still_counts() {
        let hosts = "127.0.0.1 localhost\n\
                     # 10.20.0.8 web.example.org\n\
                     10.20.0.9\tweb.example.org web # the web server\n\
                     2001:db8::9 Web.Example.org\n\
                     not-an-address web.example.org\n";
        let want: Vec<IpAddr> = ["10.20.0.9", "2001:db8::9"]
            .iter()
            .filter_map(|a| a.parse().ok())
            .collect();
        assert_eq!(in_hosts(hosts, "web.example.org"), want);
        assert!(in_hosts(hosts, "example.org").is_empty());
    }
}
