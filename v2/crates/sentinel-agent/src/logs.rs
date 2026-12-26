//! The agent's log: what systemd collects, or a file on Windows.

use tracing::level_filters::LevelFilter;

/// To standard error. systemd adds the time itself.
pub fn to_console() {
    let log = tracing_subscriber::fmt()
        .with_max_level(LevelFilter::INFO)
        .with_target(false)
        .with_ansi(false)
        .with_writer(std::io::stderr);
    if std::env::var_os("JOURNAL_STREAM").is_some() {
        log.without_time().init();
    } else {
        log.init();
    }
}

/// To a file, for a program without a console.
#[cfg_attr(
    not(windows),
    allow(dead_code, reason = "only a Windows service has no console")
)]
pub mod file {
    use std::fs::{File, OpenOptions};
    use std::io::{self, Write};
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;

    /// Of one file. The one before is kept, so the log takes twice this.
    const LARGEST: u64 = 5 * 1024 * 1024;

    pub fn start(dir: &Path) -> io::Result<()> {
        tracing_subscriber::fmt()
            .with_max_level(tracing::level_filters::LevelFilter::INFO)
            .with_target(false)
            .with_ansi(false)
            .with_writer(Mutex::new(Rolling::open(dir, LARGEST)?))
            .init();
        Ok(())
    }

    pub(super) struct Rolling {
        path: PathBuf,
        file: File,
        size: u64,
        largest: u64,
    }

    impl Rolling {
        pub(super) fn open(dir: &Path, largest: u64) -> io::Result<Self> {
            let path = dir.join("agent.log");
            let file = OpenOptions::new().append(true).create(true).open(&path)?;
            let size = file.metadata()?.len();
            Ok(Self {
                path,
                file,
                size,
                largest,
            })
        }
    }

    impl Write for Rolling {
        fn write(&mut self, line: &[u8]) -> io::Result<usize> {
            if self.size >= self.largest {
                std::fs::rename(&self.path, self.path.with_extension("old.log"))?;
                self.file = OpenOptions::new().append(true).create(true).open(&self.path)?;
                self.size = 0;
            }
            let written = self.file.write(line)?;
            self.size += written as u64;
            Ok(written)
        }

        fn flush(&mut self) -> io::Result<()> {
            self.file.flush()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::file::Rolling;
    use std::io::Write;

    #[test]
    fn the_log_does_not_grow_for_ever() -> std::io::Result<()> {
        let dir = tempfile::tempdir()?;
        let mut log = Rolling::open(dir.path(), 10)?;
        for line in ["first line\n", "second line\n", "third line\n"] {
            log.write_all(line.as_bytes())?;
        }
        let read = |name: &str| std::fs::read_to_string(dir.path().join(name));
        assert_eq!(read("agent.log")?, "third line\n");
        assert_eq!(read("agent.old.log")?, "second line\n");
        Ok(())
    }
}
