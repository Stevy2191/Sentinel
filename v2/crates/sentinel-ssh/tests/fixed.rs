//! Everything Sentinel can type into a device. A new command here needs a
//! look at what it does on every kind of device: all of them only read.

#[test]
fn nothing_but_these() {
    assert_eq!(
        sentinel_ssh::commands::all(),
        [
            "enable",
            "terminal length 0",
            "show privilege",
            "show running-config",
            "show running-config view full",
            "show",
            "exit",
        ]
    );
}

/// Whoever may speak SSH can type anything, so only this crate does.
#[test]
fn nobody_else_speaks_ssh() -> anyhow::Result<()> {
    let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut found = Vec::new();
    for dir in std::fs::read_dir(crates)? {
        let dir = dir?.path();
        let Ok(text) = std::fs::read_to_string(dir.join("Cargo.toml")) else {
            continue;
        };
        if text.contains("russh") {
            found.push(dir.file_name().unwrap_or_default().to_string_lossy().into_owned());
        }
    }
    found.sort();
    assert_eq!(found, ["sentinel-simdevice", "sentinel-ssh"]);
    Ok(())
}
