//! What an incident report says in sentences: what happened, and why. What
//! Sentinel saw stands apart from what it only takes for likely, as these
//! reports go to people who decide on them. Pure.

use sentinel_report::Block;
use sentinel_store::reports::Incident;

use super::incident::{Chart, Paper, within_words};
use super::period::title;
use super::reading::{Amount, Reading, read, said};
use super::time::{counted, lasted};
use super::{cause_name, unit};
use crate::agents::silence::{SHUT_DOWN, STOPPED};
use crate::alerts::message;
use crate::moved;

const DAY: i64 = 86_400;
const PORT_DOWN: &str = "The port is down";
const ON_BATTERY: &str = "On battery";
/// How many things a sentence names.
const NAMED: usize = 5;

/// `a, b and c`, or `a, b and 3 more`.
fn listed(all: &[String], most: usize) -> String {
    let shown: Vec<&str> = all.iter().take(most).map(String::as_str).collect();
    match (all.len().saturating_sub(most), shown.as_slice()) {
        (_, []) => String::new(),
        (0, [one]) => (*one).to_owned(),
        (0, [rest @ .., last]) => format!("{} and {last}", rest.join(", ")),
        (n, l) => format!("{} and {n} more", l.join(", ")),
    }
}

/// What a check said as the end of a sentence: one line, no full stop.
fn ending(output: &str) -> String {
    let text = said(output);
    // The limit has its own place in the sentence.
    let text = text.split(" (limit ").next().unwrap_or(text);
    message::line(text, 300).trim_end_matches(['.', ' ']).to_owned()
}

/// A UPS without power from the wall.
fn on_battery(p: &Incident, said_first: &str) -> bool {
    p.metric == "power_source" || said(said_first).starts_with(ON_BATTERY)
}

/// Toner, drums and the like.
fn is_supply(p: &Incident) -> bool {
    p.metric == "supply_pct"
}

/// A value that fills up or runs empty over days.
pub fn is_slow(p: &Incident) -> bool {
    is_supply(p) || p.metric.contains("storage")
}

/// What a report about it is called before a person gives it a name.
pub fn heading(p: &Incident) -> String {
    let t = title(p);
    // Only names say nothing yet.
    if t != format!(
        "{}: {}",
        message::line(&p.host, 100),
        message::line(&p.service, 100)
    ) {
        return t;
    }
    match read(&p.output) {
        _ if said(&p.output).starts_with(ON_BATTERY) => {
            format!("{} ran on battery", message::line(&p.host, 100))
        }
        Some(Reading {
            limit: Some(_), is, ..
        }) if is.unit == "days" => t,
        Some(Reading {
            limit: Some(_),
            below: true,
            ..
        }) => format!("{t} is low"),
        Some(Reading { limit: Some(_), .. }) if p.metric.contains("storage") => format!("{t} is nearly full"),
        Some(Reading { limit: Some(_), .. }) => format!("{t} is high"),
        _ => t,
    }
}

/// The problem that a report is mostly about: what was down first.
pub fn lead(all: &[Incident]) -> Option<&Incident> {
    all.iter()
        .find(|p| p.service.is_empty())
        .or_else(|| all.iter().find(|p| p.down))
        .or_else(|| all.first())
}

