//! Files and folders that a person wants checked: whether they are there, how
//! many, how large, and how old the newest is. Only what the system says about
//! a file is read, never the file.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use sentinel_core::agent::catalog;
use sentinel_core::agent::files::{Found, MAX_PATHS, Newest, State, check_path};

use crate::sample::Point;
use crate::system::Word;

/// Between two looks, and longer when a look takes long: so many times that.
const EVERY: Duration = Duration::from_secs(60);
const REST: u32 = 100;
/// More files than this are not counted, nor longer than this.
const MOST: u64 = 100_000;
const WITHIN: Duration = Duration::from_secs(20);
/// A look that takes longer than this waits for a disk that says nothing.
const HANGS: Duration = Duration::from_secs(120);
const LONGEST_NAME: usize = 200;

/// Looks by itself, in a thread: a share that is away holds whoever asks.
#[derive(Debug, Default)]
pub struct Watched(Arc<Mutex<Now>>);

#[derive(Debug, Default)]
struct Now {
    paths: Vec<String>,
    /// By path, and when.
    found: BTreeMap<String, (Instant, Found)>,
    /// At which one, and since when.
    at: Option<(String, Instant)>,
    due: Option<Instant>,
}

fn open(now: &Mutex<Now>) -> MutexGuard<'_, Now> {
    now.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Watched {
    /// These from now on. What the server asks for is checked here too.
    pub fn set(&self, paths: &[String]) {
        let mut now = open(&self.0);
        let good = paths.iter().filter(|p| check_path(p).is_ok());
        let paths: Vec<String> = good.take(MAX_PATHS).cloned().collect();
        now.found.retain(|path, _| paths.contains(path));
        now.paths = paths;
        now.due = None;
    }

    /// The next look is right away.
    pub fn hurry(&self) {
        open(&self.0).due = None;
    }

    /// What was found the last time. Starts the next look when it is time.
    pub fn read(&self, at: Instant) -> (Vec<Word>, Vec<Point>) {
        let mut now = open(&self.0);
        if now.at.is_none() && !now.paths.is_empty() && now.due.is_none_or(|due| at >= due) {
            now.due = Some(at + EVERY);
            let first = now.paths[0].clone();
            now.at = Some((first, at));
            let shared = Arc::clone(&self.0);
            let work = move || round(&shared);
            if let Err(e) = std::thread::Builder::new().name("files".into()).spawn(work) {
                tracing::warn!(error = %e, "the agent cannot look at files");
                now.at = None;
            }
        }
        if let Some((path, since)) = now.at.clone()
            && at.saturating_duration_since(since) >= HANGS
        {
            now.found.insert(path, (at, Found::nothing(State::NoAnswer)));
        }
        let mut words = Vec::new();
        let mut points = Vec::new();
        for (path, (then, found)) in &now.found {
            say(
                path,
                found,
                at.saturating_duration_since(*then),
                &mut words,
                &mut points,
            );
        }
        (words, points)
    }
}

/// Looks at each once.
fn round(shared: &Mutex<Now>) {
    let began = Instant::now();
    let paths = open(shared).paths.clone();
    for path in paths {
        open(shared).at = Some((path.clone(), Instant::now()));
        let found = look(&path);
        let mut now = open(shared);
        // Nobody may want it any more.
        if now.paths.contains(&path) {
            now.found.insert(path, (Instant::now(), found));
        }
    }
    let mut now = open(shared);
    now.at = None;
    // Unless somebody asked for the next one meanwhile.
    if now.due.is_some() {
        now.due = Some(Instant::now() + EVERY.max(began.elapsed() * REST));
    }
}

fn say(path: &str, found: &Found, since: Duration, words: &mut Vec<Word>, points: &mut Vec<Point>) {
    let mut word = found.state.word().to_owned();
    if found.more {
        word.push_str(", not all of it");
    }
    words.push(Word::of(catalog::FILE_STATE, path, &word));
    if found.state != State::There {
        return;
    }
    let mut point = |metric, n: u64| points.push(Point::of(metric, path, crate::system::float(n)));
    point(catalog::FILE_COUNT, found.files);
    point(catalog::FILE_TOTAL, found.bytes);
    if let Some(newest) = &found.newest {
        point(catalog::FILE_AGE, newest.age.saturating_add(since.as_secs()));
        point(catalog::FILE_SIZE, newest.bytes);
        words.push(Word::of(catalog::FILE_NEWEST, path, &newest.name));
    }
}

/// Looks at one path, that `check_path` has seen.
pub fn look(path: &str) -> Found {
    let mut search = Search::new();
    match search.at(path) {
        Ok(()) => search.found(),
        Err(e) => Found::nothing(match e.kind() {
            io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => State::Missing,
            io::ErrorKind::PermissionDenied => State::NoAccess,
            _ => State::NoAnswer,
        }),
    }
}

