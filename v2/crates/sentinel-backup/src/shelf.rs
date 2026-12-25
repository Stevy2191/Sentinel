//! The folder backups are kept in, their names, and which of them to keep.

use std::fs::{self, File, OpenOptions};
use std::path::{Path, PathBuf};

use jiff::Timestamp;
use jiff::civil::DateTime;
use jiff::tz::TimeZone;

use crate::BackupError;
use crate::file::{self, Header, Reason};

const START: &str = "sentinel-";
const END: &str = ".backup";
const PARTIAL: &str = ".partial";
const UPLOAD: &str = ".upload-";
/// How many of each kind that nobody scheduled stay (by hand, before an
/// update).
pub const KEEP_OTHERS: usize = 5;

/// The folder.
#[derive(Debug, Clone)]
pub struct Shelf {
    dir: PathBuf,
}

/// A backup in the folder.
#[derive(Debug, Clone)]
pub struct Kept {
    /// Its file name, which is also its id.
    pub name: String,
    /// Its size.
    pub bytes: u64,
    /// What it says about itself; `None` when it cannot be read.
    pub header: Option<Header>,
}

/// How many nightly backups to keep: the newest of each of so many days,
/// weeks and months.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Keep {
    /// Days.
    pub daily: usize,
    /// Weeks, from Monday.
    pub weekly: usize,
    /// Months.
    pub monthly: usize,
}

/// A backup being written. Unless [`Draft::keep`] is called, it is removed.
#[derive(Debug)]
pub struct Draft {
    /// Where to write.
    pub file: File,
    partial: PathBuf,
    done: PathBuf,
    name: String,
    kept: bool,
}

impl Draft {
    /// It is complete: gives it its name.
    pub fn keep(mut self) -> Result<String, BackupError> {
        self.file
            .sync_all()
            .map_err(BackupError::io("write", &self.partial))?;
        fs::rename(&self.partial, &self.done).map_err(BackupError::io("write", &self.done))?;
        self.kept = true;
        if let Some(d) = self.done.parent().and_then(|d| File::open(d).ok()) {
            let _ = d.sync_all();
        }
        Ok(self.name.clone())
    }
}

impl Drop for Draft {
    fn drop(&mut self) {
        if !self.kept {
            let _ = fs::remove_file(&self.partial);
        }
    }
}

/// Whether a name is one of ours. It cannot hold a path.
pub fn is_name(name: &str) -> bool {
    name.strip_prefix(START)
        .and_then(|n| n.strip_suffix(END))
        .is_some_and(|n| {
            (1..=64).contains(&n.len())
                && n.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        })
}

impl Shelf {
    /// The folder at `dir`; nothing is touched yet.
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    /// Where it is.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Whether backups can be written here. In a container with a read-only
    /// file system they cannot, unless a volume is there.
    pub fn check(&self) -> Result<(), BackupError> {
        let mut builder = fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder
            .create(&self.dir)
            .map_err(BackupError::io("create", &self.dir))?;
        let probe = self.dir.join(format!(".write-test-{}", std::process::id()));
        let written = private(&probe).map_err(BackupError::io("write to", &self.dir));
        let _ = fs::remove_file(&probe);
        written.map(|_| ())
    }

    /// Removes what an interrupted backup left. Only while no other runs.
    pub fn tidy(&self) {
        let Ok(files) = fs::read_dir(&self.dir) else {
            return;
        };
        for f in files.flatten() {
            let name = f.file_name().to_string_lossy().into_owned();
            if name.strip_suffix(PARTIAL).is_some_and(is_name) {
                let _ = fs::remove_file(f.path());
            }
        }
    }

    /// Starts a new backup file, readable by nobody else.
    pub fn start(&self, at: i64, reason: Reason) -> Result<Draft, BackupError> {
        let when = Timestamp::from_second(at)
            .unwrap_or_default()
            .to_zoned_datetime(TimeZone::UTC);
        let base = format!("{START}{}-{}", when.strftime("%Y%m%d-%H%M%S"), reason.word());
        let mut name = format!("{base}{END}");
        // Two in the same second.
        let mut n = 2;
        while self.dir.join(&name).exists() {
            name = format!("{base}-{n}{END}");
            n += 1;
        }
        let done = self.dir.join(&name);
        let partial = self.dir.join(format!("{name}{PARTIAL}"));
        let file = private(&partial).map_err(BackupError::io("write", &partial))?;
        Ok(Draft {
            file,
            partial,
            done,
            name,
            kept: false,
        })
    }

