//! Reads the status feed of a vendor: the JSON of Statuspage and its like,
//! and RSS or Atom. All of it is untrusted.

use jiff::Timestamp;
use sentinel_state::ServiceState;
use serde_json::Value;

/// Longest text that is taken over from a feed.
const LONGEST: usize = 200;
/// Most parts and notices that are read.
const MOST: usize = 2000;
/// An open notice counts this long after its last change (seconds): a feed of
/// notices does not always say when one is over.
const FRESH: i64 = 86_400;
/// So many notices are named.
const NAMED: usize = 3;

/// One part of a service, such as "Webex Calling".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    /// Its name; with its group before it when it is in one.
    pub name: String,
    /// How it is.
    pub state: ServiceState,
    /// The same, in the vendor's word.
    pub word: String,
}

/// Something the vendor wrote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    /// Its title.
    pub title: String,
    /// The parts it is about; empty when it does not say.
    pub about: Vec<String>,
    /// All the text, to look for words in.
    text: String,
    /// When it last changed (Unix seconds).
    at: Option<i64>,
}

/// What a vendor says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Feed {
    /// It says how each part is.
    Parts {
        /// The service as a whole, when it says that.
        whole: Option<(ServiceState, String)>,
        /// Its parts.
        parts: Vec<Part>,
        /// What is going on now.
        notices: Vec<Notice>,
    },
    /// Only notices, the way a news feed has them.
    Notices(Vec<Notice>),
}

/// Plain text on one line, cut to a length that fits.
fn clean(text: &str) -> String {
    let words: Vec<&str> = text
        .split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|w| !w.is_empty())
        .collect();
    let line = words.join(" ");
    if line.chars().count() <= LONGEST {
        return line;
    }
    let cut: String = line.chars().take(LONGEST - 1).collect();
    format!("{}…", cut.trim_end())
}

/// Without its HTML tags.
fn untagged(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut inside = false;
    for c in html.chars() {
        match c {
            '<' => inside = true,
            '>' if inside => {
                inside = false;
                out.push(' ');
            }
            _ if !inside => out.push(c),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The state that a vendor's word stands for.
fn level(word: &str) -> Option<ServiceState> {
    let word = word.trim().to_ascii_lowercase().replace(['_', '-'], " ");
    Some(match word.as_str() {
        "operational" | "available" | "none" | "ok" | "green" | "up" | "operating normally" => {
            ServiceState::Ok
        }
        "degraded performance"
        | "degraded"
        | "minor"
        | "yellow"
        | "partial outage"
        | "active"
        | "under maintenance"
        | "maintenance" => ServiceState::Warning,
        "major outage" | "major" | "critical" | "red" | "outage" | "down" => ServiceState::Critical,
        _ => return None,
    })
}

fn word_of(word: &str) -> String {
    clean(&word.replace('_', " ")).to_lowercase()
}

fn str_at<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or_default()
}

fn list_at<'a>(v: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    v.get(key)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .take(MOST)
}

/// Reads a feed, whatever kind it is.
pub fn read(body: &[u8]) -> Result<Feed, &'static str> {
    const NOT: &str = "This is not a status feed that Sentinel can read.";
    let text = String::from_utf8_lossy(body);
    let text = text.trim_start_matches('\u{feff}').trim_start();
    if text.starts_with('{') {
        let json: Value = serde_json::from_str(text).map_err(|_| NOT)?;
        json_feed(&json).ok_or(NOT)
    } else if text.starts_with('<') {
        xml_feed(text).ok_or(NOT)
    } else {
        Err(NOT)
    }
}

