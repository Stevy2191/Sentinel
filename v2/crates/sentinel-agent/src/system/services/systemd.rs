//! Services of systemd.

use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::time::{Duration, Instant};

use super::{FILES_EVERY, Service};
use crate::dbus::{Property, Systemd, Unit};

const SERVICE: &str = ".service";
const SOCKET: &str = ".socket";
/// It ended with a code and not by a signal (`CLD_EXITED`).
const EXITED: i64 = 1;
/// A busy system takes seconds to look through its unit files.
const PATIENCE: Duration = Duration::from_secs(10);
/// They come and go with the people who sign in.
const PERSONAL: [&str; 2] = ["user@", "user-runtime-dir@"];

/// How a service is meant to run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// It stays.
    Stays,
    /// It may end by itself when it is done.
    MayEnd,
    /// It does one thing, or runs only while it is needed, or not on this
    /// machine at all. That it does not run says nothing.
    NotAlways,
}

/// What systemd said the last time and seldom changes.
#[derive(Debug, Default)]
pub struct Source {
    files_asked: Option<Instant>,
    /// Whether it starts by itself, by the name of its file.
    files: HashMap<String, bool>,
    kinds: HashMap<String, Kind>,
}

impl Source {
    pub fn read(&mut self, now: Instant) -> io::Result<Vec<Service>> {
        match Systemd::connect(PATIENCE) {
            Ok(mut systemd) => self.ask(&mut systemd, now),
            // Without a bus there is nobody to ask, as in a container.
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(e) => Err(e),
        }
    }

    fn ask<S: Read + Write>(&mut self, systemd: &mut Systemd<S>, now: Instant) -> io::Result<Vec<Service>> {
        if self
            .files_asked
            .is_none_or(|at| now.duration_since(at) >= FILES_EVERY)
        {
            let files = systemd.unit_files(&["*.service"])?;
            self.files = files
                .into_iter()
                .filter_map(|(path, state)| {
                    let name = path.rsplit('/').next()?.to_owned();
                    Some((name, state.starts_with("enabled")))
                })
                .collect();
            self.kinds.clear();
            self.files_asked = Some(now);
        }
        let mut units = systemd.units(&[], &["*.service"])?;
        // Of other kinds only what failed: a disk that is not there, a timer.
        let failed = systemd.units(&["failed"], &[])?;
        units.extend(failed.into_iter().filter(|u| !u.name.ends_with(SERVICE)));

        let mut found = Vec::new();
        for unit in units {
            if PERSONAL.iter().any(|p| unit.name.starts_with(p)) {
                continue;
            }
            let (state, trouble) = match self.state(systemd, &unit) {
                Ok(Some(how)) => how,
                Ok(None) => continue,
                // It is gone since the list was made.
                Err(e) if e.kind() == io::ErrorKind::Unsupported => continue,
                Err(e) => return Err(e),
            };
            let name = unit.name.strip_suffix(SERVICE).unwrap_or(&unit.name);
            found.push(Service {
                name: name.to_owned(),
                state,
                trouble,
            });
        }
        Ok(found)
    }

    /// How a unit is and whether that is a problem; `None` when there is
    /// nothing to say.
    fn state<S: Read + Write>(
        &mut self,
        systemd: &mut Systemd<S>,
        unit: &Unit,
    ) -> io::Result<Option<(String, bool)>> {
        let itself = self.starts_itself(&unit.name);
        let say = |word: &str, bad| Ok(Some((word.to_owned(), bad)));
        match (unit.active.as_str(), unit.sub.as_str()) {
            ("failed", _) => Ok(Some((why(systemd, unit)?, true))),
            // It ended, and systemd starts it again and again.
            ("activating", "auto-restart") => say("restarting", true),
            _ if !itself => Ok(None),
            ("active" | "reloading", "running" | "reload") => say("running", false),
            ("activating", _) if self.kind(systemd, unit)? != Kind::NotAlways => say("starting", false),
            ("inactive", _) => match self.kind(systemd, unit)? {
                Kind::Stays if waits(systemd, unit)? => say("ended", false),
                Kind::Stays => say("stopped", true),
                Kind::MayEnd => say("ended", false),
                Kind::NotAlways => Ok(None),
            },
            _ => Ok(None),
        }
    }

