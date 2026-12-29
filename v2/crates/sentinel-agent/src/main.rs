//! The Sentinel 2 agent: one small program for Linux and Windows. See
//! `docs/dev/agent.md`.

use std::path::Path;
use std::process::ExitCode;
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

use sentinel_agent::config::Paths;
use sentinel_agent::engine::End;
use sentinel_agent::status::{self, Verdict};
use sentinel_agent::{logs, sentinel_version, work};

const HELP: &str = "
  sentinel-agent status [--wait SECONDS]
      Says whether this host reports to Sentinel, and what is wrong if not.
  sentinel-agent setup --server ADDRESS [--token TOKEN] [--proxy ADDRESS]
      Says where this host reports to. The installer does it.
  sentinel-agent docker on|off
      Linux: whether it reports the containers of Docker. Off at first.
  sentinel-agent logs allow|deny FOLDER
      In which folders it may read log files, for checks that somebody adds in
      Sentinel. In none at first.
  sentinel-agent run [--config FILE] [--state FOLDER]
      Works until it is stopped (Ctrl+C). This is what the service starts.
  sentinel-agent release FOLDER
      Whether the release of the agent in this folder is Sentinel's own.
  sentinel-agent version
";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        [] | ["help" | "--help" | "-h"] => {
            println!("sentinel-agent {}\n{HELP}", sentinel_version());
            ExitCode::SUCCESS
        }
        ["version" | "--version" | "-V"] => {
            println!("sentinel-agent {}", sentinel_version());
            ExitCode::SUCCESS
        }
        ["status"] => status(Duration::ZERO),
        ["status", "--wait", seconds] => match seconds.parse() {
            Ok(seconds) => status(Duration::from_secs(seconds)),
            Err(_) => wrong(),
        },
        #[cfg(unix)]
        ["docker", on @ ("on" | "off")] => docker(*on == "on"),
        ["logs", how @ ("allow" | "deny"), folder] => log_files(folder.as_ref(), *how == "allow"),
        ["setup", rest @ ..] => setup(rest),
        ["update"] => update(),
        // A service of its own runs it, once an hour.
        #[cfg(target_os = "linux")]
        ["look-for-updates"] => match sentinel_agent::packages::look() {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("{e:#}");
                ExitCode::FAILURE
            }
        },
        // The same, as root: nobody else may ask a disk.
        #[cfg(target_os = "linux")]
        ["look-at-disks"] => match sentinel_agent::disk_health::look() {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("{e:#}");
                ExitCode::FAILURE
            }
        },
        ["release", folder] => release(folder.as_ref()),
        #[cfg(windows)]
        ["service"] => windows::service(),
        #[cfg(windows)]
        ["update-service"] => windows::update_service(),
        // The installer runs it, each time.
        #[cfg(windows)]
        ["service-rights"] => {
            sentinel_agent::setup::service_rights();
            ExitCode::SUCCESS
        }
        ["run", rest @ ..] => match paths(rest) {
            Some(paths) => run(&paths),
            None => wrong(),
        },
        _ => wrong(),
    }
}

fn wrong() -> ExitCode {
    eprintln!("sentinel-agent does not know that.\n{HELP}");
    ExitCode::from(2)
}

/// Looks again until it works or something is wrong, at most this long. What
/// is wrong may also need a moment: the agent has just been started.
fn status(wait: Duration) -> ExitCode {
    let start = Instant::now();
    loop {
        let (verdict, text) = status::look(&Paths::usual());
        if verdict == Verdict::Works || start.elapsed() >= wait {
            print!("{text}");
            return match verdict {
                Verdict::Works => ExitCode::SUCCESS,
                Verdict::Wrong => ExitCode::FAILURE,
                Verdict::NotYet => ExitCode::from(3),
            };
        }
        std::thread::sleep(Duration::from_secs(1));
    }
}

fn setup(mut args: &[&str]) -> ExitCode {
    let (mut server, mut token, mut proxy) = (None, None, None);
    while let [name, value, rest @ ..] = args {
        // Windows' installer always names all of them.
        let value = Some(*value).filter(|v| !v.is_empty());
        match *name {
            "--server" => server = value,
            "--token" => token = value,
            "--proxy" => proxy = value,
            _ => return wrong(),
        }
        args = rest;
    }
    let (Some(server), []) = (server, args) else {
        return wrong();
    };
    match sentinel_agent::setup::setup(&Paths::usual(), server, token, proxy) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e:#}");
            ExitCode::FAILURE
        }
    }
}

fn release(folder: &std::path::Path) -> ExitCode {
    match sentinel_agent::release::check(folder, &sentinel_agent::release::trusted(&Paths::usual().config)) {
        Ok(release) => {
            println!(
                "Release {} of the agent, version {}, is signed and complete.",
                release.number, release.version
            );
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("{e:#}");
            ExitCode::FAILURE
        }
    }
}

