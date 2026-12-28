//! What printers tell (phase 3, E4): what they complain about, and what is
//! left of toner, drum and the like. From the standard Printer-MIB, and from
//! Brother's own list, as Brother says there how much and in the standard
//! tables only that there is some.

use std::collections::BTreeMap;

use sentinel_profiles::format::{BuiltIn, Check, Recommend, State};
use sentinel_profiles::{Oid as ProfileOid, Profile};
use sentinel_snmp::{Device, Oid, SnmpError, Value};

use super::health::{Column, Index, Sample, column, instances, none_if_refused, sample};
use super::look::clean;

/// `hrPrinterDetectedErrorState`, by printer.
const TROUBLE: [u32; 11] = [1, 3, 6, 1, 2, 1, 25, 3, 5, 1, 2];
/// `prtMarkerSuppliesEntry`, by printer and supply.
const SUPPLIES: [u32; 10] = [1, 3, 6, 1, 2, 1, 43, 11, 1, 1];
/// `prtMarkerColorantValue`, by printer and color.
const COLORS: [u32; 11] = [1, 3, 6, 1, 2, 1, 43, 12, 1, 1, 4];
/// `brInfoMaintenance`.
const BROTHER: [u32; 17] = [1, 3, 6, 1, 4, 1, 2435, 2, 3, 9, 4, 2, 1, 5, 5, 8, 0];

/// The bits of `hrPrinterDetectedErrorState`, the first being the highest
/// one of the first byte. CRITICAL is what stops it from printing.
const WRONG: [(State, &str); 15] = [
    (State::Warning, "Paper is low"),
    (State::Critical, "Out of paper"),
    (State::Warning, "Toner is low"),
    (State::Critical, "Out of toner"),
    (State::Critical, "A door is open"),
    (State::Critical, "Paper jam"),
    // Some say this while they sleep.
    (State::Warning, "Offline"),
    (State::Critical, "Needs service"),
    (State::Warning, "A paper tray is missing"),
    (State::Warning, "An output tray is missing"),
    (State::Critical, "Toner or drum is missing"),
    (State::Warning, "The output tray is nearly full"),
    (State::Critical, "The output tray is full"),
    (State::Warning, "A paper tray is empty"),
    (State::Warning, "Maintenance is overdue"),
];
/// Said by the supplies too, with the percent.
const LOW_TONER: usize = 2;

/// Reads what the profile says a printer has.
pub async fn read(device: &mut Device, profile: &Profile, out: &mut Vec<Sample>) -> Result<(), SnmpError> {
    let find = |b: BuiltIn| profile.checks.iter().find(|(_, c)| c.built_in == Some(b));
    let mut percents = false;
    let mut told = false;
    if let Some((id, c)) = find(BuiltIn::BrotherSupplies) {
        let one = Oid::from_slice(&BROTHER);
        let got = none_if_refused(device.get(std::slice::from_ref(&one)).await)?;
        let all = got
            .get(&one)
            .and_then(Value::bytes)
            .map(brother)
            .unwrap_or_default();
        told = !all.is_empty();
        percents |= told;
        for (name, left) in all {
            out.push(Sample {
                value: Some(left),
                ..called(id, c, name)
            });
        }
    }
    let standard = find(BuiltIn::PrinterSupplies).or_else(|| find(BuiltIn::BrotherSupplies));
    if let Some((id, c)) = standard.filter(|_| !told) {
        let all = supplies(device, id, c).await?;
        percents |= all.iter().any(|s| s.value.is_some());
        out.extend(all);
    }
    if let Some((id, c)) = find(BuiltIn::PrinterState) {
        let said = column(device, &ProfileOid(TROUBLE.to_vec())).await?;
        // A copier may have a fax as a second one, without a state.
        let bits = said.values().find_map(Value::bytes);
        if let Some(bits) = bits {
            out.push(Sample {
                word: Some(trouble(bits, percents)),
                ..sample(id, c, "")
            });
        }
    }
    Ok(())
}

/// A supply is called by what it is: "Black toner".
fn called(id: &str, c: &Check, name: &str) -> Sample {
    let mut s = sample(id, c, name);
    name.clone_into(&mut s.name);
    s
}

