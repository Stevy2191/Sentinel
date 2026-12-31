//! What the package manager of a Linux host would install (phase 5, F1).

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};
use std::time::Duration;

use super::{Found, MOST, Update, clock, seconds};
use crate::files::write_private;
use crate::link::Https;
use crate::scripts::output;

/// The agent's own package lists of Arch, beside it.
const LISTS: &str = "/var/lib/sentinel-agent-packages/pacman";
/// Those are downloaded again after this time.
const RENEW: Duration = Duration::from_secs(12 * 3600);
/// A list of Arch is 8 MB at most.
const LIST: u64 = 128 << 20;
const DOWNLOAD: Duration = Duration::from_secs(40);
/// So many mirrors are asked for one list.
const MIRRORS: usize = 3;
const LIMIT: Duration = Duration::from_secs(120);
pub const NOBODY: &str = "failed, nobody looked for a day: systemctl status sentinel-agent-packages.timer";

/// The service makes the folder, and it belongs to the agent's user.
pub fn found_file() -> PathBuf {
    "/var/lib/sentinel-agent-packages/found.json".into()
}

pub fn look_here() -> Option<Found> {
    let system = System::here()?;
    let mut found = Found {
        at: clock(),
        boot: boot(),
        restart: restart(Path::new("/")),
        unmarked: system.unmarked(),
        ..Found::default()
    };
    match system.waiting() {
        Ok(waiting) => found.waiting = waiting,
        Err(why) => found.failed = Some(why),
    }
    found.looked = system.looked();
    Some(found)
}

/// Whether the system has not been started again since that look.
pub fn since_start(found: &Found, _: u64) -> bool {
    found.boot == boot()
}

fn boot() -> String {
    let id = fs::read_to_string("/proc/sys/kernel/random/boot_id").unwrap_or_default();
    id.trim().to_owned()
}

/// Which package manager this host has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum System {
    Apt,
    Dnf,
    Zypper,
    Pacman,
}

impl System {
    fn here() -> Option<Self> {
        // Any of them can be installed on a system of another family too: what
        // counts is whose packages it has.
        [
            ("/usr/bin/apt-get", "/var/lib/dpkg/status", Self::Apt),
            ("/usr/bin/zypper", "/etc/zypp/repos.d", Self::Zypper),
            (
                "/usr/bin/pacman",
                "/var/lib/pacman/local/ALPM_DB_VERSION",
                Self::Pacman,
            ),
            ("/usr/bin/dnf", "/etc", Self::Dnf),
        ]
        .into_iter()
        .find(|(program, has, _)| Path::new(program).exists() && Path::new(has).exists())
        .map(|(_, _, system)| system)
    }

    /// Whether it does not say what is for security: Arch and Tumbleweed only
    /// ever replace everything.
    fn unmarked(self) -> bool {
        let system = || fs::read_to_string("/etc/os-release").unwrap_or_default();
        self == Self::Pacman || self == Self::Zypper && system().contains("tumbleweed")
    }

    /// When the host last got its lists: the newest of what that writes.
    fn looked(self) -> Option<u64> {
        let changed = |path: PathBuf| fs::metadata(path).and_then(|m| m.modified()).ok();
        // In each folder of these.
        let within = |folders: &[&str], file: &str| {
            let all = folders.iter().filter_map(|p| fs::read_dir(p).ok());
            all.flat_map(|all| all.flatten())
                .filter_map(|repo| changed(repo.path().join(file)))
                .max()
        };
        let newest = match self {
            // The lists themselves have the time of the server that they came from.
            Self::Apt => [
                "/var/lib/apt/periodic/update-success-stamp",
                "/var/lib/apt/lists",
                "/var/lib/apt/lists/partial",
            ]
            .into_iter()
            .filter_map(|p| changed(p.into()))
            .max(),
            Self::Dnf => within(&["/var/cache/dnf", "/var/cache/libdnf5"], "repodata/repomd.xml"),
            Self::Zypper => within(&["/var/cache/zypp/raw"], "repodata/repomd.xml"),
            // The oldest: each is downloaded by itself.
            Self::Pacman => fs::read_dir(Path::new(LISTS).join("sync"))
                .ok()?
                .flatten()
                .filter_map(|list| changed(list.path()))
                .min(),
        };
        newest.map(seconds)
    }

