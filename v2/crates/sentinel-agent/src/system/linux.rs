//! How a Linux system is, from `/proc` and `/sys`. Nothing here needs root.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::Path;
use std::time::Instant;

use sentinel_core::agent::catalog;

use super::docker::Docker;
use super::top::Program;
use super::{Card, Snapshot, System, Times, disks, float, percent, raid};
use crate::sample::Point;

/// More than this many is a mistake somewhere, or nothing for a person.
const MAX_CORES: usize = 256;
const MAX_CARDS: usize = 32;

/// Cards that a virtual machine, a container or a firewall made on this host.
/// They only count where the kernel shows no hardware at all.
const MADE_HERE: [&str; 14] = [
    "lo", "br-", "cali", "cni", "docker", "dummy", "flannel", "fwbr", "fwln", "fwpr", "ifb", "tap", "veth",
    "virbr",
];

pub fn read(system: &mut System, out: &mut Snapshot) {
    if let Some((all, cores)) = system.try_read("the CPU's use", from("/proc/stat", cpu)) {
        (out.cpu, out.cores) = (Some(all), cores);
    }
    let mut add = |points: Option<Vec<Point>>| out.levels.extend(points.into_iter().flatten());
    add(system.try_read("the load", from("/proc/loadavg", load)));
    add(system.try_read("the memory", from("/proc/meminfo", memory)));
    add(system.try_read("the uptime", from("/proc/uptime", uptime)));
    add(system.try_read("the file systems", disks::file_systems()));
    add(system.try_read("the processes", processes(Path::new("/proc"))));
    add(system.try_read("who is signed in", signed_in(Path::new("/run/systemd/sessions"))));

    let services = system.services.read(Instant::now());
    out.words = system.try_read("the services", services).unwrap_or_default();

    let (words, points) = system.packages.read(Instant::now());
    out.words.extend(words);
    out.levels.extend(points);
    let (words, points) = system.disk_health.read(Instant::now());
    out.words.extend(words);
    out.levels.extend(points);
    let jobs = system.jobs.read(Instant::now());
    let (words, points) = system.try_read("the scheduled jobs", jobs).unwrap_or_default();
    out.words.extend(words);
    out.levels.extend(points);

    let containers = system.docker.read(Instant::now());
    let containers = system.try_read("Docker", containers).unwrap_or_default();
    out.words.extend(containers.words);
    out.levels.extend(containers.levels);
    out.containers = containers.cpu;

    out.words
        .extend(system.try_read("RAID", raid::read()).unwrap_or_default());

    let docker = &system.docker;
    let ports = system
        .ports
        .read(Instant::now(), |id| docker.name(id).map(str::to_owned));
    out.words
        .extend(system.try_read("the open ports", ports).unwrap_or_default());

    system.programs(out, all_programs);

    let disks = system.try_read("the disks", disks::counters());
    out.disks = disks.unwrap_or_default();
    let net = Path::new("/sys/class/net");
    let cards = from("/proc/net/dev", |text| Some(cards(text, net)));
    out.cards = system.try_read("the network cards", cards).unwrap_or_default();
}

/// Reads a file and makes something of it.
pub(super) fn from<T>(path: &str, parse: impl Fn(&str) -> Option<T>) -> io::Result<T> {
    let text = fs::read_to_string(path)?;
    parse(&text).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, format!("odd {path}")))
}

/// All cores together, then each.
fn cpu(stat: &str) -> Option<(Times, BTreeMap<String, Times>)> {
    let mut lines = stat.lines().map_while(|l| l.strip_prefix("cpu"));
    let all = times(lines.next()?.strip_prefix(' ')?)?;
    let cores = lines
        .filter_map(|line| {
            let (core, rest) = line.split_once(' ')?;
            Some((core.to_owned(), times(rest)?))
        })
        .take(MAX_CORES)
        .collect();
    Some((all, cores))
}

/// User, nice, system, idle, waiting for the disk, interrupts (two), stolen by
/// the hypervisor. Guests come after and are in `user` too.
fn times(fields: &str) -> Option<Times> {
    let mut fields = fields.split_whitespace();
    let mut times = [0u64; 8];
    for time in &mut times {
        *time = fields.next()?.parse().ok()?;
    }
    Some(Times {
        idle: times[3].checked_add(times[4])?,
        iowait: Some(times[4]),
        steal: Some(times[7]),
        total: times.iter().try_fold(0u64, |sum, t| sum.checked_add(*t))?,
    })
}

