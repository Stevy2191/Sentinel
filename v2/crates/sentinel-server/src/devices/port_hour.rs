//! Packets that a port loses all the time, seen over the last hour. A burst
//! is over soon and says little; a link that drops a few in a hundred all day
//! makes everything slow behind it, though it is never full. Developer notes:
//! `v2/docs/dev/devices.md`.

use std::collections::BTreeMap;

use sentinel_store::metrics::{self, Resolution};
use sentinel_store::{StoreError, device_values::DEVICE};
use sqlx::PgConnection;

use super::traffic::{COUNTED, Rates, utilization};

/// The hour is looked at in pieces of five minutes.
const PIECE: i64 = 300;
const PIECES: i64 = 12;
/// Most of the hour: so many pieces have to be bad.
const MOST: usize = 7;
/// Fewer dropped packets a second than this are none: on a quiet port they
/// would be a large share.
const FEW: f64 = 0.1;

/// The places in [`COUNTED`] of what is needed.
const OUT: usize = 1;
const IN_ERRORS: usize = 2;
const OUT_DISCARDS: usize = 5;
const SENT: [usize; 3] = [7, 9, 11];

/// What a port lost since the reading before, per second.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Flow {
    /// Packets that arrived damaged. Those it could not send are left out:
    /// some switches count what they drop there too.
    damaged: Option<f64>,
    /// Packets it had to drop instead of sending them, and those it sent.
    /// What it drops on arrival is left out: many devices count there what
    /// was never meant for them.
    dropped: Option<(f64, f64)>,
    /// How full it was on the way out, in percent.
    used: Option<f64>,
}

impl Flow {
    /// From the counters of a port. `bytes`: see [`counts_bytes`].
    pub fn of(rates: &Rates, speed: Option<i64>, bytes: bool) -> Self {
        let sent = rates[SENT[0]].map(|_| SENT.iter().filter_map(|n| rates[*n]).sum::<f64>());
        let dropped = rates[OUT_DISCARDS].zip(sent).and_then(|(dropped, sent)| {
            if !bytes || dropped <= 0.0 {
                return Some((dropped, sent));
            }
            // As many packets as so many bytes are here.
            let size = rates[OUT]? / 8.0 / sent;
            (size.is_finite() && size > 0.0).then(|| (dropped / size, sent))
        });
        Self {
            damaged: rates[IN_ERRORS],
            dropped,
            used: rates[OUT].and_then(|r| utilization(r, speed)),
        }
    }
}

/// Whether a switch counts the bytes that it drops, not the packets:
/// Catalyst 3650, 3850 and 9000 do before IOS XE 16.9.3 (CSCuw50024).
pub fn counts_bytes(description: &str) -> bool {
    if !["CAT3K_CAA", "CAT9K"].iter().any(|s| description.contains(s)) {
        return false;
    }
    let Some((_, after)) = description.split_once("Version ") else {
        return false;
    };
    let numbers: Vec<u32> = after
        .split(|c: char| !c.is_ascii_digit())
        .take(3)
        .map_while(|n| n.parse().ok())
        .collect();
    !numbers.is_empty() && numbers < vec![16, 9, 3]
}

/// Five minutes.
#[derive(Debug, Clone, Copy, Default)]
struct Piece {
    damaged: Mean,
    dropped: Mean,
    sent: Mean,
    used: Mean,
}

#[derive(Debug, Clone, Copy, Default)]
struct Mean {
    sum: f64,
    n: u32,
}

impl Mean {
    fn add(&mut self, v: f64) {
        self.sum += v;
        self.n += 1;
    }

    fn get(self) -> Option<f64> {
        (self.n > 0).then(|| self.sum / f64::from(self.n))
    }
}

/// The last hour of a port.
#[derive(Debug, Clone, Default)]
pub struct Hour {
    pieces: BTreeMap<i64, Piece>,
    /// The last one with a reading.
    last: Option<i64>,
}

impl Hour {
    /// Takes a reading.
    pub fn add(&mut self, at: i64, flow: &Flow) {
        let now = at.div_euclid(PIECE);
        // A reading is about all the time since the one before.
        let from = self.last.map_or(now, |l| (l + 1).max(now - PIECES)).min(now);
        for n in from..=now {
            let p = self.pieces.entry(n).or_default();
            if let Some(v) = flow.damaged {
                p.damaged.add(v);
            }
            if let Some((dropped, sent)) = flow.dropped {
                p.dropped.add(dropped);
                p.sent.add(sent);
            }
            if let Some(v) = flow.used {
                p.used.add(v);
            }
        }
        self.last = Some(now);
        self.pieces.retain(|n, _| (now - PIECES..=now).contains(n));
    }

    /// How much it was at least in most of the last hour. A
    /// piece that is not known counts as good, and the one that goes on is
    /// not looked at yet.
    fn most(&self, of: impl Fn(&Piece) -> Option<f64>) -> Option<f64> {
        let now = self.last?;
        let known = self.pieces.range(now - PIECES..now).filter_map(|(_, p)| of(p));
        let mut all: Vec<f64> = known.collect();
        if all.is_empty() {
            return None;
        }
        all.sort_by(|a, b| b.total_cmp(a));
        Some(all.get(MOST - 1).copied().unwrap_or_default())
    }

    /// Damaged packets a second, in most of the last hour.
    pub fn damaged(&self) -> Option<f64> {
        self.most(|p| p.damaged.get())
    }

