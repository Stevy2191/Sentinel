//! What is measured between reports. For now the CPU; D1 adds the rest.

use std::io;
use std::time::{Duration, Instant};

use sentinel_core::agent::catalog;
use sentinel_core::agent::messages::{Average, Is, Value};

/// What the graphs keep one value of.
const MINUTE: Duration = Duration::from_secs(60);

/// Between an extra sample and the one before.
const EXTRA: Duration = Duration::from_secs(2);

/// Processor time since the system started, in whatever unit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Times {
    idle: u64,
    total: u64,
}

/// Takes samples and makes averages of them.
#[derive(Debug, Default)]
pub struct Sampler {
    last: Option<Times>,
    /// Since the last average.
    cpu: Vec<f64>,
    now: Option<f64>,
    since: Option<Instant>,
    at: Option<Instant>,
}

impl Sampler {
    /// Takes one sample. One that fails is left out, and tried again.
    pub fn take(&mut self, now: Instant) {
        self.at = Some(now);
        self.since.get_or_insert(now);
        match cpu_times() {
            Ok(times) => self.cpu(times),
            Err(e) => tracing::warn!(error = %e, "the CPU's use cannot be read"),
        }
    }

    /// One in between. A share of a moment says little, so not right after
    /// the last.
    pub fn take_extra(&mut self, now: Instant) {
        if self.at.is_none_or(|at| now.duration_since(at) >= EXTRA) {
            self.take(now);
        }
    }

    fn cpu(&mut self, times: Times) {
        let busy = self.last.and_then(|last| busy(last, times));
        self.last = Some(times);
        if let Some(percent) = busy {
            self.now = Some(percent);
            self.cpu.push(percent);
        }
    }

    /// How things are now.
    pub fn values(&self) -> Vec<Value> {
        let cpu = self.now.map(|percent| Value {
            metric: catalog::CPU.name.to_owned(),
            instance: String::new(),
            is: Is::Number(percent),
        });
        cpu.into_iter().collect()
    }

    /// The averages, when a minute is over; then it starts again.
    pub fn minute(&mut self, now: Instant) -> Vec<Average> {
        if self.since.is_none_or(|since| now.duration_since(since) < MINUTE) {
            return Vec::new();
        }
        self.since = Some(now);
        let samples = std::mem::take(&mut self.cpu);
        if samples.is_empty() {
            return Vec::new();
        }
        #[allow(clippy::cast_precision_loss, reason = "a handful of samples")]
        let average = samples.iter().sum::<f64>() / samples.len() as f64;
        vec![Average {
            metric: catalog::CPU.name.to_owned(),
            instance: String::new(),
            average,
            highest: samples.into_iter().reduce(f64::max),
        }]
    }
}

/// Percent of all cores in use between two moments.
fn busy(from: Times, to: Times) -> Option<f64> {
    let total = to.total.checked_sub(from.total).filter(|t| *t > 0)?;
    // The kernel may count idle time a little back.
    let idle = to.idle.saturating_sub(from.idle).min(total);
    #[allow(clippy::cast_precision_loss, reason = "a share of a few seconds")]
    let percent = 100.0 * (total - idle) as f64 / total as f64;
    Some(percent)
}

#[cfg(target_os = "linux")]
fn cpu_times() -> io::Result<Times> {
    let stat = std::fs::read_to_string("/proc/stat")?;
    parse(&stat).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "odd /proc/stat"))
}

/// The first line: user, nice, system, idle, waiting for the disk, interrupts
/// (two), stolen by the hypervisor. Guests come after and are in `user` too.
#[cfg(target_os = "linux")]
fn parse(stat: &str) -> Option<Times> {
    let mut fields = stat.lines().next()?.strip_prefix("cpu ")?.split_whitespace();
    let mut times = [0u64; 8];
    for time in &mut times {
        *time = fields.next()?.parse().ok()?;
    }
    Some(Times {
        // Waiting for a disk is idle: something else could run.
        idle: times[3].checked_add(times[4])?,
        total: times.iter().try_fold(0u64, |sum, t| sum.checked_add(*t))?,
    })
}

#[cfg(windows)]
fn cpu_times() -> io::Result<Times> {
    let times = sentinel_winapi::cpu_times()?;
    Ok(Times {
        idle: times.idle,
        total: times.total,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn times(idle: u64, total: u64) -> Times {
        Times { idle, total }
    }

    #[test]
    fn a_minute_has_an_average_and_a_highest() {
        let start = Instant::now();
        let mut s = Sampler {
            since: Some(start),
            ..Sampler::default()
        };
        // The first one only says where to count from.
        s.cpu(times(100, 1_000));
        assert!(s.values().is_empty());
        s.cpu(times(190, 1_100));
        s.cpu(times(240, 1_200));
        assert_eq!(s.values()[0].is, Is::Number(50.0));

        assert!(s.minute(start + Duration::from_secs(59)).is_empty());
        let over = s.minute(start + MINUTE);
        assert_eq!((over[0].average, over[0].highest), (30.0, Some(50.0)));
        // And from the start again.
        assert!(s.minute(start + MINUTE + MINUTE).is_empty());
    }

    #[test]
    fn odd_counters_do_no_harm() {
        assert_eq!(busy(times(5, 10), times(5, 10)), None);
        assert_eq!(busy(times(5, 10), times(1, 4)), None);
        assert_eq!(busy(times(50, 100), times(40, 110)), Some(100.0));
        assert_eq!(busy(times(0, 100), times(500, 110)), Some(0.0));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_first_line_of_proc_stat() {
        let stat = "cpu  100 10 50 800 30 5 5 20 7 0\ncpu0 1 1 1 1 1 1 1 1 0 0\n";
        assert_eq!(parse(stat), Some(times(830, 1_020)));
        assert_eq!(parse("cpu  1 2 3"), None);
        assert_eq!(parse(""), None);
    }

    #[test]
    fn this_system_can_be_read() -> io::Result<()> {
        let now = cpu_times()?;
        assert!(now.total > 0 && now.idle <= now.total);
        Ok(())
    }
}
