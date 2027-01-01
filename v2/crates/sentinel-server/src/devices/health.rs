//! How a device is: processor, memory, storage, temperatures, fans, parts.
//! What is read is said by its profile ([`sentinel_profiles`]); sensors of
//! ENTITY-SENSOR-MIB are read as they are. What does not change, such as names,
//! is read now and then, the values at every poll.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::time::{Duration, Instant};

use sentinel_profiles::format::{BuiltIn, Check, Limits, Only, Read, Recommend, State, cut, pattern};
use sentinel_profiles::{Oid as ProfileOid, Profile};
use sentinel_snmp::{Device, Oid, SnmpError, Value};
use sentinel_state::threshold::{self, Memory};
use sentinel_state::{ServiceState, Timestamp};

use super::ip_sla::IpSla;
use super::look::clean;
use super::printer;
use super::qos::Qos;
use super::roles::{FORWARDS, way_out};
use super::trend::{self, Past};
use super::tunnels::Tunnels;
use super::values::Reading;

/// Names, and which rows count, are read again this often. A table that was
/// empty is looked for again this often too.
const NAMES_EVERY: Duration = Duration::from_secs(1800);
/// Rows of one table that are kept.
const MAX_ROWS: usize = 500;

/// `entPhySensorTable`: type, scale, precision, value, status.
const SENSORS: [u32; 10] = [1, 3, 6, 1, 2, 1, 99, 1, 1, 1];
/// `entSensorValueEntry` of Cisco: the same columns, kinds and states.
const CISCO_SENSORS: [u32; 13] = [1, 3, 6, 1, 4, 1, 9, 9, 91, 1, 1, 1, 1];
/// `entPhysicalTable`, where they have their names: description, name.
const ENTITY: [u32; 11] = [1, 3, 6, 1, 2, 1, 47, 1, 1, 1, 1];

/// One value of a device's health.
#[derive(Debug, Clone, PartialEq)]
pub struct Sample {
    /// The check of the profile it is for, such as `processor`.
    pub check: String,
    /// What that check is called.
    pub name: String,
    /// Metric.
    pub metric: String,
    /// Which one; `""` when there is one.
    pub instance: String,
    /// Unit.
    pub unit: String,
    /// The number, or ...
    pub value: Option<f64>,
    /// ... the word, and what it means.
    pub word: Option<(State, String)>,
    /// Whether it is chosen for people.
    pub recommend: Recommend,
    /// From when on it is a problem.
    pub limits: Option<Limits>,
    /// Kept as a graph without anyone asking.
    pub graph: bool,
    /// Its word should be what it usually is.
    pub usual: bool,
}

/// Metrics that tell which way traffic goes. Others can have something usual
/// too, such as a check that someone made out of a MIB.
const PATHS: [&str; 5] = [
    "default_route",
    "ha_unit",
    "hsrp_state",
    "vrrp3_state",
    "vrrp_state",
];

/// Whether all that is usual is there: "wan1, wan2" is both of them.
fn as_usual(now: &str, usual: &str) -> bool {
    let now: BTreeSet<&str> = now.split(", ").collect();
    usual.split(", ").all(|u| now.contains(u))
}

/// Default routes as [`way_out`] tells them now. Until it left out what is no
/// next hop, a route such as "wan via 0.0.0.1" was kept as the usual one.
fn without_numbers(usual: &str) -> String {
    let next = |to: &str| to.parse::<std::net::Ipv4Addr>().is_ok_and(|a| a.octets()[0] == 0);
    let route = |r| match str::rsplit_once(r, " via ") {
        Some((port, to)) if next(to) => port,
        _ => r,
    };
    usual.split(", ").map(route).collect::<Vec<_>>().join(", ")
}

impl Sample {
    /// The settings of a check for it.
    pub fn params(&self) -> serde_json::Value {
        super::health_params(&self.metric, &self.instance)
    }

    /// The levels that count: a check's own, or those of the profile.
    pub fn levels(&self, own: Option<Limits>) -> Limits {
        own.map_or_else(|| self.limits.unwrap_or_default(), |l| l.over(self.limits))
    }

