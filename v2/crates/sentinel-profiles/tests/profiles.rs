//! The format, building on each other, and which profile a device gets.

use sentinel_profiles::format::{AgentOs, BuiltIn, pattern};
use sentinel_profiles::library::{GENERIC, Own};
use sentinel_profiles::{Library, Oid, ProfileError, Recommend, Source, State, vendors};

const MAKER: &str = r#"
format: 1
id: example-switch
name: Example switch
extends: generic
match:
  - object_id: 1.3.6.1.4.1.32473.1
facts:
  vendor: [{ text: Example }]
  version: [{ description: 'Version (\S+)' }, { chassis: version }]
  kind: network
checks:
  processor:                 # not on these
  cpu:
    name: CPU
    metric: cpu_pct
    unit: "%"
    recommend: watch
    snmp: { value: 1.3.6.1.4.1.32473.1.1.0 }
    thresholds: { high: { warning: 80, critical: 95 }, for_minutes: 5 }
  storage:
    recommend: watch
  fans:
    name: "Fan {label}"
    metric: fan_state
    snmp:
      value: 1.3.6.1.4.1.32473.1.2.1.3
      states: { 1: ok, 2: critical, 5: skip }
      words: { 1: normal }
"#;

const SYSTEM_TWO: &str = r#"
format: 1
id: example-two
name: Example with system 2
extends: example-switch
match:
  - object_id: 1.3.6.1.4.1.32473
    description: "System 2"
checks:
  cpu:
    thresholds: { high: { warning: 70 } }
"#;

fn oid(s: &str) -> Oid {
    s.parse().expect("an OID")
}

fn why(own: &str) -> String {
    match Library::new([own]) {
        Ok(_) => String::new(),
        Err(e) => e.to_string(),
    }
}

#[test]
fn profiles_build_on_each_other() {
    let lib = Library::new([SYSTEM_TWO, MAKER]).expect("both are fine");
    let p = lib.get("example-two").expect("there");
    assert_eq!(lib.ancestors("example-two"), ["example-switch", GENERIC]);
    // From the one it builds on, but not who that is for.
    assert_eq!(p.facts.vendor, [Source::Text("Example".to_owned())]);
    assert_eq!(p.matches.len(), 1);
    assert_eq!(p.checks["answers"].built_in, Some(BuiltIn::Answers));
    assert!(!p.checks.contains_key("processor"), "taken away");
    assert_eq!(p.checks["storage"].recommend, Recommend::Watch);
    assert!(p.checks["storage"].snmp.is_some());
    let high = p.checks["cpu"]
        .thresholds
        .and_then(|t| t.high)
        .unwrap_or_default();
    assert_eq!((high.warning, high.critical), (Some(70.0), Some(95.0)));
    let fans = p.checks["fans"].snmp.as_ref().expect("read over SNMP");
    assert_eq!(fans.states["2"], State::Critical);
    let t = p.checks["cpu"].thresholds.unwrap_or_default().thresholds("%");
    assert_eq!((t.for_seconds, t.unit.as_str()), (300, " %"));
}

#[test]
fn the_most_specific_profile_is_picked() {
    let model = r"
format: 1
id: example-model
name: One model
extends: generic
match: [{ object_id: 1.3.6.1.4.1.32473.1.7 }, { description: Oddball }]
";
    let lib = Library::new([MAKER, SYSTEM_TWO, model]).expect("all are fine");
    let pick = |o: &str, d: &str| lib.pick(Some(&oid(o)), d, &[]).map(|p| p.profile.id.clone());
    let id = |s: &str| Some(s.to_owned());
    assert_eq!(pick("1.3.6.1.4.1.32473.1.2", "Version 1"), id("example-switch"));
    // It builds on the other, so its shorter OID does not matter.
    assert_eq!(
        pick("1.3.6.1.4.1.32473.1.2", "runs system 2, x"),
        id("example-two")
    );
    assert_eq!(pick("1.3.6.1.4.1.32473.1.7", ""), id("example-model"));
    // 1.70 is not below 1.7.
    assert_eq!(pick("1.3.6.1.4.1.32473.1.70", ""), id("example-switch"));
    assert_eq!(pick("1.3.6.1.4.1.8072.3.2.10", "Linux"), id(GENERIC));
    assert_eq!(
        lib.pick(None, "oddball 3", &[]).map(|p| p.profile.id.as_str()),
        Some("example-model")
    );
    assert!(lib.pick(None, "", &[]).is_some_and(|p| p.by.is_none()));
}