/// Statuspage (`/api/v2/summary.json`), Webex (`/index.json`) and Slack
/// (`/api/v2.0.0/current`).
fn json_feed(json: &Value) -> Option<Feed> {
    let notices = |key: &str| {
        list_at(json, key)
            .filter(|i| !matches!(str_at(i, "status"), "resolved" | "postmortem" | "completed"))
            .map(|i| Notice {
                title: clean(match str_at(i, "name") {
                    "" => str_at(i, "title"),
                    name => name,
                }),
                about: list_at(i, "components")
                    .map(|c| clean(str_at(c, "name")))
                    .collect(),
                text: String::new(),
                at: None,
            })
            .filter(|n| !n.title.is_empty())
            .collect::<Vec<_>>()
    };
    if json.get("active_incidents").is_some() {
        let worst = list_at(json, "active_incidents").any(|i| str_at(i, "type") == "outage");
        let whole = match (str_at(json, "status"), worst) {
            ("ok", _) => (ServiceState::Ok, String::new()),
            (_, true) => (ServiceState::Critical, "outage".to_owned()),
            (_, false) => (ServiceState::Warning, "having issues".to_owned()),
        };
        return Some(Feed::Parts {
            whole: Some(whole),
            parts: Vec::new(),
            notices: notices("active_incidents"),
        });
    }
    let groups: std::collections::HashMap<&str, &str> = list_at(json, "components")
        .filter(|c| c.get("group").and_then(Value::as_bool) == Some(true))
        .map(|c| (str_at(c, "id"), str_at(c, "name")))
        .collect();
    let parts: Vec<Part> = list_at(json, "components")
        .filter(|c| c.get("group").and_then(Value::as_bool) != Some(true))
        .filter_map(|c| {
            let name = clean(str_at(c, "name"));
            let word = str_at(c, "status");
            Some(Part {
                name: match groups.get(str_at(c, "group_id")) {
                    Some(g) if !name.is_empty() => format!("{}: {name}", clean(g)),
                    _ if name.is_empty() => return None,
                    _ => name,
                },
                state: level(word).unwrap_or(ServiceState::Unknown),
                word: word_of(word),
            })
        })
        .collect();
    let status = json.get("status");
    let whole = status.and_then(|s| Some((level(str_at(s, "indicator"))?, clean(str_at(s, "description")))));
    (whole.is_some() || !parts.is_empty()).then(|| Feed::Parts {
        whole,
        parts,
        notices: notices("incidents"),
    })
}

fn when(text: &str) -> Option<i64> {
    let text = text.trim();
    text.parse::<Timestamp>()
        .ok()
        .or_else(|| {
            // Time zones as words are common in RSS, and all of these are UTC.
            let utc = ["GMT", "UTC", "UT", "Z"]
                .iter()
                .find_map(|z| text.strip_suffix(z))
                .map(|t| format!("{} +0000", t.trim_end()));
            jiff::fmt::rfc2822::DateTimeParser::new()
                .relaxed_weekday(true)
                .parse_timestamp(utc.as_deref().unwrap_or(text))
                .ok()
        })
        .map(Timestamp::as_second)
}

fn xml_feed(text: &str) -> Option<Feed> {
    // No DTDs (the default), so no entities that grow.
    let options = roxmltree::ParsingOptions {
        nodes_limit: 200_000,
        ..roxmltree::ParsingOptions::default()
    };
    let doc = roxmltree::Document::parse_with_options(text, options).ok()?;
    if !matches!(doc.root_element().tag_name().name(), "rss" | "RDF" | "feed") {
        return None;
    }
    let mut notices = Vec::new();
    let mut parts = Vec::new();
    for item in doc
        .descendants()
        .filter(|n| matches!(n.tag_name().name(), "item" | "entry"))
        .take(MOST)
    {
        let child = |names: &[&str]| {
            names.iter().find_map(|name| {
                let node = item.children().find(|c| c.tag_name().name() == *name)?;
                let all: String = node
                    .descendants()
                    .filter(roxmltree::Node::is_text)
                    .filter_map(|t| t.text())
                    .collect();
                (!all.trim().is_empty()).then_some(all)
            })
        };
        let title = clean(&untagged(&child(&["title"]).unwrap_or_default()));
        // "Zoho Desk - Operational", or a status of its own.
        let said = child(&["status"]).map(|w| (title.clone(), w)).or_else(|| {
            title
                .rsplit_once(" - ")
                .map(|(n, w)| (n.to_owned(), w.to_owned()))
        });
        if let Some((name, word)) = said
            && let Some(state) = level(&word)
        {
            parts.push(Part {
                name,
                state,
                word: word_of(&word),
            });
        }
        notices.push(Notice {
            text: untagged(&child(&["description", "content", "summary", "encoded"]).unwrap_or_default()),
            at: child(&["updated", "pubDate", "published", "date"]).and_then(|t| when(&t)),
            about: Vec::new(),
            title,
        });
    }
    if !parts.is_empty() && parts.len() == notices.len() {
        return Some(Feed::Parts {
            whole: None,
            parts,
            notices: Vec::new(),
        });
    }
    Some(Feed::Notices(notices))
}

