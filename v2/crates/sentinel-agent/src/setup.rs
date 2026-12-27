//! `sentinel-agent setup`: says to which server this host reports. The
//! installer runs it as root; so can whoever installs the package by other
//! means.

use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::Path;

use anyhow::{Context, bail};
use sentinel_core::agent::token::InstallToken;

use crate::config::{Config, Paths};
use crate::files::write_private;
use crate::identity;

/// Writes `agent.toml` and the token. Without a token the agent keeps the
/// server that it knows.
pub fn setup(paths: &Paths, server: &str, token: Option<&str>, proxy: Option<&str>) -> anyhow::Result<()> {
    let wanted = Config {
        server: server.to_owned(),
        url: String::new(),
        proxy: proxy.map(str::to_owned),
    };
    let config = Config::parse(&wanted.text()).map_err(anyhow::Error::msg)?;
    if let Some(token) = token {
        token.parse::<InstallToken>().context("the token is wrong")?;
    } else if !identity::knows_a_server(&paths.state) {
        bail!("this host needs an install token: make one in Sentinel, with Add host");
    }
    let folder = paths.config.parent().unwrap_or(Path::new("/"));
    std::fs::create_dir_all(folder).with_context(|| format!("{} cannot be made", folder.display()))?;
    std::fs::write(&paths.config, config.text())
        .and_then(|()| std::fs::set_permissions(&paths.config, PermissionsExt::from_mode(0o644)))
        .with_context(|| format!("{} cannot be written; use sudo", paths.config.display()))?;
    if let Some(token) = token {
        // The package made this folder, and it belongs to the agent's user.
        let owner = std::fs::metadata(&paths.state)
            .with_context(|| format!("{} is not there; install the package", paths.state.display()))?;
        let file = paths.state.join(identity::TOKEN);
        write_private(&file, token.trim().as_bytes())
            .and_then(|()| std::os::unix::fs::chown(&file, Some(owner.uid()), Some(owner.gid())))
            .with_context(|| format!("{} cannot be written; use sudo", file.display()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use sentinel_core::agent::frame::KeyPair;

    #[test]
    fn it_writes_what_the_agent_reads() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let paths = Paths {
            config: dir.path().join("etc/agent.toml"),
            state: dir.path().join("state"),
        };
        std::fs::create_dir(&paths.state)?;
        let token = InstallToken::generate(KeyPair::generate()?.public())?.text();
        let server = "https://sentinel.example.org";
        assert!(setup(&paths, server, None, None).is_err(), "it needs a token");
        assert!(setup(&paths, server, Some(&token[..20]), None).is_err());
        assert!(setup(&paths, "http://sentinel.example.org", Some(&token), None).is_err());
        assert!(!paths.config.exists());

        setup(
            &paths,
            server,
            Some(&token),
            Some("http://proxy.example.org:3128"),
        )?;
        let config = Config::read(&paths.config)?;
        assert_eq!(config.proxy.as_deref(), Some("http://proxy.example.org:3128"));
        let me = identity::Identity::open(&paths.state)?;
        assert!(me.token.is_some());

        // Later, with a new address and no token.
        setup(&paths, "https://new.example.org", None, None)?;
        assert_eq!(Config::read(&paths.config)?.server, "https://new.example.org");
        Ok(())
    }
}
