//! Checks that people make out of a MIB file (phase 3, G2): what of it is
//! worth watching, what a word such as `batteryLow` means, and the profile
//! that comes out. Nothing here asks a device. Developer notes:
//! `v2/docs/dev/mibs.md`.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use sentinel_mibs::{Entry, Kind};
use sentinel_profiles::Profile;
use sentinel_profiles::format::{Limits, Match, Oid, Recommend, Since, State};

/// What a check of a value could look like.
#[derive(Debug, Clone, PartialEq)]
pub struct Suggestion {
    /// A name for people: `Battery time remaining`.
    pub title: String,
    /// Its unit, short.
    pub unit: String,
    /// Multiplied with the value, when it comes in tenths or such.
    pub scale: Option<f64>,
    /// What each number means, and whether that is a problem. `None` when the
    /// word does not tell.
    pub states: Vec<(i64, String, Option<State>)>,
    /// Worth watching for most people.
    pub useful: bool,
    /// It only ever counts up: there is nothing to check.
    pub counts: bool,
}

/// The words of a name: `upsBatteryStatus` is `ups`, `Battery`, `Status`.
fn words(name: &str) -> Vec<String> {
    let c: Vec<char> = name.chars().collect();
    let mut out = vec![String::new()];
    for (i, ch) in c.iter().enumerate() {
        let before = i.checked_sub(1).and_then(|p| c.get(p));
        let after = c.get(i + 1);
        let start = ch.is_uppercase()
            && before.is_some_and(|b| !b.is_uppercase() || after.is_some_and(|a| a.is_lowercase()));
        if start || matches!(ch, '-' | '_') {
            out.push(String::new());
        }
        if let (Some(w), true) = (out.last_mut(), ch.is_alphanumeric()) {
            w.push(*ch);
        }
    }
    out.retain(|w| !w.is_empty());
    out
}

/// How many words all names begin with, such as `lgp` and `Pwr`.
pub fn common(names: &[&str]) -> usize {
    let all: Vec<Vec<String>> = names.iter().map(|n| words(n)).collect();
    let Some(first) = all.first() else { return 0 };
    let same = |i: usize| all.iter().all(|w| w.len() > i + 1 && w.get(i) == first.get(i));
    (0..first.len()).take_while(|i| same(*i)).count()
}

fn title(name: &str, skip: usize) -> String {
    let all = words(name);
    // A single name has nothing in common with others but its first word,
    // which is mostly that of the vendor.
    let skip = skip.max(usize::from(all.len() > 2 && name.starts_with(char::is_lowercase)));
    let kept: Vec<String> = all
        .iter()
        .skip(skip)
        .map(|w| {
            if w.len() > 1 && w.chars().all(|c| c.is_uppercase() || c.is_numeric()) {
                w.clone()
            } else {
                w.to_lowercase()
            }
        })
        .collect();
    let line = kept.join(" ");
    let mut c = line.chars();
    let first: String = c.next().map(|f| f.to_uppercase().collect()).unwrap_or_default();
    (first + c.as_str()).chars().take(60).collect()
}

/// A unit as Sentinel writes it, and what the value has to be multiplied
/// with.
fn unit(said: &str, decimals: u8) -> (String, Option<f64>) {
    let mut rest = said.trim().to_lowercase();
    let mut scale = (decimals > 0).then(|| 0.1_f64.powi(decimals.into()));
    for (begin, by) in [
        ("0.001 ", 0.001),
        ("0.01 ", 0.01),
        ("0.1 ", 0.1),
        ("thousandths of ", 0.001),
        ("hundredths of ", 0.01),
        ("tenths of ", 0.1),
        ("milli", 0.001),
    ] {
        if let Some(r) = rest.strip_prefix(begin) {
            rest = r.trim_start_matches("a ").to_owned();
            scale = Some(by);
            break;
        }
    }
    let has = |w: &str| rest.split(|c: char| !c.is_alphanumeric()).any(|x| x == w);
    let any = |all: &[&str]| all.iter().any(|w| has(w));
    let short = if any(&["percent", "percentage"]) || rest == "%" {
        "%"
    } else if any(&["fahrenheit"]) {
        "F"
    } else if any(&["celsius", "centigrade", "degrees", "c"]) {
        "C"
    } else if any(&["volt", "volts", "v"]) {
        "V"
    } else if any(&["amp", "amps", "ampere", "amperes", "a"]) {
        "A"
    } else if any(&["watt", "watts", "w"]) {
        "W"
    } else if any(&["hertz", "hz"]) {
        "Hz"
    } else if any(&["minute", "minutes", "min"]) {
        "min"
    } else if any(&["second", "seconds", "sec"]) {
        "s"
    } else if any(&["rpm"]) || (has("revolutions") && has("minute")) {
        "rpm"
    } else {
        return (rest.chars().take(20).collect::<String>().trim().to_owned(), scale);
    };
    (short.to_owned(), scale)
}

