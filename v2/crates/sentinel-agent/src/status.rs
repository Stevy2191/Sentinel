//! `sentinel-agent status`: whether this host reports, and in plain words what
//! is wrong when it does not. The agent leaves a note of how it stands; the
//! rest is looked at now, from the same host and the same way.

use std::fmt::Write as _;
use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::config::{Config, Paths};
use crate::link::Https;
use crate::{clock, sentinel_version};

/// The agent writes at least this often (milliseconds).
pub(crate) const EVERY: i64 = 60_000;
/// A note older than this is from an agent that does not run any more. It may
/// wait 30 s for an answer before it writes the next.
const OLD: i64 = 3 * EVERY;
/// Seconds that a clock may be off before it is worth a word.
const OFF: i64 = 60;

/// How the agent stands with its server.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Standing {
    /// It has not said hello since it started, or has a new key.
    New,
    /// A person must approve it.
    Waiting,
    Trusted,
    Revoked,
}

/// What the agent leaves in its folder for `status`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    /// When it wrote this (milliseconds since 1970).
    pub at: i64,
    /// It ended by itself or was told to.
    pub stopped: bool,
    pub standing: Standing,
    /// Why it waits for approval, as the server calls it.
    #[serde(default)]
    pub reason: Option<String>,
    /// When the server last answered.
    pub answered: Option<i64>,
    /// Why it does not, since the last answer.
    pub problem: Option<String>,
    /// Reports that wait on disk.
    pub waiting: u32,
}

impl Note {
    /// Its file, in the agent's folder.
    pub(crate) const FILE: &str = "status.json";

    /// Of one that another program wrote.
    pub(crate) fn parse(file: std::fs::File) -> Option<Self> {
        serde_json::from_reader(io::Read::take(file, 64 * 1024)).ok()
    }

    pub fn write(&self, state: &Path) -> io::Result<()> {
        // Not `write_private`: there is no harm in losing it, and it would
        // wake a sleeping disk every minute.
        let new = state.join("status.new");
        std::fs::write(&new, serde_json::to_vec(self)?)?;
        std::fs::rename(new, state.join(Self::FILE))
    }