    /// The share of its packets that it dropped in most of the last hour, in
    /// percent. While it is `full` percent used that is no news: that it is
    /// full says more, and has a level of its own.
    pub fn dropped(&self, full: Option<f64>) -> Option<f64> {
        self.most(|p| {
            let (dropped, sent) = (p.dropped.get()?, p.sent.get()?);
            let is_full = p.used.get().zip(full).is_some_and(|(used, full)| used >= full);
            if is_full || dropped < FEW {
                return Some(0.0);
            }
            Some(dropped / (dropped + sent) * 100.0)
        })
    }

    /// The hour from the graphs, for a check that was in trouble before
    /// Sentinel started.
    pub async fn read(
        conn: &mut PgConnection,
        host: i64,
        port: i64,
        speed: Option<i64>,
        bytes: bool,
        at: i64,
    ) -> Result<Self, StoreError> {
        let mut all: BTreeMap<i64, Rates> = BTreeMap::new();
        for n in [&[OUT, IN_ERRORS, OUT_DISCARDS][..], &SENT[..]].concat() {
            let Some(id) = metrics::find(conn, host, DEVICE, COUNTED[n].0, &port.to_string()).await? else {
                continue;
            };
            let from = at - (PIECES + 1) * PIECE;
            for b in metrics::read(conn, id, from, at, Resolution::Raw).await? {
                all.entry(b.at).or_default()[n] = Some(b.avg);
            }
        }
        let mut hour = Self::default();
        for (when, rates) in all {
            hour.add(when, &Flow::of(&rates, speed, bytes));
        }
        Ok(hour)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GIGABIT: Option<i64> = Some(1_000_000_000);

    /// A reading: bits and packets out, dropped, damaged.
    fn flow(out: f64, sent: f64, dropped: f64, damaged: f64) -> Flow {
        let mut rates = Rates::default();
        rates[OUT] = Some(out);
        rates[SENT[0]] = Some(sent);
        rates[OUT_DISCARDS] = Some(dropped);
        rates[IN_ERRORS] = Some(damaged);
        Flow::of(&rates, GIGABIT, false)
    }

    /// One reading a minute.
    fn hour(minutes: i64, of: impl Fn(i64) -> Flow) -> Hour {
        let mut h = Hour::default();
        (0..minutes).for_each(|m| h.add(m * 60, &of(m)));
        h
    }

    #[test]
    fn a_link_that_loses_some_all_day_is_found() {
        let bad = |_| flow(130e6, 13_000.0, 130.0, 0.2);
        let h = hour(120, bad);
        assert!(h.dropped(Some(80.0)).is_some_and(|v| (v - 0.99).abs() < 0.01));
        assert!(h.damaged().is_some_and(|v| (v - 0.2).abs() < 0.001));
        // It takes most of an hour to be sure.
        assert_eq!(hour(30, bad).dropped(None), Some(0.0));
        assert!(hour(36, bad).dropped(None).is_some_and(|v| v > 0.9));
        // Also when it is read every ten minutes.
        let mut slow = Hour::default();
        (0..7).for_each(|n| slow.add(n * 600, &bad(0)));
        assert!(slow.damaged().is_some_and(|v| v > 0.1));
    }

    #[test]
    fn a_burst_is_not_news() {
        let burst = |m| match m {
            60..80 => flow(500e6, 50_000.0, 900.0, 40.0),
            _ => flow(10e6, 1_000.0, 0.0, 0.0),
        };
        for minutes in [61, 80, 95, 120] {
            let h = hour(minutes, burst);
            assert_eq!(
                (h.dropped(None), h.damaged()),
                (Some(0.0), Some(0.0)),
                "{minutes}"
            );
        }
    }

    #[test]
    fn a_full_or_a_quiet_port_drops_some() {
        let full = hour(120, |_| flow(950e6, 90_000.0, 900.0, 0.0));
        assert_eq!(full.dropped(Some(80.0)), Some(0.0));
        assert!(
            full.dropped(None).is_some_and(|v| v > 0.9),
            "nothing says it is full"
        );
        let quiet = hour(120, |_| flow(1e3, 1.0, 0.05, 0.0));
        assert_eq!(quiet.dropped(None), Some(0.0));
        assert_eq!(Hour::default().dropped(None), None);
    }

    #[test]
    fn some_switches_count_bytes() {
        let cat = |family: &str, version: &str| {
            counts_bytes(&format!(
                "Cisco IOS Software, Catalyst L3 Switch Software ({family}-M), Version {version}, RELEASE"
            ))
        };
        assert!(cat("CAT3K_CAA-UNIVERSALK9", "16.6.4a"));
        assert!(cat("CAT3K_CAA-UNIVERSALK9", "03.06.06E"));
        assert!(cat("CAT9K_IOSXE", "16.9.2"));
        assert!(!cat("CAT9K_IOSXE", "16.9.3"));
        assert!(!cat("CAT9K_IOSXE", "17.12.5"));
        assert!(!cat("C2960X-UNIVERSALK9", "15.2(7)E"));
        assert!(!counts_bytes("EdgeSwitch 48-Port 500W, 1.9.3"));

        // 1250 bytes each: 125,000 bytes are 100 packets.
        let mut rates = Rates::default();
        (rates[OUT], rates[SENT[0]], rates[OUT_DISCARDS]) = (Some(100e6), Some(10_000.0), Some(125_000.0));
        assert_eq!(Flow::of(&rates, GIGABIT, true).dropped, Some((100.0, 10_000.0)));
        assert_eq!(
            Flow::of(&rates, GIGABIT, false).dropped,
            Some((125_000.0, 10_000.0))
        );
    }
}
