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
use sentinel_backup::key::BackupKey;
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
use sentinel_server::setup::Setup;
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
    server_with(db, &["noc", "kim"]).await
}

async fn server_with(db: &TestDb, people: &[&str]) -> Result<Server> {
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
    for username in people {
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
            tools: sentinel_server::tools::Tools::default(),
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
    replaced(&s).await?;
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

/// Until the database is replaced, as a server at work notices.
async fn replaced(s: &Server) -> Result<()> {
    let old = s.state.store.clone();
    let work = async {
        loop {
            let _ = old.ping().await;
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    };
    tokio::select! {
        () = old.replaced() => Ok(()),
        () = work => Ok(()),
        () = tokio::time::sleep(Duration::from_secs(60)) => anyhow::bail!("no restore in a minute"),
    }
}

#[tokio::test]
async fn an_empty_server_takes_the_backup_of_another() -> Result<()> {
    let (Some(old_db), Some(db)) = (TestDb::migrated().await?, TestDb::migrated().await?) else {
        return Ok(());
    };
    let mut old = server(&old_db).await?;
    old.sign_in("noc").await?;
    old.send("POST", "/backups", None).await?;
    let page = old.done().await?;
    assert_eq!(page["last"]["error"], Value::Null, "{page}");
    let name = page["backups"][0]["name"].as_str().context("no name")?;
    let file = format!("/backups/{name}/file");
    let (_, bytes) = old.raw("GET", &file, JSON, Body::empty()).await?;
    let key = old.desk.backups().key().to_text();
    // Where somebody has an account, not even the right code opens it.
    let begin = "/setup/restore/uploads";
    let (status, _) = old
        .send("POST", begin, Some(json!({"code": "K7QM-3XPA"})))
        .await?;
    assert_eq!(status, StatusCode::CONFLICT);

    let mut s = server_with(&db, &[]).await?;
    let code = Setup::new(s.state.store.clone())
        .new_code()
        .await?
        .context("no code")?;
    let (status, said) = s.send("POST", begin, Some(json!({"code": "WRONG"}))).await?;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(said["error"]["fields"]["code"].is_string(), "{said}");
    let octets = "application/octet-stream";
    // Nobody can guess an upload, and there is none yet.
    let guess = format!("{begin}/00000000000000000000000000000000");
    let (status, _) = s
        .raw("PUT", &format!("{guess}?at=0"), octets, Body::from("x"))
        .await?;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(s.send("GET", &guess, None).await?.0, StatusCode::NOT_FOUND);

    let (status, up) = s.send("POST", begin, Some(json!({"code": code}))).await?;
    assert_eq!(status, StatusCode::CREATED, "{up}");
    let id = up["id"].as_str().context("no id")?.to_owned();
    let (status, _) = s
        .raw("PUT", &format!("{begin}/{id}?at=0"), octets, Body::from(bytes))
        .await?;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(
        s.send("GET", &format!("{begin}/{id}"), None).await?,
        (StatusCode::OK, Value::Null)
    );
    // A key that is none, one of another server, and then the right one.
    let other = BackupKey::generate()?.to_text();
    for (key, why) in [
        ("hush", "This is not a backup key."),
        (other.as_str(), "This key does not belong to the backup."),
    ] {
        let (status, said) = s
            .send("POST", "/setup/restore", Some(json!({"upload": id, "key": key})))
            .await?;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(said["error"]["fields"]["key"], why);
    }
    let body = json!({"upload": id, "key": key.as_str()});
    let (status, said) = s.send("POST", "/setup/restore", Some(body)).await?;
    assert_eq!(status, StatusCode::ACCEPTED, "{said}");
    replaced(&s).await?;
    let new = Store::connect(&db_config(&s.config, 1)).await?;
    assert_eq!(new.user_count().await?, 2);
    assert_eq!(Setup::new(new.clone()).new_code().await?, None);
    new.pool().close().await;
    old.state.store.pool().close().await;
    old_db.drop_db().await?;
    db.drop_db().await?;
    Ok(())
}

#[tokio::test]
async fn an_empty_server_takes_nothing_else() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut s = server_with(&db, &[]).await?;
    let setup = Setup::new(s.state.store.clone());
    let begin = "/setup/restore/uploads";
    let upload = async |s: &mut Server| {
        let code = setup.new_code().await?.context("no code")?;
        let (_, up) = s.send("POST", begin, Some(json!({"code": code}))).await?;
        let id = up["id"].as_str().context("no id")?.to_owned();
        let part = format!("{begin}/{id}?at=0");
        Ok::<_, anyhow::Error>((id, part))
    };
    let octets = "application/octet-stream";
    let (id, part) = upload(&mut s).await?;
    s.raw("PUT", &part, octets, Body::from("holiday photos")).await?;
    let body = json!({"upload": id, "key": BackupKey::generate()?.to_text().as_str()});
    let (status, said) = s.send("POST", "/setup/restore", Some(body)).await?;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        said["error"]["fields"]["file"],
        "This file is not a Sentinel backup."
    );
    assert_eq!(std::fs::read_dir(&s.config.backup_dir)?.count(), 0);

    // An account made meanwhile closes it.
    let (id, part) = upload(&mut s).await?;
    sqlx::query("INSERT INTO users (username, display_name, password_hash) VALUES ('kim', 'Kim', 'x')")
        .execute(s.state.store.pool())
        .await?;
    let (status, _) = s.raw("PUT", &part, octets, Body::from("x")).await?;
    assert_eq!(status, StatusCode::CONFLICT);
    let body = json!({"upload": id, "key": BackupKey::generate()?.to_text().as_str()});
    let (status, _) = s.send("POST", "/setup/restore", Some(body)).await?;
    assert_eq!(status, StatusCode::CONFLICT);
    s.state.store.pool().close().await;
    db.drop_db().await?;
    Ok(())
}

#[tokio::test]
async fn the_button_makes_a_backup_and_asks_for_the_update() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut s = server(&db).await?;
    let dir = s.config.backup_dir.clone();
    std::fs::create_dir_all(&dir)?;
    let (wanted, status) = (dir.join("update-wanted"), dir.join("update-status"));
    let about = "/system/about";
    let tell = |state: &str| {
        let text = json!({"state": state, "at": sentinel_server::health::now()});
        std::fs::write(&status, text.to_string())
    };

    // Not without the service of the machine, and only for administrators.
    s.sign_in("noc").await?;
    assert_eq!(s.send("GET", about, None).await?.1["updates"]["button"], false);
    let (code, said) = s.send("POST", "/system/update", None).await?;
    assert_eq!(code, StatusCode::CONFLICT, "{said}");
    tell("ready")?;
    s.sign_in("kim").await?;
    assert_eq!(
        s.send("POST", "/system/update", None).await?.0,
        StatusCode::FORBIDDEN
    );
    s.sign_in("noc").await?;
    let (_, a) = s.send("GET", about, None).await?;
    assert_eq!(a["updates"]["button"], true, "{a}");
    assert!(a["updates"]["progress"].is_null(), "{a}");
    sqlx::query("UPDATE sessions SET mfa_at = now() - INTERVAL '1 hour'")
        .execute(s.state.store.pool())
        .await?;
    let (code, said) = s.send("POST", "/system/update", None).await?;
    assert_eq!(said["error"]["code"], "mfa_step_up_required", "{code} {said}");
    assert!(!wanted.exists());

    sqlx::query("UPDATE sessions SET mfa_at = now()")
        .execute(s.state.store.pool())
        .await?;
    let schema = s.state.store.schema_version().await?.context("migrated")?;
    assert!(!sentinel_server::backups::update::is_backed_up(
        s.desk.backups(),
        schema
    ));
    let (code, said) = s.send("POST", "/system/update", None).await?;
    assert_eq!(code, StatusCode::ACCEPTED, "{said}");
    let (_, a) = s.send("GET", about, None).await?;
    assert_eq!(a["updates"]["progress"]["step"], "backing_up", "{a}");
    assert_eq!(
        s.send("POST", "/system/update", None).await?.0,
        StatusCode::CONFLICT
    );
    let page = s.done().await?;
    assert_eq!(page["job"]["error"], Value::Null, "{page}");
    assert_eq!(page["backups"][0]["about"]["reason"], "update", "{page}");
    assert!(wanted.exists());
    // The new version need not make the same backup again, unless its database is another one.
    assert!(sentinel_server::backups::update::is_backed_up(
        s.desk.backups(),
        schema
    ));
    assert!(!sentinel_server::backups::update::is_backed_up(
        s.desk.backups(),
        schema + 1
    ));

    let (_, a) = s.send("GET", about, None).await?;
    assert_eq!(a["updates"]["progress"]["step"], "downloading", "{a}");

    // The service takes over.
    std::fs::remove_file(&wanted)?;
    for (state, step) in [
        ("downloading", "downloading"),
        ("updated", "updated"),
        ("went_back", "failed"),
    ] {
        tell(state)?;
        let (_, a) = s.send("GET", about, None).await?;
        assert_eq!(a["updates"]["progress"]["step"], step, "{a}");
    }
    let logged: i64 = sqlx::query_scalar("SELECT count(*) FROM audit_log WHERE action = 'sentinel.update'")
        .fetch_one(s.state.store.pool())
        .await?;
    assert_eq!(logged, 1);
    Ok(())
}
