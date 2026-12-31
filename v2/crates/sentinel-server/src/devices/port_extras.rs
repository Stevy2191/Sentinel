//! What some ports tell besides their counters (phase 3, D7): how much light
//! their optic sends and gets, how warm it is, the limits its maker gave it,
//! and the power a port gives to what is plugged in. Every maker tells it in
//! its own way; a value that cannot be tied to one port for sure is left out.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::LazyLock;
use std::time::{Duration, Instant};

use regex::Regex;
use sentinel_snmp::{Device, Oid, SnmpError, Value};
use sentinel_state::threshold::number;

use super::values::Reading;

/// What a device can tell, and its limits, are looked for this often.
const LOOK_EVERY: Duration = Duration::from_secs(1800);
/// Trouble that was read longer ago than this says nothing about now. Ports
/// are read every five minutes.
const OLD: Duration = Duration::from_secs(900);
/// Rows of one table that are read. A big chassis has a few thousand sensors.
const MAX_ROWS: usize = 20_000;

/// `sysObjectID` of Cisco, and of HP and Aruba (ProCurve).
const CISCO: [u32; 7] = [1, 3, 6, 1, 4, 1, 9];
const HP: [u32; 7] = [1, 3, 6, 1, 4, 1, 11];

/// `entPhysicalDescr`, `entPhysicalContainedIn` and `entPhysicalName`.
const ENTITY: [u32; 11] = [1, 3, 6, 1, 2, 1, 47, 1, 1, 1, 1];
/// `entAliasMappingIdentifier`, by part and a number: which port a part is.
const ALIAS: [u32; 12] = [1, 3, 6, 1, 2, 1, 47, 1, 3, 2, 1, 2];
const IF_INDEX: [u32; 10] = [1, 3, 6, 1, 2, 1, 2, 2, 1, 1];

/// `entPhySensorTable`: kind, scale, precision, value, status.
const SENSORS: [u32; 10] = [1, 3, 6, 1, 2, 1, 99, 1, 1, 1];
/// The same of Cisco, and its limits by sensor and a number: severity,
/// relation, value.
const CISCO_SENSORS: [u32; 13] = [1, 3, 6, 1, 4, 1, 9, 9, 91, 1, 1, 1, 1];
const CISCO_LIMITS: [u32; 13] = [1, 3, 6, 1, 4, 1, 9, 9, 91, 1, 2, 1, 1];

/// `hpicfXcvrInfoTable`, by port: temperature (1/1000 °C), sent and received
/// light (1/1000 dBm), and its limits: °C, then tenths of a microwatt.
const HP_OPTICS: [u32; 16] = [1, 3, 6, 1, 4, 1, 11, 2, 14, 11, 5, 1, 82, 1, 1, 1];
/// `hpicfPoePethPsePortActualPower`: milliwatts.
const HP_POE: [u32; 16] = [1, 3, 6, 1, 4, 1, 11, 2, 14, 11, 1, 9, 1, 1, 1, 8];

/// Broadcom's own software, which EdgeSwitch and others are made of:
/// `boxServicesFiberPortsOpticsTable`: temperature (tenths), sent and
/// received light (1/100 dBm), and whether the light is lost.
const FASTPATH_OPTICS: [u32; 13] = [1, 3, 6, 1, 4, 1, 4413, 1, 1, 43, 1, 18, 1];
/// `agentPethOutputPower`: milliwatts.
const FASTPATH_POE: [u32; 14] = [1, 3, 6, 1, 4, 1, 4413, 1, 1, 15, 1, 1, 1, 2];

/// `pethPsePortDetectionStatus`, by group and port.
const POE: [u32; 11] = [1, 3, 6, 1, 2, 1, 105, 1, 1, 1, 6];
/// `cpeExtPsePortEntry`: consumption (milliwatts), and which part it is.
const CISCO_POE: [u32; 12] = [1, 3, 6, 1, 4, 1, 9, 9, 402, 1, 2, 1];

/// Less light than any optic can see: the device means none.
const DARK: f64 = -40.0;

/// The least light that kinds of optics are made for (dBm, average), by a
/// part of their name or description. The first that fits counts. From
/// Cisco's data sheets c78-366584 (1G), c78-455693 (10G) and c78-736950 (25G);
/// those of other makers follow the same standards. Kinds with several lanes
/// are not here, nor those whose name can mean several things.
const KINDS: [(&str, &str, f64); 15] = [
    (r"25g(base)?-?sr", "25GBASE-SR", -10.3),
    // For both speeds. At 25G it needs a bit more (-13.3).
    (r"10/25g-lr", "10GBASE-LR", -14.4),
    (r"25g(base)?-?lr", "25GBASE-LR", -13.3),
    (r"10g(base)?-?lrm", "10GBASE-LRM", -8.4),
    (r"10g(base)?-?sr", "10GBASE-SR", -9.9),
    (r"10g(base)?-?lr", "10GBASE-LR", -14.4),
    (r"10g(base)?-?er", "10GBASE-ER", -15.8),
    (r"10g(base)?-?zr", "10GBASE-ZR", -24.0),
    (r"1000base-?sx|glc-sx|sfp-ge-s\b", "1000BASE-SX", -17.0),
    (
        r"1000base-?(lx|lh)|glc-lh|glc-lx|sfp-ge-l\b",
        "1000BASE-LX",
        -20.0,
    ),
    (r"1000base-?ex|glc-ex", "1000BASE-EX", -22.0),
    (r"1000base-?zx|glc-zx|sfp-ge-z\b", "1000BASE-ZX", -23.0),
    (r"1000base-?bx-?10|glc-bx-[ud]", "1000BASE-BX10", -19.5),
    (r"glc-bx40", "1000BASE-BX40", -25.0),
    (r"glc-bx80", "1000BASE-BX80", -27.0),
];

