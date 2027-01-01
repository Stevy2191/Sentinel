//! The file format, version 1.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::str::FromStr;

use regex::{Regex, RegexBuilder};
use sentinel_core::agent::catalog;
use sentinel_state::threshold::{Levels, Measure, Thresholds};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::ProfileError;

/// The version of the format that this Sentinel reads.
pub const FORMAT: u32 = 1;
/// Largest file.
pub const MAX_BYTES: usize = 64 * 1024;
/// Most checks of one profile, with those it builds on.
const MAX_CHECKS: usize = 200;

/// An object identifier. Written `1.3.6.1.2.1.1.1.0`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Oid(pub Vec<u32>);

impl Oid {
    /// Whether `self` is `under` or below it.
    pub fn is_under(&self, under: &Self) -> bool {
        self.0.starts_with(&under.0)
    }

    /// Something that can be asked for by itself: a single value, or the
    /// first row of a table.
    pub fn is_value(&self) -> bool {
        // A column that ends in 1 is the number of the row, which nobody
        // wants to read.
        matches!(self.0.last(), Some(0 | 1))
    }

    /// A single value, not the column of a table: those never end in 0.
    pub fn is_single(&self) -> bool {
        self.0.last() == Some(&0)
    }
}

impl FromStr for Oid {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        let arcs: Option<Vec<u32>> = s
            .trim_start_matches('.')
            .split('.')
            .map(|a| a.parse().ok())
            .collect();
        match arcs {
            Some(a) if (2..=128).contains(&a.len()) && a[0] <= 2 => Ok(Self(a)),
            _ => Err(format!("{s:?} is not an OID such as 1.3.6.1.2.1.1.1.0")),
        }
    }
}

impl fmt::Display for Oid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (n, a) in self.0.iter().enumerate() {
            write!(f, "{}{a}", if n == 0 { "" } else { "." })?;
        }
        Ok(())
    }
}

impl Serialize for Oid {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Oid {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        String::deserialize(d)?.parse().map_err(serde::de::Error::custom)
    }
}

/// Where devices keep passwords. They are never read for a check nor shown.
const SECRET: [&[u32]; 5] = [
    // SNMP's own modules: communities, and what is called by one: the
    // targets of traps, users, and who may see what.
    &[1, 3, 6, 1, 6, 3, 12],
    &[1, 3, 6, 1, 6, 3, 15],
    &[1, 3, 6, 1, 6, 3, 16],
    &[1, 3, 6, 1, 6, 3, 18],
    // ENTITY-MIB: the community of each part of a device.
    &[1, 3, 6, 1, 2, 1, 47, 1, 2, 1, 1, 4],
];

/// Where the software that Broadcom makes for switches (FASTPATH) begins, by
/// who sells it: Broadcom and Ubiquiti, NETGEAR (two), LVL7, Dell, LANCOM.
const FASTPATH: [&[u32]; 6] = [
    &[1, 3, 6, 1, 4, 1, 4413, 1, 1],
    &[1, 3, 6, 1, 4, 1, 4526, 10],
    &[1, 3, 6, 1, 4, 1, 4526, 11],
    &[1, 3, 6, 1, 4, 1, 6132, 1, 1],
    &[1, 3, 6, 1, 4, 1, 674, 10895, 5000, 2, 6132, 1, 1],
    &[1, 3, 6, 1, 4, 1, 2356, 16, 1],
];

/// Where it keeps passwords, below that. Some versions give them to everyone
/// who may read.
const FASTPATH_SECRET: [&[u32]; 7] = [
    // The servers for RADIUS and TACACS+ with their shared secrets.
    &[8],
    &[18],
    // Communities, and those of the receivers of traps.
    &[1, 2, 6, 2],
    &[1, 2, 6, 4],
    // Users: `agentUserPassword`, `agentUserEncryptionPassword` and
    // `agentIASUserPassword`.
    &[1, 2, 1, 3, 2, 1, 3],
    &[1, 2, 1, 3, 2, 1, 8],
    &[1, 2, 1, 7, 2, 1, 3],
];

