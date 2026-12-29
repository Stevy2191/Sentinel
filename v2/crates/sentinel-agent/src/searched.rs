//! Log files that a person wants searched. Only in folders that somebody
//! allowed on this host, and only what is written from now on.

use std::collections::{BTreeMap, VecDeque};
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use sentinel_core::agent::catalog;
use sentinel_core::agent::logs::{Log, MAX_LOGS};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::clock;
use crate::files::write_private;
use crate::sample::Point;
use crate::system::{Word, float};
use crate::watched::fits;

/// Between two looks, and longer when a look takes long: so many times that.
const EVERY: Duration = Duration::from_secs(60);
const REST: u32 = 50;
/// A look that takes longer than this waits for a disk that says nothing.
const HANGS: Duration = Duration::from_secs(120);
/// What is read of one file in one look. Of more, the older part is left out.
const MOST: u64 = 64 << 20;
/// Files that fit one path: those that were written last.
const FILES: usize = 20;
/// A longer line is searched in parts.
const CHUNK: usize = 64 << 10;
/// The start of a file, by which it is known under any name.
const START: usize = 256;
/// Lines around the one that was found, and characters of each.
const AROUND: usize = 2;
const LONGEST: usize = 300;
/// After so many seconds without a look, it starts anew at the end.
const OLD: i64 = 86_400;
/// Where it is in each file, so that nothing is missed or told twice when the
/// agent is started again.
const PLACES: &str = "logs.json";

/// Searches by itself, in a thread: a share that is away holds whoever asks.
#[derive(Debug, Default)]
pub struct Searched(Arc<Mutex<Now>>);

#[derive(Debug, Default)]
struct Now {
    logs: Vec<Log>,
    rules: Rules,
    /// By path.
    followed: BTreeMap<String, Followed>,
    found: BTreeMap<String, Found>,
    /// At which one, and since when.
    at: Option<(String, Instant)>,
    due: Option<Instant>,
}

/// Where it may read.
#[derive(Debug, Default, Clone)]
struct Rules {
    allowed: Vec<PathBuf>,
    /// The agent's own files, which nobody gets to see.
    own: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Found {
    state: &'static str,
    lines: u64,
    warning: Option<Hit>,
    critical: Option<Hit>,
}

/// The last line that was found, with those around it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Hit {
    /// In seconds since 1970.
    at: i64,
    lines: Vec<String>,
    /// How many may still come after it.
    after: usize,
}

fn open(now: &Mutex<Now>) -> MutexGuard<'_, Now> {
    now.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Searched {
    /// In these folders. `own` is where the agent keeps its own files.
    pub fn allow(&self, folders: &[PathBuf], own: &Path) {
        let mut now = open(&self.0);
        now.rules = Rules {
            allowed: folders.to_vec(),
            own: own.to_owned(),
        };
        now.followed = fs::read(own.join(PLACES))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
    }

    /// These from now on. What the server asks for is checked here too.
    pub fn set(&self, logs: &[Log]) {
        let mut now = open(&self.0);
        let good = logs.iter().filter(|l| l.check().is_ok());
        let logs: Vec<Log> = good.take(MAX_LOGS).cloned().collect();
        now.found.retain(|path, _| logs.iter().any(|l| l.path == *path));
        now.logs = logs;
        now.due = None;
    }

    /// The next look is right away.
    pub fn hurry(&self) {
        open(&self.0).due = None;
    }

    /// What was found the last time. Starts the next look when it is time.
    pub fn read(&self, at: Instant) -> (Vec<Word>, Vec<Point>) {
        let mut now = open(&self.0);
        if now.at.is_none() && !now.logs.is_empty() && now.due.is_none_or(|due| at >= due) {
            now.due = Some(at + EVERY);
            now.at = Some((now.logs[0].path.clone(), at));
            let shared = Arc::clone(&self.0);
            let work = move || round(&shared);
            if let Err(e) = std::thread::Builder::new().name("logs".into()).spawn(work) {
                tracing::warn!(error = %e, "the agent cannot search log files");
                now.at = None;
            }
        }
        if let Some((path, since)) = now.at.clone()
            && at.saturating_duration_since(since) >= HANGS
        {
            now.found.insert(path, Found::nothing("no answer"));
        }
        let mut words = Vec::new();
        let mut points = Vec::new();
        for (path, found) in &now.found {
            found.say(path, &mut words, &mut points);
        }
        (words, points)
    }
}

