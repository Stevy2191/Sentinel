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

/// These have an address in them, and nothing else that is not built in.
#[test]
fn ping_and_traceroute() {
    use sentinel_ssh::{System, reach};
    let way = reach::Way {
        to: [10, 20, 0, 5].into(),
        from: Some([10, 20, 0, 2].into()),
    };
    assert_eq!(
        reach::all(System::CiscoIos, way),
        [
            "ping ip 10.20.0.5 repeat 1 timeout 2 source 10.20.0.2",
            "traceroute 10.20.0.5 source 10.20.0.2",
        ]
    );
    assert_eq!(
        reach::all(System::EdgeSwitch, way),
        [
            "ping 10.20.0.5 count 1 source 10.20.0.2",
            "traceroute 10.20.0.5 source 10.20.0.2",
        ]
    );
    for forti in [System::FortiGate, System::FortiSwitch] {
        assert_eq!(
            reach::all(forti, way),
            [
                "execute ping-options repeat-count 1",
                "execute ping-options timeout 2",
                "execute ping-options source 10.20.0.2",
                "execute ping 10.20.0.5",
                "execute traceroute-options source 10.20.0.2",
                "execute traceroute 10.20.0.5",
            ]
        );
    }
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
