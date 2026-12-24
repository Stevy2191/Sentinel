//! What a ticket says. Plain text; the desk's module escapes it. Pure.

use sentinel_store::alerts::Problem;
use sentinel_store::tickets::Event;
use sentinel_tickets::{NewTicket, Route, Severity};

use crate::alerts::actions::rank;
use crate::alerts::message::{self, Frame, compose, lasted, severity, title, values};

/// Every comment from Sentinel begins with it. Zoho files them under the
/// person who connected it, so this tells them from what people write.
pub const SAYS: &str = "Sentinel: ";
/// First line of a resolution that Sentinel wrote, and may write again.
pub const REPORT: &str = "Report from Sentinel";

const SUBJECT: &str = "{EVENT.NAME}";
const BODY: &str = "{EVENT.NAME}.\n\n{ITEM.VALUE}\n\n{EVENT.AFFECTED}\n\n\
    Host: {HOST.NAME}\nAddress: {HOST.IP}\nWhere: {HOST.PLACE}\nService: {SERVICE.NAME}\n\
    Severity: {EVENT.SEVERITY}\nSince: {EVENT.STARTED}\n\n\
    {SERVER.NAME} opened this ticket and adds to it until the problem is over.";
/// Most entries of the timeline in one report.
const MOST: usize = 60;

/// A comment from Sentinel.
pub fn says(text: &str) -> String {
    format!("{SAYS}{text}")
}

/// `Dana`, or Sentinel itself.
fn who(e: &Event) -> &str {
    e.actor.as_deref().unwrap_or("Sentinel")
}

/// The comment that says what fixed the problem.
pub fn is_fix(e: &Event) -> bool {
    e.kind == "comment" && e.detail["fixed"] == true
}

pub(crate) fn level(key: &str) -> Severity {
    match key {
        "disaster" => Severity::Disaster,
        "high" => Severity::High,
        "average" => Severity::Average,
        "warning" => Severity::Warning,
        _ => Severity::Info,
    }
}

/// What surrounds a problem in its ticket.
#[derive(Debug, Clone, Copy)]
pub struct Around<'a> {
    /// This Sentinel's name.
    pub server: &'a str,
    /// Its address.
    pub url: Option<&'a str>,
    /// When the problem opened, as text.
    pub since: &'a str,
    /// The hosts it cuts off.
    pub cut_off: &'a [String],
}

/// The ticket: `core-sw-01 is down at HQ`.
pub fn new_ticket(p: &Problem, a: &Around<'_>, route: Route) -> NewTicket {
    let frame = Frame {
        server: a.server,
        url: a.url,
        now: p.opened_at,
        since: a.since,
        note: "",
        action: "",
        repeats: None,
        cut_off: a.cut_off,
    };
    let (mut subject, text) = compose(SUBJECT, BODY, &values(p, message::Event::Opened, &frame));
    let site = p.place.split(" / ").next().unwrap_or_default().trim();
    if !site.is_empty() {
        subject += &format!(" at {site}");
    }
    NewTicket {
        subject,
        text,
        link: message::page(p, a.url),
        severity: level(&p.severity),
        route,
    }
}

/// The comment for something that happened; `None`: nothing worth one.
pub fn update(e: &Event) -> Option<String> {
    let said = |what: String| {
        let text = e.text.trim();
        says(&if text.is_empty() {
            format!("{what}.")
        } else {
            format!("{what}:\n\n{text}")
        })
    };
    Some(match e.kind.as_str() {
        "acknowledged" => said(format!("{} is on it", who(e))),
        "unacknowledged" if e.actor.is_some() => said(format!("{} is no longer on it", who(e))),
        "comment" if is_fix(e) => said(format!("{} says this fixed it", who(e))),
        "comment" => said(format!("{} wrote", who(e))),
        "severity" => {
            let (from, to) = (e.detail["from"].as_str()?, e.detail["to"].as_str()?);
            let how = if rank(to) > rank(from) {
                "got worse"
            } else {
                "is less severe"
            };
            let by = e.actor.as_ref().map_or(String::new(), |a| format!(", says {a}"));
            said(format!(
                "It {how}: {} now, was {}{by}",
                severity(to),
                severity(from)
            ))
        }
        _ => return None,
    })
}

