//! What is measured between reports: how the system is now, and the average of
//! each minute for the graphs. [`crate::system`] reads it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use sentinel_core::agent::catalog::{self, Metric};
use sentinel_core::agent::messages::{Average, Is, Settings, Value};
use sentinel_core::agent::programs::Running;

use crate::system::{Card, Disk, Snapshot, System, Times};

/// What the graphs keep one value of.
const MINUTE: Duration = Duration::from_secs(60);

/// Between an extra sample and the one before.
const EXTRA: Duration = Duration::from_secs(2);

/// One number.
#[derive(Debug, Clone, PartialEq)]
pub struct Point {
    pub metric: Metric,
    /// Which disk, card or core; empty when there is one.
    pub instance: String,
    pub value: f64,
}

impl Point {
    pub fn new(metric: Metric, value: f64) -> Self {
        Self::of(metric, "", value)
    }

    pub fn of(metric: Metric, instance: &str, value: f64) -> Self {
        Self {
            metric,
            instance: instance.to_owned(),
            value,
        }
    }
}

/// The samples of a minute, each as long as it lasted.
#[derive(Debug, Clone, Copy, Default)]
struct Sum {
    sum: f64,
    seconds: f64,
    highest: Option<f64>,
}

/// Takes samples and makes averages of them.
#[derive(Debug, Default)]
pub struct Sampler {
    system: System,
    last: Option<(Instant, Snapshot)>,
    now: Vec<Point>,
    /// Since the last average.
    minute: BTreeMap<(&'static str, String), Sum>,
    since: Option<Instant>,
}

impl Sampler {
    /// `docker` is whether an administrator let the agent ask Docker.
    pub fn new(docker: bool) -> Self {
        Self {
            system: System::new(docker),
            ..Self::default()
        }
    }

    /// Where log files may be searched, and where the agent's own files are.
    pub fn allow_logs(&self, folders: &[PathBuf], own: &Path) {
        self.system.allow_logs(folders, own);
    }

    /// Where the scripts of this host are.
    pub fn scripts_within(&self, folder: PathBuf) {
        self.system.scripts_within(folder);
    }

    /// What a person wants checked from now on.
    pub fn watch(&mut self, settings: &Settings) {
        self.system.watch(settings);
    }

    /// The programs that run now.
    pub fn running(&mut self) -> Option<Vec<Running>> {
        self.system.running()
    }

    /// Takes one sample. What cannot be read is left out, and tried again.
    pub fn take(&mut self, now: Instant) {
        let snapshot = self.system.read();
        self.add(now, snapshot);
        let cpu = self.now.iter().find(|p| p.metric == catalog::CPU);
        self.system.was(cpu.map_or(0.0, |p| p.value));
    }

    /// One in between. A share of a moment says little, so not right after
    /// the last.
    pub fn take_extra(&mut self, now: Instant) {
        let last = self.last.as_ref();
        if last.is_none_or(|(at, _)| now.duration_since(*at) >= EXTRA) {
            self.system.hurry();
            self.take(now);
        }
    }

    fn add(&mut self, now: Instant, snapshot: Snapshot) {
        self.since.get_or_insert(now);
        self.now.clone_from(&snapshot.levels);
        if let Some((at, last)) = &self.last {
            let seconds = now.duration_since(*at).as_secs_f64();
            rates(last, &snapshot, seconds, &mut self.now);
            for p in self.now.iter().filter(|p| p.metric.graph) {
                let sum = self
                    .minute
                    .entry((p.metric.name, p.instance.clone()))
                    .or_default();
                sum.sum += p.value * seconds;
                sum.seconds += seconds;
                if p.metric.highest.is_some() {
                    sum.highest = Some(sum.highest.map_or(p.value, |h| h.max(p.value)));
                }
            }
        }
        self.last = Some((now, snapshot));
    }

    /// How things are now.
    pub fn values(&self) -> Vec<Value> {
        let value = |p: &Point| Value {
            metric: p.metric.name.to_owned(),
            instance: p.instance.clone(),
            is: Is::Number(short(p.value)),
        };
        let words = self.last.iter().flat_map(|(_, s)| &s.words).map(|w| Value {
            metric: w.metric.name.to_owned(),
            instance: w.instance.clone(),
            is: Is::Text(w.text.clone()),
        });
        self.now.iter().map(value).chain(words).collect()
    }

