//! Tests for invitations and password reset (task B7), against a test
//! database (they skip without one; see `scripts/test-db.sh`).

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Result, anyhow};
use axum::Router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use secrecy::SecretString;
use sentinel_server::accounts::breach::BreachChecker;
use sentinel_server::accounts::links::{LinkError, NewInvite};
use sentinel_server::accounts::password::Hasher;
use sentinel_server::accounts::{AccountError, Accounts, NewAccount};
use sentinel_server::api::security::default_trusted_proxies;
use sentinel_server::mail::{Email, Mailer};
use sentinel_server::secrets::{KeyRing, SecretKey};
use sentinel_server::settings::{SettingDef, Settings};
use sentinel_server::{AppState, app};
use sentinel_store::audit::{Actor, Origin};
use sentinel_store::testing::TestDb;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tower::ServiceExt;

const PASSWORD: &str = "correct horse battery staple";
const NEW_PASSWORD: &str = "purple elephant marching band";
const SITE: &str = "https://monitor.example.org";

type Outbox = Arc<Mutex<Vec<Email>>>;

async fn set(settings: &Settings, key: &str, value: Value) -> Result<()> {
    let def = SettingDef::find(key).ok_or_else(|| anyhow!("no setting {key}"))?;
    settings
        .set(def, &value, &Actor::system("test"), &Origin::default())
        .await?;
    Ok(())
}

/// A state whose mail is captured, with `noc` (email noc@example.org) and,
/// if `external_url`, the external URL set.
async fn setup(db: &TestDb, external_url: bool) -> Result<(AppState, Outbox)> {
    let store = db.store.clone();
    let settings = Settings::new(store.clone(), Arc::new(KeyRing::new(SecretKey::generate()?)));
    let (mailer, outbox) = Mailer::capture();
    let accounts = Accounts::with(
        store.clone(),
        settings.clone(),
        Hasher::with_params(1024, 1)?,
        BreachChecker::with_api("http://127.0.0.1:1"),
    )
    .with_mailer(mailer);
    if external_url {
        set(&settings, "general.external_url", json!(SITE)).await?;
    }
    let pw = SecretString::from(PASSWORD);
    accounts
        .create_local(
            &NewAccount {
                username: "noc",
                display_name: "NOC",
                email: Some("noc@example.org"),
                password: &pw,
                must_change_password: false,
            },
            &Actor::system("test"),
            &Origin::default(),
        )
        .await?;
    let state = AppState {
        store,
        settings,
        accounts,
        web_dir: None,
        trusted_proxies: default_trusted_proxies().into(),
        checks: None,
        push: sentinel_server::push::PushIntake::default(),
        live: sentinel_server::live::Live::default(),
        snmp: sentinel_snmp::Snmp::default(),
        tools: sentinel_server::tools::Tools::default(),
    };
    Ok((state, outbox))
}

struct Reply {
    status: StatusCode,
    body: Value,
}

impl Reply {
    fn field(&self, name: &str) -> &str {
        self.body["error"]["fields"][name].as_str().unwrap_or("")
    }
}

async fn call(router: Router, req: Request<Body>) -> Result<Reply> {
    let mut req = req;
    let addr: SocketAddr = "10.20.1.50:40000".parse()?;
    req.extensions_mut().insert(ConnectInfo(addr));
    let res = router.oneshot(req).await?;
    let status = res.status();
    let bytes = res.into_body().collect().await?.to_bytes();
    let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    Ok(Reply { status, body })
}

async fn post(state: &AppState, path: &str, body: Value) -> Result<Reply> {
    let req = Request::builder()
        .method("POST")
        .uri(path)
        .header(header::HOST, "monitor.example.org")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))?;
    call(app(state.clone()), req).await
}

/// The token in the last email's link to `page`.
fn token_in(outbox: &Outbox, page: &str) -> Result<String> {
    let mail = outbox.lock().map_err(|_| anyhow!("poisoned"))?;
    let last = mail.last().ok_or_else(|| anyhow!("no email"))?;
    let marker = format!("{SITE}/{page}#token=");
    let start = last
        .body
        .find(&marker)
        .ok_or_else(|| anyhow!("no link in {:?}", last.body))?
        + marker.len();
    Ok(last.body[start..]
        .split_whitespace()
        .next()
        .unwrap_or("")
        .to_owned())
}

fn sent(outbox: &Outbox) -> usize {
    outbox.lock().map(|m| m.len()).unwrap_or(0)
}