/// The part of an OID below which passwords may be, if it is in one. What
/// comes after it may be one too: some tables are sorted by them.
pub fn secret(oid: &[u32]) -> Option<&[u32]> {
    let own = SECRET.iter().find(|s| oid.starts_with(s)).map(|s| s.len());
    let long = own.or_else(|| {
        let (root, below) = FASTPATH
            .iter()
            .find_map(|r| Some((r.len(), oid.strip_prefix(*r)?)))?;
        let at = FASTPATH_SECRET.iter().find(|s| below.starts_with(s))?;
        Some(root + at.len())
    })?;
    oid.get(..long)
}

/// When a device has this profile: everything given here must fit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Match {
    /// `sysObjectID` is this or below it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub object_id: Option<Oid>,
    /// `sysDescr` contains this, in any case.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// It has a value here, for what no number and no text gives away, such
    /// as being a UPS.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answers: Option<Oid>,
    /// Not a device: a server whose agent runs on this system.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<AgentOs>,
    /// Not a device: the media server of this name, such as `silo`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media: Option<String>,
    /// Not a device: the hypervisor of this name, such as `proxmox`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub virt: Option<String>,
}

/// The systems that an agent runs on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentOs {
    /// Linux.
    Linux,
    /// Windows.
    Windows,
}

/// Where a fact comes from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// Always this.
    Text(String),
    /// A single value of the device.
    Value(Oid),
    /// The first row of a column, for what a device keeps in a table of one.
    First(Oid),
    /// The first group of a pattern in `sysDescr`.
    Description(String),
    /// The device's own row in ENTITY-MIB: `model`, `serial` or `version`.
    Chassis(ChassisFact),
}

/// What ENTITY-MIB says of a chassis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChassisFact {
    /// `entPhysicalModelName`.
    Model,
    /// `entPhysicalSerialNum`.
    Serial,
    /// `entPhysicalSoftwareRev`.
    Version,
}

/// What a device is. For each, the first source that gives something.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Facts {
    /// Who made it. Without any, the owner of its `sysObjectID`.
    pub vendor: Vec<Source>,
    /// Model.
    pub model: Vec<Source>,
    /// Operating system or firmware, such as `IOS-XE`.
    pub os: Vec<Source>,
    /// Its version.
    pub version: Vec<Source>,
    /// Serial number.
    pub serial: Vec<Source>,
    /// The kind of host: `network`, `ups` or `printer`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<HostKind>,
    /// The Role tag, when the profile leaves no doubt.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
}

/// The kinds of host a profile can say.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HostKind {
    /// A switch, router, firewall, access point, ...
    Network,
    /// A UPS or another power device.
    Ups,
    /// A printer.
    Printer,
}

/// Whether a check is chosen for people who do not choose.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Recommend {
    /// Checked when a device is added.
    Watch,
    /// Kept as a graph, without a check.
    Graph,
    /// In the list, not checked.
    #[default]
    Offer,
}

/// What is read in ways a file cannot describe.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BuiltIn {
    /// "SNMP answers".
    Answers,
    /// It restarted.
    Restart,
    /// Its ports.
    Ports,
    /// Every sensor of ENTITY-SENSOR-MIB: temperature, fans, voltage, optics.
    Sensors,
    /// The same from Cisco's own table, which is laid out alike.
    CiscoSensors,
    /// What a printer complains about: jams, paper, doors.
    PrinterState,
    /// Toner, drum and the like of a printer, each with what is left.
    PrinterSupplies,
    /// The same from Brother's own list, which has the percent.
    BrotherSupplies,
    /// Where the default route goes, on a device that passes traffic on.
    DefaultRoute,
    /// Site-to-site VPN tunnels of a FortiGate, with what goes through.
    FortinetTunnels,
    /// What the IP SLA operations of a Cisco device measure.
    CiscoIpSla,
    /// The QoS classes on the ports of a Cisco device.
    CiscoQos,
}

