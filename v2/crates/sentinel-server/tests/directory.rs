//! Sign-in with Active Directory against a pretend domain controller: who
//! gets in and with what, passwords, and keeping up with the directory. Also
//! the two rules for local accounts only.
//! (One person in both Active Directory and Microsoft: `microsoft.rs`.)

use std::net::SocketAddr;
use std::sync::Arc;

use anyhow::{Context as _, Result};
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Method, Request, StatusCode, header};
use http_body_util::BodyExt;
use secrecy::SecretString;
use sentinel_server::accounts::breach::BreachChecker;
use sentinel_server::accounts::password::Hasher;
use sentinel_server::accounts::{Accounts, NewAccount};
use sentinel_server::api::security::default_trusted_proxies;
use sentinel_server::mail::Mailer;
use sentinel_server::secrets::{KeyRing, SecretKey};
use sentinel_server::settings::{SettingDef, Settings};
use sentinel_server::{AppState, app};
use sentinel_simdevice::directory::{ServingDirectory, World, serve_directory};
use sentinel_store::audit::{Actor, Origin};
use sentinel_store::testing::TestDb;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tower::ServiceExt;

const PASSWORD: &str = "correct horse battery staple";
const ADMIN: i64 = 1;
const OPERATOR: i64 = 2;
const VIEWER: i64 = 3;

struct Reply {
    status: StatusCode,
    cookie: Option<String>,
    body: Value,
}

struct Sentinel {
    state: AppState,
    ad: ServingDirectory,
    /// An administrator's session.
    admin: String,
}

impl Sentinel {
    async fn new(db: &TestDb) -> Result<Self> {
        let store = db.store.clone();
        let settings = Settings::new(store.clone(), Arc::new(KeyRing::new(SecretKey::generate()?)));
        let accounts = Accounts::with(
            store.clone(),
            settings.clone(),
            Hasher::with_params(1024, 1)?,
            BreachChecker::with_api("http://127.0.0.1:1"),
        )
        .with_mailer(Mailer::Capture(Arc::default()));
        let mut s = Self {
            state: AppState {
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
            },
            ad: serve_directory(World::example()).await?,
            admin: String::new(),
        };
        let root = s.local("root").await?;
        sqlx::query("INSERT INTO user_roles (user_id, role_id) VALUES ($1, 1)")
            .bind(root)
            .execute(s.state.store.pool())
            .await?;
        s.admin = s.session(root).await?;
        s.set(&[
            ("directory.enabled", json!(true)),
            ("directory.servers", json!(s.ad.server)),
            ("directory.account", json!("svc-sentinel")),
            ("directory.password", json!("look-only")),
            ("directory.ca", json!(s.ad.ca)),
        ])
        .await?;
        Ok(s)
    }

    async fn local(&self, username: &str) -> Result<i64> {
        let (user, _) = self
            .state
            .accounts
            .create_local(
                &NewAccount {
                    username,
                    display_name: "",
                    email: None,
                    password: &SecretString::from(PASSWORD),
                    must_change_password: false,
                },
                &Actor::system("test"),
                &Origin::default(),
            )
            .await?;
        Ok(user.id)
    }

    async fn set(&self, values: &[(&str, Value)]) -> Result<()> {
        let changes = values
            .iter()
            .map(|(k, v)| Ok((SettingDef::find(k).context("setting")?, v.clone())))
            .collect::<Result<Vec<_>>>()?;
        self.state
            .settings
            .set_many(&changes, &Actor::system("test"), &Origin::default())
            .await?;
        Ok(())
    }

    /// A session that just passed the second step.
    async fn session(&self, user: i64) -> Result<String> {
        let token = format!("token-{user}-{}", uuid::Uuid::new_v4());
        sqlx::query(
            "INSERT INTO sessions (token_hash, user_id, token_version, expires_at, mfa_at)
             SELECT $1, id, token_version, now() + interval '1 hour', now() FROM users WHERE id = $2",
        )
        .bind(Sha256::digest(token.as_bytes()).to_vec())
        .bind(user)
        .execute(self.state.store.pool())
        .await?;
        Ok(token)
    }

