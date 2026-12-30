//! Messages between agent and server: what is taken, and above all what is
//! not. Anybody can send the server bytes.

use sentinel_core::agent::frame::{
    FrameError, Header, KeyPair, MAX_CONTENT, MAX_FRAME, PublicKey, Stamp, Unverified, open_answer, seal,
    seal_answer,
};
use sentinel_core::agent::logs::Log;
use sentinel_core::agent::messages::*;
use sentinel_core::agent::token::InstallToken;

type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

const STAMP: Stamp = Stamp {
    run: 7,
    number: 41,
    time: 1_798_000_000_000,
};

const WAIT: Wait = Wait {
    settings: 3,
    seconds: HOLD_SECONDS,
};

fn agent() -> KeyPair {
    KeyPair::from_secret(&[1; 32])
}

fn server() -> KeyPair {
    KeyPair::from_secret(&[2; 32])
}

fn enroll() -> Enroll {
    Enroll {
        token: Some("example-token".into()),
        version: "0.1.0".into(),
        copied: false,
        program: None,
        update_failed: None,
        machine: Machine {
            hostname: "app-01".into(),
            os: Os::Linux,
            os_name: "Debian GNU/Linux 13 (trixie)".into(),
            kernel: "6.12.0".into(),
            arch: "x86_64".into(),
            uuid: Some("00000000-0000-4000-8000-000000000001".into()),
            macs: vec![[2, 0, 0, 0, 0, 1]],
            address: Some([10, 20, 4, 11].into()),
        },
    }
}

fn report(values: usize) -> Report {
    let value = |n: usize| Value {
        metric: "disk_used_percent".into(),
        instance: format!("/data/{n}"),
        is: Is::Number(n as f64 / 7.0),
    };
    let mut report = Report {
        at: STAMP.time,
        values: (0..values).map(value).collect(),
        minute: vec![Average {
            metric: "cpu_pct".into(),
            instance: String::new(),
            average: 12.5,
            highest: Some(80.0),
        }],
        agent: Own {
            cpu_percent: 0.3,
            memory_bytes: 9_000_000,
            waiting: 0,
        },
    };
    report.values.push(Value {
        metric: "unit_state".into(),
        instance: "example.service".into(),
        is: Is::Text("failed".into()),
    });
    report
}

fn sealed<A: Ask>(message: &A) -> std::result::Result<Vec<u8>, FrameError> {
    seal(&agent(), &server().public(), STAMP, message)
}

fn read<A: Ask>(frame: &[u8]) -> std::result::Result<A, FrameError> {
    Unverified::parse(frame)?.verify(&server().public())?.read()
}

#[test]
fn what_an_agent_sends_arrives() -> Result {
    let frame = sealed(&enroll())?;
    let claims = *Unverified::parse(&frame)?.claims();
    assert_eq!(claims.sender, agent().public());
    assert_eq!((claims.run, claims.number, claims.time), (7, 41, STAMP.time));
    assert_eq!(read::<Enroll>(&frame)?, enroll());

    // A small one goes as it is, a large one packed.
    assert_eq!(read::<Report>(&sealed(&report(0))?)?, report(0));
    let large = sealed(&report(500))?;
    assert!(large.len() < serde_json::to_vec(&report(500))?.len() / 3);
    assert_eq!(read::<Report>(&large)?, report(500));

    let late = Late {
        reports: vec![report(3), report(2)],
    };
    assert_eq!(read::<Late>(&sealed(&late)?)?, late);
    assert_eq!(read::<Wait>(&sealed(&WAIT)?)?.settings, 3);
    Ok(())
}

