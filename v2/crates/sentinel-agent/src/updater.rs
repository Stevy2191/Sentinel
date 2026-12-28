//! `sentinel-agent update`, which the service `sentinel-agent-update` runs as
//! root: installs the release that the agent brought. The agent's folder
//! belongs to the agent, so everything in it is copied first and then checked,
//! and nothing is written there.
//!
//! Five minutes later the new agent must have spoken with the server, or the old
//! program comes back.

#[cfg(unix)]
use std::path::Path;

/// Belongs to root; others may read [`FAILED`].
pub const HOME: &str = "/var/lib/sentinel-agent-update";
/// Why the last update did not work. Gone after one that did.
pub const FAILED: &str = "failed";

#[cfg(unix)]
pub use unix::run;

#[cfg(unix)]
#[expect(
    clippy::disallowed_types,
    reason = "the one place of the agent that starts programs: the package manager, tar and systemctl, \
              never with words from the server or the agent"
)]
mod unix {
    use std::fs::{File, OpenOptions};
    use std::io::Read;
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
    use std::process::Command;
    use std::time::{Duration, Instant};

    use anyhow::{Context, Result, bail};
    use sentinel_core::agent::PublicKey;
    use sentinel_core::agent::release::Release;

    use super::{FAILED, HOME, Path};
    use crate::clock;
    use crate::release::sha256;
    use crate::status::Note;
    use crate::update::{Kind, LIST, MAX_PACKAGE, PACKAGE, READY, SIGNATURE};

    const PROGRAM: &str = "/usr/bin/sentinel-agent";
    const SERVICE: &str = "sentinel-agent.service";
    /// The number of the release that is installed.
    const NUMBER: &str = "number";
    const PREVIOUS: &str = "previous";
    /// The new agent has this long to speak with the server.
    const PATIENCE: Duration = Duration::from_secs(300);
    /// Another package may just be installed, which holds dpkg and rpm.
    const TRIES: u32 = 10;
    const BETWEEN: Duration = Duration::from_secs(30);

    /// Installs what the agent brought, and says in [`FAILED`] what went wrong.
    pub fn run(state: &Path, keys: &[PublicKey]) -> Result<()> {
        let home = Path::new(HOME);
        std::fs::create_dir_all(home).with_context(|| format!("{HOME} cannot be made; use sudo"))?;
        // First: while it is there, systemd starts this again.
        std::fs::remove_file(state.join(READY)).context("there is no update to install")?;
        let done = install(state, home, keys);
        for file in [LIST, SIGNATURE, PACKAGE] {
            let _ = std::fs::remove_file(state.join(file));
        }
        match &done {
            Ok(number) => {
                let _ = std::fs::remove_file(home.join(FAILED));
                println!("Release {number} of the agent is installed and reports.");
            }
            Err(e) => {
                std::fs::write(home.join(FAILED), format!("{e:#}\n"))?;
                // It reads that when it starts, and tells the server.
                let _ = systemctl(&["try-restart", SERVICE]);
            }
        }
        done.map(|_| ())
    }

    fn install(state: &Path, home: &Path, keys: &[PublicKey]) -> Result<u64> {
        let kind = Kind::here(Path::new("/")).context("the agent was not installed by its package")?;
        let name = kind.package().context("there is no agent for this processor")?;
        let new = home.join("new");
        empty(&new)?;
        let release = take(state, &new, &name, keys)?;
        newer(home, release.number)?;
        copy_program(Path::new(PROGRAM), &home.join(PREVIOUS))?;
        let began = clock::now();
        if let Err(e) = put(kind, &new, &name) {
            go_back(home)?;
            return Err(e);
        }
        systemctl(&["restart", SERVICE])?;
        if !speaks(state, began) {
            go_back(home)?;
            bail!("the new agent did not reach Sentinel within 5 minutes, so the one before is back");
        }
        std::fs::write(home.join(NUMBER), release.number.to_string())?;
        let _ = std::fs::remove_dir_all(&new);
        Ok(release.number)
    }

    /// Copies the files out of the agent's reach, and only then looks at them.
    pub(super) fn take(state: &Path, new: &Path, name: &str, keys: &[PublicKey]) -> Result<Release> {
        copy(&state.join(LIST), &new.join(LIST))?;
        copy(&state.join(SIGNATURE), &new.join(SIGNATURE))?;
        copy(&state.join(PACKAGE), &new.join(name))?;
        let list = std::fs::read(new.join(LIST))?;
        let release = Release::open(&list, &std::fs::read(new.join(SIGNATURE))?, keys)?;
        let wanted = release
            .sha256(name)
            .with_context(|| format!("the release has no {name}"))?;
        if sha256(&new.join(name))? != *wanted {
            bail!("the package is not the one of this release");
        }
        Ok(release)
    }

    /// An old release has a good signature too, and perhaps a known hole.
    pub(super) fn newer(home: &Path, number: u64) -> Result<()> {
        let has = std::fs::read_to_string(home.join(NUMBER)).ok();
        let has: u64 = has.and_then(|n| n.trim().parse().ok()).unwrap_or(0);
        if number <= has {
            bail!("release {number} is not newer than the one that is installed ({has})");
        }
        Ok(())
    }

    /// A regular file, not what a link points to.
    fn copy(from: &Path, to: &Path) -> Result<()> {
        let there = || format!("{} cannot be read", from.display());
        let flags = rustix::fs::OFlags::NOFOLLOW | rustix::fs::OFlags::NONBLOCK;
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(flags.bits().cast_signed())
            .open(from)
            .with_context(there)?;
        if !file.metadata().with_context(there)?.is_file() {
            bail!("{} is not a file", from.display());
        }
        let mut to = File::create(to)?;
        if std::io::copy(&mut file.take(MAX_PACKAGE + 1), &mut to)? > MAX_PACKAGE {
            bail!("{} is too large", from.display());
        }
        Ok(())
    }

