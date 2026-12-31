//! What a device is: who made it, which model, its version and serial
//! number. The profile says where each is found.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use regex::Regex;
use sentinel_profiles::format::{ChassisFact, HostKind, Match, Source, pattern};
use sentinel_profiles::library::GENERIC;
use sentinel_profiles::{Library, Oid as ProfileOid, Profile, vendors};
use sentinel_snmp::{Device, Oid, SnmpError, Table, Value};
use sentinel_store::host_inventory::{self, Facts, ITSELF};
use sentinel_store::snmp_devices::{self, SnmpDevice};
use sentinel_store::{Store, StoreError, labels, tags as saved_tags};

use super::parts;
use crate::tags::{self, TagError};

/// `entPhysicalTable`.
const ENTITY: [u32; 11] = [1, 3, 6, 1, 2, 1, 47, 1, 1, 1, 1];
/// Its columns: description, class, software version, serial number, model.
const COLUMNS: [u32; 5] = [2, 5, 10, 11, 13];
const CHASSIS: i64 = 3;
/// Power supplies, fans and sensors: never the device.
const PARTS: [i64; 3] = [6, 7, 8];
/// The labels that are filled in by themselves.
const LABELS: [&str; 3] = ["vendor", "model", "os"];
const MAX_FACT: usize = 128;
/// So soon after a restart (seconds) modules can still be starting: what is
/// missing then is not gone.
const STARTING: i64 = 900;

/// A model code in a description: "Example, Inc. EX-C4500X-16 2 slot switch".
static MODEL_IN_TEXT: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"\b[A-Z][A-Z0-9]*(?:-[A-Z0-9+]+)+\b").ok());

/// What a device is.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Found {
    /// The id of its profile.
    pub profile: String,
    /// What the profile was picked by; `None` when no profile knows it.
    pub by: Option<Match>,
    /// `sysObjectID`.
    pub object_id: Option<String>,
    /// `sysDescr`.
    pub description: Option<String>,
    /// `sysName`, `sysLocation` and `sysContact`: what people set on it.
    pub name: Option<String>,
    /// Where it is, as set on it.
    pub location: Option<String>,
    /// Who looks after it, as set on it.
    pub contact: Option<String>,
    /// Seconds since it started.
    pub uptime: Option<i64>,
    /// `vendor`, `model`, `os`, `version` and `serial`, those that are known.
    pub facts: Facts,
    /// The kind of host.
    pub kind: Option<HostKind>,
    /// The Role tag, when there is no doubt.
    pub role: Option<String>,
    /// What it consists of ([`parts`]), when it was asked and told.
    pub parts: Option<Parts>,
}

/// The parts of a device.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Parts {
    /// By name.
    pub all: BTreeMap<String, Facts>,
    /// The device told all of them: what is not here is gone.
    pub complete: bool,
}

/// One line without control characters and those that nobody can see, or
/// nothing.
pub(crate) fn clean(text: &str) -> Option<String> {
    let text: String = text.chars().filter(|c| !sentinel_snmp::unseen(*c)).collect();
    let words: Vec<&str> = text
        .split(|c: char| c.is_control() || c.is_whitespace())
        .filter(|w| !w.is_empty())
        .collect();
    let line: String = words.join(" ").chars().take(MAX_FACT).collect();
    let line = line.trim_end().to_owned();
    (!line.is_empty()).then_some(line)
}

fn oid(o: &ProfileOid) -> Oid {
    Oid::from_slice(&o.0)
}

fn system(n: u32) -> Oid {
    Oid::from_slice(&[1, 3, 6, 1, 2, 1, 1, n, 0])
}

/// What the row of the device itself says.
#[derive(Debug, Default, PartialEq, Eq)]
struct Chassis {
    /// Its row.
    index: Option<Vec<u32>>,
    model: Option<String>,
    serial: Option<String>,
    version: Option<String>,
}

/// Finds the device among its parts: the first chassis with a model, then a
/// chassis whose description has one (some leave the name empty), then
/// anything with a model that is no part.
fn chassis(rows: &parts::Rows) -> Chassis {
    let text = |r: &BTreeMap<u32, Value>, c: u32| r.get(&c).and_then(Value::text).and_then(|t| clean(&t));
    let class = |r: &BTreeMap<u32, Value>| r.get(&5).and_then(Value::int);
    let of = |(n, r): (&Vec<u32>, &BTreeMap<u32, Value>), model: Option<String>| Chassis {
        index: Some(n.clone()),
        model,
        serial: text(r, 11),
        version: text(r, 10),
    };
    let main = || rows.iter().filter(|(_, r)| class(r) == Some(CHASSIS));
    if let Some(r) = main().find(|(_, r)| text(r, 13).is_some()) {
        return of(r, text(r.1, 13));
    }
    let coded = |r: &BTreeMap<u32, Value>| {
        let description = text(r, 2)?;
        let code = MODEL_IN_TEXT.as_ref()?.find(&description)?;
        Some(code.as_str().to_owned())
    };
    if let Some((r, m)) = main().find_map(|r| coded(r.1).map(|m| (r, m))) {
        return of(r, Some(m));
    }
    if let Some(r) = rows
        .iter()
        .find(|(_, r)| !class(r).is_some_and(|c| PARTS.contains(&c)) && text(r, 13).is_some())
    {
        return of(r, text(r.1, 13));
    }
    main().next().map(|r| of(r, None)).unwrap_or_default()
}

