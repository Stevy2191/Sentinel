//! What a poll measured of a device: how each value is now, its range of
//! about a day (All data), and which ones are kept as graphs.

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, PoisonError};

use sentinel_store::device_values::{self as store, DEVICE, DeviceValue};
use sentinel_store::metrics::Kind;
use sentinel_store::{Store, StoreError};

use super::remember::SURE;
use crate::ingest::{CheckResult, Measured, Verdict};

/// A value that did not change is written this often, to show that it was
/// read (seconds).
const WRITE_EVERY: i64 = 600;
/// The range is kept in this many steps of [`STEP`] seconds: 21 to 24 hours.
const STEPS: usize = 8;
const STEP: i64 = 3 * 3600;
/// Longest text that is kept.
const MAX_TEXT: usize = 500;

/// A value read from a device.
#[derive(Debug, Clone, PartialEq)]
pub struct Reading {
    /// Which value, and what it is.
    pub measured: Measured,
    /// What people call it, when the metric alone does not say.
    pub label: String,
    /// It is kept as a graph, and not only as it is now.
    pub graph: bool,
}

impl Reading {
    /// A number that goes up and down.
    pub fn gauge(metric: &str, instance: impl Into<String>, unit: &str, value: f64) -> Self {
        Self {
            measured: Measured {
                metric: metric.to_owned(),
                instance: instance.into(),
                kind: Kind::Gauge,
                unit: unit.to_owned(),
                value: Some(value),
                text: None,
            },
            label: String::new(),
            graph: false,
        }
    }

    /// A word. It cannot be a graph.
    pub fn text(metric: &str, instance: impl Into<String>, text: &str) -> Self {
        Self {
            measured: Measured {
                metric: metric.to_owned(),
                instance: instance.into(),
                kind: Kind::Text,
                unit: String::new(),
                value: None,
                text: Some(text.chars().take(MAX_TEXT).collect()),
            },
            label: String::new(),
            graph: false,
        }
    }

    /// With a name for people.
    #[must_use]
    pub fn named(mut self, label: impl Into<String>) -> Self {
        self.label = label.into().chars().take(200).collect();
        self
    }

    /// Kept as a graph.
    #[must_use]
    pub fn graphed(mut self) -> Self {
        self.graph = true;
        self
    }
}

/// The part of a poll that is kept as graphs, for ingest.
pub fn graphs(host_id: i64, at: i64, readings: &[Reading]) -> Option<CheckResult> {
    let values: Vec<Measured> = readings
        .iter()
        .filter(|r| r.graph)
        .map(|r| r.measured.clone())
        .collect();
    (!values.is_empty()).then(|| CheckResult {
        host_id,
        service: DEVICE.to_owned(),
        at,
        verdict: Verdict::Values,
        output: String::new(),
        values,
        passive: false,
    })
}

/// A value between polls.
#[derive(Debug, Clone, Default)]
struct Track {
    value: Option<f64>,
    text: Option<String>,
    written: i64,
    /// How many reports in a row did not have it, though they had its list.
    missed: u32,
    /// Lowest and highest of each step, and the step's number.
    range: [Option<(i64, f64, f64)>; STEPS],
}

impl Track {
    fn seed(v: &DeviceValue) -> Self {
        let mut t = Self {
            value: v.value,
            text: v.text.clone(),
            written: v.at,
            missed: 0,
            range: Default::default(),
        };
        // When in the day they were is not kept: until a day later they
        // count as of the last time.
        if let (Some(low), Some(high)) = (v.low, v.high) {
            t.add(v.at, low);
            t.add(v.at, high);
        }
        t
    }

    fn add(&mut self, at: i64, value: f64) {
        let step = at.div_euclid(STEP);
        let slot = usize::try_from(step.rem_euclid(8)).unwrap_or(0) % STEPS;
        self.range[slot] = Some(match self.range[slot] {
            Some((s, low, high)) if s == step => (step, low.min(value), high.max(value)),
            _ => (step, value, value),
        });
    }