/// What a word says about a device, if it says anything. `about` is what the
/// value is called: `true` is bad for `batteryNeedsReplacing`.
fn meaning(word: &str, about: &str) -> Option<State> {
    let said = words(word).join(" ").to_lowercase();
    let said = format!(" {said} ");
    let has = |all: &[&str]| all.iter().any(|w| said.contains(w));
    let yes = said == " true " || said == " yes ";
    if yes || said == " false " || said == " no " {
        let about = about.to_lowercase();
        let bad = [
            "replac", "fail", "alarm", "fault", "error", "overload", "problem", "low", "missing",
        ];
        let is_bad = bad.iter().any(|b| about.contains(b));
        return is_bad.then_some(if yes { State::Warning } else { State::Ok });
    }
    // "not ok", "no fault": the other way around.
    let not = has(&[" not ", " no ", " non "]);
    if has(&[
        " present ",
        " installed ",
        " available ",
        " supported ",
        " populated ",
        " applicable ",
    ]) && not
        || has(&[" absent ", " empty ", " none "])
    {
        return Some(State::Skip);
    }
    if has(&[" unknown ", " other ", " undefined ", " undetermined "]) {
        return Some(State::Unknown);
    }
    // Not a "no": SNMP agents of servers use it for the worst state.
    if has(&[" non recoverable ", " nonrecoverable "]) {
        return Some(State::Critical);
    }
    let bad = has(&[
        " fail",
        " critical ",
        " fault",
        " dead ",
        " error",
        " depleted ",
        " major ",
        " emergency ",
        " down ",
        " alarm",
        " broken ",
        " bad ",
        " on battery ",
        " shutdown ",
    ]);
    let good = has(&[
        " normal ",
        " ok ",
        " good ",
        " okay ",
        " healthy ",
        " passed ",
        " online ",
        " up ",
        " operational ",
        " working ",
        " running ",
    ]);
    if not {
        return if bad {
            Some(State::Ok)
        } else if good {
            Some(State::Critical)
        } else {
            None
        };
    }
    if bad {
        return Some(State::Critical);
    }
    if has(&[
        " warning ",
        " warn ",
        " degraded ",
        " minor ",
        " low ",
        " high ",
        " replace",
        " weak ",
        " bypass ",
        " overload",
        " abnormal ",
        " offline ",
    ]) {
        return Some(State::Warning);
    }
    good.then_some(State::Ok)
}

/// What a check of this value could look like. `skip`: words that all names
/// of its MIB have ([`common`]).
pub fn suggest(e: &Entry, skip: usize) -> Suggestion {
    let counts = e.base.starts_with("Counter");
    let (unit, scale) = unit(&e.units, e.decimals);
    let states: Vec<(i64, String, Option<State>)> = e
        .words
        .iter()
        .map(|(n, w)| (*n, w.clone(), meaning(w, &e.name)))
        .collect();
    let number = ["Integer32", "Unsigned32", "Gauge32"].contains(&e.base.as_str());
    let name = words(&e.name).join(" ").to_lowercase();
    let speaks = [
        "status",
        "state",
        "temperature",
        "load",
        "capacity",
        "charge",
        "remaining",
        "utilization",
        "usage",
        "humidity",
        "health",
        "alarm",
        "fault",
        "replace",
        "power",
        "percent",
    ]
    .iter()
    .any(|w| name.contains(w));
    // A mode or an address is a word or a number too, but no news.
    let judged = states
        .iter()
        .any(|(.., s)| matches!(s, Some(State::Warning | State::Critical)));
    let useful = number
        && !e.writable
        && if states.is_empty() {
            speaks && !unit.is_empty()
        } else {
            judged
        };
    Suggestion {
        title: title(&e.name, skip),
        unit: if states.is_empty() { unit } else { String::new() },
        scale: scale.filter(|_| number && states.is_empty()),
        states,
        useful,
        counts,
    }
}