    /// Where an upload with this id collects. The id is only letters and
    /// digits.
    pub fn upload(&self, id: &str) -> Option<PathBuf> {
        let ok = (1..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric());
        ok.then(|| self.dir.join(format!("{UPLOAD}{id}")))
    }

    /// Starts an upload, readable by nobody else. An earlier one that was
    /// not finished goes.
    pub fn start_upload(&self, id: &str) -> Result<(), BackupError> {
        self.check()?;
        for f in fs::read_dir(&self.dir)
            .map_err(BackupError::io("read", &self.dir))?
            .flatten()
        {
            if f.file_name().to_string_lossy().starts_with(UPLOAD) {
                let _ = fs::remove_file(f.path());
            }
        }
        let path = self.upload(id).ok_or(BackupError::NotABackup)?;
        private(&path)
            .map_err(BackupError::io("write", &path))
            .map(|_| ())
    }

    /// Gives a complete upload the name of the backup it is. One that is
    /// here already stays as it is.
    pub fn finish_upload(&self, id: &str) -> Result<String, BackupError> {
        let path = self.upload(id).ok_or(BackupError::NotABackup)?;
        let opened = File::open(&path).map_err(BackupError::io("read", &path))?;
        let header = match file::peek(opened) {
            Ok(h) => h,
            Err(e) => {
                let _ = fs::remove_file(&path);
                return Err(e);
            }
        };
        let draft = self.start(header.created_at, header.reason)?;
        let first = draft.name.clone();
        fs::rename(&path, &draft.partial).map_err(BackupError::io("write", &draft.partial))?;
        draft.keep()?;
        Ok(first)
    }

    /// The path of a backup, if there is one of that name.
    pub fn path(&self, name: &str) -> Option<PathBuf> {
        is_name(name).then(|| self.dir.join(name)).filter(|p| p.is_file())
    }

    /// Every backup, newest first. Files that are not backups are left out.
    pub fn list(&self) -> Result<Vec<Kept>, BackupError> {
        let mut out = Vec::new();
        for f in fs::read_dir(&self.dir).map_err(BackupError::io("read", &self.dir))? {
            let f = f.map_err(BackupError::io("read", &self.dir))?;
            let name = f.file_name().to_string_lossy().into_owned();
            let Ok(meta) = f.metadata() else { continue };
            if !is_name(&name) || !meta.is_file() {
                continue;
            }
            out.push(Kept {
                header: File::open(f.path()).ok().and_then(|f| file::peek(f).ok()),
                bytes: meta.len(),
                name,
            });
        }
        out.sort_by(|a, b| {
            let at = |k: &Kept| k.header.as_ref().map(|h| h.created_at);
            at(b).cmp(&at(a)).then_with(|| nth(&b.name).cmp(&nth(&a.name)))
        });
        Ok(out)
    }

    /// Removes a backup; `false` when there is none of that name.
    pub fn remove(&self, name: &str) -> Result<bool, BackupError> {
        match self.path(name) {
            None => Ok(false),
            Some(p) => fs::remove_file(&p)
                .map(|()| true)
                .map_err(BackupError::io("remove", &p)),
        }
    }

    /// Removes what [`surplus`] names, and says which.
    pub fn prune(&self, keep: Keep, zone: &TimeZone) -> Result<Vec<String>, BackupError> {
        let gone = surplus(&self.list()?, keep, zone);
        for name in &gone {
            self.remove(name)?;
        }
        Ok(gone)
    }
}

fn private(path: &Path) -> std::io::Result<File> {
    let mut opts = OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
    opts.open(path)
}

/// Orders names of the same second: the first has no number, the next is `-2`.
fn nth(name: &str) -> (usize, &str) {
    (name.len(), name)
}

/// When and why a backup was made, as its name says.
pub fn dated(name: &str) -> Option<(i64, Reason)> {
    let rest = name.strip_prefix(START)?.strip_suffix(END)?;
    let mut parts = rest.splitn(3, '-');
    let when = format!("{}{}", parts.next()?, parts.next()?);
    let when = DateTime::strptime("%Y%m%d%H%M%S", when).ok()?;
    // After it, the number of one that was made in the same second.
    let word = parts.next()?.split('-').next()?;
    let reason = [Reason::Nightly, Reason::Manual, Reason::Update]
        .into_iter()
        .find(|r| r.word() == word)?;
    let at = when
        .to_zoned_datetime(TimeZone::UTC)
        .ok()?
        .timestamp()
        .as_second();
    Some((at, reason))
}

