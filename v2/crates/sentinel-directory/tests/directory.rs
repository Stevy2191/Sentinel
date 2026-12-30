//! Against a pretend Active Directory, over real LDAPS.

use sentinel_directory::{Config, Connection, Directory, Error, Kind, OutOfUse, PasswordAnswer};
use sentinel_simdevice::directory::{ServingDirectory, World, serve_directory};

fn directory(at: &ServingDirectory) -> Directory {
    with(at, |_| {}).expect("a directory")
}

fn with(at: &ServingDirectory, change: impl FnOnce(&mut Config)) -> Result<Directory, Error> {
    let mut config = Config {
        servers: vec![at.server.clone()],
        account: "svc-sentinel".to_owned(),
        password: "look-only".to_owned().into(),
        ca: Some(at.ca.clone()),
    };
    change(&mut config);
    Directory::new(config)
}

async fn start() -> anyhow::Result<(ServingDirectory, Directory, Connection)> {
    let at = serve_directory(World::example()).await?;
    let d = directory(&at);
    let c = d.connect().await?;
    Ok((at, d, c))
}

#[tokio::test]
async fn people_by_every_name_they_have() -> anyhow::Result<()> {
    let (at, _d, mut c) = start().await?;
    assert_eq!(c.domain(), "example.org");
    at.world().of("kosei").principal = Some("kofi@other.example".to_owned());
    for (typed, who) in [
        ("amorgan", Some("Alex Morgan")),
        (" AMorgan ", Some("Alex Morgan")),
        (r"EXAMPLE\amorgan", Some("Alex Morgan")),
        ("amorgan@example.org", Some("Alex Morgan")),
        ("kofi@other.example", Some("Kofi Osei")),
        ("kosei@example.org", Some("Kofi Osei")),
        ("kosei@other.example", None),
        ("nobody", None),
        ("", None),
        ("*", None),
        ("amorgan)(cn=*", None),
        ("a*", None),
        // A group is nobody.
        ("Sentinel-Admins", None),
    ] {
        let found = c.person(typed).await?;
        assert_eq!(found.as_ref().map(|p| p.name.as_str()), who, "{typed:?}");
    }
    Ok(())
}

#[tokio::test]
async fn passwords() -> anyhow::Result<()> {
    let (at, d, mut c) = start().await?;
    let alex = c.person("amorgan").await?.expect("Alex");
    let ask = async |p: &str| d.check_password(&c, &alex, &p.to_owned().into()).await;
    assert_eq!(ask("amorgan-password").await?, PasswordAnswer::Right);
    assert_eq!(ask("something else").await?, PasswordAnswer::Wrong);
    // Never even asked: the directory would say yes.
    let tries = at.world().tries.len();
    assert_eq!(ask("").await?, PasswordAnswer::Wrong);
    assert_eq!(at.world().tries.len(), tries);
    for (data, answer) in [
        ("773", PasswordAnswer::MustChange),
        ("532", PasswordAnswer::MustChange),
        ("775", PasswordAnswer::Locked),
    ] {
        at.world().of("amorgan").trouble = Some(data);
        assert_eq!(ask("amorgan-password").await?, answer);
        assert_eq!(ask("wrong").await?, PasswordAnswer::Wrong);
    }
    Ok(())
}

#[tokio::test]
async fn groups_in_groups() -> anyhow::Result<()> {
    let (at, _d, mut c) = start().await?;
    let group = async |c: &mut Connection, name: &str| -> anyhow::Result<_> {
        let found = c.find(name).await?;
        Ok(found.into_iter().find(|e| e.account == name).expect("the group"))
    };
    let network = group(&mut c, "Sentinel-Network").await?;
    let jordan = c.person("jrivera").await?.expect("Jordan");
    let alex = c.person("amorgan").await?.expect("Alex");
    assert!(c.is_in(&jordan, &network).await?, "through Network Team");
    assert!(!c.is_in(&alex, &network).await?);
    // A circle ends.
    at.world().of("Sentinel-Network").groups = vec!["Network Team".to_owned()];
    assert_eq!(c.members(&network, 10).await?.len(), 1);

    // The primary group, which memberOf leaves out.
    let viewers = group(&mut c, "Sentinel-Viewers").await?;
    at.world().of("kosei").primary = viewers.sid.rid().expect("a rid");
    let mut names: Vec<_> = c
        .members(&viewers, 10)
        .await?
        .into_iter()
        .map(|p| p.name)
        .collect();
    names.sort();
    assert_eq!(names, ["Chen, Mei", "Kofi Osei"]);

    // Over several pages, and never half a list.
    for i in 0..1200 {
        at.world()
            .person(&format!("p{i}"), &format!("Person {i}"), &["Sentinel-Admins"]);
    }
    let admins = group(&mut c, "Sentinel-Admins").await?;
    assert_eq!(c.members(&admins, 2000).await?.len(), 1201);
    assert_eq!(c.members(&admins, 1000).await, Err(Error::TooMany(1000)));
    at.world().sick = true;
    assert!(c.members(&admins, 2000).await.is_err());
    Ok(())
}