    fn range(&self, at: i64) -> (Option<f64>, Option<f64>) {
        let oldest = at.div_euclid(STEP) - 7;
        let live = self.range.iter().flatten().filter(|(s, ..)| *s >= oldest);
        live.fold(
            (None, None),
            |(low, high): (Option<f64>, Option<f64>), (_, l, h)| {
                (
                    Some(low.map_or(*l, |x| x.min(*l))),
                    Some(high.map_or(*h, |x| x.max(*h))),
                )
            },
        )
    }

    /// Takes a reading; returns what to write, if anything.
    fn take(&mut self, at: i64, r: &Reading) -> Option<DeviceValue> {
        let m = &r.measured;
        let value = m.value.filter(|v| v.is_finite());
        if value.is_none() && m.text.is_none() {
            return None;
        }
        if let Some(v) = value {
            self.add(at, v);
        }
        // Bits, not numbers: whether it is the same row.
        let same = self.value.map(f64::to_bits) == value.map(f64::to_bits) && self.text == m.text;
        if same && at - self.written < WRITE_EVERY && self.written != 0 {
            return None;
        }
        (self.value, self.text, self.written) = (value, m.text.clone(), at);
        let (low, high) = self.range(at);
        Some(DeviceValue {
            metric: m.metric.clone(),
            instance: m.instance.clone(),
            label: r.label.clone(),
            kind: m.kind.as_str().to_owned(),
            unit: m.unit.clone(),
            value,
            text: m.text.clone(),
            low,
            high,
            at,
        })
    }
}

type Tracks = HashMap<(String, String), Track>;

/// The values of every device.
#[derive(Default)]
pub struct Values(Mutex<HashMap<i64, Tracks>>);

impl Values {
    /// Keeps what a poll measured.
    pub async fn keep(
        &self,
        store: &Store,
        host: i64,
        at: i64,
        readings: &[Reading],
    ) -> Result<(), StoreError> {
        let mut conn = store.pool().acquire().await?;
        let known = self.lock().contains_key(&host);
        if !known {
            let seeded = store::list(&mut conn, host)
                .await?
                .iter()
                .map(|v| ((v.metric.clone(), v.instance.clone()), Track::seed(v)))
                .collect();
            self.lock().entry(host).or_insert(seeded);
        }
        let changed: Vec<DeviceValue> = {
            let mut all = self.lock();
            let tracks = all.entry(host).or_default();
            readings
                .iter()
                .filter_map(|r| {
                    let key = (r.measured.metric.clone(), r.measured.instance.clone());
                    tracks.entry(key).or_default().take(at, r)
                })
                .collect()
        };
        // Twice in one statement would fail; the last one counts.
        let mut once: HashMap<(&str, &str), &DeviceValue> = HashMap::with_capacity(changed.len());
        for v in &changed {
            once.insert((&v.metric, &v.instance), v);
        }
        let rows: Vec<DeviceValue> = once.into_values().cloned().collect();
        if !rows.is_empty()
            && let Err(e) = store::write(&mut conn, host, &rows).await
        {
            // Read what is there again the next time.
            self.lock().remove(&host);
            return Err(e);
        }
        Ok(())
    }

    /// Takes away what is not on a list of an agent any more, after a few
    /// reports as with checks: a service that was removed has no state. `list`
    /// says whether the readings have the whole list of this metric.
    pub async fn clear(
        &self,
        store: &Store,
        host: i64,
        readings: &[Reading],
        list: impl Fn(&str) -> bool,
    ) -> Result<(), StoreError> {
        let gone = self
            .lock()
            .get_mut(&host)
            .map(|tracks| missing(tracks, readings, list))
            .unwrap_or_default();
        if gone.is_empty() {
            return Ok(());
        }
        let mut conn = store.pool().acquire().await?;
        store::remove(&mut conn, host, &gone).await?;
        if let Some(tracks) = self.lock().get_mut(&host) {
            tracks.retain(|key, _| !gone.contains(key));
        }
        Ok(())
    }