fn load(text: &str) -> Option<Vec<Point>> {
    let mut fields = text.split_whitespace();
    [catalog::LOAD_1, catalog::LOAD_5, catalog::LOAD_15]
        .into_iter()
        .map(|metric| Some(Point::new(metric, fields.next()?.parse().ok()?)))
        .collect()
}

fn memory(text: &str) -> Option<Vec<Point>> {
    let bytes = |name: &str| -> Option<u64> {
        let line = text.lines().find_map(|l| l.strip_prefix(name))?;
        let kib: u64 = line.trim().strip_suffix("kB")?.trim().parse().ok()?;
        kib.checked_mul(1024)
    };
    let total = bytes("MemTotal:").filter(|t| *t > 0)?;
    // What programs could still get: free, and what the kernel would give back.
    let used = total.saturating_sub(bytes("MemAvailable:")?);
    let mut points = vec![
        Point::new(catalog::MEMORY, percent(used, total)),
        Point::new(catalog::MEMORY_USED, float(used)),
        Point::new(catalog::MEMORY_TOTAL, float(total)),
    ];
    if let Some(swap) = bytes("SwapTotal:").filter(|t| *t > 0) {
        let used = swap.saturating_sub(bytes("SwapFree:")?);
        points.push(Point::new(catalog::SWAP, percent(used, swap)));
    }
    Some(points)
}

fn uptime(text: &str) -> Option<Vec<Point>> {
    let seconds: f64 = text.split_whitespace().next()?.parse().ok()?;
    Some(vec![Point::new(catalog::UPTIME, seconds.floor())])
}

/// How many there are. Nothing when this system hides those of others.
fn processes(proc: &Path) -> io::Result<Vec<Point>> {
    if !proc.join("1").exists() {
        return Ok(Vec::new());
    }
    let is_one = |name: &std::ffi::OsStr| name.as_encoded_bytes().iter().all(u8::is_ascii_digit);
    let count = fs::read_dir(proc)?
        .flatten()
        .filter(|e| is_one(&e.file_name()))
        .count();
    #[allow(clippy::cast_precision_loss, reason = "millions at most")]
    Ok(vec![Point::new(catalog::PROCESSES, count as f64)])
}

pub(super) fn all_programs(system: &System) -> io::Result<Vec<Program>> {
    programs(Path::new("/proc"), &system.docker)
}

/// All that run. One that ends meanwhile is left out.
fn programs(proc: &Path, docker: &Docker) -> io::Result<Vec<Program>> {
    if !proc.join("1").exists() {
        return Ok(Vec::new());
    }
    let mut all = Vec::new();
    for entry in fs::read_dir(proc)?.flatten() {
        let Some(pid) = entry.file_name().to_str().and_then(|n| n.parse().ok()) else {
            continue;
        };
        let read =
            |name: &str| fs::read(entry.path().join(name)).map(|b| String::from_utf8_lossy(&b).into_owned());
        let Some(mut program) = read("stat").ok().and_then(|text| program(pid, &text)) else {
            continue;
        };
        // What is shared with others would count more than once. A part of the
        // kernel has none.
        let own = |text: String| {
            let line = text.lines().find_map(|l| l.strip_prefix("RssAnon:"))?;
            let kib: u64 = line.trim().strip_suffix("kB")?.trim().parse().ok()?;
            kib.checked_mul(1024)
        };
        program.memory = read("status").ok().and_then(own).unwrap_or(0);
        if let Some(id) = read("cgroup").ok().as_deref().and_then(container) {
            let name = docker
                .name(id)
                .map_or_else(|| "a container".to_owned(), |n| format!("container {n}"));
            program.container = Some(name);
        }
        all.push(program);
    }
    Ok(all)
}

/// `42 (name) S` and numbers. The name may have brackets and spaces in it.
fn program(pid: u32, stat: &str) -> Option<Program> {
    let (before, after) = stat.rsplit_once(')')?;
    let (_, name) = before.split_once('(')?;
    let fields: Vec<&str> = after.split_whitespace().collect();
    let number = |n: usize| fields.get(n)?.parse::<u64>().ok();
    Some(Program {
        id: (pid, number(19)?),
        name: name.to_owned(),
        container: None,
        cpu: number(11)?.checked_add(number(12)?)?,
        memory: 0,
    })
}