struct Search {
    until: Instant,
    files: u64,
    bytes: u64,
    newest: Option<(SystemTime, PathBuf, u64)>,
    more: bool,
}

impl Search {
    fn new() -> Self {
        Self {
            until: Instant::now() + WITHIN,
            files: 0,
            bytes: 0,
            newest: None,
            more: false,
        }
    }

    fn at(&mut self, path: &str) -> io::Result<()> {
        let place = Path::new(path);
        let last = place.file_name().and_then(|n| n.to_str()).unwrap_or_default();
        if last.contains(['*', '?']) {
            return self.fitting(place.parent().unwrap_or(place), last);
        }
        let about = fs::metadata(place)?;
        if about.is_dir() {
            self.folder(place)
        } else {
            let name = place.file_name().map_or_else(|| place.into(), PathBuf::from);
            self.file(name, &about);
            Ok(())
        }
    }

    /// The files right in a folder whose name fits.
    fn fitting(&mut self, folder: &Path, pattern: &str) -> io::Result<()> {
        for entry in fs::read_dir(folder)? {
            let entry = entry?;
            let name = entry.file_name();
            if !fits(pattern, &name.to_string_lossy()) {
                continue;
            }
            // Also behind a link, as `latest.dump` often is one.
            match fs::metadata(entry.path()) {
                Ok(about) if about.is_file() => self.file(name.into(), &about),
                Ok(_) => {}
                Err(_) => self.more = true,
            }
            if self.enough() {
                break;
            }
        }
        if self.files == 0 && !self.more {
            return Err(io::ErrorKind::NotFound.into());
        }
        Ok(())
    }

    /// Everything in a folder and those inside, without following links.
    fn folder(&mut self, top: &Path) -> io::Result<()> {
        let mut waiting = vec![top.to_owned()];
        let mut first = true;
        while let Some(folder) = waiting.pop() {
            let entries = match fs::read_dir(&folder) {
                Err(e) if first => return Err(e),
                Err(_) => {
                    self.more = true;
                    continue;
                }
                Ok(entries) => entries,
            };
            first = false;
            for entry in entries.flatten() {
                let Ok(about) = entry.metadata() else {
                    continue;
                };
                let path = entry.path();
                if about.is_dir() {
                    waiting.push(path);
                } else {
                    self.file(path.strip_prefix(top).unwrap_or(&path).into(), &about);
                }
                if self.enough() {
                    return Ok(());
                }
            }
        }
        Ok(())
    }

    fn file(&mut self, name: PathBuf, about: &fs::Metadata) {
        self.files += 1;
        self.bytes = self.bytes.saturating_add(about.len());
        if let Ok(changed) = about.modified()
            && self.newest.as_ref().is_none_or(|(at, _, _)| changed > *at)
        {
            self.newest = Some((changed, name, about.len()));
        }
    }

    fn enough(&mut self) -> bool {
        let enough = self.files >= MOST || (self.files.is_multiple_of(256) && Instant::now() >= self.until);
        self.more |= enough;
        enough
    }

    fn found(self) -> Found {
        let newest = self.newest.map(|(changed, name, bytes)| {
            let name = name.to_string_lossy();
            Newest {
                name: name
                    .chars()
                    .map(|c| if c.is_control() { '?' } else { c })
                    .take(LONGEST_NAME)
                    .collect(),
                // One from the future was changed just now.
                age: changed.elapsed().unwrap_or_default().as_secs(),
                bytes,
            }
        });
        Found {
            state: State::There,
            files: self.files,
            bytes: self.bytes,
            newest,
            more: self.more,
        }
    }
}

