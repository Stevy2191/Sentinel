//! The `sentinel` command (phase 4, H6): hosts out to a file and in again,
//! and a way back in for people. Needs PostgreSQL + TimescaleDB: run
//! `v2/scripts/test-db.sh`.

use std::sync::Arc;

use anyhow::{Context, Result};
use secrecy::SecretString;
use sentinel_server::accounts::breach::BreachChecker;
use sentinel_server::accounts::password::Hasher;
use sentinel_server::accounts::{Accounts, NewAccount, PasswordSignIn};
use sentinel_server::command::{Reset, export_hosts, import_hosts, reset_user};
use sentinel_server::secrets::{KeyRing, SecretKey};
use sentinel_server::settings::Settings;
use sentinel_store::audit::{Actor, Origin};
use sentinel_store::testing::TestDb;

#[tokio::test]
async fn hosts_go_out_and_come_back() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let pool = db.store.pool();
    sqlx::raw_sql(
        "INSERT INTO folders (parent_id, name) VALUES (1, 'HQ'), (1, 'Annex');
         INSERT INTO folders (parent_id, name) SELECT id, 'Server room' FROM folders WHERE name = 'HQ';",
    )
    .execute(pool)
    .await?;
    let list = "Name,Address,DNS name,Site,Labels\n\
                core-sw-01,10.20.0.1,,HQ,role:core; os:IOS XE\n\
                srv-01,,srv-01.example.org,HQ / Server room,\n";

    // Only looking keeps nothing.
    let would = import_hosts(&db.store, list, false).await?;
    assert_eq!(would.added, ["core-sw-01", "srv-01"]);
    assert_eq!(export_hosts(&db.store).await?.hosts, 0);

    // One wrong line, and nothing is added; every wrong one is told.
    let bad = format!("{list}x,10.20.0.7,,Nowhere,\ny,10.20.0.8,,,\ncore-sw-01,10.20.0.9,,Annex,\n");
    let wrong = import_hosts(&db.store, &bad, true).await?.wrong;
    let lines: Vec<usize> = wrong.iter().map(|w| w.0).collect();
    assert_eq!(lines, [4, 5, 6], "{wrong:?}");
    assert_eq!(export_hosts(&db.store).await?.hosts, 0);

    let done = import_hosts(&db.store, list, true).await?;
    assert_eq!((done.added.len(), done.here), (2, 0));
    // The same file again changes nothing.
    let again = import_hosts(&db.store, list, true).await?;
    assert_eq!((again.added.len(), again.here), (0, 2));

    // Sentinel's own host has neither address nor name.
    let out = export_hosts(&db.store).await?;
    assert!(
        out.csv
            .contains("core-sw-01,10.20.0.1,,HQ,os:IOS XE; role:core\r\n"),
        "{}",
        out.csv
    );
    assert!(
        out.csv
            .contains("srv-01,,srv-01.example.org,HQ / Server room,\r\n")
    );
    // What went out can come into an empty Sentinel.
    sqlx::raw_sql("DELETE FROM hosts WHERE check_mode <> 'self'")
        .execute(pool)
        .await?;
    let back = import_hosts(&db.store, &out.csv, true).await?;
    assert_eq!((back.added.len(), back.wrong.len()), (2, 0));
    assert_eq!(export_hosts(&db.store).await?.csv, out.csv);
    db.drop_db().await?;
    Ok(())
}

#[tokio::test]
async fn somebody_gets_back_in() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let settings = Settings::new(db.store.clone(), Arc::new(KeyRing::new(SecretKey::generate()?)));
    let accounts = Accounts::with(
        db.store.clone(),
        settings,
        Hasher::with_params(256, 1)?,
        BreachChecker::with_api("http://127.0.0.1:9"),
    );
    let old = SecretString::from("a long enough phrase");
    accounts
        .create_local(
            &NewAccount {
                username: "Kim",
                display_name: "Kim",
                email: None,
                password: &old,
                must_change_password: false,
            },
            &Actor::system("test"),
            &Origin::default(),
        )
        .await?;
    sqlx::raw_sql(
        "UPDATE users SET locked_until = now() + interval '10 minutes', disabled = true;
         INSERT INTO mfa_recovery_codes (user_id, code_hash) SELECT id, decode(repeat('ab', 32), 'hex') FROM users;",
    )
    .execute(db.store.pool())
    .await?;

    let all = Reset {
        password: true,
        second_step: true,
        turn_on: false,
    };
    let e = reset_user(&db.store, &accounts, "nobody", all)
        .await
        .expect_err("nobody");
    assert!(e.to_string().contains("no account"), "{e}");
    // A turned-off account stays off unless that is asked for.
    let e = reset_user(&db.store, &accounts, "kim", all)
        .await
        .expect_err("off");
    assert!(e.to_string().contains("--turn-on"), "{e}");

    let done = reset_user(&db.store, &accounts, "kim", Reset { turn_on: true, ..all }).await?;
    assert_eq!(done.username, "Kim");
    let new = SecretString::from(done.password.context("a password")?.as_str());
    match accounts.check_password("kim", &new, &Origin::default()).await? {
        PasswordSignIn::Ok(u) => assert!(u.must_change_password),
        other => anyhow::bail!("{other:?}"),
    }
    let codes: i64 = sqlx::query_scalar("SELECT count(*) FROM mfa_recovery_codes")
        .fetch_one(db.store.pool())
        .await?;
    assert_eq!(codes, 0);
    let who: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT actor_name FROM audit_log WHERE action IN ('user.password_set', 'user.mfa_reset')",
    )
    .fetch_all(db.store.pool())
    .await?;
    assert_eq!(who, ["command line"]);

    // Somebody from the directory has no password here.
    sqlx::raw_sql("UPDATE users SET source = 'entra', password_hash = NULL, external_id = 'x'")
        .execute(db.store.pool())
        .await?;
    let e = reset_user(&db.store, &accounts, "kim", all)
        .await
        .expect_err("not here");
    assert!(e.to_string().contains("outside Sentinel"), "{e}");
    db.drop_db().await?;
    Ok(())
}
