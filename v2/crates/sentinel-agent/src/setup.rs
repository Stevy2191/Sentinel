//! `sentinel-agent setup`: says to which server this host reports. The
//! installer runs it as root; so can whoever installs the package by other
//! means.

use std::path::{Path, PathBuf};

use anyhow::{Context, bail};
use sentinel_core::agent::token::InstallToken;

use crate::config::{Config, Paths};
use crate::files::write_private;
use crate::identity;

/// Writes `agent.toml` and the token. Without a token the agent keeps the
/// server that it knows.
pub fn setup(paths: &Paths, server: &str, token: Option<&str>, proxy: Option<&str>) -> anyhow::Result<()> {
    let before = Config::read(&paths.config).ok();
    let wanted = Config {
        server: server.to_owned(),
        url: String::new(),
        proxy: proxy.map(str::to_owned),
        // What was turned on stays on.
        docker: before.as_ref().is_some_and(|c| c.docker),
        logs: before.map(|c| c.logs).unwrap_or_default(),
    };
    let config = Config::parse(&wanted.text()).map_err(anyhow::Error::msg)?;
    if let Some(token) = token {
        token.parse::<InstallToken>().context("the token is wrong")?;
    } else if !identity::knows_a_server(&paths.state) {
        bail!("this host needs an install token: make one in Sentinel, with Add host");
    }
    let folder = paths.config.parent().unwrap_or(Path::new("/"));
    folders(folder, &paths.state)?;
    write_config(&paths.config, &config.text())
        .with_context(|| format!("{} cannot be written; {AS_ROOT}", paths.config.display()))?;
    if let Some(token) = token {
        let file = paths.state.join(identity::TOKEN);
        write_private(&file, token.trim().as_bytes())
            .and_then(|()| give_to_agent(&file, &paths.state))
            .with_context(|| format!("{} cannot be written; {AS_ROOT}", file.display()))?;
    }
    Ok(())
}

/// Turns containers on or off, in `agent.toml`.
#[cfg(unix)]
pub fn docker(paths: &Paths, on: bool) -> anyhow::Result<()> {
    let mut config = Config::read(&paths.config)?;
    config.docker = on;
    write_config(&paths.config, &config.text())
        .with_context(|| format!("{} cannot be written; {AS_ROOT}", paths.config.display()))
}

/// Lets the agent search log files in a folder, or no longer. Gives the
/// folder as it is written down.
pub fn logs(paths: &Paths, folder: &Path, allow: bool) -> anyhow::Result<PathBuf> {
    let mut config = Config::read(&paths.config)?;
    let folder = if allow {
        if !folder.is_dir() {
            bail!("{} is not a folder on this server", folder.display());
        }
        std::path::absolute(folder)?
    } else {
        let folder = std::path::absolute(folder)?;
        if !config.logs.contains(&folder) {
            bail!("{} was not allowed", folder.display());
        }
        folder
    };
    config.logs.retain(|f| *f != folder);
    if allow {
        config.logs.push(folder.clone());
    }
    write_config(&paths.config, &config.text())
        .with_context(|| format!("{} cannot be written; {AS_ROOT}", paths.config.display()))?;
    Ok(folder)
}

#[cfg(unix)]
pub(crate) use unix::AS_ROOT;
#[cfg(windows)]
pub(crate) use windows::AS_ROOT;
#[cfg(windows)]
pub use windows::service_rights;

#[cfg(unix)]
use unix::{folders, give_to_agent, write_config};
#[cfg(windows)]
use windows::{folders, give_to_agent, write_config};

#[cfg(unix)]
mod unix {
    use std::io;
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    use std::path::Path;

    use anyhow::{Context, bail};

    pub const AS_ROOT: &str = "use sudo";

    pub fn folders(settings: &Path, state: &Path) -> anyhow::Result<()> {
        std::fs::create_dir_all(settings)
            .with_context(|| format!("{} cannot be made", settings.display()))?;
        if !state.is_dir() {
            bail!("{} is not there; install the package", state.display());
        }
        Ok(())
    }

    pub fn write_config(file: &Path, text: &str) -> io::Result<()> {
        std::fs::write(file, text)?;
        std::fs::set_permissions(file, PermissionsExt::from_mode(0o644))
    }