    /// What it means for a check. `limits` are its own levels, instead of
    /// those of the profile; `mem` is what they remember.
    pub fn judge(
        &self,
        at: i64,
        limits: Option<Limits>,
        usual: Option<&str>,
        mem: &mut Memory,
        past: Option<&mut Past>,
    ) -> (ServiceState, String) {
        let say = |text: String| {
            if self.instance.is_empty() {
                text
            } else {
                format!("{}: {text}", self.instance)
            }
        };
        if let Some((state, word)) = &self.word {
            let usual = usual.map(|u| match self.metric.as_str() {
                "default_route" => without_numbers(u),
                _ => u.to_owned(),
            });
            if let Some(usual) = usual.filter(|u| self.usual && *state == State::Ok && !as_usual(word, u)) {
                let path = if PATHS.contains(&self.metric.as_str()) {
                    " Traffic is on a backup path."
                } else {
                    ""
                };
                return (
                    ServiceState::Warning,
                    say(format!("{word}, usually {usual}.{path}")),
                );
            }
            let state = match state {
                State::Ok => ServiceState::Ok,
                State::Warning => ServiceState::Warning,
                State::Critical => ServiceState::Critical,
                State::Unknown | State::Skip => ServiceState::Unknown,
            };
            return (state, say(format!("{word}.")));
        }
        let Some(value) = self.value else {
            return (ServiceState::Unknown, say("The device gave no value.".to_owned()));
        };
        let levels = self.levels(limits);
        let limits = levels.thresholds(&self.unit);
        let sample = threshold::Sample {
            at: Timestamp(at),
            value,
            total: None,
        };
        let more = past.and_then(|p| p.judge(&levels, &self.unit, value, at));
        let (state, text) = trend::with(limits.evaluate(sample, mem), more);
        (state, say(format!("{text}.")))
    }

    /// As it is kept.
    pub fn reading(&self, watched: bool) -> Option<Reading> {
        if let Some((_, word)) = &self.word {
            return Some(Reading::text(&self.metric, &self.instance, word).named(&self.instance));
        }
        let mut r = Reading::gauge(&self.metric, &self.instance, &self.unit, self.value?);
        r.graph = self.graph || watched;
        Some(r.named(&self.instance))
    }
}

/// What a check says, with what helps to judge it: how long a UPS that runs
/// on battery will last.
pub fn more(s: &Sample, output: String, all: &[Sample]) -> String {
    let bad = s.word.as_ref().is_some_and(|(state, _)| *state != State::Ok);
    if s.metric != "power_source" || !bad {
        return output;
    }
    let of = |metric: &str| all.iter().find(|x| x.metric == metric).and_then(|x| x.value);
    let charge = of("battery_charge").map(|v| format!(", {} % charged", threshold::number(v)));
    let left = of("battery_minutes").map(|v| format!(", {} min left", threshold::number(v)));
    let said = output.strip_suffix('.').unwrap_or(&output);
    format!(
        "{said}{}{}.",
        charge.unwrap_or_default(),
        left.unwrap_or_default()
    )
}

pub(super) type Index = Vec<u32>;
pub(super) type Column = BTreeMap<Index, Value>;

/// What rarely changes about a table.
#[derive(Debug, Clone, Default)]
struct Names {
    when: Option<Instant>,
    /// The rows there were then.
    rows: BTreeSet<Index>,
    /// What each row that counts is called; `None` for one without a name.
    label: BTreeMap<Index, Option<String>>,
}

impl Names {
    fn due(&self, now: Instant) -> bool {
        self.when.is_none_or(|w| now - w >= NAMES_EVERY)
    }
}

/// A sensor, without its value.
#[derive(Debug, Clone, PartialEq)]
struct Sensor {
    kind: &'static Kind,
    label: String,
    /// What the number is multiplied with.
    factor: f64,
}

/// The sensors of a device.
#[derive(Debug, Default)]
struct Sensors {
    when: Option<Instant>,
    /// The rows there were then, also of kinds that are not known.
    rows: BTreeSet<Index>,
    known: BTreeMap<u32, Sensor>,
}

/// A kind of sensor.
#[derive(Debug, PartialEq)]
struct Kind {
    code: i64,
    metric: &'static str,
    unit: &'static str,
    word: &'static str,
    graph: bool,
}

const fn kind(code: i64, metric: &'static str, unit: &'static str, word: &'static str, graph: bool) -> Kind {
    Kind {
        code,
        metric,
        unit,
        word,
        graph,
    }
}

