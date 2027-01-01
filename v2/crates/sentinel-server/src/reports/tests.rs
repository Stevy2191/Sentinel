use std::collections::BTreeMap;

use sentinel_report::{Block, Document};
use sentinel_store::reports::{CutOff, Entry, Incident, Told};
use sentinel_store::uptime::Watch;

use super::setup::{Every, Note, Part, Period, Show, incident_parts};
use super::*;

fn part(id: &str, kind: &str) -> Part {
    Part {
        id: id.to_owned(),
        kind: kind.to_owned(),
        title: kind.to_owned(),
        on: true,
        new_page: false,
        most: None,
        order: None,
        show: None,
        per: None,
        target: None,
        text: None,
        without: Vec::new(),
        notes: Vec::new(),
        added: Vec::new(),
        value: None,
    }
}

fn basis(kind: Kind, parts: Vec<Part>) -> Basis {
    Basis {
        kind,
        zone: "America/Chicago".to_owned(),
        parts,
        look: Look::default(),
        covers: Covers {
            folders: Vec::new(),
            groups: Vec::new(),
            tags: Vec::new(),
            severity: "high".to_owned(),
            only_down: false,
            outside: true,
            downtime: false,
            minutes: 0,
        },
        compare: true,
        span: None,
        within: None,
    }
}

fn clock() -> Clock {
    Clock::new("America/Chicago").unwrap()
}

fn at(t: &str) -> i64 {
    clock().read(t).unwrap()
}

fn incident(id: i64, host: &str, site: &str, from: &str, to: Option<&str>) -> Incident {
    Incident {
        id,
        host_id: id,
        host: host.to_owned(),
        folder_id: 1,
        site: Some(site.to_owned()),
        severity: "disaster".to_owned(),
        from: at(from),
        to: to.map(at),
        down: true,
        ..Incident::default()
    }
}

fn block<'a>(d: &'a Document, id: &str) -> &'a Block {
    &d.sections.iter().find(|s| s.id == id).unwrap().blocks[0]
}

fn rows(b: &Block) -> Vec<Vec<String>> {
    match b {
        Block::Table { rows, .. } => rows
            .iter()
            .map(|r| r.iter().map(|c| c.text.clone()).collect())
            .collect(),
        other => panic!("no table: {other:?}"),
    }
}

fn words(b: &Block) -> &str {
    match b {
        Block::Words { text } | Block::Nothing { text } => text,
        other => panic!("no words: {other:?}"),
    }
}

fn december(parts: Vec<Part>, f: &period::Facts) -> Document {
    let span = Span::of(
        &Period::Last { last: Every::Month },
        clock().day(at("2027-01-01T07:00")),
    )
    .unwrap();
    let frame = period::Frame::default();
    period::build(&basis(Kind::Period, parts), span, &clock(), f, frame)
}

fn facts() -> period::Facts {
    period::Facts {
        now: at("2027-01-01T07:00"),
        incidents: vec![
            incident(
                1,
                "core-sw-01",
                "HQ",
                "2026-11-10T08:00",
                Some("2026-11-10T09:00"),
            ),
            // Half of it is in each month.
            incident(2, "fw-02", "Annex", "2026-11-30T23:00", Some("2026-12-01T01:00")),
            incident(
                3,
                "core-sw-01",
                "HQ",
                "2026-12-09T13:00",
                Some("2026-12-09T17:30"),
            ),
            Incident {
                down: false,
                cause: Some("capacity".to_owned()),
                acked_at: Some(at("2026-12-20T10:10")),
                ..incident(4, "nas-01", "HQ", "2026-12-20T10:00", None)
            },
        ],
        places: "all sites".to_owned(),
        ..period::Facts::default()
    }
}

