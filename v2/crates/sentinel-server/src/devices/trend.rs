//! Problems that a fixed level does not see (phase 3, B6): a disk that will
//! be full in a few days, and a value that is suddenly far from what it was,
//! such as the traffic of a link whose other end lost its way.
//!
//! What came before is read from the graphs once an hour, and only for
//! checks that ask for it. Developer notes: `v2/docs/dev/rules.md`.

use std::collections::VecDeque;

use sentinel_profiles::format::{Change, Limits, Pair, Since};
use sentinel_state::ServiceState;
use sentinel_state::threshold::number;
use sentinel_store::metrics::{self, Resolution};
use sentinel_store::{StoreError, device_values::DEVICE};
use sqlx::PgConnection;

const HOUR: i64 = 3_600;
const DAY: i64 = 24 * HOUR;
/// The pace is that of the last week, or of what there is of it.
const WEEK: i64 = 7 * DAY;
/// Less history than this has no pace: a day may be unlike the next.
const SHORTEST: i64 = 2 * DAY;
/// Once it is a problem, until there is this much more time.
const RELIEF: f64 = 1.5;
/// "Before" is the hour that ended a quarter of an hour ago: a value that
/// falls slowly is not compared with itself.
const BEFORE: std::ops::Range<i64> = 15 * 60..75 * 60;
/// How many readings an hour needs to compare with.
const ENOUGH: usize = 5;
/// After this long it is how things are now.
const NORMAL_AFTER: i64 = DAY;

/// What is known of the time before, for one check.
#[derive(Debug, Clone, Default)]
pub struct Past {
    /// When it was read.
    read: Option<i64>,
    /// How much it goes up in a day.
    pace: Option<f64>,
    /// How it is at this hour of this weekday.
    usual: Option<f64>,
    /// The readings of the last hour and a bit.
    recent: VecDeque<(i64, f64)>,
    /// What it is compared with since it changed, and when that was.
    changed: Option<(i64, f64)>,
    /// How bad the time left was.
    left: Option<ServiceState>,
}

/// Which graph has the history of a check.
#[derive(Debug, Clone)]
pub struct Graph {
    /// Metrics; the highest counts.
    pub metrics: Vec<String>,
    /// Which one.
    pub instance: String,
    /// Its numbers times this are those of the check.
    pub factor: f64,
}

/// Whether there is enough history to speak of a pace.
fn enough(points: &[(i64, f64)]) -> bool {
    let long = points
        .first()
        .zip(points.last())
        .is_some_and(|(first, last)| last.0 - first.0 >= SHORTEST);
    long && points.len() >= 24
}

/// How much it goes up in a day: a line through the points, and through
/// those of the last day; the slower one counts. A file that was copied
/// once is no pace.
fn pace(points: &[(i64, f64)]) -> Option<f64> {
    if !enough(points) {
        return None;
    }
    let last = points.last()?.0;
    let day = points.partition_point(|(at, _)| *at < last - DAY);
    let slope = slope(points)?.min(slope(&points[day..])?);
    (slope > 0.0).then_some(slope)
}

/// Least squares, per day.
fn slope(points: &[(i64, f64)]) -> Option<f64> {
    let start = points.first()?.0;
    #[expect(clippy::cast_precision_loss, reason = "a week in seconds, and few points")]
    let (all, n) = {
        let day = |at: i64| (at - start) as f64 / DAY as f64;
        let all: Vec<(f64, f64)> = points.iter().map(|(at, v)| (day(*at), *v)).collect();
        let n = all.len() as f64;
        (all, n)
    };
    let mean = |of: fn(&(f64, f64)) -> f64| all.iter().map(of).sum::<f64>() / n;
    let (x, y) = (mean(|p| p.0), mean(|p| p.1));
    let (mut above, mut below) = (0.0, 0.0);
    for (px, py) in &all {
        above += (px - x) * (py - y);
        below += (px - x) * (px - x);
    }
    (below > 0.0).then_some(above / below)
}