    /// The package made the state folder, and it belongs to the agent's user.
    pub fn give_to_agent(file: &Path, state: &Path) -> io::Result<()> {
        let owner = std::fs::metadata(state)?;
        std::os::unix::fs::chown(file, Some(owner.uid()), Some(owner.gid()))
    }
}

#[cfg(windows)]
mod windows {
    use std::io;
    use std::path::Path;
    use std::time::Duration;

    use anyhow::Context;
    use sentinel_winapi::{private_folder, service};

    pub const AS_ROOT: &str = "run it as an administrator";

    /// Belongs to the administrators; only they and the system may do all.
    const OURS: &str = "O:BAD:PAI(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)";
    /// `NT SERVICE\SentinelAgent`, the account that the service runs as.
    /// Windows makes the number from the name (`sc showsid SentinelAgent`).
    const AGENT: &str = "S-1-5-80-2740271751-1964628467-255359229-3809823433-2765370874";

    /// What the installer cannot say about the services: Windows starts the agent
    /// again when it fails, as systemd's `Restart=always` does, and the agent
    /// may start the one that updates it. Both work without that, so an error
    /// does not end the installation.
    pub fn service_rights() {
        let (first, later) = (Duration::from_secs(5), Duration::from_secs(60));
        if let Err(e) = service::start_again("SentinelAgent", first, later) {
            eprintln!("Windows will not start the agent again if it fails: {e}");
        }
        // As Windows gives them to every service, and one more: the agent may
        // start this one and ask how it is.
        let rights = format!(
            "D:(A;;CCLCSWRPWPDTLOCRRC;;;SY)(A;;CCDCLCSWRPWPDTLOCRSDRCWDWO;;;BA)\
             (A;;CCLCSWLOCRRC;;;IU)(A;;CCLCSWLOCRRC;;;SU)(A;;RPLC;;;{AGENT})"
        );
        if let Err(e) = service::rights(crate::updater::SERVICE, &rights) {
            eprintln!("Sentinel cannot update this agent: {e}");
        }
        // Inside the folder of the settings, with the same rights.
        let checks = crate::scripts::folder(&crate::config::Paths::usual().config);
        if checks.parent().is_some_and(Path::is_dir)
            && let Err(e) = std::fs::create_dir_all(&checks)
        {
            eprintln!("{} cannot be made: {e}", checks.display());
        }
    }

    pub fn folders(settings: &Path, state: &Path) -> anyhow::Result<()> {
        // The agent reads its settings, and changes only its own files.
        for (folder, rights) in [(settings, "0x1200a9"), (state, "0x1301bf")] {
            private_folder(folder, &format!("{OURS}(A;OICI;{rights};;;{AGENT})"))
                .with_context(|| format!("{} cannot be used", folder.display()))?;
        }
        Ok(())
    }

    /// Who may read it comes from the folder.
    pub fn write_config(file: &Path, text: &str) -> io::Result<()> {
        std::fs::write(file, text)
    }

    #[allow(clippy::unnecessary_wraps, reason = "as on Linux")]
    pub fn give_to_agent(_file: &Path, _state: &Path) -> io::Result<()> {
        Ok(())
    }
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
        // On Linux the package makes it.
        #[cfg(unix)]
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

        #[cfg(unix)]
        docker(&paths, true)?;
        assert!(logs(&paths, &dir.path().join("none"), true).is_err());
        assert!(logs(&paths, dir.path(), false).is_err(), "it was not allowed");
        let folder = logs(&paths, dir.path(), true)?;
        logs(&paths, dir.path(), true)?;
        // Later, with a new address and no token.
        setup(&paths, "https://new.example.org", None, None)?;
        assert_eq!(Config::read(&paths.config)?.server, "https://new.example.org");
        #[cfg(unix)]
        assert!(Config::read(&paths.config)?.docker, "what was on stays on");
        assert_eq!(Config::read(&paths.config)?.logs, [folder], "once");
        logs(&paths, dir.path(), false)?;
        assert!(Config::read(&paths.config)?.logs.is_empty());
        Ok(())
    }
}