    pub(crate) fn read(state: &Path) -> io::Result<Option<Self>> {
        match std::fs::read(state.join(Self::FILE)) {
            Ok(bytes) => Ok(serde_json::from_slice(&bytes).ok()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }
}

/// The answer to "does it work?".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Works,
    /// Nothing is wrong, but it does not report yet.
    NotYet,
    Wrong,
}

#[derive(Debug, Default)]
struct Lines {
    text: String,
    wrong: bool,
}

impl Lines {
    fn add(&mut self, mark: &str, what: &str, text: &str) {
        let _ = writeln!(self.text, "  {mark:<5}  {what:<10}  {text}");
    }
    fn good(&mut self, what: &str, text: &str) {
        self.add("ok", what, text);
    }
    fn wait(&mut self, what: &str, text: &str) {
        self.add("wait", what, text);
    }
    fn wrong(&mut self, what: &str, text: &str) {
        self.wrong = true;
        self.add("WRONG", what, text);
    }
}

/// Looks at everything. The text is for a person.
pub fn look(paths: &Paths) -> (Verdict, String) {
    let mut lines = Lines::default();
    let config = match Config::read(&paths.config) {
        Ok(config) => config,
        Err(e) => {
            lines.wrong("Settings", &e.to_string());
            return finish(lines, None);
        }
    };
    lines.good("Settings", &format!("reports to {}", config.server));
    match Https::new(&config.url, config.proxy.as_deref()).look(&config.server) {
        Ok(seen) => {
            lines.good("Server", &format!("answers, Sentinel {}", seen.version));
            clock_line(&mut lines, seen.ahead);
        }
        Err(e) => lines.wrong("Server", &format!("{}: {e}", config.server)),
    }
    let note = match Note::read(&paths.state) {
        Ok(note) => note,
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {
            lines.wrong(
                "Agent",
                if cfg!(windows) {
                    "only administrators may see how it stands; open PowerShell as an administrator"
                } else {
                    "only root may see how it stands; use sudo"
                },
            );
            return finish(lines, None);
        }
        Err(e) => {
            lines.wrong("Agent", &format!("{}: {e}", paths.state.display()));
            return finish(lines, None);
        }
    };
    let standing = agent_lines(&mut lines, note.as_ref(), clock::now());
    finish(lines, standing)
}

fn finish(lines: Lines, standing: Option<Standing>) -> (Verdict, String) {
    let verdict = match standing {
        _ if lines.wrong => Verdict::Wrong,
        Some(Standing::Trusted) => Verdict::Works,
        _ => Verdict::NotYet,
    };
    let end = match verdict {
        Verdict::Works => "This host reports to Sentinel.",
        Verdict::NotYet if standing == Some(Standing::Waiting) => {
            "Nothing is wrong. This host reports as soon as it is approved."
        }
        Verdict::NotYet => "This host does not report yet.",
        Verdict::Wrong => "Something is wrong; see above.",
    };
    let text = format!("sentinel-agent {}\n\n{}\n{end}\n", sentinel_version(), lines.text);
    (verdict, text)
}

fn clock_line(lines: &mut Lines, ahead: Option<i64>) {
    let Some(ahead) = ahead else { return };
    if ahead.abs() <= OFF {
        lines.good("Clock", "agrees with the server's");
        return;
    }
    let way = if ahead > 0 { "ahead of" } else { "behind" };
    // Sentinel corrects it, so reports still come.
    let text = format!(
        "{} {way} the server's; Sentinel corrects this, but set the clock right",
        length(ahead.abs())
    );
    lines.add("note", "Clock", &text);
}

fn agent_lines(lines: &mut Lines, note: Option<&Note>, now: i64) -> Option<Standing> {
    let Some(note) = note else {
        lines.wrong("Agent", "has not run yet; start it, or look in its log");
        log_line(lines);
        return None;
    };
    let ago = |at: i64| length((now - at).max(0) / 1000);
    if note.stopped || now - note.at > OLD {
        lines.wrong("Agent", &format!("does not run; it did {} ago", ago(note.at)));
        log_line(lines);
        return None;
    }
    lines.good("Agent", "runs");
    if let Some(problem) = &note.problem {
        lines.wrong("Reports", problem);
    }
    if note.waiting > 0 {
        let waits = format!("{} minutes wait on disk and are sent later", note.waiting);
        lines.add("note", "Reports", &waits);
    }
    match note.standing {
        Standing::Trusted => {
            if let (None, Some(at)) = (&note.problem, note.answered) {
                lines.good(
                    "Reports",
                    &format!("the server took the last one {} ago", ago(at)),
                );
            }
        }
        Standing::Waiting => {
            lines.wait(
                "Approval",
                "open Hosts > Agents in Sentinel, and approve this server there",
            );
            if let Some(why) = note.reason.as_deref().and_then(why) {
                lines.add("", "", why);
            }
        }
        Standing::Revoked => lines.wrong(
            "Approval",
            "this agent was removed in Sentinel; uninstall it, or install it again with a new token",
        ),
        Standing::New => {
            if note.problem.is_none() {
                lines.wait("Approval", "the agent has not heard from the server yet");
            }
        }
    }
    Some(note.standing)
}

/// Why it waits, and what to do about it. `None` for what only a newer server knows.
fn why(reason: &str) -> Option<&'static str> {
    Some(match reason {
        "same_name" => "Sentinel has a host with this name already. If that is this server, choose that host",
        "same_address" => {
            "Sentinel has a host with this address already. If that is this server, choose that host"
        }
        "copy" => "it is a copy of another server, with the agent in it",
        "host_has_agent" => {
            "the host in Sentinel has another agent that reports. If this server was installed again, choose that host"
        }
        "several_hosts" => "more than one host in Sentinel fits this server. Choose the right one",
        "other_host" => "the command was made for another host. Choose the right one",
        "no_name" => "this server has no name",
        "clone" => "it is a copy of another server. Approve each of the two",
        "no_token" => "it was installed without an install token",
        "unknown_token" => "Sentinel does not know the install token",
        "revoked_token" => "the install token was taken back",
        "used_token" => "the install token was used for as many servers as it is for",
        "expired_token" => "the install token has expired",
        "wrong_address" => "the install token may not be used from this server's address",
        _ => return None,
    })
}

