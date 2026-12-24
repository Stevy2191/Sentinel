//! What an alert says (phase 2; per-channel templates come with D2). Plain
//! text; names and outputs come from devices, so nothing in them may break
//! out of the subject line.

use sentinel_store::alerts::Problem;
use serde_json::{Value, json};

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

/// What goes around the problem.
#[derive(Debug, Clone, Copy)]
pub struct Frame<'a> {
    /// This server's name.
    pub server: &'a str,
    /// Its address, without a slash at the end.
    pub url: Option<&'a str>,
    /// When it opened, in the reader's time.
    pub since: &'a str,
    /// What someone wrote.
    pub note: &'a str,
    /// The action.
    pub action: &'a str,
    /// Said again this often until someone acknowledges it.
    pub repeats: Option<u32>,
    /// It goes out by email, so the text also holds the link and why it was
    /// sent. Other channels are chats and phones: short, with
    /// [`links`] apart from the text.
    pub email: bool,
}

/// Links for channels that show them apart from the text: to the problem,
/// or for a test to Sentinel.
pub fn links(url: Option<&str>, problem: Option<i64>) -> Value {
    match (url, problem) {
        (Some(url), Some(id)) => json!([{"label": "Open problem", "url": format!("{url}/problems/{id}")}]),
        (Some(url), None) => json!([{"label": "Open Sentinel", "url": url}]),
        (None, _) => json!([]),
    }
}

/// One line without anything that is not text, at most `max` characters.
fn line(text: &str, max: usize) -> String {
    let clean: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let clean = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    if clean.chars().count() <= max {
        return clean;
    }
    let mut short: String = clean.chars().take(max.saturating_sub(1)).collect();
    short.push('…');
    short
}

/// Text of several lines, without other control characters.
fn text(t: &str, max: usize) -> String {
    let clean: String = t
        .chars()
        .filter(|c| *c == '\n' || !c.is_control())
        .take(max)
        .collect();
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

/// `core-sw-01 is down`, `nas-01: Backup` or `nas-01: Disk almost full`.
pub fn title(p: &Problem) -> String {
    let what = if p.trigger.is_empty() {
        &p.service
    } else {
        &p.trigger
    };
    if what.is_empty() {
        format!("{} is down", line(&p.host, 100))
    } else {
        format!("{}: {}", line(&p.host, 100), line(what, 100))
    }
}

/// Subject and text.
pub fn compose(p: &Problem, event: Event<'_>, f: &Frame<'_>) -> (String, String) {
    let title = title(p);
    let level = severity(&p.severity);
    let (headline, body_first) = match event {
        Event::Opened => (format!("{level}: {title}"), format!("{title}.")),
        Event::StillOpen(s) => (
            format!("Still open after {}: {title}", lasted(s)),
            format!("{title}. Nobody has acknowledged it in {}.", lasted(s)),
        ),
        Event::Resolved(s) => (
            format!("Resolved: {title}"),
            format!("\"{title}\" is over after {}.", lasted(s)),
        ),
        Event::Acknowledged(who) => {
            let who = line(who, 80);
            (format!("{who} is on it: {title}"), format!("{who} is on it."))
        }
        Event::Worse => (
            format!("Now {level}: {title}"),
            format!("{title}. It got worse: it is {level} now."),
        ),
        Event::Comment(who) => {
            let who = line(who, 80);
            (format!("{who} commented: {title}"), format!("{who} wrote:"))
        }
    };
    let mut parts = vec![body_first];
    let note = text(f.note, 5_000);
    if !note.is_empty() {
        parts.push(note);
    }
    let over = matches!(event, Event::Resolved(_));
    let said = text(if over { &p.close_note } else { &p.output }, 2_000);
    if !said.is_empty() {
        parts.push(said);
    }
    if p.hosts_cut_off > 0 {
        let s = if p.hosts_cut_off == 1 { "" } else { "s" };
        parts.push(format!(
            "{} other host{s} cannot be reached because of it.",
            p.hosts_cut_off
        ));
    }
    let mut facts = vec![format!("Host: {}", line(&p.host, 200))];
    if !p.place.is_empty() {
        facts.push(format!("Where: {}", line(&p.place, 300)));
    }
    if !p.service.is_empty() {
        facts.push(format!("Service: {}", line(&p.service, 200)));
    }
    facts.push(format!("Severity: {level}"));
    facts.push(format!("Since: {}", f.since));
    parts.push(facts.join("\n"));
    let subject = line(&format!("[{}] {headline}", f.server), 250);
    if !f.email {
        return (subject, parts.join("\n\n"));
    }
    if let Some(url) = f.url {
        parts.push(format!("{url}/problems/{}", p.id));
    }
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
    parts.push(format!("--\n{why}"));
    (subject, parts.join("\n\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn problem() -> Problem {
        Problem {
            id: 7,
            host_id: 1,
            host: "core-sw-01".to_owned(),
            folder_id: 1,
            place: "HQ / Network".to_owned(),
            service: String::new(),
            trigger: String::new(),
            severity: "high".to_owned(),
            output: "No answer\r\nBcc: someone@example.org".to_owned(),
            opened_at: 0,
            closed_at: None,
            close_note: String::new(),
            alert_from: Some(0),
            pause: None,
            hosts_cut_off: 14,
        }
    }

    #[test]
    fn says_what_where_and_why() {
        let f = Frame {
            server: "Sentinel",
            url: Some("https://monitor.example.org"),
            since: "Wed, Dec 23, 5:42 PM",
            note: "",
            action: "Tell the team",
            repeats: Some(30),
            email: true,
        };
        let (subject, body) = compose(&problem(), Event::Opened, &f);
        assert_eq!(subject, "[Sentinel] High: core-sw-01 is down");
        assert_eq!(
            body,
            "core-sw-01 is down.\n\nNo answer\nBcc: someone@example.org\n\n\
             14 other hosts cannot be reached because of it.\n\n\
             Host: core-sw-01\nWhere: HQ / Network\nSeverity: High\nSince: Wed, Dec 23, 5:42 PM\n\n\
             https://monitor.example.org/problems/7\n\n\
             --\nSent by Sentinel because of the alert action \"Tell the team\". It comes again every \
             30 minutes until someone acknowledges the problem or it is over."
        );
        let (_, chat) = compose(&problem(), Event::Opened, &Frame { email: false, ..f });
        assert!(chat.ends_with("Since: Wed, Dec 23, 5:42 PM"), "{chat}");
        assert_eq!(
            links(f.url, Some(7))[0]["url"],
            "https://monitor.example.org/problems/7"
        );
        let mut p = problem();
        p.host = "evil\r\nBcc: a@example.org".to_owned();
        p.service = "x".repeat(500);
        let (subject, _) = compose(&p, Event::Acknowledged("Alex\nB"), &f);
        assert!(
            subject.starts_with("[Sentinel] Alex B is on it: evil Bcc: a@example.org: xxx"),
            "{subject}"
        );
        assert!(!subject.contains(['\r', '\n']) && subject.chars().count() <= 250);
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
