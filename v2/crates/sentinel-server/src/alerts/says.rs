//! What is wrong, in plain words, from the name of a check and what it said:
//! "Black toner is low", not "Black toner". Alerts, reports and webhooks use
//! it. The web app has the same in `web/src/problems/says.ts`; both are
//! tested with `web/src/problems/says.json`.

/// What a check of a value says after the words that a person wrote for it.
pub const GIVES: &str = ". The device gives \"";

/// How the check of a port begins when that is down.
const PORT_DOWN: &str = "The port is down";

/// Of a host; the other titles have its name in front.
pub const NO_ANSWER: &str = "Doesn't answer ping";

/// Names that say how it should be, and what it is when it is not.
const GOOD: [(&str, &str); 6] = [
    (" works", " does not work"),
    (" is up", " is down"),
    (" is online", " is offline"),
    (" is running", " is not running"),
    (" is reachable", " is not reachable"),
    (" is OK", " is not OK"),
];

/// How a title reads once it is over.
const OVER: [(&str, &str); 10] = [
    (" is down", " is back up"),
    (" does not work", " works again"),
    (" is offline", " is back online"),
    (" is not running", " is running again"),
    (" is not reachable", " is reachable again"),
    (" is not OK", " is OK again"),
    (" doesn't answer ping", " answers ping again"),
    (" is low", " is no longer low"),
    (" is high", " is no longer high"),
    (" is almost full", " has room again"),
];

/// What is wrong with a service. `None`: its name is all there is to say.
pub fn wrong(service: &str, output: &str) -> Option<String> {
    if service.is_empty() {
        return None;
    }
    // The words of the person who added it.
    if let Some((means, _)) = output.split_once(GIVES) {
        let first = means.split(". ").next().unwrap_or(means).trim();
        if !first.is_empty() {
            return Some(first.to_owned());
        }
    }
    if output.starts_with(PORT_DOWN) {
        return Some(format!("{service} is down"));
    }
    if service == "Ping" {
        if output.starts_with("CRITICAL: No replies from ") {
            return Some(NO_ANSWER.to_owned());
        }
        if output.contains("% loss (limit ") {
            return Some("Ping loses packets".to_owned());
        }
        if output.contains(": Round trip ") && output.contains(" (limit ") {
            return Some("Ping is slow".to_owned());
        }
    }
    if output.starts_with("CRITICAL")
        || (output.starts_with(&GIVES[2..]) && output.contains("\", but it should "))
    {
        for (good, bad) in GOOD {
            if let Some(name) = service.strip_suffix(good) {
                return Some(format!("{name}{bad}"));
            }
        }
    }
    if service.starts_with("Certificate") || service.starts_with("Domain") {
        if output.contains(" expired on ") {
            return Some(format!("{service} has expired"));
        }
        if output.contains(" expires ") && !output.starts_with("OK") {
            return Some(format!("{service} expires soon"));
        }
    }
    // "Network errors eth0 is high" is no English: those keep their name.
    let many = |w: &str| w.ends_with('s') && !w.ends_with("ss");
    if service.split(' ').take(2).any(many) {
        return None;
    }
    let at = |l: &str| output.split_once(&format!(", {l} at ")).map(|(_, rest)| rest);
    let level = at("CRIT").or_else(|| at("WARN"));
    let (low, high) = level.map_or_else(
        || (output.contains(" until above "), output.contains(" until below ")),
        |rest| {
            let low = rest.split(", ").next().is_some_and(|l| l.contains(" or less"));
            (low, !low)
        },
    );
    if low {
        Some(format!("{service} is low"))
    } else if high
        && (service.starts_with("Disk") || service.starts_with("Storage"))
        && !service.ends_with(" busy")
    {
        Some(format!("{service} is almost full"))
    } else if high {
        Some(format!("{service} is high"))
    } else {
        None
    }
}

/// A title once the problem is over: "core-sw-01 is back up".
pub fn over(title: &str) -> String {
    OVER.iter()
        .find_map(|(bad, good)| Some(format!("{}{good}", title.strip_suffix(bad)?)))
        .unwrap_or_else(|| format!("Resolved: {title}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::alerts::message::title_of;

    #[test]
    fn titles_are_those_of_the_web_app() {
        let cases: Vec<[String; 3]> =
            serde_json::from_str(include_str!("../../../../web/src/problems/says.json")).expect("is JSON");
        for [service, output, title] in cases {
            assert_eq!(
                title_of("sw-01", &service, "", &output),
                title,
                "{service}: {output}"
            );
        }
    }

    #[test]
    fn what_is_over_reads_so() {
        assert_eq!(over("core-sw-01 is down"), "core-sw-01 is back up");
        assert_eq!(over("fw-01: Line 2 does not work"), "fw-01: Line 2 works again");
        assert_eq!(over("nas-01: Backup"), "Resolved: nas-01: Backup");
    }
}