impl Found {
    fn nothing(state: &'static str) -> Self {
        Self {
            state,
            lines: 0,
            warning: None,
            critical: None,
        }
    }

    fn say(&self, path: &str, words: &mut Vec<Word>, points: &mut Vec<Point>) {
        words.push(Word::of(catalog::LOG_STATE, path, self.state));
        if self.state.starts_with("there") {
            points.push(Point::of(catalog::LOG_LINES, path, float(self.lines)));
        }
        for (hit, age, line) in [
            (&self.warning, catalog::LOG_WARNING_AGE, catalog::LOG_WARNING_LINE),
            (
                &self.critical,
                catalog::LOG_CRITICAL_AGE,
                catalog::LOG_CRITICAL_LINE,
            ),
        ] {
            if let Some(hit) = hit {
                let since = u64::try_from(clock::now() / 1000 - hit.at).unwrap_or(0);
                points.push(Point::of(age, path, float(since)));
                words.push(Word::of(line, path, &hit.lines.join("\n")));
            }
        }
    }
}

/// Searches each once.
fn round(shared: &Mutex<Now>) {
    let began = Instant::now();
    let (logs, rules, mut followed) = {
        let mut now = open(shared);
        let followed = std::mem::take(&mut now.followed);
        (now.logs.clone(), now.rules.clone(), followed)
    };
    let before = serde_json::to_vec(&followed).unwrap_or_default();
    followed.retain(|path, _| logs.iter().any(|l| l.path == *path));
    for log in &logs {
        open(shared).at = Some((log.path.clone(), Instant::now()));
        let place = followed.entry(log.path.clone()).or_default();
        let found = place.look(log, &rules, clock::now() / 1000);
        let mut now = open(shared);
        // Nobody may want it any more.
        if now.logs.contains(log) {
            now.found.insert(log.path.clone(), found);
        }
    }
    let after = serde_json::to_vec(&followed).unwrap_or_default();
    // It works without, as on a full disk.
    if after != before
        && let Err(e) = write_private(&rules.own.join(PLACES), &after)
    {
        tracing::debug!(error = %e, "the agent cannot write down where it is in log files");
    }
    let mut now = open(shared);
    now.followed = followed;
    now.at = None;
    // Unless somebody asked for the next one meanwhile.
    if now.due.is_some() {
        now.due = Some(Instant::now() + EVERY.max(began.elapsed() * REST));
    }
}

/// How far it is with one path, and what it found there last.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Followed {
    /// What was searched for.
    log: Option<Log>,
    /// The last look, in seconds since 1970.
    looked: Option<i64>,
    marks: Vec<Mark>,
    warning: Option<Hit>,
    critical: Option<Hit>,
}

/// How far it is in one file. A log gets another name when a new one is begun;
/// it is known by how it starts.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Mark {
    path: PathBuf,
    /// Bytes from the start, and their hash.
    start: usize,
    hash: String,
    offset: u64,
    /// Kept open, so that the end of it is read after it has another name.
    #[serde(skip)]
    file: Option<File>,
}

fn hash(bytes: &[u8]) -> String {
    let hash: [u8; 32] = Sha256::digest(bytes).into();
    hash[..16].iter().map(|b| format!("{b:02x}")).collect()
}

impl Mark {
    fn is(&self, path: &Path, head: &[u8], len: u64) -> bool {
        if self.start == 0 {
            return self.path == path && self.offset == 0;
        }
        len >= self.offset && head.get(..self.start).is_some_and(|s| hash(s) == self.hash)
    }

