//! What a device consists of, from ENTITY-MIB: chassis, modules, power
//! supplies, fans and optics, with their part and serial numbers (phase 3,
//! C5). Developer notes: `v2/docs/dev/devices.md`.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use regex::Regex;
use sentinel_snmp::Value;
use sentinel_store::host_inventory::{Facts, ITSELF};

use super::look::clean;

/// Rows of `entPhysicalTable`.
pub(super) type Rows = BTreeMap<Vec<u32>, BTreeMap<u32, Value>>;

/// The columns that are needed for the parts, on top of those for the device
/// itself: name, hardware and firmware version, maker, can be replaced.
pub(super) const COLUMNS: [u32; 5] = [7, 8, 9, 12, 16];

/// Parts of one device that are kept. Large chassis have some hundreds.
const MOST: usize = 1000;

static OPTIC: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"(?i)transceiver|\b(q?sfp|xfp|gbic|cfp)|\d+g?base").ok());

/// A supervisor or a line card is described by the ports it has: "4500X-16
/// 10GE (SFP+)" is no optic.
static CARD: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"(?i)\b(supervisor|line ?card|(network|uplink) module)\b").ok());

/// What some devices write where there is nothing to say.
fn says_nothing(text: &str) -> bool {
    matches!(
        text.to_ascii_lowercase().as_str(),
        "n/a" | "na" | "none" | "unknown" | "unspecified" | "not available" | "-" | "0"
    )
}

