//! Whether files are a release of the agent that Sentinel's own key signed.

use std::fs::File;
use std::io::Read;
use std::path::Path;

use anyhow::{Context, Result, bail};
use sentinel_core::agent::PublicKey;
use sentinel_core::agent::release::{Release, keys};
use sha2::{Digest, Sha256};

/// Opens the release in a folder and looks at each package of it.
pub fn check(folder: &Path, keys: &[PublicKey]) -> Result<Release> {
    let read =
        |name: &str| std::fs::read(folder.join(name)).with_context(|| format!("{name} cannot be read"));
    let release = Release::open(&read("release.txt")?, &read("release.sig")?, keys)?;
    for (name, sum) in release.packages() {
        if sha256(&folder.join(name))? != *sum {
            bail!("{name} is not the file of this release");
        }
    }
    Ok(release)
}

/// The keys that this host trusts for releases: Sentinel's own, and those in
/// `release-keys` beside `agent.toml`, for whoever builds Sentinel's image
/// alone. Only root may write there.
pub fn trusted(config: &Path) -> Vec<PublicKey> {
    let mine = std::fs::read_to_string(config.with_file_name("release-keys"));
    keys(&mine.unwrap_or_default())
}

/// The SHA-256 of a file.
pub fn sha256(path: &Path) -> Result<[u8; 32]> {
    let name = || format!("{} cannot be read", path.display());
    let mut hash = Sha256::new();
    let mut file = File::open(path).with_context(name)?;
    let mut part = vec![0; 64 * 1024];
    loop {
        match file.read(&mut part).with_context(name)? {
            0 => return Ok(hash.finalize().into()),
            n => hash.update(&part[..n]),
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    const KEY: &str = "Si6WfSfA_YspgjicxRyLAEdFbmFeZp7PWByEEezfPao";

    /// Signed by `scripts/sign-agent-release.sh`; the package holds "pkg".
    fn folder() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let text = "Sentinel agent release 1\nnumber 7\nversion 0.1.0\n\
            f238df2ae16f95a3461bb262b8db52df5808bb03a6f2d85471442835bb31c65b  sentinel-agent_amd64.deb\n\
            5f4020927dfd5ec578f48bb987486f40041d6894410b3c596d0579a9e623823a  linux-amd64/sentinel-agent\n";
        let signature =
            "ROTjmjRvtA4up9dqz6eq3Bo/6sToMhTkdaoEW/8uJByfQoLw14aRVCEawTXY4O39gkRMPY3lWrLEPP72rzafDQ==\n";
        std::fs::write(dir.path().join("release.txt"), text).unwrap();
        std::fs::write(dir.path().join("release.sig"), signature).unwrap();
        std::fs::write(dir.path().join("sentinel-agent_amd64.deb"), "pkg\n").unwrap();
        dir
    }

    #[test]
    fn a_release_is_checked_file_by_file() {
        let dir = folder();
        std::fs::write(dir.path().join("release-keys"), KEY).unwrap();
        let keys = trusted(&dir.path().join("agent.toml"));
        assert_eq!(check(dir.path(), &keys).unwrap().number, 7);
        assert!(
            check(dir.path(), &[])
                .unwrap_err()
                .to_string()
                .contains("not signed")
        );
        std::fs::write(dir.path().join("sentinel-agent_amd64.deb"), "other\n").unwrap();
        assert!(
            check(dir.path(), &keys)
                .unwrap_err()
                .to_string()
                .contains("not the file")
        );
        std::fs::remove_file(dir.path().join("release.sig")).unwrap();
        assert!(
            check(dir.path(), &keys)
                .unwrap_err()
                .to_string()
                .contains("release.sig")
        );
    }
}