/// One thing that can be watched.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Check {
    /// The check's name. `{label}` is which one, for a table.
    pub name: String,
    /// The metric its values are stored under.
    #[serde(default)]
    pub metric: String,
    /// Unit: `%`, `C`, `V`, ...
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub unit: String,
    /// Whether it is chosen for people.
    #[serde(default)]
    pub recommend: Recommend,
    /// Read by Sentinel's own code, or ...
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub built_in: Option<BuiltIn>,
    /// ... read over SNMP as described, or ...
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snmp: Option<Read>,
    /// ... reported by the agent, under the name of the metric.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub agent: bool,
    /// ... said by a media server, under the name of the metric.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub media: bool,
    /// ... said by a hypervisor, under the name of the metric.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub virt: bool,
    /// From when on it is a problem.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thresholds: Option<Limits>,
    /// It should be what it usually is, which is what a check of it saw
    /// first: anything else is a WARNING, as traffic is on a backup path.
    /// Without `states` it is a text.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub usual: bool,
    /// What it means when the device does not list it any more: a neighbor
    /// that is lost, not a part that someone took out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lost: Option<State>,
}

/// How a value is read over SNMP. Without a table every OID is a single
/// value (it ends in 0); with one, they are columns of tables with the same
/// index.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Read {
    /// The value.
    pub value: Oid,
    /// The whole: the result is a percentage of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub of: Option<Oid>,
    /// The value is what is left of the whole, or of 100 % when there is no
    /// `of`: the result is the percentage that is used.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub left: bool,
    /// What is free: the result is the percentage that is used.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub free: Option<Oid>,
    /// For a number in a text: the first group of this pattern.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub number: Option<String>,
    /// Multiplied with the value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: Option<f64>,
    /// What each row is called; without it, its number.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<Oid>,
    /// A second column that is put behind the label, "Internet, wan1", for
    /// rows that only both together tell apart.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label_second: Option<Oid>,
    /// What does not belong to a name: a pattern that is cut out of each, for
    /// devices that write the state behind it ("Sensor 1, GREEN").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label_without: Option<String>,
    /// Instead of `label`, for a table without names: which number of the
    /// row's index it is called by, from 1. The number of a VRRP group.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label_index: Option<usize>,
    /// All rows together make one value: their average.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub average: bool,
    /// All rows together make one check: the state of the worst, with the
    /// names of those that are not fine.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub worst: bool,
    /// Only rows where all of these hold.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub only: Vec<Only>,
    /// For a value that is a word in numbers: what each means.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub states: BTreeMap<String, State>,
    /// What people call each of them.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub words: BTreeMap<String, String>,
}

/// A condition on a row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Only {
    /// The column; or a single value, which then goes for the whole table.
    pub oid: Oid,
    /// One of these, as text.
    #[serde(default)]
    pub is: Vec<String>,
    /// None of these.
    #[serde(default)]
    pub is_not: Vec<String>,
    /// Or instead: the column has at least this many rows, of any table.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rows: Option<usize>,
}

/// What a word means.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// Fine.
    Ok,
    /// WARNING.
    Warning,
    /// CRITICAL.
    Critical,
    /// The device does not know.
    Unknown,
    /// There is nothing there, such as an empty slot: not offered.
    Skip,
}

/// From when on a value is a problem.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Limits {
    /// Too high, from this value on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub high: Option<Pair>,
    /// Too low, from this value down.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub low: Option<Pair>,
    /// Only after this long.
    pub for_minutes: u32,
    /// Of a share that fills up: so few days until it is full, at the pace
    /// of the last days. Left out, it is as the profile says; `{}` is never.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub full_in_days: Option<Pair>,
    /// It is far from what it was.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub change: Option<Change>,
}

/// A value that moved far.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Change {
    /// WARNING when it fell by this share.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drop_percent: Option<f64>,
    /// WARNING when it went up by this share.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rise_percent: Option<f64>,
    /// Compared with what.
    pub since: Since,
}

