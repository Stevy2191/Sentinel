//! Scripts that somebody put in the agent's folder on this host. Each line
//! that they print is a check. The server cannot add or name one: what runs
//! here is decided here.

#![allow(
    clippy::disallowed_types,
    reason = "it runs the files that only an administrator of this host can put in one folder, \
              never with words from the server, see clippy.toml"
)]

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use sentinel_core::agent::catalog;
use sentinel_core::agent::scripts::{Line, MAX_CHECKS, line, write};

use crate::system::Word;

/// How often they run. Those in a folder inside whose name is a number run
/// each so many seconds.
const EVERY: Duration = Duration::from_secs(60);
const LONGEST: u64 = 86_400;
/// Between two looks which are due.
const LOOK: Duration = Duration::from_secs(10);
/// One that takes longer is stopped, with everything it started.
const LIMIT: Duration = Duration::from_secs(30);
/// What is read of its output.
const MOST: u64 = 256 << 10;
const FILES: usize = 100;

/// Runs them one after the other, in a thread.
#[derive(Debug, Default)]
pub struct Scripts(Arc<Mutex<Now>>);

#[derive(Debug, Default)]
struct Now {
    folder: Option<PathBuf>,
    /// By file.
    ran: BTreeMap<PathBuf, Ran>,
    busy: bool,
    looked: Option<Instant>,
}

#[derive(Debug, Clone)]
struct Ran {
    at: Instant,
    /// Its lines, or why there are none.
    said: Result<(Vec<Line>, Option<String>), String>,
}

fn open(now: &Mutex<Now>) -> MutexGuard<'_, Now> {
    now.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Scripts {
    pub fn within(&self, folder: PathBuf) {
        open(&self.0).folder = Some(folder);
    }

    /// All of them run again now.
    pub fn hurry(&self) {
        let mut now = open(&self.0);
        let long_ago = Instant::now().checked_sub(Duration::from_secs(2 * LONGEST));
        now.looked = None;
        for ran in now.ran.values_mut() {
            ran.at = long_ago.unwrap_or(ran.at);
        }
    }

    /// What they said the last time. Starts those that are due.
    pub fn read(&self, at: Instant) -> Vec<Word> {
        let mut now = open(&self.0);
        if !now.busy
            && now.folder.is_some()
            && now.looked.is_none_or(|t| at.saturating_duration_since(t) >= LOOK)
        {
            now.looked = Some(at);
            now.busy = true;
            let shared = Arc::clone(&self.0);
            if let Err(e) = std::thread::Builder::new()
                .name("scripts".into())
                .spawn(move || round(&shared))
            {
                tracing::warn!(error = %e, "the agent cannot run scripts");
                now.busy = false;
            }
        }
        words(&now.ran)
    }
}

fn words(all: &BTreeMap<PathBuf, Ran>) -> Vec<Word> {
    let mut words = Vec::new();
    let mut checks: BTreeMap<&str, &Line> = BTreeMap::new();
    for (path, ran) in all {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let text = match &ran.said {
            Err(why) => format!("failed, {why}"),
            Ok((lines, trouble)) => {
                let mut trouble = trouble.clone();
                for line in lines {
                    if checks.contains_key(line.name.as_str()) {
                        trouble.get_or_insert(format!("two checks are called {}", line.name));
                    } else if checks.len() >= MAX_CHECKS {
                        trouble.get_or_insert(format!("a server can have {MAX_CHECKS} of these checks"));
                    } else {
                        checks.insert(&line.name, line);
                    }
                }
                match (trouble, lines.len()) {
                    (Some(why), _) => format!("failed, {why}"),
                    (None, 1) => "worked, 1 check".to_owned(),
                    (None, n) => format!("worked, {n} checks"),
                }
            }
        };
        words.push(Word::of(catalog::SCRIPT_STATE, &clean(&name), &clean(&text)));
    }
    for (name, line) in checks {
        let text = format!("{}, {}", line.how.word(), line.text);
        words.push(Word::of(catalog::SCRIPT_CHECK, name, &text));
        if !line.numbers.is_empty() {
            words.push(Word::of(catalog::SCRIPT_NUMBERS, name, &write(&line.numbers)));
        }
    }
    words
}

fn clean(text: &str) -> String {
    let good = |c: char| if c.is_control() { ' ' } else { c };
    text.chars().map(good).take(250).collect()
}