/// How well the text of a column fits as the name of its rows; 0: not at all.
pub fn names_rows(e: &Entry) -> u8 {
    let name = e.name.to_lowercase();
    if e.kind != Kind::Column || e.base != "OCTET STRING" {
        return 0;
    }
    let at = |w: &str| name.contains(w);
    if at("name") {
        3
    } else if at("descr") || at("label") {
        2
    } else {
        u8::from(at("ident") || at("location") || at("title"))
    }
}

/// A check that someone chose.
#[derive(Debug, Clone, PartialEq)]
pub struct Chosen {
    /// What to read: a single value (it ends in 0) or a column.
    pub oid: Oid,
    /// Its name in the MIB, out of which its ids are made.
    pub symbol: String,
    /// Its name for people.
    pub name: String,
    /// Its unit.
    pub unit: String,
    /// Multiplied with the value.
    pub scale: Option<f64>,
    /// For a column: the one with the names of its rows.
    pub label: Option<Oid>,
    /// What its numbers mean.
    pub states: Vec<(i64, String, State)>,
    /// It should stay as it was when the check began.
    pub usual: bool,
    /// From when on it is a problem.
    pub limits: Option<Limits>,
    /// Whether it is chosen for new devices.
    pub recommend: Recommend,
}

/// Lower-case words with `_` between them.
fn id(symbol: &str, max: usize) -> String {
    let all: Vec<String> = words(symbol)
        .iter()
        .map(|w| w.to_lowercase())
        .map(|w| w.chars().filter(char::is_ascii_alphanumeric).collect::<String>())
        .filter(|w| !w.is_empty())
        .collect();
    let cut: String = all.join("_").chars().take(max).collect();
    let cut = cut.trim_matches('_');
    if cut.is_empty() {
        "value".to_owned()
    } else {
        cut.to_owned()
    }
}

/// A text in quotes that YAML reads as it is.
fn quoted(text: &str) -> String {
    serde_json::Value::from(text).to_string()
}

fn pair(p: sentinel_profiles::format::Pair) -> String {
    let mut parts = Vec::new();
    parts.extend(p.warning.map(|w| format!("warning: {w}")));
    parts.extend(p.critical.map(|c| format!("critical: {c}")));
    parts.extend(p.ok.map(|o| format!("ok: {o}")));
    format!("{{ {} }}", parts.join(", "))
}

/// The lines of a check, `by` spaces in for each level.
fn lines(id: &str, metric: &str, c: &Chosen, by: usize) -> String {
    let (one, two, three) = (" ".repeat(by), " ".repeat(by * 2), " ".repeat(by * 3));
    let mut out = format!("{one}# {}\n{one}{id}:\n", c.symbol);
    let mut line = |level: &str, text: &str| {
        let _ = writeln!(out, "{level}{text}");
    };
    let table = !c.oid.is_single();
    let name = if table && !c.name.contains("{label}") {
        format!("{} {{label}}", c.name)
    } else {
        c.name.clone()
    };
    line(&two, &format!("name: {}", quoted(&name)));
    line(&two, &format!("metric: {metric}"));
    if !c.unit.is_empty() {
        line(&two, &format!("unit: {}", quoted(&c.unit)));
    }
    let recommend = match c.recommend {
        Recommend::Watch => "watch",
        Recommend::Graph => "graph",
        Recommend::Offer => "offer",
    };
    line(&two, &format!("recommend: {recommend}"));
    if c.usual {
        line(&two, "usual: true");
    }
    line(&two, "snmp:");
    line(&three, &format!("value: {}", c.oid));
    if let Some(label) = &c.label {
        line(&three, &format!("label: {label}"));
    }
    if let Some(scale) = c.scale {
        line(&three, &format!("scale: {scale}"));
    }
    if !c.states.is_empty() {
        let states: Vec<String> = c
            .states
            .iter()
            .map(|(n, _, s)| {
                let s = match s {
                    State::Ok => "ok",
                    State::Warning => "warning",
                    State::Critical => "critical",
                    State::Unknown => "unknown",
                    State::Skip => "skip",
                };
                format!("\"{n}\": {s}")
            })
            .collect();
        line(&three, &format!("states: {{ {} }}", states.join(", ")));
        let words: Vec<String> = c
            .states
            .iter()
            .map(|(n, w, _)| format!("\"{n}\": {}", quoted(w)))
            .collect();
        line(&three, &format!("words: {{ {} }}", words.join(", ")));
    }
    if let Some(l) = c.limits {
        line(&two, "thresholds:");
        if let Some(p) = l.high {
            line(&three, &format!("high: {}", pair(p)));
        }
        if let Some(p) = l.low {
            line(&three, &format!("low: {}", pair(p)));
        }
        if l.for_minutes > 0 {
            line(&three, &format!("for_minutes: {}", l.for_minutes));
        }
        if let Some(p) = l.full_in_days {
            line(&three, &format!("full_in_days: {}", pair(p)));
        }
        if let Some(c) = l.change {
            let since = match c.since {
                Since::Usual => "usual",
                Since::Before => "before",
            };
            let mut parts = vec![format!("since: {since}")];
            parts.extend(c.drop_percent.map(|p| format!("drop_percent: {p}")));
            parts.extend(c.rise_percent.map(|p| format!("rise_percent: {p}")));
            line(&three, &format!("change: {{ {} }}", parts.join(", ")));
        }
    }
    out
}

