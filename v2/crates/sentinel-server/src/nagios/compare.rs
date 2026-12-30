//! Nagios and Sentinel side by side: every time one of them found
//! something wrong and the other did not (phase 2, G2).
//!
//! [`compare`] is pure. Nothing is kept: the page sends the log, the server
//! answers.

use std::collections::{HashMap, HashSet};

use sentinel_nagios::Input;
use sentinel_nagios::log::{self, Log, Name, Outage};
use sentinel_store::nagios::{self as store, Trouble, Watched};
use sentinel_store::{Store, StoreError};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use super::plan::ImportFile;

/// Two outages are one when they come this close, and what happens this
/// close to where the log begins or ends is not judged: the two check at
/// different moments and need several tries.
const SLACK: i64 = 15 * 60;
/// Most rows in an answer.
const MAX_ROWS: usize = 10_000;

/// What to compare.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct CompareRequest {
    /// `nagios.log` and archives of it.
    pub files: Vec<ImportFile>,
    /// Only from this time on (Unix seconds).
    #[serde(default)]
    pub since: Option<i64>,
}

/// What came of it. Times are Unix seconds.
#[derive(Debug, Clone, Default, Serialize, ToSchema)]
pub struct CompareView {
    /// The times both were watching, as far as the files tell.
    pub covered: Vec<Span>,
    /// How many hosts and services were compared.
    pub compared: usize,
    /// Outages both found.
    pub both: usize,
    /// Outages only Nagios found.
    pub only_nagios: usize,
    /// Outages only Sentinel found.
    pub only_sentinel: usize,
    /// The outages, latest first; at most 10,000.
    pub rows: Vec<Row>,
    /// Hosts and services in the log that Sentinel does not check.
    pub missing: Vec<Missing>,
    /// Files with nothing of Nagios in them.
    pub not_logs: Vec<String>,
}

/// From and until.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
pub struct Span {
    /// From.
    pub from: i64,
    /// Until.
    pub to: i64,
}

/// Who found an outage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum FoundBy {
    /// Both.
    Both,
    /// Only Nagios.
    Nagios,
    /// Only Sentinel.
    Sentinel,
}

/// An outage.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct Row {
    /// Who found it.
    pub found_by: FoundBy,
    /// Host in Sentinel.
    pub host_id: i64,
    /// Its name.
    pub host: String,
    /// Service in Sentinel; null for the host itself.
    pub service_id: Option<i64>,
    /// Its name.
    pub service: Option<String>,
    /// What Nagios says of it.
    pub nagios: Option<Side>,
    /// What Sentinel says of it.
    pub sentinel: Option<Side>,
    /// The problem in Sentinel.
    pub problem_id: Option<i64>,
}

/// One side of an outage.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[schema(as = CompareSide)]
pub struct Side {
    /// Since.
    pub from: i64,
    /// Until; null while it lasts.
    pub to: Option<i64>,
    /// Nagios's state or Sentinel's severity.
    pub state: String,
    /// What the check said.
    pub output: String,
    /// People were told.
    pub told: bool,
    /// It was in downtime.
    pub downtime: bool,
}

/// Something in the log that Sentinel does not check.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct Missing {
    /// Host, as Nagios calls it.
    pub host: String,
    /// Service; null for the host itself.
    pub service: Option<String>,
    /// How often Nagios found it wrong.
    pub outages: usize,
}

fn lower(host: &str, service: Option<&str>) -> Name {
    (
        host.trim().to_lowercase(),
        service.map(|s| s.trim().to_lowercase()),
    )
}

/// Times one thing was watched by both.
fn windows(covered: &[(i64, i64)], since: i64, paused: &[(i64, i64)]) -> Vec<(i64, i64)> {
    let from = covered
        .iter()
        .filter(|(_, to)| *to > since)
        .map(|(from, to)| (*from.max(&since), *to))
        .collect();
    log::without(from, paused)
}

/// Whether an outage is far enough inside a window to say that the other
/// one missed it.
fn judged(windows: &[(i64, i64)], from: i64, to: Option<i64>) -> bool {
    let to = to.unwrap_or(i64::MAX);
    windows
        .iter()
        .any(|(a, b)| from <= b.saturating_sub(SLACK) && to >= a.saturating_add(SLACK))
}

/// Whether it touches a window at all.
fn touches(windows: &[(i64, i64)], from: i64, to: Option<i64>) -> bool {
    windows
        .iter()
        .any(|(a, b)| from <= *b && to.is_none_or(|t| t >= *a))
}

fn meet(o: &Outage, t: &Trouble) -> bool {
    o.from <= t.to.unwrap_or(i64::MAX).saturating_add(SLACK)
        && t.from <= o.to.unwrap_or(i64::MAX).saturating_add(SLACK)
}

