//! What people change in a report: other words in a row, rows left out, rows
//! of their own. Each row has a key that says what it is about, so a change
//! stays where it belongs when the facts move on. Pure.

use std::collections::{BTreeMap, HashMap};

use sentinel_report::{Block, Cell, Document};
use serde::Serialize;
use utoipa::ToSchema;

use super::setup::{Part, Wrong};

/// What people wrote: by part for its text, or by `part/row/column` for one
/// place in it (`…n` for the small line there).
pub type Words = BTreeMap<String, String>;

/// The most things that can be changed in one report.
const MOST: usize = 2_000;
/// The line under the title, and who made the report.
const AROUND: [&str; 2] = ["/subtitle", "/by"];

/// A row of a part that people can change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[schema(as = ReportLine)]
pub struct Row {
    /// Names it in `words` and `without`.
    pub key: String,
    /// It, in a few words.
    pub text: String,
    /// Left out of the report.
    pub out: bool,
}

/// The rows of each part, as they stand in it; those left out too.
pub type Rows = BTreeMap<String, Vec<Row>>;

/// Whether these words belong to something in the report.
fn belongs(key: &str, parts: &[Part]) -> bool {
    let part = key.split('/').next().unwrap_or_default();
    AROUND.contains(&key) || parts.iter().any(|p| p.id == part)
}

/// Takes new words over; `None` goes back to Sentinel's own.
pub fn write(wrong: &mut Wrong, words: &mut Words, new: BTreeMap<String, Option<String>>, parts: &[Part]) {
    for (key, text) in new {
        // One place in a part takes a line, a whole part a text.
        let place = key.contains('/');
        let most = if place { 1_000 } else { 20_000 };
        if !belongs(&key, parts)
            || key.chars().count() > 400
            || text.as_ref().is_some_and(|t| t.chars().count() > most)
        {
            wrong.insert("words".to_owned(), format!("A text can have {most} characters."));
            return;
        }
        match text {
            Some(t) if place => words.insert(key, t.replace(char::is_control, " ")),
            Some(t) => words.insert(key, t),
            None => words.remove(&key),
        };
    }
    words.retain(|key, _| belongs(key, parts));
    if words.len() > MOST {
        wrong.insert("words".to_owned(), "That is too much to change.".to_owned());
    }
}

/// Names rows by what stands in them, where a part gave no keys.
fn named(rows: &[Vec<Cell>]) -> Vec<String> {
    let mut seen: HashMap<String, usize> = HashMap::new();
    rows.iter()
        .map(|r| {
            let first: Vec<&str> = r.iter().take(2).map(|c| c.text.as_str()).collect();
            let name = first.join(" ").replace('/', " ");
            let times = seen.entry(name.clone()).or_default();
            *times += 1;
            if *times > 1 {
                format!("{name} {times}")
            } else {
                name
            }
        })
        .collect()
}

fn in_short(texts: &[&str]) -> String {
    let all: Vec<&str> = texts.iter().copied().filter(|t| !t.is_empty()).collect();
    all.join(" · ").chars().take(200).collect()
}