/// Which backups may go. Never one that cannot be read, which somebody should
/// look at, and never the newest. Pure.
pub fn surplus(kept: &[Kept], keep: Keep, zone: &TimeZone) -> Vec<String> {
    let of = |k: &Kept| {
        k.header
            .as_ref()
            .map(|h| (k.name.clone(), h.created_at, h.reason))
    };
    surplus_of(kept.iter().filter_map(of).collect(), keep, zone)
}

/// The same for names, with when and why each was made.
pub fn surplus_of(mut all: Vec<(String, i64, Reason)>, keep: Keep, zone: &TimeZone) -> Vec<String> {
    all.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| nth(&b.0).cmp(&nth(&a.0))));
    let mut stay: Vec<&str> = all.first().map(|(n, ..)| n.as_str()).into_iter().collect();
    for reason in [Reason::Manual, Reason::Update] {
        let of_kind = all.iter().filter(|(_, _, r)| *r == reason);
        stay.extend(of_kind.take(KEEP_OTHERS).map(|(n, ..)| n.as_str()));
    }
    let date = |at: i64| {
        Timestamp::from_second(at)
            .unwrap_or_default()
            .to_zoned_datetime(zone.clone())
            .date()
    };
    let nightly: Vec<_> = all.iter().filter(|(_, _, r)| *r == Reason::Nightly).collect();
    let mut newest_of_each = |limit: usize, period: &dyn Fn(i64) -> (i16, i8, i8)| {
        let mut seen = Vec::new();
        for (name, at, _) in &nightly {
            let p = period(*at);
            if seen.last() == Some(&p) {
                continue;
            }
            if seen.len() == limit {
                break;
            }
            seen.push(p);
            stay.push(name);
        }
    };
    newest_of_each(keep.daily, &|at| {
        let d = date(at);
        (d.year(), d.month(), d.day())
    });
    newest_of_each(keep.weekly, &|at| {
        let w = date(at).iso_week_date();
        (w.year(), w.week(), 0)
    });
    newest_of_each(keep.monthly, &|at| {
        let d = date(at);
        (d.year(), d.month(), 0)
    });
    all.iter()
        .filter(|(n, ..)| !stay.contains(&n.as_str()))
        .map(|(n, ..)| n.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;
    use crate::file::{Contents, FORMAT};

    #[test]
    fn of_two_in_one_second_the_later_is_the_newest() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let shelf = Shelf::new(dir.path());
        let mut made = Vec::new();
        for _ in 0..11 {
            made.push(shelf.start(NOW, Reason::Manual)?.keep()?);
        }
        made.reverse();
        let listed: Vec<String> = shelf.list()?.into_iter().map(|k| k.name).collect();
        assert_eq!(listed, made);
        let all = made.iter().map(|n| (n.clone(), NOW, Reason::Manual)).collect();
        let keep = Keep {
            daily: 1,
            weekly: 0,
            monthly: 0,
        };
        assert_eq!(surplus_of(all, keep, &TimeZone::UTC), made[KEEP_OTHERS..]);
        Ok(())
    }

    #[test]
    fn what_a_name_says() {
        let at = NOW + 61;
        for (tail, reason) in [
            ("nightly", Reason::Nightly),
            ("manual-2", Reason::Manual),
            ("update", Reason::Update),
        ] {
            let name = format!("sentinel-20261225-080101-{tail}.backup");
            assert_eq!(dated(&name), Some((at, reason)), "{name}");
        }
        for name in [
            "sentinel-20261225-080101.backup",
            "sentinel-x-y-nightly.backup",
            "other",
        ] {
            assert_eq!(dated(name), None, "{name}");
        }
    }

    const DAY: i64 = 86_400;
    /// 2026-12-25 08:00 UTC, a Friday.
    const NOW: i64 = 1_798_185_600;

    fn one(at: i64, reason: Reason) -> Kept {
        Kept {
            name: format!("sentinel-{at}-{}.backup", reason.word()),
            bytes: 1,
            header: Some(Header {
                format: FORMAT,
                created_at: at,
                reason,
                contents: Contents::Full,
                sentinel: String::new(),
                schema: 1,
                postgres: String::new(),
                timescale: String::new(),
                backup_key_id: String::new(),
            }),
        }
    }

    const KEEP: Keep = Keep {
        daily: 14,
        weekly: 8,
        monthly: 12,
    };

    #[test]
    fn days_weeks_and_months() {
        // Two years of nights, pruned after each one, as it really goes.
        let mut kept: Vec<Kept> = Vec::new();
        for n in 0..730 {
            kept.push(one(NOW + n * DAY, Reason::Nightly));
            let gone = surplus(&kept, KEEP, &TimeZone::UTC);
            kept.retain(|k| !gone.contains(&k.name));
        }
        let ages: Vec<i64> = kept
            .iter()
            .rev()
            .filter_map(|k| k.header.as_ref())
            .map(|h| (NOW + 729 * DAY - h.created_at) / DAY)
            .collect();
        assert_eq!(ages[..14], (0..14).collect::<Vec<_>>()[..]);
        assert!(ages.len() <= 14 + 8 + 12, "{ages:?}");
        assert!(ages.iter().any(|a| (300..=366).contains(a)), "{ages:?}");
        // No gap longer than a month.
        assert!(ages.windows(2).all(|w| w[1] - w[0] <= 31), "{ages:?}");
    }

    #[test]
    fn a_second_one_in_the_same_night_replaces_the_first() {
        let kept = [one(NOW, Reason::Nightly), one(NOW + 60, Reason::Nightly)];
        assert_eq!(surplus(&kept, KEEP, &TimeZone::UTC), [kept[0].name.clone()]);
    }

    #[test]
    fn those_made_by_hand_do_not_push_out_the_nightly_ones() {
        let mut kept: Vec<Kept> = (0..8).map(|n| one(NOW + n, Reason::Manual)).collect();
        kept.push(one(NOW - 3 * DAY, Reason::Nightly));
        kept.push(one(NOW - 9 * DAY, Reason::Update));
        let gone = surplus(&kept, KEEP, &TimeZone::UTC);
        assert_eq!(gone.len(), 3, "{gone:?}");
        assert!(gone.iter().all(|n| n.contains("manual")));
    }

    #[test]
    fn the_newest_and_the_unreadable_always_stay() {
        let none = Keep {
            daily: 0,
            weekly: 0,
            monthly: 0,
        };
        let mut kept = vec![one(NOW, Reason::Nightly), one(NOW - DAY, Reason::Nightly)];
        let old = kept[1].name.clone();
        kept.push(Kept {
            name: "sentinel-x.backup".to_owned(),
            bytes: 0,
            header: None,
        });
        assert_eq!(surplus(&kept, none, &TimeZone::UTC), [old]);
    }

    #[test]
    fn names_hold_no_paths() {
        assert!(is_name("sentinel-20261225-080000-nightly.backup"));
        for bad in [
            "../sentinel-1.backup",
            "sentinel-../x.backup",
            "sentinel-.backup",
            "sentinel-1.backup.partial",
            "other.backup",
            "sentinel-1/2.backup",
            "",
        ] {
            assert!(!is_name(bad), "{bad}");
        }
    }

    #[test]
    fn an_unfinished_one_leaves_nothing() -> anyhow::Result<()> {
        let tmp = tempfile::tempdir()?;
        let shelf = Shelf::new(tmp.path().join("backups"));
        shelf.check()?;
        let mut d = shelf.start(NOW, Reason::Manual)?;
        d.file.write_all(b"half")?;
        assert!(shelf.list()?.is_empty());
        drop(d);
        assert_eq!(fs::read_dir(shelf.dir())?.count(), 0);
        let name = shelf.start(NOW, Reason::Manual)?.keep()?;
        assert_eq!(name, "sentinel-20261225-080000-manual.backup");
        assert_ne!(shelf.start(NOW, Reason::Manual)?.keep()?, name);
        assert_eq!(shelf.list()?.len(), 2);
        // Left by a server that was switched off in the middle.
        std::mem::forget(shelf.start(NOW + 9, Reason::Manual)?);
        shelf.tidy();
        assert_eq!(fs::read_dir(shelf.dir())?.count(), 2);
        assert!(shelf.remove(&name)?);
        assert!(!shelf.remove(&name)?);
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn nobody_else_can_read_them() -> anyhow::Result<()> {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir()?;
        let shelf = Shelf::new(tmp.path().join("backups"));
        shelf.check()?;
        let name = shelf.start(NOW, Reason::Manual)?.keep()?;
        let mode = |p: &Path| fs::metadata(p).map(|m| m.permissions().mode() & 0o777);
        assert_eq!(mode(shelf.dir())?, 0o700);
        assert_eq!(mode(&shelf.dir().join(name))?, 0o600);
        Ok(())
    }
}
