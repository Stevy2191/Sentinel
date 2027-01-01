//! What a media server said, against its profile: what can be watched, and
//! what is a problem.

use sentinel_media::App;
use sentinel_profiles::format::{Limits, State};
use sentinel_profiles::library::Library;
use sentinel_state::ServiceState;
use sentinel_store::{Store, StoreError};

use crate::agents::checks::restarted;
use crate::devices::health::{self, Sample};
use crate::devices::remember::{self, Remembered};
use crate::devices::trend::Graph;
use crate::devices::uptime::long;
use crate::devices::values::Reading;
use crate::devices::wants;
use crate::ingest::Verdict;
use crate::scheduler::{DeviceCheck, DeviceSpec};

/// How long it has been up. It has no level: that it started again is what
/// counts.
const UPTIME: &str = "media_uptime";

/// How a kind of check that one round of requests answers speaks of itself.
#[derive(Debug, Clone, Copy)]
pub struct Words {
    /// The metrics that say how long something has been up.
    pub uptime: &'static [&'static str],
    /// A part did not come this time.
    pub unsure: &'static str,
    /// It is not there any more.
    pub gone: &'static str,
}

/// Those of a media server.
pub const MEDIA: Words = Words {
    uptime: &[UPTIME],
    unsure: "Not known: the media server did not say it this time.",
    gone: "The media server does not have this any more.",
};

/// The name of a check, and what it says.
pub type Judged = (String, Verdict, String);

/// What can be watched, with how it is now.
pub fn samples(library: &Library, app: App, readings: &[Reading]) -> Vec<Sample> {
    let Some(profile) = library.pick_media(app.as_str()) else {
        return Vec::new();
    };
    let checks = profile.checks.iter().filter(|(_, c)| c.media);
    checks
        .flat_map(|(id, c)| {
            let of = readings.iter().filter(|r| r.measured.metric == c.metric);
            of.map(move |r| Sample {
                value: r.measured.value,
                word: match (r.measured.text.as_deref(), r.measured.value) {
                    (Some(text), _) => Some(meaning(&c.metric, text)),
                    (_, Some(up)) if c.metric == UPTIME => Some((State::Ok, up_for(up))),
                    _ => None,
                },
                ..health::sample(id, c, &r.measured.instance)
            })
        })
        .collect()
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "seconds; far too many become the most"
)]
pub fn up_for(seconds: f64) -> String {
    format!("Up for {}", long(seconds.max(0.0) as i64))
}

/// What a word means, and how a check says it.
fn meaning(metric: &str, text: &str) -> (State, String) {
    let (state, said) = match (metric, text) {
        ("media_parts_down", "none") => (State::Ok, "The database and Redis answer"),
        ("media_parts_down", down) => return (State::Critical, format!("{down} does not answer")),
        ("media_restart_needed", "no") => (State::Ok, "No restart is needed"),
        ("media_restart_needed", "yes") => (State::Warning, "Changed settings wait for a restart"),
        ("media_node_state", "running" | "off" | "being emptied") => (State::Ok, text),
        ("media_node_state", "stopped") => (State::Critical, "it does not answer"),
        _ => (State::Unknown, text),
    };
    (state, said.to_owned())
}

/// The value that a check is about, with the levels of its own.
fn found<'a>(check: &DeviceCheck, samples: &'a [Sample]) -> Option<(&'a Sample, Option<Limits>)> {
    let (metric, instance) = wants(&check.params)?;
    let sample = samples
        .iter()
        .find(|s| (&s.metric, &s.instance) == (&metric, &instance))?;
    Some((sample, check.levels.get(&metric).copied()))
}

/// Reads what was before, for checks that compare with it.
pub async fn before(
    store: &Store,
    host: i64,
    device: &DeviceSpec,
    samples: &[Sample],
    mem: &mut Remembered,
    at: i64,
) -> Result<(), StoreError> {
    let mut conn = None;
    for check in &device.checks {
        let Some((sample, own)) = found(check, samples) else {
            continue;
        };
        let limits = sample.levels(own);
        let bad = mem.levels.get(&check.name).and_then(|m| m.level_state);
        let past = mem.past.entry(check.name.clone()).or_default();
        if !past.due(&limits, at) {
            continue;
        }
        let conn = match &mut conn {
            Some(conn) => conn,
            none => none.insert(store.pool().acquire().await?),
        };
        let graph = Graph {
            metrics: vec![sample.metric.clone()],
            instance: sample.instance.clone(),
            factor: 1.0,
        };
        past.read(
            conn,
            host,
            &graph,
            &limits,
            at,
            bad == Some(ServiceState::Warning),
        )
        .await?;
    }
    Ok(())
}