impl Paper<'_> {
    pub(super) fn lead(&self) -> Option<&Incident> {
        lead(&self.facts.problems)
    }

    /// What its check said when it began.
    pub(super) fn first_words<'b>(&'b self, p: &'b Incident) -> &'b str {
        self.facts
            .entries
            .iter()
            .find(|e| e.problem_id == p.id && e.kind == "opened" && !e.text.trim().is_empty())
            .map_or(p.output.as_str(), |e| e.text.as_str())
    }

    /// The reading that it began with, if it was about a value.
    pub(super) fn first_reading(&self, p: &Incident) -> Option<Reading> {
        read(self.first_words(p))
            .filter(|r| r.limit.is_some())
            .or_else(|| {
                // Its limit can have been said later only.
                self.facts
                    .entries
                    .iter()
                    .filter(|e| e.problem_id == p.id)
                    .find_map(|e| read(&e.text).filter(|r| r.limit.is_some()))
            })
    }

    /// `The printer`, `core-sw-01`.
    fn device(&self, p: &Incident) -> String {
        match self.facts.kinds.get(&p.host_id) {
            Some(kind) => format!("The {}", within_words(&message::line(kind, 60))),
            None => message::line(&p.host, 100),
        }
    }

    /// What happened, without a full stop. With its place and time for the
    /// summary; a timeline has those beside it.
    pub(super) fn happened(&self, p: &Incident, at: Option<&str>) -> String {
        let host = match (&p.site, at) {
            (Some(site), Some(_)) if *site != p.host => {
                format!("{} at {}", message::line(&p.host, 100), message::line(site, 100))
            }
            _ => message::line(&p.host, 100),
        };
        let when = at.map(|t| format!(" on {t}")).unwrap_or_default();
        let output = self.first_words(p);
        let name = message::line(
            if p.trigger.is_empty() {
                &p.service
            } else {
                &p.trigger
            },
            100,
        );
        if let Some(says) = moved::headline(&p.service, output) {
            return match at {
                Some(t) => format!("{} since {t}", message::line(says, 200)),
                None => message::line(says, 200),
            };
        }
        if p.service.is_empty() && p.trigger.is_empty() {
            return if output.starts_with(STOPPED) {
                format!("The agent on {host} was stopped{when}")
            } else if output.starts_with(SHUT_DOWN) {
                format!("{host} was shut down or restarted{when}")
            } else {
                format!("{host} stopped answering{when}")
            };
        }
        if said(output).starts_with(PORT_DOWN) {
            return format!("{name} on {host} went down{when}");
        }
        if on_battery(p, output) {
            let rest = ending(output);
            let rest = rest
                .strip_prefix(ON_BATTERY)
                .unwrap_or_default()
                .trim_start_matches([',', ' ']);
            return if rest.is_empty() {
                format!("{host} lost its power and ran on battery{when}")
            } else {
                format!("{host} lost its power and ran on battery{when}: {rest}")
            };
        }
        if p.trigger.is_empty()
            && let Some(Reading {
                is,
                limit: Some(limit),
                below,
            }) = self.first_reading(p)
        {
            if is.unit == "days" {
                return format!(
                    "{name} on {host} reached its limit of {}{when}: {}",
                    limit.shown,
                    ending(output)
                );
            }
            let what = match said(output) {
                t if t.starts_with("Round trip") => format!("The round trip to {host}"),
                t if t.contains("% los") => format!("Packet loss to {host}"),
                _ => format!("{name} on {host}"),
            };
            let way = if below { "fell" } else { "rose" };
            return if (is.value - limit.value).abs() < f64::EPSILON {
                format!("{what} {way} to its limit of {}{when}", limit.shown)
            } else {
                let past = if below { "below" } else { "above" };
                format!(
                    "{what} {way} {past} its limit of {}{when}, to {}",
                    limit.shown, is.shown
                )
            };
        }
        let what = if p.down {
            "stopped working"
        } else {
            "had a problem"
        };
        match ending(output) {
            rest if rest.is_empty() => format!("{name} on {host} {what}{when}"),
            rest => format!("{name} on {host} {what}{when}: {rest}"),
        }
    }

    /// How far a value went, and where it is now.
    fn course(&self, p: &Incident, first: &Reading) -> Option<String> {
        let chart = self.facts.chart.as_ref().filter(|c| c.of == Some(p.id))?;
        if !chart.measures(&first.is) {
            return None;
        }
        let during: Vec<f64> = chart
            .points
            .iter()
            .filter(|(at, _)| (self.from..=self.to).contains(at))
            .map(|(_, v)| *v)
            .collect();
        let pick = if first.below { f64::min } else { f64::max };
        let furthest = during.iter().copied().reduce(pick)?;
        let further = if first.below {
            furthest < first.is.value - 0.5 * step(first.is.value)
        } else {
            furthest > first.is.value + 0.5 * step(first.is.value)
        };
        let shown = |v: f64| unit::amount(v, &chart.unit);
        let now = during.last().copied().filter(|_| self.open);
        let word = if first.below { "lowest" } else { "highest" };
        match now {
            Some(n) if shown(n) == shown(furthest) => further.then(|| format!("It is at {} now.", shown(n))),
            Some(n) if further => Some(format!(
                "Its {word} was {}; it is at {} now.",
                shown(furthest),
                shown(n)
            )),
            Some(n) => Some(format!("It is at {} now.", shown(n))),
            None => further.then(|| format!("Its {word} was {}.", shown(furthest))),
        }
    }

    /// What stands in the summary until a person writes one.
    pub(super) fn summary(&self) -> String {
        let Some(p) = self.lead() else {
            return String::new();
        };
        let day = self.clock.day(p.from).strftime("%B %-d").to_string();
        let at = format!("{day} at {}", self.clock.time(p.from));
        let mut out = vec![format!("{}.", self.happened(p, Some(&at)))];
        if let Some(first) = self.first_reading(p).filter(|r| r.is.unit != "days") {
            out.extend(self.course(p, &first));
        }
        // That the device itself was fine is the first thing people ask.
        if !p.service.is_empty() && moved::headline(&p.service, &p.output).is_none() {
            match self.facts.online.get(&p.host_id) {
                Some(true) => out.push(format!("{} stayed online.", self.device(p))),
                Some(false) => out.push(format!(
                    "{} was also offline for a part of that time.",
                    self.device(p)
                )),
                None => {}
            }
        }
        let cut = self.cut_off().len();
        if cut > 0 {
            out.push(format!(
                "Because of it, {} could not be reached.",
                counted(cut, "other device")
            ));
        }
        let more: Vec<String> = self
            .facts
            .problems
            .iter()
            .filter(|o| o.id != p.id)
            .map(|o| self.happened(o, None))
            .collect();
        match more.len() {
            0 => {}
            1 => out.push(format!("Also, {}.", more.concat())),
            n if n <= NAMED => out.push(format!("Also: {}.", more.join("; "))),
            n => out.push(format!(
                "Also: {}; and {} more problems.",
                more.iter().take(NAMED).cloned().collect::<Vec<_>>().join("; "),
                n - NAMED
            )),
        }
        out.push(if self.open {
            format!("It has lasted {} so far.", lasted(self.facts.now - self.from))
        } else {
            format!("It was over after {}.", lasted(self.to - self.from))
        });
        if let Some(fix) = self.facts.problems.iter().find_map(|p| p.fix.as_ref()) {
            let fix = message::text(fix, 2_000);
            let end = if fix.ends_with(['.', '!', '?']) { "" } else { "." };
            out.push(format!("What fixed it: {fix}{end}"));
        }
        out.join(" ")
    }

    /// What stands under the cause until a person writes it.
    pub(super) fn cause(&self) -> String {
        let mut chosen: Vec<&str> = Vec::new();
        for c in self
            .facts
            .problems
            .iter()
            .filter_map(|p| cause_name(p.cause.as_deref()))
        {
            if !chosen.contains(&c) {
                chosen.push(c);
            }
        }
        let Some(p) = self.lead() else {
            return String::new();
        };
        let (seen, likely) = self.signs(p);
        let list = |head: &str, all: &[String]| {
            let points: Vec<String> = all.iter().map(|t| format!("- {t}")).collect();
            format!("{head}\n{}", points.join("\n"))
        };
        let mut out: Vec<String> = chosen.iter().map(|c| format!("{c}.")).collect();
        if !seen.is_empty() {
            out.push(list("What Sentinel saw:", &seen));
        }
        // A person knows better than a guess.
        if chosen.is_empty() && !likely.is_empty() {
            out.push(list("Likely, but not certain:", &likely));
        }
        if out.is_empty() {
            "The cause is not known.".to_owned()
        } else {
            out.join("\n")
        }
    }

    /// What was seen that has to do with the cause, and what that makes likely.
    fn signs(&self, p: &Incident) -> (Vec<String>, Vec<String>) {
        let (mut seen, mut likely) = (Vec::new(), Vec::new());
        let output = said(self.first_words(p));
        let host = message::line(&p.host, 100);
        let is_host = p.service.is_empty() && p.trigger.is_empty();

        for r in &self.facts.roots {
            seen.push(format!(
                "It came from another problem: {} (since {}).",
                self.happened(r, None),
                self.clock.moment(r.from)
            ));
        }
        for d in self.facts.planned.iter().take(3) {
            let why = message::line(&d.reason, 200);
            let by = message::line(&d.author, 100);
            seen.push(format!(
                "Planned work was going on, from {} to {}{}{}.",
                self.clock.moment(d.from),
                self.clock.moment(d.to),
                if why.is_empty() {
                    String::new()
                } else {
                    format!(": {why}")
                },
                if by.is_empty() {
                    String::new()
                } else {
                    format!(" ({by})")
                },
            ));
        }
        if !self.facts.planned.is_empty() {
            likely.push("It came from that work.".to_owned());
        }

        if on_battery(p, output) {
            seen.push(format!("{host} got no power from the wall."));
            likely.push("The power failed in the building, or a breaker or plug came off.".to_owned());
        } else if is_host && output.starts_with(SHUT_DOWN) {
            seen.push(format!(
                "{host} said that it was being shut down or restarted on purpose."
            ));
        } else if is_host && output.starts_with(STOPPED) {
            seen.push(format!(
                "Someone stopped the agent on {host}. The server itself may have been running."
            ));
        }

        // What else went wrong in the same minutes.
        let power: Vec<String> = self
            .facts
            .around
            .iter()
            .filter(|o| on_battery(o, &o.output))
            .map(|o| message::line(&o.host, 100))
            .collect();
        let others: Vec<String> = self
            .facts
            .around
            .iter()
            .filter(|o| !on_battery(o, &o.output))
            .map(|o| self.happened(o, None))
            .collect();
        if !power.is_empty() {
            seen.push(format!(
                "{} ran on battery at about the same time.",
                listed(&power, NAMED)
            ));
            if !on_battery(p, output) {
                likely.push(format!("The power failed{}.", at_site(p)));
            }
        }
        if p.down && !others.is_empty() {
            seen.push(format!(
                "At about the same time{}: {}.",
                at_site(p),
                listed(&others, NAMED)
            ));
            if power.is_empty() && self.facts.roots.is_empty() && others.len() > 1 {
                likely.push(
                    "Something that these have in common failed, such as the power or the network."
                        .to_owned(),
                );
            }
        }

        if is_host && !self.open && !output.starts_with(STOPPED) {
            match self.facts.started {
                Some(at) if at > self.from - 600 && at <= self.to + 600 => {
                    seen.push(format!("{host} started again on {}.", self.clock.moment(at)));
                    if power.is_empty() && !output.starts_with(SHUT_DOWN) && self.facts.planned.is_empty() {
                        likely.push("It lost its power, crashed, or someone restarted it.".to_owned());
                    }
                }
                Some(at) if at <= self.from - 600 => {
                    seen.push(format!(
                        "{host} ran all the time: it last started on {}.",
                        self.clock.moment(at)
                    ));
                    if power.is_empty() && self.facts.roots.is_empty() {
                        likely.push("The connection to it failed, not the device itself.".to_owned());
                    }
                }
                _ => {}
            }
        }

        if output.starts_with(PORT_DOWN) {
            seen.push("The port lost its link.".to_owned());
            likely.push("A cable came off, or the device at the other end was off.".to_owned());
        }
        let up = self.facts.online.get(&p.host_id) == Some(&true);
        if let Some(code) = output.strip_prefix("HTTP 5").and_then(|r| r.get(..2)) {
            seen.push(format!("The website answered with the error HTTP 5{code}."));
            likely.push("The web server, or something behind it, had an error.".to_owned());
        } else if output.contains(" refused") && p.down {
            seen.push(format!("{host} refused the connection."));
            if up {
                likely.push("The service did not run, while the device itself did.".to_owned());
            }
        }

        if let Some(Reading {
            is,
            limit: Some(_),
            below,
        }) = self.first_reading(p)
        {
            if is.unit == "days" {
                seen.push("It had not been renewed yet.".to_owned());
            } else if let Some(c) = self
                .facts
                .chart
                .as_ref()
                .filter(|c| c.of == Some(p.id) && is_slow(p))
            {
                let (s, l) = self.trend(p, c, below);
                seen.extend(s);
                likely.extend(l);
            }
        }
        (seen, likely)
    }

    /// Whether a value got to its limit little by little, or at once.
    fn trend(&self, p: &Incident, c: &Chart, below: bool) -> (Option<String>, Option<String>) {
        let before: Vec<(i64, f64)> = c.before.iter().copied().filter(|(at, _)| *at <= p.from).collect();
        let (Some(first), Some(last)) = (before.first().copied(), before.last().copied()) else {
            return (None, None);
        };
        // Less than a day says nothing about the days.
        if last.0 - first.0 < DAY {
            return (None, None);
        }
        let way = |from: f64, to: f64| if below { from - to } else { to - from };
        // From where it was furthest from its limit: the cartridge or the
        // files before that are another story.
        let Some(start) = before
            .iter()
            .copied()
            .reduce(|a, b| if way(a.1, b.1) <= 0.0 { b } else { a })
        else {
            return (None, None);
        };
        let moved = way(start.1, last.1);
        if moved < 3.0 {
            return (None, None);
        }
        let day_before = before.iter().rev().find(|(at, _)| *at <= last.0 - DAY).copied();
        let in_a_day = day_before.map_or(0.0, |d| way(d.1, last.1));
        let shown = |v: f64| unit::amount(v, &c.unit);
        if in_a_day >= 10.0 && in_a_day >= moved * 0.6 {
            let was = day_before.map_or(start.1, |d| d.1);
            let word = if below { "fell" } else { "rose" };
            let seen = format!("It {word} from {} to {} within a day.", shown(was), shown(last.1));
            let likely = if is_supply(p) {
                "A lot was printed, or a used cartridge was put in."
            } else {
                "Something wrote a lot at once, such as a backup, a log or an update."
            };
            return (Some(seen), Some(likely.to_owned()));
        }
        let word = if below { "went down" } else { "filled up" };
        let seen = format!(
            "It {word} little by little: from {} on {} to {} on {}.",
            shown(start.1),
            self.clock.day(start.0).strftime("%B %-d"),
            shown(last.1),
            self.clock.day(last.0).strftime("%B %-d")
        );
        let likely = if is_supply(p) {
            "Normal use: it is used up, nothing is broken."
        } else {
            "Normal growth of what is stored there."
        };
        (Some(seen), Some(likely.to_owned()))
    }

    /// The limits that were reached, each once: where, and in words.
    pub(super) fn limits(&self, c: &Chart) -> Vec<Amount> {
        let mut out: Vec<Amount> = Vec::new();
        for e in self.facts.entries.iter().filter(|e| Some(e.problem_id) == c.of) {
            let Some(l) = read(&e.text).and_then(|r| r.limit) else {
                continue;
            };
            if c.measures(&l) && !out.iter().any(|o| (o.value - l.value).abs() < f64::EPSILON) {
                out.push(l);
            }
        }
        out.truncate(2);
        out
    }

    /// Words below the chart.
    pub(super) fn caption(name: &str, unit: &str, limits: &[Amount]) -> String {
        let unit = if unit.is_empty() {
            String::new()
        } else {
            format!(", in {unit}")
        };
        let limit = match limits {
            [] => String::new(),
            [one] => format!(" The dashed line is the limit, {}.", one.shown),
            all => format!(
                " The dashed lines are the limits, {}.",
                listed(&all.iter().map(|a| a.shown.clone()).collect::<Vec<_>>(), 2)
            ),
        };
        format!("{name}{unit}.{limit} The marked part is the incident.")
    }
}

fn at_site(p: &Incident) -> String {
    p.site
        .as_ref()
        .map(|s| format!(" at {}", message::line(s, 100)))
        .unwrap_or_default()
}

/// What two readings of a value differ by at least.
fn step(v: f64) -> f64 {
    (v.abs() / 100.0).clamp(0.01, 1.0)
}

/// Whether a part of a report says nothing, so that paper does without it.
pub fn is_silent(kind: &str, b: &Block) -> bool {
    match b {
        Block::Words { text } => text.trim().is_empty(),
        Block::Nothing { .. } => matches!(kind, "follow_ups" | "chart"),
        Block::Table { rows, .. } => rows.is_empty(),
        Block::Figures { items } => items.is_empty(),
        _ => false,
    }
}