    fn know(&mut self, path: &Path, head: &[u8]) {
        path.clone_into(&mut self.path);
        if head.len() > self.start {
            self.start = head.len();
            self.hash = hash(head);
        }
    }
}

impl Followed {
    fn look(&mut self, log: &Log, rules: &Rules, now: i64) -> Found {
        if self.looked.is_some_and(|then| !(0..OLD).contains(&(now - then))) {
            *self = Self::default();
        }
        if self.log.as_ref() != Some(log) {
            self.log = Some(log.clone());
            (self.warning, self.critical) = (None, None);
        }
        let mut search = Search {
            now,
            for_warning: texts(&log.warning),
            for_critical: texts(&log.critical),
            but: texts(&log.ignore),
            before: VecDeque::new(),
            warning: self.warning.take(),
            critical: self.critical.take(),
            lines: 0,
        };
        let state = self.search(&log.path, rules, &mut search);
        // Only once it could look: until then nothing is new.
        if state.starts_with("there") || state == "not there" {
            self.looked = Some(now);
        }
        self.warning = search.warning.clone();
        self.critical = search.critical.clone();
        Found {
            state,
            lines: search.lines,
            warning: search.warning,
            critical: search.critical,
        }
    }

    fn search(&mut self, path: &str, rules: &Rules, search: &mut Search) -> &'static str {
        let (paths, many) = match rules.files(path) {
            Ok(found) => found,
            Err(state) => {
                if state == "not there" {
                    self.finish(search);
                }
                return state;
            }
        };
        // At the first look only what comes after it counts. A file that
        // appears later is new from its start.
        let from_start = self.looked.is_some() && !many;
        let mut all = !many;
        let mut failed = "not there";
        let mut marks = Vec::new();
        let mut opened = Vec::new();
        // Each finds its place before any is read: a new file would otherwise
        // take that of one that only has another name now. The oldest first.
        for path in paths.into_iter().rev() {
            let (file, head, len) = match rules.open(&path) {
                Ok(opened) => opened,
                Err(state) => {
                    failed = state;
                    all = false;
                    // Its place is kept for when it can be read again.
                    marks.extend(self.take(|m| m.path == path));
                    continue;
                }
            };
            let mut mark = self
                .take(|m| m.path == path && m.is(&path, &head, len))
                .or_else(|| self.take(|m| m.is(&path, &head, len)))
                .unwrap_or_else(|| Mark {
                    offset: if from_start { 0 } else { len },
                    ..Mark::default()
                });
            mark.know(&path, &head);
            opened.push((file, mark));
        }
        // What is left of those that are gone comes first.
        self.finish(search);
        for (mut file, mut mark) in opened {
            match read_on(&mut file, &mut mark.offset, false, |line| search.line(line)) {
                Ok(whole) => all &= whole,
                Err(_) => all = false,
            }
            search.end();
            mark.file = Some(file);
            marks.push(mark);
        }
        self.marks = marks;
        match (self.marks.iter().any(|m| m.file.is_some()), all) {
            (true, true) => "there",
            (true, false) => "there, not all of it",
            _ => failed,
        }
    }

    fn take(&mut self, is: impl Fn(&Mark) -> bool) -> Option<Mark> {
        let at = self.marks.iter().position(is)?;
        Some(self.marks.swap_remove(at))
    }

    /// Reads the rest of those that are not there any more under a name that
    /// is wanted.
    fn finish(&mut self, search: &mut Search) {
        let (gone, here) = std::mem::take(&mut self.marks)
            .into_iter()
            .partition(|m: &Mark| m.file.is_some() && !same_file(m));
        self.marks = here;
        for mut mark in gone {
            if let Some(mut file) = mark.file.take() {
                let _ = read_on(&mut file, &mut mark.offset, true, |line| search.line(line));
                search.end();
            }
        }
    }
}

