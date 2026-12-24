//! The machine Sentinel runs on (phase 2, task A5): processor, memory, load
//! and disk. Read from `/proc`, which shows the whole machine even inside a
//! container, and from the disks that hold Sentinel's data. The sampler in
//! [`crate::health`] records them on the "sentinel" host. Developer notes:
//! `v2/docs/dev/self-monitoring.md`.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use serde::Serialize;
use utoipa::ToSchema;

/// The machine now.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, ToSchema)]
pub struct Machine {
    /// Processor use over the last minute (percent); `None` until there are
    /// two samples.
    pub cpu_pct: Option<f64>,
    /// Processor cores.
    pub cpus: Option<u32>,
    /// Load average over one minute.
    pub load_1m: Option<f64>,
    /// Memory; `None` where it cannot be read.
    pub memory: Option<Space>,
    /// The fullest of the disks Sentinel writes to.
    pub disk: Option<Space>,
}

/// Something that fills up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
pub struct Space {
    /// All of it (bytes).
    pub total_bytes: u64,
    /// What programs can still use (bytes).
    pub free_bytes: u64,
}

impl Space {
    /// Percent used.
    pub fn used_pct(&self) -> f64 {
        if self.total_bytes == 0 {
            return 0.0;
        }
        let used = self.total_bytes.saturating_sub(self.free_bytes);
        used as f64 * 100.0 / self.total_bytes as f64
    }
}

/// Processor time since the machine started, in ticks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CpuTimes {
    busy: u64,
    total: u64,
}

impl CpuTimes {
    /// Percent busy since `before`; `None` without a span.
    fn busy_since(self, before: Self) -> Option<f64> {
        let total = self.total.checked_sub(before.total).filter(|t| *t > 0)?;
        let busy = self.busy.saturating_sub(before.busy).min(total);
        Some(busy as f64 * 100.0 / total as f64)
    }
}

/// The first line of `/proc/stat`: user, nice, system, idle, iowait, irq,
/// softirq, steal (guest time is already in user). Waiting for a disk is
/// not work, so it counts as idle.
fn parse_stat(text: &str) -> Option<CpuTimes> {
    let line = text.lines().find(|l| l.starts_with("cpu "))?;
    let n: Vec<u64> = line
        .split_whitespace()
        .skip(1)
        .take(8)
        .map_while(|v| v.parse().ok())
        .collect();
    let idle = n.get(3)? + n.get(4).copied().unwrap_or(0);
    let total: u64 = n.iter().sum();
    Some(CpuTimes {
        busy: total.saturating_sub(idle),
        total,
    })
}

/// `/proc/meminfo`: what is available counts what the disk cache would give
/// back, so a busy cache does not look like a full memory.
fn parse_meminfo(text: &str) -> Option<Space> {
    let kb = |name: &str| -> Option<u64> {
        let line = text.lines().find_map(|l| l.strip_prefix(name))?;
        line.split_whitespace().next()?.parse::<u64>().ok()
    };
    Some(Space {
        total_bytes: kb("MemTotal:")?.checked_mul(1024)?,
        free_bytes: kb("MemAvailable:")?.checked_mul(1024)?,
    })
}

fn parse_loadavg(text: &str) -> Option<f64> {
    text.split_whitespace().next()?.parse().ok()
}

/// The disk a folder is on. Free is what programs can use, without the part
/// reserved for root, and that part counts as used, as in `df`'s percentage.
fn disk(path: &Path) -> Option<Space> {
    let s = rustix::fs::statvfs(path).ok()?;
    let used = s.f_blocks.saturating_sub(s.f_bfree);
    Some(Space {
        total_bytes: (used + s.f_bavail).checked_mul(s.f_frsize)?,
        free_bytes: s.f_bavail.checked_mul(s.f_frsize)?,
    })
    .filter(|d| d.total_bytes > 0)
}

fn fullest(disks: impl IntoIterator<Item = Space>) -> Option<Space> {
    disks
        .into_iter()
        .max_by(|a, b| a.used_pct().total_cmp(&b.used_pct()))
}