    async fn send(&self, session: &str, method: Method, path: &str, body: Option<Value>) -> Result<Reply> {
        let mut req = Request::builder()
            .method(method)
            .uri(path)
            .header(header::HOST, "monitor.example.org")
            .header(header::COOKIE, format!("sentinel_session={session}"));
        if body.is_some() {
            req = req.header(header::CONTENT_TYPE, "application/json");
        }
        let mut req = req.body(body.map_or_else(Body::empty, |b| Body::from(b.to_string())))?;
        let peer: SocketAddr = "192.0.2.7:4000".parse()?;
        req.extensions_mut().insert(ConnectInfo(peer));
        let res = app(self.state.clone()).oneshot(req).await?;
        let status = res.status();
        let cookie = res
            .headers()
            .get(header::SET_COOKIE)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.split(';').next()?.split_once('='))
            .map(|(_, v)| v.to_owned());
        let bytes = res.into_body().collect().await?.to_bytes();
        Ok(Reply {
            status,
            cookie,
            body: serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        })
    }

    async fn admin(&self, method: Method, path: &str, body: Option<Value>) -> Result<Reply> {
        self.send(&self.admin, method, &format!("/api/v2{path}"), body)
            .await
    }

    /// Signs in; the answer's status and error code.
    async fn sign_in(&self, name: &str, password: &str) -> Result<(u16, String, Reply)> {
        let r = self
            .send(
                "",
                Method::POST,
                "/api/v2/auth/sign-in",
                Some(json!({"username": name, "password": password})),
            )
            .await?;
        let code = r.body["error"]["code"].as_str().unwrap_or_default().to_owned();
        Ok((r.status.as_u16(), code, r))
    }

    fn guid(&self, account: &str) -> String {
        self.ad.world().of(account).guid.to_string()
    }

    async fn group(&self, account: &str, roles: &[i64], more: Value) -> Result<i64> {
        let mut body = json!({"guid": self.guid(account), "role_ids": roles});
        for (k, v) in more.as_object().context("object")? {
            body[k] = v.clone();
        }
        let r = self
            .admin(Method::POST, "/auth/directory/groups", Some(body))
            .await?;
        assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
        r.body["id"].as_i64().context("id")
    }

    async fn sync(&self) -> Result<()> {
        let r = self.admin(Method::POST, "/auth/directory/sync", None).await?;
        assert_eq!(r.status, StatusCode::NO_CONTENT, "{}", r.body);
        Ok(())
    }

    /// How the Users page shows someone.
    async fn person(&self, username: &str) -> Result<Value> {
        let all = self.admin(Method::GET, "/users", None).await?.body;
        let found = all
            .as_array()
            .context("users")?
            .iter()
            .find(|u| u["username"] == username)
            .cloned();
        Ok(found.unwrap_or_default())
    }

    async fn count(&self, sql: &'static str) -> Result<i64> {
        Ok(sqlx::query_scalar(sql).fetch_one(self.state.store.pool()).await?)
    }

    async fn reasons(&self) -> Result<Vec<String>> {
        Ok(sqlx::query_scalar(
            "SELECT detail->>'reason' FROM audit_log WHERE action = 'auth.password' ORDER BY chain_seq",
        )
        .fetch_all(self.state.store.pool())
        .await?)
    }
}