#[test]
fn an_incident_counts_where_it_was_open_with_the_time_there() {
    let d = december(
        vec![part("a", "figures"), part("b", "by_site"), part("c", "trend")],
        &facts(),
    );
    assert_eq!(d.subtitle, "December 2026 · all sites · High and Disaster");
    let Block::Figures { items } = block(&d, "a") else {
        panic!()
    };
    let shown: Vec<(&str, &str)> = items
        .iter()
        .map(|f| (f.value.as_str(), f.note.as_str()))
        .collect();
    assert_eq!(shown[0], ("3", "November: 2 · 1 still open"));
    // One hour of the night and the outage; the full disk is no outage.
    assert_eq!(shown[1], ("5 h 30 min", "November: 2 h"));
    assert_eq!(shown[2], ("10 min", "average"));
    let Block::Bars { items } = block(&d, "b") else {
        panic!()
    };
    let shown: Vec<(&str, &str)> = items
        .iter()
        .map(|b| (b.label.as_str(), b.shown.as_str()))
        .collect();
    assert_eq!(
        shown,
        [("HQ", "4 h 30 min · 2 incidents"), ("Annex", "1 h · 1 incident")]
    );
    let Block::Columns { items } = block(&d, "c") else {
        panic!()
    };
    assert_eq!(
        items.last().map(|b| (b.label.as_str(), b.shown.as_str())),
        Some(("Dec", "3"))
    );
}

#[test]
fn a_report_writes_its_own_summary_until_somebody_does() {
    let d = december(vec![part("a", "summary")], &facts());
    assert_eq!(
        words(block(&d, "a")),
        "There were 3 incidents, 1 more than in the time before. Outages lasted 5 h 30 min in all. \
         The longest: core-sw-01 is down at HQ, 4 h 30 min. One is still open."
    );
    let quiet = december(
        vec![part("a", "summary"), part("b", "incidents")],
        &period::Facts::default(),
    );
    assert!(words(block(&quiet, "a")).starts_with("There were no incidents"));
    assert_eq!(words(block(&quiet, "b")), "No incidents.");
}

#[test]
fn months_before_sentinel_are_not_quiet_ones() {
    let f = period::Facts {
        since: at("2026-11-20T00:00"),
        ..facts()
    };
    let d = december(
        vec![part("a", "figures"), part("b", "summary"), part("c", "trend")],
        &f,
    );
    let Block::Figures { items } = block(&d, "a") else {
        panic!()
    };
    assert_eq!(items[0].note, "1 still open");
    assert!(words(block(&d, "b")).starts_with("There were 3 incidents. "));
    let Block::Columns { items } = block(&d, "c") else {
        panic!()
    };
    let months: Vec<&str> = items.iter().map(|b| b.label.as_str()).collect();
    assert_eq!(months, ["Nov", "Dec"]);
}

#[test]
fn a_short_list_adds_up_to_the_same() {
    let mut f = facts();
    for (n, site) in ["A", "B", "C"].into_iter().enumerate() {
        let id = 10 + i64::try_from(n).unwrap();
        f.incidents.push(incident(
            id,
            "ap-01",
            site,
            "2026-12-02T08:00",
            Some("2026-12-02T08:05"),
        ));
    }
    let p = Part {
        most: Some(3),
        show: Some(Show::Table),
        ..part("a", "by_site")
    };
    let table = rows(block(&december(vec![p], &f), "a"));
    let first: Vec<(&str, &str)> = table.iter().map(|r| (r[0].as_str(), r[1].as_str())).collect();
    assert_eq!(first, [("HQ", "2"), ("Annex", "1"), ("3 more", "3")]);
}

#[test]
fn availability_never_says_100_after_an_outage() {
    let watch = |host: &str, site: &str, down, from: &str, to: &str| Watch {
        host_id: 1,
        host: host.to_owned(),
        site: Some(site.to_owned()),
        down,
        from: at(from) as f64,
        to: at(to) as f64,
    };
    let f = period::Facts {
        watch: vec![
            watch("core-sw-01", "HQ", false, "2026-12-01T00:00", "2027-01-01T00:00"),
            watch("core-sw-01", "HQ", true, "2026-12-09T13:00", "2026-12-09T13:02"),
            watch("fw-02", "Annex", false, "2026-12-16T00:00", "2027-01-01T00:00"),
            watch("fw-02", "Annex", true, "2026-12-20T00:00", "2026-12-20T12:00"),
        ],
        ..facts()
    };
    let p = Part {
        target: Some(99.9),
        ..part("a", "availability")
    };
    let d = december(vec![p], &f);
    let Block::Days { items, from, to } = block(&d, "a") else {
        panic!()
    };
    assert_eq!((from.as_str(), to.as_str()), ("Dec 1", "Dec 31"));
    let annex = &items[0];
    assert_eq!((annex.shown.as_str(), annex.missed), ("96.87 %", true));
    assert_eq!(annex.days, format!("{}uuuud{}", "n".repeat(15), "u".repeat(11)));
    assert_eq!((items[1].shown.as_str(), items[1].missed), ("99.99 %", false));
    assert_eq!(items[1].days.find('s'), Some(8));
    assert_eq!(period::percent(99.999), "99.99 %");
    assert_eq!(period::percent(100.0), "100 %");
}

