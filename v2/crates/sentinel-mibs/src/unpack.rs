//! Files out of an upload: as they are, or out of a zip.

use std::io::{Cursor, Read};

/// How much an upload may hold.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Files.
    pub files: usize,
    /// Bytes of one file.
    pub file: usize,
    /// Bytes of all of them together.
    pub total: usize,
}

/// Files, and why others were left out.
#[derive(Debug, Default)]
pub struct Unpacked {
    /// Name and content.
    pub files: Vec<(String, Vec<u8>)>,
    /// Name and why.
    pub refused: Vec<(String, String)>,
}

/// The name without folders, short enough to show.
fn base(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let clean = last.chars().filter(|c| !c.is_control());
    clean.take(120).collect()
}

fn too_large(max: usize) -> String {
    format!("Larger than {} MB.", max >> 20)
}

impl Unpacked {
    fn refuse(&mut self, name: String, why: impl Into<String>) {
        self.refused.push((name, why.into()));
    }

    fn total(&self) -> usize {
        self.files.iter().map(|(_, f)| f.len()).sum()
    }
}

/// Adds the files of an upload to `out`. A zip is taken apart, but not one
/// that is inside a zip.
pub fn unpack(name: &str, content: Vec<u8>, limits: Limits, out: &mut Unpacked) {
    if !content.starts_with(b"PK\x03\x04") {
        let name = base(name);
        if content.len() > limits.file {
            out.refuse(name, too_large(limits.file));
        } else if out.files.len() >= limits.files || out.total() + content.len() > limits.total {
            out.refuse(name, "Too much at once. Add the rest in a second go.");
        } else {
            out.files.push((name, content));
        }
        return;
    }
    let Ok(mut zip) = zip::ZipArchive::new(Cursor::new(content)) else {
        out.refuse(base(name), "The zip cannot be opened.");
        return;
    };
    for i in 0..zip.len() {
        let mut entry = match zip.by_index(i) {
            Ok(e) => e,
            // One with a password, or packed in a way that is rarely used.
            Err(e) => {
                out.refuse(
                    format!("{}, file {}", base(name), i + 1),
                    format!("It cannot be unpacked: {e}."),
                );
                continue;
            }
        };
        let path = entry.name().map(std::borrow::Cow::into_owned).unwrap_or_default();
        let file = base(&path);
        // What macOS and editors leave behind.
        if entry.is_dir() || path.contains("__MACOSX") || file.starts_with('.') || file.is_empty() {
            continue;
        }
        if out.files.len() >= limits.files || out.total() >= limits.total {
            out.refuse(base(name), "Too much at once. Add the rest in a second go.");
            return;
        }
        // The size that the zip gives is only a claim.
        let most = limits.file.min(limits.total - out.total());
        let mut content = Vec::new();
        let read = entry.by_ref().take(most as u64 + 1).read_to_end(&mut content);
        if read.is_err() {
            out.refuse(file, "It cannot be unpacked.");
        } else if content.len() > most {
            out.refuse(file, too_large(limits.file));
        } else {
            out.files.push((file, content));
        }
    }
}