/// Puts what people changed into a report; says which rows there are.
pub fn apply(
    d: &mut Document,
    parts: &[Part],
    words: &Words,
    mut keys: BTreeMap<String, Vec<String>>,
) -> Rows {
    let mut rows = Rows::new();
    if let Some(t) = words.get("/subtitle") {
        d.subtitle.clone_from(t);
    }
    if let Some(t) = words.get("/by") {
        d.about
            .iter_mut()
            .filter(|f| f.label == "Prepared by")
            .for_each(|f| f.value.clone_from(t));
        d.about.retain(|f| !f.value.trim().is_empty());
    }
    for s in &mut d.sections {
        // Follow-ups have a place of their own where they are changed.
        let Some(part) = parts
            .iter()
            .find(|p| p.id == s.id)
            .filter(|p| p.kind != "follow_ups")
        else {
            continue;
        };
        let given = keys.remove(&s.id).unwrap_or_default();
        let put = |to: &mut String, row: &str, place: &str| {
            if let Some(t) = words.get(&format!("{}/{row}/{place}", s.id)) {
                to.clone_from(t);
            }
        };
        let out = |key: &String| part.without.contains(key);
        // The first that has rows: the others only add a remark.
        for b in &mut s.blocks {
            match b {
                Block::Figures { items } => {
                    let names: Vec<String> = if given.is_empty() {
                        items.iter().map(|i| i.label.replace('/', " ")).collect()
                    } else {
                        given.clone()
                    };
                    for (i, key) in items.iter_mut().zip(&names) {
                        put(&mut i.label, key, "0");
                        put(&mut i.value, key, "1");
                        put(&mut i.note, key, "2");
                    }
                    let listed = names.iter().zip(items.iter()).map(|(key, i)| Row {
                        key: key.clone(),
                        text: in_short(&[&i.label, &i.value]),
                        out: out(key),
                    });
                    rows.insert(s.id.clone(), listed.collect());
                    let mut each = names.iter();
                    items.retain(|_| each.next().is_none_or(|k| !out(k)));
                    for a in &part.added {
                        let at = |n: usize| a.get(n).cloned().unwrap_or_default();
                        items.push(sentinel_report::Figure {
                            label: at(0),
                            value: at(1),
                            note: at(2),
                        });
                    }
                }
                Block::Table { columns, rows: lines } => {
                    let names = if given.is_empty() {
                        named(lines)
                    } else {
                        given.clone()
                    };
                    for (line, key) in lines.iter_mut().zip(&names) {
                        for (n, c) in line.iter_mut().enumerate() {
                            put(&mut c.text, key, &n.to_string());
                            put(&mut c.note, key, &format!("{n}n"));
                        }
                    }
                    let listed = names.iter().zip(lines.iter()).map(|(key, l)| Row {
                        key: key.clone(),
                        text: in_short(&l.iter().take(3).map(|c| c.text.as_str()).collect::<Vec<_>>()),
                        out: out(key),
                    });
                    rows.insert(s.id.clone(), listed.collect());
                    let mut each = names.iter();
                    lines.retain(|_| each.next().is_none_or(|k| !out(k)));
                    for a in &part.added {
                        lines.push(
                            (0..columns.len())
                                .map(|n| Cell {
                                    text: a.get(n).cloned().unwrap_or_default(),
                                    ..Cell::default()
                                })
                                .collect(),
                        );
                    }
                }
                Block::Line { label, .. } => {
                    put(label, "label", "0");
                    continue;
                }
                _ => continue,
            }
            break;
        }
    }
    rows
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::reports::setup::incident_parts;
    use sentinel_report::{Column, Figure, Section};

    fn paper() -> (Document, BTreeMap<String, Vec<String>>) {
        let section = |id: &str, kind: &str, block| Section {
            id: id.to_owned(),
            kind: kind.to_owned(),
            title: String::new(),
            new_page: false,
            blocks: vec![block],
        };
        let figure = |label: &str| Figure {
            label: label.to_owned(),
            value: "1".to_owned(),
            note: String::new(),
        };
        let row = |a: &str, b: &str| {
            [a, b]
                .map(|t| Cell {
                    text: t.to_owned(),
                    ..Cell::default()
                })
                .to_vec()
        };
        let d = Document {
            sections: vec![
                section(
                    "p1",
                    "figures",
                    Block::Figures {
                        items: vec![figure("Lasted"), figure("Severity")],
                    },
                ),
                section(
                    "p6",
                    "timeline",
                    Block::Table {
                        columns: vec![Column::default(), Column::default()],
                        rows: vec![row("1:48 PM", "It began"), row("2:36 PM", "Over")],
                    },
                ),
            ],
            ..Document::default()
        };
        let keys = BTreeMap::from([("p6".to_owned(), vec!["e1".to_owned(), "e4".to_owned()])]);
        (d, keys)
    }

    #[test]
    fn people_change_leave_out_and_add_rows() {
        let (mut d, keys) = paper();
        let mut parts = incident_parts();
        for p in &mut parts {
            match p.kind.as_str() {
                "figures" => p.without = vec!["Severity".to_owned()],
                "timeline" => p.added = vec![vec!["3 PM".to_owned()]],
                _ => {}
            }
        }
        let words = Words::from([
            ("p6/e4/1".to_owned(), "The line was back".to_owned()),
            ("p1/Lasted/1".to_owned(), "about an hour".to_owned()),
        ]);
        let rows = apply(&mut d, &parts, &words, keys);
        let Block::Figures { items } = &d.sections[0].blocks[0] else {
            panic!()
        };
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].value, "about an hour");
        let Block::Table { rows: lines, .. } = &d.sections[1].blocks[0] else {
            panic!()
        };
        let text: Vec<&str> = lines.iter().map(|l| l[1].text.as_str()).collect();
        assert_eq!(text, ["It began", "The line was back", ""]);
        // What is left out can come back.
        assert_eq!(
            rows["p1"]
                .iter()
                .map(|r| (r.key.as_str(), r.out))
                .collect::<Vec<_>>(),
            [("Lasted", false), ("Severity", true)]
        );
    }

    #[test]
    fn words_stay_with_their_part() {
        let parts = incident_parts();
        let (mut wrong, mut words) = (Wrong::new(), Words::new());
        let new = |k: &str, t: Option<&str>| BTreeMap::from([(k.to_owned(), t.map(str::to_owned))]);
        write(&mut wrong, &mut words, new("p6/e1/1", Some("a\nb")), &parts);
        write(&mut wrong, &mut words, new("/subtitle", Some("x")), &parts);
        assert_eq!(words["p6/e1/1"], "a b");
        write(&mut wrong, &mut words, new("p6/e1/1", None), &parts);
        assert_eq!(words.len(), 1);
        assert!(wrong.is_empty());
        for (key, text) in [("p99/e1/1", "x"), ("/made", "x"), ("p6/e1/1", &"x".repeat(1_001))] {
            let mut wrong = Wrong::new();
            write(&mut wrong, &mut words, new(key, Some(text)), &parts);
            assert_eq!(wrong.len(), 1, "{key}");
        }
        // A part that is gone takes its words along.
        words.insert("p6/e1/1".to_owned(), "x".to_owned());
        write(&mut Wrong::new(), &mut words, BTreeMap::new(), &[]);
        assert!(!words.contains_key("p6/e1/1"));
    }
}