impl Notice {
    /// Whether it says that the trouble is over. Work that is only planned is
    /// no trouble either.
    fn over(&self) -> bool {
        const TITLE: [&str; 5] = [
            "resolved",
            "completed",
            "operating normally",
            "scheduled",
            "planned maintenance",
        ];
        const TEXT: [&str; 9] = [
            "resolved -",
            "completed -",
            "operating normally",
            "been resolved",
            "been completed",
            "is resolved",
            "is now resolved",
            "scheduled -",
            "this is a scheduled event",
        ];
        let (title, text) = (self.title.to_lowercase(), self.text.to_lowercase());
        let unsolved = title.contains("unresolved") || title.contains("not resolved");
        (!unsolved && TITLE.iter().any(|w| title.contains(w))) || TEXT.iter().any(|w| text.contains(w))
    }

    fn mentions(&self, only: &[String]) -> bool {
        let all = format!("{} {}", self.title, self.text).to_lowercase();
        only.is_empty() || only.iter().any(|w| all.contains(&w.to_lowercase()))
    }
}

/// The first few, and how many more.
fn named<'a>(all: impl Iterator<Item = &'a str>) -> String {
    let all: Vec<&str> = all.collect();
    let mut out = all.iter().take(NAMED).copied().collect::<Vec<_>>().join("; ");
    if all.len() > NAMED {
        out.push_str(&format!("; and {} more", all.len() - NAMED));
    }
    out
}

fn worst<'a>(parts: impl Iterator<Item = &'a Part>) -> ServiceState {
    parts
        .map(|p| p.state)
        .max_by_key(|s| s.rank())
        .unwrap_or(ServiceState::Ok)
}

impl Feed {
    /// The parts one can choose from.
    pub fn parts(&self) -> &[Part] {
        match self {
            Self::Parts { parts, .. } => parts,
            Self::Notices(_) => &[],
        }
    }

    /// How the service is, and why. `only`: just these parts count; in a feed
    /// of notices, just those with one of these words in them.
    pub fn judge(&self, only: &[String], now: i64) -> (ServiceState, String) {
        match self {
            Self::Parts {
                whole,
                parts,
                notices,
            } => {
                let is = |p: &Part, name: &String| p.name.to_lowercase() == name.to_lowercase();
                if let Some(gone) = only.iter().find(|n| !parts.iter().any(|p| is(p, n))) {
                    return (
                        ServiceState::Unknown,
                        format!("Their status page has no part \"{}\" any more.", clean(gone)),
                    );
                }
                let mine: Vec<&Part> = parts
                    .iter()
                    .filter(|p| only.is_empty() || only.iter().any(|n| is(p, n)))
                    .collect();
                let (state, mut said) = match whole {
                    Some((state, text)) if only.is_empty() => (*state, text.clone()),
                    _ => (worst(mine.iter().copied()), String::new()),
                };
                if state == ServiceState::Ok {
                    return (state, "They report no trouble.".to_owned());
                }
                let bad: Vec<String> = mine
                    .iter()
                    .filter(|p| p.state != ServiceState::Ok)
                    .map(|p| format!("{} {}", p.name, p.word))
                    .collect();
                if !bad.is_empty() {
                    said = named(bad.iter().map(String::as_str));
                }
                // "Webex Calling" is a part of the notice about "Calling: Webex Calling".
                let ours = |n: &&Notice| {
                    only.is_empty()
                        || n.about.is_empty()
                        || n.about.iter().any(|a| {
                            let a = a.to_lowercase();
                            mine.iter().any(|p| {
                                let name = p.name.to_lowercase();
                                name == a || name.ends_with(&format!(": {a}"))
                            })
                        })
                };
                let why = named(notices.iter().filter(ours).map(|n| n.title.as_str()));
                let text = [said, why]
                    .into_iter()
                    .filter(|t| !t.is_empty())
                    .collect::<Vec<_>>()
                    .join(". ");
                (state, format!("They report: {}.", text.trim_end_matches('.')))
            }
            Self::Notices(all) => {
                let open: Vec<&str> = all
                    .iter()
                    .filter(|n| n.at.is_none_or(|at| at > now - FRESH))
                    .filter(|n| !n.title.is_empty() && !n.over() && n.mentions(only))
                    .map(|n| n.title.as_str())
                    .collect();
                if open.is_empty() {
                    (ServiceState::Ok, "They have no open notice.".to_owned())
                } else {
                    let text = named(open.into_iter());
                    (
                        ServiceState::Warning,
                        format!("They report: {}.", text.trim_end_matches('.')),
                    )
                }
            }
        }
    }
}

