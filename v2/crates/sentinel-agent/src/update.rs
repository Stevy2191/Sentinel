//! The agent brings a new release of itself, when the server asks for it
//! (phase 5, C4). It may not install anything: it only puts the files down and
//! leaves word. A service of its own does the rest, as root (on Windows as the
//! system), and trusts neither
//! the server nor the agent: it takes what Sentinel's release key signed, and
//! nothing older than what it has. See [`crate::updater`].

use std::io::Read;
use std::path::Path;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use sentinel_core::agent::PublicKey;
use sentinel_core::agent::release::Release;

use crate::files::write_private;
use crate::link::Https;
use crate::release::sha256;

/// The files that wait for the updater, in the agent's folder.
pub const LIST: &str = "update-release.txt";
pub const SIGNATURE: &str = "update-release.sig";
pub const PACKAGE: &str = "update-package";
/// Comes last, and starts the updater on Linux.
#[cfg(unix)]
pub const READY: &str = "update-ready";

/// A package is about 5 MB.
pub const MAX_PACKAGE: u64 = 64 * 1024 * 1024;
const MAX_LIST: u64 = 16 * 1024;
/// A slow line has this long for a package.
const PATIENCE: Duration = Duration::from_secs(480);
/// The updater picks files up at once, if it is there.
#[cfg(unix)]
const PICKED_UP: Duration = Duration::from_secs(20);

/// How the agent was installed, which is how it is updated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Deb,
    Rpm,
    Files,
    Msi,
}

impl Kind {
    /// Of this host; nothing when the agent cannot tell.
    #[cfg(windows)]
    pub fn here(_root: &Path) -> Option<Self> {
        Some(Self::Msi)
    }

    /// Of this host; nothing when the agent cannot tell.
    #[cfg(unix)]
    pub fn here(root: &Path) -> Option<Self> {
        let is = |path: &str| root.join(path).exists();
        if is("var/lib/dpkg/info/sentinel-agent.list") {
            Some(Self::Deb)
        } else if is("etc/systemd/system/sentinel-agent.service") {
            Some(Self::Files)
        } else if is("usr/lib/systemd/system/sentinel-agent.service") {
            Some(Self::Rpm)
        } else {
            None
        }
    }

    /// Its file in a release.
    pub fn package(self) -> Option<String> {
        let arch = match std::env::consts::ARCH {
            "x86_64" => "amd64",
            "aarch64" => "arm64",
            _ => return None,
        };
        let ending = match self {
            Self::Deb => "deb",
            Self::Rpm => "rpm",
            Self::Files => "tar.gz",
            Self::Msi => "msi",
        };
        Some(format!("sentinel-agent_{arch}.{ending}"))
    }
}

/// Gets the release that the server has, and hands it to the updater. The
/// updater looks at all of it again.
pub fn bring(way: &Https, server: &str, state: &Path, keys: &[PublicKey]) -> Result<()> {
    let package = Kind::here(Path::new("/"))
        .and_then(Kind::package)
        .context("the agent was not installed by its package")?;
    let get = |name: &str, most: u64| way.get(&format!("{server}/agent/{name}"), most, PATIENCE);
    let list = get("release.txt", MAX_LIST)?;
    let signature = match get("release.sig", MAX_LIST) {
        Ok(signature) => signature,
        Err(_) => bail!("this Sentinel has no signed release of the agent"),
    };
    let release = Release::open(&list, &signature, keys)?;
    let wanted = release
        .sha256(&package)
        .with_context(|| format!("the release has no {package}"))?;
    #[cfg(unix)]
    let _ = std::fs::remove_file(state.join(READY));
    write_private(&state.join(PACKAGE), &get(&package, MAX_PACKAGE)?)?;
    if sha256(&state.join(PACKAGE))? != *wanted {
        let _ = std::fs::remove_file(state.join(PACKAGE));
        bail!("the download is damaged");
    }
    write_private(&state.join(LIST), &list)?;
    write_private(&state.join(SIGNATURE), &signature)?;
    hand_over(state)
}

#[cfg(unix)]
fn hand_over(state: &Path) -> Result<()> {
    write_private(&state.join(READY), b"")?;
    picked_up(state, PICKED_UP)
}

/// The agent has the right to start the updater, and no other over it.
#[cfg(windows)]
fn hand_over(_state: &Path) -> Result<()> {
    const RUNS: i32 = 1056;
    const DISABLED: i32 = 1058;
    let Err(e) = sentinel_winapi::service::start(crate::updater::SERVICE) else {
        return Ok(());
    };
    match e.raw_os_error() {
        Some(RUNS) => bail!("another update is being installed"),
        Some(DISABLED) => bail!("updates from Sentinel are turned off on this host"),
        _ => Err(e).context("the part that installs updates could not be started"),
    }
}

/// Takes away what an update left. The updater does not: on Windows somebody
/// who has the agent's account could have it delete other files.
#[cfg(windows)]
pub fn tidy(state: &Path) {
    for file in [PACKAGE, LIST, SIGNATURE] {
        let _ = std::fs::remove_file(state.join(file));
    }
}

/// Whether the updater runs: it takes the word away first.
#[cfg(unix)]
fn picked_up(state: &Path, patience: Duration) -> Result<()> {
    let step = Duration::from_millis(250);
    let mut waited = Duration::ZERO;
    while state.join(READY).exists() {
        if waited >= patience {
            for file in [READY, PACKAGE, LIST, SIGNATURE] {
                let _ = std::fs::remove_file(state.join(file));
            }
            bail!("updates from Sentinel are turned off on this host, or its part for them does not run");
        }
        std::thread::sleep(step);
        waited += step;
    }
    Ok(())
}

/// The SHA-256 of the running program, by which the server knows which release
/// it is from.
pub fn own_program() -> Option<String> {
    let sum = sha256(&std::env::current_exe().ok()?).ok()?;
    Some(sum.iter().map(|b| format!("{b:02x}")).collect())
}

/// Why the last update did not work, when it did not.
pub fn last_failure() -> Option<String> {
    let mut text = String::new();
    let file = std::fs::File::open(crate::updater::home()?.join(crate::updater::FAILED)).ok()?;
    file.take(1_000).read_to_string(&mut text).ok()?;
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn it_knows_how_it_was_installed() {
        let root = tempfile::tempdir().unwrap();
        let put = |path: &str| {
            let path = root.path().join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "").unwrap();
        };
        assert_eq!(Kind::here(root.path()), None);
        put("usr/lib/systemd/system/sentinel-agent.service");
        assert_eq!(Kind::here(root.path()), Some(Kind::Rpm));
        put("var/lib/dpkg/info/sentinel-agent.list");
        assert_eq!(Kind::here(root.path()), Some(Kind::Deb));
    }

    #[test]
    fn it_says_when_nobody_installs_the_files() {
        let state = tempfile::tempdir().unwrap();
        for file in [READY, PACKAGE] {
            std::fs::write(state.path().join(file), "").unwrap();
        }
        let e = picked_up(state.path(), Duration::ZERO).unwrap_err();
        assert!(e.to_string().contains("turned off"));
        assert!(!state.path().join(READY).exists() && !state.path().join(PACKAGE).exists());
        assert!(picked_up(state.path(), Duration::ZERO).is_ok());
    }
}
