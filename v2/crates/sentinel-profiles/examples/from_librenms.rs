//! A LibreNMS device definition as a first draft of one of our profiles.
//!
//! ```sh
//! cargo run -p sentinel-profiles --example from_librenms -- \
//!     os_detection/acme.yaml os_discovery/acme.yaml > acme.yaml
//! ```
//!
//! It is for developers and runs by hand; Sentinel never reads their files.
//! What it cannot carry over stands in the draft as a `TO DO`. The license,
//! and what a draft needs before it ships: `docs/dev/device-profiles.md`.

use std::error::Error;
use std::fmt::Write as _;

use sentinel_profiles::format::Oid;
use sentinel_profiles::library::Library;
use serde_json::{Map, Value};

/// Their kinds of sensors that we have a use for: the id, the name for
/// people and the unit. The others are named in the draft.
const KINDS: &[(&str, &str, &str)] = &[
    ("temperature", "Temperature", "C"),
    ("humidity", "Humidity", "%"),
    ("fanspeed", "Fan", "rpm"),
    ("voltage", "Voltage", "V"),
    ("current", "Current", "A"),
    ("power", "Power", "W"),
    ("frequency", "Frequency", "Hz"),
    ("load", "Load", "%"),
    ("charge", "Charge", "%"),
    ("percent", "Level", "%"),
    ("runtime", "Time left", "min"),
    ("state", "State", ""),
];

fn main() -> Result<(), Box<dyn Error>> {
    let files: Vec<String> = std::env::args().skip(1).collect();
    let [detection, rest @ ..] = files.as_slice() else {
        return Err("usage: from_librenms <os_detection file> [<os_discovery file>]".into());
    };
    let detection = std::fs::read_to_string(detection)?;
    let discovery = rest.first().map(std::fs::read_to_string).transpose()?;
    let draft = convert(&detection, discovery.as_deref())?;
    if let Err(e) = Library::new([draft.as_str()]) {
        eprintln!("The draft does not work as it is: {e}");
    }
    print!("{draft}");
    Ok(())
}

/// The draft.
fn convert(detection: &str, discovery: Option<&str>) -> Result<String, Box<dyn Error>> {
    let os: Value = serde_saphyr::from_str(detection)?;
    let id = os["os"]
        .as_str()
        .ok_or("this is no os_detection file: it has no `os`")?;
    let mut out = String::new();
    writeln!(
        out,
        "# Made from LibreNMS's definition of {}, which is GPL-3.0-or-later,\n\
         # Copyright the LibreNMS contributors (https://www.librenms.org).\n\
         # TO DO: check each value with the maker's documents and a real device.",
        line(id)
    )?;
    writeln!(
        out,
        "format: 1\nid: {}",
        id.to_lowercase().replace(['_', '.', ' '], "-")
    )?;
    writeln!(
        out,
        "name: {}",
        quoted(text(&os["text"]).as_deref().unwrap_or(id))
    )?;
    writeln!(out, "extends: generic")?;
    matches(&mut out, &os["discovery"])?;
    if let Some(name) = text(&os["text"]) {
        writeln!(out, "facts:\n  os: [{{ text: {} }}]", quoted(&name))?;
    }
    if let Some(d) = discovery {
        let d: Value = serde_saphyr::from_str(d)?;
        checks(&mut out, &d["modules"]["sensors"])?;
        for module in d["modules"].as_object().into_iter().flat_map(Map::keys) {
            if module != "sensors" {
                writeln!(out, "# TO DO: their `{}` is not carried over.", line(module))?;
            }
        }
    }
    Ok(out)
}

/// Any of the items, all keys of an item, any value of a key: each item is
/// as many of ours as it has numbers times texts.
fn matches(out: &mut String, items: &Value) -> std::fmt::Result {
    let mut ours = String::new();
    let mut left = Vec::new();
    for item in list(items) {
        let Some(keys) = item.as_object() else { continue };
        // Without the rest of its conditions an item would fit too much.
        if let Some(k) = keys
            .keys()
            .find(|k| !matches!(k.as_str(), "sysObjectID" | "sysDescr"))
        {
            left.push(format!("a rule with `{}`", line(k)));
            continue;
        }
        let numbers: Vec<Oid> = list(&item["sysObjectID"])
            .into_iter()
            .filter_map(text)
            .filter_map(|n| n.trim_end_matches('.').parse().ok())
            .collect();
        let texts: Vec<String> = list(&item["sysDescr"]).into_iter().filter_map(text).collect();
        if numbers.is_empty() && !list(&item["sysObjectID"]).is_empty() {
            left.push("a rule with a sysObjectID that is no number".to_owned());
        } else if numbers.is_empty() {
            for t in &texts {
                writeln!(ours, "  - description: {}", quoted(t))?;
            }
        }
        for n in &numbers {
            if texts.is_empty() {
                writeln!(ours, "  - object_id: {n}")?;
            }
            for t in &texts {
                writeln!(ours, "  - object_id: {n}\n    description: {}", quoted(t))?;
            }
        }
    }
    if !ours.is_empty() {
        write!(out, "match:\n{ours}")?;
    }
    for l in left {
        writeln!(out, "# TO DO: {l} is not carried over.")?;
    }
    Ok(())
}