/// Whether the file is still the one under its name.
fn same_file(mark: &Mark) -> bool {
    head(&mark.path).is_ok_and(|(_, head, len)| mark.is(&mark.path, &head, len))
}

/// Opens a file, with its start and its size.
fn head(path: &Path) -> io::Result<(File, Vec<u8>, u64)> {
    // Opening a pipe would wait for whoever writes to it.
    if !fs::metadata(path)?.is_file() {
        return Err(io::ErrorKind::IsADirectory.into());
    }
    let mut file = File::open(path)?;
    let len = file.metadata()?.len();
    let mut head = Vec::new();
    Read::by_ref(&mut file)
        .take(START as u64)
        .read_to_end(&mut head)?;
    Ok((file, head, len))
}

fn why(e: &io::Error) -> &'static str {
    match e.kind() {
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => "not there",
        io::ErrorKind::PermissionDenied => "no access",
        io::ErrorKind::IsADirectory => "not a file",
        _ => "no answer",
    }
}

impl Rules {
    /// The files that fit a path, those written last first, and whether there
    /// are more.
    fn files(&self, path: &str) -> Result<(Vec<PathBuf>, bool), &'static str> {
        let path = Path::new(path);
        let last = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
        let folder = path.parent().unwrap_or(path);
        // Also when it is not there, so that somebody hears first what to do.
        if self.allowed.is_empty() {
            return Err("not allowed");
        }
        self.may(folder)?;
        if !last.contains(['*', '?']) {
            return Ok((vec![path.to_owned()], false));
        }
        let mut fitting: Vec<(SystemTime, PathBuf)> = Vec::new();
        for entry in fs::read_dir(folder).map_err(|e| why(&e))?.flatten() {
            if fits(last, &entry.file_name().to_string_lossy())
                && let Ok(about) = fs::metadata(entry.path())
                && about.is_file()
            {
                fitting.push((about.modified().unwrap_or(SystemTime::UNIX_EPOCH), entry.path()));
            }
        }
        if fitting.is_empty() {
            return Err("not there");
        }
        fitting.sort_by(|a, b| b.cmp(a));
        let many = fitting.len() > FILES;
        fitting.truncate(FILES);
        Ok((fitting.into_iter().map(|(_, path)| path).collect(), many))
    }

    /// Whether it may read there: where the path really leads, behind links.
    fn may(&self, path: &Path) -> Result<PathBuf, &'static str> {
        let real = fs::canonicalize(path).map_err(|e| why(&e))?;
        let within = |folder: &PathBuf| fs::canonicalize(folder).is_ok_and(|f| real.starts_with(f));
        if !self.allowed.iter().any(within) || within(&self.own) {
            return Err("not allowed");
        }
        Ok(real)
    }

    fn open(&self, path: &Path) -> Result<(File, Vec<u8>, u64), &'static str> {
        head(&self.may(path)?).map_err(|e| why(&e))
    }
}

/// Gives each line from `offset` on, and moves that behind them. A line that
/// has no end yet waits for the next look, unless this is the `last` one.
/// `false` when a part was left out.
fn read_on(file: &mut File, offset: &mut u64, last: bool, mut line: impl FnMut(&[u8])) -> io::Result<bool> {
    let len = file.metadata()?.len();
    let whole = len.saturating_sub(*offset) <= MOST;
    if !whole {
        *offset = len - MOST;
    }
    file.seek(SeekFrom::Start(*offset))?;
    // Not what is written meanwhile: that could go on forever.
    let mut left = file.take(len.saturating_sub(*offset));
    let mut buffer = Vec::new();
    loop {
        let more = Read::by_ref(&mut left)
            .take(CHUNK as u64)
            .read_to_end(&mut buffer)?;
        let mut done = 0;
        while let Some(end) = buffer[done..].iter().position(|b| *b == b'\n') {
            line(&buffer[done..done + end]);
            done += end + 1;
        }
        let rest = buffer.len() - done;
        if rest >= CHUNK || (more == 0 && last && rest > 0) {
            line(&buffer[done..]);
            done = buffer.len();
        }
        buffer.drain(..done);
        *offset += done as u64;
        if more == 0 {
            return Ok(whole);
        }
    }
}

