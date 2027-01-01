//! All profiles together: how they build on each other, and which one a
//! device gets.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value};

use crate::ProfileError;
use crate::format::{AgentOs, MAX_BYTES, Match, Oid, Profile};

/// The profile of devices that no other fits.
pub const GENERIC: &str = "generic";
/// How many profiles can build on each other.
const MAX_DEPTH: usize = 6;

/// The files that ship with Sentinel.
const SHIPPED: &[&str] = &[
    include_str!("../profiles/apc-ups.yaml"),
    include_str!("../profiles/aruba-cx.yaml"),
    include_str!("../profiles/broadcom-switch.yaml"),
    include_str!("../profiles/brother-printer.yaml"),
    include_str!("../profiles/cisco.yaml"),
    include_str!("../profiles/cisco-ios.yaml"),
    include_str!("../profiles/cisco-ios-xe.yaml"),
    include_str!("../profiles/cisco-nx-os.yaml"),
    include_str!("../profiles/eaton-ups.yaml"),
    include_str!("../profiles/edgeswitch.yaml"),
    include_str!("../profiles/fortigate.yaml"),
    include_str!("../profiles/fortiswitch.yaml"),
    include_str!("../profiles/generic.yaml"),
    include_str!("../profiles/hp-switch.yaml"),
    include_str!("../profiles/linux.yaml"),
    include_str!("../profiles/printer.yaml"),
    include_str!("../profiles/silo.yaml"),
    include_str!("../profiles/proxmox.yaml"),
    include_str!("../profiles/tripp-lite-ups.yaml"),
    include_str!("../profiles/unifi-ap.yaml"),
    include_str!("../profiles/unifi-console.yaml"),
    include_str!("../profiles/unifi-gateway.yaml"),
    include_str!("../profiles/unifi-switch.yaml"),
    include_str!("../profiles/ups.yaml"),
    include_str!("../profiles/windows.yaml"),
];

/// What a profile keeps for itself.
const OWN: &[&str] = &["about", "extends", "format", "id", "match", "name"];

/// The profile of a device, and why.
#[derive(Debug, Clone, PartialEq)]
pub struct Picked<'a> {
    /// The profile.
    pub profile: &'a Profile,
    /// What fitted; `None` for the generic profile.
    pub by: Option<&'a Match>,
}

/// Profiles by id.
#[derive(Debug, Clone, Default)]
pub struct Library {
    profiles: BTreeMap<String, Profile>,
    shipped: BTreeSet<String>,
    /// No device gets these by itself.
    hidden: BTreeSet<String>,
}

/// A profile of people's own.
#[derive(Debug, Clone, Copy)]
pub struct Own<'a> {
    /// The text of its file.
    pub source: &'a str,
    /// No device gets it by itself.
    pub hidden: bool,
}

/// One of people's own that does not work.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Broken {
    /// Its id; empty when not even that could be read.
    pub id: String,
    /// Why.
    pub error: String,
}