/// `EntitySensorDataType`. A chassis with optics has hundreds of voltages
/// and currents: those are in All data only.
static KINDS: [Kind; 10] = [
    kind(3, "voltage", "V", "Voltage", false),
    kind(4, "voltage", "V", "Voltage", false),
    kind(5, "current", "A", "Current", false),
    kind(6, "power", "W", "Power", true),
    kind(7, "frequency", "Hz", "Frequency", false),
    kind(8, "temperature", "C", "Temperature", true),
    kind(9, "humidity", "%", "Humidity", true),
    kind(10, "fan_speed", "rpm", "Fan", true),
    kind(11, "airflow", "m³/min", "Airflow", true),
    kind(14, "optical_power", "dBm", "Light", false),
];

/// The health of a device between polls.
#[derive(Debug, Default)]
pub struct Health {
    names: HashMap<String, Names>,
    sensors: Sensors,
    tunnels: Tunnels,
    ip_sla: IpSla,
    qos: Qos,
    /// What else was read, to show it: nothing to watch.
    pub notes: Vec<Reading>,
    /// It gave single values before.
    single: bool,
    /// It refused something that it gave before: what is missing now is not
    /// gone.
    refused: Option<SnmpError>,
}

fn oid(o: &ProfileOid) -> Oid {
    Oid::from_slice(&o.0)
}

/// Many devices refuse what they do not know, and that is an answer.
/// Silence is not.
pub(super) fn none_if_refused<T: Default>(got: Result<T, SnmpError>) -> Result<T, SnmpError> {
    match got {
        Err(e) if e.answered() => Ok(T::default()),
        other => other,
    }
}

pub(super) async fn column(device: &mut Device, below: &ProfileOid) -> Result<Column, SnmpError> {
    none_if_refused(asked(device, below).await?)
}

/// The same, with why when the device refused.
async fn asked(device: &mut Device, below: &ProfileOid) -> Result<Result<Column, SnmpError>, SnmpError> {
    let below = oid(below);
    match device.walk(&below).await {
        Err(e) if e.answered() => Ok(Err(e)),
        Err(e) => Err(e),
        Ok(walk) => Ok(Ok(walk
            .values
            .into_iter()
            .take(MAX_ROWS)
            .filter_map(|(o, v)| Some((o.strip_prefix(&below)?.arcs().to_vec(), v)))
            .collect())),
    }
}

/// A number, also when the device writes it as text.
fn number(v: &Value) -> Option<f64> {
    let n = v.number().or_else(|| v.text()?.trim().parse().ok())?;
    n.is_finite().then_some(n)
}

/// As a condition of a profile is written.
fn as_text(v: &Value) -> String {
    match v {
        Value::Oid(o) => o.to_string(),
        Value::Ip(a) => a.to_string(),
        v => v
            .int()
            .map(|n| n.to_string())
            .or_else(|| v.text())
            .unwrap_or_default(),
    }
}

/// Whether a condition holds for what was read.
fn fits(only: &Only, v: Option<&Value>) -> bool {
    let text = v.map(as_text).unwrap_or_default();
    (only.is.is_empty() || only.is.contains(&text)) && !only.is_not.contains(&text)
}

/// The number that is meant, from what was read.
fn worked_out(read: &Read, value: f64, of: Option<f64>, free: Option<f64>) -> Option<f64> {
    let v = if read.of.is_some() {
        let part = value / of.filter(|w| *w > 0.0)? * 100.0;
        if read.left { 100.0 - part } else { part }
    } else if read.free.is_some() {
        let whole = value + free?;
        (whole > 0.0).then_some(value / whole * 100.0)?
    } else {
        let v = value * read.scale.unwrap_or(1.0);
        if read.left { 100.0 - v } else { v }
    };
    // Tidy, so that a value that stands still is seen to.
    let v = (v * 1000.0).round() / 1000.0;
    v.is_finite().then_some(v)
}