/// Looks at a device. Only when it says nothing at all is it an error: what
/// it does not know is left out. `with_parts`: also what it consists of,
/// which takes a while on a large chassis.
pub async fn look(device: &mut Device, library: &Library, with_parts: bool) -> Result<Found, SnmpError> {
    let said = device.get(&[1, 2, 3, 4, 5, 6].map(system)).await?;
    let text = |n: u32| said.get(&system(n)).and_then(Value::text);
    let description = text(1).unwrap_or_default();
    let object_id = match said.get(&system(2)) {
        Some(Value::Oid(o)) => Some(o.to_string()),
        _ => None,
    };
    let object: Option<ProfileOid> = object_id.as_deref().and_then(|o| o.parse().ok());
    let asks = library.asks();
    let ask: Vec<Oid> = asks.iter().map(|o| oid(o)).collect();
    let got = optional(device.get(&ask).await)?.unwrap_or_default();
    if said.is_empty() && got.is_empty() {
        device.has_data().await?;
    }
    let has: Vec<ProfileOid> = asks
        .into_iter()
        .filter(|o| got.contains_key(&oid(o)))
        .cloned()
        .collect();
    let picked = library.pick(object.as_ref(), &description, &has);
    let (profile, by) = match picked {
        Some(p) => (p.profile, p.by.cloned()),
        None => {
            return Ok(Found {
                profile: GENERIC.to_owned(),
                ..Found::default()
            });
        }
    };
    let sources = sources(profile);
    let wanted: Vec<Oid> = sources
        .iter()
        .flat_map(|(_, s)| s.iter())
        .filter_map(|s| match s {
            Source::Value(o) => Some(oid(o)),
            _ => None,
        })
        .collect();
    let values = if wanted.is_empty() {
        BTreeMap::new()
    } else {
        optional(device.get(&wanted).await)?.unwrap_or_default()
    };
    let mut firsts: BTreeMap<&ProfileOid, Value> = BTreeMap::new();
    for source in sources.iter().flat_map(|(_, s)| s.iter()) {
        if let Source::First(column) = source {
            let rows = optional(device.walk(&oid(column)).await)?.map(|w| w.values);
            if let Some((_, v)) = rows.into_iter().flatten().next() {
                firsts.insert(column, v);
            }
        }
    }
    let needs_rows = with_parts
        || sources
            .iter()
            .any(|(_, s)| s.iter().any(|s| matches!(s, Source::Chassis(_))));
    let table = if needs_rows {
        let mut columns = COLUMNS.to_vec();
        if with_parts {
            columns.extend(parts::COLUMNS);
        }
        let table = device.table(&Oid::from_slice(&ENTITY), &columns).await;
        optional(table)?.unwrap_or_default()
    } else {
        Table::default()
    };
    let itself = chassis(&table.rows);
    let uptime = said.get(&system(3)).and_then(Value::int).map(|t| t / 100);
    // An empty table is not proof that everything was taken out.
    let parts = (with_parts && !table.rows.is_empty()).then(|| Parts {
        all: parts::parts(&table.rows, itself.index.as_ref()),
        complete: table.complete && uptime.is_none_or(|u| u >= STARTING),
    });
    let mut facts = Facts::new();
    for (name, from) in sources {
        let value = from.iter().find_map(|s| match s {
            Source::Text(t) => clean(t),
            Source::Value(o) => values.get(&oid(o)).and_then(Value::text).and_then(|t| clean(&t)),
            Source::First(o) => firsts.get(o).and_then(Value::text).and_then(|t| clean(&t)),
            Source::Description(p) => pattern(p)
                .ok()?
                .captures(&description)?
                .get(1)
                .and_then(|m| clean(m.as_str())),
            Source::Chassis(ChassisFact::Model) => itself.model.clone(),
            Source::Chassis(ChassisFact::Serial) => itself.serial.clone(),
            Source::Chassis(ChassisFact::Version) => itself.version.clone(),
        });
        if let Some(v) = value {
            facts.insert(name.to_owned(), v);
        }
    }
    if let (false, Some(v)) = (
        facts.contains_key("vendor"),
        object.as_ref().and_then(vendors::vendor),
    ) {
        facts.insert("vendor".to_owned(), v.to_owned());
    }
    Ok(Found {
        profile: profile.id.clone(),
        by,
        object_id,
        description: (!description.trim().is_empty()).then(|| {
            description
                .replace(|c: char| c.is_control(), " ")
                .chars()
                .take(1000)
                .collect()
        }),
        name: text(5).and_then(|t| clean(&t)),
        location: text(6).and_then(|t| clean(&t)),
        contact: text(4).and_then(|t| clean(&t)),
        uptime,
        facts,
        kind: profile.facts.kind,
        role: profile.facts.role.clone(),
        parts,
    })
}