/// Runs those that are due, once.
fn round(shared: &Mutex<Now>) {
    let folder = open(shared).folder.clone().unwrap_or_default();
    let found = files(&folder);
    open(shared).ran.retain(|path, _| found.contains_key(path));
    for (path, fit) in found {
        let due = {
            let now = open(shared);
            let every = every(&path);
            now.ran.get(&path).is_none_or(|r| r.at.elapsed() >= every)
        };
        if due {
            let at = Instant::now();
            let said = fit.and_then(|()| run(&path, LIMIT)).map(|text| checks(&text));
            open(shared).ran.insert(path, Ran { at, said });
        }
    }
    open(shared).busy = false;
}

fn checks(text: &str) -> (Vec<Line>, Option<String>) {
    let mut lines = Vec::new();
    let mut trouble = None;
    for (n, one) in text.lines().enumerate().filter(|(_, l)| !l.trim().is_empty()) {
        match line(one) {
            Ok(line) => lines.push(line),
            Err(why) => {
                trouble.get_or_insert(format!("line {}: {why}", n + 1));
            }
        }
    }
    (lines, trouble)
}

fn every(path: &Path) -> Duration {
    // Those of a round do not begin at the same moment as those of the last.
    let within = path.parent().and_then(Path::file_name).and_then(|n| n.to_str());
    let seconds = within.and_then(|n| n.parse().ok()).unwrap_or(0_u64);
    Duration::from_secs(seconds.min(LONGEST)).max(EVERY) - LOOK / 2
}

type Fit = Result<(), String>;

/// The scripts, and whether each may run.
fn files(folder: &Path) -> BTreeMap<PathBuf, Fit> {
    let mut all = BTreeMap::new();
    if !folder.exists() {
        return all;
    }
    let mut waiting = vec![(folder.to_owned(), only_ours(folder))];
    while let Some((place, fit)) = waiting.pop() {
        let Ok(entries) = fs::read_dir(&place) else {
            continue;
        };
        for entry in entries.flatten() {
            let (path, name) = (entry.path(), entry.file_name());
            let name = name.to_string_lossy();
            let Ok(about) = fs::metadata(&path) else { continue };
            let fit = || fit.clone().and_then(|()| only_ours(&path));
            if about.is_dir() {
                if place == folder && name.parse::<u64>().is_ok() {
                    waiting.push((path.clone(), fit()));
                }
            } else if !name.starts_with('.') && is_script(&path, &about) && all.len() < FILES {
                let fit = fit();
                all.insert(path, fit);
            }
        }
    }
    all
}

/// On Linux what may be run; others are notes or backups.
#[cfg(unix)]
fn is_script(_: &Path, about: &fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    about.is_file() && about.permissions().mode() & 0o111 != 0
}

#[cfg(windows)]
fn is_script(path: &Path, about: &fs::Metadata) -> bool {
    let kind = path.extension().and_then(|e| e.to_str()).unwrap_or_default();
    let known = ["ps1", "bat", "cmd", "exe"];
    about.is_file() && known.iter().any(|k| kind.eq_ignore_ascii_case(k))
}

/// Nobody but root may have written it. Otherwise any account of this host
/// could have the agent run something.
#[cfg(unix)]
fn only_ours(path: &Path) -> Fit {
    use std::os::unix::fs::MetadataExt;
    let about = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if about.file_type().is_symlink() {
        return Err("it is a link; put the file itself here".to_owned());
    }
    // In the tests nobody is root.
    let root = about.uid() == 0 || (cfg!(test) && about.uid() == rustix::process::getuid().as_raw());
    if !root {
        return Err(format!(
            "it must belong to root: sudo chown root: {}",
            path.display()
        ));
    }
    if about.mode() & 0o022 != 0 {
        return Err(format!(
            "others may change it: sudo chmod go-w {}",
            path.display()
        ));
    }
    Ok(())
}

/// The folder is inside the agent's own, which the installer keeps to the
/// administrators and the system.
#[cfg(windows)]
fn only_ours(path: &Path) -> Fit {
    let about = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if about.file_type().is_symlink() {
        return Err("it is a link; put the file itself here".to_owned());
    }
    Ok(())
}

fn command(path: &Path) -> Command {
    #[cfg(windows)]
    if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("ps1")) {
        let windows = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
        let shell = Path::new(&windows).join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
        let mut command = Command::new(shell);
        command
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-File",
            ])
            .arg(path);
        return command;
    }
    Command::new(path)
}