/// The parts by name. `itself` is the row of the device: no part of it, but
/// where there are several chassis, as in a stack or a pair, the first is one
/// of them like the others.
pub(super) fn parts(rows: &Rows, itself: Option<&Vec<u32>>) -> BTreeMap<String, Facts> {
    let mut out: BTreeMap<String, Facts> = BTreeMap::new();
    let is_chassis = |r: &BTreeMap<u32, Value>| {
        let says = |c| {
            let t = r.get(&c).and_then(Value::text).and_then(|t| clean(&t));
            t.is_some_and(|t| !says_nothing(&t))
        };
        r.get(&5).and_then(Value::int) == Some(3) && (says(13) || says(11))
    };
    let several = rows.values().filter(|r| is_chassis(r)).count() > 1;
    for (index, row) in rows {
        let the_device = Some(index) == itself && !(several && is_chassis(row));
        if the_device || out.len() == MOST {
            continue;
        }
        let text = |c: u32| {
            let t = row.get(&c).and_then(Value::text).and_then(|t| clean(&t))?;
            (!says_nothing(&t)).then_some(t)
        };
        let (name, description) = (text(7), text(2));
        let (model, serial) = (text(13), text(11));
        let is_optic = |t: &Option<String>| {
            t.as_ref()
                .is_some_and(|t| OPTIC.as_ref().is_some_and(|r| r.is_match(t)))
        };
        let is_card = [&name, &description]
            .into_iter()
            .flatten()
            .any(|t| CARD.as_ref().is_some_and(|r| r.is_match(t)));
        let known = model.is_some() || serial.is_some();
        // `true` is 1. Fans and supplies that are built in are no parts.
        let replaced = row.get(&16).and_then(Value::int) == Some(1);
        let kind = match row.get(&5).and_then(Value::int) {
            Some(3) if known => "chassis",
            Some(6) if known || replaced => "power_supply",
            Some(7) if known || replaced => "fan",
            Some(9 | 10) if known && !is_card && (is_optic(&description) || is_optic(&model)) => "optic",
            Some(9) if known => "module",
            _ => continue,
        };
        let Some(called) = name.clone().or_else(|| description.clone()) else {
            continue;
        };
        let mut item = called.clone();
        let mut n = 1;
        while item == ITSELF || out.contains_key(&item) {
            n += 1;
            item = format!("{called} ({n})");
        }
        let mut facts = Facts::from([("kind".to_owned(), kind.to_owned())]);
        for (field, value) in [
            ("description", description.filter(|d| *d != called)),
            ("maker", text(12)),
            ("model", model),
            ("serial", serial),
            ("hardware", text(8)),
            ("firmware", text(9)),
            ("version", text(10)),
        ] {
            if let Some(v) = value {
                facts.insert(field.to_owned(), v);
            }
        }
        out.insert(item, facts);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(class: i64, all: &[(u32, &str)]) -> BTreeMap<u32, Value> {
        let mut row: BTreeMap<u32, Value> = all
            .iter()
            .map(|(c, t)| (*c, Value::Bytes(t.as_bytes().to_vec())))
            .collect();
        row.insert(5, Value::Int(class));
        row
    }

    #[test]
    fn only_what_can_be_replaced_or_named_is_a_part() {
        let mut empty = row(6, &[(7, "PSU B")]);
        empty.insert(16, Value::Int(1));
        let rows: Rows = (1..)
            .map(|n| vec![n])
            .zip([
                row(3, &[(7, "Switch 1"), (11, "A1"), (13, "EX-24")]),
                row(3, &[(7, "Switch 2"), (11, "A2"), (13, "EX-24")]),
                row(6, &[(7, "PSU A"), (2, "Supply 350 W"), (11, "P1"), (13, "PWR-1")]),
                empty,
                // Built in, without a number.
                row(7, &[(7, "Fan 1")]),
                row(
                    9,
                    &[(7, "Te1/1/1"), (2, "SFP-10GBase-SR"), (11, "O1 "), (13, "N/A")],
                ),
                row(9, &[(7, "Slot 1"), (11, "M1"), (13, "EX-NM-8X")]),
                // The same name again, and one that means something else here.
                row(9, &[(7, "Slot 1"), (11, "M2")]),
                row(9, &[(7, ITSELF), (11, "M3")]),
                row(8, &[(7, "Temp"), (11, "S1")]),
                row(5, &[(7, "Container"), (13, "X")]),
                row(9, &[(11, "nameless")]),
            ])
            .collect();
        let all = parts(&rows, Some(&vec![1]));
        let said: Vec<String> = all
            .iter()
            .map(|(item, f)| {
                let of = |k: &str| f.get(k).map_or("-", String::as_str);
                format!("{item}: {} {} {}", of("kind"), of("model"), of("serial"))
            })
            .collect();
        assert_eq!(
            said,
            [
                "PSU A: power_supply PWR-1 P1",
                "PSU B: power_supply - -",
                "Slot 1: module EX-NM-8X M1",
                "Slot 1 (2): module - M2",
                "Switch 1: chassis EX-24 A1",
                "Switch 2: chassis EX-24 A2",
                "Te1/1/1: optic - O1",
                "device (2): module - M3",
            ]
        );
        assert_eq!(
            all["PSU A"].get("description").map(String::as_str),
            Some("Supply 350 W")
        );
    }

    /// Two switches that act as one: both chassis, and supervisors that are
    /// described by their ports.
    #[test]
    fn a_pair_has_two_chassis_and_its_supervisors_are_no_optics() {
        let rows: Rows = (1..)
            .map(|n| vec![n])
            .zip([
                row(3, &[(7, "Switch1 System"), (11, "C1"), (13, "EX-4500X-16")]),
                row(
                    9,
                    &[
                        (7, "Switch1 Supervisor 1 (virtual slot 1)"),
                        (2, "4500X-16 10GE (SFP+)"),
                        (11, "S1"),
                    ],
                ),
                row(
                    9,
                    &[
                        (7, "Switch1 Linecard 2 (virtual slot 2)"),
                        (2, "10GE SFP+"),
                        (11, "L1"),
                    ],
                ),
                row(10, &[(7, "Te1/1/1"), (2, "10GBase-SR"), (11, "O1")]),
                row(3, &[(7, "Switch2 System"), (11, "C2"), (13, "EX-4500X-16")]),
            ])
            .collect();
        let kinds = |itself: u32, rows: &Rows| -> Vec<String> {
            let all = parts(rows, Some(&vec![itself]));
            all.iter().map(|(n, f)| format!("{n}: {}", f["kind"])).collect()
        };
        assert_eq!(
            kinds(1, &rows),
            [
                "Switch1 Linecard 2 (virtual slot 2): module",
                "Switch1 Supervisor 1 (virtual slot 1): module",
                "Switch1 System: chassis",
                "Switch2 System: chassis",
                "Te1/1/1: optic",
            ]
        );
        let alone: Rows = rows.into_iter().take(4).collect();
        assert!(!kinds(1, &alone).iter().any(|k| k.contains("chassis")));
    }
}