static DATA_DIR: OnceLock<PathBuf> = OnceLock::new();

/// Remembers a folder Sentinel writes to; its disk is watched beside the one
/// Sentinel itself is on. Call once, at start.
pub fn watch_dir(dir: &Path) {
    let _ = DATA_DIR.set(dir.to_path_buf());
}

fn last_cpu() -> &'static Mutex<Option<f64>> {
    static LAST: Mutex<Option<f64>> = Mutex::new(None);
    &LAST
}

/// Everything but the processor, which needs two readings.
fn read_now() -> Machine {
    let proc = |name: &str| std::fs::read_to_string(Path::new("/proc").join(name)).ok();
    let dirs = [Some(Path::new("/")), DATA_DIR.get().map(PathBuf::as_path)];
    Machine {
        cpu_pct: None,
        cpus: std::thread::available_parallelism()
            .ok()
            .and_then(|n| u32::try_from(n.get()).ok()),
        load_1m: proc("loadavg").as_deref().and_then(parse_loadavg),
        memory: proc("meminfo").as_deref().and_then(parse_meminfo),
        disk: fullest(dirs.into_iter().flatten().filter_map(disk)),
    }
}

/// The machine now, with the processor use the sampler worked out last.
pub fn current() -> Machine {
    Machine {
        cpu_pct: last_cpu().lock().ok().and_then(|c| *c),
        ..read_now()
    }
}

/// A sample for the sampler: `prev` keeps the processor times between calls.
pub fn sample(prev: &mut Option<CpuTimes>) -> Machine {
    let times = std::fs::read_to_string("/proc/stat")
        .ok()
        .as_deref()
        .and_then(parse_stat);
    let cpu = times.zip(*prev).and_then(|(now, before)| now.busy_since(before));
    *prev = times;
    if let Ok(mut last) = last_cpu().lock() {
        *last = cpu;
    }
    Machine {
        cpu_pct: cpu,
        ..read_now()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn processor() {
        let a = parse_stat("cpu  100 0 50 800 50 0 0 0 0 0\ncpu0 1 1 1 1\n").unwrap_or_default();
        assert_eq!(
            a,
            CpuTimes {
                busy: 150,
                total: 1000
            }
        );
        let b = parse_stat("cpu  160 0 70 900 70 0 0 0 0 0\n").unwrap_or_default();
        assert_eq!(b.busy_since(a), Some(40.0));
        assert_eq!(a.busy_since(a), None);
        // A restarted counter says nothing.
        assert_eq!(a.busy_since(b), None);
        assert_eq!(parse_stat("intr 5"), None);
    }

    #[test]
    fn memory_counts_the_cache_as_free() {
        let m = parse_meminfo("MemTotal:  1000 kB\nMemFree:  10 kB\nMemAvailable:  250 kB\n");
        let Some(m) = m else { panic!("not parsed") };
        assert_eq!((m.total_bytes, m.free_bytes), (1_024_000, 256_000));
        assert!((m.used_pct() - 75.0).abs() < 1e-9);
        assert_eq!(parse_meminfo("MemTotal: 1000 kB\n"), None);
        assert_eq!(parse_loadavg("0.52 0.58 0.59 1/389 1234\n"), Some(0.52));
    }

    #[test]
    fn the_fullest_disk_counts() {
        let s = |free| Space {
            total_bytes: 100,
            free_bytes: free,
        };
        assert_eq!(fullest([s(60), s(10), s(90)]), Some(s(10)));
        assert_eq!(fullest([]), None);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn reads_this_machine() {
        let mut prev = None;
        assert_eq!(sample(&mut prev).cpu_pct, None);
        assert!(prev.is_some());
        let m = current();
        assert!(m.memory.is_some_and(|x| x.total_bytes > x.free_bytes));
        assert!(m.disk.is_some_and(|x| (0.0..=100.0).contains(&x.used_pct())));
        assert!(m.load_1m.is_some());
    }
}