    /// The averages, when a minute is over; then it starts again.
    pub fn minute(&mut self, now: Instant) -> Vec<Average> {
        if self.since.is_none_or(|since| now.duration_since(since) < MINUTE) {
            return Vec::new();
        }
        self.since = Some(now);
        std::mem::take(&mut self.minute)
            .into_iter()
            .filter(|(_, sum)| sum.seconds > 0.0)
            .map(|((metric, instance), sum)| Average {
                metric: metric.to_owned(),
                instance,
                average: short(sum.sum / sum.seconds),
                highest: sum.highest.map(short),
            })
            .collect()
    }
}

/// Three digits after the point: more is noise, and takes room in each report.
fn short(value: f64) -> f64 {
    (value * 1000.0).round() / 1000.0
}

/// What counters say between two moments.
fn rates(from: &Snapshot, to: &Snapshot, seconds: f64, out: &mut Vec<Point>) {
    if let (Some(a), Some(b)) = (from.cpu, to.cpu) {
        cpu(a, b, out);
    }
    for (core, b) in &to.cores {
        let a = from.cores.get(core).copied();
        if let Some(percent) = a.and_then(|a| busy(a, *b)) {
            out.push(Point::of(catalog::CPU_CORE, core, percent));
        }
    }
    if seconds <= 0.0 {
        return;
    }
    for (name, b) in &to.disks {
        if let Some(a) = from.disks.get(name) {
            disk(name, *a, *b, seconds, out);
        }
    }
    // Of all cores together, as the host's own CPU.
    let cores = float(to.cores.len().max(1) as u64);
    for (name, b) in &to.containers {
        let used = from.containers.get(name).and_then(|a| up(*a, *b));
        let percent = used.map(|micros| (micros / 10_000.0 / seconds / cores).min(100.0));
        out.extend(percent.map(|p| Point::of(catalog::CONTAINER_CPU, name, p)));
    }
    for (name, b) in &to.cards {
        if let Some(a) = from.cards.get(name) {
            card(name, *a, *b, seconds, out);
        }
    }
}

#[allow(clippy::cast_precision_loss, reason = "a few seconds of a counter")]
fn float(n: u64) -> f64 {
    n as f64
}

/// How much a counter went up. `None` when it started again.
fn up(from: u64, to: u64) -> Option<f64> {
    to.checked_sub(from).map(float)
}

fn share(part: u64, total: u64) -> f64 {
    100.0 * float(part.min(total)) / float(total)
}

fn cpu(from: Times, to: Times, out: &mut Vec<Point>) {
    let Some(total) = to.total.checked_sub(from.total).filter(|t| *t > 0) else {
        return;
    };
    out.extend(busy(from, to).map(|percent| Point::new(catalog::CPU, percent)));
    for (metric, a, b) in [
        (catalog::CPU_IOWAIT, from.iowait, to.iowait),
        (catalog::CPU_STEAL, from.steal, to.steal),
    ] {
        if let (Some(a), Some(b)) = (a, b) {
            out.push(Point::new(metric, share(b.saturating_sub(a), total)));
        }
    }
}

/// Percent in use between two moments.
fn busy(from: Times, to: Times) -> Option<f64> {
    let total = to.total.checked_sub(from.total).filter(|t| *t > 0)?;
    // The kernel may count idle time a little back.
    let idle = to.idle.saturating_sub(from.idle).min(total);
    Some(share(total - idle, total))
}

fn disk(name: &str, from: Disk, to: Disk, seconds: f64, out: &mut Vec<Point>) {
    let mut add = |metric, value: Option<f64>| {
        out.extend(value.map(|v| Point::of(metric, name, v)));
    };
    add(
        catalog::DISK_READ,
        up(from.read_bytes, to.read_bytes).map(|b| b / seconds),
    );
    add(
        catalog::DISK_WRITE,
        up(from.written_bytes, to.written_bytes).map(|b| b / seconds),
    );
    let busy = up(from.busy_ms, to.busy_ms).map(|ms| (ms / seconds / 10.0).min(100.0));
    add(catalog::DISK_BUSY, busy);
    // Without a read or write there is nothing to say.
    let done = up(from.done, to.done).filter(|n| *n > 0.0);
    let took = up(from.took_ms, to.took_ms);
    add(catalog::DISK_DELAY, done.zip(took).map(|(n, ms)| ms / n));
}

fn card(name: &str, from: Card, to: Card, seconds: f64, out: &mut Vec<Point>) {
    for (metric, a, b, times) in [
        (catalog::NETWORK_IN, from.in_bytes, to.in_bytes, 8.0),
        (catalog::NETWORK_OUT, from.out_bytes, to.out_bytes, 8.0),
        (catalog::NETWORK_ERRORS, from.errors, to.errors, 1.0),
        (catalog::NETWORK_DROPPED, from.dropped, to.dropped, 1.0),
    ] {
        if let Some(more) = up(a, b) {
            out.push(Point::of(metric, name, more * times / seconds));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn times(idle: u64, total: u64) -> Times {
        Times {
            idle,
            total,
            ..Times::default()
        }
    }

    fn with_cpu(times: Times) -> Snapshot {
        Snapshot {
            cpu: Some(times),
            ..Snapshot::default()
        }
    }

    fn value(points: &[Point], metric: Metric) -> Option<f64> {
        points.iter().find(|p| p.metric == metric).map(|p| p.value)
    }

    const TEN: Duration = Duration::from_secs(10);

    #[test]
    fn a_minute_has_an_average_and_a_highest() {
        let start = Instant::now();
        let mut s = Sampler::default();
        // The first one only says where to count from.
        s.add(start, with_cpu(times(100, 1_000)));
        assert!(s.values().is_empty());
        s.add(start + TEN, with_cpu(times(190, 1_100)));
        s.add(start + 2 * TEN, with_cpu(times(240, 1_200)));
        assert_eq!(s.values()[0].is, Is::Number(50.0));

        assert!(s.minute(start + Duration::from_secs(59)).is_empty());
        let over = s.minute(start + MINUTE);
        assert_eq!((over[0].average, over[0].highest), (30.0, Some(50.0)));
        // And from the start again.
        assert!(s.minute(start + MINUTE + MINUTE).is_empty());
    }

    #[test]
    fn a_long_sample_counts_for_more_than_a_short_one() {
        let start = Instant::now();
        let level = |percent| Snapshot {
            levels: vec![
                Point::new(catalog::MEMORY, percent),
                Point::new(catalog::UPTIME, 7.0),
            ],
            ..Snapshot::default()
        };
        let mut s = Sampler::default();
        s.add(start, level(0.0));
        s.add(start + 3 * TEN, level(10.0));
        s.add(start + 4 * TEN, level(50.0));
        // Each value now, but only what the graphs keep in a minute.
        assert_eq!(s.values().len(), 2);
        let over = s.minute(start + MINUTE);
        assert_eq!(over.len(), 1);
        assert_eq!((over[0].average, over[0].highest), (20.0, None));
    }

    #[test]
    fn a_container_has_its_share_of_the_whole_server() {
        let snapshot = |micros| Snapshot {
            cores: (0..4).map(|n| (n.to_string(), times(0, 0))).collect(),
            containers: BTreeMap::from([("web".to_owned(), micros)]),
            ..Snapshot::default()
        };
        let mut out = Vec::new();
        // One of four cores for 10 seconds.
        rates(&snapshot(5), &snapshot(10_000_005), 10.0, &mut out);
        assert_eq!(value(&out, catalog::CONTAINER_CPU), Some(25.0));
        // It started again.
        let mut out = Vec::new();
        rates(&snapshot(500), &snapshot(5), 10.0, &mut out);
        assert_eq!(value(&out, catalog::CONTAINER_CPU), None);
    }

    #[test]
    fn odd_counters_do_no_harm() {
        assert_eq!(busy(times(5, 10), times(5, 10)), None);
        assert_eq!(busy(times(5, 10), times(1, 4)), None);
        assert_eq!(busy(times(50, 100), times(40, 110)), Some(100.0));
        assert_eq!(busy(times(0, 100), times(500, 110)), Some(0.0));
    }

    #[test]
    fn waiting_and_stolen_time_are_shares_of_all() {
        let at = |iowait, steal, total| Times {
            idle: 0,
            iowait: Some(iowait),
            steal: Some(steal),
            total,
        };
        let mut out = Vec::new();
        cpu(at(10, 10, 1_000), at(30, 15, 1_100), &mut out);
        assert_eq!(value(&out, catalog::CPU_IOWAIT), Some(20.0));
        assert_eq!(value(&out, catalog::CPU_STEAL), Some(5.0));
    }

    #[test]
    fn disks_and_cards_become_speeds() {
        let snapshot = |n: u64| Snapshot {
            disks: BTreeMap::from([(
                "sda".to_owned(),
                Disk {
                    read_bytes: n * 1_000,
                    written_bytes: 0,
                    done: n / 10,
                    took_ms: n / 2,
                    busy_ms: n * 5,
                },
            )]),
            cards: BTreeMap::from([(
                "eth0".to_owned(),
                Card {
                    in_bytes: n * 100,
                    out_bytes: 0,
                    errors: n / 100,
                    dropped: 0,
                },
            )]),
            ..Snapshot::default()
        };
        let mut out = Vec::new();
        rates(&snapshot(1_000), &snapshot(2_000), 10.0, &mut out);
        for (metric, expected) in [
            (catalog::DISK_READ, 100_000.0),
            (catalog::DISK_WRITE, 0.0),
            (catalog::DISK_BUSY, 50.0),
            (catalog::DISK_DELAY, 5.0),
            (catalog::NETWORK_IN, 80_000.0),
            (catalog::NETWORK_ERRORS, 1.0),
        ] {
            assert_eq!(value(&out, metric), Some(expected), "{}", metric.name);
        }
        // Started again: nothing, instead of a mountain in the graph.
        out.clear();
        rates(&snapshot(2_000), &snapshot(1_000), 10.0, &mut out);
        rates(&Snapshot::default(), &snapshot(1_000), 10.0, &mut out);
        rates(&snapshot(1_000), &snapshot(2_000), 0.0, &mut out);
        assert!(out.iter().all(|p| p.value == 0.0), "{out:?}");
        out.clear();
        // And an idle disk has no delay.
        rates(&snapshot(1_000), &snapshot(1_000), 10.0, &mut out);
        assert_eq!(value(&out, catalog::DISK_DELAY), None);
        assert_eq!(value(&out, catalog::DISK_BUSY), Some(0.0));
    }

    #[test]
    fn this_system_can_be_read() {
        let mut s = Sampler::default();
        let now = Instant::now();
        s.take(now);
        std::thread::sleep(Duration::from_millis(100));
        s.take(now + Duration::from_millis(100));
        assert!(value(&s.now, catalog::CPU).is_some_and(|v| (0.0..=100.0).contains(&v)));
    }
}
