//! What could not be sent yet: a file for each minute, on the host's disk, so
//! that it survives a restart. The server gets it later, at its own pace.

use std::collections::VecDeque;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use sentinel_core::agent::messages::{MAX_LATE, Report};

use crate::files;

/// 24 hours, one a minute.
const MOST: usize = 24 * 60;
/// On disk, all together.
const LARGEST: u64 = 200 * 1024 * 1024;
/// In one message, before it is packed. Half of what the server unpacks.
const TOGETHER: u64 = 4 * 1024 * 1024;

/// One report on disk.
#[derive(Debug)]
struct Kept {
    /// When it was measured, by the host's clock (milliseconds).
    at: i64,
    path: PathBuf,
    size: u64,
    /// How long the system had been running, when it was kept by this run of
    /// the agent.
    up: Option<Duration>,
}

/// Oldest first.
#[derive(Debug)]
pub struct Backlog {
    dir: PathBuf,
    kept: VecDeque<Kept>,
    size: u64,
    most: usize,
    largest: u64,
    /// The disk took the last one.
    works: bool,
}

/// A part of the backlog, ready to send.
#[derive(Debug, Default)]
pub struct Part {
    pub reports: Vec<Report>,
    /// So many of the oldest files, those that could not be read too.
    files: usize,
}

impl Backlog {
    /// What an earlier run left.
    pub fn open(state: &Path) -> io::Result<Self> {
        Self::with_limits(state, MOST, LARGEST)
    }

    fn with_limits(state: &Path, most: usize, largest: u64) -> io::Result<Self> {
        let dir = state.join("waiting");
        std::fs::create_dir_all(&dir)?;
        let mut kept = Vec::new();
        for entry in std::fs::read_dir(&dir)? {
            let entry = entry?;
            let path = entry.path();
            let name = path.file_stem().and_then(|n| n.to_str()).unwrap_or_default();
            match (path.extension().and_then(|e| e.to_str()), name.parse()) {
                (Some("json"), Ok(at)) => kept.push(Kept {
                    at,
                    size: entry.metadata()?.len(),
                    path,
                    up: None,
                }),
                // Half written when the agent or the host stopped.
                (Some("new"), _) => std::fs::remove_file(&path)?,
                _ => {}
            }
        }
        kept.sort_by_key(|k| k.at);
        let mut all = Self {
            dir,
            size: kept.iter().map(|k| k.size).sum(),
            kept: kept.into(),
            most,
            largest,
            works: true,
        };
        all.make_room();
        Ok(all)
    }

    /// Forgets all of it: it is about another machine.
    pub fn clear(&mut self) {
        self.sent(&Part {
            reports: Vec::new(),
            files: self.kept.len(),
        });
    }

    pub fn len(&self) -> usize {
        self.kept.len()
    }

    pub fn is_empty(&self) -> bool {
        self.kept.is_empty()
    }

    /// Keeps a report for later. What does not fit pushes out the oldest; when
    /// the disk does not take it, it is lost, and the agent goes on.
    pub fn keep(&mut self, report: &Report, up: Duration) {
        let path = self.dir.join(format!("{:020}.json", report.at.max(0)));
        let written = serde_json::to_vec(report)
            .map_err(io::Error::from)
            .and_then(|bytes| files::write_private(&path, &bytes).map(|()| bytes.len() as u64));
        match written {
            Ok(size) => {
                if !self.works {
                    tracing::info!("reports can be kept on disk again");
                }
                self.works = true;
                // The clock went back to a minute that is there already.
                if let Some(at) = self.kept.iter().position(|k| k.path == path) {
                    self.forget(at);
                }
                self.size += size;
                self.kept.push_back(Kept {
                    at: report.at.max(0),
                    path,
                    size,
                    up: Some(up),
                });
                self.make_room();
            }
            Err(e) => {
                if self.works {
                    tracing::warn!(error = %e, "reports cannot be kept on disk until the server is back");
                }
                self.works = false;
            }
        }
    }

    /// The oldest, at most `most` of them. `now` is the host's clock and `up`
    /// how long the system has been running: when the clock was set in the
    /// meantime, the times of this run's reports are put right.
    pub fn oldest(&self, most: u32, now: i64, up: Duration) -> Part {
        let most = usize::try_from(most).unwrap_or(MAX_LATE).min(MAX_LATE);
        let mut part = Part::default();
        let mut size = 0;
        for kept in self.kept.iter().take(most) {
            size += kept.size;
            if size > TOGETHER && part.files > 0 {
                break;
            }
            part.files += 1;
            let read = std::fs::read(&kept.path)
                .and_then(|bytes| serde_json::from_slice::<Report>(&bytes).map_err(io::Error::from));
            match read {
                Ok(mut report) => {
                    if let Some(then) = kept.up {
                        let ago = i64::try_from(up.saturating_sub(then).as_millis()).unwrap_or(0);
                        report.at = now.saturating_sub(ago);
                    }
                    part.reports.push(report);
                }
                Err(e) => tracing::warn!(error = %e, "a kept report cannot be read and is left out"),
            }
        }
        part
    }