/// What a script prints, unless it takes too long.
fn run(path: &Path, limit: Duration) -> Result<String, String> {
    let mut command = command(path);
    if let Some(folder) = path.parent() {
        command.current_dir(folder);
    }
    let (status, out, errors) = output(command, limit, MOST)?;
    if out.trim().is_empty() {
        let why = errors.lines().find(|l| !l.trim().is_empty());
        return Err(match why {
            Some(why) => format!("it printed no check: {}", why.trim()),
            None => format!("it printed nothing ({status})"),
        });
    }
    Ok(out)
}

/// How a program ended and what it wrote, of each kind the first `most` bytes.
/// When it takes too long, all that it started is stopped too.
pub(crate) fn output(
    mut command: Command,
    limit: Duration,
    most: u64,
) -> Result<(ExitStatus, String, String), String> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    // A group of its own, so that all of it can be stopped.
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let mut child = command
        .spawn()
        .map_err(|e| format!("it cannot be started: {e}"))?;
    // When memory runs out, it goes before the agent does.
    #[cfg(target_os = "linux")]
    let _ = fs::write(format!("/proc/{}/oom_score_adj", child.id()), "1000");
    let out = child.stdout.take().map(|from| reads(from, most));
    let errors = child.stderr.take().map(|from| reads(from, most));
    let until = Instant::now() + limit;
    let ended = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if Instant::now() < until => std::thread::sleep(Duration::from_millis(50)),
            _ => break None,
        }
    };
    // Also what it left running: that would hold the output open.
    stop(&mut child);
    let read = |from: Option<Receiver<Vec<u8>>>| {
        let bytes = from.and_then(|f| f.recv_timeout(Duration::from_secs(2)).ok());
        String::from_utf8_lossy(&bytes.unwrap_or_default()).into_owned()
    };
    let (out, errors) = (read(out), read(errors));
    match ended {
        Some(status) => Ok((status, out, errors)),
        None => Err(format!("it took longer than {} seconds", limit.as_secs())),
    }
}

fn reads(mut from: impl Read + Send + 'static, most: u64) -> Receiver<Vec<u8>> {
    let (say, hear) = channel();
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = Read::by_ref(&mut from).take(most).read_to_end(&mut bytes);
        // The rest is read and forgotten, so that it does not wait for that.
        let _ = io::copy(&mut from, &mut io::sink());
        let _ = say.send(bytes);
    });
    hear
}

#[cfg(unix)]
fn stop(child: &mut Child) {
    use rustix::process::{Pid, Signal, kill_process_group};
    if let Some(group) = i32::try_from(child.id()).ok().and_then(Pid::from_raw) {
        let _ = kill_process_group(group, Signal::KILL);
    }
    let _ = child.kill();
    let _ = child.wait();
}