    fn waiting(self) -> Result<Vec<Update>, String> {
        match self {
            Self::Apt => {
                // `-s` only says what it would do.
                let words = ["-s", "-q", "-o", "Debug::NoLocking=1", "dist-upgrade"];
                Ok(from_apt(&ask("/usr/bin/apt-get", &words)?))
            }
            Self::Dnf => {
                // `-C`: only what was downloaded before.
                let words = ["-C", "-q", "repoquery", "--upgrades", "--latest-limit", "1"];
                let form = ["--qf", "%{name} %{evr}\\n"];
                let all = ask("/usr/bin/dnf", &[&words[..], &form].concat())?;
                let safe = ask("/usr/bin/dnf", &[&words[..], &["--security"], &form].concat())?;
                Ok(from_dnf(&all, &safe))
            }
            Self::Zypper => {
                let words = ["--non-interactive", "--no-refresh"];
                let zypper = |more: &[&str]| ask("/usr/bin/zypper", &[&words[..], more].concat());
                let all = zypper(&["--xmlout", "list-updates", "--all"])?;
                let patches = zypper(&["--xmlout", "list-patches", "--category", "security"])?;
                let patches: Vec<&str> = updates_of(&patches)
                    .filter_map(|p| attribute(p, "name"))
                    .collect();
                // Only this says which packages a patch is for.
                let about = if patches.is_empty() {
                    String::new()
                } else {
                    zypper(&[&["info", "-t", "patch"], &patches[..]].concat())?
                };
                Ok(from_zypper(&all, &about))
            }
            Self::Pacman => {
                let lists = Path::new(LISTS);
                renew(lists)?;
                Ok(from_pacman(&ask("/usr/bin/pacman", &["-Qu", "--dbpath", LISTS])?))
            }
        }
    }
}

/// Brings the agent's own copy of the package lists up to date.
fn renew(lists: &Path) -> Result<(), String> {
    let failed = |e: std::io::Error| format!("{}: {e}", lists.display());
    let sync = lists.join("sync");
    fs::create_dir_all(&sync).map_err(failed)?;
    #[cfg(unix)]
    if !lists.join("local").exists() {
        std::os::unix::fs::symlink("/var/lib/pacman/local", lists.join("local")).map_err(failed)?;
    }
    let repos = ask("/usr/bin/pacman-conf", &["--repo-list"])?;
    let wanted: BTreeSet<String> = repos.lines().map(|repo| format!("{repo}.db")).collect();
    for list in fs::read_dir(&sync).map_err(failed)?.flatten() {
        if !wanted.contains(&*list.file_name().to_string_lossy()) {
            fs::remove_file(list.path()).map_err(failed)?;
        }
    }
    let web = Https::mirror();
    for (repo, file) in repos
        .lines()
        .zip(repos.lines().map(|r| sync.join(format!("{r}.db"))))
    {
        let age = fs::metadata(&file).and_then(|m| m.modified()).ok();
        if age.is_some_and(|t| t.elapsed().is_ok_and(|age| age < RENEW)) {
            continue;
        }
        let servers = ask("/usr/bin/pacman-conf", &["--repo", repo, "Server"])?;
        let mut why = "it has no server".to_owned();
        let got = servers.lines().take(MIRRORS).find_map(|server| {
            let url = format!("{server}/{repo}.db");
            let got = match url.strip_prefix("file://") {
                Some(path) => fs::read(path).map_err(|e| e.to_string()),
                None => web.get(&url, LIST, DOWNLOAD).map_err(|e| e.to_string()),
            };
            got.map_err(|e| why = e).ok()
        });
        match got {
            Some(list) => write_private(&file, &list).map_err(failed)?,
            // The old one still says something, and its age is told.
            None if age.is_some() => {}
            None => return Err(format!("the list of {repo} cannot be downloaded: {why}")),
        }
    }
    Ok(())
}

/// What a program of the system prints, or why it failed.
fn ask(program: &str, words: &[&str]) -> Result<String, String> {
    let mut command = Command::new(program);
    command
        .args(words)
        .env_clear()
        .env("PATH", "/usr/sbin:/usr/bin:/sbin:/bin")
        .env("LC_ALL", "C")
        .env("HOME", "/tmp")
        .current_dir("/");
    let (status, out, errors): (ExitStatus, _, _) = output(command, LIMIT, MOST)?;
    // pacman says 1 when nothing waits.
    let nothing = program.ends_with("/pacman") && out.is_empty() && errors.is_empty();
    if status.success() || nothing {
        return Ok(out);
    }
    if program.ends_with("/zypper") && status.code() == Some(106) {
        return Err("zypper: a source could not be read; run: sudo zypper refresh".to_owned());
    }
    let mut lines = errors.lines().map(str::trim).filter(|l| !l.is_empty());
    let wrong = lines.clone().find(|l| l.starts_with('E'));
    let why = wrong.or_else(|| lines.next()).unwrap_or("it did not say why");
    let name = program.rsplit('/').next().unwrap_or_default();
    Err(format!("{name}: {}", why.chars().take(300).collect::<String>()))
}