#[tokio::test]
async fn finding_and_refusing_groups() -> anyhow::Result<()> {
    let (at, _d, mut c) = start().await?;
    let found = c.find("domain").await?;
    assert_eq!(found.len(), 2);
    assert!(
        found
            .iter()
            .all(|g| g.kind == Kind::Group && g.refused().is_some())
    );
    let found = c.find("sentinel").await?;
    assert_eq!(found.iter().filter(|e| e.kind == Kind::Group).count(), 3);
    assert_eq!(
        found.iter().find(|e| e.kind == Kind::Group).map(|g| g.place()),
        Some("example.org / Groups".to_owned())
    );
    assert_eq!(c.find("*").await?, []);

    // A group keeps its id when it is renamed.
    let id = c.find("Sentinel-Viewers").await?[0].guid;
    at.world().of("Sentinel-Viewers").name = "Lookers, all of them".to_owned();
    assert_eq!(
        c.by_guid(id).await?.map(|g| g.name),
        Some("Lookers, all of them".to_owned())
    );
    at.world().remove("Sentinel-Viewers");
    assert_eq!(c.by_guid(id).await?, None);

    assert!(!c.account_is_admin("svc-sentinel").await?);
    assert!(c.account_is_admin("amorgan").await?);
    at.world().lockout = 5;
    at.world().forgets_after = 30;
    let l = c.lockout().await?;
    assert_eq!((l.after, l.window_seconds), (5, 1800));

    at.world().of("mchen").control = 514;
    let mei = c.person("mchen").await?.expect("Mei");
    assert_eq!(mei.out_of_use, Some(OutOfUse::Disabled));
    Ok(())
}

#[tokio::test]
async fn servers_in_order_and_certificates() -> anyhow::Result<()> {
    let at = serve_directory(World::example()).await?;
    let other = serve_directory(World::example()).await?;
    // The first is not there.
    let d = with(&at, |c| c.servers.insert(0, "localhost:1".to_owned()))?;
    assert_eq!(d.connect().await?.server(), at.server);
    let all = d.check().await;
    assert!(matches!(all[0].1, Err(Error::Unreachable(_))), "{:?}", all[0].1);
    assert!(all[1].1.is_ok());

    // Another authority, and none given.
    for ca in [Some(other.ca.clone()), None] {
        let e = with(&at, |c| c.ca = ca)?
            .connect()
            .await
            .expect_err("not believed");
        let Error::Certificate(why) = &e else {
            panic!("{e:?}")
        };
        assert!(why.contains("Example Org CA"), "{why}");
    }
    // The right one, for another name.
    let e = with(&at, |c| {
        c.servers = vec![at.server.replace("localhost", "127.0.0.1")]
    })?;
    assert!(matches!(e.connect().await, Err(Error::Certificate(_))));
    assert!(with(&at, |c| c.ca = Some("hello".to_owned())).is_err());
    assert_eq!(at.world().tries, vec![("svc-sentinel".to_owned(), true); 2]);
    Ok(())
}

#[tokio::test]
async fn a_refused_account_is_tried_once() -> anyhow::Result<()> {
    let at = serve_directory(World::example()).await?;
    let d = with(&at, |c| {
        c.password = "wrong".to_owned().into();
        c.servers = vec![at.server.clone(), at.server.clone(), at.server.clone()];
    })?;
    assert!(matches!(d.connect().await, Err(Error::Account(_))));
    assert!(
        d.check()
            .await
            .iter()
            .all(|(_, r)| matches!(r, Err(Error::Account(_))))
    );
    assert_eq!(at.world().tries.len(), 2);
    Ok(())
}