fn checks(out: &mut String, sensors: &Value) -> std::fmt::Result {
    let mut ours = String::new();
    for (class, sensor) in sensors.as_object().into_iter().flatten() {
        let Some((id, name, unit)) = KINDS.iter().find(|(k, ..)| k == class) else {
            writeln!(ours, "  # TO DO: their `{}` is not carried over.", line(class))?;
            continue;
        };
        for (n, d) in list(&sensor["data"]).into_iter().enumerate() {
            let id = if n == 0 {
                (*id).to_owned()
            } else {
                format!("{id}_{}", n + 1)
            };
            check(&mut ours, &id, name, unit, d)?;
        }
    }
    if ours.lines().any(|l| !l.trim_start().starts_with('#')) {
        out.push_str("checks:\n");
    }
    out.push_str(&ours);
    Ok(())
}

fn check(out: &mut String, id: &str, name: &str, unit: &str, d: &Value) -> std::fmt::Result {
    // The number of the value, with what stands for the row at its end.
    let number = text(&d["num_oid"]).unwrap_or_default();
    let (column, row) = number
        .split_once("{{")
        .map_or((number.as_str(), false), |(c, _)| (c, true));
    let Ok(oid) = column.trim_end_matches('.').parse::<Oid>() else {
        return writeln!(
            out,
            "  # TO DO: `{}` has no `num_oid`. Look its number up in the MIB.",
            line(&text(&d["oid"]).unwrap_or_default())
        );
    };
    let table = row || !oid.is_value();
    let called = text(&d["descr"]).unwrap_or_default();
    let name = match (table, called.contains("{{")) {
        (true, _) => format!("{name} {{label}}"),
        (false, false) if !called.is_empty() => called.clone(),
        (false, _) => name.to_owned(),
    };
    writeln!(out, "  {id}:\n    name: {}\n    metric: {id}", quoted(&name))?;
    if !unit.is_empty() {
        writeln!(out, "    unit: {}", quoted(unit))?;
    }
    writeln!(out, "    recommend: offer\n    snmp:\n      value: {oid}")?;
    let scale =
        num(&d["multiplier"]).unwrap_or(1.0) / num(&d["divisor"]).filter(|d| *d != 0.0).unwrap_or(1.0);
    if (scale - 1.0).abs() > f64::EPSILON {
        writeln!(out, "      scale: {scale}")?;
    }
    if table && !called.is_empty() {
        writeln!(
            out,
            "      # TO DO: `label` is the number of the column in: {}",
            line(&called)
        )?;
    }
    for key in ["skip_values", "skip_value_lt", "skip_value_gt", "user_func"] {
        if !d[key].is_null() {
            writeln!(out, "      # TO DO: {key}: {}", line(&d[key].to_string()))?;
        }
    }
    states(out, &list(&d["states"]))?;
    // Theirs are in the device's own numbers unless they say otherwise.
    let scale = if d["skip_limits_calc"].as_bool() == Some(true) {
        1.0
    } else {
        scale
    };
    limits(out, d, scale)
}

fn states(out: &mut String, states: &[&Value]) -> std::fmt::Result {
    if states.is_empty() {
        return Ok(());
    }
    writeln!(out, "      states:")?;
    for s in states {
        let means = match num(&s["generic"]) {
            Some(0.0) => "ok",
            Some(1.0) => "warning",
            Some(2.0) => "critical",
            _ => "unknown",
        };
        writeln!(
            out,
            "        {}: {means}",
            quoted(&text(&s["value"]).unwrap_or_default())
        )?;
    }
    writeln!(out, "      words:")?;
    for s in states {
        let (value, word) = (
            text(&s["value"]).unwrap_or_default(),
            text(&s["descr"]).unwrap_or_default(),
        );
        writeln!(out, "        {}: {}", quoted(&value), quoted(&word))?;
    }
    Ok(())
}

fn limits(out: &mut String, d: &Value, scale: f64) -> std::fmt::Result {
    let mut ours = String::new();
    for (side, warning, critical) in [
        ("high", "warn_limit", "high_limit"),
        ("low", "low_warn_limit", "low_limit"),
    ] {
        let mut pair = Vec::new();
        for (level, key) in [("warning", warning), ("critical", critical)] {
            match num(&d[key]) {
                Some(n) => pair.push(format!("{level}: {}", n * scale)),
                None if d[key].is_null() => {}
                None => writeln!(
                    out,
                    "    # TO DO: {level}, {side}: the device says it, in {}",
                    line(&d[key].to_string())
                )?,
            }
        }
        if !pair.is_empty() {
            writeln!(ours, "      {side}: {{ {} }}", pair.join(", "))?;
        }
    }
    if !ours.is_empty() {
        write!(out, "    thresholds:\n{ours}")?;
    }
    Ok(())
}