fn median(mut all: Vec<f64>) -> Option<f64> {
    all.sort_by(f64::total_cmp);
    let half = all.len() / 2;
    match all.len() {
        0 => None,
        n if n % 2 == 1 => Some(all[half]),
        _ => Some(f64::midpoint(all[half - 1], all[half])),
    }
}

/// "3 days", "10 hours".
fn time(days: f64) -> String {
    let (n, unit) = if days < 2.0 {
        ((days * 24.0).round(), "hour")
    } else {
        (days.round(), "day")
    };
    format!("{} {unit}{}", number(n), if n == 1.0 { "" } else { "s" })
}

impl Past {
    /// Whether these levels need to know what was before, and it is time to
    /// read that.
    pub fn due(&self, limits: &Limits, at: i64) -> bool {
        (limits.full_in_days.is_some_and(|p| !p.is_empty()) || limits.change.is_some())
            && self
                .read
                .is_none_or(|r| r.div_euclid(HOUR) != at.div_euclid(HOUR))
    }

    /// Reads what was before. `bad`: the check is a problem already, from
    /// before Sentinel started.
    pub async fn read(
        &mut self,
        conn: &mut PgConnection,
        host: i64,
        graph: &Graph,
        limits: &Limits,
        at: i64,
        bad: bool,
    ) -> Result<(), StoreError> {
        let first = self.read.is_none();
        let hour = at - at.rem_euclid(HOUR);
        let mut ids = Vec::new();
        for metric in &graph.metrics {
            ids.extend(metrics::find(conn, host, DEVICE, metric, &graph.instance).await?);
        }
        if limits.full_in_days.is_some() {
            let points = history(conn, &ids, hour - WEEK, hour, Resolution::Hour).await?;
            self.pace = pace(&points).map(|p| p * graph.factor);
        }
        if let Some(change) = limits.change {
            match change.since {
                Since::Usual => {
                    let mut then = Vec::new();
                    for week in 1..=4 {
                        let from = hour - week * WEEK;
                        let one = history(conn, &ids, from, from + HOUR, Resolution::Hour).await?;
                        then.extend(one.first().map(|(_, v)| v * graph.factor));
                    }
                    // Twice is a habit.
                    self.usual = if then.len() < 2 { None } else { median(then) };
                }
                Since::Before if first => {
                    let points = history(conn, &ids, at - BEFORE.end, at, Resolution::Raw).await?;
                    self.recent = points.into_iter().map(|(t, v)| (t, v * graph.factor)).collect();
                }
                Since::Before => {}
            }
            // What it was compared with is not written down: the best hour
            // of the day before comes close.
            if first && bad {
                let day = history(conn, &ids, hour - DAY, hour, Resolution::Hour).await?;
                let values = day.into_iter().map(|(_, v)| v * graph.factor);
                let base = if change.drop_percent.is_some() {
                    values.reduce(f64::max)
                } else {
                    values.reduce(f64::min)
                };
                self.changed = base.map(|b| (at - HOUR, b));
            }
        }
        self.read = Some(at);
        Ok(())
    }

    /// What the value means next to what was before: `None` when nothing.
    /// `for_minutes` of the levels counts for a change too.
    pub fn judge(
        &mut self,
        limits: &Limits,
        unit: &str,
        value: f64,
        at: i64,
    ) -> Option<(ServiceState, String)> {
        let left = limits.full_in_days.filter(|_| unit == "%");
        let left = left.and_then(|p| self.time_left(p, value));
        let changed = limits
            .change
            .and_then(|c| self.change(c, limits.for_minutes, value, at));
        match (left, changed) {
            (Some((a, x)), Some((b, y))) => {
                Some((if a.rank() >= b.rank() { a } else { b }, format!("{x}, {y}")))
            }
            (a, b) => a.or(b),
        }
    }

    fn time_left(&mut self, days: Pair, value: f64) -> Option<(ServiceState, String)> {
        let was = self.left.take();
        let pace = self.pace?;
        let left = (100.0 - value).max(0.0) / pace;
        let within = |level: Option<f64>, state: ServiceState| {
            let held = was.is_some_and(|w| w.rank() >= state.rank());
            level.is_some_and(|l| left < if held { l * RELIEF } else { l })
        };
        let state = if within(days.critical, ServiceState::Critical) {
            ServiceState::Critical
        } else if within(days.warning, ServiceState::Warning) {
            ServiceState::Warning
        } else {
            return None;
        };
        self.left = Some(state);
        Some((
            state,
            format!("full in about {} at the pace of the last days", time(left)),
        ))
    }