    fn empty(folder: &Path) -> Result<()> {
        if folder.exists() {
            std::fs::remove_dir_all(folder)?;
        }
        Ok(std::fs::DirBuilder::new().mode(0o700).create(folder)?)
    }

    fn put(kind: Kind, new: &Path, name: &str) -> Result<()> {
        let package = new.join(name);
        let package = package.as_os_str();
        match kind {
            Kind::Deb => patiently(|| {
                let mut dpkg = Command::new("dpkg");
                dpkg.arg("-i").arg(package);
                dpkg
            }),
            Kind::Rpm => patiently(|| {
                let mut rpm = Command::new("rpm");
                rpm.args(["-U", "--replacepkgs", "--oldpackage"]).arg(package);
                rpm
            }),
            Kind::Files => {
                call(Command::new("tar").arg("-xzf").arg(package).arg("-C").arg(new))?;
                call(Command::new("sh").arg(new.join("place.sh")))
            }
        }
    }

    fn patiently(command: impl Fn() -> Command) -> Result<()> {
        let mut tries = 1;
        loop {
            match call(&mut command()) {
                Err(e) if tries < TRIES && e.to_string().contains("lock") => std::thread::sleep(BETWEEN),
                done => return done,
            }
            tries += 1;
        }
    }

    fn call(command: &mut Command) -> Result<()> {
        let name = command.get_program().to_string_lossy().into_owned();
        let out = command
            .env("LC_ALL", "C")
            .output()
            .with_context(|| format!("{name} cannot be started"))?;
        if !out.status.success() {
            let said = String::from_utf8_lossy(&out.stderr);
            let last: Vec<&str> = said.lines().filter(|l| !l.trim().is_empty()).collect();
            let last = &last[last.len().saturating_sub(3)..];
            bail!("{name} did not install the package: {}", last.join(" "));
        }
        Ok(())
    }

    fn systemctl(args: &[&str]) -> Result<()> {
        let status = Command::new("systemctl").args(args).status()?;
        if !status.success() {
            bail!("systemctl {} did not work", args.join(" "));
        }
        Ok(())
    }

    /// Whether the agent has spoken with the server since then.
    fn speaks(state: &Path, since: i64) -> bool {
        let end = Instant::now() + PATIENCE;
        while Instant::now() < end {
            std::thread::sleep(Duration::from_secs(2));
            if let Ok(Some(note)) = Note::read(state)
                && !note.stopped
                && note.at > since
                && note.answered.is_some_and(|at| at > since)
            {
                return true;
            }
        }
        false
    }

    /// A running program cannot be written to, only replaced.
    fn copy_program(from: &Path, to: &Path) -> Result<()> {
        let new = to.with_extension("new");
        std::fs::copy(from, &new)
            .and_then(|_| std::fs::rename(&new, to))
            .with_context(|| format!("{} cannot be written", to.display()))
    }

    fn go_back(home: &Path) -> Result<()> {
        copy_program(&home.join(PREVIOUS), Path::new(PROGRAM))?;
        systemctl(&["restart", SERVICE])
    }
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::unix::{newer, take};
    use crate::update::{LIST, PACKAGE, SIGNATURE};

    const KEY: &str = "Si6WfSfA_YspgjicxRyLAEdFbmFeZp7PWByEEezfPao";
    const NAME: &str = "sentinel-agent_amd64.deb";
    const TEXT: &str = "Sentinel agent release 1\nnumber 7\nversion 0.1.0\n\
        f238df2ae16f95a3461bb262b8db52df5808bb03a6f2d85471442835bb31c65b  sentinel-agent_amd64.deb\n\
        5f4020927dfd5ec578f48bb987486f40041d6894410b3c596d0579a9e623823a  linux-amd64/sentinel-agent\n";
    const SIGNED: &str =
        "ROTjmjRvtA4up9dqz6eq3Bo/6sToMhTkdaoEW/8uJByfQoLw14aRVCEawTXY4O39gkRMPY3lWrLEPP72rzafDQ==\n";

    #[test]
    fn it_takes_only_the_signed_package_and_no_link() {
        let (state, new) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let put = |name: &str, text: &str| std::fs::write(state.path().join(name), text).unwrap();
        put(LIST, TEXT);
        put(SIGNATURE, SIGNED);
        put(PACKAGE, "pkg\n");
        let keys = [KEY.parse().unwrap()];
        let it = |name: &str| take(state.path(), new.path(), name, &keys);
        assert_eq!(it(NAME).unwrap().number, 7);
        assert!(
            it("sentinel-agent_amd64.rpm")
                .unwrap_err()
                .to_string()
                .contains("has no")
        );

        put(PACKAGE, "other\n");
        assert!(it(NAME).unwrap_err().to_string().contains("not the one"));

        // The same content, but somewhere else.
        let elsewhere = state.path().join("elsewhere");
        std::fs::write(&elsewhere, "pkg\n").unwrap();
        std::fs::remove_file(state.path().join(PACKAGE)).unwrap();
        std::os::unix::fs::symlink(&elsewhere, state.path().join(PACKAGE)).unwrap();
        assert!(it(NAME).unwrap_err().to_string().contains("cannot be read"));
    }

    #[test]
    fn it_never_goes_back_to_an_older_release() {
        let home = tempfile::tempdir().unwrap();
        assert!(newer(home.path(), 7).is_ok());
        std::fs::write(home.path().join("number"), "7\n").unwrap();
        assert!(newer(home.path(), 7).is_err());
        assert!(newer(home.path(), 6).is_err());
        assert!(newer(home.path(), 8).is_ok());
    }
}