/// The comment when a ticket waits for a person. The link to the problem
/// belongs below it.
pub fn waits(p: &Problem, closed: &str) -> String {
    says(&format!(
        "it is over since {closed}, after {}. This ticket stays open until someone says what fixed it. \
         Comment on the problem in Sentinel with \"This fixed it\" checked, and Sentinel closes the \
         ticket with a report. Or fill in the resolution here and close it.",
        lasted(p.closed_at.unwrap_or(p.opened_at) - p.opened_at)
    ))
}

/// One time the problem was there.
#[derive(Debug, Clone)]
pub struct Outage {
    /// The problem.
    pub problem: Problem,
    /// Opened and closed, as text.
    pub times: (String, Option<String>),
    /// What happened, with its time as text.
    pub events: Vec<(String, Event)>,
}

/// The severity that decides whether a ticket waits: the worst it had, so
/// that a full disk that empties slowly still counts; but the last one a
/// person chose, if someone did.
pub fn worst(events: &[Event]) -> Option<&str> {
    let mut worst: Option<&str> = None;
    for e in events {
        let new = match e.kind.as_str() {
            "opened" => e.detail["severity"].as_str(),
            "severity" => e.detail["to"].as_str(),
            _ => None,
        };
        let by_hand = e.kind == "severity" && e.actor.is_some();
        if let Some(new) = new
            && (by_hand || worst.is_none_or(|w| rank(new) > rank(w)))
        {
            worst = Some(new);
        }
    }
    worst
}

/// The resolution: what was wrong, how long, what fixed it and what was
/// done. Without a fix from a person it says so. The desk shows it as plain
/// text, and it reads well on a single line too.
pub fn report(outages: &[Outage]) -> String {
    let mut out = REPORT.to_owned();
    if let Some(o) = outages.last() {
        out += &format!(": {}", title(&o.problem));
    }
    out += ".\n\n";
    if outages.len() > 1 {
        out += &format!("It happened {} times.\n", outages.len());
    }
    for o in outages {
        let p = &o.problem;
        out += &match (&o.times.1, p.closed_at) {
            (Some(end), Some(at)) => format!(
                "It began {} and was over {end}, after {}.\n",
                o.times.0,
                lasted(at - p.opened_at)
            ),
            _ => format!("It began {}.\n", o.times.0),
        };
    }
    let events: Vec<&(String, Event)> = outages.iter().flat_map(|o| &o.events).collect();
    out += "\nWhat fixed it:";
    let fixes: Vec<&&(String, Event)> = events.iter().filter(|(_, e)| is_fix(e)).collect();
    if fixes.is_empty() {
        out += " Nobody wrote down a fix. It may have recovered on its own.\n";
    }
    let before = if fixes.len() > 1 { "\n- " } else { " " };
    for (at, e) in &fixes {
        out += &format!("{before}{} ({}, {at})", e.text.trim(), who(e));
    }
    if !fixes.is_empty() {
        out += "\n";
    }
    let done: Vec<String> = events
        .iter()
        .filter(|(_, e)| !is_fix(e))
        .filter_map(|(at, e)| {
            let what = match e.kind.as_str() {
                "closed" => {
                    let by = e.actor.as_ref()?;
                    let why = Some(e.text.trim()).filter(|t| !t.is_empty());
                    format!(
                        "{by} closed the problem{}",
                        why.map_or(String::new(), |w| format!(": {w}"))
                    )
                }
                _ => {
                    let text = update(e)?;
                    text.strip_prefix(SAYS).unwrap_or(&text).replace(":\n\n", ": ")
                }
            };
            Some(format!("- {at}: {what}\n"))
        })
        .collect();
    if !done.is_empty() {
        out += "\nWhat happened meanwhile:\n";
        let left_out = done.len().saturating_sub(MOST);
        if left_out > 0 {
            out += &format!("({left_out} earlier entries are in Sentinel.)\n");
        }
        out.extend(done.into_iter().skip(left_out));
    }
    out.trim_end().to_owned()
}