/// `Inst bash [5.2.37-2] (5.2.37-3 Debian:13.2/stable [amd64])`. Without a
/// version in brackets it is new here, and so no update.
fn from_apt(text: &str) -> Vec<Update> {
    let mut all: BTreeMap<&str, Update> = BTreeMap::new();
    for line in text.lines() {
        let Some((name, rest)) = line.strip_prefix("Inst ").and_then(|l| l.split_once(' ')) else {
            continue;
        };
        let Some((_, new)) = rest.strip_prefix('[').and_then(|r| r.split_once("] (")) else {
            continue;
        };
        let (version, from) = new.split_once(' ').unwrap_or((new, ""));
        let from = from.split(" [").next().unwrap_or_default();
        // `Debian-Security:13/stable-security`, `Ubuntu:24.04/noble-security`
        let security = from.to_ascii_lowercase().contains("security");
        all.insert(name, Update::of(name, version, security));
    }
    all.into_values().collect()
}

/// Lines with a name and a version: all, and those for security.
fn from_dnf(all: &str, safe: &str) -> Vec<Update> {
    let read = |text: &str| -> BTreeMap<String, String> {
        let two = |l: &str| {
            l.split_once(' ')
                .map(|(n, v)| (n.to_owned(), v.trim().to_owned()))
        };
        text.lines().filter_map(two).collect()
    };
    let safe = read(safe);
    let one = |(name, version): (String, String)| Update::of(&name, &version, safe.contains_key(&name));
    read(all).into_iter().map(one).collect()
}

/// The `<update …>` of what zypper writes.
fn updates_of(xml: &str) -> impl Iterator<Item = &str> {
    let all = xml.split("<update ").skip(1);
    all.map(|u| u.split_once('>').map_or(u, |(tag, _)| tag))
}

fn attribute<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let start = tag.find(&format!(" {name}=\""))? + name.len() + 3;
    tag[start..].split('"').next()
}

/// The updates, and what the security patches replace:
/// `    libz1.x86_64 < 1.2.13-150500.4.9.1`, below `Conflicts`.
fn from_zypper(xml: &str, patches: &str) -> Vec<Update> {
    let replaced = |l: &str| -> Option<String> {
        let (name, _) = l.strip_prefix("    ")?.split_once(" < ")?;
        Some(name.rsplit_once('.')?.0.to_owned())
    };
    let safe: BTreeSet<String> = patches.lines().filter_map(replaced).collect();
    let mut all: BTreeMap<&str, Update> = BTreeMap::new();
    for tag in updates_of(xml) {
        if let (Some(name), Some(version)) = (attribute(tag, "name"), attribute(tag, "edition")) {
            all.insert(name, Update::of(name, version, safe.contains(name)));
        }
    }
    all.into_values().collect()
}

/// `bash 5.3.3-2 -> 5.3.9-1`. One that the host is told to leave as it is
/// ends with `[ignored]`. Arch does not say what is for security.
fn from_pacman(text: &str) -> Vec<Update> {
    let one = |line: &str| {
        let (old, new) = line.split_once(" -> ")?;
        let name = old.split(' ').next()?;
        (!new.contains(' ')).then(|| Update::of(name, new, false))
    };
    text.lines().filter_map(one).collect()
}

/// Why this host has to start again, if it has to.
fn restart(root: &Path) -> Option<String> {
    // In a container the kernel is that of its host.
    if !root.join("run/systemd/container").exists() {
        let running = fs::read_to_string(root.join("proc/sys/kernel/osrelease")).unwrap_or_default();
        let folders = fs::read_dir(root.join("usr/lib/modules"));
        let kernels: Vec<String> = folders
            .into_iter()
            .flat_map(|all| all.flatten())
            // What a removed kernel leaves is no kernel.
            .filter(|f| f.path().join("modules.dep").exists())
            .map(|f| f.file_name().to_string_lossy().into_owned())
            .collect();
        if let Some(newer) = newer_kernel(running.trim(), &kernels) {
            return Some(format!("a newer kernel is installed: {newer}"));
        }
    }
    // Debian's, and that of SUSE.
    ["run/reboot-required", "run/reboot-needed"]
        .iter()
        .any(|file| root.join(file).exists())
        .then(|| "the system says so".to_owned())
}