/// Gives every row a name of its own: its label, with a number behind it
/// when labels repeat, or its place in the table. The row's number in the
/// device is not used, as a restart can change it.
pub(super) fn instances(rows: &BTreeMap<Index, Option<String>>) -> BTreeMap<Index, String> {
    // Without regard to case, as the names of checks are.
    let mut seen: HashMap<String, usize> = HashMap::new();
    let mut taken: BTreeSet<String> = BTreeSet::new();
    let mut out = BTreeMap::new();
    for (place, (index, label)) in rows.iter().enumerate() {
        let mut name = match label.as_deref() {
            Some(l) => {
                let n = seen.entry(l.to_lowercase()).or_default();
                *n += 1;
                if *n == 1 {
                    l.to_owned()
                } else {
                    format!("{l} ({n})")
                }
            }
            None => (place + 1).to_string(),
        };
        while !taken.insert(name.to_lowercase()) {
            name.push('\'');
        }
        out.insert(index.clone(), name);
    }
    out
}

pub(crate) fn sample(id: &str, c: &Check, instance: &str) -> Sample {
    Sample {
        check: id.to_owned(),
        name: if instance.is_empty() {
            c.name.replace(" {label}", "")
        } else {
            c.name.replace("{label}", instance)
        },
        metric: c.metric.clone(),
        instance: instance.to_owned(),
        unit: c.unit.clone(),
        value: None,
        word: None,
        recommend: c.recommend,
        limits: c.thresholds,
        graph: true,
        usual: c.usual,
    }
}

/// Fills in the value. `None` when there is nothing to say, as for an empty
/// slot.
fn filled(
    mut s: Sample,
    read: &Read,
    raw: &Value,
    of: Option<&Value>,
    free: Option<&Value>,
) -> Option<Sample> {
    if s.usual && read.states.is_empty() {
        let text = match raw {
            Value::Ip(a) => Some(a.to_string()),
            v => clean(&as_text(v)),
        };
        s.word = Some((State::Ok, text?));
        return Some(s);
    }
    if read.states.is_empty() {
        let value = match read.number.as_deref().map(pattern) {
            Some(p) => {
                let text = raw.text()?;
                let found = p.ok()?.captures(&text)?.get(1)?.as_str().parse().ok()?;
                Some(found).filter(|n: &f64| n.is_finite())
            }
            None => number(raw),
        };
        s.value = worked_out(read, value?, of.and_then(number), free.and_then(number));
        return s.value.is_some().then_some(s);
    }
    let code = as_text(raw);
    let state = read.states.get(&code).copied().unwrap_or(State::Unknown);
    if state == State::Skip {
        return None;
    }
    let word = read.words.get(&code).cloned();
    let word = word.unwrap_or_else(|| match state {
        State::Ok => "OK".to_owned(),
        _ => format!("state {}", clean(&code).unwrap_or_default()),
    });
    s.word = Some((state, word));
    Some(s)
}

/// How many rows are named when they are not fine.
const NAMED: usize = 5;

/// All rows as one: the worst state, and which rows are not fine.
fn worst(mut to: Sample, all: impl Iterator<Item = Sample>) -> Option<Sample> {
    let how_bad = |s: State| match s {
        State::Ok | State::Skip => 0,
        State::Unknown => 1,
        State::Warning => 2,
        State::Critical => 3,
    };
    let mut rows: Vec<(String, State, String)> = all
        .filter_map(|s| s.word.map(|(state, word)| (s.instance, state, word)))
        .collect();
    let (_, state, word) = rows.iter().max_by_key(|r| how_bad(r.1))?.clone();
    rows.retain(|r| how_bad(r.1) > 0);
    // The worst first; the others stay in the order of the device.
    rows.sort_by_key(|r| std::cmp::Reverse(how_bad(r.1)));
    let mut said: Vec<String> = rows
        .iter()
        .take(NAMED)
        .map(|(name, _, word)| format!("{name}: {word}"))
        .collect();
    if rows.len() > NAMED {
        said.push(format!("and {} more", rows.len() - NAMED));
    }
    let said = if said.is_empty() { word } else { said.join(", ") };
    to.word = Some((state, said));
    Some(to)
}

impl Health {
    /// Reads everything the profile says. When the device goes quiet in the
    /// middle, what was read until then comes with the error.
    pub async fn read(
        &mut self,
        device: &mut Device,
        profile: &Profile,
    ) -> (Vec<Sample>, Result<(), SnmpError>) {
        let mut out = Vec::new();
        self.refused = None;
        self.notes.clear();
        let done = self.read_into(device, profile, &mut out).await;
        (out, done.and(self.refused.take().map_or(Ok(()), Err)))
    }

