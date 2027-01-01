//! PostgreSQL's own `pg_dump` and `pg_restore`: the only programs Sentinel
//! starts, and only from here (`clippy.toml` refuses it anywhere else).
//!
//! - No shell. The arguments are fixed in this file; none of them comes from
//!   a person, a setting or a device.
//! - The program is looked for in the folder Sentinel's image has it in
//!   (`SENTINEL_PG_DIR`) or on the server's `PATH`.
//! - It gets an environment of its own with only what it needs. The password
//!   goes there, not in the arguments, which other users could see.
#![expect(
    clippy::disallowed_types,
    reason = "the one place that may start a program, see clippy.toml"
)]

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use url::Url;
use zeroize::Zeroizing;

use crate::BackupError;
use crate::file::Contents;

/// Longest a dump or a restore may take.
pub const LIMIT: Duration = Duration::from_secs(6 * 3600);

/// Tables whose rows are in no backup: they are of use for minutes only, and
/// a session that was ended must not come back to life with a restore.
pub const NEVER: &[&str] = &["passkey_ceremonies", "password_resets", "sessions"];

/// Tables whose rows a backup of only the settings leaves out: problems and
/// what belongs to them, the current states (every check is judged anew
/// after a restore), and the list of breached passwords, which can be loaded
/// again. Measurements are left out by [`MEASUREMENTS`]. A new table is in
/// every backup until it is listed here; a test makes sure that nothing in a
/// backup refers to a table that is not.
pub const HISTORY: &[&str] = &[
    "alert_escalations",
    "alert_steps",
    "alert_updates",
    "breached_passwords",
    "check_status",
    "delivery_attempts",
    "moved_hosts",
    "moved_problems",
    "notifications",
    "problem_causes",
    "problem_events",
    "problems",
    "report_mails",
    "report_problems",
    "state_changes",
    "ticket_comments",
    "ticket_jobs",
    "ticket_problems",
    "tickets",
    "trigger_state",
    "webhook_deliveries",
];

/// TimescaleDB keeps the rows of `metrics` and its averages in tables of its
/// own here.
const MEASUREMENTS: &str = "_timescaledb_internal.*";

/// Where the database is, for the programs.
#[derive(Clone)]
pub struct Target {
    env: BTreeMap<&'static str, Zeroizing<String>>,
    programs: Option<PathBuf>,
}

impl std::fmt::Debug for Target {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Target")
            .field("programs", &self.programs)
            .finish_non_exhaustive()
    }
}

fn decoded(text: &str) -> String {
    // Only the escapes: a `+` stays a plus here.
    url::form_urlencoded::parse(text.replace('+', "%2B").as_bytes())
        .next()
        .map(|(k, _)| k.into_owned())
        .unwrap_or_default()
}

