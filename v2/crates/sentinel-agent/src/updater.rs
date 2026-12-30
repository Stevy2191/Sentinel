//! `sentinel-agent update`: installs the release that the agent brought. The
//! service `sentinel-agent-update` runs it as root, and on Windows the service
//! `SentinelAgentUpdate` as the system. The agent's folder belongs to the agent,
//! so everything in it is copied first and then checked, and nothing is written
//! there.
//!
//! Five minutes later the new agent must have spoken with the server, or the old
//! program comes back.
#![expect(
    clippy::disallowed_types,
    reason = "the place of the agent that starts programs of the system: the package manager, tar, systemctl and \
              msiexec, never with words from the server or the agent"
)]

use std::fs::{File, OpenOptions};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use sentinel_core::agent::PublicKey;
use sentinel_core::agent::release::Release;

use crate::clock;
use crate::release::sha256;
use crate::status::Note;
use crate::update::{Kind, LIST, MAX_PACKAGE, PACKAGE, SIGNATURE};

/// Why the last update did not work. Gone after one that did.
pub const FAILED: &str = "failed";
/// The number of the release that is installed.
const NUMBER: &str = "number";
const PREVIOUS: &str = "previous";
/// The new agent has this long to speak with the server.
const PATIENCE: Duration = Duration::from_secs(300);
/// Another package may just be installed, which holds dpkg, rpm and Windows'
/// installer.
const TRIES: u32 = 10;
const BETWEEN: Duration = Duration::from_secs(30);

#[cfg(unix)]
use unix as system;
#[cfg(windows)]
use windows as system;
#[cfg(windows)]
pub use windows::{SERVICE, begin};

/// The updater's own folder, as the agent finds it. Only root, or an
/// administrator, writes there; the agent may read [`FAILED`].
pub fn home() -> Option<PathBuf> {
    system::home()
}

/// Installs what the agent brought, and says in [`FAILED`] what went wrong.
pub fn run(state: &Path, keys: &[PublicKey]) -> Result<()> {
    let (home, program) = system::place()?;
    std::fs::create_dir_all(&home)
        .with_context(|| format!("{} cannot be made; {}", home.display(), crate::setup::AS_ROOT))?;
    system::first(state)?;
    let done = install(state, &home, &program, keys);
    system::last(state);
    match &done {
        Ok(number) => {
            let _ = std::fs::remove_file(home.join(FAILED));
            println!("Release {number} of the agent is installed and reports.");
        }
        Err(e) => {
            std::fs::write(home.join(FAILED), format!("{e:#}\n"))?;
            // It reads that when it starts, and tells the server.
            let _ = system::start_again();
        }
    }
    done.map(|_| ())
}

fn install(state: &Path, home: &Path, program: &Path, keys: &[PublicKey]) -> Result<u64> {
    let kind = Kind::here(Path::new("/")).context("the agent was not installed by its package")?;
    let name = kind.package().context("there is no agent for this processor")?;
    let new = home.join("new");
    empty(&new)?;
    let release = take(state, &new, &name, keys)?;
    newer(home, release.number)?;
    copy_program(program, &home.join(PREVIOUS))?;
    let began = clock::now();
    let wrong = match system::put(kind, &new, &name) {
        Ok(()) if speaks(state, began) => None,
        Ok(()) => Some(anyhow::anyhow!(
            "the new agent did not reach Sentinel within 5 minutes, so the one before is back"
        )),
        Err(e) => Some(e),
    };
    if let Some(wrong) = wrong {
        return match system::go_back(&home.join(PREVIOUS), program) {
            Ok(()) => Err(wrong),
            Err(e) => Err(wrong.context(format!("the agent before could not be brought back ({e:#})"))),
        };
    }
    std::fs::write(home.join(NUMBER), release.number.to_string())?;
    let _ = std::fs::remove_dir_all(&new);
    Ok(release.number)
}

