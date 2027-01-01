//! The report about a period: from the problems, the hours hosts were
//! watched, downtimes and follow-ups to a page. Pure.
//!
//! An incident belongs to every period in which it was open for a while, with
//! the part of its time that lies there.

use std::collections::{BTreeMap, HashMap};

use jiff::civil::Date;
use sentinel_report::{Bar, Block, Cell, Column, DayRow, Document, Fact, Figure, Section, Tone};
use sentinel_store::reports::{FollowUp, Incident, Planned};
use sentinel_store::uptime::Watch;

use super::setup::{Order, Part, Per, Show, severities};
use super::time::{Clock, Span, counted, lasted, short_day, thousands};
use super::{Basis, cause_name, paper_look};
use crate::alerts::message;

/// Rows of a table without a limit of its own.
const ROWS: usize = 500;
/// Marks in a row of days.
const MARKS: usize = 92;
/// The share of a day that a site may be down for a small mark.
const SHORT: f64 = 0.01;

/// Everything a report about a period is made from.
#[derive(Debug, Clone, Default)]
pub struct Facts {
    /// Now (Unix seconds).
    pub now: i64,
    /// Those that count, from the earliest period shown on, the oldest first.
    pub incidents: Vec<Incident>,
    /// What each host is.
    pub kinds: HashMap<i64, String>,
    /// How many hosts each problem cut off.
    pub cut_off: HashMap<i64, usize>,
    /// When hosts were watched and down.
    pub watch: Vec<Watch>,
    /// Downtimes.
    pub planned: Vec<Planned>,
    /// Follow-ups, open ones first.
    pub follow_ups: Vec<FollowUp>,
    /// Since when Sentinel knows anything (Unix seconds).
    pub since: i64,
    /// Where it looks, in words: `all sites`.
    pub places: String,
}

/// What stands around the parts.
#[derive(Debug, Clone, Default)]
pub struct Frame {
    /// Title.
    pub title: String,
    /// Small facts beside it.
    pub about: Vec<Fact>,
    /// What people wrote, by part.
    pub words: BTreeMap<String, String>,
}

/// An incident within one period.
struct In<'a> {
    of: &'a Incident,
    /// Seconds of it in the period.
    seconds: i64,
}

struct Paper<'a> {
    clock: &'a Clock,
    span: Span,
    facts: &'a Facts,
    /// Beside the period before, which Sentinel saw all of.
    compare: bool,
    now: Vec<In<'a>>,
    before: Vec<In<'a>>,
}

/// The site of something without one.
const NO_SITE: &str = "No site";

/// Puts the report together.
pub fn build(basis: &Basis, span: Span, clock: &Clock, facts: &Facts, frame: Frame) -> Document {
    let within = |s: Span| within(facts, clock, &s);
    let paper = Paper {
        clock,
        span,
        facts,
        compare: basis.compare && clock.start(span.before(1).from) >= facts.since,
        now: within(span),
        before: within(span.before(1)),
    };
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
        subtitle: format!("{} · {}", span.text(), covers(basis, &facts.places)),
        about: frame.about,
        look: paper_look(&basis.look),
        sections,
    }
}

/// `all sites · High and Disaster`.
pub fn covers(basis: &Basis, places: &str) -> String {
    let c = &basis.covers;
    let mut out = vec![places.to_owned()];
    match severities(&c.severity).as_slice() {
        [one] => out.push(message::severity(one)),
        [worst, second] => {
            out.push(format!(
                "{} and {}",
                message::severity(second),
                message::severity(worst)
            ));
        }
        all if all.len() < sentinel_store::problem_list::SEVERITIES.len() => {
            out.push(format!("{} and up", message::severity(&c.severity)));
        }
        _ => {}
    }
    if c.minutes > 0 {
        out.push(format!("{} or longer", lasted(i64::from(c.minutes) * 60)));
    }
    out.join(" · ")
}

fn within<'a>(facts: &'a Facts, clock: &Clock, span: &Span) -> Vec<In<'a>> {
    let (from, until) = clock.bounds(span);
    facts
        .incidents
        .iter()
        .filter(|i| i.from < until && i.to.is_none_or(|t| t > from))
        .map(|of| In {
            of,
            seconds: (of.to.unwrap_or(facts.now).min(until) - of.from.max(from)).max(0),
        })
        .collect()
}

