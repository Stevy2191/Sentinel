//! Signs in to pretend devices.

use std::time::{Duration, Instant};

use sentinel_simdevice::ssh::{configs, host_key};
use sentinel_simdevice::{Cli, ServingSsh, serve_ssh};
use sentinel_ssh::reach::{Heard, Reach, Way};
use sentinel_ssh::{
    Answer, Device, HostKey, Limits, Login, SshError, System, hello, identity, public_key, reach, read_config,
};

fn limits() -> Limits {
    Limits {
        sign_in: Duration::from_secs(10),
        silence: Duration::from_secs(3),
        whole: Duration::from_secs(20),
        bytes: 1024 * 1024,
    }
}

fn at(on: &ServingSsh) -> Device<'static> {
    Device {
        to: on.addr,
        known: None,
        old_encryption: false,
        limits: limits(),
    }
}

fn login() -> Login {
    Login::password("sentinel", "example-password")
}

async fn on(device: Cli) -> anyhow::Result<ServingSsh> {
    serve_ssh(device, host_key(false)?).await
}

async fn reads(device: Cli, login: &Login, system: System, text: &str) -> anyhow::Result<Vec<String>> {
    let on = on(device).await?;
    let answer = read_config(&at(&on), login, system).await;
    assert_eq!(answer.got?, text.trim_end_matches('\n'));
    assert!(
        answer
            .key
            .is_some_and(|k| k.kind == "ssh-ed25519" && k.fingerprint.starts_with("SHA256:"))
    );
    Ok(on.seen().typed)
}

#[tokio::test]
async fn a_cisco_switch() -> anyhow::Result<()> {
    let typed = reads(Cli::cisco(), &login(), System::CiscoIos, configs::CISCO_IOS).await?;
    assert_eq!(
        typed[..3],
        ["terminal length 0", "show privilege", "show running-config"]
    );
    // With an enable password.
    let device = Cli {
        level: 1,
        enable: Some("example-enable".to_owned()),
        ..Cli::cisco()
    };
    reads(
        device.clone(),
        &login().enable("example-enable"),
        System::CiscoIos,
        configs::CISCO_IOS,
    )
    .await?;
    let on = on(device).await?;
    let wrong = read_config(&at(&on), &login().enable("no"), System::CiscoIos).await;
    assert!(matches!(wrong.got, Err(SshError::Enable(_))), "{:?}", wrong.got);
    Ok(())
}

#[tokio::test]
async fn a_cisco_user_that_only_reads() -> anyhow::Result<()> {
    let device = Cli {
        level: 3,
        full: true,
        ..Cli::cisco()
    };
    let typed = reads(device.clone(), &login(), System::CiscoIos, configs::CISCO_IOS).await?;
    assert!(
        typed.iter().any(|t| t == "show running-config view full"),
        "{typed:?}"
    );
    // Without the right, it says so and what is missing.
    let on = on(Cli {
        full: false,
        ..device
    })
    .await?;
    let got = read_config(&at(&on), &login(), System::CiscoIos).await.got;
    assert!(matches!(got, Err(SshError::NotAllowed(_))), "{got:?}");
    Ok(())
}

#[tokio::test]
async fn the_other_makers() -> anyhow::Result<()> {
    let typed = reads(Cli::fortigate(), &login(), System::FortiGate, configs::FORTIGATE).await?;
    assert_eq!(typed[0], "show");
    reads(
        Cli::fortiswitch(),
        &login(),
        System::FortiSwitch,
        configs::FORTISWITCH,
    )
    .await?;
    reads(
        Cli::edgeswitch(),
        &login(),
        System::EdgeSwitch,
        configs::EDGESWITCH,
    )
    .await?;
    let device = Cli {
        enable: Some("example-enable".to_owned()),
        ..Cli::edgeswitch()
    };
    reads(
        device,
        &login().enable("example-enable"),
        System::EdgeSwitch,
        configs::EDGESWITCH,
    )
    .await?;
    Ok(())
}