/// What a printer complains about, the worst first.
fn trouble(bits: &[u8], percents: bool) -> (State, String) {
    let on = |n: usize| bits.get(n / 8).is_some_and(|b| b & (0x80 >> (n % 8)) != 0);
    let wrong: Vec<(State, &str)> = WRONG
        .into_iter()
        .enumerate()
        .filter(|(n, _)| on(*n) && !(percents && *n == LOW_TONER))
        .map(|(_, w)| w)
        .collect();
    let bad = |s: State| wrong.iter().filter(move |w| w.0 == s).map(|w| w.1);
    let words: Vec<&str> = bad(State::Critical).chain(bad(State::Warning)).collect();
    let state = wrong.iter().map(|w| w.0).find(|s| *s == State::Critical);
    match words[..] {
        [] => (State::Ok, "Ready".to_owned()),
        _ => (state.unwrap_or(State::Warning), words.join(", ")),
    }
}

/// `prtMarkerSuppliesType`: what it is, and whether its color matters.
fn kind(n: i64) -> Option<(&'static str, bool)> {
    Some(match n {
        3 | 21 => ("toner", true),
        4 => ("Room for waste toner", false),
        5 | 6 => ("ink", true),
        7 => ("ink ribbon", true),
        8 => ("Room for waste ink", false),
        9 => ("drum", true),
        10 => ("developer", true),
        11 | 17 | 22 => ("Fuser oil", false),
        12 | 13 => ("wax", true),
        14 => ("Room for waste wax", false),
        15 => ("Fuser", false),
        16 => ("Corona wire", false),
        18 => ("Cleaner", false),
        19 => ("Fuser cleaning pad", false),
        20 => ("Transfer unit", false),
        32 => ("Staples", false),
        _ => return None,
    })
}

const KNOWN_COLORS: [&str; 6] = [
    "light cyan",
    "light magenta",
    "black",
    "cyan",
    "magenta",
    "yellow",
];

/// A name that stays when a cartridge is replaced by one with another part
/// number: "Black toner".
fn name(what: Option<i64>, color: Option<&str>, description: Option<&str>) -> Option<String> {
    let Some((word, colored)) = what.and_then(kind) else {
        return description.and_then(clean);
    };
    let first = |s: &str| {
        let mut c = s.chars();
        c.next().map(|f| f.to_uppercase().chain(c).collect::<String>())
    };
    if !colored {
        return Some(word.to_owned());
    }
    let find = |text: &str| {
        let text = text.to_lowercase();
        KNOWN_COLORS.into_iter().find(|c| text.contains(c))
    };
    let color = color.and_then(find).or_else(|| description.and_then(find));
    match color {
        Some(color) => first(&format!("{color} {word}")),
        None => first(word),
    }
}

/// What is left: percent, or in words when the printer has no number.
/// -3 is "some", -2 "unknown" and -1 "no limit". What is left of a box for
/// waste is its room, so that less is worse for all of them.
fn left(most: Option<i64>, now: i64, percent: bool, waste: bool) -> Result<f64, (State, &'static str)> {
    #[expect(clippy::cast_precision_loss, reason = "pages and grams, far below 2^52")]
    let part = |now: i64, most: i64| (now as f64 / most as f64 * 100.0).clamp(0.0, 100.0).round();
    match (most.filter(|m| *m > 0), now) {
        (Some(most), 0..) => Ok(part(now, most)),
        (None, 0..=100) if percent => Ok(part(now, 100)),
        (None, 0) => Err((State::Critical, if waste { "Full" } else { "Empty" })),
        (_, -3 | 1..) => Err((State::Ok, if waste { "Has room" } else { "Some left" })),
        _ => Err((State::Unknown, "The printer does not say how much")),
    }
}

async fn supplies(device: &mut Device, id: &str, c: &Check) -> Result<Vec<Sample>, SnmpError> {
    let of = |n: u32| ProfileOid([&SUPPLIES[..], &[n]].concat());
    let level = column(device, &of(9)).await?;
    if level.is_empty() {
        return Ok(Vec::new());
    }
    let most = column(device, &of(8)).await?;
    let unit = column(device, &of(7)).await?;
    let what = column(device, &of(5)).await?;
    let class = column(device, &of(4)).await?;
    let color = column(device, &of(3)).await?;
    let described = column(device, &of(6)).await?;
    let colors = column(device, &ProfileOid(COLORS.to_vec())).await?;
    let int = |c: &Column, n: &Index| c.get(n).and_then(Value::int);
    let names: BTreeMap<Index, Option<String>> = level
        .keys()
        .map(|n| {
            let color = int(&color, n).and_then(|c| u32::try_from(c).ok());
            let color = color.and_then(|c| colors.get(&vec![*n.first()?, c])?.text());
            let text = described.get(n).and_then(Value::text);
            let name = name(int(&what, n), color.as_deref(), text.as_deref());
            (n.clone(), Some(name.unwrap_or_else(|| "Supply".to_owned())))
        })
        .collect();
    let called_all = instances(&names);
    const PERCENT: i64 = 19;
    const RECEPTACLE: i64 = 4;
    Ok(level
        .iter()
        .filter_map(|(n, now)| {
            let mut s = called(id, c, called_all.get(n)?);
            let percent = int(&unit, n) == Some(PERCENT);
            let waste = int(&class, n) == Some(RECEPTACLE);
            match left(int(&most, n), now.int()?, percent, waste) {
                Ok(v) => s.value = Some(v),
                Err((state, word)) => {
                    if state == State::Unknown {
                        s.recommend = Recommend::Offer;
                    }
                    s.word = Some((state, word.to_owned()));
                }
            }
            Some(s)
        })
        .collect())
}