static KNOWN_KINDS: LazyLock<Vec<(Regex, Needs)>> = LazyLock::new(|| {
    let one = |(pattern, kind, dbm): &(&str, &'static str, f64)| {
        let regex = Regex::new(&format!(r"(?i)(^|[^0-9a-z])({pattern})")).ok()?;
        Some((regex, Needs { kind, dbm: *dbm }))
    };
    KINDS.iter().filter_map(one).collect()
});

/// How much light an optic needs, by what it is called.
fn needs(name: &str) -> Option<Needs> {
    KNOWN_KINDS
        .iter()
        .find(|(r, _)| r.is_match(name))
        .map(|(_, n)| *n)
}

type Index = Vec<u32>;
type Column = BTreeMap<Index, Value>;

/// A port as it is known now.
#[derive(Debug, Clone, Default)]
pub struct Place {
    /// Its id.
    pub id: i64,
    /// Its name, and the long one.
    pub names: [String; 2],
    /// A cable goes into it.
    pub physical: bool,
    /// It is up.
    pub up: bool,
}

/// The ports by their number.
pub type Places = BTreeMap<u32, Place>;

/// What is measured of an optic.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum What {
    LightIn,
    LightOut,
    Temperature,
}

impl What {
    const fn metric(self) -> [&'static str; 3] {
        match self {
            Self::LightIn => ["port.light_in", "port.light_in_low", "port.light_in_high"],
            Self::LightOut => ["port.light_out", "port.light_out_low", "port.light_out_high"],
            Self::Temperature => ["port.optic_temp", "port.optic_temp_low", "port.optic_temp_high"],
        }
    }

    const fn unit(self) -> &'static str {
        match self {
            Self::Temperature => "C",
            _ => "dBm",
        }
    }
}

/// From where to where an optic is fine, by its maker.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Range {
    low: Option<f64>,
    high: Option<f64>,
}

impl Range {
    /// Some optics have nothing in there, or nonsense.
    fn sane(self) -> Self {
        match (self.low, self.high) {
            (Some(l), Some(h)) if l >= h => Self::default(),
            _ => self,
        }
    }
}

/// One value of an optic.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Measured {
    value: f64,
    range: Range,
    /// How much light an optic of its kind needs, when it does not say.
    needs: Option<Needs>,
}

/// The least light a kind of optic is made for.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Needs {
    kind: &'static str,
    dbm: f64,
}

/// By port number. An optic with several lanes has its worst one here.
type Optics = BTreeMap<(u32, What), Measured>;

/// Keeps the darkest or warmest lane.
fn worst(all: &mut Optics, port: u32, what: What, new: Measured) {
    all.entry((port, what))
        .and_modify(|m| {
            let worse = match what {
                What::Temperature => new.value > m.value,
                _ => new.value < m.value,
            };
            if worse {
                *m = new;
            }
        })
        .or_insert(new);
}

/// A sensor that belongs to an optic.
#[derive(Debug, Clone, PartialEq)]
struct Sensor {
    port: u32,
    what: What,
    /// It says watts, and is meant in dBm.
    watts: bool,
    factor: f64,
    range: Range,
    needs: Option<Needs>,
}

/// How a device tells of its optics.
#[derive(Debug, Clone, Default)]
enum Source {
    #[default]
    None,
    Sensors(&'static [u32], BTreeMap<u32, Sensor>),
    Hp(BTreeMap<(u32, What), Range>),
    Fastpath,
}

/// How a device tells how much power a port gives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Power {
    Hp,
    Fastpath,
    Cisco,
}

/// What a device can tell.
#[derive(Debug, Clone, Default)]
struct Known {
    optics: Source,
    /// Port number by group and port of the PoE table.
    poe: BTreeMap<Index, u32>,
    power: Option<Power>,
    /// The device has only the table with the watts: no state of its own.
    only_watts: bool,
}

/// The optics and the power of the ports of a device between polls.
#[derive(Debug, Default)]
pub struct Extras {
    known: Known,
    /// When it was looked for, and the numbers of the ports then.
    looked: Option<(Instant, BTreeMap<u32, i64>)>,
    /// What is wrong, by the id of the port.
    trouble: HashMap<i64, Vec<String>>,
    read: Option<Instant>,
}

