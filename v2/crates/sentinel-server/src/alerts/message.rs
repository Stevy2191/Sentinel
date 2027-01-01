//! What an alert says (phase 2, D2): the texts Sentinel comes with, and the
//! macros in them. Everything here is plain text; each channel escapes it
//! for its own format when it sends. Names and outputs come from devices,
//! so a value is never read as a template, and nothing in it may break out
//! of the subject line.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use sentinel_store::alerts::Problem;
use serde::Serialize;
use utoipa::ToSchema;

use crate::agents::silence::STOPPED;
use crate::alerts::says;
use crate::moved;

/// Why a message is sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event<'a> {
    /// First word of a problem.
    Opened,
    /// It is still open, this many seconds after it opened.
    StillOpen(i64),
    /// It is over, after this many seconds.
    Resolved(i64),
    /// Someone acknowledged it.
    Acknowledged(&'a str),
    /// It got worse.
    Worse,
    /// Someone wrote something.
    Comment(&'a str),
}

impl Event<'_> {
    /// Which text it uses.
    pub fn key(self) -> &'static str {
        match self {
            Self::Opened => "problem",
            Self::StillOpen(_) => "repeat",
            Self::Resolved(_) => "recovery",
            Self::Acknowledged(_) => "acknowledged",
            Self::Worse => "worse",
            Self::Comment(_) => "comment",
        }
    }
}

/// The text for one event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
pub struct Standard {
    /// `problem`, `repeat`, `recovery`, `acknowledged`, `worse` or `comment`.
    pub event: &'static str,
    /// When it is sent.
    pub about: &'static str,
    /// Subject.
    pub subject: &'static str,
    /// Text.
    pub body: &'static str,
}

macro_rules! facts {
    ($first:literal) => {
        concat!(
            $first,
            "\n\n{ITEM.VALUE}\n\n{EVENT.AFFECTED}\n\n\
             Host: {HOST.NAME}\nWhere: {HOST.PLACE}\nService: {SERVICE.NAME}\n\
             Severity: {EVENT.SEVERITY}\nSince: {EVENT.STARTED}"
        )
    };
}

/// What Sentinel says when nobody changed it.
pub const STANDARD: &[Standard] = &[
    Standard {
        event: "problem",
        about: "A problem people should hear of",
        subject: "[{SERVER.NAME}] {EVENT.SEVERITY}: {EVENT.NAME}",
        body: facts!("{EVENT.NAME}."),
    },
    Standard {
        event: "repeat",
        about: "It is still open and nobody acknowledged it",
        subject: "[{SERVER.NAME}] Still open after {EVENT.DURATION}: {EVENT.NAME}",
        body: facts!("{EVENT.NAME}. Nobody has acknowledged it in {EVENT.DURATION}."),
    },
    Standard {
        event: "worse",
        about: "Its severity went up",
        subject: "[{SERVER.NAME}] Now {EVENT.SEVERITY}: {EVENT.NAME}",
        body: facts!("{EVENT.NAME}. It got worse: it is {EVENT.SEVERITY} now."),
    },
    Standard {
        event: "acknowledged",
        about: "Someone acknowledged it",
        subject: "[{SERVER.NAME}] {USER.NAME} is on it: {EVENT.NAME}",
        body: facts!("{USER.NAME} is on it.\n\n{UPDATE.NOTE}"),
    },
    Standard {
        event: "comment",
        about: "Someone commented on it",
        subject: "[{SERVER.NAME}] {USER.NAME} commented: {EVENT.NAME}",
        body: facts!("{USER.NAME} wrote:\n\n{UPDATE.NOTE}"),
    },
    Standard {
        event: "recovery",
        about: "It is over",
        subject: "[{SERVER.NAME}] {EVENT.OVER}",
        body: "\"{EVENT.NAME}\" is over after {EVENT.DURATION}.\n\n{EVENT.CLOSE.NOTE}\n\n\
               Host: {HOST.NAME}\nWhere: {HOST.PLACE}\nService: {SERVICE.NAME}\n\
               Severity: {EVENT.SEVERITY}\nSince: {EVENT.STARTED}",
    },
];

/// A macro and what it stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
pub struct Macro {
    /// Without braces: `HOST.NAME`.
    pub name: &'static str,
    /// In words.
    pub about: &'static str,
}

