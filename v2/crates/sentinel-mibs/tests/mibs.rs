//! Reading the files that ship, those of vendors, and bad ones.

use std::fmt::Write as _;
use std::io::Write as _;
use std::sync::Arc;
use std::time::{Duration, Instant};

use sentinel_mibs::{Kind, Limits, Mibs, Text, Unpacked, modules_in, shipped, text, unpack};

const VENDOR: &str = r#"
-- EXAMPLE-OLD DEFINITIONS ::= BEGIN is only a comment
EXAMPLE-POWER-MIB DEFINITIONS ::= BEGIN
IMPORTS
    MODULE-IDENTITY, OBJECT-TYPE, NOTIFICATION-TYPE, Integer32, enterprises
        FROM SNMPv2-SMI
    exampleProducts FROM EXAMPLE-PRODUCTS-MIB
    DisplayString FROM SNMPv2-TC;

examplePower MODULE-IDENTITY
    LAST-UPDATED "202612240000Z" ORGANIZATION "Example" CONTACT-INFO "Example"
    DESCRIPTION "Says NOT-A-MIB DEFINITIONS ::= BEGIN in a text."
    ::= { enterprises 99999 }

exLoad OBJECT-TYPE
    SYNTAX INTEGER (0..100)
    UNITS "percent"
    MAX-ACCESS read-only
    STATUS current
    DESCRIPTION "How much
        is used."
    ::= { examplePower 1 }

exState OBJECT-TYPE
    SYNTAX INTEGER { normal(1), onBattery(2) }
    MAX-ACCESS read-only
    STATUS current
    DESCRIPTION "How it is."
    ::= { examplePower 2 }

exFanTable OBJECT-TYPE
    SYNTAX SEQUENCE OF ExFanEntry
    MAX-ACCESS not-accessible
    STATUS current
    DESCRIPTION "Fans."
    ::= { examplePower 3 }
exFanEntry OBJECT-TYPE
    SYNTAX ExFanEntry
    MAX-ACCESS not-accessible
    STATUS current
    DESCRIPTION "A fan."
    INDEX { exFanIndex }
    ::= { exFanTable 1 }
ExFanEntry ::= SEQUENCE { exFanIndex Integer32, exFanName DisplayString }
exFanIndex OBJECT-TYPE
    SYNTAX Integer32 (1..10)
    MAX-ACCESS not-accessible
    STATUS current
    DESCRIPTION "Which."
    ::= { exFanEntry 1 }
exFanName OBJECT-TYPE
    SYNTAX DisplayString
    MAX-ACCESS read-only
    STATUS current
    DESCRIPTION "Its name."
    ::= { exFanEntry 2 }

exLost OBJECT-TYPE
    SYNTAX Integer32
    MAX-ACCESS read-only
    STATUS current
    DESCRIPTION "Below something in a file that is not there."
    ::= { exampleProducts 7 }

exOnBattery NOTIFICATION-TYPE
    OBJECTS { exState }
    STATUS current
    DESCRIPTION "The power is out."
    ::= { examplePower 0 1 }
END
"#;

fn file(name: &str, content: &str) -> Text {
    Text {
        file: name.to_owned(),
        modules: modules_in(content).expect("a MIB"),
        text: Arc::from(content),
    }
}

