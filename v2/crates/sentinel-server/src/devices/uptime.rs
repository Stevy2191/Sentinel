//! Whether a device started again (#44). The last uptime is in the database,
//! so a restart is noticed after polls that failed and after Sentinel itself
//! was off, and it is told from an uptime that went around after 497 days.

use std::time::Duration;

use sentinel_snmp::Hello;
use sentinel_state::ServiceState;
use sentinel_store::snmp_devices::Uptime;

use super::traffic::restarted;

/// The uptime is written this often (seconds), and at a restart.
const WRITE_EVERY: i64 = 600;
/// A restart is a warning for this long (seconds).
const TOLD_FOR: i64 = 900;

/// What a poll says about the uptime: what to keep, and whether to write it
/// down and look at the device again.
#[derive(Debug, PartialEq)]
pub struct Told {
    /// To remember.
    pub now: Uptime,
    /// To write down.
    pub write: bool,
    /// It started again since the last time.
    pub again: bool,
}

/// The device's own uptime when it has one that makes sense: the agent's
/// begins again when only the agent does.
fn uptime(hello: &Hello) -> Option<(u32, &'static str)> {
    match (hello.system_uptime, hello.uptime) {
        (Some(system), agent) if system > 0 && agent.is_none_or(|a| system.saturating_add(6000) >= a) => {
            Some((system, "system"))
        }
        (_, agent) => agent.map(|a| (a, "agent")),
    }
}

/// Compares with the last time. `None` when the device does not say how long
/// it has been up.
pub fn tell(before: Option<&Uptime>, hello: &Hello, at: i64) -> Option<Told> {
    let (ticks, of) = uptime(hello)?;
    let up = i64::from(ticks / 100);
    let first = Uptime {
        ticks: i64::from(ticks),
        of: of.to_owned(),
        seen_at: at,
        booted_at: at - up,
        restarted_at: None,
        up_before: None,
    };
    let Some(b) = before else {
        return Some(Told {
            now: first,
            write: true,
            again: false,
        });
    };
    let mut now = Uptime {
        booted_at: b.booted_at,
        restarted_at: b.restarted_at,
        up_before: b.up_before,
        ..first.clone()
    };
    // Another clock: nothing to compare with.
    if b.of != of {
        return Some(Told {
            now,
            write: true,
            again: false,
        });
    }
    let passed = Duration::from_secs(u64::try_from(at - b.seen_at).unwrap_or(0));
    let last = u32::try_from(b.ticks).unwrap_or(0);
    let again = restarted(last, ticks, passed);
    if again {
        now.booted_at = first.booted_at;
        now.restarted_at = Some(first.booted_at);
        now.up_before = Some((first.booted_at - b.booted_at).max(0));
    }
    let write = again || at - b.seen_at >= WRITE_EVERY;
    Some(Told { now, write, again })
}

/// `41 days`, `3 hours`, `1 hour 47 minutes`, `5 minutes`.
pub fn long(seconds: i64) -> String {
    let (n, word) = match seconds {
        s if s >= 2 * 86_400 => (s / 86_400, "days"),
        s if s >= 2 * 3600 => (s / 3600, "hours"),
        s if s >= 3660 => {
            let m = (s - 3600) / 60;
            return format!("1 hour {m} minute{}", if m == 1 { "" } else { "s" });
        }
        s if s >= 3600 => return "1 hour".to_owned(),
        s if s >= 120 => (s / 60, "minutes"),
        _ => return "a minute".to_owned(),
    };
    format!("{n} {word}")
}

/// What it means for the check "Restarted".
pub fn judge(up: Option<&Uptime>, at: i64) -> (ServiceState, String) {
    let Some(up) = up else {
        return (
            ServiceState::Unknown,
            "The device does not say how long it has been up.".to_owned(),
        );
    };
    match up.restarted_at {
        Some(when) if at - when < TOLD_FOR => {
            let before = up
                .up_before
                .map_or_else(String::new, |b| format!(", after {}", long(b)));
            // Not how long ago: the text stays with the problem, which says since when.
            (ServiceState::Warning, format!("It started again{before}."))
        }
        _ => (ServiceState::Ok, format!("Up for {}.", long(at - up.booted_at))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: i64 = 86_400;

    #[test]
    fn times_in_words() {
        for (seconds, text) in [
            (30, "a minute"),
            (3_599, "59 minutes"),
            (3_600, "1 hour"),
            (3_665, "1 hour 1 minute"),
            (107 * 60, "1 hour 47 minutes"),
            (7_200, "2 hours"),
            (2 * DAY, "2 days"),
        ] {
            assert_eq!(long(seconds), text);
        }
    }

    fn hello(system: Option<i64>, agent: Option<i64>) -> Hello {
        let ticks = |s: Option<i64>| s.map(|s| u32::try_from((s * 100) % (1 << 32)).unwrap_or(0));
        Hello {
            uptime: ticks(agent),
            system_uptime: ticks(system),
            ..Hello::default()
        }
    }

    fn seen(at: i64, up: i64) -> Uptime {
        tell(None, &hello(None, Some(up)), at)
            .map(|t| t.now)
            .expect("an uptime")
    }

    #[test]
    fn a_restart_is_noticed_later_too() {
        let was = seen(1_000_000, 41 * DAY);
        let next =
            |after: i64, up: i64| tell(Some(&was), &hello(None, Some(up)), 1_000_000 + after).expect("told");
        assert!(!next(60, 41 * DAY + 60).again);
        assert!(!next(60, 41 * DAY + 60).write);
        assert!(next(600, 41 * DAY + 600).write);
        let t = next(300, 100);
        assert!(t.again && t.write);
        assert_eq!(t.now.restarted_at, Some(1_000_200));
        assert_eq!(
            judge(Some(&t.now), 1_000_300),
            (
                ServiceState::Warning,
                "It started again, after 41 days.".to_owned()
            )
        );
        assert_eq!(judge(Some(&t.now), 1_000_000 + DAY).0, ServiceState::Ok);
        // Sentinel was off for so long that the uptime is higher again.
        let was = seen(1_000_000, 100);
        let t = tell(Some(&was), &hello(None, Some(DAY)), 1_000_000 + 2 * DAY).expect("told");
        assert!(t.again);
        assert_eq!(t.now.booted_at, 1_000_000 + DAY);
    }

    #[test]
    fn going_around_is_no_restart() {
        // 2^32 hundredths of a second are 42,949,672 seconds.
        let was = seen(50_000_000, 42_949_600);
        let t = tell(Some(&was), &hello(None, Some(42_949_900)), 50_000_300).expect("told");
        assert!(!t.again && t.now.ticks < 40_000);
        assert_eq!(judge(Some(&t.now), 50_000_300).1, "Up for 497 days.");
    }

    #[test]
    fn the_agent_is_not_the_device() {
        let first = tell(None, &hello(Some(DAY), Some(DAY)), 1_000_000)
            .expect("told")
            .now;
        assert_eq!(first.of, "system");
        // Only the agent began again.
        assert!(
            !tell(Some(&first), &hello(Some(DAY + 60), Some(5)), 1_000_060)
                .expect("told")
                .again
        );
        // The device does not say its own uptime for once.
        let t = tell(Some(&first), &hello(None, Some(5)), 1_000_060).expect("told");
        assert!(!t.again);
        // One that is made up.
        assert_eq!(uptime(&hello(Some(3), Some(DAY))).map(|u| u.1), Some("agent"));
        assert_eq!(tell(None, &hello(None, None), 5), None);
        assert_eq!(judge(None, 5).0, ServiceState::Unknown);
    }
}
