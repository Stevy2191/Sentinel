//! How a Windows system is, from the calls of `sentinel-winapi`. Nothing here
//! needs an administrator.

use std::collections::BTreeMap;
use std::io;
use std::time::Instant;

use sentinel_core::agent::catalog;
use sentinel_winapi::{CpuTimes, DiskCounters, NetworkCard, Volume};

use super::top::Program;
use super::{Card, Disk, Snapshot, System, Times, float, percent};
use crate::sample::Point;

const MAX_VOLUMES: usize = 64;
const MAX_CARDS: usize = 32;

pub fn read(system: &mut System, out: &mut Snapshot) {
    out.cpu = system
        .try_read("the CPU's use", sentinel_winapi::cpu_times())
        .map(times);
    let cores = system.try_read("the cores", sentinel_winapi::core_times());
    let cores = cores.unwrap_or_default().into_iter().enumerate();
    out.cores = cores.map(|(n, core)| (n.to_string(), times(core))).collect();

    let seconds = sentinel_winapi::uptime_ms() / 1000;
    out.levels.push(Point::new(catalog::UPTIME, float(seconds)));
    let mut add = |points: Option<Vec<Point>>| out.levels.extend(points.into_iter().flatten());
    add(system.try_read("the memory", memory()));
    add(system.try_read("the page file", page_file()));
    add(system.try_read("the volumes", sentinel_winapi::volumes().map(volumes)));
    let processes = sentinel_winapi::processes().map(|n| vec![Point::new(catalog::PROCESSES, f64::from(n))]);
    add(system.try_read("the processes", processes));

    let services = system.services.read(Instant::now());
    out.words = system.try_read("the services", services).unwrap_or_default();

    let ports = system.ports.read(Instant::now(), |_| None);
    out.words
        .extend(system.try_read("the open ports", ports).unwrap_or_default());

    system.programs(out, |_| all_programs());

    let (words, points) = system.packages.read(Instant::now());
    out.words.extend(words);
    out.levels.extend(points);

    out.disks = sentinel_winapi::disks()
        .into_iter()
        .map(|(number, counters)| (number.to_string(), disk(counters)))
        .collect();
    let all = system.try_read("the network cards", sentinel_winapi::network_cards());
    out.cards = cards(all.unwrap_or_default());
}

pub(super) fn all_programs() -> io::Result<Vec<Program>> {
    Ok(sentinel_winapi::programs()?.into_iter().map(program).collect())
}

fn program(p: sentinel_winapi::Program) -> Program {
    Program {
        id: (p.pid, p.started),
        name: p.name,
        container: None,
        cpu: p.cpu,
        memory: p.memory,
    }
}

/// Windows does not say what waited for a disk, nor what the hypervisor kept.
fn times(cpu: CpuTimes) -> Times {
    Times {
        idle: cpu.idle,
        total: cpu.total,
        iowait: None,
        steal: None,
    }
}

fn memory() -> io::Result<Vec<Point>> {
    let memory = sentinel_winapi::memory()?;
    if memory.total == 0 {
        return Err(io::Error::other("none at all"));
    }
    let used = memory.total.saturating_sub(memory.available);
    Ok(vec![
        Point::new(catalog::MEMORY, percent(used, memory.total)),
        Point::new(catalog::MEMORY_USED, float(used)),
        Point::new(catalog::MEMORY_TOTAL, float(memory.total)),
    ])
}

/// What Linux calls swap.
fn page_file() -> io::Result<Vec<Point>> {
    let (total, used) = sentinel_winapi::page_files()?;
    let point = || Point::new(catalog::SWAP, percent(used, total));
    Ok((total > 0).then(point).into_iter().collect())
}

/// `C:`, or the folder where it is mounted.
fn volumes(mut all: Vec<Volume>) -> Vec<Point> {
    all.retain(|v| v.total > 0);
    all.sort_unstable_by(|a, b| a.path.cmp(&b.path));
    all.truncate(MAX_VOLUMES);
    let points = |v: &Volume| {
        let place = v.path.trim_end_matches('\\');
        let used = v.total.saturating_sub(v.free);
        [
            Point::of(catalog::STORAGE, place, percent(used, v.total)),
            Point::of(catalog::STORAGE_USED, place, float(used)),
            Point::of(catalog::STORAGE_TOTAL, place, float(v.total)),
        ]
    };
    all.iter().flat_map(points).collect()
}