/// The report as people get to see it.
fn made(b: &Basis, f: &incident::Facts, frame: period::Frame) -> Document {
    let words = frame.words.clone();
    let (mut d, keys) = incident::build(b, &clock(), f, frame);
    changes::apply(&mut d, &b.parts, &words, keys);
    // Spaces that never break read like others here.
    let text = serde_json::to_string(&d).unwrap().replace('\u{a0}', " ");
    serde_json::from_str(&text).unwrap()
}

fn outage() -> incident::Facts {
    let entry = |id, when: &str, kind: &str, text: &str| Entry {
        id,
        problem_id: 1,
        at: at(when),
        kind: kind.to_owned(),
        actor: (kind != "opened" && kind != "closed").then(|| "J. Rivera".to_owned()),
        text: text.to_owned(),
        detail: serde_json::json!({}),
    };
    let told = |who: &str, channel: &str, kind: &str, when: &str, sent| Told {
        problem_id: 1,
        at: at(when),
        kind: kind.to_owned(),
        who: who.to_owned(),
        channel: channel.to_owned(),
        sent,
    };
    incident::Facts {
        now: at("2026-12-10T08:00"),
        problems: vec![Incident {
            acked_at: Some(at("2026-12-09T13:52")),
            acked_by: Some("J. Rivera".to_owned()),
            cause: Some("provider".to_owned()),
            ..incident(1, "fw-01", "HQ", "2026-12-09T13:48", Some("2026-12-09T14:36"))
        }],
        cut_off: vec![CutOff {
            problem_id: 1,
            host_id: 7,
            host: "core-sw-01".to_owned(),
            folder_id: 2,
        }],
        sites: [(7, "Annex".to_owned())].into(),
        kinds: [(7, "Access switch".to_owned())].into(),
        entries: vec![
            entry(1, "2026-12-09T13:48", "opened", ""),
            entry(2, "2026-12-09T13:52", "acknowledged", "On it"),
            entry(
                3,
                "2026-12-09T14:10",
                "comment",
                "The provider has a cut <b>cable</b>",
            ),
            entry(4, "2026-12-09T14:36", "closed", ""),
        ],
        told: vec![
            told("J. Rivera", "Email", "problem", "2026-12-09T13:49", true),
            told("A. Morgan", "Email", "problem", "2026-12-09T13:49", true),
            told("A. Morgan", "SMS", "problem", "2026-12-09T13:49", false),
        ],
        ..incident::Facts::default()
    }
}

#[test]
fn an_incident_report_tells_what_happened() {
    let mut parts = incident_parts();
    let timeline = parts.iter_mut().find(|p| p.kind == "timeline").unwrap();
    timeline.without = vec!["e2".to_owned()];
    timeline.notes = vec![Note {
        at: "2026-12-09T14:20".to_owned(),
        text: "Calls moved to cell phones".to_owned(),
    }];
    let (b, f) = (basis(Kind::Incident, parts), outage());
    let d = made(&b, &f, period::Frame::default());
    assert_eq!(d.subtitle, "Incident report · Wednesday, December 9, 2026");
    let Block::Figures { items } = block(&d, "p1") else {
        panic!()
    };
    let shown: Vec<(&str, &str)> = items
        .iter()
        .map(|f| (f.value.as_str(), f.note.as_str()))
        .collect();
    assert_eq!(
        shown,
        [
            ("48 min", "1:48 PM to 2:36 PM"),
            ("4 min", "J. Rivera"),
            ("1", "1 access switch"),
            ("Disaster", "")
        ]
    );
    assert_eq!(
        words(block(&d, "p2")),
        "fw-01 at HQ stopped answering on December 9 at 1:48 PM. Because of it, 1 other device could not be \
         reached. It was over after 48 min."
    );
    assert_eq!(words(block(&d, "p3")), "Internet or phone provider.");
    let lines = rows(block(&d, "p6"));
    let text: Vec<&str> = lines.iter().map(|r| r[1].as_str()).collect();
    assert_eq!(
        text,
        [
            "fw-01 stopped answering; 1 device behind it could not be reached",
            "Told: A. Morgan and J. Rivera (Email)",
            "The provider has a cut <b>cable</b>",
            "Calls moved to cell phones",
            "Over"
        ]
    );
    // What is left out can still be chosen again.
    assert_eq!(incident::lines(&b, &clock(), &f).len(), 6);
    let told = rows(block(&d, "p7"));
    assert_eq!(told[0][2], "Email, SMS (did not arrive)");
}