#[tokio::test]
async fn a_switch_with_old_encryption() -> anyhow::Result<()> {
    let device = Cli {
        old: true,
        ..Cli::cisco()
    };
    let on = serve_ssh(device, host_key(true)?).await?;
    let no = read_config(&at(&on), &login(), System::CiscoIos).await.got;
    assert!(
        matches!(&no, Err(SshError::OldEncryption(what)) if what.contains("sha1")),
        "{no:?}"
    );
    assert_eq!(on.seen().passwords, 0);
    let allowed = Device {
        old_encryption: true,
        ..at(&on)
    };
    let answer = read_config(&allowed, &login(), System::CiscoIos).await;
    assert_eq!(answer.got?, configs::CISCO_IOS.trim_end());
    assert_eq!(answer.key.map(|k| k.kind).as_deref(), Some("ssh-rsa"));
    Ok(())
}

#[tokio::test]
async fn another_key_gets_no_password() -> anyhow::Result<()> {
    let on = on(Cli::cisco()).await?;
    let Answer { key: Some(key), got } = hello(&at(&on), &login()).await else {
        panic!("no key")
    };
    assert_eq!(got?, "acc-sw-01");
    assert_eq!(on.seen().passwords, 1);
    let same = Device {
        known: Some(&key),
        ..at(&on)
    };
    hello(&same, &login()).await.got?;
    let other = HostKey {
        fingerprint: "SHA256:another".to_owned(),
        ..key.clone()
    };
    let changed = hello(
        &Device {
            known: Some(&other),
            ..at(&on)
        },
        &login(),
    )
    .await;
    assert!(matches!(changed.got, Err(SshError::KeyChanged(now)) if *now == key));
    assert_eq!(on.seen().passwords, 2);
    Ok(())
}

/// Who a device is can be asked without a sign-in.
#[tokio::test]
async fn a_device_says_who_it_is() -> anyhow::Result<()> {
    let on = on(Cli::cisco()).await?;
    let key = identity(&at(&on)).await?;
    assert_eq!(on.seen().passwords, 0);
    assert_eq!(hello(&at(&on), &login()).await.key, Some(key));
    let nobody = Device {
        to: "127.0.0.1:1".parse()?,
        ..at(&on)
    };
    assert!(identity(&nobody).await.is_err());
    Ok(())
}

#[tokio::test]
async fn ways_to_sign_in() -> anyhow::Result<()> {
    // It asks for the password as a question.
    let questions = on(Cli {
        questions: true,
        ..Cli::cisco()
    })
    .await?;
    hello(&at(&questions), &login()).await.got?;
    // Wrong password, once.
    let on = on(Cli::cisco()).await?;
    let got = hello(&at(&on), &Login::password("sentinel", "wrong")).await.got;
    assert!(matches!(got, Err(SshError::Refused("password"))), "{got:?}");
    assert_eq!(on.seen().passwords, 1);
    // A key, of both kinds, and a device that takes none.
    for old in [false, true] {
        let mine = host_key(old)?.to_openssh(Default::default())?;
        let key = Login::key("sentinel", &mine);
        let public = public_key(&mine.to_string().into())?;
        let takes = serve_ssh(
            Cli {
                key: Some(public),
                ..Cli::cisco()
            },
            host_key(false)?,
        )
        .await?;
        hello(&at(&takes), &key).await.got?;
        let got = hello(&at(&on), &key).await.got;
        assert!(matches!(got, Err(SshError::WrongKind("key"))), "{got:?}");
    }
    let got = hello(&at(&on), &Login::key("sentinel", "no key")).await.got;
    assert!(matches!(got, Err(SshError::BadKey(_))), "{got:?}");
    Ok(())
}

#[tokio::test]
async fn half_a_configuration_is_none() -> anyhow::Result<()> {
    let cut = on(Cli {
        cut: Some(40),
        ..Cli::cisco()
    })
    .await?;
    let got = read_config(&at(&cut), &login(), System::CiscoIos).await.got;
    assert!(matches!(got, Err(SshError::Broken(_))), "{got:?}");
    // It ends, but not where it should.
    let half = configs::CISCO_IOS.lines().take(40).collect::<Vec<_>>().join("\n");
    let half = on(Cli {
        config: half,
        ..Cli::cisco()
    })
    .await?;
    let got = read_config(&at(&half), &login(), System::CiscoIos).await.got;
    assert!(matches!(got, Err(SshError::Incomplete(_))), "{got:?}");
    // What a limited user sees ends like a whole one.
    let little = on(Cli {
        config: "Building configuration...\n!\ninterface Vlan1\n!\nend".to_owned(),
        ..Cli::cisco()
    })
    .await?;
    let got = read_config(&at(&little), &login(), System::CiscoIos).await.got;
    assert!(matches!(got, Err(SshError::NotAllowed(_))), "{got:?}");
    // The wrong system.
    let forti = on(Cli::fortigate()).await?;
    assert!(
        read_config(&at(&forti), &login(), System::CiscoIos)
            .await
            .got
            .is_err()
    );
    Ok(())
}