#[tokio::test]
async fn setting_it_up() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let s = Sentinel::new(&db).await?;
    let r = s.admin(Method::POST, "/auth/directory/test", None).await?;
    assert_eq!(r.body["servers"], json!([{"server": s.ad.server, "error": null}]));
    assert_eq!(r.body["warnings"], json!([]));

    // Groups by the start of their name; those with power over Windows and
    // those everybody is in cannot be used.
    let r = s
        .admin(Method::GET, "/auth/directory/search?q=domain", None)
        .await?;
    let names: Vec<_> = r
        .body
        .as_array()
        .context("list")?
        .iter()
        .map(|e| &e["name"])
        .collect();
    assert_eq!(names, ["Domain Admins", "Domain Users"]);
    assert!(
        r.body[0]["refused"]
            .as_str()
            .is_some_and(|w| w.contains("administrator"))
    );
    for (group, why) in [("Domain Admins", "administrator"), ("Domain Users", "Everybody")] {
        let body = json!({"guid": s.guid(group), "role_ids": [ADMIN]});
        let r = s
            .admin(Method::POST, "/auth/directory/groups", Some(body))
            .await?;
        assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(r.body.to_string().contains(why), "{}", r.body);
    }

    // Would this person get in?
    let ask = async |name: &str| {
        s.admin(
            Method::POST,
            "/auth/directory/person",
            Some(json!({"username": name})),
        )
        .await
    };
    let r = ask("jrivera").await?;
    assert_eq!(r.body["refused"], "In none of the groups here.");
    s.group("Sentinel-Network", &[OPERATOR], json!({})).await?;
    let r = ask("jrivera@example.org").await?;
    assert_eq!(
        r.body,
        json!({"name": "Jordan Rivera", "username": "jrivera", "matched": ["Sentinel-Network"], "refused": null})
    );
    assert_eq!(ask("nobody").await?.status, StatusCode::UNPROCESSABLE_ENTITY);
    // The same group twice.
    let twice = json!({"guid": s.guid("Sentinel-Network"), "role_ids": [OPERATOR]});
    let r = s
        .admin(Method::POST, "/auth/directory/groups", Some(twice))
        .await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);

    // A new server asks for the password again; fewer servers do not.
    let save = async |servers: &str| {
        let body = json!({"changes": {"directory.servers": servers}});
        s.admin(Method::PUT, "/settings", Some(body)).await
    };
    let r = save(&format!("{}, dc02.example.org", s.ad.server)).await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        r.body.to_string().contains("Type the password again"),
        "{}",
        r.body
    );
    assert_eq!(save(&s.ad.server).await?.status, StatusCode::OK);

    // Only administrators.
    let other = s.local("operator").await?;
    sqlx::query("INSERT INTO user_roles (user_id, role_id) VALUES ($1, 2)")
        .bind(other)
        .execute(db.store.pool())
        .await?;
    let other = s.session(other).await?;
    for (method, path) in [
        (Method::GET, ""),
        (Method::GET, "/search?q=a"),
        (Method::POST, "/sync"),
        (Method::POST, "/test"),
        (Method::DELETE, "/groups/1"),
    ] {
        let r = s
            .send(&other, method, &format!("/api/v2/auth/directory{path}"), None)
            .await?;
        assert_eq!(r.status, StatusCode::FORBIDDEN, "{path}");
    }
    db.drop_db().await?;
    Ok(())
}

#[tokio::test]
async fn signing_in() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let s = Sentinel::new(&db).await?;
    s.group("Sentinel-Network", &[OPERATOR], json!({})).await?;

    // Through a group in a group, by every name they have, before any sync.
    for name in ["jrivera", "JRivera@example.org", r"EXAMPLE\jrivera"] {
        let (status, _, r) = s.sign_in(name, "jrivera-password").await?;
        assert_eq!(status, 200, "{name}: {}", r.body);
        // Sentinel's own second step always follows.
        assert_eq!(r.body["next"], "mfa_setup");
        assert_eq!(r.body["user"]["username"], "jrivera");
        let me = s
            .send(&r.cookie.context("cookie")?, Method::GET, "/api/v2/hosts", None)
            .await?;
        assert_eq!(me.status, StatusCode::UNAUTHORIZED, "not before the second step");
    }
    assert_eq!(
        s.count("SELECT count(*) FROM users WHERE source = 'ad'").await?,
        1
    );

    // An empty password is refused here: the server would say yes to it.
    s.ad.world().tries.clear();
    assert_eq!(s.sign_in("jrivera", "").await?.0, 401);
    // Nor is anybody's password tried who may not come in.
    assert_eq!(s.sign_in("kosei", "kosei-password").await?.0, 401);
    assert_eq!(s.sign_in("nobody", "x").await?.0, 401);
    assert!(
        s.ad.world()
            .tries
            .iter()
            .all(|(who, _)| who.contains("svc-sentinel")),
        "{:?}",
        s.ad.world().tries
    );
    assert_eq!(
        s.count("SELECT count(*) FROM users WHERE source = 'ad'").await?,
        1
    );

    // A local account with the same name goes first, and stays apart.
    s.local("mchen").await?;
    s.group("mchen", &[VIEWER], json!({})).await?;
    let (_, _, r) = s.sign_in("mchen", PASSWORD).await?;
    assert_eq!(r.body["user"]["source"], "local");
    assert_eq!(s.sign_in("mchen", "mchen-password").await?.0, 401);
    let (_, _, r) = s.sign_in("mchen@example.org", "mchen-password").await?;
    assert_eq!(r.body["user"]["source"], "ad", "{}", r.body);
    assert_eq!(r.body["user"]["username"], "mchen@example.org");

    // What the right password tells.
    s.ad.world().of("jrivera").trouble = Some("773");
    let (status, code, r) = s.sign_in("jrivera", "jrivera-password").await?;
    assert_eq!((status, code.as_str()), (403, "sign_in_refused"));
    assert!(r.body.to_string().contains("has expired"), "{}", r.body);
    assert_eq!(s.sign_in("jrivera", "wrong").await?.0, 401);
    s.ad.world().of("jrivera").trouble = None;
    assert_eq!(s.sign_in("jrivera", "jrivera-password").await?.0, 200);
    let reasons = s.reasons().await?;
    for reason in [
        "no_group",
        "unknown_user",
        "must_change",
        "wrong_password",
        "password",
    ] {
        assert!(reasons.iter().any(|r| r == reason), "{reason}: {reasons:?}");
    }

    // Changing it is Windows' business.
    let id = s.person("jrivera").await?["id"].as_i64().context("id")?;
    let mine = s.session(id).await?;
    let body = json!({"current_password": "jrivera-password", "new_password": "something else entirely"});
    let r = s
        .send(&mine, Method::POST, "/api/v2/auth/password", Some(body))
        .await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    db.drop_db().await?;
    Ok(())
}

