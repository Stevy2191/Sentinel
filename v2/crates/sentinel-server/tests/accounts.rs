//! Database tests for local accounts (task B1): creation and its rules,
//! sign-in with lockout, password changes with history, and the
//! breached-password check against a local stand-in for the range API.
//! They skip without a test database (see `scripts/test-db.sh`).

use std::collections::HashSet;
use std::sync::Arc;

use anyhow::Result;
use axum::Router;
use axum::extract::{Path, State};
use axum::routing::get;
use secrecy::SecretString;
use sentinel_server::accounts::breach::{BreachChecker, BreachStatus, sha1};
use sentinel_server::accounts::password::{Hasher, PasswordProblem};
use sentinel_server::accounts::{
    AccountError, Accounts, LOCK_AFTER_FAILURES, NewAccount, PasswordSignIn, load_breached_list,
};
use sentinel_server::secrets::{KeyRing, SecretKey};
use sentinel_server::settings::{SettingDef, Settings};
use sentinel_store::Store;
use sentinel_store::audit::{Actor, Origin};
use sentinel_store::testing::TestDb;
use serde_json::json;

const GOOD: &str = "correct horse battery staple";
const BREACHED: &str = "breached but long enough";

fn pw(p: &str) -> SecretString {
    SecretString::from(p)
}

fn admin() -> Actor {
    Actor::system("test")
}

fn hex(h: &[u8; 20]) -> String {
    h.iter().map(|b| format!("{b:02X}")).collect()
}

/// A stand-in for the range API that knows one breached password and pads
/// every answer like the real one.
async fn fake_api() -> Result<String> {
    let known: Arc<HashSet<String>> = Arc::new([hex(&sha1(&pw(BREACHED)))].into_iter().collect());
    let app = Router::new()
        .route(
            "/range/{prefix}",
            get(
                |State(known): State<Arc<HashSet<String>>>, Path(prefix): Path<String>| async move {
                    let mut lines = vec!["0000000000000000000000000000000000A:0".to_owned()];
                    for h in known.iter().filter(|h| h.starts_with(&prefix)) {
                        lines.push(format!("{}:42", &h[5..]));
                    }
                    lines.join("\r\n")
                },
            ),
        )
        .with_state(known);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    tokio::spawn(async move { axum::serve(listener, app).await });
    Ok(format!("http://{addr}"))
}

fn settings(store: &Store) -> Result<Settings> {
    Ok(Settings::new(
        store.clone(),
        Arc::new(KeyRing::new(SecretKey::generate()?)),
    ))
}

/// Cheap hashing keeps the tests fast; one test checks the real parameters.
async fn accounts(store: &Store, api: &str) -> Result<Accounts> {
    Ok(Accounts::with(
        store.clone(),
        settings(store)?,
        Hasher::with_params(1024, 1)?,
        BreachChecker::with_api(api),
    ))
}

fn new<'a>(username: &'a str, email: Option<&'a str>, password: &'a SecretString) -> NewAccount<'a> {
    NewAccount {
        username,
        display_name: "Test user",
        email,
        password,
        must_change_password: false,
    }
}

async fn count(store: &Store, sql: &'static str) -> Result<i64> {
    Ok(sqlx::query_scalar::<_, i64>(sql).fetch_one(store.pool()).await?)
}