impl Library {
    /// Those that ship, and people's own (the text of each file).
    pub fn new<'a>(own: impl IntoIterator<Item = &'a str>) -> Result<Self, ProfileError> {
        let mut files = BTreeMap::new();
        for text in SHIPPED {
            let (id, v) = parse(text)?;
            files.insert(id, v);
        }
        let shipped: BTreeSet<String> = files.keys().cloned().collect();
        for text in own {
            let (id, v) = parse(text)?;
            if files.insert(id.clone(), v).is_some() {
                return Err(ProfileError::new(&id, "there is a profile with this id already"));
            }
        }
        let mut profiles = BTreeMap::new();
        for id in files.keys() {
            let whole = build(&files, id, 0)?;
            let p: Profile =
                serde_json::from_value(whole).map_err(|e| ProfileError::new(id, e.to_string()))?;
            p.check()?;
            profiles.insert(id.clone(), p);
        }
        Ok(Self {
            profiles,
            shipped,
            hidden: BTreeSet::new(),
        })
    }

    /// The same, but one that does not work is left out instead of an error
    /// for all, together with those that build on it. An update of Sentinel
    /// can break one: it may ship a profile with the same id.
    pub fn with_own<'a>(own: impl IntoIterator<Item = Own<'a>>) -> (Self, Vec<Broken>) {
        let mut broken = Vec::new();
        let mut lib = Self::new([]).unwrap_or_default();
        let mut files = BTreeMap::new();
        for text in SHIPPED {
            if let Ok((id, v)) = parse(text) {
                files.insert(id, v);
            }
        }
        let mut mine = Vec::new();
        for o in own {
            let read = parse(o.source).and_then(|(id, v)| {
                if files.contains_key(&id) {
                    return Err(ProfileError::new(&id, "there is a profile with this id already"));
                }
                files.insert(id.clone(), v);
                Ok(id)
            });
            match read {
                Ok(id) => mine.push((id, o.hidden)),
                Err(e) => broken.push(Broken {
                    id: if e.profile == "file" {
                        String::new()
                    } else {
                        e.profile
                    },
                    error: e.what,
                }),
            }
        }
        for (id, hidden) in mine {
            let made = build(&files, &id, 0).and_then(|whole| {
                let p: Profile =
                    serde_json::from_value(whole).map_err(|e| ProfileError::new(&id, e.to_string()))?;
                p.check()?;
                Ok(p)
            });
            match made {
                Ok(p) => {
                    if hidden {
                        lib.hidden.insert(id.clone());
                    }
                    lib.profiles.insert(id, p);
                }
                Err(e) => broken.push(Broken { id, error: e.what }),
            }
        }
        // Then those that build on a broken one, and those on them.
        while let Some((id, up)) = lib.profiles.values().find_map(|p| {
            let up = p.extends.as_ref().filter(|up| !lib.profiles.contains_key(*up))?;
            Some((p.id.clone(), up.clone()))
        }) {
            lib.profiles.remove(&id);
            lib.hidden.remove(&id);
            let error = format!("it builds on {up}, which does not work");
            broken.push(Broken { id, error });
        }
        (lib, broken)
    }

    /// The file of a profile that ships.
    pub fn shipped_source(id: &str) -> Option<&'static str> {
        SHIPPED
            .iter()
            .find(|text| parse(text).is_ok_and(|(i, _)| i == id))
            .copied()
    }

    /// Whether no device gets it by itself.
    pub fn is_hidden(&self, id: &str) -> bool {
        self.hidden.contains(id)
    }

    /// A profile.
    pub fn get(&self, id: &str) -> Option<&Profile> {
        self.profiles.get(id)
    }

    /// All of them, by id, and whether each ships with Sentinel.
    pub fn all(&self) -> impl Iterator<Item = (&Profile, bool)> {
        self.profiles.values().map(|p| (p, self.shipped.contains(&p.id)))
    }

    /// Those that a device can get.
    fn seen(&self) -> impl Iterator<Item = &Profile> {
        self.profiles.values().filter(|p| !self.hidden.contains(&p.id))
    }

    /// What profiles want to know of a device before one is picked.
    pub fn asks(&self) -> BTreeSet<&Oid> {
        let all = self.seen().flat_map(|p| &p.matches);
        all.filter_map(|m| m.answers.as_ref()).collect()
    }

    /// The profile of a device, by its `sysObjectID` and `sysDescr`, and by
    /// which of [`Library::asks`] it has a value for.
    ///
    /// A profile wins over those it builds on. Between others the longest
    /// `sysObjectID` wins, then the longest description, then people's own.
    pub fn pick(&self, object_id: Option<&Oid>, description: &str, has: &[Oid]) -> Option<Picked<'_>> {
        let description = description.to_lowercase();
        let fits = |m: &Match| {
            m.agent.is_none()
                && m.media.is_none()
                && m.virt.is_none()
                && m.object_id
                    .as_ref()
                    .is_none_or(|under| object_id.is_some_and(|o| o.is_under(under)))
                && m.description
                    .as_ref()
                    .is_none_or(|d| description.contains(&d.to_lowercase()))
                && m.answers.as_ref().is_none_or(|o| has.contains(o))
        };
        let weight = |m: &Match| {
            (
                m.object_id.as_ref().map_or(0, |o| o.0.len()),
                m.description.as_ref().map_or(0, String::len),
            )
        };
        self.best(fits, weight)
            .or_else(|| self.get(GENERIC).map(|profile| Picked { profile, by: None }))
    }

    /// The profile of a server with an agent. One of people's own wins over
    /// the one that ships.
    pub fn pick_agent(&self, os: AgentOs) -> Option<&Profile> {
        self.best(|m| m.agent == Some(os), |_| 0).map(|p| p.profile)
    }

    /// The profile of a media server, by the word for it. One of people's own
    /// wins over the one that ships.
    pub fn pick_media(&self, app: &str) -> Option<&Profile> {
        self.best(|m| m.media.as_deref() == Some(app), |_| 0)
            .map(|p| p.profile)
    }

    /// The same for a hypervisor.
    pub fn pick_virt(&self, app: &str) -> Option<&Profile> {
        self.best(|m| m.virt.as_deref() == Some(app), |_| 0)
            .map(|p| p.profile)
    }

    fn best<W: Ord>(
        &self,
        fits: impl Fn(&Match) -> bool,
        weight: impl Fn(&Match) -> W,
    ) -> Option<Picked<'_>> {
        let found: Vec<(&Profile, &Match)> = self
            .seen()
            .filter_map(|p| {
                let best = p.matches.iter().filter(|m| fits(m)).max_by_key(|m| weight(m))?;
                Some((p, best))
            })
            .collect();
        let below: BTreeSet<&str> = found.iter().flat_map(|(p, _)| self.ancestors(&p.id)).collect();
        found
            .into_iter()
            .filter(|(p, _)| !below.contains(p.id.as_str()))
            .max_by_key(|(p, m)| (weight(m), !self.shipped.contains(&p.id)))
            .map(|(profile, m)| Picked { profile, by: Some(m) })
    }

    /// The profiles that one builds on, nearest first.
    pub fn ancestors(&self, id: &str) -> Vec<&str> {
        let mut out = Vec::new();
        let mut at = self.get(id);
        while let Some(up) = at.and_then(|p| p.extends.as_deref()) {
            out.push(up);
            at = self.get(up);
        }
        out
    }
}

