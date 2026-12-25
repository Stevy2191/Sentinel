//! HTTP tests for `/api/v2/backups` (phase 4, H2), against a test database
//! (they skip without one; see `scripts/test-db.sh`).

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use axum::Extension;
use axum::body::{Body, Bytes};
use axum::extract::ConnectInfo;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use secrecy::SecretString;
use sentinel_server::accounts::breach::BreachChecker;
use sentinel_server::accounts::password::Hasher;
use sentinel_server::accounts::{Accounts, NewAccount};
use sentinel_server::api::security::default_trusted_proxies;
use sentinel_server::backups::Backups;
use sentinel_server::backups::desk::Desk;
use sentinel_server::backups::restore::db_config;
use sentinel_server::config::Config;
use sentinel_server::secrets::{KeyRing, load_or_create_key};
use sentinel_server::settings::Settings;
use sentinel_server::{AppState, app};
use sentinel_store::Store;
use sentinel_store::audit::{Actor, Origin};
use sentinel_store::testing::TestDb;
use serde_json::{Value, json};
use tower::ServiceExt;

const PASSWORD: &str = "correct horse battery staple";
const JSON: &str = "application/json";

struct Server {
    state: AppState,
    desk: Desk,
    config: Config,
    cookie: String,
    _dir: tempfile::TempDir,
}

impl Server {
    async fn raw(&mut self, method: &str, path: &str, kind: &str, body: Body) -> Result<(StatusCode, Bytes)> {
        let mut req = Request::builder()
            .method(method)
            .uri(format!("/api/v2{path}"))
            .header(header::HOST, "monitor.example.org")
            .header(header::COOKIE, &self.cookie)
            .header(header::CONTENT_TYPE, kind)
            .body(body)?;
        let addr: SocketAddr = "10.20.1.50:40000".parse()?;
        req.extensions_mut().insert(ConnectInfo(addr));
        let res = app(self.state.clone())
            .layer(Extension(self.desk.clone()))
            .oneshot(req)
            .await?;
        let status = res.status();
        let set = res.headers().get(header::SET_COOKIE);
        if let Some(c) = set
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.split(';').next())
        {
            c.clone_into(&mut self.cookie);
        }
        Ok((status, res.into_body().collect().await?.to_bytes()))
    }

    async fn send(&mut self, method: &str, path: &str, body: Option<Value>) -> Result<(StatusCode, Value)> {
        let body = body.map_or_else(Body::empty, |v| Body::from(v.to_string()));
        let (status, bytes) = self.raw(method, path, JSON, body).await?;
        Ok((status, serde_json::from_slice(&bytes).unwrap_or(Value::Null)))
    }

    async fn sign_in(&mut self, username: &str) -> Result<()> {
        let body = json!({"username": username, "password": PASSWORD});
        let (status, said) = self.send("POST", "/auth/sign-in", Some(body)).await?;
        assert_eq!(status, StatusCode::OK, "{said}");
        sqlx::query("UPDATE sessions SET mfa_pending = false, mfa_at = now() WHERE mfa_pending")
            .execute(self.state.store.pool())
            .await?;
        Ok(())
    }

    /// Waits until nothing runs any more, and gives the page.
    async fn done(&mut self) -> Result<Value> {
        for _ in 0..200 {
            let (_, page) = self.send("GET", "/backups", None).await?;
            if page["job"]["running"] == json!(false) {
                return Ok(page);
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        anyhow::bail!("it did not end")
    }
}

/// A server with the administrator `noc` and the viewer `kim`.
async fn server(db: &TestDb) -> Result<Server> {
    let dir = tempfile::tempdir()?;
    let path = |name: &str| dir.path().join(name).display().to_string();
    // CI has the image's own programs here; the ones on its PATH are newer.
    let pg_dir = std::env::var("SENTINEL_PG_DIR").map(|d| ("SENTINEL_PG_DIR".to_owned(), d));
    let config = Config::from_vars(
        [
            ("SENTINEL_DATABASE_URL".to_owned(), db.url()),
            ("SENTINEL_SECRETS_DIR".to_owned(), path("secrets")),
            ("SENTINEL_BACKUP_DIR".to_owned(), path("backups")),
        ]
        .into_iter()
        .chain(pg_dir),
    )?;
    // Its own connections, which know when the database is replaced.
    let store = Store::connect(&db_config(&config, 5)).await?;
    let (key, _) = load_or_create_key(None, &config.secrets_dir)?;
    let settings = Settings::new(store.clone(), Arc::new(KeyRing::new(key)));
    settings.check_key().await?;
    let accounts = Accounts::with(
        store.clone(),
        settings.clone(),
        Hasher::with_params(1024, 1)?,
        BreachChecker::with_api("http://127.0.0.1:1"),
    );
    let password = SecretString::from(PASSWORD);
    for username in ["noc", "kim"] {
        let account = NewAccount {
            username,
            display_name: "",
            email: None,
            password: &password,
            must_change_password: false,
        };
        accounts
            .create_local(&account, &Actor::system("test"), &Origin::default())
            .await?;
    }
    sqlx::query(
        "UPDATE user_roles SET role_id = 1 WHERE user_id = (SELECT id FROM users WHERE username = 'noc')",
    )
    .execute(store.pool())
    .await?;
    let backups = Backups::new(&config, store.clone(), settings.clone())?;
    backups.register_key().await?;
    Ok(Server {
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
        },
        desk: Desk::new(backups, Arc::new(config.clone())),
        config,
        cookie: String::new(),
        _dir: dir,
    })
}