/// A text in small letters, in the parts between the `*`.
type Text = Vec<String>;

fn texts(typed: &[String]) -> Vec<Text> {
    let parts = |t: &String| t.to_lowercase().split('*').map(str::to_owned).collect();
    typed.iter().map(parts).collect()
}

fn any(texts: &[Text], line: &str) -> bool {
    let has = |parts: &Text| {
        let mut rest = line;
        parts.iter().all(|part| match rest.find(part.as_str()) {
            Some(at) => {
                rest = &rest[at + part.len()..];
                true
            }
            None => false,
        })
    };
    texts.iter().any(has)
}

struct Search {
    now: i64,
    for_warning: Vec<Text>,
    for_critical: Vec<Text>,
    but: Vec<Text>,
    /// The lines before this one.
    before: VecDeque<String>,
    warning: Option<Hit>,
    critical: Option<Hit>,
    lines: u64,
}

impl Search {
    fn line(&mut self, bytes: &[u8]) {
        // Some logs of Windows have two bytes for each letter, one of them 0.
        let bytes: Vec<u8> = bytes.iter().copied().filter(|b| *b != 0).collect();
        let line = String::from_utf8_lossy(&bytes);
        let line = line.trim_end();
        if line.is_empty() {
            return;
        }
        let small = line.to_lowercase();
        let shown = cut(line);
        let critical = any(&self.for_critical, &small);
        let found = (critical || any(&self.for_warning, &small)) && !any(&self.but, &small);
        for hit in [&mut self.warning, &mut self.critical].into_iter().flatten() {
            if hit.after > 0 {
                hit.after -= 1;
                hit.lines.push(format!("  {shown}"));
            }
        }
        if found {
            self.lines += 1;
            let mut lines: Vec<String> = self.before.iter().map(|l| format!("  {l}")).collect();
            lines.push(format!("> {shown}"));
            let hit = Some(Hit {
                at: self.now,
                lines,
                after: AROUND,
            });
            if critical {
                self.critical = hit;
            } else {
                self.warning = hit;
            }
        }
        if self.before.len() == AROUND {
            self.before.pop_front();
        }
        self.before.push_back(shown);
    }

    /// The next lines are from another file, or from later.
    fn end(&mut self) {
        self.before.clear();
        for hit in [&mut self.warning, &mut self.critical].into_iter().flatten() {
            hit.after = 0;
        }
    }
}