/// Copies the files out of the agent's reach, and only then looks at them.
fn take(state: &Path, new: &Path, name: &str, keys: &[PublicKey]) -> Result<Release> {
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
fn newer(home: &Path, number: u64) -> Result<()> {
    let has = std::fs::read_to_string(home.join(NUMBER)).ok();
    let has: u64 = has.and_then(|n| n.trim().parse().ok()).unwrap_or(0);
    if number <= has {
        bail!("release {number} is not newer than the one that is installed ({has})");
    }
    Ok(())
}

/// Opens a file that belongs to the agent: a regular one, not what a link
/// points to.
fn open(path: &Path) -> Result<File> {
    let there = || format!("{} cannot be read", path.display());
    let mut options = OpenOptions::new();
    options.read(true);
    system::carefully(&mut options);
    let file = options.open(path).with_context(there)?;
    if !file.metadata().with_context(there)?.is_file() {
        bail!("{} cannot be read: it is not a file", path.display());
    }
    Ok(file)
}

fn copy(from: &Path, to: &Path) -> Result<()> {
    let file = open(from)?;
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
    // On Windows it is under Program Files, where nobody else writes.
    #[cfg_attr(windows, allow(unused_mut))]
    let mut new = std::fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut new, 0o700);
    Ok(new.create(folder)?)
}