/// Waits for the reset email the API sends in the background.
async fn wait_for(outbox: &Outbox, count: usize) -> Result<()> {
    for _ in 0..100 {
        if sent(outbox) >= count {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    Err(anyhow!("expected {count} emails, got {}", sent(outbox)))
}

async fn count(db: &TestDb, sql: &'static str) -> Result<i64> {
    Ok(sqlx::query_scalar(sql).fetch_one(db.store.pool()).await?)
}

fn admin() -> Actor {
    Actor::user(1, "noc")
}

async fn invite(state: &AppState, username: &str, email: &str) -> Result<i64, LinkError> {
    state
        .accounts
        .invite(
            &NewInvite {
                username,
                display_name: "Jo Smith",
                email,
                role_ids: &[sentinel_store::roles::VIEWER],
                scope_folder_ids: &[],
            },
            &admin(),
            &Origin::default(),
        )
        .await
}

#[tokio::test]
async fn an_invitation_creates_exactly_one_account() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let (state, outbox) = setup(&db, true).await?;
    invite(&state, "jsmith", "jsmith@example.org").await?;
    {
        let mail = outbox.lock().map_err(|_| anyhow!("poisoned"))?;
        assert_eq!(mail[0].to, "jsmith@example.org");
        assert!(mail[0].body.contains("noc invited you"), "{}", mail[0].body);
        assert!(mail[0].body.contains("user name is jsmith"));
    }
    let token = token_in(&outbox, "invite")?;

    let check = post(&state, "/api/v2/auth/invitation/check", json!({"token": token})).await?;
    assert_eq!(check.status, StatusCode::OK, "{}", check.body);
    assert_eq!(check.body["username"], "jsmith");
    assert_eq!(check.body["email"], "jsmith@example.org");

    // A weak password is refused and the invitation stays open.
    let weak = post(
        &state,
        "/api/v2/auth/invitation/accept",
        json!({"token": token, "password": "short"}),
    )
    .await?;
    assert_eq!(weak.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(!weak.field("password").is_empty(), "{}", weak.body);

    // Two accepts at once: one account (#19).
    let body = json!({"token": token, "password": NEW_PASSWORD});
    let (a, b) = tokio::join!(
        post(&state, "/api/v2/auth/invitation/accept", body.clone()),
        post(&state, "/api/v2/auth/invitation/accept", body.clone()),
    );
    let mut statuses = [a?.status, b?.status];
    statuses.sort();
    assert_eq!(statuses, [StatusCode::CREATED, StatusCode::UNPROCESSABLE_ENTITY]);
    assert_eq!(
        count(&db, "SELECT count(*) FROM users WHERE username = 'jsmith'").await?,
        1
    );
    assert_eq!(
        count(
            &db,
            "SELECT count(*) FROM invitations WHERE accepted_user_id IS NOT NULL"
        )
        .await?,
        1
    );

    let again = post(&state, "/api/v2/auth/invitation/accept", body).await?;
    assert_eq!(again.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(!again.field("token").is_empty());

    // The new user signs in; the second step comes next.
    let sign_in = post(
        &state,
        "/api/v2/auth/sign-in",
        json!({"username": "jsmith", "password": NEW_PASSWORD}),
    )
    .await?;
    assert_eq!(sign_in.status, StatusCode::OK, "{}", sign_in.body);
    assert_eq!(sign_in.body["next"], "mfa_setup");
    assert_eq!(
        count(
            &db,
            "SELECT count(*) FROM audit_log WHERE action = 'invitation.create'"
        )
        .await?,
        1
    );
    assert_eq!(
        count(
            &db,
            "SELECT count(*) FROM audit_log WHERE action = 'invitation.accept'"
        )
        .await?,
        1
    );
    Ok(())
}

#[tokio::test]
async fn invitations_refuse_taken_names_and_replace_older_ones() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let (state, outbox) = setup(&db, true).await?;
    assert!(matches!(
        invite(&state, "NOC", "other@example.org").await,
        Err(LinkError::Account(AccountError::UsernameTaken))
    ));
    assert!(matches!(
        invite(&state, "other", "NOC@example.org").await,
        Err(LinkError::Account(AccountError::EmailTaken))
    ));
    assert!(matches!(
        invite(&state, "-bad", "x@example.org").await,
        Err(LinkError::Account(AccountError::InvalidUsername))
    ));

    invite(&state, "jsmith", "jsmith@example.org").await?;
    let first = token_in(&outbox, "invite")?;
    // Another user name cannot take a name an open invitation holds.
    assert!(matches!(
        invite(&state, "JSmith", "someone@example.org").await,
        Err(LinkError::Account(AccountError::UsernameTaken))
    ));
    // Inviting the same address again replaces the first link.
    let id = invite(&state, "jsmith", "jsmith@example.org").await?;
    let second = token_in(&outbox, "invite")?;
    assert_ne!(first, second);
    let old = post(&state, "/api/v2/auth/invitation/check", json!({"token": first})).await?;
    assert_eq!(old.status, StatusCode::UNPROCESSABLE_ENTITY);

    // Revoked links stop working.
    assert!(
        state
            .accounts
            .revoke_invitation(id, &admin(), &Origin::default())
            .await?
    );
    let revoked = post(&state, "/api/v2/auth/invitation/check", json!({"token": second})).await?;
    assert_eq!(revoked.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        !state
            .accounts
            .revoke_invitation(id, &admin(), &Origin::default())
            .await?
    );
    Ok(())
}

#[tokio::test]
async fn nothing_is_stored_when_the_email_cannot_go() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    // No external URL: refused before anything happens.
    let (state, _) = setup(&db, false).await?;
    assert!(matches!(
        invite(&state, "jsmith", "jsmith@example.org").await,
        Err(LinkError::NotConfigured(_))
    ));
    let r = post(&state, "/api/v2/auth/password-reset", json!({"login": "noc"})).await?;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.body);

    // A real mailer with no mail server: the invitation is rolled back.
    set(&state.settings, "general.external_url", json!(SITE)).await?;
    let smtp = AppState {
        accounts: state.accounts.clone().with_mailer(Mailer::Smtp),
        ..state.clone()
    };
    assert!(invite(&smtp, "jsmith", "jsmith@example.org").await.is_err());
    assert_eq!(count(&db, "SELECT count(*) FROM invitations").await?, 0);
    let r = post(&smtp, "/api/v2/auth/password-reset", json!({"login": "noc"})).await?;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.body);
    Ok(())
}

