//! What the agent itself uses, so that it can keep to its budget (under 2 %
//! CPU and 64 MB).

use std::io;
use std::time::Duration;

/// What this process has used itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Usage {
    /// Processor time since the agent started, over all cores.
    pub cpu: Duration,
    /// Memory in use now.
    pub memory_bytes: u64,
}

/// Asks the system what the agent uses.
#[cfg(windows)]
pub fn own() -> io::Result<Usage> {
    let own = sentinel_winapi::own_usage()?;
    Ok(Usage {
        cpu: own.cpu,
        memory_bytes: own.memory_bytes,
    })
}

/// Asks the system what the agent uses.
#[cfg(target_os = "linux")]
pub fn own() -> io::Result<Usage> {
    let stat = std::fs::read_to_string("/proc/self/stat")?;
    let status = std::fs::read_to_string("/proc/self/status")?;
    let odd = |what| io::Error::new(io::ErrorKind::InvalidData, format!("odd {what}"));
    Ok(Usage {
        cpu: cpu_time(&stat).ok_or_else(|| odd("/proc/self/stat"))?,
        memory_bytes: resident(&status).ok_or_else(|| odd("/proc/self/status"))?,
    })
}

/// User and system time, fields 14 and 15 of `/proc/<pid>/stat`.
#[cfg(target_os = "linux")]
fn cpu_time(stat: &str) -> Option<Duration> {
    // Always 100 a second for programs on amd64 and arm64, whatever the kernel
    // itself counts in.
    const MILLIS_PER_TICK: u64 = 10;
    // The name of the program, field 2, may hold spaces and brackets itself.
    let (_, after_name) = stat.rsplit_once(')')?;
    let mut fields = after_name.split_whitespace().skip(11);
    let user: u64 = fields.next()?.parse().ok()?;
    let system: u64 = fields.next()?.parse().ok()?;
    let ticks = user.checked_add(system)?;
    Some(Duration::from_millis(ticks.checked_mul(MILLIS_PER_TICK)?))
}

/// `VmRSS` of `/proc/<pid>/status`, in bytes.
#[cfg(target_os = "linux")]
fn resident(status: &str) -> Option<u64> {
    let line = status.lines().find_map(|l| l.strip_prefix("VmRSS:"))?;
    let kib: u64 = line.trim().strip_suffix("kB")?.trim().parse().ok()?;
    kib.checked_mul(1024)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn work_shows_as_processor_time() -> io::Result<()> {
        let before = own()?;
        assert!(before.memory_bytes > 100_000, "{before:?}");
        assert!(before.memory_bytes < 1 << 30, "{before:?}");

        let started = std::time::Instant::now();
        let mut now = own()?;
        while now.cpu < before.cpu + Duration::from_millis(100) {
            assert!(started.elapsed().as_secs() < 30, "{before:?} {now:?}");
            now = own()?;
        }
        Ok(())
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_name_with_brackets_and_spaces_moves_no_field() {
        let stat = "7 (a) 1 (b c) S 1 7 7 0 -1 4194560 90 0 0 0 250 50 0 0 20 0 1 0 5 0 0";
        assert_eq!(cpu_time(stat), Some(Duration::from_secs(3)));
        assert_eq!(cpu_time("7 (a) S 1"), None);
        assert_eq!(cpu_time(""), None);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn memory_is_read_in_bytes() {
        assert_eq!(resident("Name:\ta\nVmRSS:\t    2048 kB\n"), Some(2 << 20));
        assert_eq!(resident("Name:\ta\n"), None);
    }
}
