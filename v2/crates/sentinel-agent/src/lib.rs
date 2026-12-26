//! What the agent is made of. The program itself is in `main.rs`; developer
//! notes: `docs/dev/agent.md`.

pub mod backlog;
pub mod budget;
pub mod clock;
pub mod config;
pub mod engine;
mod files;
pub mod identity;
pub mod link;
pub mod listen;
pub mod logs;
pub mod machine;
pub mod sample;
pub mod usage;

use std::sync::mpsc::{Receiver, channel};

/// The version it tells the server.
pub fn sentinel_version() -> &'static str {
    sentinel_core::VERSION
}

/// Starts the agent with these files and works until it is stopped.
pub fn work(paths: &config::Paths, stop: Receiver<()>) -> anyhow::Result<engine::End> {
    let config = config::Config::read(&paths.config)?;
    let me = identity::Identity::open(&paths.state)?;
    tracing::info!("sentinel-agent {} reports to {}", sentinel_version(), config.url);
    let backlog = backlog::Backlog::open(&paths.state)?;
    let engine = engine::Engine::new(link::Https::new(&config.url), me, backlog, paths.state.clone());
    let (events, inbox) = channel();
    let stops = events.clone();
    std::thread::spawn(move || {
        // Whoever could stop it is gone: that stops it too.
        let _ = stop.recv();
        let _ = stops.send(listen::Event::Stop);
    });
    Ok(engine.run(&inbox, &events))
}