/// The feeds that a web page names in its head.
pub fn linked(html: &str) -> Vec<String> {
    static LINK: std::sync::LazyLock<Option<(regex::Regex, regex::Regex)>> = std::sync::LazyLock::new(|| {
        Some((
            regex::Regex::new(r#"(?is)<link\b[^>]{0,2000}application/(?:rss|atom)\+xml[^>]{0,2000}>"#)
                .ok()?,
            regex::Regex::new(r#"(?is)\bhref\s*=\s*["']([^"']{1,2000})["']"#).ok()?,
        ))
    });
    let Some((link, href)) = LINK.as_ref() else {
        return Vec::new();
    };
    link.find_iter(html)
        .filter_map(|l| Some(href.captures(l.as_str())?.get(1)?.as_str().replace("&amp;", "&")))
        .take(3)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn of(json: Value) -> Feed {
        read(json.to_string().as_bytes()).unwrap_or_else(|e| panic!("{e}"))
    }

    fn only(names: &[&str]) -> Vec<String> {
        names.iter().map(|n| (*n).to_owned()).collect()
    }

    fn page() -> Value {
        json!({
            "page": {"name": "Example Meet"},
            "status": {"indicator": "major", "description": "Partial System Outage"},
            "components": [
                {"id": "g", "name": "Meetings", "status": "major_outage", "group": true},
                {"id": "a", "name": "Join", "status": "major_outage", "group": false, "group_id": "g"},
                {"id": "b", "name": "Chat", "status": "operational", "group": false, "group_id": null},
                {"id": "c", "name": "Phone", "status": "degraded_performance"}
            ],
            "incidents": [
                {"name": "People cannot join", "status": "investigating", "components": [{"name": "Join"}]},
                {"name": "An old one", "status": "resolved"}
            ],
            "scheduled_maintenances": [{"name": "Later", "status": "scheduled"}]
        })
    }

    #[test]
    fn a_status_page() {
        let f = of(page());
        let names: Vec<&str> = f.parts().iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["Meetings: Join", "Chat", "Phone"]);
        assert_eq!(
            f.judge(&[], 0),
            (
                ServiceState::Critical,
                "They report: Meetings: Join major outage; Phone degraded performance. People cannot join."
                    .to_owned()
            )
        );
        assert_eq!(
            f.judge(&only(&["chat"]), 0),
            (ServiceState::Ok, "They report no trouble.".to_owned())
        );
        // The notice is about another part.
        assert_eq!(
            f.judge(&only(&["Phone"]), 0),
            (
                ServiceState::Warning,
                "They report: Phone degraded performance.".to_owned()
            )
        );
        assert_eq!(f.judge(&only(&["Fax"]), 0).0, ServiceState::Unknown);
    }

    #[test]
    fn a_page_that_is_fine_or_only_says_so() {
        let fine = of(
            json!({"status": {"indicator": "none", "description": "All Systems Operational"}, "components": []}),
        );
        assert_eq!(fine.judge(&[], 0).0, ServiceState::Ok);
        let webex = of(json!({"status": {"indicator": "yellow", "description": "Some trouble"}}));
        assert_eq!(
            webex.judge(&[], 0),
            (ServiceState::Warning, "They report: Some trouble.".to_owned())
        );
        let slack = of(
            json!({"status": "active", "active_incidents": [{"title": "Slow messages", "type": "incident", "status": "active"}]}),
        );
        assert_eq!(
            slack.judge(&[], 0),
            (
                ServiceState::Warning,
                "They report: having issues. Slow messages.".to_owned()
            )
        );
        assert_eq!(
            of(json!({"status": "ok", "active_incidents": []}))
                .judge(&[], 0)
                .0,
            ServiceState::Ok
        );
        assert!(read(b"{\"hello\": 1}").is_err());
        assert!(read(b"Hello").is_err());
        assert!(read(b"<html><body>Hi</body></html>").is_err());
    }

    fn rss(items: &str) -> Feed {
        let text = format!(
            "<?xml version=\"1.0\"?><rss version=\"2.0\"><channel><title>T</title>{items}</channel></rss>"
        );
        read(text.as_bytes()).unwrap_or_else(|e| panic!("{e}"))
    }

    #[test]
    fn a_feed_with_a_line_for_each_part() {
        let f = rss(
            "<item><title>Example Desk - Operational</title></item><item><title>Example CRM - Major Outage</title></item>",
        );
        assert_eq!(f.judge(&only(&["Example Desk"]), 0).0, ServiceState::Ok);
        assert_eq!(
            f.judge(&[], 0),
            (
                ServiceState::Critical,
                "They report: Example CRM major outage.".to_owned()
            )
        );
        let one = rss("<item><title>Admin center</title><status>Available</status></item>");
        assert_eq!(one.judge(&[], 0).0, ServiceState::Ok);
    }

    #[test]
    fn a_feed_of_notices() {
        let now = when("Fri, 25 Dec 2026 12:00:00 GMT").unwrap_or_default();
        assert_eq!(now, 1_798_200_000);
        assert_eq!(when("2026-12-25T12:00:00+00:00"), Some(now));
        assert_eq!(when("Fri, 25 Dec 2026 04:00:00 -0800"), Some(now));
        let f = rss(
            "<item><title>Mail is slow in us-east</title><pubDate>Fri, 25 Dec 2026 11:00:00 GMT</pubDate><description><![CDATA[<p><b>Investigating</b> - We look into it.</p>]]></description></item>\
             <item><title>Chat is down</title><pubDate>Fri, 25 Dec 2026 10:00:00 GMT</pubDate><description>&lt;strong&gt;Resolved&lt;/strong&gt; - It is over.</description></item>\
             <item><title>RESOLVED: Drive</title><pubDate>Fri, 25 Dec 2026 10:00:00 GMT</pubDate></item>\
             <item><title>Long ago</title><pubDate>Mon, 21 Dec 2026 10:00:00 GMT</pubDate></item>",
        );
        assert_eq!(
            f.judge(&[], now),
            (
                ServiceState::Warning,
                "They report: Mail is slow in us-east.".to_owned()
            )
        );
        assert_eq!(f.judge(&only(&["us-west"]), now).0, ServiceState::Ok);
        assert_eq!(f.judge(&only(&["US-EAST"]), now).0, ServiceState::Warning);
        assert_eq!(rss("").judge(&[], now).0, ServiceState::Ok);
        let atom = read(b"<feed xmlns=\"http://www.w3.org/2005/Atom\"><entry><title>Trouble</title><updated>2026-12-25T11:59:00Z</updated></entry></feed>");
        assert_eq!(atom.map(|f| f.judge(&[], now).0), Ok(ServiceState::Warning));
    }

    #[test]
    fn no_entities_and_no_long_text() {
        assert!(read(b"<!DOCTYPE rss [<!ENTITY a \"aaaa\">]><rss><channel><item><title>&a;</title></item></channel></rss>").is_err());
        let f = rss(&format!("<item><title>{}</title></item>", "x".repeat(5000)));
        assert!(f.judge(&[], 0).1.chars().count() < 250);
    }

    #[test]
    fn the_feeds_of_a_page() {
        let html = r#"<head><link rel="alternate" type="application/rss+xml" href="/history.rss?a=1&amp;b=2"><link rel="stylesheet" href="x.css"></head>"#;
        assert_eq!(linked(html), ["/history.rss?a=1&b=2"]);
    }
}