/// Everything below a name, by the rest of it. A device that refuses has
/// nothing there; silence is an error.
async fn column(device: &mut Device, below: &[u32]) -> Result<Column, SnmpError> {
    let below = Oid::from_slice(below);
    match device.walk(&below).await {
        Err(e) if e.answered() => Ok(Column::new()),
        Err(e) => Err(e),
        Ok(walk) => Ok(walk
            .values
            .into_iter()
            .take(MAX_ROWS)
            .filter_map(|(o, v)| Some((o.strip_prefix(&below)?.arcs().to_vec(), v)))
            .collect()),
    }
}

fn at(base: &[u32], column: u32) -> Vec<u32> {
    [base, &[column]].concat()
}

fn dbm(milliwatts: f64) -> Option<f64> {
    (milliwatts > 0.0).then(|| 10.0 * milliwatts.log10())
}

fn tidy(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

/// Whether a name of a sensor has this name of a port in it: "Te1/1/1" is
/// not in "Te1/1/10 Receive Power".
fn mentions(text: &str, port: &str) -> bool {
    // A name such as "1" would be everywhere.
    if port.len() < 3 || !port.bytes().any(|b| b.is_ascii_digit()) {
        return false;
    }
    let part = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric() || "/.".contains(c));
    text.match_indices(port).any(|(n, found)| {
        let before = text.get(..n).and_then(|t| t.chars().next_back());
        let after = text.get(n + found.len()..).and_then(|t| t.chars().next());
        !part(before) && !part(after)
    })
}

/// What a sensor of an optic measures. `None` when its name does not say
/// which way the light goes.
fn meaning(kind: i64, name: &str) -> Option<(What, bool)> {
    let name = name.to_lowercase();
    let has = |words: &[&str]| {
        name.split(|c: char| !c.is_ascii_alphanumeric())
            .any(|w| words.contains(&w))
    };
    let light = match (
        has(&["receive", "rx", "input"]),
        has(&["transmit", "tx", "output"]),
    ) {
        (true, false) => Some(What::LightIn),
        (false, true) => Some(What::LightOut),
        _ => None,
    };
    match kind {
        8 => Some((What::Temperature, false)),
        14 => Some((light?, false)),
        // Watts: only what says that it is of an optic, not of a supply.
        6 if name.contains("power") => Some((light?, true)),
        _ => None,
    }
}

/// `EntitySensorDataScale` goes in steps of a thousand, 9 being one.
fn factor(scale: Option<i64>, precision: Option<i64>) -> f64 {
    let small = |n: i64, most: i64| i32::try_from(n.clamp(-most, most)).unwrap_or_default();
    10_f64.powi(3 * small(scale.unwrap_or(9) - 9, 8) - small(precision.unwrap_or(0), 9))
}

impl Sensor {
    fn value(&self, raw: f64) -> Option<f64> {
        let v = raw * self.factor;
        let v = if self.watts { dbm(v * 1000.0)? } else { v };
        v.is_finite().then(|| tidy(v))
    }
}

/// Which port each part is or is in, by its number.
async fn ports_of_parts(device: &mut Device, places: &Places) -> Result<BTreeMap<u32, u32>, SnmpError> {
    let own = Oid::from_slice(&IF_INDEX);
    let mut out: BTreeMap<u32, u32> = BTreeMap::new();
    for (n, v) in column(device, &ALIAS).await? {
        let port = match &v {
            Value::Oid(o) => o.strip_prefix(&own).and_then(|o| o.arcs().first().copied()),
            _ => None,
        };
        if let (Some(part), Some(port)) = (n.first(), port.filter(|p| places.contains_key(p))) {
            out.insert(*part, port);
        }
    }
    if out.is_empty() {
        return Ok(out);
    }
    let inside: BTreeMap<u32, u32> = column(device, &at(&ENTITY, 4))
        .await?
        .into_iter()
        .filter_map(|(n, v)| Some((*n.first()?, u32::try_from(v.int()?).ok()?)))
        .collect();
    let direct = out.clone();
    for part in inside.keys() {
        let mut up = *part;
        // The module in the port, and its sensors. Any further up is the
        // switch itself.
        for _ in 0..4 {
            if let Some(port) = direct.get(&up) {
                out.insert(*part, *port);
                break;
            }
            let Some(next) = inside.get(&up) else { break };
            up = *next;
        }
    }
    Ok(out)
}