/// The checks as lines, with ids that `taken` does not have.
fn all_lines(chosen: &[Chosen], taken: impl IntoIterator<Item = String>, by: usize) -> String {
    let mut taken: BTreeSet<String> = taken.into_iter().collect();
    let mut out = String::new();
    for c in chosen {
        let short = id(&c.symbol, 36);
        let free = std::iter::once(short.clone())
            .chain((2..).map(|n| format!("{short}_{n}")))
            .find(|i| !taken.contains(i))
            .unwrap_or(short);
        out.push_str(&lines(&free, &id(&c.symbol, 60), c, by));
        taken.insert(free);
    }
    out
}

/// A new profile with these checks, on top of `under`.
pub fn new_profile(id: &str, name: &str, under: &Profile, fits: &Match, chosen: &[Chosen]) -> String {
    let mut out = format!(
        "format: 1\nid: {id}\nname: {}\nabout: Checks made out of MIB files.\nextends: {}\nmatch:\n",
        quoted(name),
        under.id
    );
    let mut keys = Vec::new();
    keys.extend(fits.object_id.as_ref().map(|o| format!("object_id: {o}")));
    keys.extend(
        fits.description
            .as_ref()
            .map(|d| format!("description: {}", quoted(d))),
    );
    keys.extend(fits.answers.as_ref().map(|o| format!("answers: {o}")));
    for (i, k) in keys.iter().enumerate() {
        let _ = writeln!(out, "  {} {k}", if i == 0 { "-" } else { " " });
    }
    out.push_str("checks:\n");
    out.push_str(&all_lines(chosen, under.checks.keys().cloned(), 2));
    out
}

/// Puts checks into a profile that is there, whose comments and order stay
/// as they are. `None` when its checks are written in a way that has no
/// place for lines.
pub fn add_to(source: &str, profile: &Profile, chosen: &[Chosen]) -> Option<String> {
    let mut before: Vec<&str> = source.lines().collect();
    let start = before.iter().position(|l| l.starts_with("checks:"));
    let Some(start) = start else {
        let lines = all_lines(chosen, profile.checks.keys().cloned(), 2);
        return Some(format!("{}\nchecks:\n{lines}", source.trim_end()));
    };
    let rest = before.get(start)?.trim_start_matches("checks:").trim();
    if !(rest.is_empty() || rest.starts_with('#')) {
        return None;
    }
    let inside = |l: &&str| l.trim().is_empty() || l.starts_with([' ', '#']);
    let mut end = start + 1 + before.iter().skip(start + 1).take_while(|l| inside(l)).count();
    // Empty lines and comments at the end belong to what follows.
    while end > start + 1
        && before
            .get(end - 1)
            .is_some_and(|l| !l.starts_with(' ') || l.trim().is_empty())
    {
        end -= 1;
    }
    let by = before
        .iter()
        .skip(start + 1)
        .take(end - start - 1)
        .filter(|l| !l.trim().is_empty() && !l.trim().starts_with('#'))
        .map(|l| l.len() - l.trim_start().len())
        .next()
        .unwrap_or(2);
    let lines = all_lines(chosen, profile.checks.keys().cloned(), by);
    before.insert(end, lines.trim_end());
    Some(before.join("\n") + "\n")
}