/// Every macro a text can use.
pub const MACROS: &[Macro] = &[
    m("HOST.NAME", "The host"),
    m("HOST.IP", "Its address"),
    m("HOST.PLACE", "Its site and folder"),
    m("SERVICE.NAME", "The service; empty for the host itself"),
    m("EVENT.NAME", "The problem, such as \"core-sw-01 is down\""),
    m("EVENT.OVER", "That it is over, such as \"core-sw-01 is back up\""),
    m("EVENT.ID", "The problem's number"),
    m("EVENT.SEVERITY", "Its severity"),
    m("EVENT.STARTED", "When it began, in the reader's time zone"),
    m("EVENT.DURATION", "How long it has lasted"),
    m(
        "EVENT.AFFECTED",
        "The other hosts it cuts off, or the servers that moved; empty when none",
    ),
    m(
        "EVENT.CLOSE.NOTE",
        "Why it closed, when someone or something closed it",
    ),
    m(
        "EVENT.URL",
        "Its page in Sentinel; also comes as a link by itself",
    ),
    m("ITEM.VALUE", "What the check says"),
    m("USER.NAME", "Who acknowledged or commented"),
    m("UPDATE.NOTE", "What they wrote"),
    m("ACTION.NAME", "The alert action"),
    m("SERVER.NAME", "This Sentinel's name"),
    m("ALERT.WHY", "Why people get this; emails end with it anyway"),
];

const fn m(name: &'static str, about: &'static str) -> Macro {
    Macro { name, about }
}

/// What goes around the problem.
#[derive(Debug, Clone, Copy)]
pub struct Frame<'a> {
    /// This server's name.
    pub server: &'a str,
    /// Its address, without a slash at the end.
    pub url: Option<&'a str>,
    /// Now (Unix seconds).
    pub now: i64,
    /// When the problem opened, in the reader's time.
    pub since: &'a str,
    /// What someone wrote.
    pub note: &'a str,
    /// The action.
    pub action: &'a str,
    /// Said again this often until someone acknowledges it.
    pub repeats: Option<u32>,
    /// The hosts it cuts off, those the reader may see.
    pub cut_off: &'a [String],
}

/// Hosts a message names as cut off; more are counted.
const HOSTS_NAMED: usize = 10;