/// The sensors that belong to optics.
async fn sensors(
    device: &mut Device,
    table: &'static [u32],
    places: &Places,
) -> Result<BTreeMap<u32, Sensor>, SnmpError> {
    let kinds: BTreeMap<u32, i64> = column(device, &at(table, 1))
        .await?
        .into_iter()
        .filter_map(|(n, v)| Some((*n.first()?, v.int()?)))
        .collect();
    let light = |k: &i64| matches!(k, 6 | 14);
    if !kinds.values().any(light) {
        return Ok(BTreeMap::new());
    }
    let named = column(device, &at(&ENTITY, 7)).await?;
    let described = column(device, &at(&ENTITY, 2)).await?;
    let parts = ports_of_parts(device, places).await?;
    let scale = column(device, &at(table, 2)).await?;
    let digits = column(device, &at(table, 3)).await?;
    let mut out = BTreeMap::new();
    for (n, kind) in kinds {
        let index = vec![n];
        let text = |c: &Column| c.get(&index).and_then(Value::text).unwrap_or_default();
        let name = format!("{} {}", text(&named), text(&described));
        let Some((what, watts)) = meaning(kind, &name) else {
            continue;
        };
        let by_name = places
            .iter()
            .filter(|(_, p)| p.names.iter().any(|port| mentions(&name, port)));
        let Some(port) = by_name.map(|(n, _)| *n).next().or_else(|| parts.get(&n).copied()) else {
            continue;
        };
        let int = |c: &Column| c.get(&index).and_then(Value::int);
        out.insert(
            n,
            Sensor {
                port,
                what,
                watts,
                factor: factor(int(&scale), int(&digits)),
                range: Range::default(),
                needs: None,
            },
        );
    }
    // A port with copper has no optic, whatever else is warm in there.
    let lit: BTreeSet<u32> = out
        .values()
        .filter(|s| s.what != What::Temperature)
        .map(|s| s.port)
        .collect();
    out.retain(|_, s| lit.contains(&s.port));
    if !out.is_empty() && table == CISCO_SENSORS {
        cisco_limits(device, &mut out).await?;
    }
    if out
        .values()
        .any(|s| s.what == What::LightIn && s.range.low.is_none())
    {
        let models = column(device, &at(&ENTITY, 13)).await?;
        let found = kinds_of(&[&models, &described, &named], &parts, places);
        for s in out
            .values_mut()
            .filter(|s| s.what == What::LightIn && s.range.low.is_none())
        {
            s.needs = found.get(&s.port).copied();
        }
    }
    Ok(out)
}

/// The kind of the optic in each port. Its model says it best, then its
/// description. Two that say different things say nothing.
fn kinds_of(texts: &[&Column], parts: &BTreeMap<u32, u32>, places: &Places) -> BTreeMap<u32, Needs> {
    let mut out: BTreeMap<u32, Option<Needs>> = BTreeMap::new();
    let rows: BTreeSet<&Index> = texts.iter().flat_map(|c| c.keys()).collect();
    for row in rows {
        let of = |c: &&Column| c.get(row).and_then(Value::text);
        let Some(found) = texts.iter().filter_map(of).find_map(|t| needs(&t)) else {
            continue;
        };
        let texts: Vec<String> = texts.iter().filter_map(of).collect();
        let named = places.iter().find(|(_, p)| {
            let is = |t: &String| p.names.iter().any(|port| mentions(t, port));
            texts.iter().any(is)
        });
        let port = named
            .map(|(n, _)| *n)
            .or_else(|| parts.get(row.first()?).copied());
        if let Some(port) = port {
            out.entry(port)
                .and_modify(|k| *k = k.filter(|k| *k == found))
                .or_insert(Some(found));
        }
    }
    out.into_iter().filter_map(|(port, k)| Some((port, k?))).collect()
}

/// The limits at which Cisco calls it an alarm. Those of its warnings are
/// not used: many good links live beyond them.
async fn cisco_limits(device: &mut Device, all: &mut BTreeMap<u32, Sensor>) -> Result<(), SnmpError> {
    const MAJOR: i64 = 20;
    let severity = column(device, &at(&CISCO_LIMITS, 2)).await?;
    if severity.is_empty() {
        return Ok(());
    }
    let relation = column(device, &at(&CISCO_LIMITS, 3)).await?;
    let value = column(device, &at(&CISCO_LIMITS, 4)).await?;
    for (n, s) in severity {
        let int = |c: &Column| c.get(&n).and_then(Value::int);
        let (Some(sensor), true) = (
            n.first().and_then(|p| all.get_mut(p)),
            s.int().is_some_and(|s| s >= MAJOR),
        ) else {
            continue;
        };
        let raw = value.get(&n).and_then(Value::number);
        let Some(limit) = raw.and_then(|v| sensor.value(v)) else {
            continue;
        };
        let r = &mut sensor.range;
        match int(&relation) {
            Some(1 | 2) => r.low = Some(r.low.map_or(limit, |l| l.max(limit))),
            Some(3 | 4) => r.high = Some(r.high.map_or(limit, |h| h.min(limit))),
            _ => {}
        }
    }
    for s in all.values_mut() {
        s.range = s.range.sane();
    }
    Ok(())
}

/// By port, and what: the column of the value, what it is multiplied with,
/// and the columns of the limits, high and low.
const HP_COLUMNS: [(What, u32, [u32; 2]); 3] = [
    (What::Temperature, 11, [18, 19]),
    (What::LightOut, 14, [30, 31]),
    (What::LightIn, 15, [34, 35]),
];

async fn hp_limits(device: &mut Device) -> Result<BTreeMap<(u32, What), Range>, SnmpError> {
    let mut out: BTreeMap<(u32, What), Range> = BTreeMap::new();
    let base = at(&HP_OPTICS, 1);
    for (what, _, limits) in HP_COLUMNS {
        for (high, c) in [true, false].into_iter().zip(limits) {
            for (n, v) in column(device, &at(&base, c)).await? {
                let (Some(port), Some(v)) = (n.first(), v.number()) else {
                    continue;
                };
                let limit = match what {
                    What::Temperature => Some(v / 1000.0).filter(|v| *v != 0.0),
                    // Tenths of a microwatt.
                    _ => dbm(v / 10_000.0),
                };
                let r = out.entry((*port, what)).or_default();
                if high {
                    r.high = limit.map(tidy);
                } else {
                    r.low = limit.map(tidy);
                }
            }
        }
    }
    out.values_mut().for_each(|r| *r = r.sane());
    Ok(out)
}