#[tokio::test]
async fn devices_that_misbehave() -> anyhow::Result<()> {
    let began = Instant::now();
    let mute = on(Cli {
        mute: true,
        ..Cli::cisco()
    })
    .await?;
    let got = read_config(&at(&mute), &login(), System::CiscoIos).await.got;
    assert!(matches!(got, Err(SshError::Timeout)), "{got:?}");
    let endless = on(Cli {
        config: "x"
            .repeat(1000)
            .lines()
            .cycle()
            .take(2000)
            .fold(String::new(), |s, l| s + l + "\n"),
        ..Cli::cisco()
    })
    .await?;
    let got = read_config(&at(&endless), &login(), System::CiscoIos).await.got;
    assert!(matches!(got, Err(SshError::TooMuch)), "{got:?}");
    // A welcome text that looks like a prompt.
    let welcome = on(Cli {
        welcome: "Welcome!\nRules >\nNo games #\n".to_owned(),
        ..Cli::cisco()
    })
    .await?;
    assert_eq!(hello(&at(&welcome), &login()).await.got?, "acc-sw-01");
    // Nobody there, and somebody else.
    let gone = Device {
        to: ([127, 0, 0, 1], 9).into(),
        ..at(&mute)
    };
    assert!(matches!(
        hello(&gone, &login()).await.got,
        Err(SshError::Unreachable(_))
    ));
    let web = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let other = Device {
        to: web.local_addr()?,
        ..at(&mute)
    };
    tokio::spawn(async move {
        while let Ok((mut s, _)) = web.accept().await {
            let _ = tokio::io::AsyncWriteExt::write_all(&mut s, b"HTTP/1.1 400 Bad Request\r\n\r\n").await;
        }
    });
    let got = hello(&other, &login()).await.got;
    assert!(matches!(got, Err(SshError::Unreachable(_))), "{got:?}");
    assert!(began.elapsed() < Duration::from_secs(20));
    Ok(())
}

async fn reaches(device: Cli, system: System, what: Reach, to: [u8; 4]) -> anyhow::Result<Vec<Heard>> {
    let on = on(device).await?;
    let way = Way {
        to: to.into(),
        from: Some([10, 20, 0, 2].into()),
    };
    let mut heard = Vec::new();
    let answer = reach(&at(&on), &login(), system, what, way, |h| match h {
        Heard::Said(_) => {}
        h => heard.push(h),
    })
    .await;
    answer.got?;
    Ok(heard)
}

#[tokio::test]
async fn devices_ping_and_trace() -> anyhow::Result<()> {
    let ping = Reach::Ping {
        count: 2,
        every: Duration::from_millis(10),
    };
    for (device, system, ms) in [
        (Cli::cisco(), System::CiscoIos, 4.0),
        (Cli::fortigate(), System::FortiGate, 0.3),
        (Cli::edgeswitch(), System::EdgeSwitch, 5.278),
    ] {
        let got = reaches(device.clone(), system, ping, [10, 20, 0, 5]).await?;
        assert_eq!(got, [Heard::Ping(Some(ms)), Heard::Ping(Some(ms))], "{system:?}");
        let got = reaches(device.clone(), system, ping, [10, 99, 0, 5]).await?;
        assert_eq!(got, [Heard::Ping(None), Heard::Ping(None)], "{system:?}");
        let got = reaches(device.clone(), system, Reach::Trace, [10, 20, 9, 5]).await?;
        let Some(Heard::Steps(steps)) = got.last() else {
            anyhow::bail!("no steps from {system:?}");
        };
        assert_eq!(steps.len(), 2, "{system:?}");
        assert_eq!(steps[1].addresses, [std::net::Ipv4Addr::new(10, 20, 9, 5)]);
        assert_eq!(steps[1].times_ms, [Some(8.0), None, Some(8.0)]);
    }
    // One that only traces from where it likes.
    let old = Cli {
        plain_trace: true,
        ..Cli::cisco()
    };
    let e = reaches(old, System::CiscoIos, Reach::Trace, [10, 20, 9, 5]).await;
    assert!(e.is_err_and(|e| e.to_string().contains("choose themselves")));
    Ok(())
}