#[tokio::test]
async fn a_reset_link_sets_a_new_password_once() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let (state, outbox) = setup(&db, true).await?;
    let r = post(
        &state,
        "/api/v2/auth/password-reset",
        json!({"login": "NOC@example.org"}),
    )
    .await?;
    assert_eq!(r.status, StatusCode::ACCEPTED);
    wait_for(&outbox, 1).await?;
    let body = outbox.lock().map_err(|_| anyhow!("poisoned"))?[0].body.clone();
    assert!(body.contains("10.20.1.50"), "{body}");
    let token = token_in(&outbox, "reset-password")?;

    let check = post(
        &state,
        "/api/v2/auth/password-reset/check",
        json!({"token": token}),
    )
    .await?;
    assert_eq!(check.body["username"], "noc");

    for (password, why) in [("short", "too short"), (PASSWORD, "the current one")] {
        let r = post(
            &state,
            "/api/v2/auth/password-reset/finish",
            json!({"token": token, "new_password": password}),
        )
        .await?;
        assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{why}");
        assert!(!r.field("new_password").is_empty(), "{why}: {}", r.body);
    }
    let ok = post(
        &state,
        "/api/v2/auth/password-reset/finish",
        json!({"token": token, "new_password": NEW_PASSWORD}),
    )
    .await?;
    assert_eq!(ok.status, StatusCode::NO_CONTENT, "{}", ok.body);
    // Every session and token of the account ended.
    assert_eq!(count(&db, "SELECT token_version FROM users").await?, 1);

    let again = post(
        &state,
        "/api/v2/auth/password-reset/finish",
        json!({"token": token, "new_password": "another long passphrase here"}),
    )
    .await?;
    assert_eq!(again.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(!again.field("token").is_empty());

    let old = post(
        &state,
        "/api/v2/auth/sign-in",
        json!({"username": "noc", "password": PASSWORD}),
    )
    .await?;
    assert_eq!(old.status, StatusCode::UNAUTHORIZED);
    let new = post(
        &state,
        "/api/v2/auth/sign-in",
        json!({"username": "noc", "password": NEW_PASSWORD}),
    )
    .await?;
    assert_eq!(new.status, StatusCode::OK);
    assert_eq!(
        new.body["next"], "mfa_setup",
        "a reset never skips the second step"
    );
    assert_eq!(
        count(
            &db,
            "SELECT count(*) FROM audit_log WHERE action = 'auth.password_reset'"
        )
        .await?,
        1
    );
    Ok(())
}