/// The newest kernel of the same kind as the running one, if it is newer.
fn newer_kernel<'a>(running: &str, installed: &'a [String]) -> Option<&'a str> {
    // `amd64`, `generic`, `pve`, `x86_64`
    let kind = |name: &str| name.rsplit(['-', '.']).next().unwrap_or_default().to_owned();
    let numbers = |name: &str| -> Vec<u64> {
        let parts = name.split(|c: char| !c.is_ascii_digit());
        parts.filter_map(|n| n.parse().ok()).collect()
    };
    let same = installed.iter().filter(|k| kind(k) == kind(running));
    let newest = same.max_by_key(|k| numbers(k))?;
    (!running.is_empty() && numbers(newest) > numbers(running)).then_some(newest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apt_says_what_it_would_install() {
        let text = "Reading package lists...\n\
            The following packages have been kept back:\n  libc6\n\
            Inst bash [5.2.37-2+b10] (5.2.37-3 Debian:13.2/stable [amd64])\n\
            Inst linux-image-6.12.60 (6.12.60-1 Debian-Security:13/stable-security [amd64])\n\
            Inst openssl [3.5.1-1] (3.5.4-1~deb13u1 Debian:13.2/stable, Debian-Security:13/stable-security [amd64]) []\n\
            Inst curl [8.5.0-2ubuntu10.6] (8.5.0-2ubuntu10.7 Ubuntu:24.04/noble-updates [amd64])\n\
            Conf bash (5.2.37-3 Debian:13.2/stable [amd64])\n";
        assert_eq!(
            from_apt(text),
            [
                Update::of("bash", "5.2.37-3", false),
                Update::of("curl", "8.5.0-2ubuntu10.7", false),
                Update::of("openssl", "3.5.4-1~deb13u1", true),
            ]
        );
    }

    #[test]
    fn dnf_says_which_are_for_security() {
        let all = "bash 5.1.8-9.el9\n\nopenssl-libs 1:3.5.1-4.el9\n\n";
        assert_eq!(
            from_dnf(all, "openssl-libs 1:3.5.1-4.el9\n"),
            [
                Update::of("bash", "5.1.8-9.el9", false),
                Update::of("openssl-libs", "1:3.5.1-4.el9", true),
            ]
        );
    }

    #[test]
    fn zypper_says_which_a_security_patch_replaces() {
        let tag = |name: &str, new: &str| {
            format!(
                "<update kind=\"package\" name=\"{name}\" edition=\"{new}\" arch=\"x86_64\" \
                 edition-old=\"1.2-1\"><summary>a &lt; b</summary></update>"
            )
        };
        let xml = format!(
            "<stream><update-status version=\"0.6\"><update-list>\n{}{}</update-list></stream>",
            tag("libz1", "1.2.13-2"),
            tag("bash", "5.2-9")
        );
        let patches = "Name        : openSUSE-2026-12\nDescription :\n    a text\nConflicts   : [2]\n    \
            libz1.x86_64 < 1.2.13-2\n    srcpackage:zlib < 1.2.13-2\n";
        assert_eq!(
            from_zypper(&xml, patches),
            [
                Update::of("bash", "5.2-9", false),
                Update::of("libz1", "1.2.13-2", true),
            ]
        );
        assert_eq!(from_zypper("<update-list>\n</update-list>", ""), []);
    }

    #[test]
    fn pacman_leaves_out_what_the_host_ignores() {
        let text = "bash 5.3.3-2 -> 5.3.9-1\nlinux 6.17.8.arch1-1 -> 6.17.9.arch1-1 [ignored]\n";
        assert_eq!(from_pacman(text), [Update::of("bash", "5.3.9-1", false)]);
    }

    #[test]
    fn a_newer_kernel_needs_a_start() {
        let is = |running: &str, installed: &[&str]| {
            let all: Vec<String> = installed.iter().map(|k| (*k).to_owned()).collect();
            newer_kernel(running, &all).map(str::to_owned)
        };
        let debian = ["6.12.9+deb13-amd64", "6.12.57+deb13-amd64"];
        assert_eq!(is(debian[0], &debian).as_deref(), Some(debian[1]));
        assert_eq!(is(debian[1], &debian), None);
        // Another kind is no newer one, and a container has none.
        assert_eq!(is("6.8.12-4-pve", &["6.17.2-1-amd64"]), None);
        assert_eq!(is("6.8.12-4-pve", &[]), None);
        let red_hat = ["5.14.0-503.el9.x86_64", "5.14.0-570.12.1.el9_6.x86_64"];
        assert_eq!(is(red_hat[0], &red_hat).as_deref(), Some(red_hat[1]));
        // Arch keeps only the new one.
        let arch = ["6.17.9-arch1-1"];
        assert_eq!(is("6.17.8-arch1-1", &arch).as_deref(), Some(arch[0]));
    }
}