/// Characters that hide or reorder text.
fn hides(c: char) -> bool {
    c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// One line without anything that is not text, at most `max` characters.
pub(crate) fn line(text: &str, max: usize) -> String {
    let clean: String = text.chars().map(|c| if hides(c) { ' ' } else { c }).collect();
    let clean = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    if clean.chars().count() <= max {
        return clean;
    }
    let mut short: String = clean.chars().take(max.saturating_sub(1)).collect();
    short.push('…');
    short
}

/// Text of several lines, without other control characters.
pub(crate) fn text(t: &str, max: usize) -> String {
    let clean: String = t.chars().filter(|c| *c == '\n' || !hides(*c)).take(max).collect();
    clean.trim().to_owned()
}

/// `High` for `high`.
pub fn severity(key: &str) -> String {
    let mut c = key.chars();
    c.next()
        .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
        .unwrap_or_default()
}

/// `12 minutes`, `3 hours`, `2 days`.
pub fn lasted(seconds: i64) -> String {
    let (n, unit) = match seconds {
        ..60 => return "less than a minute".to_owned(),
        60..7_200 => (seconds / 60, "minute"),
        7_200..172_800 => (seconds / 3_600, "hour"),
        _ => (seconds / 86_400, "day"),
    };
    format!("{n} {unit}{}", if n == 1 { "" } else { "s" })
}

/// `core-sw-01 is down`, `The agent on web-01 was stopped`, `nas-01: Black toner is low` or
/// `nas-01: Disk almost full`.
pub fn title(p: &Problem) -> String {
    title_of(&p.host, &p.service, &p.trigger, &p.output)
}

/// The same from its parts.
pub fn title_of(host: &str, service: &str, trigger: &str, output: &str) -> String {
    let what = if trigger.is_empty() { service } else { trigger };
    if let Some(says) = moved::headline(service, output) {
        line(says, 200)
    } else if what.is_empty() && output.starts_with(STOPPED) {
        // The server itself may well run.
        format!("The agent on {} was stopped", line(host, 100))
    } else if what.is_empty() {
        format!("{} is down", line(host, 100))
    } else {
        // "nas-01: Interface 0/26 (Camera) is down" says more than its name.
        let wrong = if trigger.is_empty() {
            says::wrong(what, output)
        } else {
            None
        };
        match wrong {
            Some(w) if w == says::NO_ANSWER => format!("{} doesn't answer ping", line(host, 100)),
            Some(w) => format!("{}: {}", line(host, 100), line(&w, 120)),
            None => format!("{}: {}", line(host, 100), line(what, 100)),
        }
    }
}

/// The problem's page.
pub fn page(p: &Problem, url: Option<&str>) -> Option<String> {
    url.map(|u| format!("{u}/problems/{}", p.id))
}

/// `3 other hosts cannot be reached because of it: ap-01, ap-02 and ap-03.`
/// Of servers that moved it is which ones.
fn affected(hosts: &[String], moved: bool) -> String {
    let mut out = match hosts.len() {
        0 => return String::new(),
        _ if moved => "Running there: ".to_owned(),
        1 => "1 other host cannot be reached because of it: ".to_owned(),
        n => format!("{n} other hosts cannot be reached because of it: "),
    };
    let mut names: Vec<String> = hosts.iter().take(HOSTS_NAMED).map(|n| line(n, 100)).collect();
    let last = match hosts.len() - names.len() {
        0 => names.pop().unwrap_or_default(),
        more => format!("{more} more"),
    };
    out += &names.join(", ");
    if !names.is_empty() {
        out += " and ";
    }
    out + &last + "."
}

/// What each macro stands for.
pub fn values(p: &Problem, event: Event<'_>, f: &Frame<'_>) -> BTreeMap<&'static str, String> {
    let (who, seconds) = match event {
        Event::Acknowledged(who) | Event::Comment(who) => (who, f.now - p.opened_at),
        Event::StillOpen(s) | Event::Resolved(s) => ("", s),
        Event::Opened | Event::Worse => ("", f.now - p.opened_at),
    };
    let moved = moved::headline(&p.service, &p.output).is_some();
    let affected = affected(f.cut_off, moved);
    let mut why = format!(
        "Sent by {} because of the alert action \"{}\".",
        line(f.server, 64),
        line(f.action, 64)
    );
    if let (Event::Opened | Event::StillOpen(_), Some(m)) = (event, f.repeats) {
        why += &format!(
            " It comes again every {} until someone acknowledges the problem or it is over.",
            lasted(i64::from(m) * 60)
        );
    }
    BTreeMap::from([
        ("HOST.NAME", line(&p.host, 200)),
        ("HOST.IP", line(&p.address, 200)),
        ("HOST.PLACE", line(&p.place, 300)),
        ("SERVICE.NAME", line(&p.service, 200)),
        ("EVENT.NAME", title(p)),
        ("EVENT.OVER", says::over(&title(p))),
        ("EVENT.ID", p.id.to_string()),
        ("EVENT.SEVERITY", severity(&p.severity)),
        ("EVENT.STARTED", f.since.to_owned()),
        ("EVENT.DURATION", lasted(seconds)),
        ("EVENT.AFFECTED", affected),
        ("EVENT.CLOSE.NOTE", text(&p.close_note, 2_000)),
        ("EVENT.URL", page(p, f.url).unwrap_or_default()),
        ("ITEM.VALUE", text(&p.output, 2_000)),
        ("USER.NAME", line(who, 80)),
        ("UPDATE.NOTE", text(f.note, 5_000)),
        ("ACTION.NAME", line(f.action, 64)),
        ("SERVER.NAME", line(f.server, 64)),
        ("ALERT.WHY", why),
    ])
}

/// The next `{MACRO}` in `s`: what is before it, its name, what follows.
fn next_macro(s: &str) -> Option<(&str, &str, &str)> {
    let mut from = 0;
    while let Some(open) = s[from..].find('{').map(|i| i + from) {
        let inner = &s[open + 1..];
        let end = inner
            .find(|c: char| !(c.is_ascii_uppercase() || c == '.' || c == '_'))
            .unwrap_or(inner.len());
        if end > 0 && inner[end..].starts_with('}') {
            return Some((&s[..open], &inner[..end], &inner[end + 1..]));
        }
        from = open + 1;
    }
    None
}