#[cfg(windows)]
fn stop(child: &mut Child) {
    if matches!(child.try_wait(), Ok(None)) {
        let windows = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
        let _ = Command::new(Path::new(&windows).join(r"System32\taskkill.exe"))
            .args(["/T", "/F", "/PID", &child.id().to_string()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// The folder for them, beside the settings.
pub fn folder(config: &Path) -> PathBuf {
    config.parent().unwrap_or(Path::new("/")).join("checks")
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

    fn script(folder: &Path, name: &str, text: &str) -> io::Result<PathBuf> {
        let path = folder.join(name);
        fs::write(&path, format!("#!/bin/sh\n{text}\n"))?;
        fs::set_permissions(&path, PermissionsExt::from_mode(0o755))?;
        Ok(path)
    }

    #[test]
    fn only_scripts_that_nobody_else_can_change() -> Result {
        let dir = tempfile::tempdir()?;
        fs::set_permissions(dir.path(), PermissionsExt::from_mode(0o755))?;
        for sub in ["300", "old"] {
            fs::create_dir(dir.path().join(sub))?;
            fs::set_permissions(dir.path().join(sub), PermissionsExt::from_mode(0o755))?;
        }
        script(dir.path(), "good", "")?;
        script(&dir.path().join("300"), "slow", "")?;
        script(&dir.path().join("old"), "unused", "")?;
        fs::write(dir.path().join("notes.txt"), "not a script")?;
        let open = script(dir.path(), "open", "")?;
        fs::set_permissions(&open, PermissionsExt::from_mode(0o777))?;
        std::os::unix::fs::symlink(dir.path().join("good"), dir.path().join("link"))?;
        let found = files(dir.path());
        let names: Vec<(String, bool)> = found
            .iter()
            .map(|(p, fit)| {
                (
                    p.file_name().unwrap_or_default().to_string_lossy().into(),
                    fit.is_ok(),
                )
            })
            .collect();
        let is = |name: &str, fit| (name.to_owned(), fit);
        assert_eq!(
            names,
            [
                is("slow", true),
                is("good", true),
                is("link", false),
                is("open", false)
            ]
        );
        assert_eq!(every(&dir.path().join("300/slow")), Duration::from_secs(295));
        assert_eq!(every(&dir.path().join("good")), Duration::from_secs(55));
        // Whoever can write in the folder can put any file there.
        fs::set_permissions(dir.path(), PermissionsExt::from_mode(0o775))?;
        assert!(files(dir.path()).values().all(std::result::Result::is_err));
        assert!(files(&dir.path().join("none")).is_empty());
        Ok(())
    }

    #[test]
    fn it_runs_and_is_stopped_in_time() -> Result {
        let dir = tempfile::tempdir()?;
        let long = Duration::from_secs(20);
        let good = script(dir.path(), "good", "echo '0 a - fine'; exit 1")?;
        assert_eq!(run(&good, long)?, "0 a - fine\n");
        let bad = script(dir.path(), "bad", "echo; echo 'no such thing' >&2")?;
        assert_eq!(
            run(&bad, long).err().as_deref(),
            Some("it printed no check: no such thing")
        );
        let much = script(
            dir.path(),
            "much",
            "head -c 3000000 /dev/zero | tr '\\0' 'x'; echo",
        )?;
        assert_eq!(run(&much, long)?.len() as u64, MOST);

        // Something that it starts and that keeps the output open.
        let left = script(dir.path(), "left", "sleep 60 &\necho '0 a - fine'")?;
        let began = Instant::now();
        assert_eq!(run(&left, long)?, "0 a - fine\n");
        let slow = script(dir.path(), "slow", "sleep 60 | sleep 60")?;
        let why = run(&slow, Duration::from_secs(1)).err();
        assert_eq!(why.as_deref(), Some("it took longer than 1 seconds"));
        assert!(began.elapsed() < Duration::from_secs(15), "nothing is waited for");
        Ok(())
    }

    #[test]
    fn what_they_say_is_reported() -> Result {
        let dir = tempfile::tempdir()?;
        fs::set_permissions(dir.path(), PermissionsExt::from_mode(0o755))?;
        script(
            dir.path(),
            "a",
            "echo '0 \"Backup age\" hours=7;26 Fine, 7 hours'; echo '2 Mail - down'",
        )?;
        script(dir.path(), "b", "echo '1 Mail - again'; echo; echo 'what'")?;
        let scripts = Scripts::default();
        assert!(scripts.read(Instant::now()).is_empty());
        scripts.within(dir.path().to_owned());
        let mut words = Vec::new();
        for _ in 0..2_000 {
            words = scripts.read(Instant::now());
            if words.len() == 5 {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(
            words,
            [
                Word::of(catalog::SCRIPT_STATE, "a", "worked, 2 checks"),
                Word::of(
                    catalog::SCRIPT_STATE,
                    "b",
                    "failed, line 3: a line looks like this: 0 \"Name\" - Text"
                ),
                Word::of(catalog::SCRIPT_CHECK, "Backup age", "ok, Fine, 7 hours"),
                Word::of(catalog::SCRIPT_NUMBERS, "Backup age", "hours=7"),
                Word::of(catalog::SCRIPT_CHECK, "Mail", "critical, down"),
            ]
        );
        Ok(())
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn powershell_and_batch_files_run() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let long = Duration::from_secs(60);
        let file = |name: &str, text: &str| {
            let path = dir.path().join(name);
            fs::write(&path, text).map(|()| path)
        };
        let shell = file("a.ps1", "Write-Output '0 \"Shell\" n=1 Fine'")?;
        assert_eq!(run(&shell, long)?.trim(), "0 \"Shell\" n=1 Fine");
        let batch = file("b.cmd", "@echo 1 Batch - Late\r\n")?;
        assert_eq!(run(&batch, long)?.trim(), "1 Batch - Late");
        file("notes.txt", "0 Notes - none")?;
        assert_eq!(files(dir.path()).len(), 2);
        let slow = file("c.ps1", "Start-Sleep 100")?;
        let began = Instant::now();
        assert!(run(&slow, Duration::from_secs(1)).is_err());
        assert!(began.elapsed() < Duration::from_secs(30));
        Ok(())
    }
}