/// One or many.
fn list(v: &Value) -> Vec<&Value> {
    match v {
        Value::Null => Vec::new(),
        Value::Array(a) => a.iter().collect(),
        one => vec![one],
    }
}

fn text(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn num(v: &Value) -> Option<f64> {
    v.as_f64().or_else(|| v.as_str()?.trim().parse().ok())
}

/// On one line, for a comment.
fn line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn quoted(s: &str) -> String {
    format!("'{}'", line(s).replace('\'', "''"))
}

#[cfg(test)]
mod tests {
    use super::*;

    // Made up, in the form that their documentation describes.
    const DETECTION: &str = r"
os: acme_box
text: 'Acme''s Box'
type: network
discovery:
    - sysObjectID: .1.3.6.1.4.1.32473.1.
      sysDescr: [Box, Crate]
    - sysObjectID: [.1.3.6.1.4.1.32473.2, .1.3.6.1.4.1.32473.3]
    - sysObjectID: .1.3.6.1.4.1.32473.4
      sysDescr_except: Lid
";
    const DISCOVERY: &str = r"
mib: ACME-MIB
modules:
    os: { version: ACME-MIB::version.0 }
    sensors:
        airflow: { data: [{ oid: ACME-MIB::air, num_oid: '.1.3.6.1.4.1.32473.9.1.{{ $index }}' }] }
        temperature:
            data:
                - oid: ACME-MIB::tempTable
                  value: ACME-MIB::tempValue
                  num_oid: '.1.3.6.1.4.1.32473.5.1.3.{{ $index }}'
                  descr: '{{ ACME-MIB::tempName }}'
                  divisor: 10
                  warn_limit: 450
                  high_limit: 600
                  low_limit: ACME-MIB::tempLow
                  skip_values: 0
                - { oid: ACME-MIB::inside.0, num_oid: .1.3.6.1.4.1.32473.6.0, descr: Inside }
                - { oid: ACME-MIB::outside }
        state:
            data:
                - oid: ACME-MIB::fanTable
                  num_oid: '.1.3.6.1.4.1.32473.7.1.2.{{ $index }}'
                  descr: 'Fan {{ $index }}'
                  states:
                      - { value: 1, generic: 0, graph: 0, descr: Works }
                      - { value: 2, generic: 2, graph: 0, descr: Failed }
                      - { value: 3, generic: 3, graph: 0, descr: Not there }
";

    #[test]
    fn a_definition_becomes_a_draft_that_works() {
        let draft = convert(DETECTION, Some(DISCOVERY)).expect("a draft");
        let library = Library::new([draft.as_str()]).unwrap_or_else(|e| panic!("{e}\n{draft}"));
        let oid = |s: &str| s.parse::<Oid>().expect("an OID");
        let pick = |id: &str, text: &str| {
            library
                .pick(Some(&oid(id)), text, &[])
                .map_or(String::new(), |p| p.profile.id.clone())
        };
        assert_eq!(pick("1.3.6.1.4.1.32473.1.7", "A crate"), "acme-box");
        assert_ne!(pick("1.3.6.1.4.1.32473.1.7", "A bag"), "acme-box");
        assert_eq!(pick("1.3.6.1.4.1.32473.3", ""), "acme-box");
        // The exception would be lost, so it is left to a person.
        assert_ne!(pick("1.3.6.1.4.1.32473.4", "Lid"), "acme-box");

        let p = library.get("acme-box").expect("the profile");
        assert_eq!(p.name, "Acme's Box");
        let t = &p.checks["temperature"];
        let read = t.snmp.as_ref().expect("a value");
        assert_eq!(
            (read.value.clone(), read.scale),
            (oid("1.3.6.1.4.1.32473.5.1.3"), Some(0.1))
        );
        let high = t.thresholds.and_then(|t| t.high).expect("levels");
        assert_eq!((high.warning, high.critical), (Some(45.0), Some(60.0)));
        assert_eq!(p.checks["temperature_2"].name, "Inside");
        let fan = p.checks["state"].snmp.as_ref().expect("a value");
        assert_eq!(fan.words["2"], "Failed");
        assert_eq!(fan.states.len(), 3);
    }

    #[test]
    fn what_is_not_carried_over_is_said() {
        let draft = convert(DETECTION, Some(DISCOVERY)).expect("a draft");
        for said in [
            "GPL-3.0-or-later",
            "a rule with `sysDescr_except`",
            "their `airflow`",
            "their `os`",
            "skip_values: 0",
            "{{ ACME-MIB::tempName }}",
            "critical, low: the device says it",
            "`ACME-MIB::outside` has no `num_oid`",
        ] {
            assert!(draft.contains(said), "{said} is missing in\n{draft}");
        }
        assert!(convert("text: x", None).is_err());
    }
}
