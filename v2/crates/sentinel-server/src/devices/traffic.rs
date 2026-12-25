//! From counters to rates. A counter says how much went through a port since
//! some moment that nobody knows, so only the difference between two readings
//! means something, and only when nothing happened in between. When that is not
//! sure there is no value: a gap in a graph is honest, a spike is not (#41).

use std::time::{Duration, Instant};

/// What is counted at a port, and how it is called. The order is that of
/// [`Counts`].
pub const COUNTED: [(&str, &str); 12] = [
    ("port.in", "bps"),
    ("port.out", "bps"),
    ("port.in_errors", "/s"),
    ("port.out_errors", "/s"),
    ("port.in_discards", "/s"),
    ("port.out_discards", "/s"),
    ("port.in_unicast", "/s"),
    ("port.out_unicast", "/s"),
    ("port.in_multicast", "/s"),
    ("port.out_multicast", "/s"),
    ("port.in_broadcast", "/s"),
    ("port.out_broadcast", "/s"),
];

/// Two readings closer than this say little: many devices renew their
/// counters only every few seconds. It happens with "Check now".
const SHORTEST: Duration = Duration::from_secs(20);
/// A 32-bit counter may have gone around more than once after this.
const LONGEST_32: Duration = Duration::from_secs(900);
/// The fastest a port of unknown speed is believed to be.
const FASTEST: f64 = 100e9;
/// So many readings in a row above its speed mean that the speed is wrong.
const BELIEVE_AFTER: u8 = 3;

/// A counter as it was read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Count {
    /// How far it is.
    pub value: u64,
    /// It has 64 bits, so it never goes around.
    pub wide: bool,
}

/// The counters of a port, those that the device has.
pub type Counts = [Option<Count>; COUNTED.len()];
/// Per second, in bits for traffic; those that are sure.
pub type Rates = [Option<f64>; COUNTED.len()];

/// One reading of a port.
#[derive(Debug, Clone, Copy)]
pub struct Read {
    /// When.
    pub at: Instant,
    /// `sysUpTime` then, in hundredths of a second.
    pub uptime: Option<u32>,
    /// Bits per second, when what the device says can be believed.
    pub speed: Option<i64>,
    /// The counters.
    pub counts: Counts,
}

/// Whether the device started again between two values of `sysUpTime`. The
/// uptime goes around too, after 497 days: then it went on by as much as the
/// clock did.
pub fn restarted(before: u32, now: u32, passed: Duration) -> bool {
    let seconds = |ticks: u32| f64::from(ticks) / 100.0;
    let passed = passed.as_secs_f64();
    if now < before {
        let on = seconds(now.wrapping_sub(before));
        return (on - passed).abs() > 60.0_f64.max(passed / 10.0);
    }
    // Up for less time than went by: it was off, and has been up longer
    // since than it was before. One that stands still says nothing.
    now != before && seconds(now) + 5.0 < passed
}

/// How a counter moved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Moved {
    /// By this much.
    On(u64),
    /// By this much, past its end.
    Around(u64),
    /// It began again.
    Back,
}

/// How far a counter went.
pub fn moved(before: Count, now: Count, passed: Duration) -> Moved {
    if now.value >= before.value {
        return Moved::On(now.value - before.value);
    }
    if now.wide || passed > LONGEST_32 {
        return Moved::Back;
    }
    // Around only when it was high before and is low now.
    match (now.value + (1 << 32)).checked_sub(before.value) {
        Some(d) if d < 1 << 31 => Moved::Around(d),
        _ => Moved::Back,
    }
}

/// The counters of a port between polls.
#[derive(Debug, Clone, Default)]
pub struct Track {
    last: Option<Read>,
    /// Readings above the port's speed in a row.
    odd: u8,
}

