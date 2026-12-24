//! Reads `nagios.log` and its archives: when Nagios held something down.
//!
//! Only hard states count, as those are what Nagios tells people about.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::read::Input;

/// A host (`service` `None`) or a service, by its name in Nagios.
pub type Name = (String, Option<String>);

/// A time something was not OK. Times are Unix seconds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outage {
    /// What.
    pub name: Name,
    /// Since when, as far as the files say.
    pub from: i64,
    /// Until when; `None` while it lasts.
    pub to: Option<i64>,
    /// The worst it was: `DOWN`, `UNREACHABLE`, `WARNING`, `CRITICAL` or
    /// `UNKNOWN`.
    pub state: String,
    /// What the check said first.
    pub output: String,
    /// Nagios told someone.
    pub told: bool,
    /// It began while Nagios had downtime for it.
    pub downtime: bool,
}

/// What the files say.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Log {
    /// Outages, by when they began.
    pub outages: Vec<Outage>,
    /// Times Nagios was running and the files tell of it, in order.
    pub covered: Vec<(i64, i64)>,
    /// Everything they name.
    pub seen: BTreeSet<Name>,
    /// Names of files with nothing of Nagios in them.
    pub not_logs: Vec<String>,
}

/// Nagios writes something every hour, even when nothing happens. After a
/// longer silence a file is missing.
const SILENCE: i64 = 2 * 3_600;

/// One line that matters.
#[derive(Debug, Clone)]
enum Line {
    State {
        name: Name,
        state: String,
        hard: bool,
        output: String,
    },
    Told(Name),
    Downtime(Name, bool),
    Started,
    Stopped,
}

/// The parts of a line after its kind, at most `n`; the last keeps its `;`.
fn parts<const N: usize>(rest: &str) -> Option<[&str; N]> {
    let v: Vec<&str> = rest.splitn(N, ';').map(str::trim).collect();
    v.try_into().ok()
}

fn host(h: &str) -> Name {
    (h.to_owned(), None)
}

fn service(h: &str, s: &str) -> Name {
    (h.to_owned(), Some(s.to_owned()))
}

fn line(text: &str) -> Option<Line> {
    if text.starts_with("Nagios ") && text.contains(" starting...") {
        return Some(Line::Started);
    }
    if text.contains("shutting down...") || text.starts_with("Successfully shutdown") {
        return Some(Line::Stopped);
    }
    let (kind, rest) = text.split_once(": ")?;
    match kind {
        "HOST ALERT" | "CURRENT HOST STATE" | "INITIAL HOST STATE" => {
            let [h, state, hard, _, output] = parts(rest)?;
            Some(Line::State {
                name: host(h),
                state: state.to_owned(),
                hard: hard == "HARD",
                output: output.to_owned(),
            })
        }
        "SERVICE ALERT" | "CURRENT SERVICE STATE" | "INITIAL SERVICE STATE" => {
            let [h, s, state, hard, _, output] = parts(rest)?;
            Some(Line::State {
                name: service(h, s),
                state: state.to_owned(),
                hard: hard == "HARD",
                output: output.to_owned(),
            })
        }
        // Acknowledgements and downtime are told too: `ACKNOWLEDGEMENT (DOWN)`.
        "HOST NOTIFICATION" => {
            let [_, h, state, ..] = parts::<4>(rest)?;
            (rank(state) > 0).then(|| Line::Told(host(h)))
        }
        "SERVICE NOTIFICATION" => {
            let [_, h, s, state, ..] = parts::<5>(rest)?;
            (rank(state) > 0).then(|| Line::Told(service(h, s)))
        }
        "HOST DOWNTIME ALERT" => {
            let [h, what, ..] = parts::<3>(rest)?;
            Some(Line::Downtime(host(h), what == "STARTED"))
        }
        "SERVICE DOWNTIME ALERT" => {
            let [h, s, what, ..] = parts::<4>(rest)?;
            Some(Line::Downtime(service(h, s), what == "STARTED"))
        }
        _ => None,
    }
}

/// How bad a state is; 0 for fine and for words that are no state.
fn rank(state: &str) -> u8 {
    match state {
        "WARNING" => 1,
        "UNKNOWN" => 2,
        "UNREACHABLE" => 3,
        "CRITICAL" | "DOWN" => 4,
        _ => 0,
    }
}

/// `[1766534400] rest`.
fn stamped(text: &str) -> Option<(i64, &str)> {
    let (at, rest) = text
        .trim_start_matches('\u{feff}')
        .trim()
        .strip_prefix('[')?
        .split_once(']')?;
    Some((at.parse().ok()?, rest.trim()))
}

/// Joins times that touch or have less than `gap` between them.
fn join(mut times: Vec<(i64, i64)>, gap: i64) -> Vec<(i64, i64)> {
    times.sort_unstable();
    let mut out: Vec<(i64, i64)> = Vec::new();
    for (from, to) in times {
        match out.last_mut() {
            Some(last) if from <= last.1 + gap => last.1 = last.1.max(to),
            _ => out.push((from, to)),
        }
    }
    out
}

