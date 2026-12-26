//! The Sentinel 2 agent: one small program for Linux and Windows. See
//! `docs/dev/agent.md`.

use std::process::ExitCode;
use std::sync::mpsc::channel;

use sentinel_agent::config::Paths;
use sentinel_agent::engine::End;
use sentinel_agent::{logs, sentinel_version, work};

const HELP: &str = "
  sentinel-agent run [--config FILE] [--state FOLDER]
      Works until it is stopped (Ctrl+C). This is what the service starts.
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
        #[cfg(windows)]
        ["service"] => windows::service(),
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
}