    /// The server has them.
    pub fn sent(&mut self, part: &Part) {
        let paths: Vec<PathBuf> = self
            .kept
            .iter()
            .take(part.files)
            .map(|k| k.path.clone())
            .collect();
        for path in paths {
            self.remove(&path);
            self.forget(0);
        }
    }

    fn make_room(&mut self) {
        while self.kept.len() > self.most || self.size > self.largest {
            let Some(oldest) = self.kept.front().map(|k| k.path.clone()) else {
                return;
            };
            self.remove(&oldest);
            self.forget(0);
        }
    }

    fn remove(&self, path: &Path) {
        if let Err(e) = std::fs::remove_file(path)
            && e.kind() != io::ErrorKind::NotFound
        {
            tracing::warn!(error = %e, "a report that was sent cannot be removed");
        }
    }

    fn forget(&mut self, at: usize) {
        if let Some(gone) = self.kept.remove(at) {
            self.size = self.size.saturating_sub(gone.size);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sentinel_core::agent::messages::Own;

    const MINUTE: i64 = 60_000;
    const UP: Duration = Duration::from_secs(1_000);

    fn report(at: i64) -> Report {
        Report {
            at,
            values: Vec::new(),
            minute: Vec::new(),
            agent: Own {
                cpu_percent: 0.1,
                memory_bytes: 1,
                waiting: 0,
            },
        }
    }

    fn times(part: &Part) -> Vec<i64> {
        part.reports.iter().map(|r| r.at).collect()
    }

    #[test]
    fn it_survives_a_restart() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let mut b = Backlog::open(dir.path())?;
        for n in 1..=5 {
            b.keep(&report(n * MINUTE), UP);
        }
        // Stopped while it wrote the next one, and one is damaged.
        std::fs::write(b.dir.join("00000000000000360000.new"), "{\"at")?;
        std::fs::write(&b.kept[1].path, "")?;

        let mut b = Backlog::open(dir.path())?;
        assert_eq!(b.len(), 5);
        let part = b.oldest(3, 100 * MINUTE, UP);
        assert_eq!(times(&part), [MINUTE, 3 * MINUTE]);
        // Not gone before the server has them.
        assert_eq!(times(&b.oldest(1, 0, UP)), [MINUTE]);
        b.sent(&part);
        assert_eq!(times(&b.oldest(9, 0, UP)), [4 * MINUTE, 5 * MINUTE]);
        assert_eq!(std::fs::read_dir(&b.dir)?.count(), 2);
        assert_eq!(Backlog::open(dir.path())?.len(), 2);
        Ok(())
    }

    #[test]
    fn the_oldest_go_when_there_is_no_room() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let mut b = Backlog::with_limits(dir.path(), 3, u64::MAX)?;
        for n in 1..=5 {
            b.keep(&report(n * MINUTE), UP);
        }
        assert_eq!(times(&b.oldest(9, 5 * MINUTE, UP)).len(), 3);
        assert_eq!(b.kept[0].at, 3 * MINUTE);

        // By size too, and for what an earlier run left.
        let one = b.kept[0].size;
        let b = Backlog::with_limits(dir.path(), 99, 2 * one)?;
        assert_eq!((b.len(), b.size), (2, 2 * one));
        Ok(())
    }

    #[test]
    fn a_disk_that_takes_nothing_does_not_stop_the_agent() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let mut b = Backlog::open(dir.path())?;
        b.keep(&report(MINUTE), UP);
        // A file where the folder was: writing fails, for root too.
        std::fs::remove_dir_all(&b.dir)?;
        std::fs::write(&b.dir, "")?;
        b.keep(&report(2 * MINUTE), UP);
        assert_eq!((b.len(), b.works), (1, false));
        let part = b.oldest(9, 0, UP);
        assert!(part.reports.is_empty());
        b.sent(&part);
        std::fs::remove_file(&b.dir)?;
        std::fs::create_dir(&b.dir)?;
        b.keep(&report(3 * MINUTE), UP);
        assert_eq!((b.len(), b.works), (1, true));
        Ok(())
    }

    #[test]
    fn times_are_right_after_the_clock_was_set() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let mut b = Backlog::open(dir.path())?;
        // The clock is years behind, and is set 90 seconds later.
        b.keep(&report(MINUTE), UP);
        let now = 1_800_000_000_000;
        let part = b.oldest(9, now, UP + Duration::from_secs(90));
        assert_eq!(times(&part), [now - 90_000]);
        Ok(())
    }
}
