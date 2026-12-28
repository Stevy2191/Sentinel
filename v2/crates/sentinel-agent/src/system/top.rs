//! The programs that use the most, while the processor or the memory is nearly
//! used up: the answer to "why". Only names go out, never command lines, which
//! may have passwords in them.

use std::collections::{BTreeMap, HashMap};

use sentinel_core::agent::catalog::{TOP_CPU, TOP_MEMORY};

use super::{Word, float, percent};

const NAMED: usize = 5;
/// Less than this percentage explains nothing.
const LEAST: f64 = 1.0;
const LONGEST: usize = 60;

/// A program's number, and when it started: numbers are used again.
pub type Id = (u32, u64);

/// A program that runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Program {
    pub id: Id,
    pub name: String,
    /// `container shop-db`, when it runs in one.
    pub container: Option<String>,
    /// Processor time since it started, in the unit of [`super::Times`].
    pub cpu: u64,
    /// Bytes that are its own.
    pub memory: u64,
}

/// What each had used the last time, and the whole system.
#[derive(Debug, Default)]
pub struct Top {
    last: Option<(u64, HashMap<Id, u64>)>,
}

impl Top {
    /// Nothing is high: what was seen is too old to compare with later.
    pub fn rest(&mut self) {
        self.last = None;
    }

    /// `total` is the processor time of the whole system, and `memory` how much
    /// it has. The first look only says where to count from.
    pub fn words(&mut self, programs: &[Program], total: u64, memory: u64) -> Vec<Word> {
        let mut words = Vec::new();
        if let Some((before, then)) = &self.last {
            let spent = |p: &Program| p.cpu.saturating_sub(then.get(&p.id).copied().unwrap_or(0));
            let text = most(programs, spent, total.saturating_sub(*before));
            words.extend(text.map(|t| Word::of(TOP_CPU, "", &t)));
        }
        let text = most(programs, |p| p.memory, memory);
        words.extend(text.map(|t| Word::of(TOP_MEMORY, "", &t)));
        self.last = Some((total, programs.iter().map(|p| (p.id, p.cpu)).collect()));
        words
    }
}

/// `ffmpeg 61 %, postgres (container shop-db) 12 %`. Those with one name count
/// together.
fn most(programs: &[Program], of: impl Fn(&Program) -> u64, all: u64) -> Option<String> {
    if all == 0 {
        return None;
    }
    let mut sums: BTreeMap<(&str, Option<&str>), u64> = BTreeMap::new();
    for p in programs {
        let sum = sums.entry((&p.name, p.container.as_deref())).or_default();
        *sum = sum.saturating_add(of(p));
    }
    let mut sums: Vec<_> = sums
        .into_iter()
        .filter(|(_, n)| percent(*n, all) >= LEAST)
        .collect();
    sums.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    let named: Vec<String> = sums
        .iter()
        .take(NAMED)
        .map(|((name, container), n)| {
            let within = container.map(|c| format!(" ({})", clean(c)));
            format!(
                "{}{} {:.0} %",
                clean(name),
                within.unwrap_or_default(),
                (100.0 * float(*n) / float(all)).min(100.0)
            )
        })
        .collect();
    (!named.is_empty()).then(|| named.join(", "))
}

/// A program chooses its own name, and could put anything in it.
pub(super) fn clean(name: &str) -> String {
    let plain = |c: char| if c.is_control() || c == ',' { '?' } else { c };
    name.chars().take(LONGEST).map(plain).collect()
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

    #[test]
    fn it_names_what_was_used_since_the_last_look() {
        let mut top = Top::default();
        // Much processor time from before says nothing about now.
        let first = [program(1, "old", 9_000, 0), program(2, "web", 100, 600)];
        let words = top.words(&first, 10_000, 1_000);
        assert_eq!(words, [Word::of(TOP_MEMORY, "", "web 60 %")]);

        let second = [
            program(1, "old", 9_001, 0),
            program(2, "web", 150, 300),
            program(3, "web", 100, 300),
            program(4, "a\nb,c", 600, 0),
        ];
        let words = top.words(&second, 11_000, 1_000);
        assert_eq!(words[0], Word::of(TOP_CPU, "", "a?b?c 60 %, web 15 %"));
        assert_eq!(words[1], Word::of(TOP_MEMORY, "", "web 60 %"));

        top.rest();
        assert_eq!(top.words(&second, 12_000, 1_000).len(), 1, "it starts over");
    }

    #[test]
    fn it_names_five() {
        let many: Vec<Program> = (1..9).map(|n| program(n, &format!("p{n}"), 0, 10)).collect();
        let words = Top::default().words(&many, 1, 100);
        assert_eq!(words[0].text.split(", ").count(), 5);
        assert!(Top::default().words(&many, 1, 0).is_empty());
    }
}