#[tokio::test]
async fn from_a_backup_to_a_restore() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut s = server(&db).await?;
    s.sign_in("noc").await?;

    let (_, page) = s.send("GET", "/backups", None).await?;
    assert_eq!(page["backups"], json!([]));
    assert_eq!((&page["last"], &page["key_saved"]), (&Value::Null, &json!(false)));
    assert_eq!(
        s.send("POST", "/backups/key-saved", None).await?.0,
        StatusCode::NO_CONTENT
    );

    assert_eq!(s.send("POST", "/backups", None).await?.0, StatusCode::ACCEPTED);
    // One thing at a time.
    assert_eq!(s.send("POST", "/backups", None).await?.0, StatusCode::CONFLICT);
    let page = s.done().await?;
    assert_eq!(page["key_saved"], json!(true));
    assert_eq!(page["last"]["error"], Value::Null, "{page}");
    let about = &page["backups"][0]["about"];
    assert_eq!(
        (&about["reason"], &about["fit"]),
        (&json!("manual"), &json!("ready"))
    );
    let name = page["backups"][0]["name"].as_str().context("no name")?.to_owned();

    // The file, only after a recent second step.
    let file = format!("/backups/{name}/file");
    let age = |s: &Server, age: &'static str| {
        let pool = s.state.store.pool().clone();
        async move {
            sqlx::query("UPDATE sessions SET mfa_at = now() - $1::text::interval")
                .bind(age)
                .execute(&pool)
                .await
        }
    };
    age(&s, "1 day").await?;
    for (method, path) in [
        ("GET", file.clone()),
        ("GET", format!("/backups/{name}")),
        ("POST", format!("/backups/{name}/restore")),
    ] {
        let (status, said) = s.send(method, &path, None).await?;
        assert_eq!(status, StatusCode::FORBIDDEN, "{path}");
        assert_eq!(said["error"]["code"], "mfa_step_up_required", "{path}");
    }
    age(&s, "0").await?;
    let (status, bytes) = s.raw("GET", &file, JSON, Body::empty()).await?;
    assert_eq!(status, StatusCode::OK);
    assert!(bytes.starts_with(b"SNTLBKUP"));

    // Up again, in two parts, one of them twice.
    let (status, up) = s.send("POST", "/backups/uploads", None).await?;
    assert_eq!(status, StatusCode::CREATED, "{up}");
    let up = format!("/backups/uploads/{}", up["id"].as_str().context("no id")?);
    let octets = "application/octet-stream";
    let half = bytes.len() / 2;
    for (at, part) in [
        (0, bytes.slice(..half)),
        (half, bytes.slice(half..)),
        (half, bytes.slice(half..)),
    ] {
        let (status, _) = s
            .raw("PUT", &format!("{up}?at={at}"), octets, Body::from(part))
            .await?;
        assert_eq!(status, StatusCode::NO_CONTENT);
    }
    let gap = format!("{up}?at={}", bytes.len() + 5);
    let (status, _) = s.raw("PUT", &gap, octets, Body::from("x")).await?;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, there) = s.send("POST", &up, Some(json!({}))).await?;
    assert_eq!(status, StatusCode::CREATED, "{there}");
    let uploaded = there["name"].as_str().context("no name")?.to_owned();
    assert_ne!(uploaded, name);
    let (_, again) = s
        .raw("GET", &format!("/backups/{uploaded}/file"), JSON, Body::empty())
        .await?;
    assert_eq!(again, bytes);

    // The restore: what came after the backup is gone.
    sqlx::query("UPDATE users SET display_name = 'Later'")
        .execute(s.state.store.pool())
        .await?;
    let (status, said) = s
        .send("POST", &format!("/backups/{uploaded}/restore"), None)
        .await?;
    assert_eq!(status, StatusCode::ACCEPTED, "{said}");
    let old = s.state.store.clone();
    // A server at work asks its database all the time, and so notices.
    let work = async {
        loop {
            let _ = old.ping().await;
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    };
    tokio::select! {
        () = old.replaced() => {}
        () = work => {}
        () = tokio::time::sleep(Duration::from_secs(60)) => anyhow::bail!("no restore in a minute"),
    }
    let new = Store::connect(&db_config(&s.config, 1)).await?;
    let names: i64 = sqlx::query_scalar("SELECT count(*) FROM users WHERE display_name = 'Later'")
        .fetch_one(new.pool())
        .await?;
    assert_eq!(names, 0);
    let who: String = sqlx::query_scalar("SELECT actor_name FROM audit_log WHERE action = 'backup.restore'")
        .fetch_one(new.pool())
        .await?;
    assert_eq!(who, "noc");
    // The database from before goes, as after a week.
    sqlx::raw_sql(
        "DO $$ BEGIN EXECUTE format('COMMENT ON DATABASE %I IS %L', \
         current_database() || '_before_restore', 'sentinel: set aside 1000'); END $$",
    )
    .execute(new.pool())
    .await?;
    assert!(new.forget_before_restore().await?);
    new.pool().close().await;
    db.drop_db().await?;
    Ok(())
}