#[test]
fn what_ships_can_be_read() {
    let mibs = Mibs::read(&[]).expect("reads");
    let all = mibs.modules();
    for m in &all {
        assert!(m.shipped, "{m:?}");
        assert_eq!(m.missing, [""; 0], "{m:?}");
        let serious: Vec<_> = mibs
            .problems(std::slice::from_ref(&m.name))
            .into_iter()
            .filter(|p| p.serious)
            .collect();
        assert_eq!(serious, [], "{}", m.name);
    }
    let of = |name: &str| all.iter().find(|m| m.name == name).expect("there");
    assert_eq!((of("IF-MIB").values, of("IF-MIB").traps), (53, 2));
    assert!(shipped("IF-MIB") && shipped("SNMPv2-SMI") && !shipped("EXAMPLE-POWER-MIB"));

    let number = mibs.number("IF-MIB::ifDescr.7").expect("known");
    assert_eq!(number, [1, 3, 6, 1, 2, 1, 2, 2, 1, 2, 7]);
    assert_eq!(mibs.name(&number).to_string(), "IF-MIB::ifDescr.7");
    assert_eq!(
        mibs.name(&[1, 3, 6, 1, 4, 1, 99999, 5]).to_string(),
        "SNMPv2-SMI::enterprises.99999.5"
    );
    let status = mibs.number("ifOperStatus.7").expect("known");
    assert_eq!(mibs.show_number(&status, 2).as_deref(), Some("down (2)"));
    let mac = mibs.number("ifPhysAddress.7").expect("known");
    assert_eq!(
        mibs.show_bytes(&mac, &[0, 0x1a, 0x2b, 3, 4, 5]).as_deref(),
        Some("00:1a:2b:03:04:05")
    );

    let charge = mibs.entry(&mibs.number("upsEstimatedChargeRemaining").expect("known"));
    let charge = charge.expect("there");
    assert_eq!((charge.kind, charge.units.as_str()), (Kind::Value, "percent"));
    let found = mibs.search("upsbattery", 5);
    assert_eq!(found.len(), 5);
    assert_eq!(found[0].name, "upsBattery");
    let top: Vec<String> = mibs.children(&[]).into_iter().map(|e| e.name).collect();
    assert_eq!(top, ["0", "iso"]);
}

#[test]
fn a_vendors_file() {
    let vendor = file("power.mib", VENDOR);
    assert_eq!(vendor.modules, ["EXAMPLE-POWER-MIB"]);
    // Whatever people add, what ships stays as it is.
    let fake = VENDOR.replace("EXAMPLE-POWER-MIB", "IF-MIB");
    let mibs = Mibs::read(&[vendor, file("if.mib", &fake)]).expect("reads");
    let all = mibs.modules();
    let m = all.iter().find(|m| m.name == "EXAMPLE-POWER-MIB").expect("there");
    assert_eq!((m.shipped, m.values, m.traps), (false, 3, 1));
    assert_eq!(m.missing, ["EXAMPLE-PRODUCTS-MIB"]);
    assert_eq!(all.iter().find(|m| m.name == "IF-MIB").expect("there").values, 53);

    let (values, traps) = mibs.of_module("EXAMPLE-POWER-MIB");
    let names: Vec<(&str, &str)> = values.iter().map(|v| (v.oid.as_str(), v.name.as_str())).collect();
    // The one without a place is not among them.
    assert_eq!(
        names,
        [
            ("1.3.6.1.4.1.99999.1", "exLoad"),
            ("1.3.6.1.4.1.99999.2", "exState"),
            ("1.3.6.1.4.1.99999.3.1.2", "exFanName")
        ]
    );
    assert_eq!(values[0].units, "percent");
    assert_eq!(values[0].description, "How much\nis used.");
    assert_eq!(
        values[1].words,
        [(1, "normal".to_owned()), (2, "onBattery".to_owned())]
    );
    assert_eq!(values[2].index, ["exFanIndex"]);
    assert_eq!(
        (traps[0].name.as_str(), traps[0].kind),
        ("exOnBattery", Kind::Trap)
    );

    let problems = mibs.problems(&["EXAMPLE-POWER-MIB".to_owned()]);
    assert!(problems.iter().any(|p| p.line.is_some()), "{problems:?}");
}

#[test]
fn a_bad_line_is_pointed_at() {
    let bad = VENDOR.replace("    ::= { examplePower 1 }", "    ::= examplePower 1 }");
    let line = bad
        .lines()
        .position(|l| l.contains("::= examplePower 1 }"))
        .expect("there")
        + 1;
    let mibs = Mibs::read(&[file("power.mib", &bad)]).expect("reads");
    let problems = mibs.problems(&["EXAMPLE-POWER-MIB".to_owned()]);
    let at: Vec<usize> = problems
        .iter()
        .filter(|p| p.serious)
        .filter_map(|p| p.line)
        .map(|l| l as usize)
        .collect();
    assert!(at.contains(&line), "{line}: {problems:?}");
    // The rest of the file is of use.
    assert!(mibs.number("exState").is_some());
}