/// Whether a name is like the pattern: `*` is anything, `?` one character.
pub(crate) fn fits(pattern: &str, name: &str) -> bool {
    let same = |a: char, b: char| a == b || (cfg!(windows) && a.to_lowercase().eq(b.to_lowercase()));
    let (pattern, name): (Vec<char>, Vec<char>) = (pattern.chars().collect(), name.chars().collect());
    let (mut p, mut n) = (0, 0);
    // Where the last `*` was, and up to where it reaches.
    let mut star = None;
    while n < name.len() {
        match pattern.get(p) {
            Some('*') => {
                star = Some((p, n));
                p += 1;
            }
            Some(c) if *c == '?' || same(*c, name[n]) => {
                p += 1;
                n += 1;
            }
            _ => match star {
                Some((at, reached)) => {
                    star = Some((at, reached + 1));
                    p = at + 1;
                    n = reached + 1;
                }
                None => return false,
            },
        }
    }
    pattern[p..].iter().all(|c| *c == '*')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_fit_a_pattern() {
        for (pattern, name, is) in [
            ("*.dump", "orders.dump", true),
            ("*.dump", "orders.dump.tmp", false),
            ("*", "x", true),
            ("a*b*c", "a-b-b-c", true),
            ("a*b*c", "a-b-b", false),
            ("db-????.sql", "db-2026.sql", true),
            ("db-????.sql", "db-202.sql", false),
            ("**x", "x", true),
        ] {
            assert_eq!(fits(pattern, name), is, "{pattern} {name}");
        }
    }

    /// A folder with two dumps, the newer one first, and a file inside.
    fn folder() -> io::Result<tempfile::TempDir> {
        let dir = tempfile::tempdir()?;
        let hour = Duration::from_secs(3600);
        fs::create_dir(dir.path().join("old"))?;
        for (name, size, age) in [("b.dump", 10, 1), ("a.dump", 20, 5), ("old/notes", 300, 90)] {
            let path = dir.path().join(name);
            fs::write(&path, vec![b'x'; size])?;
            let file = fs::File::options().write(true).open(&path)?;
            file.set_modified(SystemTime::now() - hour * age)?;
        }
        Ok(dir)
    }

    #[test]
    fn it_finds_the_newest() -> io::Result<()> {
        let dir = folder()?;
        let at = |name: &str| look(&dir.path().join(name).to_string_lossy());
        let newest = |f: &Found| f.newest.clone().map(|n| (n.name, n.age / 3600, n.bytes));
        let is = |name: &str, hours, bytes| Some((name.to_owned(), hours, bytes));

        let dumps = at("*.dump");
        assert_eq!((dumps.state, dumps.files, dumps.bytes), (State::There, 2, 30));
        assert_eq!(newest(&dumps), is("b.dump", 1, 10));
        let all = at("");
        assert_eq!((all.files, all.bytes, all.more), (3, 330, false));
        let one = at("a.dump");
        assert_eq!((one.files, newest(&one)), (1, is("a.dump", 5, 20)));

        assert_eq!(at("*.bak"), Found::nothing(State::Missing));
        assert_eq!(at("none"), Found::nothing(State::Missing));
        assert_eq!(at("none/*.dump"), Found::nothing(State::Missing));
        assert_eq!(at("a.dump/x"), Found::nothing(State::Missing));
        fs::create_dir(dir.path().join("empty"))?;
        let empty = at("empty");
        assert_eq!((empty.state, empty.files, empty.newest), (State::There, 0, None));
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn a_link_in_a_folder_is_not_followed() -> io::Result<()> {
        let dir = folder()?;
        std::os::unix::fs::symlink(dir.path(), dir.path().join("old/again"))?;
        let found = look(&dir.path().to_string_lossy());
        // The link itself is one more thing in there.
        assert_eq!((found.files, found.more), (4, false));
        Ok(())
    }

    #[test]
    fn a_wish_during_a_look_is_not_lost() {
        let watched = Watched::default();
        open(&watched.0).due = Some(Instant::now());
        round(&watched.0);
        assert!(open(&watched.0).due.is_some_and(|due| due > Instant::now()));
        watched.hurry();
        round(&watched.0);
        assert_eq!(open(&watched.0).due, None);
    }

    #[test]
    fn it_looks_by_itself() -> io::Result<()> {
        let dir = folder()?;
        let path = dir.path().join("*.dump").to_string_lossy().into_owned();
        let watched = Watched::default();
        assert!(watched.read(Instant::now()).0.is_empty());
        watched.set(&[path.clone(), "not a path".to_owned()]);
        let (words, points) = loop {
            let now = watched.read(Instant::now());
            if !now.0.is_empty() {
                break now;
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        assert_eq!(
            words,
            [
                Word::of(catalog::FILE_STATE, &path, "there"),
                Word::of(catalog::FILE_NEWEST, &path, "b.dump"),
            ]
        );
        let names: Vec<(&str, f64)> = points.iter().map(|p| (p.metric.name, p.value)).collect();
        assert_eq!(names[..2], [("file_count", 2.0), ("file_total", 30.0)]);
        // Nobody wants it any more.
        watched.set(&[]);
        assert!(watched.read(Instant::now()).0.is_empty());
        Ok(())
    }

    #[test]
    fn a_disk_that_says_nothing_is_told() {
        let watched = Watched::default();
        let began = Instant::now();
        {
            let mut now = open(&watched.0);
            now.paths = vec!["/mnt/away".to_owned()];
            now.at = Some(("/mnt/away".to_owned(), began));
        }
        assert!(watched.read(began + HANGS / 2).0.is_empty());
        let (words, _) = watched.read(began + HANGS);
        assert_eq!(words, [Word::of(catalog::FILE_STATE, "/mnt/away", "no answer")]);
    }
}