    fn change(&mut self, c: Change, minutes: u32, value: f64, at: i64) -> Option<(ServiceState, String)> {
        let base = match c.since {
            Since::Usual => self.usual,
            Since::Before => {
                self.recent.push_back((at, value));
                while self.recent.front().is_some_and(|(t, _)| at - t > BEFORE.end) {
                    self.recent.pop_front();
                }
                let then: Vec<f64> = self
                    .recent
                    .iter()
                    .filter(|(t, _)| BEFORE.contains(&(at - t)))
                    .map(|(_, v)| *v)
                    .collect();
                #[expect(clippy::cast_precision_loss, reason = "an hour of readings")]
                let n = then.len() as f64;
                (then.len() >= ENOUGH).then(|| then.iter().sum::<f64>() / n)
            }
        };
        // `part` of 1 is the whole change, half of it is well again.
        let far = |base: f64, part: f64| {
            let gone = |p: Option<f64>| p.map(|p| p / 100.0 * part);
            gone(c.drop_percent).is_some_and(|p| value <= base * (1.0 - p))
                || gone(c.rise_percent).is_some_and(|p| value >= base * (1.0 + p))
        };
        if let Some((since, base)) = self.changed
            && (at - since > NORMAL_AFTER || !far(base, 0.5))
        {
            self.changed = None;
        }
        // Next to nothing, everything is a great change.
        let base = base.filter(|b| *b > 0.01);
        if self.changed.is_none() {
            self.changed = base.filter(|b| far(*b, 1.0)).map(|b| (at, b));
        }
        let (since, base) = self.changed?;
        if at - since < i64::from(minutes) * 60 {
            return None;
        }
        let word = match c.since {
            Since::Usual => "usually",
            Since::Before => "before",
        };
        Some((ServiceState::Warning, format!("{word} {}", number(base))))
    }
}

/// How long a disk has room at the pace of the last week.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Filling {
    /// There is not enough history yet.
    NotKnown,
    /// It does not get fuller.
    No,
    /// Days until it is full.
    Days(f64),
}

/// The same pace as that of the checks, for a graph of percent.
pub async fn filling(
    conn: &mut PgConnection,
    host: i64,
    (metric, instance): (&str, &str),
    value: f64,
    at: i64,
) -> Result<Filling, StoreError> {
    let hour = at - at.rem_euclid(HOUR);
    let ids: Vec<i64> = metrics::find(conn, host, DEVICE, metric, instance)
        .await?
        .into_iter()
        .collect();
    let points = history(conn, &ids, hour - WEEK, hour, Resolution::Hour).await?;
    Ok(match pace(&points) {
        Some(pace) => Filling::Days((100.0 - value).max(0.0) / pace),
        None if enough(&points) => Filling::No,
        None => Filling::NotKnown,
    })
}

/// The highest of the graphs at each moment, oldest first.
async fn history(
    conn: &mut PgConnection,
    ids: &[i64],
    from: i64,
    to: i64,
    resolution: Resolution,
) -> Result<Vec<(i64, f64)>, StoreError> {
    let mut all = std::collections::BTreeMap::<i64, f64>::new();
    for id in ids {
        for b in metrics::read(conn, *id, from, to, resolution).await? {
            all.entry(b.at).and_modify(|v| *v = v.max(b.avg)).or_insert(b.avg);
        }
    }
    Ok(all.into_iter().collect())
}