#[test]
fn words_of_people_win_and_empty_ones_leave_the_paper() {
    let b = basis(Kind::Incident, incident_parts());
    let written = BTreeMap::from([
        ("p2".to_owned(), "A cable was cut.".to_owned()),
        ("p3".to_owned(), String::new()),
    ]);
    let frame = period::Frame {
        words: written,
        ..period::Frame::default()
    };
    let d = made(&b, &outage(), frame);
    assert_eq!(words(block(&d, "p2")), "A cable was cut.");
    let paper = trimmed(d);
    assert!(paper.sections.iter().all(|s| s.id != "p3"));
}

#[test]
fn a_file_has_a_name_that_every_system_takes() {
    assert_eq!(
        file_name("HQ: what/went \"wrong\"?", "Dec 9, 2026", Format::Pdf),
        "HQ what went wrong , Dec 9, 2026.pdf"
    );
}

#[test]
fn a_person_with_a_site_sees_reports_about_that_site_only() {
    let own = Scope::Folders {
        roots: vec![2],
        visible: [2, 3].into(),
    };
    assert!(sees(&own, Some(&[2, 3])));
    assert!(!sees(&own, Some(&[2, 4])));
    assert!(!sees(&own, None));
    assert!(sees(&Scope::All, None));
}

/// Toner that runs out, as a printer at HQ would tell it: the rule was saved
/// on the third day, and the severity went down by hand later.
fn toner() -> incident::Facts {
    const DAY: i64 = 86_400;
    let began = at("2026-12-25T18:45");
    let entry = |id, at: i64, kind: &str, text: &str, detail| Entry {
        id,
        problem_id: 1,
        at,
        kind: kind.to_owned(),
        actor: None,
        text: text.to_owned(),
        detail,
    };
    let said = |v: i64| format!("Black toner: {v} %, WARN at 10 % or less.");
    let change = |from: &str, to: &str| serde_json::json!({"from": from, "to": to});
    incident::Facts {
        now: began + 6 * DAY,
        problems: vec![Incident {
            service: "Black toner".to_owned(),
            output: said(4),
            severity: "information".to_owned(),
            kind: "snmp".to_owned(),
            metric: "supply_pct".to_owned(),
            down: false,
            ..incident(1, "printer-01", "HQ", "2026-12-25T18:45", None)
        }],
        kinds: [(1, "Printer".to_owned())].into(),
        entries: vec![
            entry(
                1,
                began,
                "opened",
                &said(9),
                serde_json::json!({"severity": "warning"}),
            ),
            entry(
                2,
                began + 2 * DAY,
                "severity",
                &said(7),
                change("warning", "disaster"),
            ),
            entry(
                3,
                began + 2 * DAY + 5,
                "severity",
                &said(7),
                change("disaster", "average"),
            ),
            entry(
                4,
                began + 5 * DAY,
                "severity",
                &said(5),
                change("average", "information"),
            ),
        ],
        online: [(1, true)].into(),
        chart: Some(incident::Chart {
            name: "Black toner, printer-01".to_owned(),
            unit: "%".to_owned(),
            from: began - 6 * DAY,
            to: began + 6 * DAY,
            points: (-6..=6)
                .map(|d| (began + d * DAY, (9 - d.max(-3)) as f64))
                .collect(),
            of: Some(1),
            before: (-25..=0).map(|d| (began + d * DAY, (9 - d) as f64)).collect(),
        }),
        ..incident::Facts::default()
    }
}

