//! What people do every day, in the words of the pages, and the operation
//! behind it. The API has its own words: nobody who looks for the switch
//! *Monitor* finds "ignores an offer" by itself.
//!
//! `everyday.md` has three lines for each, with an empty line between: what
//! people call it, the operation with an example of its body, and what to
//! know. A test compares it with the API.

use std::collections::HashMap;
use std::sync::LazyLock;

use super::help;

const TEXT: &str = include_str!("everyday.md");

/// Something people do.
#[derive(Debug, Clone, Copy)]
pub struct Everyday {
    /// What people call it.
    pub called: &'static str,
    /// The operation, such as `PUT /hosts/{id}`.
    pub key: &'static str,
    /// An example of its body.
    pub body: &'static str,
    /// What to know about it.
    pub how: &'static str,
}

static ALL: LazyLock<Vec<Everyday>> = LazyLock::new(|| {
    let one = |block: &'static str| {
        let mut lines = block.trim().splitn(3, '\n');
        let (called, request, how) = (lines.next()?, lines.next()?, lines.next()?);
        let at = request.find(" {\"")?;
        Some(Everyday {
            called,
            key: &request[..at],
            body: &request[at + 1..],
            how,
        })
    };
    TEXT.split("\n\n").filter_map(one).collect()
});

/// The entries about an operation.
pub fn of(key: &str) -> impl Iterator<Item = &'static Everyday> {
    ALL.iter().filter(move |e| e.key == key)
}

/// The entries that fit best. A word that few of them have says more than
/// "turn off", which half of them have.
pub fn search(text: &str, most: usize) -> Vec<&'static Everyday> {
    let mut words = help::words(text);
    words.retain(|w| w.len() > 2);
    words.sort();
    words.dedup();
    let names: Vec<Vec<String>> = ALL.iter().map(|e| help::words(e.called)).collect();
    // "monitor" finds "monitoring", and "wall" does not find "firewall".
    let has = |called: &[String], w: &str| called.iter().any(|c| c.starts_with(w));
    let weight: HashMap<&str, f64> = words
        .iter()
        .map(|w| {
            let n = names.iter().filter(|c| has(c, w)).count();
            (w.as_str(), if n == 0 { 0.0 } else { 1.0 / n as f64 })
        })
        .collect();
    let mut hits: Vec<(f64, &Everyday)> = ALL
        .iter()
        .zip(&names)
        .filter_map(|(e, called)| {
            let known = words.iter().filter(|w| has(called, w));
            let (n, score) = known.fold((0, 0.0), |(n, s), w| (n + 1, s + weight[w.as_str()]));
            (n > 0 && 2 * n >= words.len()).then_some((score, e))
        })
        .collect();
    hits.sort_by(|a, b| b.0.total_cmp(&a.0));
    hits.into_iter().take(most).map(|(_, e)| e).collect()
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::super::catalog::Class;
    use super::super::spec::SPEC;
    use super::*;

    #[test]
    fn it_is_what_the_api_takes() {
        assert_eq!(ALL.len(), TEXT.trim().split("\n\n").count());
        for e in ALL.iter() {
            let op = SPEC.operations.get(e.key);
            let Some(op) = op.filter(|o| o.class == Class::Change) else {
                panic!("not a change of the API: {}", e.key);
            };
            let body: Value = serde_json::from_str(e.body).unwrap_or_default();
            let schema = op.body.clone().unwrap_or_default();
            let mut wrong = SPEC.check(&schema, &body);
            // A PUT keeps what is not mentioned.
            wrong.retain(|w| op.method != "PUT" || !w.ends_with("is needed"));
            assert!(wrong.is_empty(), "{} {}: {wrong:?}", e.key, e.body);
        }
        // The other operations and paths that it names.
        let Ok(named) = regex::Regex::new(r"(GET|PUT|POST) (/[a-z/{}-]+)") else {
            panic!("the pattern is wrong");
        };
        for m in named.captures_iter(TEXT) {
            let key = format!("{} {}", &m[1], &m[2]);
            assert!(SPEC.operations.contains_key(&key), "{key}");
        }
    }

    #[test]
    fn people_find_their_words() {
        for (text, key) in [
            ("monitor switch", "POST /devices/offers"),
            ("turn off monitor service", "POST /devices/offers"),
            ("stop monitoring windows service", "POST /devices/offers"),
            ("system services", "POST /devices/offers"),
            ("disable monitoring of one system service", "POST /devices/offers"),
            ("ignore service", "POST /devices/offers"),
            ("disable check", "POST /services/{id}/state"),
            ("disable a check on a service", "POST /services/{id}/state"),
            ("pause host", "POST /hosts/{id}/state"),
            ("mute host", "PUT /hosts/{id}/alerts"),
            ("port alerts", "POST /hosts/{id}/services"),
            ("watch container", "POST /hosts/{id}/offers"),
            ("maintenance", "POST /downtimes"),
            ("acknowledge problem", "POST /problems/actions"),
            ("disk threshold", "PUT /hosts/{id}/settings/{key}"),
            ("check interval", "PUT /hosts/{id}/settings/{key}"),
            ("disable trigger", "PUT /triggers/{id}"),
            ("config backup off", "PUT /hosts/{id}/settings/{key}"),
        ] {
            let hits = search(text, 4);
            assert!(hits.iter().any(|e| e.key == key), "{text}: {hits:#?}");
        }
        assert!(search("xyzzy", 4).is_empty());
        assert!(search("wall jack of a room", 4).is_empty());
    }
}
