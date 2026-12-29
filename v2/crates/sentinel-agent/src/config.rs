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
    #[serde(default)]
    proxy: Option<String>,
    #[serde(default)]
    docker: bool,
    #[serde(default)]
    logs: Vec<PathBuf>,
}

/// What `agent.toml` says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    /// The server's address, without a slash at the end.
    pub server: String,
    /// Where messages go.
    pub url: String,
    /// `http://proxy.example.org:3128`, when the server is only reached
    /// through one.
    pub proxy: Option<String>,
    /// Whether it may ask Docker about containers.
    pub docker: bool,
    /// Folders in which it may search log files.
    pub logs: Vec<PathBuf>,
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

    pub fn parse(text: &str) -> Result<Self, String> {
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
        let proxy = file.proxy.map(|p| p.trim().to_owned()).filter(|p| !p.is_empty());
        if let Some(proxy) = &proxy
            && ureq::Proxy::new(proxy).is_err()
        {
            return Err("proxy must be an address such as http://proxy.example.org:3128".to_owned());
        }
        Ok(Self {
            url: format!("{server}/api/v2/agent"),
            server: server.to_owned(),
            proxy,
            docker: file.docker,
            logs: file.logs,
        })
    }

    /// The text of `agent.toml` that says this.
    pub fn text(&self) -> String {
        // TOML quotes a text as JSON does.
        let quoted = |text: &str| serde_json::Value::from(text).to_string();
        let mut text = format!(
            "# Where the Sentinel agent reports to. Everything else is set in Sentinel.\nserver = {}\n",
            quoted(&self.server)
        );
        if let Some(proxy) = &self.proxy {
            text.push_str(&format!("proxy = {}\n", quoted(proxy)));
        }
        if self.docker {
            text.push_str("# Whether it asks Docker about containers.\ndocker = true\n");
        }
        if !self.logs.is_empty() {
            let all: Vec<String> = self.logs.iter().map(|f| quoted(&f.to_string_lossy())).collect();
            let all = all.join(", ");
            text.push_str(&format!(
                "# Folders in which it may read log files.\nlogs = [{all}]\n"
            ));
        }
        text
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
    fn what_is_written_can_be_read() -> Result<(), String> {
        let text = "server = 'https://sentinel.example.org/'\nproxy = 'http://proxy.example.org:3128'\nlogs = ['/var/log', 'D:\\Logs']";
        let config = Config::parse(text)?;
        assert_eq!(config.server, "https://sentinel.example.org");
        assert_eq!(config.logs.len(), 2);
        assert_eq!(Config::parse(&config.text())?, config);
        assert!(Config::parse("server = 'https://example.org'\nproxy = 'ftp://x'").is_err());
        Ok(())
    }

    #[test]
    fn a_misspelled_setting_is_an_error() {
        assert!(Config::parse("sever = \"https://example.org\"").is_err());
        assert!(Config::parse("server = \"https://example.org\"\nother = 1").is_err());
    }
}