/// Brother's list: 7 bytes each, which are what it is, 01 04, and a number.
/// Those here are hundredths of a percent of what is left.
fn brother(list: &[u8]) -> Vec<(&'static str, f64)> {
    let mut out: Vec<(&'static str, f64)> = Vec::new();
    for record in list.as_chunks::<7>().0 {
        let [what, 1, 4, a, b, c, d] = *record else {
            break;
        };
        let name = match what {
            0x41 => "Drum",
            0x69 => "Belt",
            0x6a => "Fuser",
            0x6b => "Laser",
            0x6c => "Paper feed kit, manual tray",
            0x6d => "Paper feed kit, tray 1",
            0x6f | 0xa1 => "Black toner",
            0x70 | 0xa2 => "Cyan toner",
            0x71 | 0xa3 => "Magenta toner",
            0x72 | 0xa4 => "Yellow toner",
            0x79 => "Cyan drum",
            0x7a => "Magenta drum",
            0x7b => "Yellow drum",
            _ => continue,
        };
        let left = u32::from_be_bytes([a, b, c, d]);
        // Anything else is not a percent, such as all bits set for "none".
        if left <= 10_000 && !out.iter().any(|(n, _)| *n == name) {
            out.push((name, (f64::from(left) / 100.0).round()));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_printer_complains_about() {
        let of = |bits: &[u8], percents| trouble(bits, percents);
        assert_eq!(of(&[0, 0], true), (State::Ok, "Ready".to_owned()));
        assert_eq!(of(&[], true).0, State::Ok);
        assert_eq!(
            of(&[0b1000_0100, 0], true),
            (State::Critical, "Paper jam, Paper is low".to_owned())
        );
        assert_eq!(
            of(&[0, 0b0000_0100], true),
            (State::Warning, "A paper tray is empty".to_owned())
        );
        // The toner tells that itself, when it can.
        assert_eq!(of(&[0b0010_0000], true).0, State::Ok);
        assert_eq!(
            of(&[0b0010_0000], false),
            (State::Warning, "Toner is low".to_owned())
        );
    }

    #[test]
    fn supplies_have_names_that_stay() {
        let of = |what, color, text| name(Some(what), color, Some(text)).expect("a name");
        assert_eq!(of(3, Some("black"), "Black Cartridge EX410A"), "Black toner");
        assert_eq!(of(21, None, "Cyan Toner EX-5240C"), "Cyan toner");
        assert_eq!(of(3, Some("unknown"), "Toner"), "Toner");
        assert_eq!(of(4, Some("black"), "Waste"), "Room for waste toner");
        assert_eq!(of(1, None, "Maintenance Kit"), "Maintenance Kit");
        assert_eq!(name(None, None, None), None);
    }

    #[test]
    fn what_is_left() {
        assert_eq!(left(Some(5000), 1250, false, false), Ok(25.0));
        assert_eq!(left(Some(100), 130, true, false), Ok(100.0));
        assert_eq!(left(Some(-2), 40, true, false), Ok(40.0));
        assert_eq!(left(Some(-2), -3, true, false), Err((State::Ok, "Some left")));
        assert_eq!(left(Some(100), -3, true, true), Err((State::Ok, "Has room")));
        assert_eq!(left(Some(-2), 0, false, false), Err((State::Critical, "Empty")));
        assert_eq!(
            left(Some(100), -2, true, false).map_err(|e| e.0),
            Err(State::Unknown)
        );
    }

    #[test]
    fn a_list_of_brother() {
        let mut list = Vec::new();
        for (what, value) in [
            (0x63, 1_u32),
            (0x41, 6_600),
            (0x81, 80),
            (0x6f, 7_940),
            (0x70, u32::MAX),
        ] {
            list.extend([what, 1, 4]);
            list.extend(value.to_be_bytes());
        }
        list.extend([0xff; 7]);
        assert_eq!(brother(&list), [("Drum", 66.0), ("Black toner", 79.0)]);
        assert_eq!(brother(b"\xff"), []);
    }
}