#[test]
fn a_report_about_a_value_says_how_far_it_went_and_why() {
    let (b, mut f) = (basis(Kind::Incident, incident_parts()), toner());
    f.problems[0].host_id = 1;
    let d = made(&b, &f, period::Frame::default());
    assert_eq!(
        words(block(&d, "p2")),
        "Black toner on printer-01 at HQ fell below its limit of 10 % on December 25 at 6:45 PM, to 9 %. \
         It is at 3 % now. The printer stayed online. It has lasted 6 d so far."
    );
    assert_eq!(
        words(block(&d, "p3")),
        "What Sentinel saw:\n- It went down little by little: from 34 % on November 30 to 9 % on December 25.\n\
         Likely, but not certain:\n- Normal use: it is used up, nothing is broken."
    );
    let Block::Figures { items } = block(&d, "p1") else {
        panic!()
    };
    let shown: Vec<[&str; 3]> = items.iter().map(|i| [&*i.label, &*i.value, &*i.note]).collect();
    assert_eq!(shown[1], ["Lowest", "3 %", "limit 10 %"]);
    assert_eq!(shown[3], ["Highest severity", "Disaster", "now Information"]);
    let Block::Line {
        label, limits, top, ..
    } = block(&d, "p5")
    else {
        panic!()
    };
    assert_eq!(
        label,
        "Black toner, printer-01, in %. The dashed line is the limit, 10 %. The marked part is the incident."
    );
    assert_eq!((limits.len(), limits[0].at, *top), (1, 10.0, 15.0));
    let lines = rows(block(&d, "p6"));
    let text: Vec<&str> = lines.iter().map(|r| r[1].as_str()).collect();
    assert_eq!(
        text,
        [
            "Black toner on printer-01 fell below its limit of 10 %, to 9 %",
            "Severity changed from Warning to Average, at 7 %",
            "Severity changed from Average to Information, at 5 %",
        ]
    );
    // Nothing is left to do: paper does without that part.
    assert!(d.sections.iter().any(|s| s.kind == "follow_ups"));
    assert!(trimmed(d).sections.iter().all(|s| s.kind != "follow_ups"));
    assert_eq!(story::heading(&f.problems[0]), "printer-01: Black toner is low");

    // A person knows better than a guess; what was seen stays.
    f.problems[0].cause = Some("capacity".to_owned());
    let d = made(&b, &f, period::Frame::default());
    let cause = words(block(&d, "p3")).to_owned();
    assert!(
        cause.starts_with("Full or overloaded.\nWhat Sentinel saw:"),
        "{cause}"
    );
    assert!(!cause.contains("Likely"), "{cause}");
}