impl Target {
    /// From the database URL and the password that may come beside it.
    /// `programs` is the folder with `bin` and `lib`, if not on the `PATH`.
    pub fn new(url: &str, password: Option<&str>, programs: Option<PathBuf>) -> Result<Self, BackupError> {
        let u = Url::parse(url).map_err(|_| BackupError::BadAddress("it is not a URL"))?;
        let mut env = BTreeMap::new();
        let mut set = |name: &'static str, value: String| {
            if !value.is_empty() {
                env.insert(name, Zeroizing::new(value));
            }
        };
        let host = u.host_str().unwrap_or_default();
        set(
            "PGHOST",
            decoded(host.trim_start_matches('[').trim_end_matches(']')),
        );
        set("PGPORT", u.port().map(|p| p.to_string()).unwrap_or_default());
        set("PGUSER", decoded(u.username()));
        set("PGPASSWORD", decoded(u.password().unwrap_or_default()));
        set("PGDATABASE", decoded(u.path().trim_start_matches('/')));
        for (name, value) in u.query_pairs() {
            let to = match name.as_ref() {
                "host" | "hostaddr" => "PGHOST",
                "port" => "PGPORT",
                "user" => "PGUSER",
                "password" => "PGPASSWORD",
                "dbname" => "PGDATABASE",
                "sslmode" | "ssl-mode" => "PGSSLMODE",
                "sslrootcert" | "ssl-root-cert" | "ssl-ca" => "PGSSLROOTCERT",
                "sslcert" | "ssl-cert" => "PGSSLCERT",
                "sslkey" | "ssl-key" => "PGSSLKEY",
                // What only sqlx knows does not matter to the programs.
                _ => continue,
            };
            set(to, value.into_owned());
        }
        if let Some(p) = password {
            set("PGPASSWORD", p.to_owned());
        }
        if !env.contains_key("PGDATABASE") {
            let user = env.get("PGUSER").cloned();
            let user = user.ok_or(BackupError::BadAddress("it names no database"))?;
            env.insert("PGDATABASE", user);
        }
        Ok(Self { env, programs })
    }

    /// The same server, another database.
    pub fn database(&self, name: &str) -> Self {
        let mut t = self.clone();
        t.env.insert("PGDATABASE", Zeroizing::new(name.to_owned()));
        t
    }

    fn command(&self, program: &'static str) -> Command {
        let mut c = match &self.programs {
            Some(dir) => {
                let mut c = Command::new(dir.join("bin").join(program));
                c.env_clear().env("LD_LIBRARY_PATH", dir.join("lib"));
                c
            }
            None => {
                let mut c = Command::new(program);
                c.env_clear();
                if let Some(path) = std::env::var_os("PATH") {
                    c.env("PATH", path);
                }
                c
            }
        };
        c.envs(self.env.iter().map(|(k, v)| (*k, v.as_str())))
            .env("PGAPPNAME", "sentinel-backup")
            .env("PGCONNECT_TIMEOUT", "30")
            // Messages in English, for the log and the page.
            .env("LC_ALL", "C");
        c
    }
}

/// `pg_dump`'s arguments. Pure.
fn dump_args(contents: Contents) -> Vec<String> {
    let mut args: Vec<String> = [
        "--format=custom",
        "--compress=zstd:3",
        "--no-password",
        // Rather fail than hold up the server behind somebody's lock.
        "--lock-wait-timeout=60s",
    ]
    .map(str::to_owned)
    .into();
    let leave_out = |t: &&str| format!("--exclude-table-data=public.{t}");
    args.extend(NEVER.iter().map(leave_out));
    if contents == Contents::Settings {
        args.extend(HISTORY.iter().map(leave_out));
        args.push(format!("--exclude-table-data={MEASUREMENTS}"));
    }
    args
}

/// The ends of a program's pipes that are ours.
struct Pipes {
    stdin: Option<ChildStdin>,
    stdout: Option<ChildStdout>,
}

/// A program that runs, with a thread that collects what it says and one that
/// stops it after `limit`.
struct Running {
    program: &'static str,
    child: Arc<Mutex<Child>>,
    said: std::thread::JoinHandle<String>,
    finished: mpsc::Sender<()>,
    watch: std::thread::JoinHandle<bool>,
}

