//! Sentinel 2 agent. Phase 0 holds only the skeleton; collection, the push
//! protocol (mTLS) and the footprint budget arrive in phase 5.

fn main() -> anyhow::Result<()> {
    println!("sentinel-agent {}", sentinel_core::VERSION);
    Ok(())
}