/// Lays one beside the other.
pub fn compare(
    log: &Log,
    since: Option<i64>,
    watched: &[Watched],
    troubles: &[Trouble],
    pauses: &[(i64, i64, Option<i64>)],
) -> CompareView {
    let covered: Vec<(i64, i64)> = windows(&log.covered, since.unwrap_or(i64::MIN), &[]);
    let mut outages: HashMap<Name, Vec<&Outage>> = HashMap::new();
    for o in &log.outages {
        outages
            .entry(lower(&o.name.0, o.name.1.as_deref()))
            .or_default()
            .push(o);
    }
    let mut here: HashMap<(i64, String), Vec<&Trouble>> = HashMap::new();
    for t in troubles {
        here.entry((t.host_id, t.service.clone())).or_default().push(t);
    }
    let mut view = CompareView {
        covered: covered
            .iter()
            .map(|(from, to)| Span { from: *from, to: *to })
            .collect(),
        not_logs: log.not_logs.clone(),
        ..CompareView::default()
    };
    let seen: HashSet<Name> = log.seen.iter().map(|n| lower(&n.0, n.1.as_deref())).collect();
    let mut known = HashSet::new();
    for w in watched {
        let name = lower(&w.nagios_host, w.nagios_service.as_deref());
        // Two names in Nagios can be one host here; each is laid beside it.
        known.insert(name.clone());
        let paused: Vec<(i64, i64)> = pauses
            .iter()
            .filter(|(h, ..)| *h == w.host_id)
            .map(|(_, from, to)| (*from, to.unwrap_or(i64::MAX)))
            .collect();
        let windows = windows(&covered, w.since, &paused);
        if windows.is_empty() || !seen.contains(&name) {
            continue;
        }
        view.compared += 1;
        let theirs = outages.get(&name).map_or(&[][..], Vec::as_slice);
        let ours = here
            .get(&(w.host_id, w.service.clone().unwrap_or_default()))
            .map_or(&[][..], Vec::as_slice);
        let row = |found_by, o: Option<&Outage>, t: Option<&Trouble>| Row {
            found_by,
            host_id: w.host_id,
            host: w.host.clone(),
            service_id: w.service_id,
            service: w.service.clone(),
            nagios: o.map(|o| Side {
                from: o.from,
                to: o.to,
                state: o.state.clone(),
                output: o.output.clone(),
                told: o.told,
                downtime: o.downtime,
            }),
            sentinel: t.map(|t| Side {
                from: t.from,
                to: t.to,
                state: t.severity.clone(),
                output: t.output.clone(),
                told: t.told,
                downtime: t.downtime,
            }),
            problem_id: t.map(|t| t.id),
        };
        for o in theirs.iter().filter(|o| touches(&windows, o.from, o.to)) {
            let t = ours
                .iter()
                .filter(|t| meet(o, t))
                .min_by_key(|t| t.from.abs_diff(o.from));
            if let Some(t) = t {
                view.both += 1;
                view.rows.push(row(FoundBy::Both, Some(o), Some(t)));
            } else if judged(&windows, o.from, o.to) {
                view.only_nagios += 1;
                view.rows.push(row(FoundBy::Nagios, Some(o), None));
            }
        }
        for t in ours {
            if !theirs.iter().any(|o| meet(o, t)) && judged(&windows, t.from, t.to) {
                view.only_sentinel += 1;
                view.rows.push(row(FoundBy::Sentinel, None, Some(t)));
            }
        }
    }
    let when = |r: &Row| r.nagios.as_ref().or(r.sentinel.as_ref()).map(|s| s.from);
    view.rows
        .sort_by(|a, b| when(b).cmp(&when(a)).then_with(|| a.host.cmp(&b.host)));
    view.rows.truncate(MAX_ROWS);
    view.missing = log
        .seen
        .iter()
        .filter(|n| !known.contains(&lower(&n.0, n.1.as_deref())))
        .map(|n| Missing {
            host: n.0.clone(),
            service: n.1.clone(),
            outages: outages
                .get(&lower(&n.0, n.1.as_deref()))
                .into_iter()
                .flatten()
                .filter(|o| touches(&covered, o.from, o.to))
                .count(),
        })
        .collect();
    view.missing.sort_by_key(|m| std::cmp::Reverse(m.outages));
    view
}