/// Many devices refuse what they do not know: that is no reason to stop.
/// Silence is.
fn optional<T>(got: Result<T, SnmpError>) -> Result<Option<T>, SnmpError> {
    match got {
        Ok(v) => Ok(Some(v)),
        Err(e) if e.answered() => Ok(None),
        Err(e) => Err(e),
    }
}

fn sources(p: &Profile) -> [(&'static str, &Vec<Source>); 5] {
    let f = &p.facts;
    [
        ("vendor", &f.vendor),
        ("model", &f.model),
        ("os", &f.os),
        ("version", &f.version),
        ("serial", &f.serial),
    ]
}

/// Keeps what a look found: its facts with their history, the labels
/// `vendor:`, `model:` and `os:`, and the Role tag when it is sure.
pub async fn keep(store: &Store, host: i64, found: &Found, at: i64) -> Result<(), TagError> {
    let mut tx = store.pool().begin().await.map_err(StoreError::from)?;
    let device = SnmpDevice {
        credential: None,
        profile: Some(found.profile.clone()),
        object_id: found.object_id.clone(),
        description: found.description.clone(),
        booted_at: found.uptime.map(|u| at - u),
        looked_at: Some(at),
    };
    snmp_devices::looked(&mut tx, host, &device).await?;
    let mut facts = found.facts.clone();
    for (name, v) in [
        ("name", &found.name),
        ("location", &found.location),
        ("contact", &found.contact),
    ] {
        if let Some(v) = v {
            facts.insert(name.to_owned(), v.clone());
        }
    }
    let (mut all, complete) = match &found.parts {
        Some(p) => (p.all.clone(), p.complete),
        None => (BTreeMap::new(), false),
    };
    all.insert(ITSELF.to_owned(), facts);
    host_inventory::sync(&mut tx, host, &all, complete, at).await?;
    for key in LABELS {
        // One that is not given this time stays.
        if let Some(v) = found.facts.get(key) {
            labels::set_auto(&mut tx, host, key, Some(v)).await?;
        }
    }
    if let Some(role) = &found.role {
        let groups = saved_tags::groups(&mut tx).await?;
        let group = groups.iter().find(|g| g.built_in.as_deref() == Some("role"));
        let choices = saved_tags::choices(&mut tx).await?;
        let choice = group.and_then(|g| {
            choices
                .iter()
                .find(|c| c.group_id == g.id && c.built_in.as_deref() == Some(role))
        });
        let own = saved_tags::host_tags(&mut tx, Some(host)).await?;
        if let (Some(g), Some(c)) = (group, choice)
            && !own.iter().any(|t| t.group_id == g.id)
        {
            saved_tags::set_host_tag(&mut tx, host, g.id, c.id, false).await?;
            tags::autofill(&mut tx, host).await?;
        }
    }
    tx.commit().await.map_err(StoreError::from)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(description: &str, class: i64, model: &str, serial: &str) -> BTreeMap<u32, Value> {
        let text = |s: &str| Value::Bytes(s.as_bytes().to_vec());
        BTreeMap::from([
            (2, text(description)),
            (5, Value::Int(class)),
            (11, text(serial)),
            (13, text(model)),
        ])
    }

    fn itself(rows: Vec<BTreeMap<u32, Value>>) -> (Option<String>, Option<String>) {
        let rows = (1..).zip(rows).map(|(n, r)| (vec![n], r)).collect();
        let c = chassis(&rows);
        (c.model, c.serial)
    }

    #[test]
    fn the_device_is_told_from_its_parts() {
        let some = |m: &str, s: &str| (Some(m.to_owned()), Some(s.to_owned()));
        let supply = row("Power supply", 6, "PWR-C1", "P1");
        assert_eq!(
            itself(vec![
                supply.clone(),
                row("Stack", 11, "", ""),
                row("Switch 1", 3, "EX-24", "A1")
            ]),
            some("EX-24", "A1")
        );
        let named_in_text = row("Example, Inc. EX-C4500X-16 2 slot switch ", 3, "", "A2");
        assert_eq!(
            itself(vec![supply.clone(), named_in_text]),
            some("EX-C4500X-16", "A2")
        );
        assert_eq!(
            itself(vec![supply.clone(), row("Board", 9, "EX-B", "A3")]),
            some("EX-B", "A3")
        );
        assert_eq!(itself(vec![supply]), (None, None), "a part is not the device");
        assert_eq!(itself(vec![row("Box", 3, "", "A4")]).1.as_deref(), Some("A4"));
    }

    #[test]
    fn the_profiles_that_ship_can_be_read() {
        assert!(super::super::profiles::current().get(GENERIC).is_some());
    }

    #[test]
    fn text_from_devices_is_one_line() {
        assert_eq!(clean(" a\r\n\tb \0").as_deref(), Some("a b"));
        assert_eq!(clean("core\u{202e}\u{200b}-sw").as_deref(), Some("core-sw"));
        assert_eq!(clean(" \n"), None);
        assert_eq!(clean(&"x".repeat(500)).map(|t| t.len()), Some(MAX_FACT));
    }
}