#[test]
fn mistakes_are_named() {
    let with = |s: &str| format!("format: 1\nid: x\nname: X\n{s}");
    for (text, part) in [
        ("[1, 2]".to_owned(), "not a profile"),
        ("name: X".to_owned(), "id is missing"),
        ("format: 2\nid: x\nname: X".to_owned(), "reads format 1"),
        ("format: 1\nid: generic\nname: X".to_owned(), "already"),
        (with("command: rm"), "unknown field `command`"),
        (with("extends: nobody"), "no profile \"nobody\""),
        (with("extends: x"), "builds on itself"),
        (with("match: [{}]"), "match 1: give"),
        (with("match: [{ object_id: 1.3.x }]"), "is not an OID"),
        (with("facts: { model: [{ description: '(' }] }"), "facts: model"),
        (with("facts: { model: [{ description: 'v1' }] }"), "group"),
        (with("facts: { model: [{ value: 1.3.6 }] }"), "single value"),
        (
            with("checks: { a: { name: A } }"),
            "one of built_in, snmp, agent, media and virt",
        ),
        (
            with("match: [{ agent: linux, description: x }]"),
            "agent for a server, media for a media server",
        ),
        (
            with("checks: { a: { name: A, metric: made_up, agent: true } }"),
            "the agent has no",
        ),
        (
            with("checks: { a: { name: A, metric: storage_pct, unit: '%', agent: true } }"),
            "needs {label}",
        ),
        (
            with("checks: { a: { name: A, metric: cpu_pct, unit: B, agent: true } }"),
            "unit",
        ),
        (
            with("checks: { a: { name: A, metric: a, snmp: { value: 1.3.6 } } }"),
            "{label}",
        ),
        (
            with("checks: { a: { name: A, metric: a, snmp: { value: 1.3.0, of: 1.3.6 } } }"),
            "only single values",
        ),
        (
            with("checks: { a: { name: '@a', metric: a, snmp: { value: 1.3.0 } } }"),
            "not starting with @",
        ),
        (
            with(
                "checks: { a: { name: A, built_in: ports, thresholds: { high: { warning: 9, critical: 1 } } } }",
            ),
            "warning comes before critical",
        ),
        (
            with("checks: { a: { name: A, built_in: ports }, b: { name: a, built_in: sensors } }"),
            "another check is called",
        ),
        (
            with("checks: { a: { name: A, metric: a, snmp: { value: 1.3.6, worst: true } } }"),
            "worst is for the states",
        ),
        (
            with(
                "checks: { a: { name: 'A {label}', metric: a, snmp: { value: 1.3.6, only: [{ oid: 1.3.7, is: ['1'], rows: 2 }] } } }",
            ),
            "give one of is",
        ),
        (with("name: Y"), "name"),
        (format!("about: {}", "x".repeat(70_000)), "larger than 64 KB"),
    ] {
        let got = why(&text);
        assert!(got.contains(part), "{text:.80}: {got}");
    }
    // Aliases that grow into millions of values.
    let mut bomb = String::from("a: &a [x,x,x,x,x,x,x,x,x]\n");
    for (up, down) in [
        ('b', 'a'),
        ('c', 'b'),
        ('d', 'c'),
        ('e', 'd'),
        ('f', 'e'),
        ('g', 'f'),
        ('h', 'g'),
    ] {
        let all = vec![format!("*{down}"); 9].join(",");
        bomb.push_str(&format!("{up}: &{up} [{all}]\n"));
    }
    assert!(!why(&with(&bomb)).is_empty());
}