/// What `sentinel-agent-update.service` runs as root, and on Windows the service
/// `SentinelAgentUpdate` as the system.
fn update() -> ExitCode {
    let paths = Paths::usual();
    let keys = sentinel_agent::release::trusted(&paths.config);
    match sentinel_agent::updater::run(&paths.state, &keys) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e:#}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(unix)]
fn docker(on: bool) -> ExitCode {
    if let Err(e) = sentinel_agent::setup::docker(&Paths::usual(), on) {
        eprintln!("{e:#}");
        return ExitCode::FAILURE;
    }
    let (word, change) = match on {
        true => ("on", "usermod -aG docker sentinel-agent"),
        false => ("off", "gpasswd -d sentinel-agent docker"),
    };
    println!("Containers are {word} after this:\n  sudo {change}\n  sudo systemctl restart sentinel-agent");
    ExitCode::SUCCESS
}

fn log_files(folder: &Path, allow: bool) -> ExitCode {
    let folder = match sentinel_agent::setup::logs(&Paths::usual(), folder, allow) {
        Ok(folder) => folder.display().to_string(),
        Err(e) => {
            eprintln!("{e:#}");
            return ExitCode::FAILURE;
        }
    };
    let (does, then) = if cfg!(windows) {
        let then = "  Restart-Service SentinelAgent".to_owned();
        let give = format!("  icacls \"{folder}\" /grant \"NT SERVICE\\SentinelAgent:(OI)(CI)RX\"\n");
        (give, then)
    } else {
        let give = "  sudo usermod -aG adm sentinel-agent   # Debian, Ubuntu: for /var/log\n";
        (
            give.to_owned(),
            "  sudo systemctl restart sentinel-agent".to_owned(),
        )
    };
    if allow {
        println!("The agent may read log files in {folder} after this:\n{does}{then}");
    } else {
        println!("The agent reads no log files in {folder} after this:\n{then}");
    }
    ExitCode::SUCCESS
}

fn paths(mut args: &[&str]) -> Option<Paths> {
    let mut paths = Paths::usual();
    while let [name, value, rest @ ..] = args {
        match *name {
            "--config" => paths.config = value.into(),
            "--state" => paths.state = value.into(),
            _ => return None,
        }
        args = rest;
    }
    args.is_empty().then_some(paths)
}

fn run(paths: &Paths) -> ExitCode {
    logs::to_console();
    let (stop, stopped) = channel();
    #[cfg(unix)]
    {
        use signal_hook::consts::{SIGINT, SIGTERM};
        match signal_hook::iterator::Signals::new([SIGINT, SIGTERM]) {
            Ok(mut signals) => {
                std::thread::spawn(move || {
                    for _ in signals.forever() {
                        let _ = stop.send(sentinel_agent::leaving::system_stops());
                    }
                });
            }
            Err(e) => {
                tracing::error!("signals cannot be heard: {e}");
                return ExitCode::FAILURE;
            }
        }
    }
    // On Windows Ctrl+C ends the program by itself; nothing has to be saved.
    #[cfg(windows)]
    let _stop = stop;
    match work(paths, stopped) {
        Ok(End::Stopped) => {
            tracing::info!("stopped");
            ExitCode::SUCCESS
        }
        // The service starts it again.
        Ok(End::Restart) => ExitCode::FAILURE,
        Err(e) => {
            tracing::error!("{e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(windows)]
mod windows {
    use sentinel_agent::updater;

    use super::{End, ExitCode, Paths, logs, work};

    /// The service's name in Windows; the installer (C2) uses it too.
    const NAME: &str = "SentinelAgent";

    pub fn service() -> ExitCode {
        match sentinel_winapi::service::run(NAME, |stopped| {
            let paths = Paths::usual();
            // Without a log it can still work.
            let _ = logs::file::start(&paths.state);
            match work(&paths, stopped) {
                Ok(End::Stopped) => {
                    tracing::info!("stopped");
                    0
                }
                Ok(End::Restart) => 1,
                Err(e) => {
                    tracing::error!("{e}");
                    2
                }
            }
        }) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("Only Windows starts this, as the service {NAME}: {e}");
                ExitCode::FAILURE
            }
        }
    }

    /// The agent may start this one. It starts the updater, and ends.
    pub fn update_service() -> ExitCode {
        match sentinel_winapi::service::run(updater::SERVICE, |_| u32::from(updater::begin().is_err())) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!(
                    "Only the agent starts this, as the service {}: {e}",
                    updater::SERVICE
                );
                ExitCode::FAILURE
            }
        }
    }
}