async fn hp(
    device: &mut Device,
    limits: &BTreeMap<(u32, What), Range>,
    places: &Places,
) -> Result<Optics, SnmpError> {
    let mut out = Optics::new();
    let base = at(&HP_OPTICS, 1);
    for (what, c, _) in HP_COLUMNS {
        for (n, v) in column(device, &at(&base, c)).await? {
            let port = n.first().filter(|p| places.contains_key(p));
            let (Some(port), Some(v)) = (port, v.number()) else {
                continue;
            };
            let value = tidy(v / 1000.0);
            let range = limits.get(&(*port, what)).copied().unwrap_or_default();
            let needs = None;
            worst(&mut out, *port, what, Measured { value, range, needs });
        }
    }
    // An optic that does not measure says zero for all.
    let measures = |p: u32| out.iter().any(|((n, _), m)| *n == p && m.value != 0.0);
    let ports: BTreeSet<u32> = out.keys().map(|k| k.0).filter(|p| measures(*p)).collect();
    out.retain(|(p, _), _| ports.contains(p));
    Ok(out)
}

async fn fastpath(device: &mut Device, places: &Places) -> Result<Optics, SnmpError> {
    let mut out = Optics::new();
    for (what, c, by) in [
        (What::Temperature, 2, 10.0),
        (What::LightOut, 5, 100.0),
        (What::LightIn, 6, 100.0),
    ] {
        for (n, v) in column(device, &at(&FASTPATH_OPTICS, c)).await? {
            // Numbers written as text are taken too.
            let v = v.number().or_else(|| v.text()?.trim().parse().ok());
            let (Some(port), Some(v)) = (n.first(), v) else {
                continue;
            };
            let value = tidy(v / by);
            let range = Range::default();
            let needs = None;
            worst(&mut out, *port, what, Measured { value, range, needs });
        }
    }
    let measures = |p: u32| out.iter().any(|((n, _), m)| *n == p && m.value != 0.0);
    let ports: BTreeSet<u32> = out.keys().map(|k| k.0).filter(|p| measures(*p)).collect();
    out.retain(|(p, _), _| ports.contains(p));
    Ok(if ours(&out, places) { out } else { Optics::new() })
}

/// Whether the numbers of the optics are those of the ports. Nothing says so:
/// a switch with 48 copper ports may count its four optics from 1. An optic
/// that gets light is in a port that is up.
fn ours(optics: &Optics, places: &Places) -> bool {
    let ports: BTreeSet<u32> = optics.keys().map(|k| k.0).collect();
    let all = ports
        .iter()
        .all(|p| places.get(p).is_some_and(|place| place.physical));
    let lit = |p: &u32| {
        optics
            .get(&(*p, What::LightIn))
            .is_some_and(|m| m.value > -30.0 && m.value != 0.0)
    };
    let from_one = ports.contains(&1) && ports.len() < places.values().filter(|p| p.physical).count();
    all && (!from_one || ports.iter().filter(|p| lit(p)).all(|p| places[p].up))
}

impl Extras {
    /// Reads them, for the ports there are. What is wrong is kept for the
    /// checks of ports ([`Extras::trouble`]).
    pub async fn read(
        &mut self,
        device: &mut Device,
        object_id: Option<&Oid>,
        places: &Places,
    ) -> Result<Vec<Reading>, SnmpError> {
        let now = Instant::now();
        let numbers: BTreeMap<u32, i64> = places.iter().map(|(n, p)| (*n, p.id)).collect();
        let due = self
            .looked
            .as_ref()
            .is_none_or(|(when, then)| now - *when >= LOOK_EVERY || *then != numbers);
        if due {
            self.known = look(device, object_id, places).await?;
            self.looked = Some((now, numbers));
        }
        let optics = self.optics(device, places).await?;
        let (gives, watts) = self.poe(device).await?;

        let mut out = Vec::new();
        let mut trouble: HashMap<i64, Vec<String>> = HashMap::new();
        for ((port, what), m) in &optics {
            let Some(p) = places.get(port) else { continue };
            let [metric, low, high] = what.metric();
            let gauge = |metric: &str, v: f64| {
                Reading::gauge(metric, p.id.to_string(), what.unit(), v).named(&p.names[0])
            };
            out.push(gauge(metric, m.value.max(DARK)).graphed());
            out.extend(m.range.low.map(|v| gauge(low, v)));
            out.extend(m.range.high.map(|v| gauge(high, v)));
            out.extend(m.needs.map(|n| gauge("port.light_in_needs", n.dbm)));
            trouble.entry(p.id).or_default().extend(beyond(*what, m));
        }
        for (port, status) in gives {
            let Some(p) = places.get(&port) else { continue };
            let word = match status {
                1 => "off",
                2 => "waiting",
                3 => "on",
                4 | 6 => "fault",
                5 => "test",
                _ => continue,
            };
            if word == "fault" {
                let list = trouble.entry(p.id).or_default();
                list.push("its power over Ethernet has a fault".to_owned());
            }
            out.push(Reading::text("port.poe", p.id.to_string(), word).named(&p.names[0]));
        }
        for (port, w) in watts {
            if let Some(p) = places.get(&port) {
                let r = Reading::gauge("port.poe_power", p.id.to_string(), "W", tidy(w));
                out.push(r.named(&p.names[0]).graphed());
            }
        }
        self.trouble = trouble;
        self.read = Some(now);
        Ok(out)
    }

