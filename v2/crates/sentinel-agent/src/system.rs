//! How the system is at one moment. Each system has its own way to ask.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};
use std::time::Instant;

use sentinel_core::agent::catalog::{self, Metric};
use sentinel_core::agent::messages::Settings;
use sentinel_core::agent::programs::Running;

use crate::sample::Point;
use crate::scripts::Scripts;
use crate::searched::Searched;
use crate::watched::Watched;

#[cfg(target_os = "linux")]
mod disks;
#[cfg(target_os = "linux")]
mod docker;
#[cfg(target_os = "linux")]
mod jobs;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(any(target_os = "linux", windows))]
mod ports;
#[cfg(target_os = "linux")]
mod raid;
#[cfg(any(target_os = "linux", windows))]
mod services;
#[cfg(any(target_os = "linux", windows))]
mod top;
#[cfg(any(target_os = "linux", windows))]
mod watch;
#[cfg(windows)]
mod windows;

/// From this much on, in percent, it says which programs use the most.
const HIGH: f64 = 70.0;

/// What the system says at one moment. A counter says something only next to
/// an earlier one.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Snapshot {
    pub cpu: Option<Times>,
    pub cores: BTreeMap<String, Times>,
    pub disks: BTreeMap<String, Disk>,
    pub cards: BTreeMap<String, Card>,
    /// What says something by itself.
    pub levels: Vec<Point>,
    pub words: Vec<Word>,
    /// Processor time of each container since it started, in microseconds.
    pub containers: BTreeMap<String, u64>,
}

/// Something that is a word and not a number.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Word {
    pub metric: Metric,
    /// Which service.
    pub instance: String,
    pub text: String,
}

impl Word {
    pub fn of(metric: Metric, instance: &str, text: &str) -> Self {
        Self {
            metric,
            instance: instance.to_owned(),
            text: text.to_owned(),
        }
    }
}

/// Processor time since the system started, in whatever unit.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Times {
    /// With the time that it waited for a disk: something else could have run.
    pub idle: u64,
    /// Waited for a disk; `None` where the system does not say.
    pub iowait: Option<u64>,
    /// Given to others by the hypervisor.
    pub steal: Option<u64>,
    pub total: u64,
}

/// What a disk did since the system started.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Disk {
    pub read_bytes: u64,
    pub written_bytes: u64,
    /// Reads and writes, and how long they took together.
    pub done: u64,
    pub took_ms: u64,
    pub busy_ms: u64,
}

/// What went through a network card since the system started.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Card {
    pub in_bytes: u64,
    pub out_bytes: u64,
    /// In and out together.
    pub errors: u64,
    pub dropped: u64,
}

/// Asks the system.
#[derive(Debug, Default)]
pub struct System {
    /// What could not be read the last time, so that the log says it once.
    failing: BTreeSet<&'static str>,
    #[cfg(any(target_os = "linux", windows))]
    services: services::Services,
    #[cfg(any(target_os = "linux", windows))]
    ports: ports::Ports,
    #[cfg(target_os = "linux")]
    docker: docker::Docker,
    #[cfg(target_os = "linux")]
    jobs: jobs::Jobs,
    #[cfg(target_os = "linux")]
    packages: crate::packages::Packages,
    #[cfg(target_os = "linux")]
    disk_health: crate::disk_health::DiskHealth,
    #[cfg(any(target_os = "linux", windows))]
    top: top::Top,
    #[cfg(any(target_os = "linux", windows))]
    watched: watch::Watch,
    files: Watched,
    logs: Searched,
    scripts: Scripts,
    /// The processor was that busy at the last look.
    busy: bool,
}

impl System {
    /// `docker` is whether an administrator let the agent ask Docker.
    #[cfg_attr(not(target_os = "linux"), allow(unused_variables))]
    pub fn new(docker: bool) -> Self {
        Self {
            #[cfg(target_os = "linux")]
            docker: docker::Docker::new(docker),
            ..Self::default()
        }
    }

    /// Where log files may be searched, and where the agent's own files are.
    pub fn allow_logs(&self, folders: &[PathBuf], own: &Path) {
        self.logs.allow(folders, own);
    }

    /// Where the scripts of this host are.
    pub fn scripts_within(&self, folder: PathBuf) {
        self.scripts.within(folder);
    }

    /// What a person wants checked from now on.
    pub fn watch(&mut self, settings: &Settings) {
        self.files.set(&settings.files);
        self.logs.set(&settings.logs);
        #[cfg(any(target_os = "linux", windows))]
        self.watched.set(&settings.programs);
    }