#[test]
fn what_is_no_mib() {
    for bad in ["", "Hello", "DEFINITIONS ::= BEGIN", "see \"A-MIB DEFINITIONS\""] {
        assert!(modules_in(bad).is_err(), "{bad}");
    }
    assert!(text(b"PK\x03\x04\0\0").is_err());
    // Old files are Latin-1.
    assert_eq!(text(b"-- M\xfcller").expect("text"), "-- M\u{fc}ller");
    assert_eq!(text(b"\xef\xbb\xbfA").expect("text"), "A");
    let two = "A-MIB DEFINITIONS ::= BEGIN END\nB-MIB { iso 3 } DEFINITIONS ::= BEGIN END";
    assert_eq!(modules_in(two).expect("two"), ["A-MIB", "B-MIB"]);
}

/// Whoever may add files must not be able to stop the server with one.
#[test]
fn files_made_to_break_the_reader() {
    let head = "X-MIB DEFINITIONS ::= BEGIN\nIMPORTS enterprises, OBJECT-TYPE FROM SNMPv2-SMI;\n";
    assert!(modules_in(&format!("{head}a ::= {}", "{".repeat(5000))).is_err());
    let mut cases = Vec::new();
    let refused = |c: &str| assert!(modules_in(c).is_err());
    // Long chains, forward and backward.
    for back in [false, true] {
        let mut numbers = head.to_owned();
        let mut types = head.to_owned();
        for i in 0..19_000 {
            let (a, b) = if back {
                (19_000 - i, 18_999 - i)
            } else {
                (i + 1, i)
            };
            writeln!(numbers, "n{a} OBJECT IDENTIFIER ::= {{ n{b} 1 }}").expect("writes");
            writeln!(types, "T{a} ::= T{b} (0..5)").expect("writes");
        }
        numbers.push_str("n0 OBJECT IDENTIFIER ::= { enterprises 1 }\nEND");
        types.push_str("T0 ::= INTEGER\nEND");
        refused(&numbers);
        cases.push(types);
    }
    // Circles.
    refused(&format!(
        "{head}a OBJECT IDENTIFIER ::= {{ b 1 }}\nb OBJECT IDENTIFIER ::= {{ a 1 }}\nEND"
    ));
    cases.push(format!("{head}A ::= B\nB ::= A\nEND"));
    // Not finished.
    cases.push(format!(
        "{head}a OBJECT-TYPE SYNTAX INTEGER {{ {}",
        "x(1), ".repeat(50_000)
    ));
    refused(&format!(
        "{head}a OBJECT IDENTIFIER ::= {{ enterprises {} }}\nEND",
        "1 ".repeat(50_000)
    ));
    cases.push(format!("{head}{}", "a OBJECT-TYPE ".repeat(20_000)));
    cases.push(format!(
        "{head}x OBJECT-TYPE DESCRIPTION \"{}",
        "( { ".repeat(100_000)
    ));
    for (i, c) in cases.iter().enumerate() {
        let start = Instant::now();
        let mibs = Mibs::read(&[file("x.mib", c)]).expect("reads");
        mibs.modules();
        mibs.problems(&["X-MIB".to_owned()]);
        mibs.search("n1", 10);
        println!("case {i}: {:?}", start.elapsed());
        assert!(start.elapsed() < Duration::from_secs(20), "case {i}");
    }
}