    /// Forgets devices that are not polled any more.
    pub fn retain(&self, keep: impl Fn(i64) -> bool) {
        self.lock().retain(|h, _| keep(*h));
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<i64, Tracks>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Those on a list that so many reports in a row did not have.
fn missing(tracks: &mut Tracks, readings: &[Reading], list: impl Fn(&str) -> bool) -> Vec<(String, String)> {
    let there: HashSet<(&str, &str)> = readings
        .iter()
        .map(|r| (r.measured.metric.as_str(), r.measured.instance.as_str()))
        .collect();
    let mut gone = Vec::new();
    for (key, track) in tracks.iter_mut().filter(|((metric, _), _)| list(metric)) {
        if there.contains(&(key.0.as_str(), key.1.as_str())) {
            track.missed = 0;
            continue;
        }
        track.missed = track.missed.saturating_add(1);
        if track.missed >= SURE {
            gone.push(key.clone());
        }
    }
    gone
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOUR: i64 = 3600;

    fn gauge(v: f64) -> Reading {
        Reading::gauge("temperature", "1", "C", v)
    }

    #[test]
    fn a_range_is_about_a_day() {
        let mut t = Track::default();
        for (hours, v) in [(0, 40.0), (2, 90.0), (5, 41.0)] {
            t.take(1_000_000 * STEP + hours * HOUR, &gauge(v));
        }
        let at = |h: i64| t.range(1_000_000 * STEP + h * HOUR);
        assert_eq!(at(5), (Some(40.0), Some(90.0)));
        assert_eq!(at(23), (Some(40.0), Some(90.0)));
        assert_eq!(at(24), (Some(41.0), Some(41.0)), "the first step is over");
        assert_eq!(at(48), (None, None));
    }

    #[test]
    fn only_changes_are_written() {
        let mut t = Track::default();
        assert!(t.take(1000, &gauge(1.0)).is_some());
        assert!(t.take(1060, &gauge(1.0)).is_none());
        assert_eq!(
            t.take(1120, &gauge(2.0)).map(|v| (v.low, v.high)),
            Some((Some(1.0), Some(2.0)))
        );
        assert!(t.take(1120 + WRITE_EVERY, &gauge(2.0)).is_some(), "still read");
        assert!(t.take(9_000, &gauge(f64::NAN)).is_none());
        let word = Reading::text("status", "1", "up");
        assert_eq!(t.take(9_000, &word).and_then(|v| v.text).as_deref(), Some("up"));
    }

    #[test]
    fn what_left_a_list_is_gone_after_a_while() {
        let word = |metric: &str, name: &str| Reading::text(metric, name, "running");
        let (cron, old) = (word("service_state", "cron"), word("service_state", "old"));
        let mut tracks = Tracks::new();
        for r in [&cron, &old, &word("job_state", "sync")] {
            let key = (r.measured.metric.clone(), r.measured.instance.clone());
            tracks.entry(key).or_default().take(1000, r);
        }
        let list = |metric: &str| metric == "service_state";
        let mut left = |now: &[Reading]| missing(&mut tracks, now, list).len();
        let (both, one) = ([cron.clone(), old], [cron]);
        assert_eq!((left(&one), left(&one)), (0, 0));
        assert_eq!(left(&both), 0, "it is back, so the count starts again");
        assert_eq!((left(&one), left(&one), left(&one)), (0, 0, 1));
        // A report without the list says nothing about it.
        assert_eq!(missing(&mut tracks, &[], |_| false), []);
    }

    #[test]
    fn graphs_go_to_the_device() {
        let all = [gauge(1.0), gauge(2.0).graphed()];
        let r = graphs(7, 100, &all).expect("one graph");
        assert_eq!((r.service.as_str(), r.values.len()), (DEVICE, 1));
        assert_eq!(graphs(7, 100, &all[..1]), None);
    }
}