#[test]
fn every_kind_of_incident_says_what_it_was() {
    let day = "2026-12-09T13:48";
    let of = |service: &str, kind: &str, metric: &str, output: &str, down| Incident {
        service: service.to_owned(),
        kind: kind.to_owned(),
        metric: metric.to_owned(),
        output: output.to_owned(),
        down,
        ..incident(1, "srv-01", "HQ", day, Some("2026-12-09T14:36"))
    };
    let said = |p: Incident, add: fn(&mut incident::Facts)| {
        let mut f = incident::Facts {
            now: at("2026-12-10T08:00"),
            problems: vec![p],
            ..incident::Facts::default()
        };
        f.problems[0].host_id = 1;
        add(&mut f);
        let d = made(
            &basis(Kind::Incident, incident_parts()),
            &f,
            period::Frame::default(),
        );
        let first = words(block(&d, "p2"))
            .split(" It was over")
            .next()
            .unwrap_or_default()
            .to_owned();
        (first, words(block(&d, "p3")).replace('\n', " "))
    };
    let when = "on December 9 at 1:48 PM";
    let none = |_: &mut incident::Facts| {};

    let (what, why) = said(of("", "", "", "No answer from 10.20.1.5 to 5 pings", true), none);
    assert_eq!(what, format!("srv-01 at HQ stopped answering {when}."));
    assert_eq!(why, "The cause is not known.");
    // It had restarted; the others tell of the power.
    let (_, why) = said(of("", "", "", "No answer", true), |f| {
        f.started = Some(at("2026-12-09T14:33"));
        f.around = vec![Incident {
            output: "On battery, 40 % charged, 12 min left.".to_owned(),
            metric: "power_source".to_owned(),
            service: "Power".to_owned(),
            ..incident(2, "ups-01", "HQ", "2026-12-09T13:47", None)
        }];
    });
    assert_eq!(
        why,
        "What Sentinel saw: - ups-01 ran on battery at about the same time. - srv-01 started again on Dec 9, 2:33 PM. \
         Likely, but not certain: - The power failed at HQ."
    );
    let (_, why) = said(of("", "", "", "No answer", true), |f| {
        f.started = Some(at("2026-11-02T09:00"));
    });
    assert!(
        why.contains("srv-01 ran all the time: it last started on Nov 2, 9:00 AM."),
        "{why}"
    );
    assert!(
        why.ends_with("The connection to it failed, not the device itself."),
        "{why}"
    );
    let (_, why) = said(of("", "", "", "No answer", true), |f| {
        f.planned = vec![sentinel_store::reports::Planned {
            from: at("2026-12-09T13:30"),
            to: at("2026-12-09T15:00"),
            reason: "New firmware".to_owned(),
            author: "J. Rivera".to_owned(),
            targets: String::new(),
        }];
        f.roots = vec![incident(9, "core-sw-01", "HQ", "2026-12-09T13:47", None)];
    });
    assert!(
        why.contains("It came from another problem: core-sw-01 stopped answering (since Dec 9, 1:47 PM)."),
        "{why}"
    );
    assert!(why.contains("3:00 PM: New firmware (J. Rivera)."), "{why}");

    let (what, why) = said(of("Interface 0/26", "snmp", "", "The port is down.", true), none);
    assert_eq!(what, format!("Interface 0/26 on srv-01 at HQ went down {when}."));
    assert!(why.contains("The port lost its link."), "{why}");
    let (what, why) = said(
        of(
            "Power",
            "snmp",
            "power_source",
            "On battery, 40 % charged, 12 min left.",
            false,
        ),
        none,
    );
    assert_eq!(
        what,
        format!("srv-01 at HQ lost its power and ran on battery {when}: 40 % charged, 12 min left.")
    );
    assert!(why.contains("got no power from the wall"), "{why}");
    let (what, _) = said(
        of(
            "Ping",
            "icmp",
            "",
            "WARNING: Round trip 150 ms (limit 100 ms). 5 of 5 answered.",
            false,
        ),
        none,
    );
    assert_eq!(
        what,
        format!("The round trip to srv-01 at HQ rose above its limit of 100 ms {when}, to 150 ms.")
    );
    let (what, why) = said(
        of(
            "Mail",
            "tcp",
            "",
            "CRITICAL: Port 25 refused the connection.",
            true,
        ),
        |f| {
            f.online = [(1, true)].into();
        },
    );
    assert_eq!(
        what,
        format!(
            "Mail on srv-01 at HQ stopped working {when}: Port 25 refused the connection. srv-01 stayed online."
        )
    );
    assert!(
        why.ends_with("The service did not run, while the device itself did."),
        "{why}"
    );
    let (what, why) = said(
        of(
            "Website",
            "http",
            "",
            "CRITICAL: HTTP 503 in 20 ms, but the expected status is 200.",
            true,
        ),
        none,
    );
    assert!(
        what.ends_with(": HTTP 503 in 20 ms, but the expected status is 200."),
        "{what}"
    );
    assert!(why.contains("the error HTTP 503"), "{why}");
    let (what, _) = said(
        of(
            "Certificate",
            "tls",
            "",
            "WARNING: Certificate for www.example.org expires in 12 days (2026-12-21), issued by R11, TLS 1.3 (limit 30 days).",
            false,
        ),
        none,
    );
    assert!(
        what.starts_with("Certificate on srv-01 at HQ reached its limit of 30 days on December 9 at 1:48 PM: Certificate for www.example.org expires in 12 days"),
        "{what}"
    );
    let (what, _) = said(
        of(
            "Disk C:",
            "agent",
            "storage_pct",
            "96 %, CRIT at 95 %, full in about 2 days",
            false,
        ),
        none,
    );
    assert_eq!(
        what,
        format!("Disk C: on srv-01 at HQ rose above its limit of 95 % {when}, to 96 %.")
    );
}