fn cut(line: &str) -> String {
    let clean = |c: char| match c {
        '\t' => ' ',
        c if c.is_control() => '?',
        c => c,
    };
    let mut shown: String = line.chars().take(LONGEST).map(clean).collect();
    if line.chars().nth(LONGEST).is_some() {
        shown.push('…');
    }
    shown
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

    struct Here {
        dir: tempfile::TempDir,
        rules: Rules,
        followed: Followed,
        log: Log,
        now: i64,
    }

    impl Here {
        fn new(name: &str) -> Result<Self> {
            let dir = tempfile::tempdir()?;
            let logs = dir.path().join("logs");
            fs::create_dir(&logs)?;
            fs::create_dir(logs.join("own"))?;
            let text = |t: &str| vec![t.to_owned()];
            Ok(Self {
                rules: Rules {
                    allowed: vec![logs.clone()],
                    own: logs.join("own"),
                },
                followed: Followed::default(),
                log: Log {
                    path: logs.join(name).to_string_lossy().into_owned(),
                    warning: text("error"),
                    critical: text("disk*full"),
                    ignore: text("0 errors"),
                },
                now: 1_000_000,
                dir,
            })
        }

        fn at(&self, name: &str) -> PathBuf {
            self.dir.path().join("logs").join(name)
        }

        fn write(&self, name: &str, text: &str) -> io::Result<()> {
            let mut options = fs::OpenOptions::new();
            let mut file = options.append(true).create(true).open(self.at(name))?;
            file.write_all(text.as_bytes())
        }

        fn look(&mut self) -> Found {
            self.now += 60;
            self.followed.look(&self.log, &self.rules, self.now)
        }

        /// How many lines were found.
        fn lines(&mut self) -> (&'static str, u64) {
            let found = self.look();
            (found.state, found.lines)
        }

        /// As when the agent is started again.
        fn again(&mut self) -> Result {
            self.followed = serde_json::from_slice(&serde_json::to_vec(&self.followed)?)?;
            Ok(())
        }
    }

    #[test]
    fn it_finds_only_what_is_new() -> Result {
        let mut here = Here::new("app.log")?;
        here.write("app.log", "an old error\n")?;
        assert_eq!(here.lines(), ("there", 0));
        here.write(
            "app.log",
            "one\ntwo\nthree\nAn ERROR\nfour\n0 errors now\nfive\nan err",
        )?;
        let found = here.look();
        assert_eq!((found.lines, found.critical), (1, None));
        let hit = found.warning.ok_or("nothing")?;
        assert_eq!(hit.at, here.now);
        assert_eq!(
            hit.lines,
            ["  two", "  three", "> An ERROR", "  four", "  0 errors now"]
        );
        // The end of the line came later.
        here.write("app.log", "or\nThe disk /srv is full: error\n")?;
        let found = here.look();
        assert_eq!(found.lines, 2);
        assert!(found.warning.is_some_and(|h| h.lines[0] == "> an error"));
        assert!(found.critical.is_some_and(|h| h.lines.len() == 2));
        // What was found stays, until something else is searched for.
        let later = here.look();
        assert_eq!((later.lines, later.warning.is_some()), (0, true));
        here.log.warning = vec!["warn".to_owned()];
        assert_eq!(here.look().warning, None);
        Ok(())
    }

    #[test]
    fn a_log_that_is_rotated_is_read_to_its_end() -> Result {
        for name in ["app.log", "app.log*"] {
            for (restarted, app_age) in [(false, 0), (false, 90), (true, 0), (true, 90)] {
                let mut here = Here::new(name)?;
                here.write("app.log", "start\n")?;
                here.look();
                here.write("app.log", "error 1\n")?;
                assert_eq!(here.lines(), ("there", 1));
                if restarted {
                    here.again()?;
                    assert_eq!(here.lines(), ("there", 0), "it knows where it was");
                }
                here.write("app.log", "error 2\nerror 3")?;
                fs::rename(here.at("app.log"), here.at("app.log.1"))?;
                here.write("app.log", "a new one\nerror 4\n")?;
                // Which one was written last says nothing about which is new.
                for (file, age) in [("app.log", app_age), ("app.log.1", 60)] {
                    let file = fs::OpenOptions::new().append(true).open(here.at(file))?;
                    file.set_modified(SystemTime::now() - Duration::from_secs(age))?;
                }
                // A name of its own still waits for the end of the line.
                let all = if name == "app.log" { 3 } else { 2 };
                assert_eq!(here.lines(), ("there", all), "{name} {restarted} {app_age}");
                assert_eq!(here.lines(), ("there", 0));
                // Emptied, and written again.
                fs::File::create(here.at("app.log"))?;
                here.write("app.log", "error 5\n")?;
                assert_eq!(here.lines(), ("there", 1));
            }
        }
        Ok(())
    }

    #[test]
    fn a_log_that_appears_later_is_new() -> Result {
        let mut here = Here::new("app-*.log")?;
        assert_eq!(here.lines(), ("not there", 0));
        here.write("app-1.log", "error\n")?;
        assert_eq!(here.lines(), ("there", 1));
        here.write("app-1.log", "error\n")?;
        here.write("app-2.log", "error too\n")?;
        assert_eq!(here.lines(), ("there", 2));
        // After a long time without a look it begins at the end.
        here.write("app-2.log", "error\n")?;
        here.now += 2 * OLD;
        assert_eq!(here.lines(), ("there", 0));
        Ok(())
    }

    #[test]
    fn it_reads_only_where_it_may() -> Result {
        let mut here = Here::new("app.log")?;
        here.write("own/key", "error\n")?;
        here.write("app.log", "x\n")?;
        fs::write(here.dir.path().join("secret"), "error\n")?;
        assert_eq!(here.lines().0, "there");
        for (path, is) in [
            (here.at("own/key"), "not allowed"),
            (here.dir.path().join("secret"), "not allowed"),
            (here.at("none/x.log"), "not there"),
        ] {
            here.log.path = path.to_string_lossy().into_owned();
            here.followed = Followed::default();
            assert_eq!(here.lines(), (is, 0), "{}", path.display());
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(here.dir.path().join("secret"), here.at("link.log"))?;
            here.log.path = here.at("link.log").to_string_lossy().into_owned();
            assert_eq!(here.lines(), ("not allowed", 0));
        }
        here.log.path = here.at("app.log").to_string_lossy().into_owned();
        here.rules.allowed.clear();
        assert_eq!(here.lines(), ("not allowed", 0));
        Ok(())
    }

    #[test]
    fn long_lines_and_two_bytes_for_a_letter() -> Result {
        let mut here = Here::new("app.log")?;
        here.write("app.log", "x\n")?;
        here.look();
        here.write(
            "app.log",
            &format!("{}\nan error\t{}\n", "y".repeat(300_000), "z".repeat(400)),
        )?;
        let hit = here.look().warning.ok_or("nothing")?;
        let line = hit.lines.last().ok_or("nothing")?;
        assert!(
            line.starts_with("> an error zzz") && line.ends_with("z…"),
            "{line}"
        );
        let wide: String = "an error\r\n".chars().flat_map(|c| [c, '\0']).collect();
        here.write("app.log", &wide)?;
        assert_eq!(here.lines(), ("there", 1));
        Ok(())
    }

    #[test]
    fn a_wish_during_a_look_is_not_lost() {
        let searched = Searched::default();
        open(&searched.0).due = Some(Instant::now());
        round(&searched.0);
        assert!(open(&searched.0).due.is_some_and(|due| due > Instant::now()));
        searched.hurry();
        round(&searched.0);
        assert_eq!(open(&searched.0).due, None);
    }

    #[test]
    fn it_looks_by_itself() -> Result {
        let here = Here::new("app.log")?;
        here.write("app.log", "x\n")?;
        let searched = Searched::default();
        searched.allow(&here.rules.allowed, &here.rules.own);
        searched.set(std::slice::from_ref(&here.log));
        let wait = |lines: f64| {
            for _ in 0..2_000 {
                let (words, points) = searched.read(Instant::now());
                if points
                    .iter()
                    .any(|p| p.metric == catalog::LOG_LINES && p.value == lines)
                {
                    return Some((words, points));
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            None
        };
        let (words, _) = wait(0.0).ok_or("no look")?;
        assert_eq!(words, [Word::of(catalog::LOG_STATE, &here.log.path, "there")]);
        here.write("app.log", "an error\n")?;
        searched.hurry();
        let (words, points) = wait(1.0).ok_or("no second look")?;
        assert_eq!(
            words[1],
            Word::of(catalog::LOG_WARNING_LINE, &here.log.path, "> an error")
        );
        assert!(
            points
                .iter()
                .any(|p| p.metric == catalog::LOG_WARNING_AGE && p.value < 60.0)
        );
        searched.set(&[]);
        assert!(searched.read(Instant::now()).0.is_empty());
        Ok(())
    }
}