impl Track {
    /// Takes a reading; returns what went through since the one before.
    pub fn next(&mut self, now: Read) -> Rates {
        const NONE: Rates = [None; COUNTED.len()];
        let Some(last) = self.last else {
            self.last = Some(now);
            return NONE;
        };
        let passed = now.at.saturating_duration_since(last.at);
        let again = matches!((last.uptime, now.uptime), (Some(a), Some(b)) if restarted(a, b, passed));
        if !again && passed < SHORTEST {
            // The next one is measured from the one before.
            return NONE;
        }
        self.last = Some(now);
        if again {
            return NONE;
        }
        let mut out = NONE;
        let (mut back, mut around) = (false, 0);
        for (rate, (a, b)) in out.iter_mut().zip(last.counts.iter().zip(&now.counts)) {
            // Another width is another counter.
            let (Some(a), Some(b)) = (a, b) else { continue };
            if a.wide != b.wide {
                continue;
            }
            let by = match moved(*a, *b, passed) {
                Moved::On(d) => d,
                Moved::Around(d) => {
                    around += 1;
                    d
                }
                Moved::Back => {
                    back = true;
                    continue;
                }
            };
            #[expect(clippy::cast_precision_loss, reason = "a rate needs no 64 bits")]
            {
                *rate = Some(by as f64 / passed.as_secs_f64());
            }
        }
        // One that began again means all did, also those that got further
        // since than they were. Two that go around at once are rarer than a
        // port that was reset.
        if back || around > 1 {
            return NONE;
        }
        for rate in out.iter_mut().take(2).flatten() {
            *rate *= 8.0;
        }
        #[expect(clippy::cast_precision_loss, reason = "speeds are far below 2^52")]
        let fastest = last.speed.max(now.speed).map_or(FASTEST, |s| s as f64) * 1.1;
        if out.iter().take(2).flatten().any(|r| *r > fastest) {
            self.odd = self.odd.saturating_add(1);
            if self.odd < BELIEVE_AFTER {
                return NONE;
            }
        } else {
            self.odd = 0;
        }
        out.map(|r| r.map(short))
    }
}

/// A rate to 1 part in 130,000, closer than any counter is read. The division
/// fills all 52 bits behind the point, and those do not compress: a year of
/// graphs takes less than half the disk without them.
fn short(rate: f64) -> f64 {
    const LEFT_OUT: u32 = 36;
    // Of a number from zero up, also when this carries into the exponent.
    f64::from_bits((rate.to_bits() + (1 << (LEFT_OUT - 1))) >> LEFT_OUT << LEFT_OUT)
}

