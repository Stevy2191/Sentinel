//! `unsafe` stays in this crate: every other one takes the workspace's lints,
//! which forbid it.

use std::fs;
use std::path::Path;

#[test]
fn every_other_crate_takes_the_workspace_lints() -> std::io::Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let workspace = fs::read_to_string(root.join("Cargo.toml"))?.replace('\r', "");
    assert!(workspace.contains("[workspace.lints.rust]\nunsafe_code = \"forbid\"\n"));

    let mut without = Vec::new();
    let mut seen = 0;
    for folder in ["crates", "spikes"] {
        for entry in fs::read_dir(root.join(folder))? {
            let manifest = entry?.path().join("Cargo.toml");
            let Ok(text) = fs::read_to_string(&manifest) else {
                continue;
            };
            seen += 1;
            if !text.replace('\r', "").contains("[lints]\nworkspace = true") {
                without.push(manifest);
            }
        }
    }
    assert!(seen > 10, "looked in the wrong place: {}", root.display());
    assert_eq!(without.len(), 1, "without the workspace's lints: {without:?}");
    assert!(without[0].to_string_lossy().contains("sentinel-winapi"));
    Ok(())
}
