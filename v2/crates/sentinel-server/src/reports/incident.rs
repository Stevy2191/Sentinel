//! The report about one incident: from its problems, the hosts they cut off,
//! their timelines, the messages about them and one value to a page. Pure.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use sentinel_report::{Block, Cell, Document, Figure, Section, Tone};
use sentinel_store::reports::{CutOff, Entry, FollowUp, Incident, Told};
use serde::Serialize;
use utoipa::ToSchema;

use super::period::{Frame, cell, column, follow_ups, named, title};
use super::setup::Part;
use super::time::{Clock, counted, lasted, long_day};
use super::{Basis, cause_name, paper_look};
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

struct Paper<'a> {
    clock: &'a Clock,
    facts: &'a Facts,
    basis: &'a Basis,
    from: i64,
    to: i64,
    open: bool,
}

/// Puts the report together.
pub fn build(basis: &Basis, clock: &Clock, facts: &Facts, frame: Frame) -> Document {
    let paper = Paper::new(basis, clock, facts);
    let sections = basis
        .parts
        .iter()
        .filter(|p| p.on)
        .map(|p| Section {
            id: p.id.clone(),
            kind: p.kind.clone(),
            title: p.title.clone(),
            new_page: p.new_page,
            blocks: paper.part(p, &frame.words),
        })
        .collect();
    Document {
        title: frame.title,
        subtitle: format!("Incident report · {}", long_day(clock.day(paper.from))),
        about: frame.about,
        look: paper_look(&basis.look),
        sections,
    }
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
fn within_words(kind: &str) -> String {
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

    fn part(&self, p: &Part, words: &BTreeMap<String, String>) -> Vec<Block> {
        let nothing = |text: &str| {
            vec![Block::Nothing {
                text: text.to_owned(),
            }]
        };
        match p.kind.as_str() {
            "figures" => vec![Block::Figures {
                items: self.figures(),
            }],
            "summary" => vec![Block::Words {
                text: words.get(&p.id).cloned().unwrap_or_else(|| self.summary()),
            }],
            "cause" => vec![Block::Words {
                text: words.get(&p.id).cloned().unwrap_or_else(|| self.cause()),
            }],
            "text" => vec![Block::Words {
                text: p.text.clone().unwrap_or_default(),
            }],
            "affected" => self.affected(),
            "chart" => match &self.facts.chart {
                Some(c) => vec![self.chart(c)],
                None => nothing("Nothing was measured there at that time."),
            },
            "timeline" => {
                let rows: Vec<Vec<Cell>> = self
                    .lines()
                    .into_iter()
                    .filter(|l| !p.without.contains(&l.key))
                    .map(|l| {
                        let source = Cell {
                            text: l.source,
                            note: String::new(),
                            tone: Some(Tone::Quiet),
                        };
                        vec![cell(l.time), cell(l.text), source]
                    })
                    .collect();
                let columns = vec![
                    column("Time", 0, false),
                    column("What happened", 6, false),
                    column("Source", 2, false),
                ];
                vec![Block::Table { columns, rows }]
            }
            "told" => self.told(),
            "follow_ups" => follow_ups(self.facts.follow_ups.iter(), self.clock.day(self.facts.now)),
            _ => Vec::new(),
        }
    }

    /// Hosts cut off, each once, without those with a problem of their own here.
    fn cut_off(&self) -> Vec<&CutOff> {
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

    fn figures(&self) -> Vec<Figure> {
        let figure = |label: &str, value: String, note: String| Figure {
            label: label.to_owned(),
            value,
            note,
        };
        let down = self.facts.problems.iter().any(|p| p.down);
        let note = if self.open {
            format!("since {}, still open", self.when(self.from))
        } else {
            format!("{} to {}", self.when(self.from), self.when(self.to))
        };
        let mut out = vec![figure(
            if down { "Outage" } else { "Lasted" },
            lasted(self.to - self.from),
            note,
        )];
        out.push(match self.first_ack() {
            Some((at, p)) => figure(
                "Acknowledged after",
                lasted(at - self.from),
                p.acked_by.clone().unwrap_or_default(),
            ),
            None => figure("Acknowledged after", "–".to_owned(), "nobody did".to_owned()),
        });
        let cut = self.cut_off();
        if !cut.is_empty() {
            let kind = |c: &&CutOff| {
                let kind = self.facts.kinds.get(&c.host_id);
                kind.cloned().unwrap_or_else(|| "Other".to_owned())
            };
            out.push(figure(
                "Devices cut off",
                cut.len().to_string(),
                kinds(cut.iter().map(kind)),
            ));
        }
        let worst = sentinel_store::problem_list::SEVERITIES
            .iter()
            .find(|s| self.facts.problems.iter().any(|p| p.severity == **s));
        out.push(figure(
            "Severity",
            worst.map(|s| message::severity(s)).unwrap_or_default(),
            String::new(),
        ));
        out
    }

    /// What stands in the summary until a person writes one.
    fn summary(&self) -> String {
        let Some(first) = self.facts.problems.first() else {
            return String::new();
        };
        let day = self.clock.day(self.from).strftime("%B %-d").to_string();
        let mut out = format!("On {day} at {}: {}", self.clock.time(self.from), title(first));
        match self.facts.problems.len() - 1 {
            0 => {}
            n => out += &format!(", and {}", counted(n, "more problem")),
        }
        out += ".";
        let cut = self.cut_off().len();
        if cut > 0 {
            out += &format!(
                " Because of it, {} could not be reached.",
                counted(cut, "other device")
            );
        }
        if self.open {
            out += &format!(" It has lasted {} so far.", lasted(self.facts.now - self.from));
        } else {
            out += &format!(" It was over after {}.", lasted(self.to - self.from));
        }
        for fix in self.facts.problems.iter().filter_map(|p| p.fix.as_ref()).take(1) {
            out += &format!(" What fixed it: {}", message::text(fix, 2_000));
        }
        out
    }

    fn cause(&self) -> String {
        let said: BTreeSet<&str> = self
            .facts
            .problems
            .iter()
            .filter_map(|p| cause_name(p.cause.as_deref()))
            .collect();
        said.into_iter()
            .map(|c| format!("{c}."))
            .collect::<Vec<_>>()
            .join(" ")
    }

    fn affected(&self) -> Vec<Block> {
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
        let rows = sites
            .into_iter()
            .map(|(site, (devices, seconds))| {
                const MOST: usize = 25;
                let more = devices.len().saturating_sub(MOST);
                let mut text = devices.iter().take(MOST).cloned().collect::<Vec<_>>().join(", ");
                if more > 0 {
                    text += &format!(" and {more} more");
                }
                vec![named(site, ""), cell(text), cell(lasted(seconds))]
            })
            .collect();
        let columns = vec![
            column("Site", 2, false),
            column("Devices", 5, false),
            column("For", 0, true),
        ];
        vec![Block::Table { columns, rows }]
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
        for e in &self.facts.entries {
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
                        0 => title(p),
                        n => format!(
                            "{}; {} behind it could not be reached",
                            title(p),
                            counted(n, "device")
                        ),
                    }
                }
                "severity" => {
                    let to = e.detail.get("to").and_then(|v| v.as_str()).unwrap_or_default();
                    format!("{about}now {}", message::severity(to))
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
                "closed" => format!("{about}{}", with("Over".to_owned())),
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

    fn told(&self) -> Vec<Block> {
        // One row per person, kind and minute; `true`: it did not arrive.
        type By = BTreeSet<(String, bool)>;
        let mut rows: BTreeMap<(i64, &str, String), By> = BTreeMap::new();
        for t in self.facts.told.iter().filter(|t| t.kind != "repeat") {
            rows.entry((t.at / 60, t.kind.as_str(), message::line(&t.who, 80)))
                .or_default()
                .insert((t.channel.clone(), !t.sent));
        }
        if rows.is_empty() {
            return vec![Block::Nothing {
                text: "Nobody was told.".to_owned(),
            }];
        }
        let rows = rows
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
                vec![
                    cell(self.when(minute * 60)),
                    named(who, ""),
                    cell(by.join(", ")),
                    cell(what),
                ]
            })
            .collect();
        let columns = vec![
            column("Time", 0, false),
            column("Who", 3, false),
            column("How", 3, false),
            column("What", 2, false),
        ];
        vec![Block::Table { columns, rows }]
    }

    fn chart(&self, c: &Chart) -> Block {
        let length = (c.to - c.from).max(1) as f64;
        let place = |at: i64| ((at - c.from) as f64 / length).clamp(0.0, 1.0);
        let highest = c.points.iter().map(|p| p.1).fold(0.0, f64::max);
        let (scale, unit) = scaled(highest, &c.unit);
        let top = round_up(highest / scale);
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
        let mut ticks = vec![(0.0, self.when(c.from))];
        let (a, b) = (place(self.from), place(self.to));
        if a > 0.12 && a < 0.88 {
            ticks.push((a, self.when(self.from)));
        }
        if !self.open && b - a > 0.12 && b < 0.88 {
            ticks.push((b, self.when(self.to)));
        }
        ticks.push((1.0, self.when(c.to)));
        Block::Line {
            label: format!(
                "{}{}. The marked part is the incident.",
                c.name,
                if unit.is_empty() {
                    String::new()
                } else {
                    format!(", in {unit}")
                }
            ),
            points,
            top,
            top_text: figure(top),
            trouble: (a, b),
            ticks,
        }
    }
}

/// What to divide by, and the unit after that.
fn scaled(highest: f64, unit: &str) -> (f64, String) {
    let steps: &[(f64, &str)] = match unit {
        "bps" => &[(1e9, "Gb/s"), (1e6, "Mb/s"), (1e3, "kb/s"), (1.0, "b/s")],
        "B" | "bytes" => &[
            (1e12, "TB"),
            (1e9, "GB"),
            (1e6, "MB"),
            (1e3, "kB"),
            (1.0, "bytes"),
        ],
        _ => return (1.0, unit.to_owned()),
    };
    let step = steps.iter().find(|(n, _)| highest >= *n).or(steps.last());
    step.map_or((1.0, unit.to_owned()), |(n, u)| (*n, (*u).to_owned()))
}

/// The next round number: 1, 1.5, 2, 3, 4, 5, 6, 8 or 10 times a power of ten.
fn round_up(v: f64) -> f64 {
    if !v.is_finite() || v <= 0.0 {
        return 1.0;
    }
    let ten = 10f64.powf(v.log10().floor());
    let step = [1.0, 1.5, 2.0, 3.0, 4.0, 5.0, 6.0, 8.0, 10.0]
        .into_iter()
        .find(|s| s * ten >= v)
        .unwrap_or(10.0);
    step * ten
}

/// `1,500`, `0.15`.
fn figure(v: f64) -> String {
    if v >= 10.0 {
        super::time::thousands(v.round() as usize)
    } else {
        let text = format!("{v:.3}");
        text.trim_end_matches('0').trim_end_matches('.').to_owned()
    }
}

/// What a value is called.
pub fn value_name(service: &str, metric: &str, instance: &str) -> String {
    let name = match metric {
        "rtt_avg" => "Round trip".to_owned(),
        "loss" => "Packet loss".to_owned(),
        "port.in" => "Traffic in".to_owned(),
        "port.out" => "Traffic out".to_owned(),
        m => {
            let text = m.rsplit('.').next().unwrap_or(m).replace('_', " ");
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
