//! Files that only the agent may read.

use std::io::{self, Write};
use std::path::Path;

/// Writes a file, all of it or nothing. On Windows its folder says who may
/// read it (the installer, C2).
pub fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    write(path, bytes, 0o600)
}

/// The same for a file that root writes and the agent's group may read.
#[cfg(target_os = "linux")]
pub fn write_for_group(path: &Path, bytes: &[u8]) -> io::Result<()> {
    write(path, bytes, 0o640)
}

fn write(path: &Path, bytes: &[u8], mode: u32) -> io::Result<()> {
    let new = path.with_extension("new");
    let written = put(&new, bytes, mode).and_then(|()| std::fs::rename(&new, path));
    if written.is_err() {
        // On a full disk every byte counts.
        let _ = std::fs::remove_file(&new);
    }
    written
}

#[cfg_attr(not(unix), allow(unused_variables))]
fn put(new: &Path, bytes: &[u8], mode: u32) -> io::Result<()> {
    // What an interrupted write left may have other rights.
    match std::fs::remove_file(new) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, mode);
    let mut file = options.open(new)?;
    file.write_all(bytes)?;
    file.sync_all()
}
