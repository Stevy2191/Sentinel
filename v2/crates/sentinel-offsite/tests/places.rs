//! Against real servers: a Samba share and S3 storage in containers.
//! `scripts/offsite-servers.sh` starts them and says what to set; without
//! that there is nothing to test here.

use std::io::Write;

use anyhow::{Context, Result, ensure};
use sentinel_offsite::{Client, Copy, Place, S3, Smb};

/// Lists, writes, writes over, and removes; `wrong` has a wrong password.
async fn round(place: Place, wrong: Place) -> Result<()> {
    ensure!(place.list().await?.is_empty(), "a folder not there yet is empty");
    // More than one part for S3, and not a round number.
    let big = 16 * 1024 * 1024 + 12_345;
    let mut file = tempfile::NamedTempFile::new()?;
    file.write_all(&vec![7; big])?;
    let mut small = tempfile::NamedTempFile::new()?;
    small.write_all(b"short")?;

    place.put("one.sentinel", small.path()).await?;
    place.put("one.sentinel", file.path()).await?;
    place.put("two.sentinel", small.path()).await?;
    let mut there = place.list().await?;
    there.sort_by(|a, b| a.name.cmp(&b.name));
    let of = |name: &str, bytes: usize| Copy {
        name: name.to_owned(),
        bytes: bytes as u64,
    };
    assert_eq!(there, [of("one.sentinel", big), of("two.sentinel", 5)]);
    for name in ["one.sentinel", "two.sentinel", "never-there"] {
        place.remove(name).await?;
    }
    assert_eq!(place.list().await?, []);

    let said = wrong.list().await.err().context("a wrong password")?;
    ensure!(said.to_string().contains("does not accept"), "{said}");
    ensure!(!said.to_string().contains("wrong-one"), "{said}");
    Ok(())
}

#[tokio::test]
async fn a_share() -> Result<()> {
    let Ok(server) = std::env::var("SENTINEL_TEST_SMB") else {
        return Ok(());
    };
    let at = |password| Smb::new(&format!("//{server}/backups/sentinel/hq"), "backup", password);
    round(Place::Smb(at("only-for-tests")?), Place::Smb(at("wrong-one")?)).await?;
    let gone = Smb::new(&format!("//{server}/nothing"), "backup", "only-for-tests")?;
    let said = Place::Smb(gone).list().await.err().context("no such share")?;
    ensure!(said.to_string().ends_with("is not there"), "{said}");
    Ok(())
}

#[tokio::test]
async fn a_bucket() -> Result<()> {
    let Ok(url) = std::env::var("SENTINEL_TEST_S3") else {
        return Ok(());
    };
    let at = |bucket, secret| {
        S3::new(Client::new(), &url, "", bucket, "sentinel/hq", "backup", secret).map(Place::S3)
    };
    round(at("backups", "only-for-tests")?, at("backups", "wrong-one")?).await?;
    let said = at("nothing", "only-for-tests")?
        .list()
        .await
        .err()
        .context("no such bucket")?;
    ensure!(said.to_string().ends_with("there is no such bucket"), "{said}");
    Ok(())
}
