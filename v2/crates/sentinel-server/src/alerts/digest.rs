//! Several messages to one address in one (phase 2, D6): what is new, what
//! is still open, what changed and what is over, worst first. How long
//! messages wait for each other is in `sentinel_store::alerts::claim`.

use std::collections::BTreeMap;

use sentinel_store::alerts::Outgoing;
use serde_json::{Value, json};

use super::actions::rank;
use super::message::severity;

/// Most lines under one heading.
const LINES: usize = 30;

fn known<'a>(m: &'a Outgoing, name: &str) -> &'a str {
    m.macros[name].as_str().unwrap_or_default()
}

fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// One message that says what all of these say. A single one stays as it
/// is.
pub fn merge(mut group: Vec<Outgoing>) -> Option<Outgoing> {
    if group.len() < 2 {
        return group.pop();
    }
    // Worst first, then as they came.
    group.sort_by_key(|m| {
        (
            std::cmp::Reverse(rank(m.severity.as_deref().unwrap_or_default())),
            m.id,
        )
    });
    let server = known(&group[0], "SERVER.NAME").to_owned();
    let prefix = format!("[{server}] ");
    let mut lines: BTreeMap<u8, Vec<String>> = BTreeMap::new();
    for m in &group {
        let level = severity(m.severity.as_deref().unwrap_or_default());
        let (part, line) = match m.kind.as_str() {
            "problem" => {
                let place = known(m, "HOST.PLACE");
                let place = if place.is_empty() {
                    String::new()
                } else {
                    format!(" ({place})")
                };
                (0, format!("{level}: {}{place}", m.problem))
            }
            "repeat" => (
                1,
                format!("{level}: {}, for {}", m.problem, known(m, "EVENT.DURATION")),
            ),
            "recovery" => (3, format!("{}, after {}", m.problem, known(m, "EVENT.DURATION"))),
            _ => (
                2,
                m.subject.strip_prefix(&prefix).unwrap_or(&m.subject).to_owned(),
            ),
        };
        let part = lines.entry(part).or_default();
        if !part.contains(&line) {
            part.push(line);
        }
    }
    let of = |part: u8| lines.get(&part).map_or(0, Vec::len);
    let mut says = Vec::new();
    for (n, one, many) in [
        (of(0), "new problem", "new problems"),
        (of(1), "still open", "still open"),
        (of(2), "update", "updates"),
        (of(3), "over", "over"),
    ] {
        if n > 0 {
            says.push(count(n, one, many));
        }
    }
    let worst = group
        .iter()
        .filter(|m| matches!(m.kind.as_str(), "problem" | "repeat"))
        .find_map(|m| m.severity.clone());
    let level = worst
        .as_deref()
        .map(|w| format!(" (worst: {})", severity(w)))
        .unwrap_or_default();
    let body: Vec<String> = lines
        .iter()
        .map(|(part, l)| {
            let title = ["New problems", "Still open", "Updates", "Over"][usize::from(*part)];
            let mut out = vec![format!("{title}:")];
            out.extend(l.iter().take(LINES).map(|l| format!("- {l}")));
            if l.len() > LINES {
                out.push(format!("- and {} more", l.len() - LINES));
            }
            out.join("\n")
        })
        .collect();
    // The list of problems is where the page of one is, without its number.
    let list = group
        .iter()
        .find_map(|m| m.links[0]["url"].as_str())
        .and_then(|u| u.rsplit_once('/'))
        .filter(|(list, _)| list.ends_with("/problems"))
        .map(|(list, _)| json!([{"label": "Open the problems", "url": list}]));
    let kind = if worst.is_some() {
        "problem"
    } else if of(2) > 0 {
        "update"
    } else {
        "recovery"
    };
    let why = format!("Sent by {server}. Messages that come at the same time arrive as one.");
    let attempts = group.iter().map(|m| m.attempts).min().unwrap_or(1);
    let first = group.swap_remove(0);
    Some(Outgoing {
        problem_id: None,
        problem: String::new(),
        subject: format!("{prefix}{}{level}", says.join(", ")),
        body: body.join("\n\n"),
        kind: kind.to_owned(),
        severity: worst.or(first.severity),
        links: list.unwrap_or_else(|| Value::Array(Vec::new())),
        macros: json!({"SERVER.NAME": server, "ALERT.WHY": why}),
        acknowledged: false,
        attempts,
        ..first
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(id: i64, kind: &str, level: &str, problem: &str) -> Outgoing {
        Outgoing {
            id,
            problem_id: Some(id),
            problem: problem.to_owned(),
            host: "core-sw-01".to_owned(),
            action: String::new(),
            user_id: Some(1),
            channel_id: Some(1),
            channel_kind: "email".to_owned(),
            channel: "Email".to_owned(),
            recipient: "Alex".to_owned(),
            address: "alex@example.org".to_owned(),
            subject: format!("[Sentinel] Alex is on it: {problem}"),
            body: "Long text".to_owned(),
            kind: kind.to_owned(),
            severity: Some(level.to_owned()),
            links: json!([{"label": "Open the problem", "url": format!("https://monitor.example.org/problems/{id}")}]),
            macros: json!({"SERVER.NAME": "Sentinel", "HOST.PLACE": "HQ", "EVENT.DURATION": "5 minutes"}),
            acknowledged: false,
            attempts: 1,
        }
    }

    #[test]
    fn says_everything_once_and_the_worst_first() {
        let one = message(1, "problem", "high", "a is down");
        assert_eq!(merge(vec![one.clone()]), Some(one.clone()));
        assert_eq!(merge(vec![]), None);
        let all = merge(vec![
            one,
            message(2, "problem", "disaster", "b is down"),
            message(3, "problem", "high", "a is down"),
            message(4, "recovery", "high", "c is down"),
            message(5, "update", "high", "d is down"),
            message(6, "repeat", "average", "e is down"),
        ]);
        let all = all.unwrap_or_else(|| message(0, "", "", ""));
        assert_eq!(
            all.subject,
            "[Sentinel] 2 new problems, 1 still open, 1 update, 1 over (worst: Disaster)"
        );
        assert_eq!(
            all.body,
            "New problems:\n- Disaster: b is down (HQ)\n- High: a is down (HQ)\n\n\
             Still open:\n- Average: e is down, for 5 minutes\n\n\
             Updates:\n- Alex is on it: d is down\n\nOver:\n- c is down, after 5 minutes"
        );
        assert_eq!(all.links[0]["url"], "https://monitor.example.org/problems");
        assert_eq!((all.kind.as_str(), all.problem_id), ("problem", None));
    }

    #[test]
    fn a_flood_stays_short() {
        let many = (1..=500)
            .map(|i| message(i, "problem", "high", &format!("sw-{i} is down")))
            .collect();
        let all = merge(many).unwrap_or_else(|| message(0, "", "", ""));
        assert_eq!(all.subject, "[Sentinel] 500 new problems (worst: High)");
        assert_eq!(all.body.lines().count(), 32);
        assert!(all.body.ends_with("- and 470 more"), "{}", all.body);
    }
}
