//! The report about one incident: from its problems, the hosts they cut off,
//! their timelines, the messages about them and one value to a page. Pure.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use sentinel_report::{Block, Cell, Document, Figure, Limit, Section, Tone};
use sentinel_store::problem_list::SEVERITIES;
use sentinel_store::reports::{CutOff, Entry, FollowUp, Incident, Planned, Told};
use serde::Serialize;
use utoipa::ToSchema;

use super::period::{Frame, cell, column, follow_ups, named, title};
use super::reading::{Amount, read};
use super::setup::Part;
use super::time::{Clock, counted, lasted, long_day};
use super::unit::{amount, figure as number, round_up, scaled};
use super::{Basis, paper_look};
use crate::alerts::message;

/// The most points of a line.
const POINTS: usize = 240;

/// Everything a report about an incident is made from.
#[derive(Debug, Clone, Default)]
pub struct Facts {
    /// Now (Unix seconds).
    pub now: i64,
    /// Its problems, the oldest first.
    pub problems: Vec<Incident>,
    /// Hosts they cut off.
    pub cut_off: Vec<CutOff>,
    /// The sites of those.
    pub sites: HashMap<i64, String>,
    /// What each host is.
    pub kinds: HashMap<i64, String>,
    /// Timelines.
    pub entries: Vec<Entry>,
    /// Messages.
    pub told: Vec<Told>,
    /// Follow-ups.
    pub follow_ups: Vec<FollowUp>,
    /// The chart.
    pub chart: Option<Chart>,
    /// Whether each host answered all the time; those not known are left out.
    pub online: HashMap<i64, bool>,
    /// Problems that these came from.
    pub roots: Vec<Incident>,
    /// Other problems at the same site that began in the same minutes.
    pub around: Vec<Incident>,
    /// Planned work that was going on when it began.
    pub planned: Vec<Planned>,
    /// When the device that was down last started.
    pub started: Option<i64>,
}

/// A value around the incident.
#[derive(Debug, Clone, Default)]
pub struct Chart {
    /// Its name.
    pub name: String,
    /// Its unit.
    pub unit: String,
    /// From when to when (Unix seconds).
    pub from: i64,
    /// End.
    pub to: i64,
    /// Time and value.
    pub points: Vec<(i64, f64)>,
    /// The problem whose value it is; `None` for another one that a person
    /// chose.
    pub of: Option<i64>,
    /// The value in the weeks before, where that says something.
    pub before: Vec<(i64, f64)>,
}

impl Chart {
    /// Whether this is an amount of what the chart shows.
    pub fn measures(&self, a: &Amount) -> bool {
        a.unit.trim_start_matches('°') == self.unit.trim().trim_start_matches('°')
    }
}

/// An entry that a timeline can have, for choosing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[schema(as = ReportEntry)]
pub struct Line {
    /// Names it in `without`.
    pub key: String,
    /// When (Unix seconds).
    pub at: i64,
    /// When, in words.
    pub time: String,
    /// What happened.
    pub text: String,
    /// Who says so.
    pub source: String,
}

/// From when to when something was wrong (Unix seconds); now, if it still is.
pub fn bounds(f: &Facts) -> (i64, i64) {
    let from = f.problems.iter().map(|p| p.from).min().unwrap_or(f.now);
    let to = f
        .problems
        .iter()
        .map(|p| p.to.unwrap_or(f.now))
        .max()
        .unwrap_or(f.now);
    (from, to.max(from))
}

/// A report while it is put together.
pub(super) struct Paper<'a> {
    pub(super) clock: &'a Clock,
    pub(super) facts: &'a Facts,
    basis: &'a Basis,
    pub(super) from: i64,
    pub(super) to: i64,
    pub(super) open: bool,
}

/// What names the rows of each part, so that people can change them one by
/// one: what a row is about, not its place.
pub type Keys = BTreeMap<String, Vec<String>>;

