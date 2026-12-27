//! The agent's settings on its host: which server, and where its files are.
//! Everything else is set in Sentinel.

use std::path::{Path, PathBuf};

use serde::Deserialize;

/// Where the settings and the agent's own files are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    /// `agent.toml`.
    pub config: PathBuf,
    /// The key, and later what waits to be sent.
    pub state: PathBuf,
}

impl Paths {
    #[cfg(not(windows))]
    pub fn usual() -> Self {
        Self {
            config: "/etc/sentinel-agent/agent.toml".into(),
            state: "/var/lib/sentinel-agent".into(),
        }
    }

    #[cfg(windows)]
    pub fn usual() -> Self {
        let data = std::env::var_os("ProgramData").unwrap_or_else(|| r"C:\ProgramData".into());
        let home = PathBuf::from(data).join("Sentinel Agent");
        Self {
            config: home.join("agent.toml"),
            state: home.join("state"),
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    server: String,
}

/// What `agent.toml` says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    /// Where messages go.
    pub url: String,
}

/// Why the settings cannot be used, in words for whoever reads the log.
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("{0} cannot be read: {1}")]
    Read(PathBuf, std::io::Error),
    #[error("{0} has a mistake: {1}")]
    Wrong(PathBuf, String),
}

impl Config {
    pub fn read(path: &Path) -> Result<Self, ConfigError> {
        let text = std::fs::read_to_string(path).map_err(|e| ConfigError::Read(path.into(), e))?;
        Self::parse(&text).map_err(|e| ConfigError::Wrong(path.into(), e))
    }

    fn parse(text: &str) -> Result<Self, String> {
        let file: File = toml::from_str(text).map_err(|e| e.message().to_owned())?;
        let server = file.server.trim().trim_end_matches('/');
        let host = match server.split_once("://") {
            Some(("https", host)) => host,
            // To try things out on one machine.
            Some(("http", host)) if local(host) => host,
            _ => return Err("server must be an address such as https://sentinel.example.org".to_owned()),
        };
        if host.is_empty() || host.contains(['@', '?', '#', ' ']) {
            return Err(format!("{server} is not the address of a server"));
        }
        Ok(Self {
            url: format!("{server}/api/v2/agent"),
        })
    }
}

fn local(host: &str) -> bool {
    ["127.0.0.1", "localhost", "[::1]"].iter().any(|name| {
        host.strip_prefix(name)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with([':', '/']))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(server: &str) -> Option<String> {
        Config::parse(&format!("server = \"{server}\""))
            .ok()
            .map(|c| c.url)
    }

    #[test]
    fn only_https_except_on_the_same_machine() {
        let there = Some("https://sentinel.example.org/api/v2/agent".to_owned());
        assert_eq!(url("https://sentinel.example.org"), there);
        assert_eq!(url(" https://sentinel.example.org/ "), there);
        assert!(url("https://example.org/sentinel").is_some());
        assert!(url("http://127.0.0.1:8080").is_some());
        for wrong in [
            "http://sentinel.example.org",
            "http://localhost.example.org",
            "http://127.0.0.1@example.org",
            "sentinel.example.org",
            "https://",
            "https://user@example.org",
            "",
        ] {
            assert_eq!(url(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn a_misspelled_setting_is_an_error() {
        assert!(Config::parse("sever = \"https://example.org\"").is_err());
        assert!(Config::parse("server = \"https://example.org\"\nother = 1").is_err());
    }
}