    /// What is wrong with a port, in words.
    pub fn trouble(&self, id: i64) -> Vec<String> {
        let fresh = self.read.is_some_and(|r| r.elapsed() < OLD);
        let found = self.trouble.get(&id).filter(|_| fresh);
        found.cloned().unwrap_or_default()
    }

    async fn optics(&self, device: &mut Device, places: &Places) -> Result<Optics, SnmpError> {
        let (table, known) = match &self.known.optics {
            Source::None => return Ok(Optics::new()),
            Source::Hp(limits) => return hp(device, limits, places).await,
            Source::Fastpath => return fastpath(device, places).await,
            Source::Sensors(table, known) => (table, known),
        };
        let mut out = Optics::new();
        let of = |c: u32, n: u32| Oid::from_slice(&at(table, c)).child(n);
        let ask: Vec<Oid> = known.keys().flat_map(|n| [of(4, *n), of(5, *n)]).collect();
        let said = match device.get(&ask).await {
            Err(e) if e.answered() => BTreeMap::new(),
            said => said?,
        };
        for (n, s) in known {
            // Anything but "fine" means that the value is none.
            if said.get(&of(5, *n)).and_then(Value::int).is_some_and(|s| s != 1) {
                continue;
            }
            let raw = said.get(&of(4, *n)).and_then(Value::number);
            // No light at all has no logarithm.
            let value = raw.and_then(|v| s.value(v).or(s.watts.then_some(DARK)));
            if let Some(value) = value {
                worst(
                    &mut out,
                    s.port,
                    s.what,
                    Measured {
                        value,
                        range: s.range,
                        needs: s.needs,
                    },
                );
            }
        }
        Ok(out)
    }

    /// The state of power over Ethernet and the watts, by port number.
    async fn poe(&self, device: &mut Device) -> Result<(BTreeMap<u32, i64>, BTreeMap<u32, f64>), SnmpError> {
        let known = &self.known;
        if known.poe.is_empty() {
            return Ok(Default::default());
        }
        let port = |n: &Index| known.poe.get(n).copied();
        let mut status: BTreeMap<u32, i64> = BTreeMap::new();
        if !known.only_watts {
            let said = column(device, &POE).await?;
            status.extend(said.iter().filter_map(|(n, v)| Some((port(n)?, v.int()?))));
        }
        let table = match known.power {
            None => return Ok((status, BTreeMap::new())),
            Some(p) => power_table(p),
        };
        let watts = column(device, &table).await?;
        let watts = watts
            .iter()
            .filter_map(|(n, v)| Some((port(n)?, v.number()? / 1000.0)));
        let watts: BTreeMap<u32, f64> = watts.filter(|(_, w)| (0.0..=200.0).contains(w)).collect();
        if known.only_watts {
            // What gives power is on. None can mean several things.
            status.extend(watts.iter().filter(|(_, w)| **w > 0.0).map(|(p, _)| (*p, 3)));
        }
        Ok((status, watts))
    }
}

fn power_table(p: Power) -> Vec<u32> {
    match p {
        Power::Hp => HP_POE.to_vec(),
        Power::Fastpath => FASTPATH_POE.to_vec(),
        Power::Cisco => at(&CISCO_POE, 9),
    }
}