/// Puts the report together.
pub fn build(basis: &Basis, clock: &Clock, facts: &Facts, frame: Frame) -> (Document, Keys) {
    let paper = Paper::new(basis, clock, facts);
    let mut keys = Keys::new();
    let sections = basis
        .parts
        .iter()
        .filter(|p| p.on)
        .map(|p| Section {
            id: p.id.clone(),
            kind: p.kind.clone(),
            title: p.title.clone(),
            new_page: p.new_page,
            blocks: {
                let (blocks, rows) = paper.part(p, &frame.words);
                keys.insert(p.id.clone(), rows);
                blocks
            },
        })
        .collect();
    let paper = Document {
        title: frame.title,
        subtitle: format!("Incident report · {}", long_day(clock.day(paper.from))),
        about: frame.about,
        look: paper_look(&basis.look),
        sections,
    };
    (paper, keys)
}

/// Everything a timeline can have.
pub fn lines(basis: &Basis, clock: &Clock, facts: &Facts) -> Vec<Line> {
    Paper::new(basis, clock, facts).lines()
}

/// `4 switches, 6 access points`: the kinds with the most first.
fn kinds(names: impl Iterator<Item = String>) -> String {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for n in names {
        *counts.entry(n).or_default() += 1;
    }
    let mut counts: Vec<_> = counts.into_iter().collect();
    counts.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    let more = counts.len() > 4;
    counts.truncate(if more { 3 } else { 4 });
    let mut out: Vec<String> = counts
        .into_iter()
        .map(|(kind, n)| counted(n, &within_words(&kind)))
        .collect();
    if more {
        out.push("others".to_owned());
    }
    out.join(", ")
}

/// `Access switch` as it stands in a sentence; `UPS` stays.
pub(super) fn within_words(kind: &str) -> String {
    let mut c = kind.chars();
    match (c.next(), c.next()) {
        (Some(a), Some(b)) if b.is_lowercase() => a.to_lowercase().chain(kind.chars().skip(1)).collect(),
        _ => kind.to_owned(),
    }
}

/// `J. Rivera, A. Morgan and 3 more`.
fn names(all: &BTreeSet<String>, most: usize) -> String {
    let listed: Vec<&str> = all.iter().take(most).map(String::as_str).collect();
    match (all.len().saturating_sub(most), listed.as_slice()) {
        (0, [one]) => (*one).to_owned(),
        (0, [rest @ .., last]) => format!("{} and {last}", rest.join(", ")),
        (n, l) => format!("{} and {n} more", l.join(", ")),
    }
}

impl<'a> Paper<'a> {
    fn new(basis: &'a Basis, clock: &'a Clock, facts: &'a Facts) -> Self {
        let (from, to) = bounds(facts);
        Self {
            clock,
            facts,
            basis,
            from,
            to,
            open: facts.problems.iter().any(|p| p.to.is_none()),
        }
    }

    /// The time, with the day when the incident went past midnight.
    fn when(&self, at: i64) -> String {
        if self.clock.day(self.from) == self.clock.day(self.to)
            && self.clock.day(at) == self.clock.day(self.from)
        {
            self.clock.time(at)
        } else {
            self.clock.moment(at)
        }
    }

    /// What a part shows, and what names its rows.
    fn part(&self, p: &Part, words: &BTreeMap<String, String>) -> (Vec<Block>, Vec<String>) {
        let text = |own: String| {
            let text = words.get(&p.id).cloned().unwrap_or(own);
            (vec![Block::Words { text }], Vec::new())
        };
        match p.kind.as_str() {
            "figures" => {
                let (keys, items) = self.figures().into_iter().unzip();
                (vec![Block::Figures { items }], keys)
            }
            "summary" => text(self.summary()),
            "cause" => text(self.cause()),
            "text" => (
                vec![Block::Words {
                    text: p.text.clone().unwrap_or_default(),
                }],
                Vec::new(),
            ),
            "affected" => self.affected(),
            "chart" => {
                let block = match &self.facts.chart {
                    Some(c) => self.chart(c),
                    None => Block::Nothing {
                        text: "Sentinel has no numbers that show this. Choose a value to draw one."
                            .to_owned(),
                    },
                };
                (vec![block], Vec::new())
            }
            "timeline" => {
                let (keys, rows) = self
                    .lines()
                    .into_iter()
                    .map(|l| {
                        let source = Cell {
                            text: l.source,
                            note: String::new(),
                            tone: Some(Tone::Quiet),
                        };
                        (l.key, vec![cell(l.time), cell(l.text), source])
                    })
                    .unzip();
                let columns = vec![
                    column("Time", 0, false),
                    column("What happened", 6, false),
                    column("Source", 2, false),
                ];
                (vec![Block::Table { columns, rows }], keys)
            }
            "told" => self.told(p),
            "follow_ups" => (
                follow_ups(self.facts.follow_ups.iter(), self.clock.day(self.facts.now)),
                Vec::new(),
            ),
            _ => (Vec::new(), Vec::new()),
        }
    }