#[tokio::test]
async fn reset_requests_reveal_nothing_and_are_limited() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let (state, outbox) = setup(&db, true).await?;
    for login in ["nobody", "nobody@example.org", ""] {
        let r = post(&state, "/api/v2/auth/password-reset", json!({"login": login})).await?;
        assert_eq!(r.status, StatusCode::ACCEPTED, "{login}");
    }
    let failures = "SELECT count(*) FROM audit_log WHERE action = 'auth.password_reset_request' \
                    AND outcome = 'failure'";
    for _ in 0..100 {
        if count(&db, failures).await? == 3 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(count(&db, failures).await?, 3);
    assert_eq!(sent(&outbox), 0);

    // Three links an hour per account; each new link ends the one before.
    let mut tokens = Vec::new();
    for n in 1..=3 {
        state
            .accounts
            .request_password_reset("noc", None, &Origin::default())
            .await?;
        assert_eq!(sent(&outbox), n);
        tokens.push(token_in(&outbox, "reset-password")?);
    }
    state
        .accounts
        .request_password_reset("noc", None, &Origin::default())
        .await?;
    assert_eq!(sent(&outbox), 3, "the fourth request in an hour sends nothing");
    let first = post(
        &state,
        "/api/v2/auth/password-reset/check",
        json!({"token": tokens[0]}),
    )
    .await?;
    assert_eq!(first.status, StatusCode::UNPROCESSABLE_ENTITY);
    let last = post(
        &state,
        "/api/v2/auth/password-reset/check",
        json!({"token": tokens[2]}),
    )
    .await?;
    assert_eq!(last.status, StatusCode::OK);

    // Disabled accounts get no link.
    sqlx::query("UPDATE users SET disabled = true")
        .execute(db.store.pool())
        .await?;
    let blocked = post(
        &state,
        "/api/v2/auth/password-reset/check",
        json!({"token": tokens[2]}),
    )
    .await?;
    assert_eq!(blocked.status, StatusCode::UNPROCESSABLE_ENTITY);
    Ok(())
}

/// A minimal SMTP server that accepts one message and returns it.
async fn fake_smtp() -> Result<(u16, tokio::task::JoinHandle<Result<String>>)> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let port = listener.local_addr()?.port();
    let task = tokio::spawn(async move {
        let (socket, _) = listener.accept().await?;
        let (read, mut write) = socket.into_split();
        let mut lines = BufReader::new(read).lines();
        write.write_all(b"220 fake ESMTP\r\n").await?;
        let mut data = String::new();
        let mut in_data = false;
        while let Some(line) = lines.next_line().await? {
            if in_data {
                if line == "." {
                    in_data = false;
                    write.write_all(b"250 queued\r\n").await?;
                } else {
                    data.push_str(&line);
                    data.push('\n');
                }
                continue;
            }
            let verb = line.split_whitespace().next().unwrap_or("").to_ascii_uppercase();
            let reply: &[u8] = match verb.as_str() {
                "EHLO" | "HELO" => b"250 fake\r\n",
                "DATA" => {
                    in_data = true;
                    b"354 go ahead\r\n"
                }
                "QUIT" => {
                    write.write_all(b"221 bye\r\n").await?;
                    break;
                }
                _ => b"250 ok\r\n",
            };
            write.write_all(reply).await?;
        }
        Ok(data)
    });
    Ok((port, task))
}

#[tokio::test]
async fn email_goes_through_the_smtp_settings() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let (state, _) = setup(&db, true).await?;
    let (port, server) = fake_smtp().await?;
    for (key, value) in [
        ("smtp.host", json!("127.0.0.1")),
        ("smtp.port", json!(port)),
        ("smtp.security", json!("none")),
        ("smtp.from", json!("sentinel@example.org")),
    ] {
        set(&state.settings, key, value).await?;
    }
    let smtp = AppState {
        accounts: state.accounts.clone().with_mailer(Mailer::Smtp),
        ..state.clone()
    };
    invite(&smtp, "jsmith", "jsmith@example.org").await?;
    let data = tokio::time::timeout(Duration::from_secs(10), server).await???;
    assert!(data.contains("Subject: You are invited to Sentinel"), "{data}");
    assert!(data.contains("To: jsmith@example.org"), "{data}");
    assert!(data.contains("From: sentinel@example.org"), "{data}");
    let ids: Vec<&str> = data.lines().filter(|l| l.starts_with("Message-ID: <")).collect();
    assert_eq!(ids.len(), 1, "{data}");
    assert!(ids[0].ends_with("@example.org>"), "{data}");
    assert_eq!(count(&db, "SELECT count(*) FROM invitations").await?, 1);
    Ok(())
}