/// The identity of the container of Docker that a control group belongs to.
pub(super) fn container(groups: &str) -> Option<&str> {
    groups.lines().find_map(|line| {
        let (_, rest) = line
            .split_once("docker-")
            .or_else(|| line.split_once("/docker/"))?;
        let id = rest.get(..64)?;
        id.bytes().all(|b| b.is_ascii_hexdigit()).then_some(id)
    })
}

/// How many people are signed in, by what systemd keeps of their sessions.
fn signed_in(sessions: &Path) -> io::Result<Vec<Point>> {
    let mut people = std::collections::BTreeSet::new();
    let entries = match fs::read_dir(sessions) {
        Ok(entries) => entries,
        // Without logind nobody counts them.
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    for entry in entries.flatten() {
        // Beside each session is a pipe, and opening that would wait.
        if !entry.file_type().is_ok_and(|t| t.is_file()) {
            continue;
        }
        // One that ended a moment ago is gone.
        let Ok(text) = fs::read_to_string(entry.path()) else {
            continue;
        };
        let field = |name: &str| text.lines().find_map(|l| l.strip_prefix(name));
        if field("CLASS=") == Some("user")
            && field("STATE=") != Some("closing")
            && let Some(uid) = field("UID=")
        {
            people.insert(uid.to_owned());
        }
    }
    #[allow(clippy::cast_precision_loss, reason = "a few people")]
    Ok(vec![Point::new(catalog::SIGNED_IN, people.len() as f64)])
}

/// The cards that are hardware, or that a hypervisor shows as such. In a
/// container there are none, so there it is what the container has.
fn cards(dev: &str, net: &Path) -> BTreeMap<String, Card> {
    let all: Vec<(&str, Card)> = dev.lines().filter_map(card).collect();
    let real = |name: &str| net.join(name).join("device").exists();
    let any = all.iter().any(|(name, _)| real(name));
    all.into_iter()
        .filter(|(name, _)| {
            if any {
                real(name)
            } else {
                !MADE_HERE.iter().any(|made| name.starts_with(made))
            }
        })
        .take(MAX_CARDS)
        .map(|(name, card)| (name.to_owned(), card))
        .collect()
}

/// `eth0: ` and 16 counters: eight in, then eight out, each beginning with
/// bytes, packets, errors, dropped.
fn card(line: &str) -> Option<(&str, Card)> {
    let (name, rest) = line.split_once(':')?;
    let n: Vec<u64> = rest
        .split_whitespace()
        .map(|f| f.parse().ok())
        .collect::<Option<_>>()?;
    let card = Card {
        in_bytes: *n.first()?,
        out_bytes: *n.get(8)?,
        errors: n[2].checked_add(*n.get(10)?)?,
        dropped: n[3].checked_add(*n.get(11)?)?,
    };
    Some((name.trim(), card))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn value(points: &[Point], metric: catalog::Metric) -> Option<f64> {
        points.iter().find(|p| p.metric == metric).map(|p| p.value)
    }

    #[test]
    fn the_cpu_and_its_cores() {
        let stat =
            "cpu  100 10 50 800 30 5 5 20 7 0\ncpu0 1 1 1 1 1 1 1 1 0 0\ncpu1 2 2 2 2 2 2 2 2\nintr 5 5\n";
        let (all, cores) = cpu(stat).unwrap_or_default();
        assert_eq!((all.idle, all.total), (830, 1_020));
        assert_eq!((all.iowait, all.steal), (Some(30), Some(20)));
        assert_eq!(cores.keys().map(String::as_str).collect::<Vec<_>>(), ["0", "1"]);
        assert_eq!(cores["1"].total, 16);
        assert_eq!(cpu("cpu  1 2 3"), None);
        assert_eq!(cpu(""), None);
    }

    #[test]
    fn memory_that_can_be_had_is_not_in_use() {
        let text = "MemTotal:  1000 kB\nMemFree:  100 kB\nMemAvailable:  600 kB\nSwapTotal:  200 kB\nSwapFree:  150 kB\n";
        let points = memory(text).unwrap_or_default();
        assert_eq!(value(&points, catalog::MEMORY), Some(40.0));
        assert_eq!(value(&points, catalog::MEMORY_TOTAL), Some(1_024_000.0));
        assert_eq!(value(&points, catalog::SWAP), Some(25.0));
        // Without swap there is nothing to say about it.
        let none = memory("MemTotal: 10 kB\nMemAvailable: 5 kB\nSwapTotal: 0 kB\nSwapFree: 0 kB\n");
        assert_eq!(value(&none.unwrap_or_default(), catalog::SWAP), None);
        assert_eq!(memory("MemTotal: 0 kB\nMemAvailable: 0 kB\n"), None);
    }

    #[test]
    fn load_and_uptime() {
        let points = load("0.50 1.25 2.00 3/456 7890\n").unwrap_or_default();
        assert_eq!(value(&points, catalog::LOAD_5), Some(1.25));
        assert_eq!(load("0.50 1.25"), None);
        assert_eq!(
            value(&uptime("86400.55 99.0\n").unwrap_or_default(), catalog::UPTIME),
            Some(86_400.0)
        );
    }

    #[test]
    fn people_are_counted_once() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        for (name, text) in [
            ("1", "UID=1000\nCLASS=user\nSTATE=active\n"),
            ("2", "UID=1000\nCLASS=user\nSTATE=online\n"),
            ("3", "UID=0\nCLASS=user\nSTATE=online\n"),
            ("4", "UID=1001\nCLASS=user\nSTATE=closing\n"),
            ("c1", "UID=112\nCLASS=greeter\nSTATE=online\n"),
        ] {
            fs::write(dir.path().join(name), text)?;
        }
        fs::create_dir(dir.path().join("5.ref"))?;
        assert_eq!(value(&signed_in(dir.path())?, catalog::SIGNED_IN), Some(2.0));
        assert_eq!(signed_in(&dir.path().join("none"))?, []);
        Ok(())
    }

    const DEV: &str = "Inter-|   Receive                                                |  Transmit
 face |bytes    packets errs drop fifo frame compressed multicast|bytes    packets errs drop fifo colls carrier compressed
    lo: 9 9 0 0 0 0 0 0 9 9 0 0 0 0 0 0
  eth0: 1000 10 1 2 0 0 0 0 2000 20 3 4 0 0 0 0
vethab: 5 5 0 0 0 0 0 0 5 5 0 0 0 0 0 0
";

    #[test]
    fn hardware_counts_and_what_containers_add_does_not() -> io::Result<()> {
        let net = tempfile::tempdir()?;
        let eth0 = Card {
            in_bytes: 1000,
            out_bytes: 2000,
            errors: 4,
            dropped: 6,
        };
        // In a container no card is hardware.
        assert_eq!(
            cards(DEV, net.path()),
            BTreeMap::from([("eth0".to_owned(), eth0)])
        );
        // With hardware, only that.
        fs::create_dir_all(net.path().join("vethab/device"))?;
        assert_eq!(cards(DEV, net.path()).into_keys().collect::<Vec<_>>(), ["vethab"]);
        Ok(())
    }

    #[test]
    fn this_system_can_be_read() {
        let mut system = System::default();
        let now = system.read();
        assert!(system.failing.is_empty(), "{:?}", system.failing);
        assert!(!now.cores.is_empty());
        for metric in [
            catalog::MEMORY,
            catalog::LOAD_1,
            catalog::UPTIME,
            catalog::PROCESSES,
        ] {
            assert!(
                value(&now.levels, metric).is_some_and(|v| v >= 0.0),
                "{}",
                metric.name
            );
        }
    }

    #[test]
    fn a_program_may_have_an_odd_name() {
        let stat = "42 (a (b) c) S 1 42 42 0 -1 4194560 100 0 0 0 250 50 0 0 20 0 1 0 777 1000 5";
        let p = program(42, stat).expect("a program");
        assert_eq!((p.id, p.name.as_str(), p.cpu), ((42, 777), "a (b) c", 300));
        assert_eq!(program(42, "42 (short) S 1"), None);
    }

    #[test]
    fn a_container_is_known_by_its_control_group() {
        let id = "ab".repeat(32);
        assert_eq!(
            container(&format!("0::/system.slice/docker-{id}.scope\n")),
            Some(id.as_str())
        );
        assert_eq!(container(&format!("12:cpu:/docker/{id}\n")), Some(id.as_str()));
        assert_eq!(container("0::/user.slice/docker-desktop.scope\n"), None);
    }

    #[test]
    fn this_system_says_what_runs() {
        let all = programs(Path::new("/proc"), &Docker::default()).expect("readable");
        let me = all
            .iter()
            .find(|p| p.id.0 == std::process::id())
            .expect("this test");
        assert!(me.memory > 100_000 && !me.name.is_empty(), "{me:?}");
    }
}