    /// Hosts cut off, each once, without those with a problem of their own here.
    pub(super) fn cut_off(&self) -> Vec<&CutOff> {
        let mut seen: BTreeSet<i64> = self
            .facts
            .problems
            .iter()
            .filter(|p| p.service.is_empty())
            .map(|p| p.host_id)
            .collect();
        self.facts
            .cut_off
            .iter()
            .filter(|c| seen.insert(c.host_id))
            .collect()
    }

    fn first_ack(&self) -> Option<(i64, &Incident)> {
        self.facts
            .problems
            .iter()
            .filter_map(|p| p.acked_at.map(|a| (a, p)))
            .min_by_key(|(a, _)| *a)
    }

    /// The large figures, each with its key.
    fn figures(&self) -> Vec<(String, Figure)> {
        let figure = |key: &str, label: &str, value: String, note: String| {
            let figure = Figure {
                label: label.to_owned(),
                value,
                note,
            };
            (key.to_owned(), figure)
        };
        let down = self.facts.problems.iter().any(|p| p.down);
        let note = if self.open {
            format!("since {}, still open", self.when(self.from))
        } else {
            format!("{} to {}", self.when(self.from), self.when(self.to))
        };
        let mut out = vec![figure(
            "lasted",
            if down { "Outage" } else { "Lasted" },
            lasted(self.to - self.from),
            note,
        )];
        out.extend(
            self.furthest()
                .map(|(label, value, note)| figure("value", label, value, note)),
        );
        out.push(match self.first_ack() {
            Some((at, p)) => figure(
                "acked",
                "Acknowledged after",
                lasted(at - self.from),
                p.acked_by.clone().unwrap_or_default(),
            ),
            None => figure(
                "acked",
                "Acknowledged after",
                "–".to_owned(),
                "nobody did".to_owned(),
            ),
        });
        let cut = self.cut_off();
        if !cut.is_empty() {
            let kind = |c: &&CutOff| {
                let kind = self.facts.kinds.get(&c.host_id);
                kind.cloned().unwrap_or_else(|| "Other".to_owned())
            };
            out.push(figure(
                "cut",
                "Devices cut off",
                cut.len().to_string(),
                kinds(cut.iter().map(kind)),
            ));
        }
        let (highest, last) = self.severities();
        out.push(if highest == last {
            figure("severity", "Severity", message::severity(highest), String::new())
        } else {
            let note = format!(
                "{} {}",
                if self.open { "now" } else { "at the end" },
                message::severity(last)
            );
            figure("severity", "Highest severity", message::severity(highest), note)
        });
        out
    }

