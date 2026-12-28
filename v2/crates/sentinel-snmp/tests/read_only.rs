//! Sentinel must not change devices. These tests fail when someone adds a
//! way to, or goes around `sentinel-snmp`.

use std::path::Path;

/// What the SNMP library calls the things that write or send on their own.
const WRITES: [&str; 6] = [
    ".set(",
    ".set_many",
    ".send_trap",
    ".send_v1_trap",
    ".send_inform",
    "SetRequest",
];

#[test]
fn nothing_here_can_change_a_device() -> anyhow::Result<()> {
    for file in std::fs::read_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("src"))? {
        let path = file?.path();
        let text = std::fs::read_to_string(&path)?;
        for word in WRITES {
            assert!(!text.contains(word), "{} has {word}", path.display());
        }
    }
    Ok(())
}

#[test]
fn only_this_crate_uses_the_snmp_library() -> anyhow::Result<()> {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    for dir in std::fs::read_dir(crates)? {
        let dir = dir?;
        let name = dir.file_name().to_string_lossy().into_owned();
        // The simulated devices answer; no part of Sentinel contains them.
        if ["sentinel-snmp", "sentinel-simdevice"].contains(&name.as_str()) {
            continue;
        }
        let text = std::fs::read_to_string(dir.path().join("Cargo.toml"))?;
        assert!(!text.contains("async-snmp"), "{name} uses async-snmp itself");
    }
    Ok(())
}