/// What it means for each check. `whole`: every part came, so what is not
/// there is gone.
pub fn judge(
    words: &Words,
    device: &DeviceSpec,
    samples: &[Sample],
    whole: bool,
    mem: &mut Remembered,
    at: i64,
) -> Vec<Judged> {
    let there = |name: &str| device.checks.iter().any(|c| c.name == name);
    mem.levels.retain(|name, _| there(name));
    mem.missing.retain(|name, _| there(name));
    mem.past.retain(|name, _| there(name));
    let one = |check: &DeviceCheck| {
        let name = check.name.as_str();
        let Some((sample, own)) = found(check, samples) else {
            if !whole {
                return Some((Verdict::Service(ServiceState::Unknown), words.unsure.to_owned()));
            }
            return remember::missed(&mut mem.missing, name).then(|| (Verdict::Gone, words.gone.to_owned()));
        };
        mem.missing.remove(name);
        if words.uptime.contains(&sample.metric.as_str()) {
            let (state, output) = restarted(sample.value.unwrap_or_default(), at);
            let verdict = match state {
                // They start again for updates all the time.
                ServiceState::Warning => Verdict::Notice,
                state => Verdict::Service(state),
            };
            return Some((verdict, output));
        }
        let levels = mem.levels.entry(name.to_owned()).or_default();
        let (state, output) = sample.judge(at, own, None, levels, mem.past.get_mut(name));
        Some((Verdict::Service(state), output))
    };
    let mut one = one;
    device
        .checks
        .iter()
        .filter_map(|c| one(c).map(|(verdict, output)| (c.name.clone(), verdict, output)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devices::{health_params, profiles};
    use sentinel_profiles::format::Recommend;

    fn readings() -> Vec<Reading> {
        vec![
            Reading::text("media_parts_down", "", "Redis"),
            Reading::gauge("media_storage_pct", "Media", "%", 98.0),
            Reading::gauge("media_errors", "", "", 3.0),
            Reading::text("media_node_state", "gpu-01", "running"),
            Reading::gauge("media_uptime", "", "s", 60.0),
            Reading::gauge("media_streams", "", "", 2.0),
            Reading::gauge("media_users", "", "", 6.0),
        ]
    }

    fn check(name: &str, metric: &str, instance: &str) -> DeviceCheck {
        DeviceCheck {
            name: name.to_owned(),
            params: health_params(metric, instance),
            levels: Default::default(),
        }
    }

    #[test]
    fn what_it_says_can_be_watched() {
        let all = samples(&profiles::current(), App::Silo, &readings());
        let names: Vec<(&str, Recommend)> = all.iter().map(|s| (s.name.as_str(), s.recommend)).collect();
        let up = all
            .iter()
            .find(|s| s.metric == UPTIME)
            .and_then(|s| s.word.clone());
        assert_eq!(up.map(|w| w.1).as_deref(), Some("Up for a minute"));
        assert_eq!(
            names,
            [
                ("Errors", Recommend::Watch),
                ("Node gpu-01", Recommend::Watch),
                ("Database and Redis", Recommend::Watch),
                ("Media server restarted", Recommend::Offer),
                ("Space Media", Recommend::Watch),
                ("Streams", Recommend::Graph),
            ]
        );
    }

    #[test]
    fn problems_are_named() {
        let all = samples(&profiles::current(), App::Silo, &readings());
        let device = DeviceSpec {
            checks: vec![
                check("Parts", "media_parts_down", ""),
                check("Space", "media_storage_pct", "Media"),
                check("Errors", "media_errors", ""),
                check("Restarted", "media_uptime", ""),
                check("Old disk", "media_storage_pct", "Media 2"),
            ],
            ..DeviceSpec::default()
        };
        let mut mem = Remembered::default();
        let service = Verdict::Service;
        let got = judge(&MEDIA, &device, &all, true, &mut mem, 1_000_000);
        let short: Vec<(&str, Verdict)> = got.iter().map(|(n, v, _)| (n.as_str(), *v)).collect();
        assert_eq!(
            short,
            [
                ("Parts", service(ServiceState::Critical)),
                ("Space", service(ServiceState::Critical)),
                ("Errors", service(ServiceState::Ok)),
                ("Restarted", Verdict::Notice),
            ]
        );
        assert_eq!(got[0].2, "Redis does not answer.");
        // It is gone when it is missing again and again, and not when a part
        // of the answer did not come.
        let old = |got: &[Judged]| got.iter().find(|j| j.0 == "Old disk").map(|j| j.1);
        let unsure = judge(&MEDIA, &device, &all, false, &mut mem, 1_000_060);
        assert_eq!(old(&unsure), Some(service(ServiceState::Unknown)));
        assert_eq!(
            old(&judge(&MEDIA, &device, &all, true, &mut mem, 1_000_120)),
            None
        );
        let gone = judge(&MEDIA, &device, &all, true, &mut mem, 1_000_180);
        assert_eq!(old(&gone), Some(Verdict::Gone));
    }

    #[test]
    fn words_have_a_meaning() {
        let is = |metric: &str, text: &str| meaning(metric, text).0;
        assert_eq!(is("media_parts_down", "none"), State::Ok);
        assert_eq!(is("media_restart_needed", "yes"), State::Warning);
        assert_eq!(is("media_node_state", "stopped"), State::Critical);
        assert_eq!(is("media_node_state", "off"), State::Ok);
        assert_eq!(is("media_node_state", "a new word"), State::Unknown);
    }
}