/// Finds out how a device tells of these things, if it does.
async fn look(device: &mut Device, object_id: Option<&Oid>, places: &Places) -> Result<Known, SnmpError> {
    let made_by = |maker: &[u32]| object_id.is_some_and(|o| o.arcs().starts_with(maker));
    let (cisco, is_hp) = (made_by(&CISCO), made_by(&HP));
    let mut known = Known::default();
    if is_hp && !column(device, &at(&at(&HP_OPTICS, 1), 14)).await?.is_empty() {
        known.optics = Source::Hp(hp_limits(device).await?);
    } else if !is_hp && !cisco && !column(device, &at(&FASTPATH_OPTICS, 6)).await?.is_empty() {
        known.optics = Source::Fastpath;
    } else {
        let tables: &[&'static [u32]] = if cisco {
            &[&CISCO_SENSORS, &SENSORS]
        } else {
            &[&SENSORS]
        };
        for table in tables {
            let found = sensors(device, table, places).await?;
            if !found.is_empty() {
                known.optics = Source::Sensors(table, found);
                break;
            }
        }
    }

    let rows: Vec<Index> = column(device, &POE).await?.into_keys().collect();
    if rows.is_empty() {
        // An EdgeSwitch has no standard table, but may have its maker's.
        if !cisco && !is_hp {
            let rows: Vec<Index> = column(device, &FASTPATH_POE).await?.into_keys().collect();
            known.poe = numbered(&rows, places);
            known.power = (!known.poe.is_empty()).then_some(Power::Fastpath);
            known.only_watts = known.power.is_some();
        }
        return Ok(known);
    }
    if cisco {
        let parts = ports_of_parts(device, places).await?;
        for (n, part) in column(device, &at(&CISCO_POE, 11)).await? {
            let part = part.int().and_then(|p| u32::try_from(p).ok());
            if let Some(port) = part.and_then(|p| parts.get(&p)) {
                known.poe.insert(n, *port);
            }
        }
        known.power = Some(Power::Cisco);
        return Ok(known);
    }
    known.poe = numbered(&rows, places);
    if !known.poe.is_empty() {
        let own = if is_hp { Power::Hp } else { Power::Fastpath };
        let tells = !column(device, &power_table(own)).await?.is_empty();
        known.power = tells.then_some(own);
    }
    Ok(known)
}

/// The rows of a PoE table whose second number is that of a port. In a stack
/// that counts from 1 on each unit nobody can tell which port is meant.
fn numbered(rows: &[Index], places: &Places) -> BTreeMap<Index, u32> {
    let mut seen = BTreeSet::new();
    let mut out = BTreeMap::new();
    for row in rows {
        let [_, port] = row[..] else {
            return BTreeMap::new();
        };
        if !seen.insert(port) {
            return BTreeMap::new();
        }
        if places.get(&port).is_some_and(|p| p.physical) {
            out.insert(row.clone(), port);
        }
    }
    out
}