/// An id for a new profile that no other has.
pub fn free_id(name: &str, taken: impl Fn(&str) -> bool) -> String {
    let word: String = name
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let parts: Vec<&str> = word.split('-').filter(|p| !p.is_empty()).collect();
    let short: String = parts.join("-").chars().take(50).collect();
    let short = short.trim_matches('-');
    let short = if short.is_empty() { "own" } else { short };
    std::iter::once(short.to_owned())
        .chain((2..).map(|n| format!("{short}-{n}")))
        .find(|i| !taken(i))
        .unwrap_or_else(|| short.to_owned())
}

#[cfg(test)]
mod tests {
    use sentinel_profiles::Library;
    use sentinel_profiles::format::{Change, Pair};
    use sentinel_profiles::library::Own;

    use super::*;

    fn entry(name: &str, base: &str, units: &str, words: &[(i64, &str)]) -> Entry {
        Entry {
            oid: "1.3.6.1.4.1.32473.1".to_owned(),
            name: name.to_owned(),
            module: None,
            kind: Kind::Value,
            children: 0,
            readable: true,
            writable: false,
            decimals: 0,
            type_name: String::new(),
            base: base.to_owned(),
            units: units.to_owned(),
            words: words.iter().map(|(n, w)| (*n, (*w).to_owned())).collect(),
            index: Vec::new(),
            description: String::new(),
        }
    }

    #[test]
    fn names_units_and_words_are_understood() {
        let names = [
            "lgpPwrBatteryTimeRemaining",
            "lgpPwrInputVoltage",
            "lgpPwrLEDState",
        ];
        let skip = common(&names);
        assert_eq!(skip, 2);
        let titles: Vec<String> = names.iter().map(|n| title(n, skip)).collect();
        assert_eq!(titles, ["Battery time remaining", "Input voltage", "LED state"]);
        assert_eq!(title("upsBatteryStatus", 0), "Battery status");
        for (said, short, scale) in [
            ("percent", "%", None),
            ("degrees Centigrade", "C", None),
            ("0.1 Volt DC", "V", Some(0.1)),
            ("RMS Volts", "V", None),
            ("tenths of a degree Celsius", "C", Some(0.1)),
            ("milliseconds", "s", Some(0.001)),
            ("packets", "packets", None),
        ] {
            assert_eq!(unit(said, 0), (short.to_owned(), scale), "{said}");
        }
        use State::{Critical, Ok, Skip, Unknown, Warning};
        for (word, about, means) in [
            ("batteryNormal", "x", Some(Ok)),
            ("batteryLow", "x", Some(Warning)),
            ("onBattery", "x", Some(Critical)),
            ("notPresent", "x", Some(Skip)),
            ("noFault", "x", Some(Ok)),
            ("notOk", "x", Some(Critical)),
            ("nonRecoverable", "x", Some(Critical)),
            ("other", "x", Some(Unknown)),
            ("true", "batteryNeedsReplacing", Some(Warning)),
            ("false", "batteryNeedsReplacing", Some(Ok)),
            ("true", "isMaster", None),
            ("standby", "x", None),
        ] {
            assert_eq!(meaning(word, about), means, "{word}");
        }
    }

    #[test]
    fn useful_ones_come_first() {
        let useful = |e: Entry| suggest(&e, 0).useful;
        assert!(useful(entry("exBatteryCharge", "Integer32", "percent", &[])));
        assert!(useful(entry(
            "exFanState",
            "Integer32",
            "",
            &[(1, "normal"), (2, "failed")]
        )));
        assert!(!useful(entry(
            "exMode",
            "Integer32",
            "",
            &[(1, "bridge"), (2, "router")]
        )));
        assert!(!useful(entry("exInPackets", "Counter32", "packets", &[])));
        assert!(suggest(&entry("exInPackets", "Counter32", "packets", &[]), 0).counts);
        let mut setting = entry("exLoadLimit", "Integer32", "percent", &[]);
        setting.writable = true;
        assert!(!useful(setting));
    }