/// Reads the files, in any order.
pub fn read(files: &[Input<'_>]) -> Log {
    let mut log = Log::default();
    let mut lines = Vec::new();
    let mut spans = Vec::new();
    for file in files {
        let mut stamps: Vec<(i64, i64)> = Vec::new();
        for (at, text) in file.text.lines().filter_map(stamped) {
            stamps.push((at, at));
            if let Some(l) = line(text) {
                lines.push((at, l));
            }
        }
        if stamps.is_empty() && !file.text.trim().is_empty() {
            log.not_logs.push(file.name.to_owned());
        }
        spans.extend(join(stamps, SILENCE));
    }
    // Stable: lines of one second stay in the order they were written.
    lines.sort_by_key(|(at, _)| *at);

    let mut open: BTreeMap<Name, Outage> = BTreeMap::new();
    let mut down: HashMap<Name, bool> = HashMap::new();
    let mut stopped = None;
    let mut off = Vec::new();
    for (at, l) in lines {
        match l {
            Line::Started => {
                if let Some(since) = stopped.take() {
                    off.push((since, at));
                }
            }
            Line::Stopped => stopped = stopped.or(Some(at)),
            Line::Told(name) => {
                if let Some(o) = open.get_mut(&name) {
                    o.told = true;
                }
                log.seen.insert(name);
            }
            Line::Downtime(name, on) => {
                down.insert(name, on);
            }
            Line::State {
                name,
                state,
                hard,
                output,
            } => {
                log.seen.insert(name.clone());
                if !hard {
                    continue;
                }
                if rank(&state) == 0 {
                    if let Some(mut o) = open.remove(&name) {
                        o.to = Some(at);
                        log.outages.push(o);
                    }
                    continue;
                }
                let of_host = (name.0.clone(), None);
                let downtime = [&name, &of_host].iter().any(|n| down.get(*n) == Some(&true));
                let o = open.entry(name.clone()).or_insert_with(|| Outage {
                    name,
                    from: at,
                    to: None,
                    state: state.clone(),
                    output,
                    told: false,
                    downtime,
                });
                if rank(&state) > rank(&o.state) {
                    o.state = state;
                }
            }
        }
    }
    if let Some(since) = stopped {
        off.push((since, i64::MAX));
    }
    log.outages.extend(open.into_values());
    log.outages
        .sort_by(|a, b| (a.from, &a.name).cmp(&(b.from, &b.name)));
    log.covered = without(join(spans, SILENCE), &off);
    log
}

/// Takes times (in order) out of others.
pub fn without(times: Vec<(i64, i64)>, out: &[(i64, i64)]) -> Vec<(i64, i64)> {
    let mut left = times;
    for (from, to) in out {
        left = left
            .into_iter()
            .flat_map(|(a, b)| {
                if *to <= a || *from >= b {
                    vec![(a, b)]
                } else {
                    [(a, *from), (*to, b)]
                        .into_iter()
                        .filter(|(x, y)| x < y)
                        .collect()
                }
            })
            .collect();
    }
    left
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(text: &str) -> Log {
        read(&[Input {
            name: "nagios.log",
            text,
        }])
    }

    #[test]
    fn hard_states_make_outages() {
        let log = one("[1000] CURRENT HOST STATE: web-01;UP;HARD;1;PING OK\n\
             [1000] CURRENT SERVICE STATE: web-01;SSH;OK;HARD;1;fine\n\
             [1100] SERVICE ALERT: web-01;SSH;WARNING;SOFT;1;slow\n\
             [1160] SERVICE ALERT: web-01;SSH;WARNING;HARD;3;slow; very\n\
             [1160] SERVICE NOTIFICATION: sam;web-01;SSH;WARNING;notify-by-email;slow; very\n\
             [1200] SERVICE ALERT: web-01;SSH;CRITICAL;HARD;3;gone\n\
             [1300] SERVICE ALERT: web-01;SSH;OK;HARD;3;fine\n\
             [1400] HOST ALERT: web-01;DOWN;SOFT;1;lost\n\
             [1450] HOST ALERT: web-01;UP;SOFT;2;back\n\
             [1500] HOST DOWNTIME ALERT: web-01;STARTED; Host has entered a period of scheduled downtime\n\
             [1510] HOST ALERT: web-01;DOWN;HARD;5;lost\n");
        assert_eq!(log.outages.len(), 2, "{:?}", log.outages);
        let ssh = &log.outages[0];
        assert_eq!(
            (ssh.from, ssh.to, ssh.state.as_str()),
            (1160, Some(1300), "CRITICAL")
        );
        assert_eq!(ssh.output, "slow; very");
        assert!(ssh.told && !ssh.downtime);
        let host = &log.outages[1];
        assert_eq!((host.from, host.to), (1510, None));
        assert!(host.downtime && !host.told);
        assert_eq!(log.covered, [(1000, 1510)]);
        assert_eq!(log.seen.len(), 2);
    }

    #[test]
    fn covered_leaves_out_missing_files_and_stops() {
        let day = 86_400;
        let quiet = |from: i64| {
            (0..24).fold(String::new(), |t, h| {
                t + &format!(
                    "[{}] Auto-save of retention data completed successfully.\n",
                    from + h * 3_600
                )
            })
        };
        let (a, b) = (quiet(0), quiet(3 * day));
        let stop = "[7200] Caught SIGTERM, shutting down...\n[7201] Successfully shutdown... (PID=1)\n[10800] Nagios 4.4.6 starting... (PID=2)\n";
        let log = read(&[
            Input { name: "b", text: &b },
            Input { name: "a", text: &a },
            Input {
                name: "stop",
                text: stop,
            },
            Input {
                name: "photo",
                text: "\u{1}\u{2}",
            },
        ]);
        assert_eq!(
            log.covered,
            [(0, 7200), (10_800, 23 * 3_600), (3 * day, 3 * day + 23 * 3_600)]
        );
        assert_eq!(log.not_logs, ["photo"]);
    }

    #[test]
    fn archives_overlap_without_harm() {
        let text = "[100] HOST ALERT: a;DOWN;HARD;1;x\n[200] HOST ALERT: a;UP;HARD;1;x\n";
        let log = read(&[Input { name: "1", text }, Input { name: "2", text }]);
        assert_eq!(log.outages.len(), 1);
    }
}