    async fn read_into(
        &mut self,
        device: &mut Device,
        profile: &Profile,
        out: &mut Vec<Sample>,
    ) -> Result<(), SnmpError> {
        let reads = || {
            profile
                .checks
                .iter()
                .filter_map(|(id, c)| Some((id, c, c.snmp.as_ref()?)))
        };
        // Where traffic goes only matters on a device that passes it on.
        let route = |c: &&Check| c.built_in == Some(BuiltIn::DefaultRoute);
        let route = profile.checks.iter().find(|(_, c)| route(c));
        let forwards = Oid::from_slice(&FORWARDS);
        let mut routes = false;
        // Single values of all checks in one go.
        let single: Vec<Oid> = reads()
            .filter(|(.., r)| !r.is_table())
            .flat_map(|(.., r)| r.oids().map(oid))
            .chain(route.map(|_| forwards.clone()))
            .collect();
        if !single.is_empty() {
            let got = match device.get(&single).await {
                Err(e) if e.answered() => {
                    if self.single {
                        self.refused = Some(e);
                    }
                    BTreeMap::new()
                }
                got => got?,
            };
            routes = got.get(&forwards).and_then(Value::int) == Some(1);
            self.single |= !got.is_empty();
            let of = |o: &Option<ProfileOid>| o.as_ref().and_then(|o| got.get(&oid(o)));
            for (id, c, r) in reads().filter(|(.., r)| !r.is_table()) {
                if !r.only.iter().all(|o| fits(o, got.get(&oid(&o.oid)))) {
                    continue;
                }
                if let Some(raw) = got.get(&oid(&r.value)) {
                    out.extend(filled(sample(id, c, ""), r, raw, of(&r.of), of(&r.free)));
                }
            }
        }
        for (id, c, r) in reads().filter(|(.., r)| r.is_table()) {
            self.table(device, id, c, r, out).await?;
        }
        if let Some((id, c)) = route.filter(|_| routes)
            && let Some(way) = none_if_refused(way_out(device).await)?
        {
            let mut s = sample(id, c, "");
            s.word = Some((State::Ok, way));
            out.push(s);
        }
        let sensors = profile.checks.iter().find_map(|(id, c)| match c.built_in? {
            BuiltIn::Sensors => Some((id, c, &SENSORS[..])),
            BuiltIn::CiscoSensors => Some((id, c, &CISCO_SENSORS[..])),
            _ => None,
        });
        if let Some((id, c, table)) = sensors {
            self.sensors(device, id, c, table, out).await?;
        }
        printer::read(device, profile, out).await?;
        self.tunnels.read(device, profile, out, &mut self.notes).await?;
        self.ip_sla.read(device, profile, out, &mut self.notes).await?;
        self.qos.read(device, profile, out, &mut self.notes).await
    }