/// The first macro in a text that does not exist.
pub fn unknown(template: &str) -> Option<&str> {
    let mut rest = template;
    while let Some((_, name, after)) = next_macro(rest) {
        if !MACROS.iter().any(|m| m.name == name) {
            return Some(name);
        }
        rest = after;
    }
    None
}

/// Fills in the macros of one line; `None` when it has some and all of them
/// are empty, such as `Service:` for a host's own problem.
fn fill(template: &str, values: &BTreeMap<&'static str, String>) -> Option<String> {
    let (mut out, mut rest) = (String::new(), template);
    let (mut any, mut said) = (false, false);
    while let Some((before, name, after)) = next_macro(rest) {
        out.push_str(before);
        match values.get(name) {
            Some(v) => {
                any = true;
                said |= !v.is_empty();
                out.push_str(v);
            }
            None => {
                out.push('{');
                out.push_str(name);
                out.push('}');
            }
        }
        rest = after;
    }
    out.push_str(rest);
    (said || !any).then_some(out)
}

/// Subject and text from a template.
pub fn compose(subject: &str, body: &str, values: &BTreeMap<&'static str, String>) -> (String, String) {
    let mut out = String::new();
    for l in body.lines().filter_map(|l| fill(l, values)) {
        // Lines that were left out leave no gap.
        if l.trim().is_empty() && (out.is_empty() || out.ends_with("\n\n")) {
            continue;
        }
        out.push_str(l.trim_end());
        out.push('\n');
    }
    let subject = line(&fill(subject, values).unwrap_or_default(), 250);
    let subject = if subject.is_empty() {
        values.get("EVENT.NAME").cloned().unwrap_or_default()
    } else {
        subject
    };
    (subject, text(&out, 12_000))
}

static EXAMPLE_HOSTS: LazyLock<Vec<String>> =
    LazyLock::new(|| (1..=14).map(|n| format!("access-sw-{n:02}")).collect());