/// Agents of this version are out there: these bytes must stay readable.
#[test]
fn the_format_stays_as_it_is() -> Result {
    let frame = sealed(&WAIT)?;
    assert_eq!(&frame[..8], b"SNTL\x01\x04\x00\x00");
    assert_eq!(&frame[8..40], &agent().public().0);
    assert_eq!(&frame[40..48], &7_u64.to_be_bytes());
    assert_eq!(&frame[48..56], &41_u64.to_be_bytes());
    assert_eq!(&frame[56..64], &STAMP.time.to_be_bytes());
    assert_eq!(&frame[64..frame.len() - 64], br#"{"settings":3}"#);
    let signature: String = frame[frame.len() - 64..]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    assert_eq!(
        signature,
        "fba84aa4246d46e0e2724247607f22c83b961122e434e8b6d4f71a7e6471221003bc44cb7622057518f21ea9103c98fb3df7841a0a5693596482cffcf29a2a0b"
    );
    Ok(())
}

#[test]
fn a_changed_byte_anywhere_is_noticed() -> Result {
    for frame in [sealed(&enroll())?, sealed(&report(100))?] {
        for at in 0..frame.len() {
            let mut changed = frame.clone();
            changed[at] ^= 1;
            let refused = Unverified::parse(&changed)
                .and_then(|f| f.verify(&server().public()))
                .err();
            assert!(refused.is_some(), "byte {at}");
        }
        for length in 0..frame.len() {
            let cut = Unverified::parse(&frame[..length]).and_then(|f| f.verify(&server().public()));
            assert!(cut.is_err(), "cut to {length}");
        }
    }
    Ok(())
}

#[test]
fn a_report_for_one_server_means_nothing_to_another() -> Result {
    let frame = sealed(&enroll())?;
    let other = KeyPair::from_secret(&[3; 32]).public();
    let refused = Unverified::parse(&frame)?.verify(&other).err();
    assert_eq!(refused, Some(FrameError::Signature));
    Ok(())
}

#[test]
fn a_message_is_read_only_as_what_it_is() -> Result {
    let frame = sealed(&report(1))?;
    assert_eq!(read::<Late>(&frame), Err(FrameError::Kind));
    assert_eq!(read::<Enroll>(&frame), Err(FrameError::Kind));
    Ok(())
}

#[test]
fn another_protocol_is_named_before_anything_else() -> Result {
    let mut frame = sealed(&enroll())?;
    for protocol in [0, 2, 255] {
        frame[4] = protocol;
        assert_eq!(
            Unverified::parse(&frame).err(),
            Some(FrameError::Protocol(protocol))
        );
        assert_eq!(
            Unverified::parse(&frame[..5]).err(),
            Some(FrameError::Protocol(protocol))
        );
    }
    Ok(())
}

#[test]
fn a_key_that_fits_every_message_is_refused() -> Result {
    // The neutral point as key and signature passes a lax check of anything.
    let mut frame = sealed(&enroll())?;
    let end = frame.len();
    frame[8..40].fill(0);
    frame[8] = 1;
    frame[end - 64..].fill(0);
    frame[end - 64] = 1;
    assert_eq!(read::<Enroll>(&frame), Err(FrameError::Signature));
    Ok(())
}

// --- Answers ---

fn asked() -> Result<Header> {
    let frame = sealed(&report(1))?;
    Ok(*Unverified::parse(&frame)?.claims())
}

fn taken() -> Answer<Taken> {
    Answer::Ok(Taken {
        late: Pace {
            reports: 10,
            seconds: 5,
        },
    })
}

#[test]
fn the_agent_reads_the_answer_to_its_message() -> Result {
    let frame = seal_answer::<Report>(&server(), &asked()?, STAMP.time + 250, &taken())?;
    let (header, answer) = open_answer::<Report>(&frame, &server().public(), &asked()?)?;
    assert_eq!(answer, taken());
    assert_eq!(header.time, STAMP.time + 250);
    Ok(())
}

#[test]
fn an_answer_of_anyone_else_is_refused() -> Result {
    // Someone in between answers with a key of their own,
    let in_between = KeyPair::from_secret(&[9; 32]);
    let frame = seal_answer::<Report>(&in_between, &asked()?, 0, &taken())?;
    let refused = open_answer::<Report>(&frame, &server().public(), &asked()?).err();
    assert_eq!(refused, Some(FrameError::Signature));

    // or puts the server's name on it,
    let mut named = frame.clone();
    named[8..40].copy_from_slice(&server().public().0);
    let refused = open_answer::<Report>(&named, &server().public(), &asked()?).err();
    assert_eq!(refused, Some(FrameError::Signature));

    // or passes on what the server told another agent.
    let other = Header {
        sender: KeyPair::from_secret(&[8; 32]).public(),
        ..asked()?
    };
    let frame = seal_answer::<Report>(&server(), &other, 0, &taken())?;
    let refused = open_answer::<Report>(&frame, &server().public(), &asked()?).err();
    assert_eq!(refused, Some(FrameError::Signature));
    Ok(())
}

#[test]
fn an_earlier_answer_is_refused() -> Result {
    let frame = seal_answer::<Report>(&server(), &asked()?, 0, &taken())?;
    for now in [
        Header {
            number: 42,
            ..asked()?
        },
        Header { run: 8, ..asked()? },
    ] {
        let refused = open_answer::<Report>(&frame, &server().public(), &now).err();
        assert_eq!(refused, Some(FrameError::OtherAnswer));
    }
    // An answer is no message of an agent, and a message no answer.
    assert_eq!(
        Unverified::parse(&frame)?
            .verify(&agent().public())?
            .read::<Report>(),
        Err(FrameError::Kind)
    );
    let mirrored = seal(&server(), &agent().public(), STAMP, &report(1))?;
    let refused = open_answer::<Report>(&mirrored, &server().public(), &asked()?).err();
    assert_eq!(refused, Some(FrameError::Kind));
    Ok(())
}

// --- Older and newer ---

#[test]
fn a_newer_server_does_not_confuse_an_older_agent() -> Result {
    let answer: Answer<ToDo> = serde_json::from_str(
        r#"{"answer":"ok","color":"blue","instructions":[
            {"id":1,"seconds":30,"do":"check_now","soon":true},
            {"id":2,"seconds":30,"do":"make_coffee","cups":2}]}"#,
    )?;
    let Answer::Ok(todo) = answer else {
        return Err("not ok".into());
    };
    assert_eq!(todo.settings, None);
    let what: Vec<_> = todo.instructions.iter().map(|i| (i.id, &i.what)).collect();
    assert_eq!(what, [(1, &What::CheckNow), (2, &What::Unknown)]);

    let done: Done = serde_json::from_str(r#"{"id":2,"outcome":"tomorrow","at":9}"#)?;
    assert_eq!(done.outcome, Outcome::Cannot);
    let leave: Leave = serde_json::from_str(r#"{"why":"bored"}"#)?;
    assert_eq!(leave.why, Why::Stopped);
    let wait: Wait = serde_json::from_str(r#"{"settings":3}"#)?;
    assert_eq!(wait, WAIT);

    let odd: Answer<ToDo> = serde_json::from_str(r#"{"answer":"maybe","when":"tomorrow"}"#)?;
    assert_eq!(odd, Answer::Unknown);
    let refused: Answer<ToDo> = serde_json::from_str(r#"{"answer":"refused","reason":"too_blue"}"#)?;
    assert_eq!(
        refused,
        Answer::Refused {
            reason: Refusal::Unknown,
            last_number: None
        }
    );
    Ok(())
}

#[test]
fn every_answer_survives_the_way() -> Result {
    let settings = Settings {
        version: u64::MAX,
        report_seconds: 30,
        files: vec!["/srv/backup/*.dump".to_owned()],
        programs: vec!["nginx".to_owned()],
        logs: vec![Log {
            path: "/var/log/app.log".to_owned(),
            warning: vec!["error".to_owned()],
            critical: Vec::new(),
            ignore: vec!["0 errors".to_owned()],
        }],
    };
    let answers = [
        Answer::Ok(ToDo {
            settings: Some(settings),
            instructions: vec![Instruction {
                id: u64::MAX,
                seconds: 30,
                what: What::CheckNow,
            }],
        }),
        Answer::Ok(ToDo::default()),
        Answer::Waiting {
            seconds: 60,
            reason: None,
        },
        Answer::Later { seconds: 5 },
        Answer::Refused {
            reason: Refusal::OldNumber,
            last_number: Some(u64::MAX),
        },
    ];
    for answer in answers {
        let text = serde_json::to_string(&answer)?;
        assert_eq!(serde_json::from_str::<Answer<ToDo>>(&text)?, answer, "{text}");
    }
    Ok(())
}

// --- Limits ---

#[test]
fn what_is_over_a_limit_is_not_sent() {
    let refused = |r: &Report| matches!(sealed(r), Err(FrameError::Content(_)));
    assert!(refused(&report(MAX_VALUES)));
    let mut odd = report(1);
    odd.values[0].is = Is::Number(f64::NAN);
    assert!(refused(&odd));
    let mut long = report(1);
    long.values[1].is = Is::Text("é".repeat(MAX_TEXT));
    assert!(!refused(&long));
    long.values[1].is = Is::Text("é".repeat(MAX_TEXT + 1));
    assert!(refused(&long));
    let late = Late {
        reports: vec![report(0); MAX_LATE + 1],
    };
    assert!(matches!(sealed(&late), Err(FrameError::Content(_))));
}

#[test]
fn an_agent_does_not_take_odd_settings_from_its_server() -> Result {
    let text = r#"{"answer":"ok","settings":{"version":1,"report_seconds":0}}"#;
    let answer: Answer<ToDo> = serde_json::from_str(text)?;
    assert!(answer.check().is_err());
    assert!(Answer::<ToDo>::Later { seconds: 0 }.check().is_err());
    assert!(
        Answer::<ToDo>::Waiting {
            seconds: u32::MAX,
            reason: None
        }
        .check()
        .is_err()
    );
    let endless = Instruction {
        id: 1,
        seconds: MAX_JOB_SECONDS + 1,
        what: What::CheckNow,
    };
    let to_do = ToDo {
        settings: None,
        instructions: vec![endless],
    };
    assert!(to_do.check().is_err());
    let long = Outcome::Done {
        text: "x".repeat(MAX_RESULT + 1),
    };
    assert!(Done { id: 1, outcome: long }.check().is_err());
    let forever = Wait {
        seconds: u32::MAX,
        ..WAIT
    };
    assert_eq!(forever.hold(), HOLD_SECONDS);
    Ok(())
}

/// Signs content that `seal` would not make, as a hostile agent could.
fn forged(kind: u8, packed: bool, content: &[u8]) -> Vec<u8> {
    use ed25519_dalek::{Signer, SigningKey};
    let mut frame = b"SNTL\x01".to_vec();
    frame.extend_from_slice(&[kind, u8::from(packed), 0]);
    frame.extend_from_slice(&agent().public().0);
    frame.extend_from_slice(&[0; 24]);
    frame.extend_from_slice(content);
    let signed = [
        b"sentinel agent protocol\0".as_slice(),
        &server().public().0,
        &frame,
    ]
    .concat();
    let signature = SigningKey::from_bytes(&[1; 32]).sign(&signed);
    frame.extend_from_slice(&signature.to_bytes());
    frame
}

fn deflated(content: &[u8]) -> std::io::Result<Vec<u8>> {
    use std::io::Write;
    let mut packer = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::best());
    packer.write_all(content)?;
    packer.finish()
}

#[test]
fn a_small_message_that_unpacks_to_a_huge_one_is_stopped() -> Result {
    let bomb = deflated(&vec![b' '; MAX_CONTENT * 8])?;
    assert!(bomb.len() < 200_000);
    assert_eq!(
        read::<Report>(&forged(Report::KIND, true, &bomb)),
        Err(FrameError::TooLarge)
    );
    assert_eq!(
        Unverified::parse(&vec![0; MAX_FRAME + 1]).err(),
        Some(FrameError::TooLarge)
    );
    Ok(())
}

#[test]
fn a_hostile_agent_gets_an_error_and_nothing_else() -> Result {
    let nested = "[".repeat(100_000);
    let contents: [&[u8]; 8] = [
        b"",
        b"null",
        b"{}",
        nested.as_bytes(),
        br#"{"at":1e999,"values":[],"agent":{"cpu_percent":0,"memory_bytes":0}}"#,
        br#"{"at":1,"values":[{"metric":"a","is":1e999}],"agent":{"cpu_percent":0,"memory_bytes":0}}"#,
        br#"{"at":1,"values":[{"metric":"a","is":[1]}],"agent":{"cpu_percent":0,"memory_bytes":0}}"#,
        b"\xff\xfe",
    ];
    for content in contents {
        for packed in [false, true] {
            let refused = read::<Report>(&forged(Report::KIND, packed, content));
            assert!(matches!(refused, Err(FrameError::Content(_))), "{refused:?}");
        }
    }
    Ok(())
}

/// Random changes to good messages, signed afterwards, so that they reach the
/// part that reads the content. The seed is fixed: a failure comes back.
#[test]
fn random_content_never_panics() -> Result {
    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    let mut random = move |below: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % below.max(1) as u64) as usize
    };
    let good = [
        (Enroll::KIND, serde_json::to_vec(&enroll())?),
        (Report::KIND, serde_json::to_vec(&report(3))?),
        (Late::KIND, br#"{"reports":[]}"#.to_vec()),
        (Wait::KIND, br#"{"settings":3}"#.to_vec()),
        (Done::KIND, br#"{"id":3,"outcome":"done","text":"ok"}"#.to_vec()),
    ];
    let words: [&[u8]; 8] = [b"null", b"{", b"]", b"\"", b"-1", b"1e308", b"\\u0000", b","];
    let mut read_well = 0;
    for turn in 0..20_000 {
        let (kind, content) = &good[turn % good.len()];
        let mut content = content.clone();
        for _ in 0..=random(4) {
            let at = random(content.len());
            match random(4) {
                0 => content[at] = random(256) as u8,
                1 => drop(content.splice(at..at, words[random(words.len())].iter().copied())),
                2 => drop(content.drain(at..(at + random(8)).min(content.len()))),
                _ => content.truncate(at.max(1)),
            }
            if content.is_empty() {
                content.push(b'{');
            }
        }
        // Signing takes most of the time, and the tests above cover it.
        read_well += usize::from(match *kind {
            Enroll::KIND => fine::<Enroll>(&content),
            Report::KIND => fine::<Report>(&content),
            Late::KIND => fine::<Late>(&content),
            Done::KIND => fine::<Done>(&content),
            _ => fine::<Wait>(&content),
        });
        fine::<Answer<ToDo>>(&content);
        if turn % 40 == 0 {
            let packed = random(2) == 0;
            let _ = read::<Report>(&forged(*kind, packed, &content));
            // And without any signature: whole frames of nonsense.
            let mut frame = forged(*kind, packed, &content);
            let at = random(frame.len());
            frame[at] = random(256) as u8;
            let _ = read::<Enroll>(&frame);
        }
    }
    assert!(
        read_well > 100,
        "only {read_well} were read: too wild to test much"
    );
    Ok(())
}

fn fine<M: Message>(content: &[u8]) -> bool {
    serde_json::from_slice::<M>(content).is_ok_and(|m| m.check().is_ok())
}

// --- Keys ---

#[test]
fn a_key_can_be_written_down_and_says_nothing_of_its_secret() -> Result {
    let pair = KeyPair::generate()?;
    let text = pair.public().to_string();
    assert_eq!(text.len(), 43);
    assert_eq!(text.parse::<PublicKey>()?, pair.public());
    assert!("too-short".parse::<PublicKey>().is_err());
    assert_eq!(KeyPair::from_secret(&pair.secret()).public(), pair.public());
    assert_ne!(KeyPair::generate()?.public(), pair.public());
    assert_eq!(format!("{pair:?}"), format!("KeyPair({text})"));
    Ok(())
}

#[test]
fn an_install_token_brings_the_servers_key() -> Result {
    let server = KeyPair::generate()?.public();
    let token = InstallToken::generate(server)?;
    let text = token.text();
    assert!(text.starts_with("snta_"));
    // One end of a line pasted along does not matter.
    let read: InstallToken = format!(" {}\n", *text).parse()?;
    assert!(read == token && read.server == server);
    assert!(!format!("{token:?}").contains(&text[5..20]));
    assert_ne!(*InstallToken::generate(server)?.text(), *text);

    let cut = &text[..text.len() - 1];
    for wrong in [
        "",
        "snta_",
        cut,
        &text[5..],
        "sntl_abc",
        &format!("{}AAAA", *text),
    ] {
        assert!(wrong.parse::<InstallToken>().is_err(), "{wrong}");
    }
    Ok(())
}