fn log_line(lines: &mut Lines) {
    let how = if cfg!(windows) {
        r"its log is agent.log in %ProgramData%\Sentinel Agent\state"
    } else {
        "start: systemctl restart sentinel-agent   log: journalctl -u sentinel-agent"
    };
    lines.add("", "", how);
}

/// `3 min`, for people.
fn length(seconds: i64) -> String {
    match seconds {
        ..120 => format!("{seconds} s"),
        120..7_200 => format!("{} min", seconds / 60),
        7_200..172_800 => format!("{} h", seconds / 3_600),
        _ => format!("{} days", seconds / 86_400),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 10_000_000;

    fn note(standing: Standing) -> Note {
        Note {
            at: NOW - 5_000,
            stopped: false,
            standing,
            reason: None,
            answered: Some(NOW - 20_000),
            problem: None,
            waiting: 0,
        }
    }

    fn says(note: Option<&Note>) -> (Verdict, String) {
        let mut lines = Lines::default();
        let standing = agent_lines(&mut lines, note, NOW);
        finish(lines, standing)
    }

    #[test]
    fn it_says_what_is_wrong() {
        let trusted = note(Standing::Trusted);
        let away = Note {
            problem: Some("the server cannot be reached: nothing listens".to_owned()),
            waiting: 12,
            ..trusted.clone()
        };
        let old = Note {
            at: NOW - 600_000,
            ..trusted.clone()
        };
        let stopped = Note {
            stopped: true,
            ..trusted.clone()
        };
        let same_name = Note {
            reason: Some("same_name".to_owned()),
            ..note(Standing::Waiting)
        };
        for (note, verdict, words) in [
            (Some(&trusted), Verdict::Works, "took the last one 20 s ago"),
            (Some(&away), Verdict::Wrong, "12 minutes wait on disk"),
            (Some(&old), Verdict::Wrong, "does not run; it did 10 min ago"),
            (Some(&stopped), Verdict::Wrong, "does not run"),
            (None, Verdict::Wrong, "has not run yet"),
            (
                Some(&note(Standing::Waiting)),
                Verdict::NotYet,
                "approve this server there",
            ),
            (Some(&same_name), Verdict::NotYet, "a host with this name already"),
            (
                Some(&note(Standing::Revoked)),
                Verdict::Wrong,
                "was removed in Sentinel",
            ),
            (Some(&note(Standing::New)), Verdict::NotYet, "not heard from"),
        ] {
            let (is, text) = says(note);
            assert_eq!(is, verdict, "{text}");
            assert!(text.contains(words), "{words}: {text}");
        }
    }

    #[test]
    fn a_wrong_clock_is_only_a_note() {
        for (ahead, words) in [
            (Some(30), "agrees"),
            (Some(600), "10 min ahead of"),
            (Some(-90_000), "25 h behind"),
            (None, ""),
        ] {
            let mut lines = Lines::default();
            clock_line(&mut lines, ahead);
            assert!(lines.text.contains(words) && !lines.wrong, "{}", lines.text);
        }
    }

    #[test]
    fn a_note_is_read_back() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        assert_eq!(Note::read(dir.path())?, None);
        let note = note(Standing::Waiting);
        note.write(dir.path())?;
        assert_eq!(Note::read(dir.path())?, Some(note));
        Ok(())
    }

    #[test]
    fn without_settings_it_says_so() {
        let paths = Paths {
            config: "/nonexistent/agent.toml".into(),
            state: "/nonexistent".into(),
        };
        let (verdict, text) = look(&paths);
        assert!(verdict == Verdict::Wrong && text.contains("agent.toml"), "{text}");
    }
}