#[tokio::test]
async fn creating_accounts_applies_the_rules() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let accounts = accounts(&db.store, &fake_api().await?).await?;
    let good = pw(GOOD);

    let (user, status) = accounts
        .create_local(
            &new("JSmith", Some("jsmith@example.org"), &good),
            &admin(),
            &Origin::default(),
        )
        .await?;
    assert_eq!(user.username, "JSmith");
    assert_eq!(user.source, "local");
    assert_eq!(status, BreachStatus::NotFound);

    let err = |r: Result<_, AccountError>| r.err().map(|e| e.to_string()).unwrap_or_default();
    let taken = accounts
        .create_local(&new("jsmith", None, &good), &admin(), &Origin::default())
        .await;
    assert!(
        matches!(taken, Err(AccountError::UsernameTaken)),
        "{}",
        err(taken)
    );
    let taken = accounts
        .create_local(
            &new("other", Some("JSMITH@example.org"), &good),
            &admin(),
            &Origin::default(),
        )
        .await;
    assert!(matches!(taken, Err(AccountError::EmailTaken)), "{}", err(taken));
    let bad = accounts
        .create_local(&new("j smith", None, &good), &admin(), &Origin::default())
        .await;
    assert!(matches!(bad, Err(AccountError::InvalidUsername)));
    let bad = accounts
        .create_local(
            &new("other", Some("not-an-email"), &good),
            &admin(),
            &Origin::default(),
        )
        .await;
    assert!(matches!(bad, Err(AccountError::InvalidEmail)));

    let short = pw("short");
    match accounts
        .create_local(&new("other", None, &short), &admin(), &Origin::default())
        .await
    {
        Err(AccountError::Password(p)) => assert_eq!(p, vec![PasswordProblem::TooShort]),
        other => panic!("expected a password problem, got {other:?}"),
    }
    let breached = pw(BREACHED);
    match accounts
        .create_local(&new("other", None, &breached), &admin(), &Origin::default())
        .await
    {
        Err(AccountError::Password(p)) => assert_eq!(p, vec![PasswordProblem::Breached]),
        other => panic!("expected a breached password, got {other:?}"),
    }

    // The creation is in the change history, without the password hash.
    let after: serde_json::Value = sqlx::query_scalar(
        "SELECT after FROM config_changes WHERE object_type = 'user' AND action = 'create'",
    )
    .fetch_one(db.store.pool())
    .await?;
    assert_eq!(after["username"], "JSmith");
    assert!(!after.to_string().contains("argon2"), "{after}");
    let stored: String = sqlx::query_scalar("SELECT password_hash FROM users WHERE username = 'JSmith'")
        .fetch_one(db.store.pool())
        .await?;
    assert!(stored.starts_with("$argon2id$"));
    assert_eq!(count(&db.store, "SELECT count(*) FROM users").await?, 1);

    db.drop_db().await?;
    Ok(())
}

#[tokio::test]
async fn passwords_tried_at_once_count_one_by_one() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let accounts = accounts(&db.store, &fake_api().await?).await?;
    let origin = Origin::default();
    accounts
        .create_local(&new("noc", None, &pw(GOOD)), &admin(), &origin)
        .await?;
    let wrong = pw("wrong password, long enough");
    let tries = (0..3 * LOCK_AFTER_FAILURES).map(|_| accounts.check_password("noc", &wrong, &origin));
    for answer in futures_util::future::join_all(tries).await {
        assert!(!matches!(answer?, PasswordSignIn::Ok(_)));
    }
    let looked_at = count(
        &db.store,
        "SELECT count(*) FROM audit_log WHERE action = 'auth.password' AND detail->>'reason' = 'wrong_password'",
    )
    .await?;
    assert_eq!(looked_at, i64::from(LOCK_AFTER_FAILURES));
    db.drop_db().await?;
    Ok(())
}