/// What a value is compared with.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Since {
    /// How it is at this hour of this weekday, in the last four weeks.
    #[default]
    Usual,
    /// The hour before.
    Before,
}

/// Two levels.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Pair {
    /// WARNING.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub warning: Option<f64>,
    /// CRITICAL.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub critical: Option<f64>,
    /// Once it is a problem, until it is back at this.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ok: Option<f64>,
}

impl Pair {
    /// Without a level.
    pub fn is_empty(&self) -> bool {
        self.warning.is_none() && self.critical.is_none()
    }
}

impl Limits {
    /// These levels, with what they leave to the device's profile.
    #[must_use]
    pub fn over(self, profile: Option<Self>) -> Self {
        let never = self.high.is_none() && self.low.is_none() && self.change.is_none();
        Self {
            full_in_days: self
                .full_in_days
                .or_else(|| profile.filter(|_| !never).and_then(|p| p.full_in_days)),
            ..self
        }
    }

    /// The same for the state engine.
    pub fn thresholds(&self, unit: &str) -> Thresholds {
        let side = |p: Option<Pair>| {
            p.map(|p| Levels {
                warn: p.warning,
                crit: p.critical,
                // With a warning level, it falls back to that first.
                recover_warn: p.ok.filter(|_| p.warning.is_some()),
                recover_crit: p.ok.filter(|_| p.warning.is_none()),
            })
        };
        Thresholds {
            measure: Measure::Absolute,
            upper: side(self.high),
            lower: side(self.low),
            for_seconds: self.for_minutes.saturating_mul(60),
            unit: if unit.is_empty() {
                String::new()
            } else {
                format!(" {unit}")
            },
            label: String::new(),
        }
    }

    /// What is wrong with them, if anything.
    pub fn wrong(&self) -> Option<&'static str> {
        let all = |p: Option<Pair>| p.map(|p| (p.warning, p.critical));
        for (levels, high) in [(all(self.high), true), (all(self.low), false)] {
            let Some((w, c)) = levels else { continue };
            if w.is_none() && c.is_none() {
                return Some("needs warning or critical");
            }
            if [w, c].into_iter().flatten().any(|v| !v.is_finite()) {
                return Some("needs numbers");
            }
            if let (Some(w), Some(c)) = (w, c)
                && (if high { w > c } else { w < c })
            {
                return Some("warning comes before critical");
            }
        }
        for (p, high) in [(self.high, true), (self.low, false)] {
            let Some(p) = p else { continue };
            let nearest = [p.warning, p.critical].into_iter().flatten();
            let wrong = p.ok.is_some_and(|ok| {
                !ok.is_finite() || nearest.into_iter().any(|l| if high { ok >= l } else { ok <= l })
            });
            if wrong {
                return Some("ok comes before the levels");
            }
        }
        if let Some(p) = self.full_in_days {
            let days = [p.warning, p.critical];
            if p.ok.is_some() || days.into_iter().flatten().any(|d| !(d > 0.0 && d <= 365.0)) {
                return Some("full_in_days is up to 365 days");
            }
            if matches!(days, [Some(w), Some(c)] if w < c) {
                return Some("warning comes before critical");
            }
        }
        if let Some(c) = self.change {
            let fine = |p: Option<f64>, most: f64| p.is_none_or(|p| (5.0..=most).contains(&p));
            if c.drop_percent.is_none() && c.rise_percent.is_none() {
                return Some("change needs drop_percent or rise_percent");
            }
            if !fine(c.drop_percent, 100.0) || !fine(c.rise_percent, 10_000.0) {
                return Some("change is from 5 percent; a drop is 100 at most");
            }
        }
        (self.for_minutes > 24 * 60).then_some("for_minutes is a day at most")
    }
}