/// A ticket that says it is a test.
pub fn test_ticket(by: &str, route: Route) -> NewTicket {
    NewTicket {
        subject: "[Sentinel test] Please ignore or delete".to_owned(),
        text: format!("{by} tests the connection between Sentinel and the service desk. Nothing is wrong."),
        link: None,
        severity: Severity::Info,
        route,
    }
}

/// The resolution of the test.
pub fn test_resolution() -> String {
    format!(
        "{REPORT}.\n\nThis was a test. When a problem is over, this says how long it lasted and what fixed it."
    )
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn event(kind: &str, actor: Option<&str>, text: &str, detail: Value) -> Event {
        Event {
            id: 1,
            at: 0,
            kind: kind.to_owned(),
            actor: actor.map(str::to_owned),
            text: text.to_owned(),
            detail,
        }
    }

    fn outage(events: Vec<Event>) -> Outage {
        let (mut p, _) = message::example();
        p.closed_at = Some(p.opened_at + 2_520);
        Outage {
            problem: p,
            times: ("2:03 AM".to_owned(), Some("2:45 AM".to_owned())),
            events: events.into_iter().map(|e| ("2:10 AM".to_owned(), e)).collect(),
        }
    }

    #[test]
    fn tickets_say_what_and_where() {
        let (mut p, f) = message::example();
        p.service = String::new();
        let around = Around {
            server: "Sentinel",
            url: f.url,
            since: f.since,
            cut_off: &["access-sw-01".to_owned()],
        };
        let t = new_ticket(&p, &around, Route::default());
        assert_eq!(t.subject, "core-sw-01 is down at HQ");
        assert_eq!(t.link.as_deref(), Some("https://monitor.example.org/problems/1"));
        for part in [
            "No answer in 5 seconds",
            "access-sw-01",
            "Address: 10.20.0.1",
            "Severity: High",
        ] {
            assert!(t.text.contains(part), "{part}: {}", t.text);
        }
        assert!(!t.text.contains("Service:"), "{}", t.text);
    }

    #[test]
    fn reports_never_guess_a_fix() {
        let r = report(&[outage(vec![
            event("acknowledged", Some("Dana"), "", json!({})),
            event("comment", Some("Dana"), "On my way", json!({})),
        ])]);
        assert_eq!(
            r,
            format!(
                "Report from Sentinel: {}.\n\n\
                 It began 2:03 AM and was over 2:45 AM, after 42 minutes.\n\n\
                 What fixed it: Nobody wrote down a fix. It may have recovered on its own.\n\n\
                 What happened meanwhile:\n\
                 - 2:10 AM: Dana is on it.\n\
                 - 2:10 AM: Dana wrote: On my way",
                title(&message::example().0)
            )
        );

        let fix = |what: &str| event("comment", Some("Dana"), what, json!({"fixed": true}));
        let r = report(&[outage(vec![]), outage(vec![fix("New power supply")])]);
        assert!(
            r.ends_with("What fixed it: New power supply (Dana, 2:10 AM)"),
            "{r}"
        );
        assert!(r.contains("It happened 2 times.\nIt began"), "{r}");
        let r = report(&[outage(vec![fix("New fuse"), fix("New cable")])]);
        assert!(
            r.ends_with("What fixed it:\n- New fuse (Dana, 2:10 AM)\n- New cable (Dana, 2:10 AM)"),
            "{r}"
        );
    }

    #[test]
    fn the_worst_severity_counts_unless_a_person_chose() {
        let opened = event("opened", None, "", json!({"severity": "average"}));
        let up = event("severity", None, "", json!({"from": "average", "to": "high"}));
        let down = event("severity", None, "", json!({"from": "high", "to": "warning"}));
        let by_hand = event(
            "severity",
            Some("Dana"),
            "Spare",
            json!({"from": "high", "to": "warning"}),
        );
        let mut all = vec![opened, up, down];
        assert_eq!(worst(&all), Some("high"));
        assert_eq!(
            update(&all[1]).as_deref(),
            Some("Sentinel: It got worse: High now, was Average.")
        );
        all.push(by_hand);
        assert_eq!(worst(&all), Some("warning"));
        assert_eq!(worst(&[]), None);
    }
}
