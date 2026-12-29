//! What the agent is made of. The program itself is in `main.rs`; developer
//! notes: `docs/dev/agent.md`.

pub mod backlog;
pub mod budget;
pub mod clock;
pub mod config;
#[cfg(unix)]
mod dbus;
#[cfg(target_os = "linux")]
pub mod disk_health;
pub mod engine;
mod files;
pub mod identity;
#[cfg(unix)]
pub mod leaving;
pub mod link;
pub mod listen;
pub mod logs;
pub mod machine;
#[cfg(target_os = "linux")]
pub mod packages;
pub mod release;
pub mod sample;
pub mod scripts;
mod searched;
pub mod setup;
pub mod status;
mod system;
pub mod update;
pub mod updater;
pub mod usage;
mod watched;

use std::sync::mpsc::{Receiver, channel};

/// The version it tells the server.
pub fn sentinel_version() -> &'static str {
    sentinel_core::VERSION
}

/// Starts the agent with these files and works until it is stopped: `stop`
/// says whether the whole system does.
pub fn work(paths: &config::Paths, stop: Receiver<bool>) -> anyhow::Result<engine::End> {
    let config = config::Config::read(&paths.config)?;
    let mut me = identity::Identity::open(&paths.state)?;
    let moved = me.is_on(machine::this().uuid.as_deref())?;
    tracing::info!("sentinel-agent {} reports to {}", sentinel_version(), config.url);
    let mut backlog = backlog::Backlog::open(&paths.state)?;
    if moved {
        tracing::warn!("this is a copy of another server; the agent makes its own key and asks to be let in");
        backlog.clear();
    }
    let way = link::Https::new(&config.url, config.proxy.as_deref());
    #[cfg(windows)]
    update::tidy(&paths.state);
    let bring = {
        let (way, server, state) = (way.clone(), config.server.clone(), paths.state.clone());
        let keys = release::trusted(&paths.config);
        move || update::bring(&way, &server, &state, &keys)
    };
    let engine = engine::Engine::new(way, me, backlog, paths.state.clone())
        .with_docker(config.docker)
        .with_logs(&config.logs)
        .with_scripts(scripts::folder(&paths.config))
        .with_updates(std::sync::Arc::new(bring));
    let (events, inbox) = channel();
    let stops = events.clone();
    std::thread::spawn(move || {
        // Whoever could stop it is gone: that stops it too.
        let system = stop.recv().unwrap_or(false);
        let _ = stops.send(listen::Event::Stop { system });
    });
    Ok(engine.run(&inbox, &events))
}