/// The id that a file gives itself.
pub fn id_of(text: &str) -> Result<String, ProfileError> {
    parse(text).map(|(id, _)| id)
}

/// Reads a file, without what it builds on.
fn parse(text: &str) -> Result<(String, Map<String, Value>), ProfileError> {
    let err = |what: String| ProfileError::new("file", what);
    if text.len() > MAX_BYTES {
        return Err(err(format!("larger than {} KB", MAX_BYTES / 1024)));
    }
    let v: Value = serde_saphyr::from_str(text).map_err(|e| err(e.to_string()))?;
    let Value::Object(map) = v else {
        return Err(err("not a profile: it has no fields".to_owned()));
    };
    let id = map
        .get("id")
        .and_then(Value::as_str)
        .ok_or_else(|| err("id is missing".to_owned()))?;
    Ok((id.to_owned(), map))
}

/// The file on top of those it builds on.
fn build(
    files: &BTreeMap<String, Map<String, Value>>,
    id: &str,
    depth: usize,
) -> Result<Value, ProfileError> {
    if depth > MAX_DEPTH {
        return Err(ProfileError::new(
            id,
            format!("builds on itself, or on more than {MAX_DEPTH} others"),
        ));
    }
    let own = files
        .get(id)
        .ok_or_else(|| ProfileError::new(id, "there is no such profile"))?;
    let Some(up) = own.get("extends").filter(|v| !v.is_null()) else {
        return Ok(Value::Object(without_nulls(own.clone())));
    };
    let up = up
        .as_str()
        .filter(|u| files.contains_key(*u))
        .ok_or_else(|| ProfileError::new(id, format!("extends: there is no profile {up}")))?;
    let mut base = build(files, up, depth + 1)?;
    if let Value::Object(b) = &mut base {
        b.retain(|k, _| !OWN.contains(&k.as_str()));
        merge(b, own);
    }
    Ok(base)
}

/// Puts `over` on `base`: fields one by one, lists as a whole, and `null`
/// (nothing after the `:`) takes one away.
fn merge(base: &mut Map<String, Value>, over: &Map<String, Value>) {
    for (k, v) in over {
        match (base.get_mut(k), v) {
            (_, Value::Null) => {
                base.remove(k);
            }
            (Some(Value::Object(b)), Value::Object(o)) => merge(b, o),
            (_, Value::Object(o)) => {
                base.insert(k.clone(), Value::Object(without_nulls(o.clone())));
            }
            _ => {
                base.insert(k.clone(), v.clone());
            }
        }
    }
}

fn without_nulls(map: Map<String, Value>) -> Map<String, Value> {
    map.into_iter()
        .filter(|(_, v)| !v.is_null())
        .map(|(k, v)| match v {
            Value::Object(o) => (k, Value::Object(without_nulls(o))),
            other => (k, other),
        })
        .collect()
}