#[tokio::test]
async fn sign_in_locks_after_ten_failures() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let accounts = accounts(&db.store, &fake_api().await?).await?;
    let good = pw(GOOD);
    let wrong = pw("wrong password, long enough");
    let origin = Origin {
        ip: "10.20.1.50".parse().ok(),
        request_id: Some("test-request".into()),
    };
    let (user, _) = accounts
        .create_local(&new("noc", None, &good), &admin(), &origin)
        .await?;

    assert!(matches!(
        accounts.check_password("NOC", &good, &origin).await?,
        PasswordSignIn::Ok(u) if u.id == user.id
    ));
    assert_eq!(
        accounts.check_password("nobody", &good, &origin).await?,
        PasswordSignIn::Failed
    );
    assert_eq!(
        accounts.check_password("has spaces", &good, &origin).await?,
        PasswordSignIn::Failed
    );

    for _ in 0..LOCK_AFTER_FAILURES - 1 {
        assert_eq!(
            accounts.check_password("noc", &wrong, &origin).await?,
            PasswordSignIn::Failed
        );
    }
    // A success in between starts the count again.
    assert!(matches!(
        accounts.check_password("noc", &good, &origin).await?,
        PasswordSignIn::Ok(_)
    ));
    for _ in 0..LOCK_AFTER_FAILURES {
        assert_eq!(
            accounts.check_password("noc", &wrong, &origin).await?,
            PasswordSignIn::Failed
        );
    }
    // Locked: even the right password is refused, without being checked.
    match accounts.check_password("noc", &good, &origin).await? {
        PasswordSignIn::Locked(s) => assert!((800..=900).contains(&s), "{s}"),
        other => panic!("expected locked, got {other:?}"),
    }
    assert_eq!(
        count(
            &db.store,
            "SELECT count(*) FROM audit_log WHERE action = 'auth.lockout'"
        )
        .await?,
        1
    );

    // When the lockout ends, the right password works again.
    sqlx::query("UPDATE users SET locked_until = now() - interval '1 second'")
        .execute(db.store.pool())
        .await?;
    assert!(matches!(
        accounts.check_password("noc", &good, &origin).await?,
        PasswordSignIn::Ok(_)
    ));

    // Every attempt is audited with the client address; the unknown name
    // that was not a user name is not stored.
    let failures = count(
        &db.store,
        "SELECT count(*) FROM audit_log WHERE action = 'auth.password' AND outcome = 'failure'
           AND source_ip = '10.20.1.50'",
    )
    .await?;
    assert_eq!(failures, 2 + 2 * i64::from(LOCK_AFTER_FAILURES) - 1);
    assert_eq!(
        count(
            &db.store,
            "SELECT count(*) FROM audit_log WHERE actor_name = 'has spaces'"
        )
        .await?,
        0
    );
    assert_eq!(
        count(
            &db.store,
            "SELECT count(*) FROM audit_log WHERE action = 'auth.password' AND outcome = 'denied'"
        )
        .await?,
        1
    );

    // Disabled accounts: the right password says so, a wrong one does not.
    sqlx::query("UPDATE users SET disabled = true")
        .execute(db.store.pool())
        .await?;
    assert_eq!(
        accounts.check_password("noc", &good, &origin).await?,
        PasswordSignIn::Disabled
    );
    assert_eq!(
        accounts.check_password("noc", &wrong, &origin).await?,
        PasswordSignIn::Failed
    );

    assert!(db.store.verify_audit_chain().await?.is_none());
    db.drop_db().await?;
    Ok(())
}

#[tokio::test]
async fn password_changes_refuse_the_last_five_and_end_sessions() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let accounts = accounts(&db.store, &fake_api().await?).await?;
    let first = pw("first password of many");
    let (user, _) = accounts
        .create_local(&new("ops", None, &first), &admin(), &Origin::default())
        .await?;
    let me = Actor::user(user.id, "ops");

    let reused = accounts
        .set_password(user.id, &first, false, &me, &Origin::default())
        .await;
    assert!(matches!(&reused, Err(AccountError::Password(p)) if p == &vec![PasswordProblem::Reused]));

    for n in 2..=5 {
        let p = pw(&format!("password number {n} here"));
        accounts
            .set_password(user.id, &p, false, &me, &Origin::default())
            .await?;
    }
    // Current is #5; #1 is the fifth most recent and still refused.
    let again = accounts
        .set_password(user.id, &first, false, &me, &Origin::default())
        .await;
    assert!(matches!(again, Err(AccountError::Password(_))));
    accounts
        .set_password(
            user.id,
            &pw("password number 6 here"),
            true,
            &me,
            &Origin::default(),
        )
        .await?;
    // Now #1 has dropped out of the last five.
    accounts
        .set_password(user.id, &first, false, &me, &Origin::default())
        .await?;

    let (version, history): (i64, i64) = sqlx::query_as(
        "SELECT token_version, (SELECT count(*) FROM password_history) FROM users WHERE id = $1",
    )
    .bind(user.id)
    .fetch_one(db.store.pool())
    .await?;
    assert_eq!(version, 6, "every change ends sessions");
    assert_eq!(history, 4);
    assert_eq!(
        count(
            &db.store,
            "SELECT count(*) FROM audit_log WHERE action = 'user.password_set'"
        )
        .await?,
        6
    );
    assert!(matches!(
        accounts.check_password("ops", &first, &Origin::default()).await?,
        PasswordSignIn::Ok(_)
    ));

    db.drop_db().await?;
    Ok(())
}