/// What to say about a value that is beyond the limits of the optic.
fn beyond(what: What, m: &Measured) -> Option<String> {
    if let Some(n) = m.needs.filter(|n| m.value < n.dbm) {
        let (value, needs) = (number(m.value.max(DARK)), number(n.dbm));
        let kind = n.kind;
        return Some(format!(
            "its optic gets too little light ({value} dBm; {kind} needs {needs} dBm, the optic gives no limit)"
        ));
    }
    let high = m.range.high.filter(|h| m.value > *h);
    let low = m.range.low.filter(|l| m.value < *l);
    let limit = high.or(low)?;
    let (is, unit) = match (what, high.is_some()) {
        (What::LightIn, false) => ("gets too little light", " dBm"),
        (What::LightIn, true) => ("gets too much light", " dBm"),
        (What::LightOut, false) => ("sends too little light", " dBm"),
        (What::LightOut, true) => ("sends too much light", " dBm"),
        (What::Temperature, false) => ("is too cold", " °C"),
        (What::Temperature, true) => ("is too hot", " °C"),
    };
    Some(format!(
        "its optic {is} ({}{unit}, limit {}{unit})",
        number(m.value.max(DARK)),
        number(limit)
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn places(all: &[(u32, &str, bool)]) -> Places {
        all.iter()
            .map(|(n, name, up)| {
                let names = [(*name).to_owned(), format!("Long {name}")];
                let id = i64::from(*n) + 1000;
                let (physical, up) = (true, *up);
                (
                    *n,
                    Place {
                        id,
                        names,
                        physical,
                        up,
                    },
                )
            })
            .collect()
    }

    #[test]
    fn a_name_of_a_port_is_found_whole() {
        assert!(mentions("Te1/1/1 Receive Power Sensor", "Te1/1/1"));
        assert!(mentions("DOM RX Power Sensor for Ethernet1", "Ethernet1"));
        assert!(!mentions("Te1/1/10 Receive Power Sensor", "Te1/1/1"));
        assert!(!mentions("Ethernet1/2 rx", "Ethernet1"));
        assert!(!mentions("Sensor 1", "1"));
    }

    #[test]
    fn sensors_say_what_they_are() {
        let light = |name: &str| meaning(14, name);
        assert_eq!(
            light("Te1/1/1 Receive Power Sensor"),
            Some((What::LightIn, false))
        );
        assert_eq!(light("xe-0/0/1 Tx power"), Some((What::LightOut, false)));
        assert_eq!(light("Optical power"), None);
        assert_eq!(meaning(6, "Rx Power Ethernet1"), Some((What::LightIn, true)));
        assert_eq!(meaning(6, "PSU 1 Output"), None);
        assert_eq!(meaning(4, "Te1/1/1 Supply Voltage"), None);
    }

    #[test]
    fn light_in_watts_becomes_dbm() {
        let s = Sensor {
            port: 1,
            what: What::LightIn,
            watts: true,
            factor: factor(Some(7), Some(1)),
            range: Range::default(),
            needs: None,
        };
        // 501.2 microwatts.
        assert_eq!(s.value(5012.0), Some(-3.0));
        assert_eq!(s.value(0.0), None);
    }

    #[test]
    fn beyond_the_limits_of_the_optic() {
        let range = Range {
            low: Some(-14.4),
            high: Some(0.5),
        };
        let at = |value: f64| {
            beyond(
                What::LightIn,
                &Measured {
                    value,
                    range,
                    needs: None,
                },
            )
        };
        assert_eq!(at(-6.2), None);
        assert_eq!(
            at(-17.3).as_deref(),
            Some("its optic gets too little light (-17.3 dBm, limit -14.4 dBm)")
        );
        assert!(at(1.0).is_some_and(|t| t.contains("too much")));
        let none = Range {
            low: Some(0.0),
            high: Some(0.0),
        };
        assert_eq!(none.sane(), Range::default());
    }

    #[test]
    fn an_optic_without_limits_goes_by_its_kind() {
        let kind = |name: &str| needs(name).map(|n| (n.kind, n.dbm));
        for (name, is) in [
            ("SFP-10G-LR-S", Some(("10GBASE-LR", -14.4))),
            ("SFP-10GBase-LR", Some(("10GBASE-LR", -14.4))),
            ("SFP-10G-LRM", Some(("10GBASE-LRM", -8.4))),
            ("SFP-10/25G-LR-S", Some(("10GBASE-LR", -14.4))),
            ("SFP-25G-SR-S", Some(("25GBASE-SR", -10.3))),
            ("GLC-SX-MMD", Some(("1000BASE-SX", -17.0))),
            ("1000BaseSX SFP", Some(("1000BASE-SX", -17.0))),
            ("GLC-LH-SMD", Some(("1000BASE-LX", -20.0))),
            ("GLC-BX-U", Some(("1000BASE-BX10", -19.5))),
            // Four lanes, copper, and no optic at all.
            ("QSFP-40G-LR4", None),
            ("QSFP-100G-SR4-S", None),
            ("SFP-H10GB-CU3M", None),
            ("1000BaseT SFP", None),
            ("4500X-16 10GE (SFP+)", None),
        ] {
            assert_eq!(kind(name), is, "{name}");
        }
        let at = |value: f64| {
            let (range, needs) = (Range::default(), needs("SFP-10G-LR-S"));
            beyond(What::LightIn, &Measured { value, range, needs })
        };
        assert_eq!(at(-14.4), None);
        assert_eq!(
            at(-18.7).as_deref(),
            Some(
                "its optic gets too little light (-18.7 dBm; 10GBASE-LR needs -14.4 dBm, the optic gives no limit)"
            )
        );
    }

    #[test]
    fn two_kinds_in_one_port_are_none() {
        let all = places(&[(1, "Te1/1/1", true), (2, "Te1/1/2", true)]);
        let text = |rows: &[(u32, &str)]| -> Column {
            let one = |(n, t): &(u32, &str)| (vec![*n], Value::Bytes(t.as_bytes().to_vec()));
            rows.iter().map(one).collect()
        };
        let models = text(&[(10, "SFP-10G-LR-S"), (20, "GLC-SX-MMD"), (21, "GLC-LH-SMD")]);
        let names = text(&[(10, "Te1/1/1"), (20, "Te1/1/2")]);
        let got = kinds_of(&[&models, &names], &BTreeMap::from([(21, 2)]), &all);
        assert_eq!(
            got.into_iter().map(|(p, n)| (p, n.kind)).collect::<Vec<_>>(),
            [(1, "10GBASE-LR")]
        );
    }

    #[test]
    fn optics_that_count_for_themselves_are_not_taken_for_ports() {
        let light = |ports: &[u32]| -> Optics {
            let m = Measured {
                value: -5.0,
                range: Range::default(),
                needs: None,
            };
            ports.iter().map(|p| ((*p, What::LightIn), m)).collect()
        };
        let few = places(&[
            (1, "0/1", false),
            (2, "0/2", true),
            (49, "0/49", true),
            (50, "0/50", false),
        ]);
        assert!(ours(&light(&[49, 50]), &few));
        assert!(!ours(&light(&[1, 2]), &few), "light in a port that is down");
        assert!(!ours(&light(&[51]), &few), "no such port");
        let all = places(&[(1, "0/1", false), (2, "0/2", true)]);
        assert!(ours(&light(&[1, 2]), &all));
    }

    #[test]
    fn poe_ports_by_number() {
        let all = places(&[(1, "1", true), (2, "2", true)]);
        let rows = |r: &[[u32; 2]]| r.iter().map(|r| r.to_vec()).collect::<Vec<_>>();
        assert_eq!(numbered(&rows(&[[1, 1], [1, 2], [1, 3]]), &all).len(), 2);
        assert!(numbered(&rows(&[[1, 1], [2, 1]]), &all).is_empty(), "a stack");
    }

    #[test]
    fn the_worst_lane_counts() {
        let mut all = Optics::new();
        let m = |value: f64| Measured {
            value,
            range: Range::default(),
            needs: None,
        };
        for v in [-3.0, -9.0, -4.0] {
            worst(&mut all, 1, What::LightIn, m(v));
            worst(&mut all, 1, What::Temperature, m(-v));
        }
        assert_eq!(all[&(1, What::LightIn)].value, -9.0);
        assert_eq!(all[&(1, What::Temperature)].value, 9.0);
    }
}