/// A profile, with everything it takes over from the one it builds on.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    /// The version of the format: 1.
    pub format: u32,
    /// Its id: lower-case letters, digits and `-`. Never changes.
    pub id: String,
    /// Its name for people.
    pub name: String,
    /// What it is for, and what was tested.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub about: String,
    /// The profile it builds on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extends: Option<String>,
    /// Devices that get it: any of these.
    #[serde(default, rename = "match")]
    pub matches: Vec<Match>,
    /// What the device is.
    #[serde(default)]
    pub facts: Facts,
    /// What can be watched, by an id that never changes.
    #[serde(default)]
    pub checks: BTreeMap<String, Check>,
}

/// Lower-case words with `-` or `_` between them.
fn is_id(s: &str, dash: char, max: usize) -> bool {
    (1..=max).contains(&s.len())
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == dash)
        && !s.starts_with(dash)
        && !s.ends_with(dash)
}

/// A pattern of a profile. It runs on text from devices; its size and the
/// time it takes are bounded.
pub fn pattern(p: &str) -> Result<Regex, String> {
    let r = cut(p)?;
    if r.captures_len() < 2 {
        return Err("needs a group in ( ) around the part to take".to_owned());
    }
    Ok(r)
}

/// A pattern for what is cut out of a text, with the same bounds.
pub fn cut(p: &str) -> Result<Regex, String> {
    let r = RegexBuilder::new(p).size_limit(1 << 20).build();
    r.map_err(|e| e.to_string())
}

fn plain(s: &str, max: usize) -> bool {
    !s.trim().is_empty() && s.len() <= max && !s.chars().any(char::is_control)
}

impl Profile {
    /// Everything that the types do not say already.
    pub(crate) fn check(&self) -> Result<(), ProfileError> {
        let err = |what: String| Err(ProfileError::new(&self.id, what));
        if self.format != FORMAT {
            return err(format!(
                "format {} is not known; this Sentinel reads format {FORMAT}",
                self.format
            ));
        }
        if !is_id(&self.id, '-', 64) {
            return err("id: use lower-case letters, digits and -".to_owned());
        }
        if !plain(&self.name, 100) {
            return err("name: 1 to 100 characters on one line".to_owned());
        }
        if self.about.len() > 2000 {
            return err("about: 2,000 characters at most".to_owned());
        }
        for (n, m) in self.matches.iter().enumerate() {
            let device = m.object_id.is_some() || m.description.is_some() || m.answers.is_some();
            let ways = [device, m.agent.is_some(), m.media.is_some(), m.virt.is_some()];
            if ways.into_iter().filter(|w| *w).count() != 1 {
                return err(format!(
                    "match {}: give object_id, description or answers for a device, agent for a server, media for a media server, or virt for a hypervisor",
                    n + 1
                ));
            }
            if let Some(o) = m.answers.as_ref().filter(|o| !o.is_value()) {
                return err(format!(
                    "match {}: {o} is not a single value (they end in .0, or in .1 for the first row of a table)",
                    n + 1
                ));
            }
            if m.description.as_deref().is_some_and(|d| !plain(d, 200)) {
                return err(format!("match {}: description: 1 to 200 characters", n + 1));
            }
        }
        self.check_facts().or_else(err)?;
        if self.checks.len() > MAX_CHECKS {
            return err(format!("{MAX_CHECKS} checks at most"));
        }
        let mut names = BTreeSet::new();
        for (id, c) in &self.checks {
            if let Err(what) = c.check(id) {
                return err(format!("check {id}: {what}"));
            }
            if !names.insert(c.name.to_lowercase()) {
                return err(format!("check {id}: another check is called {:?} too", c.name));
            }
        }
        Ok(())
    }