/// How full a port is, in percent; `None` when its speed is unknown or
/// cannot be right.
pub fn utilization(bps: f64, speed: Option<i64>) -> Option<f64> {
    #[expect(clippy::cast_precision_loss, reason = "speeds are far below 2^52")]
    let speed = speed.filter(|s| *s > 0)? as f64;
    let percent = bps / speed * 100.0;
    (percent <= 110.0).then(|| percent.min(100.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    const GIGABIT: Option<i64> = Some(1_000_000_000);

    /// Readings of the bytes in and out, `(seconds, uptime, in, out)`.
    fn run(wide: bool, speed: Option<i64>, all: &[(u64, u32, u64, u64)]) -> Vec<Option<f64>> {
        let start = Instant::now();
        let mut track = Track::default();
        all.iter()
            .map(|(at, up, a, b)| {
                let mut counts: Counts = [None; 12];
                counts[0] = Some(Count { value: *a, wide });
                counts[1] = Some(Count { value: *b, wide });
                track.next(Read {
                    at: start + Duration::from_secs(*at),
                    uptime: Some(up * 100),
                    speed,
                    counts,
                })[0]
            })
            .collect()
    }

    #[test]
    fn rates_are_short() {
        for same in [0.0, 1.0, 0.5, 8000.0, 80e6, 65_535.0] {
            assert_eq!(short(same), same);
        }
        for rate in [1.0 / 3.0, 7.99999, 123_456_789.012, 98_765_432_109.87] {
            let kept = short(rate);
            assert!((kept - rate).abs() <= rate / 130_000.0, "{rate} {kept}");
            assert_eq!(kept.to_bits() % (1 << 36), 0);
        }
    }

    #[test]
    fn traffic_is_a_difference() {
        let all = [(0, 1000, 5_000, 0), (60, 1060, 65_000, 0), (360, 1360, 65_000, 0)];
        assert_eq!(run(true, GIGABIT, &all), [None, Some(8000.0), Some(0.0)]);
    }

    #[test]
    fn a_wrap_is_not_a_restart() {
        const TOP: u64 = 1 << 32;
        let all = [(0, 1000, TOP - 30_000, 0), (60, 1060, 30_000, 0)];
        assert_eq!(run(false, GIGABIT, &all), [None, Some(8000.0)]);
        // The same step of a 64-bit counter cannot be a wrap.
        assert_eq!(run(true, GIGABIT, &all), [None, None]);
        // It was not near its top.
        let all = [(0, 1000, TOP / 3, 0), (60, 1060, 30_000, 0)];
        assert_eq!(run(false, GIGABIT, &all), [None, None]);
        // Both at once: the port was reset.
        let all = [(0, 1000, TOP - 30_000, TOP - 9), (60, 1060, 30_000, 9)];
        assert_eq!(run(false, GIGABIT, &all), [None, None]);
        // After too long nobody knows how often.
        let all = [(0, 1000, TOP - 30_000, 0), (3600, 4600, 30_000, 0)];
        assert_eq!(run(false, GIGABIT, &all), [None, None]);
    }

    #[test]
    fn a_restart_is_a_gap() {
        // The counters got further than they were, so only the uptime says it.
        let all = [
            (0, 9000, 1_000, 0),
            (60, 40, 900_000, 0),
            (120, 100, 1_050_000, 0),
        ];
        assert_eq!(run(true, GIGABIT, &all), [None, None, Some(20_000.0)]);
        // After a long silence the uptime is higher than before, and still
        // shorter than the silence.
        let all = [(0, 30, 1_000, 0), (3600, 600, 900_000, 0)];
        assert_eq!(run(true, GIGABIT, &all), [None, None]);
        // One counter of a port that began again takes the others with it.
        let all = [(0, 9000, 1_000, 7_000), (60, 9060, 900_000, 10)];
        assert_eq!(run(true, GIGABIT, &all), [None, None]);
    }

    #[test]
    fn a_glitch_is_not_a_spike() {
        // Zero for one reading, then back where it was.
        const FAR: u64 = 5_000_000_000_000;
        let all = [
            (0, 1000, FAR, 0),
            (60, 1060, 0, 0),
            (120, 1120, FAR + 100_000, 0),
            (180, 1180, FAR + 160_000, 0),
        ];
        assert_eq!(run(true, GIGABIT, &all), [None, None, None, Some(8000.0)]);
        assert_eq!(run(true, None, &all), [None, None, None, Some(8000.0)]);
    }

    #[test]
    fn a_wrong_speed_is_found_out() {
        // A tunnel that says 10 Mb/s and moves 80.
        let all: Vec<_> = (0..6)
            .map(|n| {
                let s = u64::from(n) * 60;
                (s, 1000 + n * 60, s * 10_000_000, 0)
            })
            .collect();
        let real = Some(80_000_000.0);
        assert_eq!(
            run(true, Some(10_000_000), &all),
            [None, None, None, real, real, real]
        );
        assert_eq!(utilization(80_000_000.0, Some(10_000_000)), None);
        assert_eq!(utilization(1_020_000_000.0, GIGABIT), Some(100.0));
        assert_eq!(utilization(1.0, Some(0)), None);
    }

    #[test]
    fn check_now_does_not_spoil_the_next_one() {
        let all = [(0, 1000, 0, 0), (3, 1003, 30_000, 0), (60, 1060, 60_000, 0)];
        assert_eq!(run(true, GIGABIT, &all), [None, None, Some(8000.0)]);
    }

    #[test]
    fn the_uptime_goes_around_after_497_days() {
        let minute = Duration::from_secs(60);
        assert!(!restarted(u32::MAX - 2000, 4000, minute));
        assert!(restarted(u32::MAX / 2, 4000, minute));
        assert!(!restarted(5000, 11_000, minute));
        assert!(!restarted(0, 0, minute), "it does not count");
        assert!(restarted(3000, 60_000, Duration::from_secs(3600)));
        // A slow clock, and a poll that was late.
        assert!(!restarted(1_000_000, 1_005_500, Duration::from_secs(62)));
    }
}