    async fn table(
        &mut self,
        device: &mut Device,
        id: &str,
        c: &Check,
        r: &Read,
        out: &mut Vec<Sample>,
    ) -> Result<(), SnmpError> {
        let now = Instant::now();
        let names = self.names.entry(id.to_owned()).or_default();
        // Not on this device, as far as we know.
        if names.rows.is_empty() && !names.due(now) {
            return Ok(());
        }
        let values = match asked(device, &r.value).await? {
            Err(e) if !names.rows.is_empty() => {
                self.refused = Some(e);
                return Ok(());
            }
            got => got.unwrap_or_default(),
        };
        if names.due(now) || !values.keys().eq(names.rows.iter()) {
            let mut fresh = Names {
                rows: values.keys().cloned().collect(),
                ..Names::default()
            };
            let mut counts: BTreeSet<Index> = fresh.rows.clone();
            for only in &r.only {
                if counts.is_empty() {
                    break;
                }
                if only.oid.is_single() {
                    let one = oid(&only.oid);
                    let is = none_if_refused(device.get(std::slice::from_ref(&one)).await)?;
                    if !fits(only, is.get(&one)) {
                        counts.clear();
                    }
                    continue;
                }
                let is = column(device, &only.oid).await?;
                if let Some(rows) = only.rows {
                    if is.len() < rows {
                        counts.clear();
                    }
                    continue;
                }
                counts.retain(|n| fits(only, is.get(n)));
            }
            let labels = match &r.label {
                Some(l) if !counts.is_empty() => column(device, l).await?,
                _ => Column::new(),
            };
            let second = match &r.label_second {
                Some(l) if !counts.is_empty() => column(device, l).await?,
                _ => Column::new(),
            };
            let without = r.label_without.as_deref().and_then(|p| cut(p).ok());
            fresh.label = counts
                .into_iter()
                .map(|n| {
                    let text = labels.get(&n).map(|v| v.text().unwrap_or_else(|| as_text(v)));
                    let label = text.and_then(|t| match &without {
                        Some(w) => clean(&w.replace_all(&t, "")),
                        None => clean(&t),
                    });
                    let more = second.get(&n).and_then(Value::text).and_then(|t| clean(&t));
                    let label = match (label, more) {
                        (Some(l), Some(m)) if l != m => Some(format!("{l}, {m}")),
                        (l, m) => l.or(m),
                    };
                    let place = r.label_index.and_then(|i| n.get(i.checked_sub(1)?));
                    (n.clone(), label.or_else(|| place.map(ToString::to_string)))
                })
                .collect();
            fresh.when = Some(now);
            *names = fresh;
        }
        if names.label.is_empty() {
            return Ok(());
        }
        let mut other = [Column::new(), Column::new()];
        for (to, from) in other.iter_mut().zip([&r.of, &r.free]) {
            if let Some(o) = from {
                *to = column(device, o).await?;
            }
        }
        let [of, free] = other;
        let mut called = instances(&names.label);
        // The one row of a table without names is all there is: "Load".
        if names.label.len() == 1 && r.label.is_none() && r.label_index.is_none() {
            called.values_mut().for_each(String::clear);
        }
        let all = called.iter().filter_map(|(n, name)| {
            let name = if r.average { "" } else { name };
            filled(sample(id, c, name), r, values.get(n)?, of.get(n), free.get(n))
        });
        if r.worst {
            out.extend(worst(sample(id, c, ""), all));
            return Ok(());
        }
        if !r.average {
            out.extend(all);
            return Ok(());
        }
        let all: Vec<f64> = all.filter_map(|s| s.value).collect();
        if !all.is_empty() {
            #[expect(clippy::cast_precision_loss, reason = "there are 500 at most")]
            let mean = all.iter().sum::<f64>() / all.len() as f64;
            out.push(Sample {
                value: Some((mean * 1000.0).round() / 1000.0),
                ..sample(id, c, "")
            });
        }
        Ok(())
    }

    async fn sensors(
        &mut self,
        device: &mut Device,
        id: &str,
        c: &Check,
        table: &[u32],
        out: &mut Vec<Sample>,
    ) -> Result<(), SnmpError> {
        let now = Instant::now();
        let entry = |base: &[u32], column: u32| ProfileOid([base, &[column]].concat());
        let due = self.sensors.when.is_none_or(|w| now - w >= NAMES_EVERY);
        if self.sensors.rows.is_empty() && !due {
            return Ok(());
        }
        let values = match asked(device, &entry(table, 4)).await? {
            Err(e) if !self.sensors.rows.is_empty() => {
                self.refused = Some(e);
                return Ok(());
            }
            got => got.unwrap_or_default(),
        };
        if due || !values.keys().eq(self.sensors.rows.iter()) {
            let mut about = Vec::new();
            for c in [1, 2, 3] {
                about.push(if values.is_empty() {
                    Column::new()
                } else {
                    column(device, &entry(table, c)).await?
                });
            }
            let (mut named, mut described) = (Column::new(), Column::new());
            if !values.is_empty() {
                named = column(device, &entry(&ENTITY, 7)).await?;
                described = column(device, &entry(&ENTITY, 2)).await?;
            }
            let mut found = BTreeMap::new();
            for n in values.keys().filter(|n| n.len() == 1) {
                let int = |c: usize| about[c].get(n).and_then(Value::int);
                let Some(kind) = KINDS.iter().find(|k| Some(k.code) == int(0)) else {
                    continue;
                };
                let text = |c: &Column| c.get(n).and_then(Value::text).and_then(|t| clean(&t));
                let label = text(&named)
                    .or_else(|| text(&described))
                    .unwrap_or_else(|| format!("Sensor {}", n[0]));
                found.insert(
                    n[0],
                    Sensor {
                        kind,
                        label,
                        factor: factor(int(1), int(2)),
                    },
                );
            }
            self.sensors = Sensors {
                when: Some(now),
                rows: values.keys().cloned().collect(),
                known: found,
            };
        }
        if self.sensors.known.is_empty() {
            return Ok(());
        }
        let status = column(device, &entry(table, 5)).await?;
        let labels = self
            .sensors
            .known
            .iter()
            .map(|(n, s)| (vec![*n], Some(s.label.clone())))
            .collect();
        let called = instances(&labels);
        for (n, s) in &self.sensors.known {
            let index = vec![*n];
            // Not there now: a module that was taken out, an optic that is off.
            let state = status.get(&index).and_then(Value::int);
            let (Some(raw), Some(name), false) = (values.get(&index), called.get(&index), state == Some(2))
            else {
                continue;
            };
            let word = s.kind.word;
            let mut to = sample(id, c, name);
            to.name = if says(name, word) {
                name.clone()
            } else {
                format!("{word} {name}")
            };
            s.kind.metric.clone_into(&mut to.metric);
            s.kind.unit.clone_into(&mut to.unit);
            to.graph = s.kind.graph;
            if !s.kind.graph {
                to.recommend = Recommend::Offer;
            }
            if state == Some(3) {
                to.word = Some((State::Critical, "broken".to_owned()));
            } else {
                to.value = number(raw).map(|v| (v * s.factor * 1000.0).round() / 1000.0);
            }
            if to.value.is_some() || to.word.is_some() {
                out.push(to);
            }
        }
        Ok(())
    }
}