#[test]
fn zips() {
    let limits = Limits {
        files: 3,
        file: 1 << 20,
        total: 3 << 20,
    };
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let deflate = zip::write::SimpleFileOptions::default();
    for (name, content) in [
        ("mibs/../../a.mib", "A".to_owned()),
        ("__MACOSX/._a.mib", "junk".to_owned()),
        ("mibs/.DS_Store", "junk".to_owned()),
        ("big.mib", "0".repeat(50 << 20)),
        ("b.mib", "B".to_owned()),
    ] {
        zip.start_file(name, deflate).expect("starts");
        zip.write_all(content.as_bytes()).expect("writes");
    }
    let zip = zip.finish().expect("done").into_inner();
    let mut out = Unpacked::default();
    unpack("all.zip", zip.clone(), limits, &mut out);
    unpack("c.txt", b"C".to_vec(), limits, &mut out);
    let names: Vec<&str> = out.files.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, ["a.mib", "b.mib", "c.txt"]);
    assert_eq!(
        out.refused,
        [("big.mib".to_owned(), "Larger than 1 MB.".to_owned())]
    );
    unpack("d.txt", b"D".to_vec(), limits, &mut out);
    assert_eq!(out.refused.len(), 2);
    let mut out = Unpacked::default();
    unpack("half.zip", zip[..200].to_vec(), limits, &mut out);
    assert_eq!(
        out.refused,
        [("half.zip".to_owned(), "The zip cannot be opened.".to_owned())]
    );
}

#[test]
fn garbled_files_do_not_stop_the_reader() {
    use sentinel_simdevice::nonsense::{Dice, garble, rounds};
    let ups =
        include_str!("../ietf/UPS-MIB.txt").replacen("UPS-MIB DEFINITIONS", "MY-UPS-MIB DEFINITIONS", 1);
    let entity = include_str!("../ietf/ENTITY-MIB.txt").replacen("ENTITY-MIB DEF", "MY-ENTITY-MIB DEF", 1);
    let start = Instant::now();
    let mut read = 0;
    for seed in 0..rounds(150) {
        let mut dice = Dice::new(seed);
        let mut bytes = [VENDOR, &ups, &entity][dice.below(3)].as_bytes().to_vec();
        garble(&mut bytes, &mut dice);
        let Ok(t) = text(&bytes) else { continue };
        let Ok(modules) = modules_in(&t) else { continue };
        let new = Text {
            file: "x.mib".to_owned(),
            modules: modules.clone(),
            text: t.into(),
        };
        // It may be refused as a whole, but not take the reader down.
        let Ok(mibs) = Mibs::read(&[new]) else { continue };
        read += 1;
        mibs.problems(&modules);
        for m in &modules {
            for e in mibs.of_module(m).0 {
                let oid: Vec<u32> = e.oid.split('.').filter_map(|a| a.parse().ok()).collect();
                mibs.children(&oid);
                mibs.show_number(&oid, i64::MIN);
                mibs.show_bytes(&oid, &[0xff; 40]);
                mibs.show_bytes(&oid, &[]);
            }
        }
    }
    assert!(read > rounds(75), "{read}");
    assert!(
        start.elapsed() < Duration::from_secs(120),
        "{:?}",
        start.elapsed()
    );
}

#[test]
fn garbled_zips_do_not_stop_the_reader() {
    use sentinel_simdevice::nonsense::{Dice, garble, rounds};
    let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for name in ["a.mib", "b.mib"] {
        w.start_file(name, zip::write::SimpleFileOptions::default())
            .expect("a file");
        w.write_all(VENDOR.as_bytes()).expect("its content");
    }
    let good = w.finish().expect("a zip").into_inner();
    let limits = Limits {
        files: 5,
        file: 1 << 20,
        total: 1 << 20,
    };
    for seed in 0..rounds(2_000) {
        let mut dice = Dice::new(seed);
        let mut bytes = good.clone();
        garble(&mut bytes, &mut dice);
        let mut out = Unpacked::default();
        unpack("x.zip", bytes, limits, &mut out);
        let total: usize = out.files.iter().map(|(_, f)| f.len()).sum();
        assert!(out.files.len() <= limits.files && total <= limits.total);
    }
}