/// Seconds that something was down.
fn outage(list: &[In<'_>]) -> i64 {
    list.iter().filter(|i| i.of.down).map(|i| i.seconds).sum()
}

fn average(times: impl Iterator<Item = i64>) -> Option<i64> {
    let (n, sum) = times.fold((0i64, 0i64), |(n, sum), t| (n + 1, sum + t));
    (n > 0).then(|| sum / n)
}

fn acknowledged(list: &[In<'_>]) -> Option<i64> {
    average(
        list.iter()
            .filter_map(|i| i.of.acked_at.map(|a| (a - i.of.from).max(0))),
    )
}

fn resolved(list: &[In<'_>]) -> Option<i64> {
    average(
        list.iter()
            .filter_map(|i| i.of.to.map(|t| (t - i.of.from).max(0))),
    )
}

/// The heading of an incident, as in alerts.
pub fn title(i: &Incident) -> String {
    message::title_of(&i.host, &i.service, &i.trigger, &i.output)
}

/// A cell.
pub fn cell(text: impl Into<String>) -> Cell {
    Cell {
        text: text.into(),
        ..Cell::default()
    }
}

/// The cell that names a row, with a smaller line below.
pub fn named(text: impl Into<String>, note: impl Into<String>) -> Cell {
    Cell {
        text: text.into(),
        note: note.into(),
        tone: Some(Tone::Strong),
    }
}

/// A column.
pub fn column(title: &str, share: u8, right: bool) -> Column {
    Column {
        title: title.to_owned(),
        share,
        right,
    }
}

fn nothing(text: &str) -> Vec<Block> {
    vec![Block::Nothing {
        text: text.to_owned(),
    }]
}

/// How much of some rows there is.
#[derive(Default, Clone, Copy)]
struct Sum {
    count: usize,
    outage: i64,
}

impl Paper<'_> {
    fn part(&self, p: &Part, words: &BTreeMap<String, String>) -> Vec<Block> {
        let most = p.most.map_or(ROWS, usize::from);
        match p.kind.as_str() {
            "figures" => vec![Block::Figures {
                items: self.figures(),
            }],
            "summary" => {
                let text = words.get(&p.id).cloned().unwrap_or_else(|| self.summary());
                vec![Block::Words { text }]
            }
            "text" => vec![Block::Words {
                text: p.text.clone().unwrap_or_default(),
            }],
            "trend" => self.trend(most),
            "by_site" => self.by(p, most, true, "Site", |i| {
                i.site.clone().unwrap_or_else(|| NO_SITE.to_owned())
            }),
            "by_category" => self.by(p, most, true, "Kind of device", |i| {
                self.facts
                    .kinds
                    .get(&i.host_id)
                    .cloned()
                    .unwrap_or_else(|| "Removed since".to_owned())
            }),
            "by_cause" if self.now.iter().all(|i| i.of.cause.is_none()) && !self.now.is_empty() => {
                nothing("No causes are set yet.")
            }
            "by_cause" => self.by(p, most, false, "Cause", |i| {
                cause_name(i.cause.as_deref()).unwrap_or("Not set").to_owned()
            }),
            "by_severity" => self.by(p, most, false, "Severity", |i| message::severity(&i.severity)),
            "incidents" => self.incidents(p, most),
            "availability" => self.availability(p),
            "often" => self.often(most),
            "downtimes" => self.downtimes(most),
            "follow_ups" => {
                let from = self.clock.start(self.span.from);
                let list = self
                    .facts
                    .follow_ups
                    .iter()
                    .filter(|f| f.done_at.is_none_or(|d| d >= from));
                follow_ups(list, self.clock.day(self.facts.now))
            }
            _ => Vec::new(),
        }
    }

    /// `November: 19`, when it is compared.
    fn compared(&self, value: Option<String>) -> Option<String> {
        let value = value.filter(|_| self.compare)?;
        Some(format!("{}: {value}", self.span.before(1).as_before()))
    }

    fn figures(&self) -> Vec<Figure> {
        let open = self.now.iter().filter(|i| i.of.to.is_none()).count();
        let figure = |label: &str, value: String, notes: [Option<String>; 2]| Figure {
            label: label.to_owned(),
            value,
            note: notes.into_iter().flatten().collect::<Vec<_>>().join(" · "),
        };
        let time = |t: Option<i64>| t.map_or_else(|| "–".to_owned(), lasted);
        let average = |t: Option<i64>| t.map(|_| "average".to_owned());
        let (acked, solved) = (acknowledged(&self.now), resolved(&self.now));
        vec![
            figure(
                "Incidents",
                thousands(self.now.len()),
                [
                    self.compared(Some(thousands(self.before.len()))),
                    (open > 0).then(|| format!("{} still open", thousands(open))),
                ],
            ),
            figure(
                "Total outage time",
                lasted(outage(&self.now)),
                [self.compared(Some(lasted(outage(&self.before)))), None],
            ),
            figure(
                "Time to acknowledge",
                time(acked),
                [
                    average(acked),
                    self.compared(acknowledged(&self.before).map(lasted)),
                ],
            ),
            figure(
                "Time to resolve",
                time(solved),
                [average(solved), self.compared(resolved(&self.before).map(lasted))],
            ),
        ]
    }

    /// What stands in the summary until a person writes one.
    fn summary(&self) -> String {
        let n = self.now.len();
        let mut out = if n == 0 {
            "There were no incidents".to_owned()
        } else {
            format!(
                "There {} {}",
                if n == 1 { "was" } else { "were" },
                counted(n, "incident")
            )
        };
        if self.compare {
            let was = self.before.len();
            let than = |word: &str, by: usize| format!(", {} {word} than in the time before", thousands(by));
            out += &match n.cmp(&was) {
                std::cmp::Ordering::Less => than("fewer", was - n),
                std::cmp::Ordering::Equal => ", as many as in the time before".to_owned(),
                std::cmp::Ordering::Greater => than("more", n - was),
            };
        }
        out += ".";
        let down = outage(&self.now);
        if down > 0 {
            out += &format!(" Outages lasted {} in all.", lasted(down));
        }
        let longest = self.now.iter().filter(|i| i.of.down).max_by_key(|i| i.seconds);
        if let Some(i) = longest.filter(|_| n > 1) {
            let site = i.of.site.as_ref().map(|s| format!(" at {s}")).unwrap_or_default();
            out += &format!(" The longest: {}{site}, {}.", title(i.of), lasted(i.seconds));
        }
        match self.now.iter().filter(|i| i.of.to.is_none()).count() {
            0 => {}
            1 if n == 1 => out += " It is still open.",
            1 => out += " One is still open.",
            open => out += &format!(" {} are still open.", thousands(open)),
        }
        out
    }

    fn trend(&self, most: usize) -> Vec<Block> {
        let most = i32::try_from(most.min(24)).unwrap_or(6);
        let items = (0..most)
            .rev()
            .map(|n| self.span.before(n))
            // Nothing is not the same as not there yet.
            .filter(|s| *s == self.span || self.clock.start(s.until) > self.facts.since)
            .map(|span| {
                let count = within(self.facts, self.clock, &span).len();
                Bar {
                    label: span.short(),
                    value: count as f64,
                    shown: thousands(count),
                }
            })
            .collect();
        vec![Block::Columns { items }]
    }

    /// Incidents by something: as long as their outages, or as many as they are.
    fn by(
        &self,
        p: &Part,
        most: usize,
        time: bool,
        what: &str,
        key: impl Fn(&Incident) -> String,
    ) -> Vec<Block> {
        if self.now.is_empty() {
            return nothing("No incidents.");
        }
        let sums = |list: &[In<'_>]| {
            let mut out: BTreeMap<String, Sum> = BTreeMap::new();
            for i in list {
                let s = out.entry(key(i.of)).or_default();
                s.count += 1;
                if i.of.down {
                    s.outage += i.seconds;
                }
            }
            out
        };
        let before = sums(&self.before);
        let mut rows: Vec<(String, Sum)> = sums(&self.now).into_iter().collect();
        // Severities keep their order; anything else goes by size.
        if p.kind == "by_severity" {
            let place = |name: &str| {
                sentinel_store::problem_list::SEVERITIES
                    .iter()
                    .position(|s| s.eq_ignore_ascii_case(name))
            };
            rows.sort_by_key(|(name, _)| place(name));
        } else if time {
            rows.sort_by_key(|(_, s)| std::cmp::Reverse((s.outage, s.count)));
        } else {
            rows.sort_by_key(|(_, s)| std::cmp::Reverse((s.count, s.outage)));
        }
        if rows.len() > most {
            let rest = rows.split_off(most.saturating_sub(1).max(1));
            let sum = rest.iter().fold(Sum::default(), |a, (_, b)| Sum {
                count: a.count + b.count,
                outage: a.outage + b.outage,
            });
            rows.push((format!("{} more", rest.len()), sum));
        }
        let timed = time && rows.iter().any(|(_, s)| s.outage > 0);
        let items = || {
            rows.iter()
                .map(|(name, s)| Bar {
                    label: name.clone(),
                    value: if timed { s.outage as f64 } else { s.count as f64 },
                    shown: if timed {
                        format!("{} · {}", lasted(s.outage), counted(s.count, "incident"))
                    } else {
                        thousands(s.count)
                    },
                })
                .collect()
        };
        match p.show.unwrap_or(Show::Bars) {
            Show::Bars => vec![Block::Bars { items: items() }],
            Show::Columns => {
                let mut items: Vec<Bar> = items();
                for (item, (_, s)) in items.iter_mut().zip(&rows) {
                    item.shown = if timed {
                        lasted(s.outage)
                    } else {
                        thousands(s.count)
                    };
                }
                vec![Block::Columns { items }]
            }
            Show::Table => {
                let mut columns = vec![
                    column(what, 4, false),
                    column("Incidents", 0, true),
                    column("Outage time", 0, true),
                ];
                let compared = self.compare;
                if compared {
                    columns.push(column(&self.span.before(1).as_before(), 0, true));
                }
                let rows = rows
                    .iter()
                    .map(|(name, s)| {
                        let mut row = vec![
                            named(name.clone(), ""),
                            cell(thousands(s.count)),
                            cell(lasted(s.outage)),
                        ];
                        if compared {
                            row.push(cell(before.get(name).map_or_else(
                                || "–".to_owned(),
                                |b| {
                                    if time {
                                        lasted(b.outage)
                                    } else {
                                        thousands(b.count)
                                    }
                                },
                            )));
                        }
                        row
                    })
                    .collect();
                vec![Block::Table { columns, rows }]
            }
        }
    }

    fn incidents(&self, p: &Part, most: usize) -> Vec<Block> {
        if self.now.is_empty() {
            return nothing("No incidents.");
        }
        let mut list: Vec<&In<'_>> = self.now.iter().collect();
        let rank = |i: &Incident| {
            sentinel_store::problem_list::SEVERITIES
                .iter()
                .position(|s| *s == i.severity)
        };
        match p.order.unwrap_or(Order::Time) {
            Order::Time => {}
            Order::Longest => {
                list.sort_by_key(|i| std::cmp::Reverse(i.of.to.unwrap_or(self.facts.now) - i.of.from))
            }
            Order::Severity => list.sort_by_key(|i| {
                (
                    rank(i.of),
                    std::cmp::Reverse(i.of.to.unwrap_or(self.facts.now) - i.of.from),
                )
            }),
        }
        let left_out = list.len().saturating_sub(most);
        list.truncate(most);
        // The cause says more to a reader than the severity, once there is one.
        let causes = list.iter().any(|i| i.of.cause.is_some());
        let columns = vec![
            column("Started", 0, false),
            column("What happened", 5, false),
            column("Site", 2, false),
            column("Lasted", 0, true),
            column(if causes { "Cause" } else { "Severity" }, 2, false),
        ];
        let rows = list
            .iter()
            .map(|i| {
                let of = i.of;
                let cut = self
                    .facts
                    .cut_off
                    .get(&of.id)
                    .filter(|n| **n > 0)
                    .map(|n| format!("{} cut off", counted(*n, "device")));
                let fix = of.fix.as_ref().map(|f| message::line(f, 200));
                let note: Vec<String> = [cut, fix, of.ticket.clone()].into_iter().flatten().collect();
                vec![
                    cell(self.clock.moment(of.from)),
                    named(title(of), note.join("; ")),
                    cell(of.site.clone().unwrap_or_default()),
                    match of.to {
                        Some(to) => cell(lasted(to - of.from)),
                        None => Cell {
                            text: lasted(self.facts.now - of.from),
                            note: "still open".to_owned(),
                            tone: None,
                        },
                    },
                    cell(if causes {
                        cause_name(of.cause.as_deref()).unwrap_or_default().to_owned()
                    } else {
                        message::severity(&of.severity)
                    }),
                ]
            })
            .collect();
        let mut out = vec![Block::Table { columns, rows }];
        if left_out > 0 && p.most.is_none() {
            out.push(Block::Nothing {
                text: format!("{} more are not listed.", thousands(left_out)),
            });
        }
        out
    }

    fn availability(&self, p: &Part) -> Vec<Block> {
        let per = p.per.unwrap_or(Per::Site);
        // Half-open days, so that a day of 23 or 25 hours is one too.
        let mut days: Vec<Date> = Vec::new();
        let mut day = self.span.from;
        while day < self.span.until {
            days.push(day);
            day = day.saturating_add(jiff::ToSpan::days(1));
        }
        let step = days.len().div_ceil(MARKS).max(1);
        let mut edges: Vec<f64> = days
            .iter()
            .step_by(step)
            .map(|d| self.clock.start(*d) as f64)
            .collect();
        edges.push(self.clock.start(self.span.until) as f64);

        // Seconds watched and down, by row and mark.
        let mut rows: BTreeMap<(String, String), Vec<(f64, f64)>> = BTreeMap::new();
        for w in &self.facts.watch {
            let name = match per {
                Per::Site => w.site.clone().unwrap_or_else(|| NO_SITE.to_owned()),
                Per::Device => w.host.clone(),
            };
            let row = rows
                .entry((name.to_lowercase(), name))
                .or_insert_with(|| vec![(0.0, 0.0); edges.len() - 1]);
            for (mark, edge) in row.iter_mut().zip(edges.windows(2)) {
                let [from, to] = edge else { continue };
                let seconds = (w.to.min(*to) - w.from.max(*from)).max(0.0);
                if w.down {
                    mark.1 += seconds;
                } else {
                    mark.0 += seconds;
                }
            }
        }
        let mut items: Vec<(f64, DayRow)> = rows
            .into_iter()
            .filter_map(|((_, label), marks)| {
                let (watched, down) = marks.iter().fold((0.0, 0.0), |a, m| (a.0 + m.0, a.1 + m.1));
                if watched <= 0.0 {
                    return None;
                }
                let up = 100.0 * (1.0 - down / watched).clamp(0.0, 1.0);
                let row = DayRow {
                    label,
                    shown: percent(up),
                    missed: p.target.is_some_and(|t| up < t),
                    days: marks
                        .iter()
                        .map(|(watched, down)| match (*watched, *down) {
                            (w, _) if w <= 0.0 => 'n',
                            // Less than a minute may be one lost answer.
                            (_, d) if d < 60.0 => 'u',
                            (w, d) if d / w < SHORT => 's',
                            _ => 'd',
                        })
                        .collect(),
                };
                Some((up, row))
            })
            .collect();
        if items.is_empty() {
            return nothing("Nothing was watched in this time.");
        }
        if per == Per::Device {
            // The worst first: there can be hundreds.
            items.sort_by(|a, b| a.0.total_cmp(&b.0));
        }
        items.truncate(
            p.most
                .map_or(if per == Per::Device { 25 } else { ROWS }, usize::from),
        );
        let last = self.span.until.saturating_sub(jiff::ToSpan::days(1));
        vec![Block::Days {
            from: short_day(self.span.from),
            to: short_day(last),
            items: items.into_iter().map(|i| i.1).collect(),
        }]
    }

    fn often(&self, most: usize) -> Vec<Block> {
        let mut seen: HashMap<(i64, &str, &str), (Sum, &Incident)> = HashMap::new();
        for i in &self.now {
            let s = seen
                .entry((i.of.host_id, &i.of.service, &i.of.trigger))
                .or_insert((Sum::default(), i.of));
            s.0.count += 1;
            s.0.outage += i.seconds;
        }
        let mut rows: Vec<(Sum, &Incident)> = seen.into_values().filter(|(s, _)| s.count > 1).collect();
        if rows.is_empty() {
            return nothing("Nothing happened more than once.");
        }
        rows.sort_by_key(|(s, i)| (std::cmp::Reverse((s.count, s.outage)), i.id));
        rows.truncate(most);
        let columns = vec![
            column("Problem", 5, false),
            column("Site", 2, false),
            column("Times", 0, true),
            column("Total time", 0, true),
        ];
        let rows = rows
            .iter()
            .map(|(s, i)| {
                vec![
                    named(title(i), ""),
                    cell(i.site.clone().unwrap_or_default()),
                    cell(thousands(s.count)),
                    cell(lasted(s.outage)),
                ]
            })
            .collect();
        vec![Block::Table { columns, rows }]
    }

    fn downtimes(&self, most: usize) -> Vec<Block> {
        let list = &self.facts.planned;
        if list.is_empty() {
            return nothing("No planned work.");
        }
        let columns = vec![
            column("Began", 0, false),
            column("What", 5, false),
            column("Lasted", 0, true),
            column("Planned by", 2, false),
        ];
        let rows = list
            .iter()
            .take(most)
            .map(|d| {
                vec![
                    cell(self.clock.moment(d.from)),
                    named(message::line(&d.reason, 200), message::line(&d.targets, 200)),
                    cell(lasted(d.to.min(self.facts.now) - d.from)),
                    cell(d.author.clone()),
                ]
            })
            .collect();
        vec![Block::Table { columns, rows }]
    }
}

/// `99.98 %`: never `100 %` for something that was down.
pub fn percent(up: f64) -> String {
    let floored = (up * 100.0 + 1e-6).floor() / 100.0;
    if floored >= 100.0 {
        "100 %".to_owned()
    } else {
        format!("{floored:.2} %")
    }
}

/// The table of what is still to do, seen from today.
pub fn follow_ups<'a>(list: impl Iterator<Item = &'a FollowUp>, today: Date) -> Vec<Block> {
    let rows: Vec<Vec<Cell>> = list
        .map(|f| {
            let due = f.due.as_ref().and_then(|d| d.parse::<Date>().ok());
            let when = match (f.done_at, due) {
                (Some(_), _) => Cell {
                    text: "Done".to_owned(),
                    note: String::new(),
                    tone: Some(Tone::Good),
                },
                (None, Some(d)) if d < today => {
                    let late = today.duration_since(d).as_hours() / 24;
                    let late = usize::try_from(late).unwrap_or_default();
                    Cell {
                        text: day(d, today),
                        note: format!("{} late", counted(late, "day")),
                        tone: Some(Tone::Bad),
                    }
                }
                (None, Some(d)) => cell(day(d, today)),
                (None, None) => cell(""),
            };
            vec![
                named(message::line(&f.text, 500), ""),
                cell(f.owner.clone()),
                when,
                cell(f.ticket.clone()),
            ]
        })
        .collect();
    if rows.is_empty() {
        return nothing("Nothing is left to do.");
    }
    let columns = vec![
        column("What", 5, false),
        column("Who", 2, false),
        column("Due", 0, false),
        column("Ticket", 0, false),
    ];
    vec![Block::Table { columns, rows }]
}

/// `Jan 29`, with the year when it is far away.
fn day(d: Date, today: Date) -> String {
    let months = (i32::from(d.year()) - i32::from(today.year())) * 12 + i32::from(d.month())
        - i32::from(today.month());
    if months.abs() < 11 {
        short_day(d)
    } else {
        d.strftime("%b %-d, %Y").to_string()
    }
}