    fn check_facts(&self) -> Result<(), String> {
        let f = &self.facts;
        for (name, sources) in [
            ("vendor", &f.vendor),
            ("model", &f.model),
            ("os", &f.os),
            ("version", &f.version),
            ("serial", &f.serial),
        ] {
            for s in sources {
                if let Source::Value(o) | Source::First(o) = s
                    && secret(&o.0).is_some()
                {
                    return Err(format!("facts: {name}: {o}: devices keep passwords there"));
                }
                match s {
                    Source::Text(t) if !plain(t, 100) => {
                        return Err(format!("facts: {name}: 1 to 100 characters"));
                    }
                    Source::Value(o) if !o.is_value() => {
                        return Err(format!(
                            "facts: {name}: {o} is not a single value (they end in .0, or in .1 for the first row of a table)"
                        ));
                    }
                    Source::First(o) if o.is_single() => {
                        return Err(format!(
                            "facts: {name}: {o} is not a column (those do not end in .0)"
                        ));
                    }
                    Source::Description(p) => {
                        pattern(p).map_err(|e| format!("facts: {name}: {e}"))?;
                    }
                    _ => {}
                }
            }
        }
        match &f.role {
            Some(r) if !plain(r, 64) => Err("facts: role: 1 to 64 characters".to_owned()),
            _ => Ok(()),
        }
    }
}

impl Check {
    fn check(&self, id: &str) -> Result<(), String> {
        if !is_id(id, '_', 40) {
            return Err("its id: use lower-case letters, digits and _".to_owned());
        }
        if !plain(&self.name, 80) || self.name.starts_with('@') {
            return Err("name: 1 to 80 characters on one line, not starting with @".to_owned());
        }
        if self.unit.len() > 20 {
            return Err("unit: 20 characters at most".to_owned());
        }
        if let Some(what) = self.thresholds.as_ref().and_then(Limits::wrong) {
            return Err(format!("thresholds: {what}"));
        }
        if matches!(self.lost, Some(State::Ok | State::Skip | State::Unknown)) {
            return Err("lost: warning or critical".to_owned());
        }
        if self.usual && (self.thresholds.is_some() || !self.unit.is_empty()) {
            return Err("usual is for a word or a text, without a unit and thresholds".to_owned());
        }
        if self.agent {
            if self.built_in.is_some() || self.snmp.is_some() {
                return Err("give one of built_in, snmp, agent, media and virt".to_owned());
            }
            return self.check_agent();
        }
        if self.media {
            if self.built_in.is_some() || self.snmp.is_some() {
                return Err("give one of built_in, snmp, agent, media and virt".to_owned());
            }
            // The machine it runs on has a CPU and disks too.
            if !self.metric.starts_with("media_") || !is_id(&self.metric, '_', 60) {
                return Err("metric: those of a media server begin with media_".to_owned());
            }
            return Ok(());
        }
        if self.virt {
            if self.built_in.is_some() || self.snmp.is_some() {
                return Err("give one of built_in, snmp, agent, media and virt".to_owned());
            }
            // A node has a CPU and disks of its own, and so has a machine.
            if !self.metric.starts_with("virt_") || !is_id(&self.metric, '_', 60) {
                return Err("metric: those of a hypervisor begin with virt_".to_owned());
            }
            return Ok(());
        }
        let read = match (&self.built_in, &self.snmp) {
            (
                Some(
                    BuiltIn::DefaultRoute
                    | BuiltIn::FortinetTunnels
                    | BuiltIn::CiscoIpSla
                    | BuiltIn::CiscoQos,
                ),
                None,
            ) if !is_id(&self.metric, '_', 60) => {
                return Err("metric: use lower-case letters, digits and _".to_owned());
            }
            (Some(_), None) => return Ok(()),
            (None, Some(r)) => r,
            _ => return Err("give one of built_in, snmp, agent, media and virt".to_owned()),
        };
        if !is_id(&self.metric, '_', 60) {
            return Err("metric: use lower-case letters, digits and _".to_owned());
        }
        read.check(self)
    }

    /// What an agent reports has its name and unit already.
    fn check_agent(&self) -> Result<(), String> {
        let Some(m) = catalog::kept(&self.metric) else {
            return Err(format!("metric: the agent has no {:?}", self.metric));
        };
        if m.unit != self.unit {
            return Err(format!("unit: {} is in {:?}", self.metric, m.unit));
        }
        if m.many != self.name.contains("{label}") {
            return Err(if m.many {
                "name: needs {label} in it, to tell several apart"
            } else {
                "name: there is only one, so no {label}"
            }
            .to_owned());
        }
        Ok(())
    }
}