#[test]
fn vendors_by_number() {
    assert_eq!(vendors::vendor(&oid("1.3.6.1.4.1.9.1.2134")), Some("Cisco"));
    assert_eq!(vendors::vendor(&oid("1.3.6.1.4.1.32473")), None);
    assert_eq!(vendors::enterprise(&oid("1.3.6.1.2.1")), None);
}

#[test]
fn unifi_is_told_by_its_description() {
    let lib = Library::new([]).expect("those that ship are fine");
    let first = |from: &[Source], text: &str| {
        from.iter().find_map(|s| match s {
            Source::Description(p) => {
                let found = pattern(p).ok()?.captures(text)?.get(1)?.as_str().to_owned();
                Some(found)
            }
            _ => None,
        })
    };
    let linux = "1.3.6.1.4.1.8072.3.2.10";
    for (object, text, profile, model, version) in [
        (
            linux,
            "Ubiquiti UniFi UDM-SE 5.1.33 Linux 4.19.152 al324",
            "unifi-gateway",
            "UDM-SE",
            "5.1.33",
        ),
        (
            linux,
            "Ubiquiti UniFi UNVR4 5.1.33 Linux 4.19.152 al324",
            "unifi-console",
            "UNVR4",
            "5.1.33",
        ),
        (
            "1.3.6.1.4.1.4413",
            "USW-Pro-48-PoE, 7.5.15.17146, Linux 3.6.5",
            "unifi-switch",
            "USW-Pro-48-PoE",
            "7.5.15.17146",
        ),
        (
            "1.3.6.1.4.1.41112",
            "U7-Pro 8.7.11.19419",
            "unifi-ap",
            "U7-Pro",
            "8.7.11.19419",
        ),
    ] {
        let p = lib
            .pick(Some(&oid(object)), text, &[])
            .expect("a profile")
            .profile;
        assert_eq!(p.id, profile, "{text}");
        assert_eq!(first(&p.facts.model, text).as_deref(), Some(model));
        assert_eq!(first(&p.facts.version, text).as_deref(), Some(version));
    }
    // Neither any Linux nor another switch with the same number.
    for (object, text, profile) in [
        (linux, "Linux fileserver 6.1.0", GENERIC),
        ("1.3.6.1.4.1.4413", "EdgeSwitch 48-Port 500W, 1.9.3", "edgeswitch"),
        (
            "1.3.6.1.4.1.4413",
            "US-24-250W, 5.43.36.12724, Linux 3.6.5",
            "unifi-switch",
        ),
        ("1.3.6.1.4.1.4413", "Example 24, 3.4.1", "broadcom-switch"),
        ("1.3.6.1.4.1.12356.101.1.2005", "", "fortigate"),
        ("1.3.6.1.4.1.12356.106.1.4486", "", "fortiswitch"),
        (
            "1.3.6.1.4.1.9.1.1745",
            "Cisco IOS Software, IOS-XE Software, Catalyst L3 Switch Software, Version 03.06.08E",
            "cisco-ios-xe",
        ),
        (
            "1.3.6.1.4.1.9.1.2494",
            "Cisco IOS Software [Cupertino], Catalyst L3 Switch Software, Version 17.9.4",
            "cisco-ios-xe",
        ),
        (
            "1.3.6.1.4.1.9.1.1208",
            "Cisco IOS Software, C2960X Software, Version 15.2(7)E8",
            "cisco-ios",
        ),
        (
            "1.3.6.1.4.1.11.2.3.7.11.152",
            "HP J9729A 2920-48G-POE+ Switch, revision WB.16.02.0014, ROM WB.16.03",
            "hp-switch",
        ),
        (
            "1.3.6.1.4.1.47196.4.1.1.1.50",
            "Aruba JL635A  GL.10.06.0110",
            "aruba-cx",
        ),
        ("1.3.6.1.4.1.9.6.1.83", "24-Port Gigabit Managed Switch", GENERIC),
    ] {
        assert_eq!(
            lib.pick(Some(&oid(object)), text, &[])
                .map(|p| p.profile.id.as_str()),
            Some(profile)
        );
    }
}