    fn starts_itself(&self, name: &str) -> bool {
        let of = |name: &str| self.files.get(name).copied();
        // `getty@tty1.service` has the file `getty@.service`.
        let template = name
            .split_once('@')
            .map(|(first, _)| format!("{first}@{SERVICE}"));
        of(name)
            .or_else(|| template.and_then(|t| of(&t)))
            .unwrap_or(false)
    }

    fn kind<S: Read + Write>(&mut self, systemd: &mut Systemd<S>, unit: &Unit) -> io::Result<Kind> {
        if let Some(kind) = self.kinds.get(&unit.name) {
            return Ok(*kind);
        }
        let mut text = |name| {
            Ok::<_, io::Error>(match systemd.of_unit(unit, "Service", name)? {
                Property::Text(text) => text,
                _ => String::new(),
            })
        };
        let kind = match text("Type")?.as_str() {
            "simple" | "exec" if text("Restart")? == "no" => Kind::MayEnd,
            "simple" | "exec" | "forking" | "notify" | "notify-reload" => Kind::Stays,
            // One thing at the start, or only while somebody asks over D-Bus.
            _ => Kind::NotAlways,
        };
        // "Only on real hardware", "only if this file exists".
        let fits = systemd.of_unit(unit, "Unit", "ConditionResult")? != Property::Number(0);
        let kind = if fits { kind } else { Kind::NotAlways };
        self.kinds.insert(unit.name.clone(), kind);
        Ok(kind)
    }
}

/// Whether a service that stopped did so by itself, and a socket wakes it when
/// somebody needs it, as with snapd on a system without snaps.
fn waits<S: Read + Write>(systemd: &mut Systemd<S>, unit: &Unit) -> io::Result<bool> {
    let Property::Texts(by) = systemd.of_unit(unit, "Unit", "TriggeredBy")? else {
        return Ok(false);
    };
    if !by.iter().any(|name| name.ends_with(SOCKET)) {
        return Ok(false);
    }
    let sockets = systemd.units(&["active"], &["*.socket"])?;
    if !sockets.iter().any(|socket| by.contains(&socket.name)) {
        return Ok(false);
    }
    if systemd.of_unit(unit, "Service", "Restart")? != Property::Text("always".to_owned()) {
        return Ok(true);
    }
    // systemd starts this one again however it ends, unless it ends with a code
    // that its file names. Otherwise somebody stopped it, as with Docker, whose
    // containers do not wait for a socket.
    Ok(
        systemd.of_unit(unit, "Service", "ExecMainCode")? == Property::Number(EXITED)
            && systemd.of_unit(unit, "Service", "ExecMainStatus")? != Property::Number(0),
    )
}