impl Read {
    /// Whether there is one value for each row of a table.
    pub fn is_table(&self) -> bool {
        !self.value.is_single()
    }

    /// Everything that has to be asked for.
    pub fn oids(&self) -> impl Iterator<Item = &Oid> {
        std::iter::once(&self.value)
            .chain(&self.of)
            .chain(&self.free)
            .chain(&self.label)
            .chain(&self.label_second)
            .chain(self.only.iter().map(|o| &o.oid))
    }

    fn check(&self, c: &Check) -> Result<(), String> {
        let table = self.is_table();
        let single_too = |o: &Oid| self.only.iter().any(|c| c.oid == *o);
        for o in self.oids() {
            if secret(&o.0).is_some() {
                return Err(format!("{o}: devices keep passwords there"));
            }
            if o.is_single() == table && !single_too(o) {
                return Err(format!(
                    "{o}: take only single values (they end in .0) or only columns"
                ));
            }
        }
        if self.average && (!table || self.label.is_some() || !self.states.is_empty()) {
            return Err("average is for the numbers of a table, without a label".to_owned());
        }
        if self.worst && (!table || self.average || self.states.is_empty()) {
            return Err("worst is for the states of a table".to_owned());
        }
        let many = table && !self.average && !self.worst;
        if many != c.name.contains("{label}") {
            return Err(if many {
                "name: a table needs {label} in it, to tell its rows apart"
            } else {
                "name: {label} is for a table with a check for each row"
            }
            .to_owned());
        }
        if !table && (self.label.is_some() || self.label_index.is_some()) {
            return Err("label and label_index are for tables".to_owned());
        }
        if self
            .label_index
            .is_some_and(|n| self.label.is_some() || self.average || !(1..=128).contains(&n))
        {
            return Err("label_index: from 1, instead of a label".to_owned());
        }
        if !table && self.only.iter().any(|o| !o.oid.is_single()) {
            return Err("only: a single value has no rows".to_owned());
        }
        if c.usual
            && (self.of.is_some()
                || self.free.is_some()
                || self.left
                || self.scale.is_some()
                || self.number.is_some()
                || self.average
                || self.worst)
        {
            return Err("usual is for a word or a text".to_owned());
        }
        if self.of.is_some() && self.free.is_some() {
            return Err("give of or free, not both".to_owned());
        }
        if self.scale.is_some_and(|s| !s.is_finite() || s == 0.0) {
            return Err("scale: a number other than 0".to_owned());
        }
        if self.left && self.free.is_some() {
            return Err("give left or free, not both".to_owned());
        }
        if self.label_second.is_some() && self.label.is_none() {
            return Err("label_second needs a label".to_owned());
        }
        if let Some(p) = &self.label_without {
            if self.label.is_none() {
                return Err("label_without needs a label".to_owned());
            }
            cut(p).map_err(|e| format!("label_without: {e}"))?;
        }
        if let Some(p) = &self.number {
            pattern(p).map_err(|e| format!("number: {e}"))?;
            if !self.states.is_empty() {
                return Err("give number or states, not both".to_owned());
            }
        }
        for o in &self.only {
            let given = [!o.is.is_empty(), !o.is_not.is_empty(), o.rows.is_some()];
            if given.iter().filter(|g| **g).count() != 1 || (o.rows.is_some() && o.oid.is_single()) {
                return Err(format!("only {}: give one of is, is_not and rows", o.oid));
            }
        }
        if !self.states.is_empty() && (c.thresholds.is_some() || self.of.is_some() || self.free.is_some()) {
            return Err("states already say when it is a problem".to_owned());
        }
        if let Some(w) = self.words.keys().find(|w| !self.states.contains_key(*w)) {
            return Err(format!("words: {w} is not one of its states"));
        }
        Ok(())
    }
}