#[tokio::test]
async fn what_is_refused() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut s = server(&db).await?;
    let uploads = "/backups/uploads";
    // Only administrators.
    s.sign_in("kim").await?;
    for (method, path) in [
        ("GET", "/backups"),
        ("POST", "/backups"),
        ("POST", "/backups/key-saved"),
        ("POST", uploads),
        ("GET", "/backups/x"),
        ("GET", "/backups/x/file"),
        ("POST", "/backups/x/restore"),
    ] {
        let (status, _) = s.send(method, path, None).await?;
        assert_eq!(status, StatusCode::FORBIDDEN, "{method} {path}");
    }
    let test = "/backups/copies/test";
    let nowhere = json!({"changes": {"backup.copies": "none"}});
    let (status, _) = s.send("POST", test, Some(nowhere.clone())).await?;
    assert_eq!(status, StatusCode::FORBIDDEN);

    s.cookie = String::new();
    s.sign_in("noc").await?;
    s.send("GET", "/backups", None).await?;
    let share = json!({"changes": {"backup.copies": "share", "backup.share_path": "//127.0.0.1:9/x",
                                  "backup.share_user": "backup", "backup.share_password": "hush"}});
    for (body, want) in [
        (nowhere, StatusCode::UNPROCESSABLE_ENTITY),
        (
            json!({"changes": {"smtp.host": "x"}}),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (share, StatusCode::CONFLICT),
    ] {
        let (status, said) = s.send("POST", test, Some(body)).await?;
        assert_eq!(status, want, "{said}");
        assert!(!said.to_string().contains("hush"), "{said}");
    }
    // No path gets out of the folder.
    for path in ["/backups/..%2Fsecrets%2Fmaster.key/file", "/backups/.lock/file"] {
        assert_eq!(
            s.send("GET", path, None).await?.0,
            StatusCode::NOT_FOUND,
            "{path}"
        );
    }
    let octets = "application/octet-stream";
    let (status, _) = s
        .raw("PUT", "/backups/uploads/..%2Fx?at=0", octets, Body::from("x"))
        .await?;
    assert_eq!(status, StatusCode::CONFLICT);
    // Only uploads take anything but JSON.
    let (status, _) = s.raw("POST", "/folders", octets, Body::from("{}")).await?;
    assert_eq!(status, StatusCode::UNSUPPORTED_MEDIA_TYPE);

    // Not a backup: said so, and nothing stays.
    let (_, up) = s.send("POST", uploads, None).await?;
    let up = format!("{uploads}/{}", up["id"].as_str().context("no id")?);
    s.raw("PUT", &format!("{up}?at=0"), octets, Body::from("holiday photos"))
        .await?;
    let (status, said) = s.send("POST", &up, Some(json!({}))).await?;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        said["error"]["fields"]["file"],
        "This file is not a Sentinel backup."
    );
    assert_eq!(std::fs::read_dir(&s.config.backup_dir)?.count(), 0);

    // Made with another key: only the command restores it.
    s.send("POST", "/backups", None).await?;
    s.done().await?;
    std::fs::remove_file(s.config.secrets_dir.join("backup.key"))?;
    let (_, page) = s.send("GET", "/backups", None).await?;
    assert_eq!(page["backups"][0]["about"]["fit"], "other_key");
    let name = page["backups"][0]["name"].as_str().context("no name")?;
    let (status, said) = s.send("POST", &format!("/backups/{name}/restore"), None).await?;
    assert_eq!(status, StatusCode::CONFLICT, "{said}");
    s.state.store.pool().close().await;
    db.drop_db().await?;
    Ok(())
}
