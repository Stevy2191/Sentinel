//! Names for ids in conditions and steps, and back. A document refers to
//! everything by name, so people can read it and it fits another install.

use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

/// What a name or id is of.
pub(super) const FOLDER: &str = "folder";
pub(super) const TAG_GROUP: &str = "tag_group";
/// Named `group`, tab, `choice`.
pub(super) const CHOICE: &str = "choice";
pub(super) const HOST_GROUP: &str = "host_group";
pub(super) const HOST: &str = "host";
pub(super) const TIME_PERIOD: &str = "time_period";
pub(super) const USER_GROUP: &str = "user_group";
pub(super) const USER: &str = "user";
pub(super) const CHANNEL: &str = "channel";
/// Named by its rule set, a tab and its place.
pub(super) const RULE: &str = "rule";
pub(super) const ACTION: &str = "action";
pub(super) const CREDENTIAL: &str = "credential";
/// The built-in tag group whose choices are the sites.
pub(super) const SITE_GROUP: &str = "site_group";

/// Names to ids, by kind.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub(super) struct Ids(BTreeMap<String, BTreeMap<String, i64>>);

impl Ids {
    pub(super) fn add(&mut self, kind: &str, name: String, id: i64) {
        self.0.entry(kind.to_owned()).or_default().insert(name, id);
    }

    pub(super) fn get(&self, kind: &str, name: &str) -> Option<i64> {
        self.0.get(kind)?.get(name).copied()
    }

    /// Ids to names.
    pub(super) fn names(&self) -> Names {
        Names(
            self.0
                .iter()
                .flat_map(|(k, m)| m.iter().map(move |(n, id)| ((k.clone(), *id), n.clone())))
                .collect(),
        )
    }
}

/// Ids to names.
#[derive(Debug, Clone, Default)]
pub(super) struct Names(HashMap<(String, i64), String>);

impl Names {
    pub(super) fn get(&self, kind: &str, id: i64) -> Option<&str> {
        self.0.get(&(kind.to_owned(), id)).map(String::as_str)
    }

    /// Takes over other names for the same ids.
    pub(super) fn replace(&mut self, with: &Names) {
        self.0.extend(with.0.iter().map(|(k, v)| (k.clone(), v.clone())));
    }

    /// The name; `#12` for something that is gone.
    pub(super) fn or_number(&self, kind: &str, id: i64) -> String {
        self.get(kind, id).map_or_else(|| format!("#{id}"), str::to_owned)
    }
}

/// Where conditions and recipients keep an id (or several), by their `kind`:
/// (`kind`, key in the API, key in a document, what it is of).
const PLACES: &[(&str, &str, &str, &str)] = &[
    ("folder", "folder_id", "folder", FOLDER),
    ("folder", "ids", "folders", FOLDER),
    ("host_group", "host_group_id", "host_group", HOST_GROUP),
    ("host_group", "ids", "host_groups", HOST_GROUP),
    ("host", "ids", "hosts", HOST),
    ("time_period", "id", "time_period", TIME_PERIOD),
    ("group", "id", "group", USER_GROUP),
    ("on_call", "id", "group", USER_GROUP),
    ("user", "id", "user", USER),
    ("channel", "id", "channel", CHANNEL),
    ("send", "channel_ids", "channels", CHANNEL),
];

/// Finds the other form of a reference: of what kind it is, and the
/// reference. A choice comes as `[group, choice]`.
type Look<'a> = dyn FnMut(&str, &Value) -> Result<Value, String> + 'a;

fn each(v: &Value, f: &mut dyn FnMut(&Value) -> Result<Value, String>) -> Result<Value, String> {
    match v {
        Value::Array(all) => all.iter().map(f).collect::<Result<Vec<_>, _>>().map(Value::Array),
        one => f(one),
    }
}