    /// The highest severity there was, and the one it has or ended with.
    fn severities(&self) -> (&str, &str) {
        let last = self.facts.problems.iter().map(|p| p.severity.as_str());
        let of = |e: &'a Entry, key: &str| e.detail.get(key).and_then(|v| v.as_str());
        let ever = self
            .facts
            .entries
            .iter()
            .filter(|e| e.kind == "opened" || e.kind == "severity")
            .flat_map(|e| [of(e, "severity"), of(e, "from"), of(e, "to")])
            .flatten();
        let worst = |all: &mut dyn Iterator<Item = &'a str>| {
            all.filter_map(|s| SEVERITIES.iter().position(|x| *x == s))
                .min()
                .and_then(|at| SEVERITIES.get(at).copied())
                .unwrap_or_default()
        };
        (worst(&mut ever.chain(last.clone())), worst(&mut last.clone()))
    }

    /// How low or high a value went: label, value, and its limit.
    fn furthest(&self) -> Option<(&'static str, String, String)> {
        let p = self.lead()?;
        let first = self.first_reading(p).filter(|r| r.is.unit != "days")?;
        let limit = first.limit.as_ref()?;
        let chart = self
            .facts
            .chart
            .as_ref()
            .filter(|c| c.of == Some(p.id) && c.measures(&first.is));
        let pick = if first.below { f64::min } else { f64::max };
        let during = chart.and_then(|c| {
            let during = c
                .points
                .iter()
                .filter(|(at, _)| (self.from..=self.to).contains(at));
            Some(amount(during.map(|(_, v)| *v).reduce(pick)?, &c.unit))
        });
        Some((
            if first.below { "Lowest" } else { "Highest" },
            during.unwrap_or_else(|| first.is.shown.clone()),
            format!("limit {}", limit.shown),
        ))
    }

    fn affected(&self) -> (Vec<Block>, Vec<String>) {
        // By site: device names and how long.
        let mut sites: BTreeMap<String, (Vec<String>, i64)> = BTreeMap::new();
        let mut add = |site: Option<String>, name: String, from: i64, to: Option<i64>| {
            let row = sites
                .entry(site.unwrap_or_else(|| "No site".to_owned()))
                .or_default();
            if !row.0.contains(&name) {
                row.0.push(name);
            }
            row.1 = row.1.max(to.unwrap_or(self.facts.now) - from);
        };
        for p in &self.facts.problems {
            let name = match (&p.service, &p.trigger) {
                (s, t) if s.is_empty() && t.is_empty() => p.host.clone(),
                (s, t) => format!(
                    "{} ({})",
                    p.host,
                    message::line(if t.is_empty() { s } else { t }, 60)
                ),
            };
            add(p.site.clone(), name, p.from, p.to);
        }
        for c in self.cut_off() {
            let Some(p) = self.facts.problems.iter().find(|p| p.id == c.problem_id) else {
                continue;
            };
            add(
                self.facts.sites.get(&c.host_id).cloned(),
                c.host.clone(),
                p.from,
                p.to,
            );
        }
        let (keys, rows) = sites
            .into_iter()
            .map(|(site, (devices, seconds))| {
                const MOST: usize = 25;
                let more = devices.len().saturating_sub(MOST);
                let mut text = devices.iter().take(MOST).cloned().collect::<Vec<_>>().join(", ");
                if more > 0 {
                    text += &format!(" and {more} more");
                }
                (
                    site.clone(),
                    vec![named(site, ""), cell(text), cell(lasted(seconds))],
                )
            })
            .unzip();
        let columns = vec![
            column("Site", 2, false),
            column("Devices", 5, false),
            column("For", 0, true),
        ];
        (vec![Block::Table { columns, rows }], keys)
    }

    fn lines(&self) -> Vec<Line> {
        let several = self.facts.problems.len() > 1;
        let of = |id: i64| self.facts.problems.iter().find(|p| p.id == id);
        let mut out: Vec<Line> = Vec::new();
        let mut push = |key: String, at: i64, text: String, source: &str| {
            out.push(Line {
                key,
                at,
                time: self.when(at),
                text,
                source: source.to_owned(),
            });
        };
        let entries = settled(&self.facts.entries);
        for e in &entries {
            let Some(p) = of(e.problem_id) else { continue };
            let about = if several {
                format!("{}: ", title(p))
            } else {
                String::new()
            };
            let who = e.actor.as_deref().unwrap_or("Sentinel");
            let said = message::text(&e.text, 1_000);
            let with = |what: String| {
                if said.is_empty() {
                    what
                } else {
                    format!("{what}: {said}")
                }
            };
            let mut source = "Sentinel";
            let text = match e.kind.as_str() {
                "opened" => {
                    let cut = self.facts.cut_off.iter().filter(|c| c.problem_id == p.id).count();
                    match cut {
                        0 => self.happened(p, None),
                        n => format!(
                            "{}; {} behind it could not be reached",
                            self.happened(p, None),
                            counted(n, "device")
                        ),
                    }
                }
                "severity" => {
                    let of = |key: &str| {
                        let s = e.detail.get(key).and_then(|v| v.as_str());
                        message::severity(s.unwrap_or_default())
                    };
                    let (from, to) = (of("from"), of("to"));
                    let what = match &e.actor {
                        Some(who) => format!("{who} changed the severity from {from} to {to}"),
                        None => format!("Severity changed from {from} to {to}"),
                    };
                    // What it was at then says why.
                    match read(&e.text) {
                        Some(r) => format!("{about}{what}, at {}", r.is.shown),
                        None => format!("{about}{what}"),
                    }
                }
                "acknowledged" => format!("{about}{}", with(format!("{who} acknowledged it"))),
                "unacknowledged" => format!("{about}{who} gave it back"),
                "comment" => {
                    source = who;
                    let fixed = e.detail.get("fixed").and_then(serde_json::Value::as_bool) == Some(true);
                    format!("{about}{}{said}", if fixed { "Fixed: " } else { "" })
                }
                "ticket" => match e.detail.get("ticket").and_then(|v| v.as_str()) {
                    Some(t) => format!("{about}ticket {}", message::line(t, 100)),
                    None => continue,
                },
                "closed" => match read(&e.text) {
                    Some(r) => format!("{about}Over, at {}", r.is.shown),
                    None => format!("{about}{}", with("Over".to_owned())),
                },
                _ => continue,
            };
            push(format!("e{}", e.id), e.at, text, source);
        }
        // Everybody who was told in the same minute is one line.
        let mut told: BTreeMap<(i64, bool), (BTreeSet<String>, BTreeSet<String>)> = BTreeMap::new();
        for t in self
            .facts
            .told
            .iter()
            .filter(|t| t.sent && t.kind != "repeat" && t.kind != "update")
        {
            let row = told.entry((t.at / 60, t.kind == "recovery")).or_default();
            row.0.insert(message::line(&t.who, 80));
            row.1.insert(t.channel.clone());
        }
        for ((minute, over), (who, by)) in told {
            let text = format!(
                "{}: {} ({})",
                if over { "Told that it is over" } else { "Told" },
                names(&who, 5),
                names(&by, 5)
            );
            push(
                format!("t{minute}{}", if over { "o" } else { "" }),
                minute * 60,
                text,
                "Sentinel",
            );
        }
        for p in self.basis.parts.iter().filter(|p| p.kind == "timeline") {
            for (i, n) in p.notes.iter().enumerate() {
                if let Some(at) = self.clock.read(&n.at) {
                    push(format!("n{i}"), at, message::text(&n.text, 500), "");
                }
            }
        }
        // By the minute, as that is what is shown; Sentinel's own come first.
        out.sort_by_key(|l| (l.at / 60, l.key.starts_with('n')));
        out
    }

    fn told(&self, p: &Part) -> (Vec<Block>, Vec<String>) {
        // One row per person, kind and minute; `true`: it did not arrive.
        type By = BTreeSet<(String, bool)>;
        let mut rows: BTreeMap<(i64, &str, String), By> = BTreeMap::new();
        for t in self.facts.told.iter().filter(|t| t.kind != "repeat") {
            rows.entry((t.at / 60, t.kind.as_str(), message::line(&t.who, 80)))
                .or_default()
                .insert((t.channel.clone(), !t.sent));
        }
        if rows.is_empty() && p.added.is_empty() {
            let nobody = Block::Nothing {
                text: "Nobody was told.".to_owned(),
            };
            return (vec![nobody], Vec::new());
        }
        let (keys, rows) = rows
            .into_iter()
            .take(200)
            .map(|((minute, kind, who), by)| {
                let by: Vec<String> = by
                    .into_iter()
                    .map(|(c, failed)| {
                        if failed {
                            format!("{c} (did not arrive)")
                        } else {
                            c
                        }
                    })
                    .collect();
                let what = match kind {
                    "recovery" => "It is over",
                    "update" => "News",
                    _ => "It began",
                };
                let key = format!("{minute} {kind} {who}");
                let row = vec![
                    cell(self.when(minute * 60)),
                    named(who, ""),
                    cell(by.join(", ")),
                    cell(what),
                ];
                (key, row)
            })
            .unzip();
        let columns = vec![
            column("Time", 0, false),
            column("Who", 3, false),
            column("How", 3, false),
            column("What", 2, false),
        ];
        (vec![Block::Table { columns, rows }], keys)
    }

    fn chart(&self, c: &Chart) -> Block {
        let length = (c.to - c.from).max(1) as f64;
        let place = |at: i64| ((at - c.from) as f64 / length).clamp(0.0, 1.0);
        let limits = self.limits(c);
        let values = || c.points.iter().map(|p| p.1).chain(limits.iter().map(|l| l.value));
        let highest = values().fold(0.0, f64::max);
        let lowest = values().fold(0.0, f64::min);
        let (scale, unit) = scaled(highest.max(-lowest), &c.unit);
        // Light in a fiber is below zero all the time.
        let top = if highest > 0.0 || lowest == 0.0 {
            round_up(highest / scale)
        } else {
            0.0
        };
        let low = if lowest < 0.0 {
            -round_up(-lowest / scale)
        } else {
            0.0
        };
        // Average what is closer together than the line can show.
        let mut spots: BTreeMap<usize, (f64, usize)> = BTreeMap::new();
        for (at, value) in &c.points {
            let s = spots
                .entry((place(*at) * (POINTS - 1) as f64).round() as usize)
                .or_default();
            s.0 += value / scale;
            s.1 += 1;
        }
        let spots: Vec<(usize, f64)> = spots
            .into_iter()
            .map(|(k, (sum, n))| (k, sum / n as f64))
            .collect();
        // A gap is where much more time passed than usually between two.
        let mut steps: Vec<usize> = spots
            .windows(2)
            .filter_map(|w| Some(w.get(1)?.0 - w.first()?.0))
            .collect();
        steps.sort_unstable();
        let usual = steps.get(steps.len() / 2).copied().unwrap_or(1);
        let mut points = Vec::with_capacity(spots.len());
        let mut last: Option<usize> = None;
        for (k, v) in spots {
            let x = k as f64 / (POINTS - 1) as f64;
            if last.is_some_and(|l| k - l > usual * 3) {
                points.push((x, None));
            }
            points.push((x, Some(v)));
            last = Some(k);
        }
        // A chart can begin days before the incident.
        let one_day = self.clock.day(c.from) == self.clock.day(c.to);
        let when = |at: i64| {
            if one_day {
                self.clock.time(at)
            } else {
                self.clock.moment(at)
            }
        };
        let mut ticks = vec![(0.0, when(c.from))];
        let (a, b) = (place(self.from), place(self.to));
        if a > 0.12 && a < 0.88 {
            ticks.push((a, when(self.from)));
        }
        if !self.open && b - a > 0.12 && b < 0.88 {
            ticks.push((b, when(self.to)));
        }
        ticks.push((1.0, when(c.to)));
        Block::Line {
            label: Self::caption(&c.name, &unit, &limits),
            points,
            top,
            top_text: number(top),
            low,
            low_text: number(low),
            limits: limits
                .iter()
                .map(|l| Limit {
                    at: l.value / scale,
                    text: l.shown.clone(),
                })
                .collect(),
            trouble: (a, b),
            ticks,
        }
    }
}