    /// The programs that run now, by name; `None` when that cannot be read.
    #[allow(
        clippy::unused_self,
        clippy::missing_const_for_fn,
        reason = "on other systems"
    )]
    pub fn running(&mut self) -> Option<Vec<Running>> {
        #[cfg(target_os = "linux")]
        let all = linux::all_programs(self);
        #[cfg(windows)]
        let all = windows::all_programs();
        #[cfg(any(target_os = "linux", windows))]
        return self.try_read("the programs", all).map(|all| watch::running(&all));
        #[cfg(not(any(target_os = "linux", windows)))]
        None
    }

    /// Somebody waits for how things are right now.
    pub fn hurry(&mut self) {
        self.files.hurry();
        self.logs.hurry();
        self.scripts.hurry();
        #[cfg(any(target_os = "linux", windows))]
        {
            self.services.hurry();
            self.ports.hurry();
        }
        #[cfg(target_os = "linux")]
        {
            self.docker.hurry();
            self.jobs.hurry();
        }
    }

    /// How busy the processor was, in percent.
    pub fn was(&mut self, cpu: f64) {
        self.busy = cpu >= HIGH;
    }

    /// Whether to look which programs use the most: now and at the next look,
    /// because that takes two.
    #[cfg(any(target_os = "linux", windows))]
    fn look(&self, levels: &[Point]) -> bool {
        let full = |p: &Point| p.metric == catalog::MEMORY && p.value >= HIGH;
        self.busy || levels.iter().any(full)
    }

    /// The programs that are watched, and which use the most while something
    /// is high.
    #[cfg(any(target_os = "linux", windows))]
    fn programs(&mut self, out: &mut Snapshot, read: impl FnOnce(&Self) -> io::Result<Vec<top::Program>>) {
        let high = self.look(&out.levels);
        if !high {
            self.top.rest();
        }
        if !high && self.watched.is_empty() {
            return;
        }
        let programs = read(self);
        let Some(programs) = self.try_read("the programs", programs) else {
            return;
        };
        let total = out.cpu.map_or(0, |c| c.total);
        out.levels.extend(self.watched.points(&programs, total));
        if !high {
            return;
        }
        let memory = out.levels.iter().find(|p| p.metric == catalog::MEMORY_TOTAL);
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "bytes of memory"
        )]
        let memory = memory.map_or(0, |p| p.value as u64);
        out.words.extend(self.top.words(&programs, total, memory));
    }

    /// How it is now, without what cannot be read.
    pub fn read(&mut self) -> Snapshot {
        let mut snapshot = Snapshot::default();
        #[cfg(target_os = "linux")]
        linux::read(self, &mut snapshot);
        #[cfg(windows)]
        windows::read(self, &mut snapshot);
        let now = Instant::now();
        for (words, levels) in [self.files.read(now), self.logs.read(now)] {
            snapshot.words.extend(words);
            snapshot.levels.extend(levels);
        }
        snapshot.words.extend(self.scripts.read(now));
        snapshot
    }

    /// `None` when it failed, which goes to the log the first time.
    fn try_read<T>(&mut self, what: &'static str, read: io::Result<T>) -> Option<T> {
        match read {
            Ok(value) => {
                if self.failing.remove(what) {
                    tracing::info!("{what} can be read again");
                }
                Some(value)
            }
            Err(e) => {
                if self.failing.insert(what) {
                    tracing::warn!(error = %e, "{what} cannot be read");
                }
                None
            }
        }
    }
}

#[allow(clippy::cast_precision_loss, reason = "sizes are far below 2^52 bytes")]
pub(crate) fn float(n: u64) -> f64 {
    n as f64
}

fn percent(part: u64, total: u64) -> f64 {
    100.0 * float(part) / float(total)
}

/// How many of those in trouble are named.
const NAMED: usize = 20;

/// Those in trouble in one line, or `none`.
fn named(trouble: &[String]) -> String {
    if trouble.is_empty() {
        return "none".to_owned();
    }
    let mut names = trouble
        .iter()
        .take(NAMED)
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join(", ");
    if let Some(more) = trouble.len().checked_sub(NAMED).filter(|n| *n > 0) {
        names.push_str(&format!(" and {more} more"));
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn many_in_trouble_are_counted() {
        assert_eq!(named(&[]), "none");
        let many: Vec<String> = (0..23).map(|n| n.to_string()).collect();
        assert!(named(&many).ends_with("18, 19 and 3 more"));
    }
}
