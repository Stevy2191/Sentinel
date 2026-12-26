//! The Sentinel 2 agent: one small program for Linux and Windows. It holds
//! only what the builds need so far; see `docs/dev/agent.md`.

fn main() -> anyhow::Result<()> {
    println!("sentinel-agent {}", sentinel_core::VERSION);
    Ok(())
}