/// Severities that changed more than once in a minute, as when a rule is
/// saved, say only where that led; back to the same is no change.
fn settled(all: &[Entry]) -> Vec<Entry> {
    let mut out: Vec<Entry> = Vec::with_capacity(all.len());
    for e in all {
        let before = out
            .iter_mut()
            .rev()
            .find(|o| o.problem_id == e.problem_id)
            .filter(|o| e.kind == "severity" && o.kind == "severity" && o.at / 60 == e.at / 60);
        match (before, e.detail.get("to")) {
            (Some(o), Some(to)) => {
                if let Some(detail) = o.detail.as_object_mut() {
                    detail.insert("to".to_owned(), to.clone());
                }
                o.text.clone_from(&e.text);
                o.actor.clone_from(&e.actor);
            }
            _ => out.push(e.clone()),
        }
    }
    out.retain(|e| e.kind != "severity" || e.detail.get("from") != e.detail.get("to"));
    out
}

/// What a value is called.
pub fn value_name(service: &str, metric: &str, instance: &str) -> String {
    let name = match metric {
        "rtt_avg" => "Round trip".to_owned(),
        "loss" => "Packet loss".to_owned(),
        "port.in" => "Traffic in".to_owned(),
        "port.out" => "Traffic out".to_owned(),
        // "Black toner" says it all.
        "supply_pct" if !instance.is_empty() => String::new(),
        m => {
            let text = m.rsplit('.').next().unwrap_or(m);
            let text = text.strip_suffix("_pct").unwrap_or(text).replace('_', " ");
            let mut c = text.chars();
            c.next()
                .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
                .unwrap_or_default()
        }
    };
    let own = if service == "@device" { "" } else { service };
    [own, instance, &name]
        .iter()
        .filter(|t| !t.is_empty())
        .map(|t| message::line(t, 80))
        .collect::<Vec<_>>()
        .join(": ")
}