/// Swaps the references in one condition, recipient or step.
fn swap(v: &Value, to_names: bool, look: &mut Look<'_>) -> Result<Value, String> {
    let Value::Object(o) = v else {
        return Ok(v.clone());
    };
    let kind = o.get("kind").and_then(Value::as_str).unwrap_or_default();
    let sides = |api, doc| if to_names { (api, doc) } else { (doc, api) };
    let mut out = Map::new();
    for (key, value) in o {
        let place = PLACES
            .iter()
            .find(|(k, api, doc, _)| *k == kind && sides(*api, *doc).0 == key);
        if let Some((_, api, doc, of)) = place {
            out.insert(sides(api, doc).1.to_owned(), each(value, &mut |x| look(of, x))?);
        } else if key == "to" {
            out.insert(key.clone(), each(value, &mut |x| swap(x, to_names, look))?);
        } else {
            out.insert(key.clone(), value.clone());
        }
    }
    let (group_from, group_to) = sides("group_id", "tag_group");
    if kind == "tag"
        && let Some(group) = out.remove(group_from)
    {
        for (api, doc) in [("choice_id", "choice"), ("choice_ids", "choices")] {
            let (from, to) = sides(api, doc);
            if let Some(c) = out.remove(from) {
                let c = each(&c, &mut |x| look(CHOICE, &json!([group, x])))?;
                out.insert(to.to_owned(), c);
            }
        }
        out.insert(group_to.to_owned(), look(TAG_GROUP, &group)?);
    }
    Ok(Value::Object(out))
}

/// Conditions or steps with names. What is a name already stays.
pub(super) fn to_names(v: &Value, names: &Names) -> Value {
    let mut look = |kind: &str, v: &Value| {
        Ok(match (kind, v) {
            (CHOICE, Value::Array(a)) => match (a.first(), a.get(1).and_then(Value::as_i64)) {
                (Some(group), Some(id)) => {
                    let site = group.as_i64().is_some_and(|g| names.get(SITE_GROUP, g).is_some());
                    if site {
                        json!(names.or_number(FOLDER, id))
                    } else {
                        let full = names.or_number(CHOICE, id);
                        json!(full.split_once('\t').map_or(full.as_str(), |(_, c)| c))
                    }
                }
                _ => a.get(1).cloned().unwrap_or_default(),
            },
            (_, Value::Number(n)) => json!(names.or_number(kind, n.as_i64().unwrap_or_default())),
            _ => v.clone(),
        })
    };
    let all = each(v, &mut |x| swap(x, true, &mut look));
    all.unwrap_or_else(|_| v.clone())
}

/// What a kind is called in a message.
fn word(kind: &str) -> &'static str {
    match kind {
        FOLDER => "folder",
        TAG_GROUP => "tag group",
        CHOICE => "tag",
        HOST_GROUP => "host group",
        HOST => "host",
        TIME_PERIOD => "time period",
        USER_GROUP => "user group",
        USER => "person",
        CREDENTIAL => "credential",
        _ => "channel",
    }
}

/// An id, or why there is none.
pub(super) fn id_of(ids: &Ids, kind: &str, name: &str) -> Result<i64, String> {
    ids.get(kind, name).ok_or_else(|| {
        let shown = if name.is_empty() { "All hosts" } else { name };
        format!("There is no {} \"{}\".", word(kind), shown.replace('\t', ": "))
    })
}

/// Settings with names: `snmp.credentials` and `ssh.credentials` hold ids.
pub(super) fn settings_to_names(settings: &Map<String, Value>, names: &Names) -> Map<String, Value> {
    let mut out = settings.clone();
    for key in crate::credentials::SETTINGS {
        let Some(Value::Array(ids)) = out.get_mut(key) else {
            continue;
        };
        for id in ids {
            if let Some(n) = id.as_i64() {
                *id = json!(names.or_number(CREDENTIAL, n));
            }
        }
    }
    out
}

/// One setting with ids, or why not.
pub(super) fn setting_to_ids(key: &str, value: &Value, ids: &Ids) -> Result<Value, String> {
    match value {
        Value::Array(all) if crate::credentials::is_setting(key) => all
            .iter()
            .map(|n| id_of(ids, CREDENTIAL, n.as_str().unwrap_or_default()).map(|id| json!(id)))
            .collect::<Result<Vec<_>, _>>()
            .map(Value::Array),
        other => Ok(other.clone()),
    }
}

/// Settings of then, with the names credentials have now.
pub(super) fn settings_renamed(settings: &Map<String, Value>, then: &Ids, now: &Names) -> Map<String, Value> {
    let mut out = settings.clone();
    for key in crate::credentials::SETTINGS {
        let Some(Value::Array(all)) = out.get_mut(key) else {
            continue;
        };
        for n in all {
            if let Some(name) = n.as_str() {
                *n = json!(renamed(CREDENTIAL, name, then, now));
            }
        }
    }
    out
}