/// `failed`, and what systemd knows about it.
pub(crate) fn why<S: Read + Write>(systemd: &mut Systemd<S>, unit: &Unit) -> io::Result<String> {
    if !unit.name.ends_with(SERVICE) {
        return Ok("failed".to_owned());
    }
    let Property::Text(result) = systemd.of_unit(unit, "Service", "Result")? else {
        return Ok("failed".to_owned());
    };
    let more = match result.as_str() {
        "exit-code" => match systemd.of_unit(unit, "Service", "ExecMainStatus")? {
            Property::Number(code) if code != 0 => format!("exit code {code}"),
            _ => String::new(),
        },
        "signal" | "core-dump" => "it crashed".to_owned(),
        "timeout" => "it took too long".to_owned(),
        "watchdog" => "it did not answer".to_owned(),
        "oom-kill" => "out of memory".to_owned(),
        "start-limit-hit" => "it ended too often".to_owned(),
        _ => String::new(),
    };
    Ok(if more.is_empty() {
        "failed".to_owned()
    } else {
        format!("failed, {more}")
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dbus::tests::{bus, list, says, word, words};

    fn number(n: u8) -> Vec<u8> {
        says(2, &[1, b'i', 0, 0, n, 0, 0, 0])
    }

    fn yes(n: u8) -> Vec<u8> {
        says(2, &[1, b'b', 0, 0, n, 0, 0, 0])
    }

    fn row(name: &'static str, active: &'static str, sub: &'static str) -> [&'static str; 9] {
        [name, "What it is", "loaded", active, sub, "", "/u", "", "/"]
    }

    #[test]
    fn services_that_should_run_are_told() -> io::Result<()> {
        let files = list(&[
            &["/lib/systemd/system/backup.service", "enabled"],
            &["/lib/systemd/system/cron.service", "enabled"],
            &["/lib/systemd/system/db.service", "enabled"],
            &["/lib/systemd/system/fsck.service", "static"],
            &["/lib/systemd/system/getty@.service", "enabled"],
            &["/lib/systemd/system/hello.service", "enabled"],
            &["/lib/systemd/system/once.service", "enabled"],
            &["/lib/systemd/system/vm-tools.service", "enabled"],
        ]);
        let units = list(&[
            &row("backup.service", "failed", "failed"),
            &row("cron.service", "active", "running"),
            &row("db.service", "inactive", "dead"),
            &row("fsck.service", "inactive", "dead"),
            &row("getty@tty1.service", "active", "running"),
            &row("gone.service", "failed", "failed"),
            &row("hello.service", "inactive", "dead"),
            &row("loop.service", "activating", "auto-restart"),
            &row("once.service", "active", "exited"),
            &row("user@1000.service", "failed", "failed"),
            &row("vm-tools.service", "inactive", "dead"),
        ]);
        let failed = list(&[
            &row("backup.service", "failed", "failed"),
            &row("srv-data.mount", "failed", "failed"),
        ]);
        let mut systemd = bus(&[
            files,
            units,
            failed,
            // backup: why; db: how it runs, what wakes it; gone; hello; vm-tools.
            word("exit-code"),
            number(3),
            word("notify"),
            yes(1),
            words(&[]),
            says(3, b""),
            word("simple"),
            word("no"),
            yes(1),
            word("simple"),
            word("on-failure"),
            yes(0),
        ])?;
        let found = Source::default().ask(&mut systemd, Instant::now())?;
        let found: Vec<(&str, &str, bool)> = found
            .iter()
            .map(|s| (s.name.as_str(), s.state.as_str(), s.trouble))
            .collect();
        assert_eq!(
            found,
            [
                ("backup", "failed, exit code 3", true),
                ("cron", "running", false),
                ("db", "stopped", true),
                ("getty@tty1", "running", false),
                ("hello", "ended", false),
                ("loop", "restarting", true),
                ("srv-data.mount", "failed", true),
            ]
        );
        Ok(())
    }

    /// What is said of `x.service`, which systemd stopped without an error.
    fn stopped(answers: &[Vec<u8>]) -> io::Result<Vec<(String, bool)>> {
        let mut all = vec![
            list(&[&["/lib/systemd/system/x.service", "enabled"]]),
            list(&[&row("x.service", "inactive", "dead")]),
            list(&[]),
            word("notify"),
            yes(1),
        ];
        all.extend_from_slice(answers);
        let found = Source::default().ask(&mut bus(&all)?, Instant::now())?;
        Ok(found.into_iter().map(|s| (s.state, s.trouble)).collect())
    }

    #[test]
    fn one_that_waits_to_be_woken_is_no_trouble() -> io::Result<()> {
        let ended = [("ended".to_owned(), false)];
        let trouble = [("stopped".to_owned(), true)];
        let waits = list(&[&row("x.socket", "active", "listening")]);
        let other = list(&[&row("y.socket", "active", "listening")]);
        let by = || words(&["x.socket"]);
        // snapd without snaps: it ends with 42, which its file allows.
        assert_eq!(
            stopped(&[by(), waits.clone(), word("always"), number(1), number(42)])?,
            ended
        );
        // Ends when nobody needs it, as libvirtd.
        assert_eq!(stopped(&[by(), waits.clone(), word("on-failure")])?, ended);
        // Somebody stopped Docker: by itself it would never end like this.
        assert_eq!(
            stopped(&[by(), waits.clone(), word("always"), number(1), number(0)])?,
            trouble
        );
        // The same, and it ended by the signal.
        assert_eq!(stopped(&[by(), waits, word("always"), number(2)])?, trouble);
        // Its socket is stopped too, so nothing wakes it.
        assert_eq!(stopped(&[by(), other])?, trouble);
        // A timer does not wake it when somebody asks.
        assert_eq!(stopped(&[words(&["x.timer"])])?, trouble);
        assert_eq!(stopped(&[words(&[])])?, trouble);
        Ok(())
    }
}