#[tokio::test]
async fn sentinel_locks_before_the_domain_does() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let s = Sentinel::new(&db).await?;
    s.ad.world().lockout = 5;
    s.group("Sentinel-Network", &[OPERATOR], json!({})).await?;
    // Many at once cannot get past it either.
    let tries = futures_util::future::join_all((0..8).map(|_| s.sign_in("jrivera", "wrong"))).await;
    for t in tries {
        assert_eq!(t?.0, 401);
    }
    let tried = |s: &Sentinel| {
        s.ad.world()
            .tries
            .iter()
            .filter(|(who, _)| who == "jrivera")
            .count()
    };
    assert_eq!(tried(&s), 3);
    assert_eq!(
        s.sign_in("jrivera", "jrivera-password").await?.0,
        401,
        "locked here"
    );
    assert_eq!(tried(&s), 3);
    assert_eq!(
        s.count("SELECT count(*) FROM audit_log WHERE action = 'auth.lockout'")
            .await?,
        1
    );
    sqlx::query("UPDATE users SET locked_until = now() WHERE username = 'jrivera'")
        .execute(db.store.pool())
        .await?;
    assert_eq!(s.sign_in("jrivera", "jrivera-password").await?.0, 200);
    db.drop_db().await?;
    Ok(())
}

#[tokio::test]
async fn keeping_up() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let s = Sentinel::new(&db).await?;
    let annex: i64 = sqlx::query_scalar(
        "INSERT INTO folders (parent_id, name, is_site) VALUES (1, 'Annex', true) RETURNING id",
    )
    .fetch_one(db.store.pool())
    .await?;
    let r = s
        .admin(Method::POST, "/user-groups", Some(json!({"name": "Network"})))
        .await?;
    let alerts = r.body["id"].as_i64().context("user group")?;
    let network = s
        .group(
            "Sentinel-Network",
            &[OPERATOR],
            json!({"scope": [annex], "user_group_id": alerts}),
        )
        .await?;
    let admins = s.group("Sentinel-Admins", &[ADMIN], json!({})).await?;
    s.sync().await?;

    // Everybody has an account before they ever sign in.
    let jordan = s.person("jrivera").await?;
    assert_eq!(
        (
            &jordan["display_name"],
            &jordan["email"],
            &jordan["roles"][0]["id"],
            &jordan["scope"][0]["id"]
        ),
        (
            &json!("Jordan Rivera"),
            &json!("jrivera@example.org"),
            &json!(OPERATOR),
            &json!(annex)
        )
    );
    assert_eq!(s.person("amorgan").await?["roles"][0]["id"], ADMIN);
    let view = s.admin(Method::GET, "/auth/directory", None).await?.body;
    assert_eq!(
        (&view["on"], &view["sync"]["people"], &view["sync"]["error"]),
        (&json!(true), &json!(2), &Value::Null)
    );
    assert!(view["sync"]["at"].is_string());
    let members = async || -> Result<Value> {
        let all = s.admin(Method::GET, "/user-groups", None).await?.body;
        Ok(all[0]["members"].clone())
    };
    assert_eq!(members().await?[0]["name"], "Jordan Rivera");
    // Nothing changed: nothing is recorded, nobody is signed out.
    let id = jordan["id"].as_i64().context("id")?;
    let session = s.session(id).await?;
    let entries = s.count("SELECT count(*) FROM audit_log").await?;
    s.sync().await?;
    assert_eq!(s.count("SELECT count(*) FROM audit_log").await?, entries);
    let me = async |session: &str| -> Result<StatusCode> {
        Ok(s.send(session, Method::GET, "/api/v2/auth/me", None)
            .await?
            .status)
    };
    assert_eq!(me(&session).await?, StatusCode::OK);
    // Roles are not set by hand.
    let body = json!({"role_ids": [VIEWER], "scope": []});
    let r = s
        .admin(Method::PUT, &format!("/users/{id}/access"), Some(body))
        .await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);

    // An API token works while the directory vouches for its owner.
    let hash = [7u8; 32];
    sqlx::query(
        "INSERT INTO api_tokens (user_id, name, prefix, token_hash, scope, expires_at)
         VALUES ($1, 'script', 'sntl_abcdefgh', $2, 'read', now() + interval '30 days')",
    )
    .bind(id)
    .bind(hash.to_vec())
    .execute(db.store.pool())
    .await?;
    let works = async || -> Result<bool> {
        let mut conn = db.store.pool().acquire().await?;
        Ok(sentinel_store::api_tokens::find(&mut conn, &hash)
            .await?
            .is_some())
    };
    assert!(works().await?);

    // A server that is sick changes nobody, and says so.
    s.ad.world().sick = true;
    let r = s.admin(Method::POST, "/auth/directory/sync", None).await?;
    assert_eq!(r.status, StatusCode::CONFLICT);
    assert_eq!(me(&session).await?, StatusCode::OK);
    let view = s.admin(Method::GET, "/auth/directory", None).await?.body;
    assert!(view["sync"]["error"].is_string() && view["sync"]["at"].is_string());
    let health = s.admin(Method::GET, "/system/health", None).await?.body;
    assert!(
        health.to_string().contains("Accounts are not kept up to date"),
        "{health}"
    );
    // Nobody can sign in meanwhile, except with a local account.
    assert_eq!(s.sign_in("jrivera", "jrivera-password").await?.0, 503);
    assert_eq!(s.sign_in("root", PASSWORD).await?.0, 200);
    s.ad.world().sick = false;

    // Turned off in Windows: signed out, no roles, no alerts, no token.
    s.ad.world().of("jrivera").control = 514;
    s.sync().await?;
    assert_eq!(me(&session).await?, StatusCode::UNAUTHORIZED);
    let jordan = s.person("jrivera").await?;
    assert_eq!(
        (&jordan["directory_out"], &jordan["roles"]),
        (&json!("disabled"), &json!([]))
    );
    assert_eq!(members().await?, json!([]));
    assert!(!works().await?);
    assert_eq!(s.sign_in("jrivera", "jrivera-password").await?.0, 401);
    // And on again.
    s.ad.world().of("jrivera").control = 512;
    s.sync().await?;
    let jordan = s.person("jrivera").await?;
    assert_eq!(
        (&jordan["directory_out"], &jordan["roles"][0]["id"]),
        (&Value::Null, &json!(OPERATOR))
    );
    assert!(works().await?);
    // Nor without word from the directory for a day.
    sqlx::query("UPDATE users SET directory_seen_at = now() - interval '25 hours' WHERE id = $1")
        .bind(id)
        .execute(db.store.pool())
        .await?;
    assert!(!works().await?);
    s.sync().await?;

    // Married: the same person with another name everywhere.
    {
        let mut w = s.ad.world();
        let o = w.of("jrivera");
        o.name = "Jordan Stone".to_owned();
        o.account = "jstone".to_owned();
        o.principal = Some("jstone@example.org".to_owned());
        o.email = Some("jstone@example.org".to_owned());
        w.of("Sentinel-Network").name = "Sentinel Network".to_owned();
    }
    s.sync().await?;
    let jordan = s.person("jstone").await?;
    assert_eq!(
        (&jordan["id"], &jordan["email"]),
        (&json!(id), &json!("jstone@example.org"))
    );
    let view = s.admin(Method::GET, "/auth/directory", None).await?.body;
    let group = |view: &Value, id: i64| {
        let all = view["groups"].as_array().cloned().unwrap_or_default();
        all.into_iter().find(|g| g["id"] == id).unwrap_or_default()
    };
    assert_eq!(group(&view, network)["name"], "Sentinel Network");

    // A change to what a group gives counts at once.
    let session = s.session(id).await?;
    let body = json!({"guid": s.guid("Sentinel-Network"), "role_ids": [VIEWER]});
    let path = format!("/auth/directory/groups/{network}");
    let r = s.admin(Method::PUT, &path, Some(body)).await?;
    assert_eq!(r.status, StatusCode::NO_CONTENT, "{}", r.body);
    assert_eq!(me(&session).await?, StatusCode::UNAUTHORIZED);
    let jordan = s.person("jstone").await?;
    assert_eq!(
        (&jordan["roles"][0]["id"], &jordan["scope"]),
        (&json!(VIEWER), &json!([]))
    );
    assert_eq!(members().await?, json!([]));

    // Someone put in by hand stays when the directory takes its own out.
    let by_hand = json!({"name": "Network", "members": [id]});
    s.admin(Method::PUT, &format!("/user-groups/{alerts}"), Some(by_hand))
        .await?;
    let r = s.admin(Method::DELETE, &path, None).await?;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    assert_eq!(s.person("jstone").await?["directory_out"], "no_group");
    assert_eq!(members().await?[0]["name"], "Jordan Stone");

    // A group that is gone there is marked, and lets nobody in.
    s.ad.world().remove("Sentinel-Admins");
    s.ad.world().remove("amorgan");
    s.sync().await?;
    let view = s.admin(Method::GET, "/auth/directory", None).await?.body;
    assert_eq!(group(&view, admins)["missing"], true);
    assert_eq!(s.person("amorgan").await?["directory_out"], "gone");
    assert!(db.store.verify_audit_chain().await?.is_none());
    db.drop_db().await?;
    Ok(())
}