impl Running {
    fn start(
        mut command: Command,
        program: &'static str,
        limit: Duration,
    ) -> Result<(Self, Pipes), BackupError> {
        let mut child = command.stderr(Stdio::piped()).spawn().map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                BackupError::NoProgram(program)
            } else {
                BackupError::Io {
                    action: "start",
                    path: program.to_owned(),
                    source: e,
                }
            }
        })?;
        let pipes = Pipes {
            stdin: child.stdin.take(),
            stdout: child.stdout.take(),
        };
        let mut stderr = child.stderr.take();
        let said = std::thread::spawn(move || {
            // All of it is read, or the program would wait; the end is kept.
            let (mut kept, mut buf) = (Vec::new(), [0_u8; 4096]);
            while let Some(n) = stderr
                .as_mut()
                .and_then(|s| s.read(&mut buf).ok())
                .filter(|n| *n > 0)
            {
                kept.extend_from_slice(&buf[..n]);
                let extra = kept.len().saturating_sub(16 * 1024);
                kept.drain(..extra);
            }
            String::from_utf8_lossy(&kept).into_owned()
        });
        let child = Arc::new(Mutex::new(child));
        let (finished, wait) = mpsc::channel::<()>();
        let watched = child.clone();
        let watch = std::thread::spawn(move || {
            let late = matches!(wait.recv_timeout(limit), Err(mpsc::RecvTimeoutError::Timeout));
            if late && let Ok(mut c) = watched.lock() {
                let _ = c.kill();
            }
            late
        });
        let running = Self {
            program,
            child,
            said,
            finished,
            watch,
        };
        Ok((running, pipes))
    }

    fn kill(&self) {
        if let Ok(mut c) = self.child.lock() {
            let _ = c.kill();
        }
    }

    /// Waits for the end. The program's pipes must be done with by now.
    fn end(self) -> Result<(), BackupError> {
        // Its messages end when it does.
        let said = self.said.join().unwrap_or_default();
        let _ = self.finished.send(());
        let late = self.watch.join().unwrap_or(false);
        let status = self
            .child
            .lock()
            .map_err(|_| BackupError::TimedOut(self.program))?
            .wait()
            .map_err(|source| BackupError::Io {
                action: "wait for",
                path: self.program.to_owned(),
                source,
            })?;
        if late {
            Err(BackupError::TimedOut(self.program))
        } else if status.success() {
            Ok(())
        } else {
            Err(BackupError::Program {
                program: self.program,
                why: reason(&said, self.program).unwrap_or_else(|| status.to_string()),
            })
        }
    }
}

/// The errors in what a program wrote, without its hints and warnings. Pure.
fn reason(said: &str, program: &str) -> Option<String> {
    let errors: Vec<&str> = said
        .lines()
        .filter_map(|l| {
            let l = l.trim().strip_prefix(program)?.strip_prefix(": ")?;
            Some(l.strip_prefix("error: ").unwrap_or(l))
        })
        .filter(|l| !["warning:", "hint:", "detail:"].iter().any(|w| l.starts_with(w)))
        .collect();
    let lines = if errors.is_empty() {
        said.lines().collect()
    } else {
        errors
    };
    let text = lines[lines.len().saturating_sub(3)..].join("; ");
    let text: String = text.chars().filter(|c| !c.is_control()).take(1000).collect();
    (!text.trim().is_empty()).then_some(text)
}

/// Dumps the database into `out`.
pub fn dump(
    from: &Target,
    contents: Contents,
    out: &mut impl Write,
    limit: Duration,
) -> Result<(), BackupError> {
    let mut command = from.command("pg_dump");
    command
        .args(dump_args(contents))
        .stdin(Stdio::null())
        .stdout(Stdio::piped());
    let (running, pipes) = Running::start(command, "pg_dump", limit)?;
    let copied = match pipes.stdout {
        Some(mut o) => std::io::copy(&mut o, out),
        None => Err(std::io::Error::other("no output")),
    };
    if copied.is_err() {
        running.kill();
    }
    let ended = running.end();
    // A full disk is the reason, not the program that was stopped for it.
    copied.map_err(|source| BackupError::Io {
        action: "write",
        path: "the backup".to_owned(),
        source,
    })?;
    ended
}

