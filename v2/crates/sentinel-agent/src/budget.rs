//! The agent keeps itself light: under 2 % of one core and 64 MB. When it
//! uses more it looks less often, and starts again when that is not enough.

use std::time::Duration;

/// Percent of one core.
const CPU: f64 = 2.0;
const MEMORY: u64 = 64 * 1024 * 1024;
/// So many times in a row before something is done, a minute each.
const PATIENCE: u8 = 5;
/// Looks at most this many times less often.
const SLOWEST: u32 = 6;

/// What to do now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Fine,
    Slower,
    Faster,
    /// Start again: something keeps memory that it should not.
    Restart,
}

#[derive(Debug)]
pub struct Budget {
    slow: u32,
    over: u8,
    under: u8,
    heavy: u8,
}

impl Default for Budget {
    fn default() -> Self {
        Self {
            slow: 1,
            over: 0,
            under: 0,
            heavy: 0,
        }
    }
}

impl Budget {
    /// Looks at what the agent used in the last minute.
    pub fn look(&mut self, cpu_percent: f64, memory: u64) -> Verdict {
        self.heavy = if memory > MEMORY { self.heavy + 1 } else { 0 };
        if self.heavy >= PATIENCE {
            return Verdict::Restart;
        }
        self.over = if cpu_percent > CPU { self.over + 1 } else { 0 };
        // Twice as often costs twice as much: only when there is room for it.
        self.under = if cpu_percent < CPU / 3.0 {
            self.under.saturating_add(1)
        } else {
            0
        };
        if self.over >= PATIENCE {
            self.over = 0;
            if self.slow < SLOWEST {
                self.slow = (self.slow * 2).min(SLOWEST);
                return Verdict::Slower;
            }
        } else if self.under >= PATIENCE && self.slow > 1 {
            (self.under, self.slow) = (0, self.slow / 2);
            return Verdict::Faster;
        }
        Verdict::Fine
    }

    /// The time between two samples, when it should be `usual`.
    pub fn every(&self, usual: Duration) -> Duration {
        usual * self.slow
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn looks(budget: &mut Budget, times: u8, cpu: f64, memory: u64) -> Vec<Verdict> {
        (0..times)
            .map(|_| budget.look(cpu, memory))
            .filter(|v| *v != Verdict::Fine)
            .collect()
    }

    #[test]
    fn a_busy_agent_looks_less_often() {
        let mut b = Budget::default();
        // A short peak is nothing.
        assert!(looks(&mut b, 4, 9.0, 0).is_empty());
        assert!(looks(&mut b, 1, 1.0, 0).is_empty());
        assert_eq!(looks(&mut b, 60, 9.0, 0), [Verdict::Slower; 3]);
        let usual = Duration::from_secs(10);
        assert_eq!(b.every(usual), Duration::from_secs(60));
        // And slowly back.
        assert!(looks(&mut b, 60, 1.0, 0).is_empty());
        assert_eq!(looks(&mut b, 60, 0.1, 0), [Verdict::Faster; 2]);
        assert_eq!(b.every(usual), usual);
    }

    #[test]
    fn a_heavy_agent_starts_again() {
        let mut b = Budget::default();
        assert!(looks(&mut b, 4, 0.1, MEMORY + 1).is_empty());
        assert!(looks(&mut b, 1, 0.1, MEMORY).is_empty());
        assert_eq!(looks(&mut b, 5, 0.1, MEMORY + 1), [Verdict::Restart]);
    }
}