/// Conditions or steps with ids. With `keep`, a name without an id stays;
/// otherwise that is an error, in words.
pub(super) fn to_ids(v: &Value, ids: &Ids, keep: bool) -> Result<Value, String> {
    let mut look = |kind: &str, v: &Value| {
        let (kind, name) = match (kind, v) {
            (CHOICE, Value::Array(a)) => {
                let text = |i: usize| a.get(i).and_then(Value::as_str).unwrap_or_default();
                if ids.get(SITE_GROUP, text(0)).is_some() {
                    (FOLDER, text(1).to_owned())
                } else {
                    (CHOICE, format!("{}\t{}", text(0), text(1)))
                }
            }
            _ => (kind, v.as_str().unwrap_or_default().to_owned()),
        };
        match id_of(ids, kind, &name) {
            Ok(id) => Ok(json!(id)),
            Err(_) if keep => Ok(match v {
                Value::Array(a) => a.get(1).cloned().unwrap_or_default(),
                _ => v.clone(),
            }),
            Err(why) => Err(why),
        }
    };
    each(v, &mut |x| swap(x, false, &mut look))
}

/// A name of then as it is called now, for something that is still there.
pub(super) fn renamed(kind: &str, name: &str, then: &Ids, now: &Names) -> String {
    then.get(kind, name)
        .and_then(|id| now.get(kind, id))
        .unwrap_or(name)
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids() -> Ids {
        let mut ids = Ids::default();
        ids.add(FOLDER, "HQ/Server room".to_owned(), 7);
        ids.add(FOLDER, "HQ".to_owned(), 6);
        ids.add(TAG_GROUP, "Role".to_owned(), 1);
        ids.add(TAG_GROUP, "Site".to_owned(), 4);
        ids.add(SITE_GROUP, "Site".to_owned(), 4);
        ids.add(CHOICE, "Role\tcore".to_owned(), 11);
        ids.add(USER, "alex".to_owned(), 3);
        ids.add(CHANNEL, "Team".to_owned(), 5);
        ids
    }

    #[test]
    fn references_go_both_ways() {
        let api = json!([
            {"kind": "folder", "folder_id": 7, "subfolders": true},
            {"kind": "folder", "ids": [6, 7], "not": true},
            {"kind": "tag", "group_id": 1, "choice_id": 11},
            {"kind": "tag", "group_id": 4, "choice_ids": [6]},
            {"kind": "severity", "at_least": "high"},
            {"kind": "send", "channel_ids": [5], "to": [{"kind": "user", "id": 3}, {"kind": "everyone"}]},
        ]);
        let doc = to_names(&api, &ids().names());
        assert_eq!(
            doc,
            json!([
                {"kind": "folder", "folder": "HQ/Server room", "subfolders": true},
                {"kind": "folder", "folders": ["HQ", "HQ/Server room"], "not": true},
                {"kind": "tag", "tag_group": "Role", "choice": "core"},
                {"kind": "tag", "tag_group": "Site", "choices": ["HQ"]},
                {"kind": "severity", "at_least": "high"},
                {"kind": "send", "channels": ["Team"], "to": [{"kind": "user", "user": "alex"}, {"kind": "everyone"}]},
            ])
        );
        assert_eq!(to_ids(&doc, &ids(), false), Ok(api));
    }

    #[test]
    fn settings_name_their_credentials() {
        let mut ids = ids();
        ids.add(CREDENTIAL, "network-ro".to_owned(), 8);
        let api = json!({"snmp.credentials": [8, 9], "snmp.port": 161});
        let doc = settings_to_names(api.as_object().expect("object"), &ids.names());
        assert_eq!(doc["snmp.credentials"], json!(["network-ro", "#9"]));
        assert_eq!(doc["snmp.port"], json!(161));
        let back = |v: Value| setting_to_ids("snmp.credentials", &v, &ids);
        assert_eq!(back(json!(["network-ro"])), Ok(json!([8])));
        assert_eq!(
            back(json!(["old-ro"])),
            Err("There is no credential \"old-ro\".".to_owned())
        );
    }

    #[test]
    fn what_is_gone_is_said() {
        let doc = json!([{"kind": "tag", "tag_group": "Role", "choice": "edge"}]);
        assert_eq!(
            to_ids(&doc, &ids(), false),
            Err("There is no tag \"Role: edge\".".to_owned())
        );
        let kept = to_ids(&doc, &ids(), true).expect("known names");
        assert_eq!(to_names(&kept, &ids().names()), doc);
    }
}