fn disk(c: DiskCounters) -> Disk {
    let plain = |n: i64| u64::try_from(n).unwrap_or(0);
    // Steps of 100 nanoseconds.
    let ms = |n: i64| plain(n) / 10_000;
    Disk {
        read_bytes: plain(c.read_bytes),
        written_bytes: plain(c.written_bytes),
        done: u64::from(c.reads) + u64::from(c.writes),
        took_ms: ms(c.read_time.saturating_add(c.write_time)),
        busy_ms: ms(c.at.saturating_sub(c.idle_time)),
    }
}

/// Those that are hardware, or that a hypervisor shows as such. A container
/// has none, so there it is what the container has.
fn cards(all: Vec<NetworkCard>) -> BTreeMap<String, Card> {
    let any = all.iter().any(|c| c.hardware);
    all.into_iter()
        .filter(|c| c.hardware || !any)
        .take(MAX_CARDS)
        .map(|c| {
            let card = Card {
                in_bytes: c.in_bytes,
                out_bytes: c.out_bytes,
                errors: c.errors,
                dropped: c.dropped,
            };
            (c.name, card)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Asks the Windows that the test runs on.
    #[test]
    fn this_windows_says_how_it_is() {
        let mut system = System::default();
        system.was(100.0);
        // On a machine that has just started no program may have the one percent
        // that is worth naming, so this one takes it.
        let much = std::hint::black_box(vec![1_u8; 400 << 20]);
        let now = system.read();
        drop(much);
        assert!(system.failing.is_empty(), "{:?}", system.failing);
        let of = |metric: catalog::Metric, place: &str| {
            let found = now
                .levels
                .iter()
                .find(|p| p.metric == metric && p.instance == place);
            found.map(|p| p.value)
        };
        let share = |value: Option<f64>| value.is_some_and(|v| v > 0.0 && v < 100.0);
        assert!(share(of(catalog::MEMORY, "")), "{:?}", now.levels);
        assert!(share(of(catalog::STORAGE, "C:")), "{:?}", now.levels);
        assert!(of(catalog::STORAGE_TOTAL, "C:") > Some(1e9), "{:?}", now.levels);
        assert!(of(catalog::PROCESSES, "") > Some(5.0), "{:?}", now.levels);
        assert!(of(catalog::UPTIME, "") > Some(1.0), "{:?}", now.levels);
        assert!(now.cpu.is_some_and(|c| c.total > c.idle));
        assert!(now.cores.contains_key("0"), "{:?}", now.cores);
        assert!(
            now.disks.values().any(|d| d.done > 0 && d.busy_ms > 0),
            "{:?}",
            now.disks
        );
        assert!(
            now.words
                .iter()
                .any(|w| w.metric == catalog::SERVICE_STATE && w.text == "running"),
            "{:?}",
            now.words
        );
        let top = |m| now.words.iter().find(|w| w.metric == m).map(|w| w.text.as_str());
        assert!(
            top(catalog::TOP_MEMORY).is_some_and(|t| t.contains(" %")),
            "{:?}",
            now.words
        );
        assert_eq!(top(catalog::TOP_CPU), None);
        let busy = Instant::now();
        while busy.elapsed().as_millis() < 300 {}
        let next = system.read();
        let cpu = next.words.iter().find(|w| w.metric == catalog::TOP_CPU);
        assert!(cpu.is_some_and(|w| w.text.contains(" %")), "{:?}", next.words);
        assert!(now.cards.values().any(|c| c.in_bytes > 0), "{:?}", now.cards);
    }

    #[test]
    fn a_disk_counts_in_milliseconds() {
        let asked = DiskCounters {
            read_bytes: 1000,
            written_bytes: 500,
            read_time: 30_000,
            write_time: 20_000,
            idle_time: 900_000,
            at: 1_000_000,
            reads: 3,
            writes: 2,
        };
        let expected = Disk {
            read_bytes: 1000,
            written_bytes: 500,
            done: 5,
            took_ms: 5,
            busy_ms: 10,
        };
        assert_eq!(disk(asked), expected);
    }

    #[test]
    fn what_software_made_counts_only_alone() {
        let card = |name: &str, hardware| NetworkCard {
            name: name.to_owned(),
            hardware,
            in_bytes: 1,
            out_bytes: 1,
            errors: 0,
            dropped: 0,
        };
        let names = |all| cards(all).into_keys().collect::<Vec<_>>();
        assert_eq!(
            names(vec![card("vEthernet", false), card("Ethernet", true)]),
            ["Ethernet"]
        );
        assert_eq!(names(vec![card("vEthernet", false)]), ["vEthernet"]);
    }
}