#[tokio::test]
async fn rules_for_local_accounts() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut s = Sentinel::new(&db).await?;
    let outbox = Arc::<std::sync::Mutex<Vec<sentinel_server::mail::Email>>>::default();
    s.state.accounts = s
        .state
        .accounts
        .clone()
        .with_mailer(Mailer::Capture(outbox.clone()));
    s.group("Sentinel-Network", &[OPERATOR], json!({})).await?;

    // The browser of these tests is at 192.0.2.7.
    let save = async |list: &str| {
        let body = json!({"changes": {"security.local_networks": list}});
        s.admin(Method::PUT, "/settings", Some(body)).await
    };
    let r = save("198.51.100.0/24").await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(r.body.to_string().contains("You are at 192.0.2.7"), "{}", r.body);
    assert_eq!(save("the office").await?.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(save("192.0.2.0/24").await?.status, StatusCode::OK);
    assert_eq!(s.sign_in("root", PASSWORD).await?.0, 200);
    s.set(&[("security.local_networks", json!("198.51.100.0/24"))])
        .await?;
    let (status, code, r) = s.sign_in("root", PASSWORD).await?;
    assert_eq!((status, code.as_str()), (403, "sign_in_refused"));
    assert!(r.body.to_string().contains("this network"), "{}", r.body);
    // Said only after the right password, and only about local accounts.
    assert_eq!(s.sign_in("root", "wrong").await?.0, 401);
    assert_eq!(s.sign_in("jrivera", "jrivera-password").await?.0, 200);

    // The other administrators hear of it: not the one who signed in, and
    // not of people who are none (a new account can only look).
    let second = s.local("second").await?;
    let viewer = s.local("viewer").await?;
    sqlx::query("INSERT INTO user_roles (user_id, role_id) VALUES ($1, 1)")
        .bind(second)
        .execute(db.store.pool())
        .await?;
    sqlx::query("UPDATE users SET email = username || '@example.org' WHERE source = 'local'")
        .execute(db.store.pool())
        .await?;
    let tell = async |id: i64| -> Result<()> {
        let mut conn = db.store.pool().acquire().await?;
        let user = sentinel_store::users::get(&mut conn, id).await?.context("user")?;
        s.state
            .accounts
            .tell_of_sign_in(&user, Some("192.0.2.7".parse()?));
        Ok(())
    };
    tell(viewer).await?;
    tell(second).await?;
    for _ in 0..50 {
        if !outbox.lock().expect("outbox").is_empty() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    let sent = outbox.lock().expect("outbox").clone();
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(sent[0].to, "root@example.org");
    assert!(sent[0].body.contains("second") && sent[0].body.contains("192.0.2.7"));
    db.drop_db().await?;
    Ok(())
}