/// The problem and the rest that previews show.
pub fn example() -> (Problem, Frame<'static>) {
    let now = 1_797_000_000;
    let p = Problem {
        id: 1,
        host_id: 0,
        host: "core-sw-01".to_owned(),
        address: "10.20.0.1".to_owned(),
        folder_id: 1,
        place: "HQ / Network".to_owned(),
        service: "Uplink".to_owned(),
        trigger: String::new(),
        severity: "high".to_owned(),
        output: "No answer in 5 seconds".to_owned(),
        opened_at: now - 1_800,
        closed_at: None,
        close_note: String::new(),
        alert_from: None,
        pause: None,
    };
    let f = Frame {
        server: "Sentinel",
        url: Some("https://monitor.example.org"),
        now,
        since: "Wed, Dec 23, 5:42 PM",
        note: "Replacing the patch cable.",
        action: "Tell the team",
        repeats: Some(30),
        cut_off: &EXAMPLE_HOSTS,
    };
    (p, f)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn standard(event: Event<'_>, p: &Problem, f: &Frame<'_>) -> (String, String) {
        let t = STANDARD.iter().find(|t| t.event == event.key());
        let t = t.copied().unwrap_or(STANDARD[0]);
        assert_eq!(t.event, event.key());
        compose(t.subject, t.body, &values(p, event, f))
    }

    #[test]
    fn says_what_and_where() {
        let (mut p, f) = example();
        p.service = String::new();
        p.output = "No answer\r\nBcc: someone@example.org".to_owned();
        let (subject, body) = standard(Event::Opened, &p, &f);
        assert_eq!(subject, "[Sentinel] High: core-sw-01 is down");
        assert_eq!(
            body,
            "core-sw-01 is down.\n\nNo answer\nBcc: someone@example.org\n\n\
             14 other hosts cannot be reached because of it: access-sw-01, access-sw-02, access-sw-03, \
             access-sw-04, access-sw-05, access-sw-06, access-sw-07, access-sw-08, access-sw-09, \
             access-sw-10 and 4 more.\n\n\
             Host: core-sw-01\nWhere: HQ / Network\nSeverity: High\nSince: Wed, Dec 23, 5:42 PM"
        );
        p.close_note = "Host paused".to_owned();
        let (subject, body) = standard(Event::Resolved(600), &p, &f);
        assert_eq!(subject, "[Sentinel] core-sw-01 is back up");
        assert!(
            body.starts_with("\"core-sw-01 is down\" is over after 10 minutes.\n\nHost paused\n\nHost: "),
            "{body}"
        );
        let (subject, body) = standard(Event::Acknowledged("Alex"), &p, &f);
        assert_eq!(subject, "[Sentinel] Alex is on it: core-sw-01 is down");
        assert!(
            body.starts_with("Alex is on it.\n\nReplacing the patch cable.\n\nNo answer"),
            "{body}"
        );
    }

    #[test]
    fn values_are_never_templates_and_stay_on_their_line() {
        let (mut p, f) = example();
        p.host = "evil\r\nBcc: a@example.org {SERVER.NAME}\u{202e}".to_owned();
        p.service = "x".repeat(500);
        let (subject, _) = standard(Event::Acknowledged("Alex\nB"), &p, &f);
        assert!(
            subject.starts_with("[Sentinel] Alex B is on it: evil Bcc: a@example.org {SERVER.NAME}: xxx"),
            "{subject}"
        );
        assert!(!subject.contains(['\r', '\n']) && subject.chars().count() <= 250);
    }

    #[test]
    fn a_port_that_is_down_says_so() {
        let (mut p, _) = example();
        p.host = "core-sw-01".to_owned();
        p.trigger = String::new();
        p.service = "Interface 0/26 (Kitchen camera)".to_owned();
        p.output = "The port is down.".to_owned();
        assert_eq!(title(&p), "core-sw-01: Interface 0/26 (Kitchen camera) is down");
        p.output = "Up, 1 Gbit/s.".to_owned();
        assert_eq!(title(&p), "core-sw-01: Interface 0/26 (Kitchen camera)");
    }

    #[test]
    fn a_stopped_agent_is_not_a_server_that_is_down() {
        let (mut p, _) = example();
        (p.host, p.service, p.trigger) = ("web-01".to_owned(), String::new(), String::new());
        p.output = format!("{STOPPED} No report for 1 min 45 s.");
        assert_eq!(title(&p), "The agent on web-01 was stopped");
        p.output = "The host was shut down or restarted on purpose. No report for 2 min.".to_owned();
        assert_eq!(title(&p), "web-01 is down");
    }

    #[test]
    fn every_text_uses_known_macros() {
        for t in STANDARD {
            assert_eq!(unknown(t.subject), None, "{}", t.event);
            assert_eq!(unknown(t.body), None, "{}", t.event);
        }
        let (p, f) = example();
        let v = values(&p, Event::Opened, &f);
        assert!(MACROS.iter().all(|m| v.contains_key(m.name)) && v.len() == MACROS.len());
        assert_eq!(unknown("{ok} {} {HOST.NAME} {HOST.NMAE}"), Some("HOST.NMAE"));
        let (s, b) = compose("{USER.NAME}", "a {b} {\n{USER.NAME}\n\n\nc {HOST.NAME", &v);
        assert_eq!(
            (s.as_str(), b.as_str()),
            ("core-sw-01: Uplink", "a {b} {\n\nc {HOST.NAME")
        );
    }

    #[test]
    fn names_the_hosts_cut_off() {
        let names = |n: usize| (1..=n).map(|n| format!("sw-{n}")).collect::<Vec<_>>();
        let says = "other hosts cannot be reached because of it: sw-1";
        assert_eq!(affected(&[], false), "");
        assert_eq!(
            affected(&names(1), false),
            "1 other host cannot be reached because of it: sw-1."
        );
        assert_eq!(affected(&names(2), false), format!("2 {says} and sw-2."));
        assert_eq!(affected(&names(3), false), format!("3 {says}, sw-2 and sw-3."));
        assert!(affected(&names(12), false).ends_with(", sw-10 and 2 more."));
        assert_eq!(affected(&names(2), true), "Running there: sw-1 and sw-2.");
    }

    #[test]
    fn times() {
        for (s, want) in [
            (59, "less than a minute"),
            (60, "1 minute"),
            (3_600, "60 minutes"),
            (7_200, "2 hours"),
            (172_800, "2 days"),
        ] {
            assert_eq!(lasted(s), want);
        }
    }
}