#[tokio::test]
async fn breach_check_falls_back_to_the_offline_list() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    // Nothing listens on port 1: the online check fails.
    let accounts = accounts(&db.store, "http://127.0.0.1:1").await?;
    let good = pw(GOOD);
    let breached = pw(BREACHED);
    assert_eq!(
        accounts.check_new_password("ops", &good).await.1,
        BreachStatus::NotChecked
    );

    let list = format!(
        "{}:42\n\nnot a hash\n{}\n",
        hex(&sha1(&breached)),
        hex(&sha1(&pw("x")))
    );
    let (read, added, skipped) =
        load_breached_list(&db.store, list.as_bytes(), &Actor::system("test")).await?;
    assert_eq!((read, added, skipped), (4, 2, 1));
    assert_eq!(
        accounts.check_new_password("ops", &good).await.1,
        BreachStatus::NotFound
    );
    let (problems, status) = accounts.check_new_password("ops", &breached).await;
    assert_eq!(
        (problems, status),
        (vec![PasswordProblem::Breached], BreachStatus::Breached)
    );

    // With the online check turned off, the API is not asked at all.
    let api_accounts = accounts_with_online_off(&db.store).await?;
    assert_eq!(
        api_accounts.check_new_password("ops", &good).await.1,
        BreachStatus::NotFound
    );

    db.drop_db().await?;
    Ok(())
}

async fn accounts_with_online_off(store: &Store) -> Result<Accounts> {
    let s = settings(store)?;
    let def = SettingDef::find("security.breached_password_check_online").expect("registered");
    s.set(def, &json!(false), &admin(), &Origin::default()).await?;
    // An API that would call everything breached: it must not be asked.
    Ok(Accounts::with(
        store.clone(),
        s,
        Hasher::with_params(1024, 1)?,
        BreachChecker::with_api("http://127.0.0.1:1"),
    ))
}

#[tokio::test]
async fn old_hashes_are_upgraded_at_sign_in() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let api = fake_api().await?;
    let good = pw(GOOD);
    accounts(&db.store, &api)
        .await?
        .create_local(&new("legacy", None, &good), &admin(), &Origin::default())
        .await?;
    let real = Accounts::with(
        db.store.clone(),
        settings(&db.store)?,
        Hasher::default(),
        BreachChecker::with_api(&api),
    );
    assert!(matches!(
        real.check_password("legacy", &good, &Origin::default()).await?,
        PasswordSignIn::Ok(_)
    ));
    let stored: String = sqlx::query_scalar("SELECT password_hash FROM users")
        .fetch_one(db.store.pool())
        .await?;
    assert!(stored.starts_with("$argon2id$v=19$m=19456,t=2,p=1$"), "{stored}");
    assert_eq!(
        count(&db.store, "SELECT token_version FROM users").await?,
        0,
        "an upgrade keeps sessions"
    );
    db.drop_db().await?;
    Ok(())
}
