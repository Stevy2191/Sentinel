//! What a plan does to the links between hosts: which one is behind which.
//! A list of parents or children replaces the whole list, so each link that
//! a step takes away is told, counting what the steps before it did.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};

use super::dispatch::{Ask, ask, fill};
use super::proposals::{Field, Step};
use super::spec::reference;
use crate::AppState;
use crate::assistants::Caller;

/// The operation that sets a host's parents and children. What it does not
/// name stays.
pub const RELATIVES: &str = "PUT /hosts/{id}/relatives";
const SIDES: [&str; 2] = ["parents", "children"];
/// Most names looked up for one plan.
const MAX_NAMES: usize = 200;

/// The host that is behind, and the one it is behind: ids, or what stands for
/// the id that an earlier step makes.
pub type Link = (String, String);

/// The links around the hosts of a plan.
#[derive(Debug, Default)]
pub struct Links {
    now: BTreeSet<Link>,
    names: BTreeMap<String, String>,
}

fn key(id: &Value) -> String {
    id.as_str().map_or_else(|| id.to_string(), str::to_owned)
}

fn host_of(path: &str) -> &str {
    path.split('/').nth(2).unwrap_or_default()
}

fn link(side: &str, host: &str, other: &str) -> Link {
    if side == "parents" {
        (host.to_owned(), other.to_owned())
    } else {
        (other.to_owned(), host.to_owned())
    }
}

fn wanted(body: Option<&Value>, side: &str) -> Option<BTreeSet<String>> {
    Some(body?.get(side)?.as_array()?.iter().map(key).collect())
}

/// Only the ids, in order: whether a host is up is not part of a link.
pub fn only_ids(relatives: &mut BTreeMap<String, Value>) {
    for list in relatives.values_mut() {
        if let Value::Array(items) = list {
            let mut ids: Vec<i64> = items.iter().filter_map(|v| v["id"].as_i64()).collect();
            ids.sort_unstable();
            *list = json!(ids);
        }
    }
}

impl Links {
    /// The links around the hosts of these steps, as they are.
    pub async fn of(state: &AppState, who: &Caller, steps: &[&Step]) -> Self {
        let mut out = Self::default();
        let mut unnamed = BTreeSet::new();
        for step in steps {
            let host = host_of(&step.path);
            out.look(state, who, host).await;
            unnamed.insert(host.to_owned());
            for side in SIDES {
                unnamed.extend(wanted(step.body.as_ref(), side).into_iter().flatten());
            }
        }
        unnamed.retain(|id| !out.names.contains_key(id) && reference(id).is_none());
        for id in unnamed.into_iter().take(MAX_NAMES) {
            let a = ask(state, who, &Ask::get(format!("/hosts/{id}"))).await;
            if let Some(name) = a.body["name"].as_str() {
                out.names.insert(id, name.to_owned());
            }
        }
        out
    }

    async fn look(&mut self, state: &AppState, who: &Caller, host: &str) {
        if reference(host).is_some() {
            return;
        }
        let a = ask(state, who, &Ask::get(format!("/hosts/{host}/relatives"))).await;
        for side in SIDES {
            for other in a.body[side].as_array().into_iter().flatten() {
                let id = key(&other["id"]);
                self.now.insert(link(side, host, &id));
                if let Some(name) = other["name"].as_str() {
                    self.names.insert(id, name.to_owned());
                }
            }
        }
    }

    fn name(&self, id: &str) -> String {
        match (reference(id), self.names.get(id)) {
            (Some((n, _)), _) => format!("what step {n} makes"),
            (None, Some(name)) => name.clone(),
            (None, None) => format!("host {id}"),
        }
    }

    /// Such as `ups-01 behind core-sw-01`.
    pub fn say(&self, (child, parent): &Link) -> String {
        format!("{} behind {}", self.name(child), self.name(parent))
    }

    /// Does a step here: what changes, by name, and the links it takes away.
    pub fn take(&mut self, step: &Step) -> (Vec<Field>, Vec<Link>) {
        let host = host_of(&step.path);
        let (mut fields, mut gone) = (Vec::new(), Vec::new());
        for side in SIDES {
            let Some(wanted) = wanted(step.body.as_ref(), side) else {
                continue;
            };
            let was: BTreeSet<String> = self
                .now
                .iter()
                .filter_map(|(child, parent)| match side {
                    "parents" => (child == host).then_some(parent),
                    _ => (parent == host).then_some(child),
                })
                .cloned()
                .collect();
            if was == wanted {
                continue;
            }
            let names = |ids: &BTreeSet<String>| {
                let mut names: Vec<String> = ids.iter().map(|id| self.name(id)).collect();
                names.sort();
                json!(names)
            };
            fields.push(Field {
                field: side.to_owned(),
                before: Some(names(&was)),
                after: names(&wanted),
            });
            for other in was.difference(&wanted) {
                let l = link(side, host, other);
                self.now.remove(&l);
                gone.push(l);
            }
            self.now.extend(wanted.iter().map(|o| link(side, host, o)));
        }
        (fields, gone)
    }
}

/// Just before a step runs: does it take away only what the person saw?
/// `made` is what the steps before it made.
pub async fn only_what_was_shown(
    state: &AppState,
    who: &Caller,
    step: &Step,
    shown: &[Link],
    made: &[Value],
) -> Result<(), String> {
    let id = |text: &String| fill(&json!(text), made).map(|v| key(&v));
    let mut seen = BTreeSet::new();
    for (child, parent) in shown {
        seen.insert((id(child)?, id(parent)?));
    }
    let mut links = Links::of(state, who, &[step]).await;
    let (_, gone) = links.take(step);
    let more: Vec<String> = gone
        .iter()
        .filter(|l| !seen.contains(*l))
        .map(|l| links.say(l))
        .collect();
    if more.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "This would also take away links that the plan did not show: {}. Look again, and propose the rest anew.",
            more.join(", ")
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(host: &str, body: Value) -> Step {
        Step {
            method: "PUT".to_owned(),
            path: format!("/hosts/{host}/relatives"),
            query: serde_json::Map::new(),
            body: Some(body),
        }
    }

    #[test]
    fn a_step_counts_what_the_ones_before_it_did() {
        let mut l = Links::default();
        for (id, name) in [("1", "fw-01"), ("2", "core-sw-01"), ("3", "ups-01")] {
            l.names.insert(id.to_owned(), name.to_owned());
        }
        let (f, gone) = l.take(&step("2", json!({"children": [3, "{step1.id}"]})));
        assert!(gone.is_empty());
        assert_eq!(f[0].after, json!(["ups-01", "what step 1 makes"]));
        // What is not named stays.
        let (f, gone) = l.take(&step("2", json!({"parents": [1]})));
        assert_eq!((f.len(), gone.len()), (1, 0));
        // Seen from the other side too.
        let (_, gone) = l.take(&step("3", json!({"parents": [1]})));
        assert_eq!(l.say(&gone[0]), "ups-01 behind core-sw-01");
        let (_, gone) = l.take(&step("2", json!({"children": []})));
        assert_eq!(gone, [("{step1.id}".to_owned(), "2".to_owned())]);
        assert!(l.take(&step("2", json!({"children": []}))).0.is_empty());
    }
}