/// [`compare`] with what is in the database.
pub async fn run(store_: &Store, request: CompareRequest) -> Result<CompareView, StoreError> {
    let since = request.since;
    let log = tokio::task::spawn_blocking(move || {
        let files: Vec<Input<'_>> = request
            .files
            .iter()
            .map(|f| Input {
                name: &f.name,
                text: &f.text,
            })
            .collect();
        log::read(&files)
    })
    .await
    .map_err(|e| StoreError::from(sqlx::Error::Io(std::io::Error::other(e))))?;
    let mut conn = store_.pool().acquire().await?;
    // Times in a file can be anything; the database takes years, not more.
    let within = |t: i64| t.clamp(0, 253_402_300_799);
    let from = log.covered.first().map_or(0, |c| c.0).max(since.unwrap_or(0));
    let to = log.covered.last().map_or(0, |c| c.1);
    let (from, to) = (
        within(from.saturating_sub(SLACK)),
        within(to.saturating_add(SLACK)),
    );
    let watched = store::watched(&mut conn).await?;
    let troubles = store::troubles(&mut conn, from, to).await?;
    let pauses = store::pauses(&mut conn, from, to).await?;
    drop(conn);
    tokio::task::spawn_blocking(move || compare(&log, since, &watched, &troubles, &pauses))
        .await
        .map_err(|e| StoreError::from(sqlx::Error::Io(std::io::Error::other(e))))
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: i64 = 86_400;

    fn outage(host: &str, from: i64, to: i64) -> Outage {
        Outage {
            name: (host.into(), None),
            from,
            to: Some(to),
            state: "DOWN".into(),
            output: "lost".into(),
            told: true,
            downtime: false,
        }
    }

    fn trouble(id: i64, host_id: i64, from: i64, to: i64) -> Trouble {
        Trouble {
            id,
            host_id,
            service: String::new(),
            severity: "high".into(),
            output: "no answer".into(),
            from,
            to: Some(to),
            told: true,
            downtime: false,
        }
    }

    fn host(id: i64, name: &str, nagios: &str, since: i64) -> Watched {
        Watched {
            host_id: id,
            host: name.into(),
            service_id: None,
            service: None,
            nagios_host: nagios.into(),
            nagios_service: None,
            since,
        }
    }

    fn log_of(outages: Vec<Outage>, more: &[&str]) -> Log {
        Log {
            seen: outages
                .iter()
                .map(|o| o.name.clone())
                .chain(more.iter().map(|h| ((*h).to_owned(), None)))
                .collect(),
            outages,
            covered: vec![(DAY, 3 * DAY)],
            not_logs: vec![],
        }
    }

    #[test]
    fn finds_what_only_one_saw() {
        let log = log_of(
            vec![
                outage("web", DAY + 10_000, DAY + 12_000),
                outage("web", 2 * DAY, 2 * DAY + 600),
                outage("gone", 2 * DAY, 2 * DAY + 600),
            ],
            &["db"],
        );
        let watched = [
            host(1, "web-01", "web", 0),
            host(2, "db", "DB", 0),
            host(3, "new", "new", 0),
        ];
        let troubles = [
            // The same outage, seen a little earlier.
            trouble(10, 1, DAY + 9_700, DAY + 11_900),
            trouble(11, 2, 2 * DAY, 2 * DAY + 60),
            // Not in Nagios at all, so not compared.
            trouble(12, 3, 2 * DAY, 2 * DAY + 60),
        ];
        let v = compare(&log, None, &watched, &troubles, &[]);
        assert_eq!((v.both, v.only_nagios, v.only_sentinel, v.compared), (1, 1, 1, 2));
        assert_eq!(v.rows[0].sentinel.is_some(), v.rows[0].problem_id.is_some());
        assert_eq!(v.missing.len(), 1);
        assert_eq!((v.missing[0].host.as_str(), v.missing[0].outages), ("gone", 1));
    }

    #[test]
    fn only_while_both_watched() {
        let at = 2 * DAY;
        let log = log_of(vec![outage("web", at, at + 600)], &[]);
        let run = |since: i64, pauses: &[(i64, i64, Option<i64>)], asked| {
            let v = compare(&log, asked, &[host(1, "web", "web", since)], &[], pauses);
            v.only_nagios
        };
        assert_eq!(run(0, &[], None), 1);
        // Added to Sentinel later, paused then, or before what was asked.
        assert_eq!(run(at + 2_000, &[], None), 0);
        assert_eq!(run(0, &[(1, at - 5_000, Some(at + 5_000))], None), 0);
        assert_eq!(run(0, &[], Some(at + 2_000)), 0);
        // Sentinel's problems outside the log say nothing.
        let v = compare(
            &log,
            None,
            &[host(1, "web", "web", 0)],
            &[trouble(1, 1, 4 * DAY, 4 * DAY + 60)],
            &[],
        );
        assert_eq!(v.only_sentinel, 0);
        // Nor does what begins just before the log ends.
        let late = log_of(vec![outage("web", 3 * DAY - 60, 3 * DAY)], &[]);
        assert_eq!(
            compare(&late, None, &[host(1, "web", "web", 0)], &[], &[]).only_nagios,
            0
        );
    }
}