#[test]
fn any_ups_is_known_by_what_it_answers() {
    let lib = Library::new([]).expect("those that ship are fine");
    let standard = oid("1.3.6.1.2.1.33.1.4.1.0");
    let apc = oid("1.3.6.1.4.1.318.1.1.1.2.1.1.0");
    assert!(lib.asks().contains(&standard) && lib.asks().contains(&apc));
    for (object, has, profile) in [
        ("1.3.6.1.4.1.850.1.1.1", vec![standard.clone()], "tripp-lite-ups"),
        ("1.3.6.1.4.1.850.1.1.1", vec![], GENERIC),
        ("1.3.6.1.4.1.32473.1", vec![standard.clone()], "ups"),
        ("1.3.6.1.4.1.534.1", vec![standard.clone()], "eaton-ups"),
        (
            "1.3.6.1.4.1.318.1.3.2.7",
            vec![apc.clone(), standard.clone()],
            "apc-ups",
        ),
        ("1.3.6.1.4.1.318.1.3.2.7", vec![apc], "apc-ups"),
        ("1.3.6.1.4.1.318.1.3.4.5", vec![], GENERIC),
    ] {
        let p = lib.pick(Some(&oid(object)), "", &has).expect("a profile").profile;
        assert_eq!(p.id, profile, "{object}");
    }
    let p = lib.get("apc-ups").expect("it ships");
    assert_eq!(
        p.checks["load"].metric, "ups_load",
        "the rest is from the one below"
    );
}

#[test]
fn a_broken_profile_does_not_take_others_down() {
    let own = |source| Own {
        source,
        hidden: false,
    };
    let clash = "format: 1\nid: fortigate\nname: X";
    let (lib, broken) = Library::with_own([own(SYSTEM_TWO), own(clash), own("[1]"), own(MAKER)]);
    assert!(lib.get("example-two").is_some() && lib.get("example-switch").is_some());
    let ids: Vec<&str> = broken.iter().map(|b| b.id.as_str()).collect();
    assert_eq!(ids, ["fortigate", ""]);
    assert!(lib.get("fortigate").is_some_and(|p| p.name == "FortiGate"));

    // The one that the other builds on is of a newer Sentinel.
    let newer = MAKER.replace("format: 1", "format: 2");
    let (lib, broken) = Library::with_own([own(SYSTEM_TWO), own(&newer)]);
    assert!(lib.get("example-two").is_none() && lib.get(GENERIC).is_some());
    assert_eq!(broken.len(), 2);
    assert!(broken[1].error.contains("example-switch"));

    // Hidden ones are there, but no device gets them.
    let (lib, _) = Library::with_own([Own {
        source: MAKER,
        hidden: true,
    }]);
    let device = oid("1.3.6.1.4.1.32473.1.2");
    assert!(lib.is_hidden("example-switch") && lib.get("example-switch").is_some());
    assert_eq!(
        lib.pick(Some(&device), "", &[]).map(|p| p.profile.id.as_str()),
        Some(GENERIC)
    );
}

#[test]
fn a_server_gets_the_profile_of_its_system() -> Result<(), ProfileError> {
    let shipped = Library::new([])?;
    let linux = shipped.pick_agent(AgentOs::Linux).map(|p| p.id.as_str());
    assert_eq!(linux, Some("linux"));
    let windows = shipped.pick_agent(AgentOs::Windows).map(|p| p.id.as_str());
    assert_eq!(windows, Some("windows"));
    // One of people's own comes first.
    let own = "format: 1\nid: our-servers\nname: Our servers\nextends: linux\nmatch: [{ agent: linux }]\nchecks: { processor: { thresholds: { high: { warning: 70, critical: 80 } } } }\n";
    let both = Library::new([own])?;
    let mine = both.pick_agent(AgentOs::Linux);
    assert_eq!(mine.map(|p| p.id.as_str()), Some("our-servers"));
    assert!(mine.is_some_and(|p| p.checks.contains_key("memory")));
    // And no device gets it.
    let device = both.pick(None, "Linux web-01 6.12", &[]);
    assert_eq!(device.map(|p| p.profile.id.as_str()), Some("generic"));
    Ok(())
}