    fn chosen(symbol: &str, oid: &str) -> Chosen {
        Chosen {
            oid: oid.parse().expect("an OID"),
            symbol: symbol.to_owned(),
            name: "Load: \"A\"".to_owned(),
            unit: "%".to_owned(),
            scale: Some(0.1),
            label: None,
            states: Vec::new(),
            usual: false,
            limits: Some(Limits {
                high: Some(Pair {
                    warning: Some(80.0),
                    critical: Some(90.5),
                    ok: Some(70.0),
                }),
                for_minutes: 5,
                full_in_days: Some(Pair {
                    warning: Some(5.0),
                    ..Pair::default()
                }),
                change: Some(Change {
                    drop_percent: Some(50.0),
                    ..Change::default()
                }),
                ..Limits::default()
            }),
            recommend: Recommend::Watch,
        }
    }

    /// Reads it with those that ship.
    fn read(source: &str) -> Profile {
        let (library, broken) = Library::with_own([Own {
            source,
            hidden: false,
        }]);
        assert_eq!(broken, [], "{source}");
        let id = sentinel_profiles::library::id_of(source).expect("an id");
        library.get(&id).expect("there").clone()
    }

    #[test]
    fn a_profile_is_made_and_added_to() {
        let shipped = Library::new([]).expect("reads");
        let under = shipped.get("ups").expect("ships");
        let fits = Match {
            agent: None,
            media: None,
            virt: None,
            object_id: Some("1.3.6.1.4.1.32473.9".parse().expect("an OID")),
            description: Some("Power: 3000".to_owned()),
            answers: None,
        };
        let mut fan = chosen("exFanState", "1.3.6.1.4.1.32473.9.3.1.2");
        fan.name = "Fan".to_owned();
        fan.label = Some("1.3.6.1.4.1.32473.9.3.1.3".parse().expect("an OID"));
        fan.states = vec![
            (1, "normal".to_owned(), State::Ok),
            (-1, "failed".to_owned(), State::Critical),
        ];
        (fan.unit, fan.scale, fan.limits) = (String::new(), None, None);
        // `load` is what the UPS profile has already.
        let load = chosen("load", "1.3.6.1.4.1.32473.9.1.0");
        let source = new_profile("example-3000", "Example 3000", under, &fits, &[load.clone(), fan]);
        let p = read(&source);
        assert_eq!(p.matches, [fits]);
        let c = p.checks.get("load_2").expect("another id");
        assert_eq!(
            (c.name.as_str(), c.unit.as_str(), c.thresholds),
            ("Load: \"A\"", "%", load.limits)
        );
        let fan = p.checks.get("ex_fan_state").expect("there");
        assert_eq!(fan.name, "Fan {label}");
        assert_eq!(fan.snmp.as_ref().map(|r| r.states.len()), Some(2));
        assert!(p.checks.contains_key("battery_charge"), "from what it builds on");

        // Into one that someone wrote, whose comments stay.
        let own = "format: 1\nid: mine\nname: Mine\nchecks:\n    # The door.\n    door:\n        name: Door\n        \
                   metric: door\n        snmp: { value: 1.3.6.1.4.1.32473.1.0 }\n\n# The end.\nextends: generic\n";
        let after = add_to(own, &read(own), std::slice::from_ref(&load)).expect("has a place");
        assert!(
            after.contains("# The door.") && after.ends_with("# The end.\nextends: generic\n"),
            "{after}"
        );
        let p = read(&after);
        assert!(p.checks.contains_key("door") && p.checks.contains_key("load"));
        // Twice is no trouble for the file; the names have to differ.
        let mut other = load.clone();
        other.name = "Another".to_owned();
        let p = read(&add_to(&after, &p, &[other]).expect("has a place"));
        assert!(p.checks.contains_key("load_2"));
        assert_eq!(
            add_to("format: 1\nchecks: { }\n", &p, std::slice::from_ref(&load)),
            None
        );
        let none = "format: 1\nid: mine\nname: Mine";
        assert!(
            read(&add_to(none, &read(none), &[load]).expect("adds"))
                .checks
                .contains_key("load")
        );
        assert_eq!(
            free_id("Example 3000 (HQ)", |i| i == "example-3000-hq"),
            "example-3000-hq-2"
        );
        assert_eq!(free_id("***", |_| false), "own");
    }
}