/// Two things a check says, as one; the worse one is how it is.
pub fn with(
    (state, text): (ServiceState, String),
    more: Option<(ServiceState, String)>,
) -> (ServiceState, String) {
    match more {
        None => (state, text),
        Some((other, said)) => (
            if other.rank() > state.rank() { other } else { state },
            format!("{text}, {said}"),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn limits(json: &str) -> Limits {
        serde_json::from_str(json).expect("levels")
    }

    fn hours(n: i64, value: impl Fn(f64) -> f64) -> Vec<(i64, f64)> {
        #[expect(clippy::cast_precision_loss, reason = "few hours")]
        (0..n).map(|h| (h * HOUR, value(h as f64 / 24.0))).collect()
    }

    #[test]
    fn a_pace_is_what_goes_on() {
        let near = |got: Option<f64>, want: f64| got.is_some_and(|g| (g - want).abs() < 0.01);
        assert!(near(pace(&hours(7 * 24, |d| 50.0 + 3.0 * d)), 3.0));
        assert_eq!(pace(&hours(30, |d| 50.0 + 3.0 * d)), None, "too short");
        assert_eq!(pace(&hours(100, |_| 50.0)), None);
        assert_eq!(pace(&hours(100, |d| 50.0 - d)), None);
        // Something large was copied three days ago.
        let once = pace(&hours(7 * 24, |d| if d < 4.0 { 40.0 } else { 70.0 }));
        assert!(once.is_none(), "{once:?}");
    }

    #[test]
    fn a_disk_that_fills_up() {
        let l = limits(r#"{"full_in_days":{"warning":7,"critical":2}}"#);
        let mut p = Past {
            pace: Some(2.0),
            ..Past::default()
        };
        assert_eq!(p.judge(&l, "%", 80.0, 0), None);
        assert_eq!(
            p.judge(&l, "%", 88.0, 0),
            Some((
                ServiceState::Warning,
                "full in about 6 days at the pace of the last days".to_owned()
            ))
        );
        // It does not come and go around the level.
        assert_eq!(
            p.judge(&l, "%", 84.0, 0).map(|x| x.0),
            Some(ServiceState::Warning)
        );
        assert_eq!(p.judge(&l, "%", 78.0, 0), None);
        let (state, text) = p.judge(&l, "%", 97.0, 0).expect("bad");
        assert_eq!(state, ServiceState::Critical);
        assert!(text.contains("36 hours"), "{text}");
        assert_eq!(p.judge(&l, "C", 97.0, 0), None, "only a share fills up");
        p.pace = None;
        assert_eq!(p.judge(&l, "%", 97.0, 0), None);
    }

    #[test]
    fn half_of_what_it_was() {
        let l = limits(r#"{"change":{"drop_percent":50,"since":"before"},"for_minutes":5}"#);
        let mut p = Past::default();
        let mut now = 0;
        let mut poll = |v: f64, minutes: i64| {
            let mut last = None;
            for _ in 0..minutes {
                now += 60;
                last = p.judge(&l, "%", v, now);
            }
            last
        };
        assert_eq!(poll(40.0, 90), None);
        assert_eq!(poll(15.0, 3), None, "not yet for five minutes");
        let is = Some((ServiceState::Warning, "before 40".to_owned()));
        assert_eq!(poll(15.0, 5), is);
        assert_eq!(
            poll(15.0, 300),
            is,
            "it is compared with what was, not with itself"
        );
        assert_eq!(poll(25.0, 1), is, "not halfway back");
        assert_eq!(poll(32.0, 1), None);
        assert_eq!(poll(32.0, 90), None);
        assert!(poll(10.0, 10).is_some());
        assert_eq!(poll(10.0, 26 * 60), None, "after a day it is normal");
    }

    #[test]
    fn half_of_the_usual() {
        let l = limits(r#"{"change":{"drop_percent":50,"rise_percent":100,"since":"usual"}}"#);
        let mut p = Past::default();
        assert_eq!(p.judge(&l, "%", 1.0, 0), None, "nothing is usual yet");
        p.usual = Some(20.0);
        assert_eq!(p.judge(&l, "%", 21.0, 0), None);
        assert_eq!(
            p.judge(&l, "%", 9.0, 60).map(|x| x.1).as_deref(),
            Some("usually 20")
        );
        assert_eq!(p.judge(&l, "%", 20.0, 120), None);
        assert!(p.judge(&l, "%", 41.0, 180).is_some());
    }
}