/// Whether a sensor's name says already what it measures: "Temp 1".
fn says(name: &str, word: &str) -> bool {
    let start: String = word.to_lowercase().chars().take(4).collect();
    name.to_lowercase().contains(&start)
}

/// `EntitySensorDataScale` goes in steps of a thousand, 9 being one;
/// the precision says how many digits are behind the point.
fn factor(scale: Option<i64>, precision: Option<i64>) -> f64 {
    let small = |n: i64, most: i64| i32::try_from(n.clamp(-most, most)).unwrap_or_default();
    let scale = small(scale.unwrap_or(9) - 9, 8);
    let precision = small(precision.unwrap_or(0), 9);
    10_f64.powi(3 * scale - precision)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(extra: &str) -> Read {
        let text = format!(
            "format: 1\nid: t\nname: T\nchecks:\n  c:\n    name: C\n    metric: m\n    snmp:\n      value: 1.3.6.1.4.1.1.0\n{extra}"
        );
        let p = sentinel_profiles::Library::new([text.as_str()]).expect("a profile");
        p.get("t").and_then(|p| p.checks["c"].snmp.clone()).expect("read")
    }

    #[test]
    fn numbers_are_worked_out() {
        let plain = read("");
        assert_eq!(worked_out(&plain, 42.0, None, None), Some(42.0));
        let scaled = read("      scale: 0.1\n");
        assert_eq!(worked_out(&scaled, 423.0, None, None), Some(42.3));
        let of = read("      of: 1.3.6.1.4.1.2.0\n");
        assert_eq!(worked_out(&of, 1.0, Some(3.0), None), Some(33.333));
        assert_eq!(worked_out(&of, 1.0, Some(0.0), None), None);
        let idle = read("      left: true\n");
        assert_eq!(worked_out(&idle, 69.0, None, None), Some(31.0));
        let free = read("      free: 1.3.6.1.4.1.2.0\n");
        assert_eq!(worked_out(&free, 30.0, None, Some(10.0)), Some(75.0));
        assert_eq!(worked_out(&free, 0.0, None, Some(0.0)), None);
        assert_eq!(number(&Value::Bytes(b" 41.5 ".to_vec())), Some(41.5));
        assert_eq!(number(&Value::Bytes(b"n/a".to_vec())), None);
    }

    #[test]
    fn only_a_way_for_traffic_is_a_backup_path() {
        let text = |metric: &str| {
            let s = Sample {
                metric: metric.to_owned(),
                word: Some((State::Ok, "Heating".to_owned())),
                usual: true,
                ..sample("mode", &check(), "")
            };
            s.judge(0, None, Some("Cooling"), &mut Memory::default(), None).1
        };
        assert_eq!(text("cooler_mode"), "Heating, usually Cooling.");
        assert_eq!(
            text("ha_unit"),
            "Heating, usually Cooling. Traffic is on a backup path."
        );
    }

    #[test]
    fn a_numbered_route_is_no_next_hop() {
        let judged = |now: &str, usual: &str| {
            let s = Sample {
                metric: "default_route".to_owned(),
                word: Some((State::Ok, now.to_owned())),
                usual: true,
                ..sample("route", &check(), "")
            };
            s.judge(0, None, Some(usual), &mut Memory::default(), None).0
        };
        let (ok, bad) = (ServiceState::Ok, ServiceState::Warning);
        assert_eq!(judged("wan", "wan via 0.0.0.1"), ok);
        assert_eq!(judged("wan1, wan2", "wan1 via 0.0.0.1, wan2 via 0.0.0.2"), ok);
        assert_eq!(judged("wan2", "wan1 via 0.0.0.1"), bad);
        assert_eq!(judged("wan1", "wan1 via 0.0.0.1, wan2 via 0.0.0.2"), bad);
        assert_eq!(judged("lan via 10.20.0.2", "lan via 10.20.0.1"), bad);
        assert_eq!(judged("lan", "lan via 10.20.0.1"), bad);
    }

    fn check() -> Check {
        Check {
            agent: false,
            media: false,
            virt: false,
            name: "Fan {label}".to_owned(),
            metric: "fan".to_owned(),
            unit: String::new(),
            recommend: Recommend::Watch,
            built_in: None,
            snmp: None,
            thresholds: None,
            usual: false,
            lost: None,
        }
    }

    #[test]
    fn words_have_a_meaning() {
        let r = read("      states: { 1: ok, 3: critical, 5: skip }\n      words: { 3: failed }\n");
        let check = check();
        let of = |n: i64| filled(sample("fan", &check, "1"), &r, &Value::Int(n), None, None).map(|s| s.word);
        assert_eq!(of(1), Some(Some((State::Ok, "OK".to_owned()))));
        assert_eq!(of(3), Some(Some((State::Critical, "failed".to_owned()))));
        assert_eq!(of(4), Some(Some((State::Unknown, "state 4".to_owned()))));
        assert_eq!(of(5), None, "nothing there");
    }

    #[test]
    fn the_worst_speaks_for_all() {
        let of = |rows: &[(&str, State)]| {
            let rows: Vec<Sample> = rows
                .iter()
                .map(|(name, state)| {
                    let mut s = sample("c", &check(), name);
                    s.word = Some((*state, format!("{state:?}")));
                    s
                })
                .collect();
            worst(sample("c", &check(), ""), rows.into_iter()).and_then(|s| s.word)
        };
        assert_eq!(of(&[]), None);
        assert_eq!(
            of(&[("a", State::Ok), ("b", State::Ok)]),
            Some((State::Ok, "Ok".to_owned()))
        );
        assert_eq!(
            of(&[("a", State::Ok), ("b", State::Unknown), ("c", State::Critical)]),
            Some((State::Critical, "c: Critical, b: Unknown".to_owned()))
        );
        let many: Vec<(&str, State)> = (0..7).map(|_| ("x", State::Warning)).collect();
        assert!(of(&many).is_some_and(|(_, text)| text.ends_with("and 2 more")));
    }

    #[test]
    fn rows_have_names_of_their_own() {
        let l = |s: &str| Some(s.to_owned());
        let rows = [l("Fan"), l("fan"), None, l("3"), l("Fan (2)")];
        let rows = (1..).zip(rows).map(|(n, l)| (vec![n], l)).collect();
        let all: Vec<String> = instances(&rows).into_values().collect();
        assert_eq!(all, ["Fan", "fan (2)", "3", "3'", "Fan (2)'"]);
    }

    #[test]
    fn sensors_count_in_their_own_way() {
        let close = |a: f64, b: f64| (a - b).abs() < b.abs() * 1e-9;
        assert!(close(factor(Some(9), Some(0)), 1.0));
        assert!(close(factor(Some(8), Some(0)), 0.001));
        assert!(close(factor(Some(9), Some(1)), 0.1));
        assert!(close(factor(Some(10), Some(2)), 10.0));
        assert!(close(factor(None, None), 1.0));
        assert!(says("Temp: CPU", "Temperature") && says("fan 1", "Fan") && !says("CPU", "Temperature"));
        assert!(factor(Some(i64::MIN / 2), Some(i64::MAX)).is_finite());
    }
}