/// Whether the agent has spoken with the server since then.
fn speaks(state: &Path, since: i64) -> bool {
    let end = Instant::now() + PATIENCE;
    while Instant::now() < end {
        std::thread::sleep(Duration::from_secs(2));
        if let Ok(file) = open(&state.join(Note::FILE))
            && let Some(note) = Note::parse(file)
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

#[cfg(unix)]
mod unix {
    use std::os::unix::fs::OpenOptionsExt;

    use super::*;
    use crate::update::READY;

    const HOME: &str = "/var/lib/sentinel-agent-update";
    const PROGRAM: &str = "/usr/bin/sentinel-agent";
    const SERVICE: &str = "sentinel-agent.service";

    #[allow(clippy::unnecessary_wraps, reason = "as on Windows")]
    pub fn home() -> Option<PathBuf> {
        Some(HOME.into())
    }

    /// The updater's folder, and the agent's program.
    #[allow(clippy::unnecessary_wraps, reason = "as on Windows")]
    pub fn place() -> Result<(PathBuf, PathBuf)> {
        Ok((HOME.into(), PROGRAM.into()))
    }

    /// While the word is there, systemd starts this again.
    pub fn first(state: &Path) -> Result<()> {
        std::fs::remove_file(state.join(READY)).context("there is no update to install")
    }

    pub fn last(state: &Path) {
        for file in [LIST, SIGNATURE, PACKAGE] {
            let _ = std::fs::remove_file(state.join(file));
        }
    }

    pub fn carefully(options: &mut OpenOptions) {
        let flags = rustix::fs::OFlags::NOFOLLOW | rustix::fs::OFlags::NONBLOCK;
        options.custom_flags(flags.bits().cast_signed());
    }

    /// Installs the package, and has the new agent run.
    pub fn put(kind: Kind, new: &Path, name: &str) -> Result<()> {
        let package = new.join(name);
        let package = package.as_os_str();
        match kind {
            Kind::Deb => patiently(|| {
                let mut dpkg = Command::new("dpkg");
                dpkg.arg("-i").arg(package);
                dpkg
            })?,
            Kind::Rpm => patiently(|| {
                let mut rpm = Command::new("rpm");
                rpm.args(["-U", "--replacepkgs", "--oldpackage"]).arg(package);
                rpm
            })?,
            Kind::Files => {
                call(Command::new("tar").arg("-xzf").arg(package).arg("-C").arg(new))?;
                call(Command::new("sh").arg(new.join("place.sh")))?;
            }
            Kind::Msi => bail!("that is for Windows"),
        }
        systemctl(&["restart", SERVICE])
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

    /// Starts the agent again, if it runs.
    pub fn start_again() -> Result<()> {
        systemctl(&["try-restart", SERVICE])
    }

    pub fn go_back(previous: &Path, program: &Path) -> Result<()> {
        copy_program(previous, program)?;
        systemctl(&["restart", SERVICE])
    }
}

#[cfg(windows)]
mod windows {
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::process::CommandExt;
    use std::process::Stdio;

    use sentinel_winapi::service;

    use super::*;
    use crate::setup::service_rights;

    /// The service that the agent may start; the installer (C2) makes it.
    pub const SERVICE: &str = "SentinelAgentUpdate";
    const AGENT: &str = "SentinelAgent";
    /// The copy of the agent that updates it: Windows' installer stops the
    /// services, and does not replace a program that runs.
    const COPY: &str = "updater.exe";
    const LOG: &str = "install.log";
    /// No window, which nobody would see.
    const NO_WINDOW: u32 = 0x0800_0000;

    /// `C:\Program Files\Sentinel Agent\update`. Not in `C:\ProgramData`,
    /// where anyone may make folders.
    pub fn home() -> Option<PathBuf> {
        Some(std::env::current_exe().ok()?.parent()?.join("update"))
    }

    /// What the service does: starts a copy of itself, and ends.
    pub fn begin() -> Result<()> {
        let home = home().context("this program has no folder")?;
        let copy = home.join(COPY);
        std::fs::create_dir_all(&home)?;
        std::env::current_exe()
            .and_then(|me| std::fs::copy(me, &copy))
            .context("another update is being installed")?;
        Command::new(copy)
            .arg("update")
            .current_dir(&home)
            .creation_flags(NO_WINDOW)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        Ok(())
    }

    /// The updater's folder, and the agent's program.
    pub fn place() -> Result<(PathBuf, PathBuf)> {
        let me = std::env::current_exe()?;
        let place = me.parent().filter(|_| me.ends_with(COPY)).and_then(|home| {
            let program = home.parent()?.join("sentinel-agent.exe");
            Some((home.to_owned(), program))
        });
        place.with_context(|| format!("only the service {SERVICE} starts this"))
    }

    #[allow(clippy::unnecessary_wraps, reason = "as on Linux")]
    pub fn first(_state: &Path) -> Result<()> {
        Ok(())
    }

    /// The agent does it itself, see [`crate::update::tidy`].
    pub fn last(_state: &Path) {}

    /// A link is opened itself, which is then not a file. And should the name
    /// lead to a program that listens, that one cannot act as the system.
    pub fn carefully(options: &mut OpenOptions) {
        const OPEN_REPARSE_POINT: u32 = 0x0020_0000;
        const IDENTIFICATION: u32 = 0x0001_0000;
        options
            .custom_flags(OPEN_REPARSE_POINT)
            .security_qos_flags(IDENTIFICATION);
    }

    /// Installs the package, which also starts the new agent.
    pub fn put(_kind: Kind, new: &Path, name: &str) -> Result<()> {
        let (_, program) = place()?;
        let before = sha256(&program)?;
        let package = new.join(name);
        call_installer(&package, &[])?;
        // After [`go_back`], Windows still takes this package for installed,
        // and leaves the program alone unless it is told to put it there again.
        if sha256(&program)? == before {
            call_installer(&package, &["REINSTALL=ALL", "REINSTALLMODE=vamus"])?;
        }
        Ok(())
    }

    fn call_installer(package: &Path, more: &[&str]) -> Result<()> {
        const BUSY: i32 = 1618;
        /// It is installed, and something else waits for a restart.
        const LATER: i32 = 3010;
        let windows = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
        let (home, _) = place()?;
        let log = home.join(LOG);
        let mut tries = 1;
        loop {
            let status = Command::new(Path::new(&windows).join(r"System32\msiexec.exe"))
                .arg("/i")
                .arg(package)
                .args(more)
                .args(["/qn", "/norestart", "/l*v"])
                .arg(&log)
                .creation_flags(NO_WINDOW)
                .status()
                .context("msiexec cannot be started")?;
            match status.code() {
                Some(0 | LATER) => return Ok(()),
                Some(BUSY) if tries < TRIES => std::thread::sleep(BETWEEN),
                Some(BUSY) => bail!("Windows is installing something else"),
                code => bail!(
                    "Windows did not install the package ({}); see {}",
                    code.unwrap_or(-1),
                    log.display()
                ),
            }
            tries += 1;
        }
    }

    pub fn start_again() -> Result<()> {
        service::stop(AGENT).context("the agent does not stop")?;
        service::start(AGENT).context("the agent does not start")
    }

    pub fn go_back(previous: &Path, program: &Path) -> Result<()> {
        service::stop(AGENT).context("the agent does not stop")?;
        copy_program(previous, program)?;
        // Windows' installer may have made the services again, going back itself.
        service_rights();
        service::start(AGENT).context("the agent does not start")
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::{newer, take};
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
        #[cfg(unix)]
        {
            let elsewhere = state.path().join("elsewhere");
            std::fs::write(&elsewhere, "pkg\n").unwrap();
            std::fs::remove_file(state.path().join(PACKAGE)).unwrap();
            std::os::unix::fs::symlink(&elsewhere, state.path().join(PACKAGE)).unwrap();
            assert!(it(NAME).unwrap_err().to_string().contains("cannot be read"));
        }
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