/// Restores a dump from `input` into the empty database `to`. The dump is read
/// to its end in any case, because only there does it show that nothing is
/// missing; an error of the input counts before one of the program.
pub fn restore(to: &Target, input: &mut impl Read, limit: Duration) -> Result<(), BackupError> {
    let mut command = to.command("pg_restore");
    // Unlike pg_dump it wants the database as an argument.
    let database = to.env.get("PGDATABASE").map(|d| d.as_str()).unwrap_or_default();
    command
        .args([
            "--no-password",
            "--no-owner",
            "--no-privileges",
            "--exit-on-error",
        ])
        .arg(format!("--dbname={database}"))
        .stdin(Stdio::piped())
        .stdout(Stdio::null());
    let (running, mut pipes) = Running::start(command, "pg_restore", limit)?;
    let mut buf = Zeroizing::new(vec![0_u8; 256 * 1024]);
    let read = loop {
        match input.read(&mut buf) {
            Ok(0) => break Ok(()),
            // It stops reading before the end, and after an error.
            Ok(n) => {
                if pipes
                    .stdin
                    .as_mut()
                    .is_some_and(|i| i.write_all(&buf[..n]).is_err())
                {
                    pipes.stdin = None;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => break Err(e),
        }
    };
    if read.is_err() {
        running.kill();
    }
    drop(pipes);
    let ended = running.end();
    read.map_err(crate::file::read_error)?;
    ended
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(url: &str, password: Option<&str>) -> anyhow::Result<Vec<(&'static str, String)>> {
        let t = Target::new(url, password, None)?;
        Ok(t.env.iter().map(|(k, v)| (*k, v.to_string())).collect())
    }

    #[test]
    fn the_address_goes_into_the_environment() -> anyhow::Result<()> {
        assert_eq!(
            env(
                "postgres://sentinel:a%2Fb%40c+d@db:5433/sen%20tinel?sslmode=require",
                None
            )?,
            [
                ("PGDATABASE", "sen tinel".to_owned()),
                ("PGHOST", "db".to_owned()),
                ("PGPASSWORD", "a/b@c+d".to_owned()),
                ("PGPORT", "5433".to_owned()),
                ("PGSSLMODE", "require".to_owned()),
                ("PGUSER", "sentinel".to_owned()),
            ]
        );
        let own = env("postgres://sentinel:old@[::1]/x", Some("p/w%41"))?;
        assert!(own.contains(&("PGPASSWORD", "p/w%41".to_owned())), "{own:?}");
        assert!(own.contains(&("PGHOST", "::1".to_owned())), "{own:?}");
        let socket = env("postgres:///sentinel?host=/run/postgresql", None)?;
        assert!(
            socket.contains(&("PGHOST", "/run/postgresql".to_owned())),
            "{socket:?}"
        );
        assert!(env("postgres://me@db", None)?.contains(&("PGDATABASE", "me".to_owned())));
        Ok(())
    }

    #[test]
    fn the_password_shows_nowhere() -> anyhow::Result<()> {
        let t = Target::new("postgres://u:hunter2@db/x", None, None)?;
        assert!(!format!("{t:?}").contains("hunter2"));
        let c = t.command("pg_dump");
        assert!(c.get_args().next().is_none());
        assert!(
            !dump_args(Contents::Settings)
                .iter()
                .any(|a| a.contains("hunter2"))
        );
        Ok(())
    }

    #[test]
    fn settings_only_leaves_out_history() {
        let full = dump_args(Contents::Full);
        assert!(full.contains(&"--exclude-table-data=public.sessions".to_owned()));
        assert!(
            !full
                .iter()
                .any(|a| a.contains("problems") || a.contains("timescale"))
        );
        let settings = dump_args(Contents::Settings);
        assert!(settings.contains(&"--exclude-table-data=public.problems".to_owned()));
        assert!(settings.contains(&"--exclude-table-data=_timescaledb_internal.*".to_owned()));
    }

    #[test]
    fn the_reason_is_the_error_not_the_hints() {
        let said = "pg_dump: warning: there are circular foreign-key constraints\n\
                    pg_dump: hint: You might not be able to\n\
                    pg_dump: error: connection to server failed: no password supplied\n";
        assert_eq!(
            reason(said, "pg_dump").as_deref(),
            Some("connection to server failed: no password supplied")
        );
        assert_eq!(
            reason("ld.so: cannot open x\n", "pg_dump").as_deref(),
            Some("ld.so: cannot open x")
        );
        assert_eq!(reason("", "pg_dump"), None);
    }

    #[test]
    fn a_program_that_is_not_there() -> anyhow::Result<()> {
        let t = Target::new("postgres://u@db/x", None, Some("/nonexistent".into()))?;
        let err = dump(&t, Contents::Full, &mut Vec::new(), LIMIT);
        assert!(matches!(err, Err(BackupError::NoProgram("pg_dump"))), "{err:?}");
        Ok(())
    }

    #[cfg(unix)]
    fn script(body: &str) -> anyhow::Result<(tempfile::TempDir, Target)> {
        script_as("pg_dump", body)
    }

    #[cfg(unix)]
    fn script_as(program: &str, body: &str) -> anyhow::Result<(tempfile::TempDir, Target)> {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir()?;
        std::fs::create_dir(tmp.path().join("bin"))?;
        let path = tmp.path().join("bin").join(program);
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n"))?;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))?;
        let t = Target::new("postgres://u:pw@db/x", None, Some(tmp.path().into()))?;
        Ok((tmp, t))
    }

    #[cfg(unix)]
    #[test]
    fn a_failure_gives_its_reason_and_a_hang_ends() -> anyhow::Result<()> {
        let (_tmp, t) = script("echo data; echo 'pg_dump: error: no such thing' >&2; exit 1")?;
        let mut out = Vec::new();
        let err = dump(&t, Contents::Full, &mut out, LIMIT).expect_err("it failed");
        assert_eq!(err.to_string(), "pg_dump failed: no such thing");
        assert_eq!(out, b"data\n");
        let (_tmp, t) = script("exec /bin/sleep 60")?;
        let err = dump(&t, Contents::Full, &mut Vec::new(), Duration::from_millis(200));
        assert!(matches!(err, Err(BackupError::TimedOut("pg_dump"))), "{err:?}");
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn a_full_disk_stops_the_program() -> anyhow::Result<()> {
        struct Full;
        impl Write for Full {
            fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
                Err(std::io::ErrorKind::StorageFull.into())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let (_tmp, t) = script("while echo data; do :; done")?;
        let err = dump(&t, Contents::Full, &mut Full, LIMIT).expect_err("no room");
        assert!(matches!(err, BackupError::Io { action: "write", .. }), "{err}");
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn it_gets_only_what_it_needs_from_the_environment() -> anyhow::Result<()> {
        let (_tmp, t) = script("/usr/bin/env")?;
        let mut out = Vec::new();
        dump(&t, Contents::Full, &mut out, LIMIT)?;
        let text = String::from_utf8(out)?;
        assert!(text.contains("PGPASSWORD=pw\n"), "{text}");
        assert!(!text.contains("CARGO") && !text.contains("HOME="), "{text}");
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn a_restore_reads_to_the_end() -> anyhow::Result<()> {
        // The program is content long before; the end of the input is not.
        struct CutOff(usize);
        impl Read for CutOff {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                if self.0 == 0 {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        BackupError::CutOff,
                    ));
                }
                self.0 -= 1;
                Ok(buf.len())
            }
        }
        let (_tmp, t) = script_as("pg_restore", "exit 0")?;
        restore(&t, &mut std::io::repeat(7).take(5_000_000), LIMIT)?;
        let err = restore(&t, &mut CutOff(20), LIMIT);
        assert!(matches!(err, Err(BackupError::CutOff)), "{err:?}");
        let (_tmp, t) = script_as(
            "pg_restore",
            "echo 'pg_restore: error: could not execute query' >&2; exit 1",
        )?;
        let err = restore(&t, &mut std::io::repeat(7).take(5_000_000), LIMIT).expect_err("it failed");
        assert_eq!(err.to_string(), "pg_restore failed: could not execute query");
        Ok(())
    }
}
