//! The programs that somebody wants checked: how many run, and what they use
//! together.

use std::collections::{BTreeMap, HashMap};

use sentinel_core::agent::catalog::{PROGRAM_COUNT, PROGRAM_CPU, PROGRAM_MEMORY};
use sentinel_core::agent::programs::{MAX_LISTED, MAX_WATCHED, Running, check_name};

use super::top::{Id, Program, clean};
use super::{float, percent};
use crate::sample::Point;
use crate::watched::fits;

/// Linux keeps this many bytes of a program's name.
const KEPT: usize = 15;

#[derive(Debug, Default)]
pub struct Watch {
    names: Vec<String>,
    /// Processor time of the whole system, and of each program.
    last: Option<(u64, HashMap<Id, u64>)>,
}

impl Watch {
    pub fn set(&mut self, names: &[String]) {
        // What the server asks for is checked here too.
        let good = names.iter().filter(|n| check_name(n).is_ok());
        self.names = good.take(MAX_WATCHED).cloned().collect();
        if self.names.is_empty() {
            self.last = None;
        }
    }

    pub fn is_empty(&self) -> bool {
        self.names.is_empty()
    }

    /// `total` is the processor time of the whole system. The first look only
    /// says where to count that from.
    pub fn points(&mut self, programs: &[Program], total: u64) -> Vec<Point> {
        // Not even itself: the system does not show them, so nothing is known.
        if programs.is_empty() || self.names.is_empty() {
            return Vec::new();
        }
        let mut points = Vec::new();
        for name in &self.names {
            let (mut count, mut memory, mut spent) = (0_u64, 0_u64, 0_u64);
            for p in programs.iter().filter(|p| is(name, &p.name)) {
                count += 1;
                memory = memory.saturating_add(p.memory);
                if let Some((_, then)) = &self.last {
                    let before = then.get(&p.id).copied().unwrap_or(0);
                    spent = spent.saturating_add(p.cpu.saturating_sub(before));
                }
            }
            points.push(Point::of(PROGRAM_COUNT, name, float(count)));
            points.push(Point::of(PROGRAM_MEMORY, name, float(memory)));
            if let Some((before, _)) = &self.last
                && let all @ 1.. = total.saturating_sub(*before)
            {
                points.push(Point::of(PROGRAM_CPU, name, percent(spent, all).min(100.0)));
            }
        }
        self.last = Some((total, programs.iter().map(|p| (p.id, p.cpu)).collect()));
        points
    }
}

/// Whether a program has the name that somebody typed.
fn is(wanted: &str, name: &str) -> bool {
    fits(wanted, name)
        || if cfg!(windows) {
            // `sqlservr` is `sqlservr.exe`.
            fits(&format!("{wanted}.exe"), name)
        } else {
            name.len() == KEPT && wanted.len() > KEPT && wanted.starts_with(name)
        }
}

/// What runs now, those with the most memory first.
pub fn running(programs: &[Program]) -> Vec<Running> {
    let mut all: BTreeMap<&str, (u64, u64)> = BTreeMap::new();
    for p in programs {
        let (count, memory) = all.entry(&p.name).or_default();
        *count += 1;
        *memory = memory.saturating_add(p.memory);
    }
    let mut all: Vec<Running> = all
        .into_iter()
        .map(|(name, (count, memory))| Running {
            name: clean(name),
            count,
            memory,
        })
        .collect();
    all.sort_by_key(|r| std::cmp::Reverse(r.memory));
    all.truncate(MAX_LISTED);
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    fn program(pid: u32, name: &str, cpu: u64, memory: u64) -> Program {
        Program {
            id: (pid, 7),
            name: name.to_owned(),
            container: None,
            cpu,
            memory,
        }
    }

    fn watch(names: &[&str]) -> Watch {
        let mut watch = Watch::default();
        watch.set(&names.iter().map(|n| (*n).to_owned()).collect::<Vec<_>>());
        watch
    }

    #[test]
    fn those_with_a_name_count_together() {
        let mut watch = watch(&["web*", "gone", "*"]);
        let first = [
            program(1, "web", 100, 10),
            program(2, "web-2", 0, 5),
            program(3, "db", 900, 9),
        ];
        let points = watch.points(&first, 1_000);
        assert_eq!(
            points,
            [
                Point::of(PROGRAM_COUNT, "web*", 2.0),
                Point::of(PROGRAM_MEMORY, "web*", 15.0),
                Point::of(PROGRAM_COUNT, "gone", 0.0),
                Point::of(PROGRAM_MEMORY, "gone", 0.0),
            ]
        );
        let then = [
            program(1, "web", 150, 10),
            program(4, "web", 50, 0),
            program(3, "db", 999, 9),
        ];
        let points = watch.points(&then, 1_400);
        assert!(
            points.contains(&Point::of(PROGRAM_CPU, "web*", 25.0)),
            "{points:?}"
        );
        assert!(points.contains(&Point::of(PROGRAM_CPU, "gone", 0.0)));
        assert!(watch.points(&[], 1_500).is_empty(), "nothing is known");
        watch.set(&[]);
        assert!(watch.is_empty() && watch.last.is_none());
    }

    #[cfg(unix)]
    #[test]
    fn a_long_name_is_found_by_what_linux_keeps() {
        assert!(is("systemd-timesyncd", "systemd-timesyn"));
        assert!(is("systemd-timesyn", "systemd-timesyn"));
        assert!(!is("systemd-timesyncd", "systemd-time"));
        assert!(!is("nginx", "nginx-debug"));
    }

    #[test]
    fn what_runs_is_listed_by_memory() {
        let all = [
            program(1, "a", 0, 1),
            program(2, "b", 0, 5),
            program(3, "a", 0, 1),
        ];
        let names: Vec<_> = running(&all)
            .into_iter()
            .map(|r| (r.name, r.count, r.memory))
            .collect();
        assert_eq!(names, [("b".to_owned(), 1, 5), ("a".to_owned(), 2, 2)]);
    }
}
