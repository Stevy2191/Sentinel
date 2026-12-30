//! Sign in with Microsoft, against a stand-in for Microsoft that checks
//! what Sentinel sends (they skip without a database; see
//! `scripts/test-db.sh`).

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result};
use aws_lc_rs::rsa::{KeyPair, KeySize};
use aws_lc_rs::signature::{KeyPair as _, RSA_PKCS1_SHA256};
use axum::body::Body;
use axum::extract::{ConnectInfo, Path, State};
use axum::http::{Method, Request, StatusCode, header};
use axum::response::IntoResponse;
use axum::routing::{get, post};
use axum::{Json, Router};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use http_body_util::BodyExt;
use secrecy::SecretString;
use sentinel_server::accounts::breach::BreachChecker;
use sentinel_server::accounts::password::Hasher;
use sentinel_server::accounts::{Accounts, NewAccount};
use sentinel_server::api::security::default_trusted_proxies;
use sentinel_server::secrets::{KeyRing, SecretKey};
use sentinel_server::settings::{SettingDef, Settings};
use sentinel_server::{AppState, app};
use sentinel_simdevice::directory::{self, serve_directory};
use sentinel_store::audit::{Actor, Origin};
use sentinel_store::testing::TestDb;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tower::ServiceExt;
use url::Url;

const TENANT: &str = "11111111-2222-4333-8444-555555555555";
const CLIENT: &str = "aaaaaaaa-2222-4333-8444-555555555555";
const SECRET: &str = "s3cret/with+signs&more";
const ADMINS: &str = "00000000-0000-4000-8000-000000000001";
const NETWORK: &str = "00000000-0000-4000-8000-000000000002";
const ALEX: &str = "00000000-0000-4000-8000-0000000000aa";
const OPERATOR: i64 = 2;
const PASSWORD: &str = "correct horse battery staple";

/// The stand-in: hands out one code per visit and remembers what that
/// visit's token has to look like.
struct Fake {
    key: KeyPair,
    visits: Mutex<Vec<Visit>>,
}

struct Visit {
    code: String,
    challenge: String,
    back: String,
    claims: Value,
    /// Header of the token.
    header: Value,
}

fn b64(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

impl Fake {
    fn sign(&self, header: &Value, claims: &Value) -> Result<String> {
        let signed = format!(
            "{}.{}",
            b64(header.to_string().as_bytes()),
            b64(claims.to_string().as_bytes())
        );
        let mut sig = vec![0; self.key.public_modulus_len()];
        self.key
            .sign(
                &RSA_PKCS1_SHA256,
                &aws_lc_rs::rand::SystemRandom::new(),
                signed.as_bytes(),
                &mut sig,
            )
            .map_err(|_| anyhow::anyhow!("signing failed"))?;
        Ok(format!("{signed}.{}", b64(&sig)))
    }
}

async fn token(
    State(fake): State<Arc<Fake>>,
    Path(tenant): Path<String>,
    body: String,
) -> axum::response::Response {
    let form: std::collections::HashMap<String, String> = url::form_urlencoded::parse(body.as_bytes())
        .into_owned()
        .collect();
    let field = |k: &str| form.get(k).map(String::as_str).unwrap_or_default();
    let refuse = |why: &str| {
        (
            StatusCode::UNAUTHORIZED,
            Json(json!({"error": "invalid_client", "error_description": why})),
        )
            .into_response()
    };
    if tenant != TENANT || field("client_id") != CLIENT || field("client_secret") != SECRET {
        return refuse("AADSTS7000215: Invalid client secret provided.");
    }
    let mut visits = fake.visits.lock().expect("lock");
    let Some(at) = visits.iter().position(|v| v.code == field("code")) else {
        return refuse("AADSTS54005: OAuth2 Authorization code was already redeemed.");
    };
    let v = visits.remove(at);
    if field("grant_type") != "authorization_code"
        || field("redirect_uri") != v.back
        || b64(&Sha256::digest(field("code_verifier").as_bytes())) != v.challenge
    {
        return refuse("AADSTS501481: The Code_Verifier does not match.");
    }
    let id_token = fake.sign(&v.header, &v.claims).unwrap_or_default();
    Json(json!({"token_type": "Bearer", "access_token": "unused", "id_token": id_token})).into_response()
}

async fn keys(State(fake): State<Arc<Fake>>) -> Json<Value> {
    // DER of a 2048-bit key: a fixed header, the modulus, the exponent.
    let der = fake.key.public_key().as_ref();
    let (n, e) = (b64(&der[9..265]), b64(&der[der.len() - 3..]));
    Json(json!({"keys": [
        {"kty": "RSA", "use": "sig", "kid": "other", "n": "AQAB", "e": "AQAB"},
        {"kty": "RSA", "use": "sig", "kid": "k1", "n": n, "e": e},
    ]}))
}

struct Reply {
    status: StatusCode,
    cookies: Vec<String>,
    body: Value,
}

impl Reply {
    fn code(&self) -> &str {
        self.body["error"]["code"].as_str().unwrap_or("")
    }
    fn message(&self) -> &str {
        self.body["error"]["message"].as_str().unwrap_or("")
    }
}

/// A browser: keeps cookies.
#[derive(Clone)]
struct Browser {
    router: Router,
    cookies: Vec<(String, String)>,
}

impl Browser {
    async fn send(&mut self, method: Method, path: &str, body: Option<Value>) -> Result<Reply> {
        let cookies: Vec<String> = self.cookies.iter().map(|(k, v)| format!("{k}={v}")).collect();
        let mut req = Request::builder()
            .method(method)
            .uri(path)
            .header(header::HOST, "monitor.example.org")
            .header(header::COOKIE, cookies.join("; "));
        if body.is_some() {
            req = req.header(header::CONTENT_TYPE, "application/json");
        }
        let mut req = req.body(body.map_or_else(Body::empty, |b| Body::from(b.to_string())))?;
        let peer: SocketAddr = "192.0.2.7:4000".parse()?;
        req.extensions_mut().insert(ConnectInfo(peer));
        let res = self.router.clone().oneshot(req).await?;
        let status = res.status();
        let mut set = Vec::new();
        for v in res.headers().get_all(header::SET_COOKIE) {
            let line = v.to_str()?.to_owned();
            assert!(line.contains("HttpOnly; SameSite=Strict"), "{line}");
            let (name, value) = line
                .split(';')
                .next()
                .and_then(|p| p.split_once('='))
                .context("cookie")?;
            self.cookies.retain(|(k, _)| k != name);
            if !line.contains("Max-Age=0") {
                self.cookies.push((name.to_owned(), value.to_owned()));
            }
            set.push(line);
        }
        let bytes = res.into_body().collect().await?.to_bytes();
        Ok(Reply {
            status,
            cookies: set,
            body: serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        })
    }

    async fn post(&mut self, path: &str, body: Value) -> Result<Reply> {
        self.send(Method::POST, path, Some(body)).await
    }

    async fn get(&mut self, path: &str) -> Result<Reply> {
        self.send(Method::GET, path, None).await
    }
}

struct World {
    state: AppState,
    fake: Arc<Fake>,
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0))
}

impl World {
    async fn new(db: &TestDb) -> Result<Self> {
        let fake = Arc::new(Fake {
            key: KeyPair::generate(KeySize::Rsa2048).map_err(|_| anyhow::anyhow!("no key"))?,
            visits: Mutex::default(),
        });
        let router = Router::new()
            .route("/{tenant}/oauth2/v2.0/token", post(token))
            .route("/{tenant}/discovery/v2.0/keys", get(keys))
            .with_state(fake.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let at = format!("http://{}", listener.local_addr()?);
        tokio::spawn(async move { axum::serve(listener, router).await });

        let store = db.store.clone();
        let settings = Settings::new(store.clone(), Arc::new(KeyRing::new(SecretKey::generate()?)));
        let accounts = Accounts::with(
            store.clone(),
            settings.clone(),
            Hasher::with_params(1024, 1)?,
            BreachChecker::with_api("http://127.0.0.1:1"),
        )
        .with_microsoft_at(&at);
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
        let w = Self { state, fake };
        for (key, value) in [
            ("general.external_url", json!("https://monitor.example.org")),
            ("microsoft.tenant_id", json!(TENANT)),
            ("microsoft.client_id", json!(CLIENT)),
            ("microsoft.client_secret", json!(SECRET)),
            ("microsoft.enabled", json!(true)),
        ] {
            w.set(key, value).await?;
        }
        Ok(w)
    }

    async fn set(&self, key: &str, value: Value) -> Result<()> {
        let def = SettingDef::find(key).context("setting")?;
        self.state
            .settings
            .set_many(&[(def, value)], &Actor::system("test"), &Origin::default())
            .await?;
        Ok(())
    }

    fn browser(&self) -> Browser {
        Browser {
            router: app(self.state.clone()),
            cookies: Vec::new(),
        }
    }

    /// A local administrator who just passed the second step.
    async fn admin(&self) -> Result<Browser> {
        let (user, _) = self
            .state
            .accounts
            .create_local(
                &NewAccount {
                    username: "root",
                    display_name: "",
                    email: Some("root@example.org"),
                    password: &SecretString::from(PASSWORD),
                    must_change_password: false,
                },
                &Actor::system("test"),
                &Origin::default(),
            )
            .await?;
        sqlx::query("INSERT INTO user_roles (user_id, role_id) VALUES ($1, 1)")
            .bind(user.id)
            .execute(self.state.store.pool())
            .await?;
        self.session(user.id).await
    }

    async fn session(&self, user: i64) -> Result<Browser> {
        let token = format!("token-{user}");
        sqlx::query(
            "INSERT INTO sessions (token_hash, user_id, token_version, expires_at, mfa_at)
             SELECT $1, id, token_version, now() + interval '1 hour', now() FROM users WHERE id = $2",
        )
        .bind(Sha256::digest(token.as_bytes()).to_vec())
        .bind(user)
        .execute(self.state.store.pool())
        .await?;
        let mut b = self.browser();
        b.cookies.push(("sentinel_session".to_owned(), token));
        Ok(b)
    }

    async fn group(&self, admin: &mut Browser, object: &str, roles: &[i64], scope: &[i64]) -> Result<i64> {
        let r = admin
            .post(
                "/api/v2/auth/microsoft/groups",
                json!({"object_id": object, "name": format!("g {object}"), "role_ids": roles, "scope": scope}),
            )
            .await?;
        assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
        r.body["id"].as_i64().context("id")
    }

    /// Goes to Microsoft and back: `POST {start}`, signs in there with
    /// `claims` over the usual ones, and finishes.
    async fn trip(&self, b: &mut Browser, start: &str, claims: Value) -> Result<Reply> {
        self.trip_with(
            b,
            start,
            claims,
            json!({"alg": "RS256", "kid": "k1", "typ": "JWT"}),
        )
        .await
    }

    async fn trip_with(&self, b: &mut Browser, start: &str, claims: Value, head: Value) -> Result<Reply> {
        let (state, code) = self.visit(b, start, claims, head).await?;
        b.post(
            "/api/v2/auth/microsoft/finish",
            json!({"state": state, "code": code}),
        )
        .await
    }

    async fn visit(
        &self,
        b: &mut Browser,
        start: &str,
        claims: Value,
        head: Value,
    ) -> Result<(String, String)> {
        let r = b
            .send(Method::POST, &format!("/api/v2/auth/microsoft/{start}"), None)
            .await?;
        assert_eq!(r.status, StatusCode::OK, "{}", r.body);
        let url = Url::parse(r.body["url"].as_str().context("url")?)?;
        assert_eq!(url.path(), format!("/{TENANT}/oauth2/v2.0/authorize"));
        let q: std::collections::HashMap<_, _> = url.query_pairs().into_owned().collect();
        assert_eq!(q["response_type"], "code");
        assert_eq!(q["code_challenge_method"], "S256");
        assert_eq!(q["redirect_uri"], "https://monitor.example.org/sign-in/microsoft");
        assert!(!url.as_str().contains("s3cret"));
        let mut all = json!({
            "iss": format!("https://login.microsoftonline.com/{TENANT}/v2.0"),
            "aud": CLIENT, "tid": TENANT, "oid": ALEX, "nonce": q["nonce"],
            "exp": now() + 3600, "nbf": now() - 5,
            "preferred_username": "alex@example.org", "name": "Alex Moss",
            "groups": [NETWORK], "amr": ["pwd", "mfa"],
        });
        for (k, v) in claims.as_object().context("claims")? {
            all[k] = v.clone();
        }
        let code = format!("code-{}", q["state"]);
        self.fake.visits.lock().expect("lock").push(Visit {
            code: code.clone(),
            challenge: q["code_challenge"].clone(),
            back: q["redirect_uri"].clone(),
            claims: all,
            header: head,
        });
        Ok((q["state"].clone(), code))
    }
}

async fn count(db: &TestDb, sql: &'static str) -> Result<i64> {
    Ok(sqlx::query_scalar(sql).fetch_one(db.store.pool()).await?)
}

#[tokio::test]
async fn people_come_in_by_their_groups() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let w = World::new(&db).await?;
    let mut admin = w.admin().await?;
    let annex: i64 = sqlx::query_scalar(
        "INSERT INTO folders (parent_id, name, is_site) VALUES (1, 'Annex', true) RETURNING id",
    )
    .fetch_one(db.store.pool())
    .await?;
    let mut b = w.browser();
    assert_eq!(
        b.get("/api/v2/auth/options").await?.body,
        json!({"microsoft": true, "eye": true})
    );

    // Nobody gave the group anything yet.
    let r = w.trip(&mut b, "sign-in", json!({})).await?;
    assert_eq!((r.status, r.code()), (StatusCode::FORBIDDEN, "sign_in_refused"));
    assert!(r.message().contains("no access to Sentinel"), "{}", r.body);
    assert_eq!(count(&db, "SELECT count(*) FROM users").await?, 1);
    // Too many groups for the token reads differently.
    let r = w
        .trip(
            &mut b,
            "sign-in",
            json!({"groups": null, "_claim_names": {"groups": "src1"}}),
        )
        .await?;
    assert!(r.message().contains("more groups than"), "{}", r.body);

    let network = w.group(&mut admin, NETWORK, &[OPERATOR], &[annex]).await?;
    let r = w.trip(&mut b, "sign-in", json!({})).await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(r.body["result"], "signed_in");
    assert_eq!(r.body["user"]["username"], "alex@example.org");
    assert_eq!(r.body["user"]["source"], "entra");
    assert!(
        b.cookies.iter().all(|(k, _)| k == "sentinel_session"),
        "{:?}",
        b.cookies
    );
    let me = b.get("/api/v2/auth/me").await?.body;
    assert_eq!(me["access"]["roles"][0]["id"], OPERATOR);
    assert_eq!(me["access"]["scope"], json!([annex]));
    assert_eq!(me["user"]["display_name"], "Alex Moss");
    // It lasts 12 hours at most.
    assert_eq!(
        count(
            &db,
            "SELECT count(*) FROM sessions WHERE expires_at BETWEEN now() + interval '11 hours'
             AND now() + interval '12 hours'"
        )
        .await?,
        1
    );

    // A change to the group reaches them at once; a second group adds up.
    let path = format!("/api/v2/auth/microsoft/groups/{network}");
    let change = json!({"object_id": NETWORK, "name": "Network", "role_ids": [OPERATOR], "scope": []});
    let r = admin.send(Method::PUT, &path, Some(change)).await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(b.get("/api/v2/auth/me").await?.status, StatusCode::UNAUTHORIZED);
    w.group(&mut admin, ADMINS, &[1], &[]).await?;
    let r = w
        .trip(
            &mut b,
            "sign-in",
            json!({"groups": [NETWORK, ADMINS], "name": "Alex M."}),
        )
        .await?;
    assert_eq!(r.body["result"], "signed_in");
    let me = b.get("/api/v2/auth/me").await?.body;
    assert_eq!(
        (&me["access"]["admin"], &me["access"]["scope"]),
        (&json!(true), &json!([]))
    );
    assert_eq!(me["user"]["display_name"], "Alex M.");
    assert_eq!(
        count(&db, "SELECT count(*) FROM users").await?,
        2,
        "the same person"
    );

    // An administrator from Microsoft does not count as the last one.
    let root = count(&db, "SELECT id FROM users WHERE username = 'root'").await?;
    let r = b
        .send(
            Method::PUT,
            &format!("/api/v2/users/{root}"),
            Some(json!({"display_name": "", "email": "root@example.org", "disabled": true})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.body);
    assert!(r.message().contains("local account"));
    // Their roles are not set by hand.
    let alex = count(&db, "SELECT id FROM users WHERE username = 'alex@example.org'").await?;
    let r = admin
        .send(
            Method::PUT,
            &format!("/api/v2/users/{alex}/access"),
            Some(json!({"role_ids": [3], "scope": []})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.body);

    // Taken out of every group there: out of Sentinel at the next try, in
    // every browser.
    let mut other = b.clone();
    let r = w.trip(&mut b, "sign-in", json!({"groups": []})).await?;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    assert_eq!(
        other.get("/api/v2/auth/me").await?.status,
        StatusCode::UNAUTHORIZED
    );
    // One person can be in the list too.
    w.group(&mut admin, ALEX, &[3], &[]).await?;
    let r = w.trip(&mut b, "sign-in", json!({"groups": []})).await?;
    assert_eq!(r.body["result"], "signed_in", "{}", r.body);
    // Turned off here: no way in.
    sqlx::query("UPDATE users SET disabled = true WHERE id = $1")
        .bind(alex)
        .execute(db.store.pool())
        .await?;
    let r = w.trip(&mut b, "sign-in", json!({})).await?;
    assert_eq!(r.code(), "account_disabled");
    db.drop_db().await?;
    Ok(())
}

#[tokio::test]
async fn names_and_emails_never_link_accounts() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let w = World::new(&db).await?;
    let mut admin = w.admin().await?;
    w.group(&mut admin, NETWORK, &[1], &[]).await?;
    let mut b = w.browser();
    // Someone at Microsoft who calls themselves like a local account.
    let r = w
        .trip(&mut b, "sign-in", json!({"preferred_username": "ROOT"}))
        .await?;
    assert_eq!(r.code(), "sign_in_refused");
    assert!(r.message().contains("ROOT is already in Sentinel"), "{}", r.body);
    // Or has its email: an account of their own, without it.
    let r = w
        .trip(&mut b, "sign-in", json!({"email": "root@example.org"}))
        .await?;
    assert_eq!(r.body["result"], "signed_in", "{}", r.body);
    let me = b.get("/api/v2/auth/me").await?.body;
    assert_eq!(
        (&me["user"]["username"], &me["user"]["email"]),
        (&json!("alex@example.org"), &Value::Null)
    );
    // Someone new with a name that was Alex's.
    let r = w
        .trip(
            &mut b,
            "sign-in",
            json!({"oid": "00000000-0000-4000-8000-0000000000bb"}),
        )
        .await?;
    assert_eq!(r.code(), "sign_in_refused");
    let reasons: Vec<String> = sqlx::query_scalar(
        "SELECT detail->>'reason' FROM audit_log WHERE action = 'auth.microsoft' ORDER BY chain_seq",
    )
    .fetch_all(db.store.pool())
    .await?;
    assert_eq!(reasons, ["name_taken", "ok", "name_taken"]);
    db.drop_db().await?;
    Ok(())
}

#[tokio::test]
async fn only_what_microsoft_signed_for_this_browser_counts() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let w = World::new(&db).await?;
    let mut admin = w.admin().await?;
    w.group(&mut admin, NETWORK, &[1], &[]).await?;
    let head = json!({"alg": "RS256", "kid": "k1"});
    let mut b = w.browser();
    for (what, claims, header) in [
        ("nonce", json!({"nonce": "x"}), head.clone()),
        ("audience", json!({"aud": ADMINS}), head.clone()),
        ("tenant", json!({"tid": ADMINS}), head.clone()),
        ("issuer", json!({"iss": "https://sts.example.org/"}), head.clone()),
        ("expired", json!({"exp": now() - 600}), head.clone()),
        ("no oid", json!({"oid": null}), head.clone()),
        ("alg none", json!({}), json!({"alg": "none", "kid": "k1"})),
        ("another key", json!({}), json!({"alg": "RS256", "kid": "other"})),
        ("unknown key", json!({}), json!({"alg": "RS256", "kid": "k9"})),
    ] {
        let r = w.trip_with(&mut b, "sign-in", claims, header).await?;
        assert_eq!(
            (r.status, r.code()),
            (StatusCode::FORBIDDEN, "sign_in_refused"),
            "{what}"
        );
        assert!(r.message().contains("Test sign-in"), "{what}: {}", r.body);
        assert!(b.cookies.iter().all(|(k, _)| !k.contains("session")), "{what}");
    }

    // Someone else's answer: another browser has no, or another, cookie.
    let (state, code) = w.visit(&mut b, "sign-in", json!({}), head.clone()).await?;
    let body = json!({"state": state, "code": code});
    let mut victim = w.browser();
    let r = victim.post("/api/v2/auth/microsoft/finish", body.clone()).await?;
    assert_eq!(r.code(), "sign_in_refused");
    w.visit(&mut victim, "sign-in", json!({}), head.clone()).await?;
    let r = victim.post("/api/v2/auth/microsoft/finish", body.clone()).await?;
    assert!(r.message().contains("another browser"), "{}", r.body);
    // The right browser gets in, once.
    let r = b.post("/api/v2/auth/microsoft/finish", body.clone()).await?;
    assert_eq!(r.body["result"], "signed_in");
    assert!(r.cookies.iter().any(|c| c.starts_with("sentinel_microsoft=;")));
    let r = b.post("/api/v2/auth/microsoft/finish", body).await?;
    assert_eq!(r.code(), "sign_in_refused");
    // They said no over there.
    let (state, _) = w.visit(&mut b, "sign-in", json!({}), head.clone()).await?;
    let r = b
        .post(
            "/api/v2/auth/microsoft/finish",
            json!({"state": state, "error": "access_denied", "error_description": "AADSTS50105: not assigned"}),
        )
        .await?;
    assert_eq!(r.code(), "sign_in_refused");
    // Switched off meanwhile.
    let (state, code) = w.visit(&mut b, "sign-in", json!({}), head).await?;
    w.set("microsoft.enabled", json!(false)).await?;
    let r = b
        .post(
            "/api/v2/auth/microsoft/finish",
            json!({"state": state, "code": code}),
        )
        .await?;
    assert_eq!(r.code(), "sign_in_refused");
    assert_eq!(
        b.get("/api/v2/auth/options").await?.body,
        json!({"microsoft": false, "eye": true})
    );
    let r = b
        .send(Method::POST, "/api/v2/auth/microsoft/sign-in", None)
        .await?;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    db.drop_db().await?;
    Ok(())
}

#[tokio::test]
async fn the_second_step_is_microsofts_or_our_own() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let w = World::new(&db).await?;
    let mut admin = w.admin().await?;
    w.group(&mut admin, NETWORK, &[1], &[]).await?;
    let mut b = w.browser();
    let sensitive = json!({"changes": {"look.theme": "light"}});

    // No word of a second step: ours comes next, and nothing else works.
    let only_password = json!({"amr": ["pwd"]});
    let r = w.trip(&mut b, "sign-in", only_password.clone()).await?;
    assert_eq!(
        (&r.body["result"], &r.body["next"]),
        (&json!("second_step"), &json!("mfa_setup"))
    );
    assert_eq!(b.get("/api/v2/auth/me").await?.code(), "mfa_required");
    let r = b
        .send(Method::POST, "/api/v2/auth/mfa/authenticator", None)
        .await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);

    // Unless the organization always asks.
    w.set("microsoft.always_second_step", json!(true)).await?;
    let r = w.trip(&mut b, "sign-in", only_password.clone()).await?;
    assert_eq!(r.body["result"], "signed_in");
    w.set("microsoft.always_second_step", json!(false)).await?;

    // Its second step is enough for the whole session, also for what is
    // sensitive.
    let r = w.trip(&mut b, "sign-in", json!({})).await?;
    assert_eq!(r.body["result"], "signed_in");
    let r = b.send(Method::PUT, "/api/v2/settings", Some(sensitive)).await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);

    // Wrong codes for our own second step lock this way in too.
    sqlx::query("UPDATE users SET locked_until = now() + interval '5 minutes' WHERE source = 'entra'")
        .execute(db.store.pool())
        .await?;
    let r = w.trip(&mut b, "sign-in", only_password).await?;
    assert!(r.message().contains("locked"), "{}", r.body);
    db.drop_db().await?;
    Ok(())
}

#[tokio::test]
async fn administrators_set_it_up_and_try_it() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let w = World::new(&db).await?;
    w.set("microsoft.enabled", json!(false)).await?;
    let mut admin = w.admin().await?;
    let r = admin.get("/api/v2/auth/microsoft").await?;
    assert_eq!(
        r.body,
        json!({"redirect_uri": "https://monitor.example.org/sign-in/microsoft", "on": false})
    );
    let network = w.group(&mut admin, NETWORK, &[OPERATOR], &[]).await?;

    // The test says what came back, also while it is off, and signs in
    // nobody.
    let r = w
        .trip(&mut admin, "test", json!({"groups": [NETWORK, ADMINS]}))
        .await?;
    assert_eq!(
        r.body,
        json!({"result": "test", "username": "alex@example.org", "name": "Alex Moss",
               "email": "alex@example.org", "groups": [NETWORK, ADMINS], "too_many_groups": false,
               "matched": [format!("g {NETWORK}")], "second_step": true, "windows_known": null})
    );
    assert_eq!(count(&db, "SELECT count(*) FROM users").await?, 1);
    // Here the reason is told, without the secret.
    w.set("microsoft.client_secret", json!("wrong-secret-value"))
        .await?;
    let r = w.trip(&mut admin, "test", json!({})).await?;
    assert_eq!(r.status, StatusCode::CONFLICT);
    assert!(r.message().contains("AADSTS7000215"), "{}", r.body);
    assert!(!r.body.to_string().contains("wrong-secret-value"));
    w.set("microsoft.client_secret", Value::Null).await?;
    let r = admin
        .send(Method::POST, "/api/v2/auth/microsoft/test", None)
        .await?;
    assert_eq!(r.message(), "Enter the client secret first.");

    // Groups: checked, unique, used roles and folders stay.
    let bad = |object: &str, roles: &[i64]| json!({"object_id": object, "name": "x", "role_ids": roles});
    for (body, field) in [
        (bad("Network admins", &[2]), "object_id"),
        (bad(NETWORK, &[2]), "object_id"),
        (bad(ADMINS, &[]), "role_ids"),
        (bad(ADMINS, &[99]), "role_ids"),
    ] {
        let r = admin.post("/api/v2/auth/microsoft/groups", body).await?;
        assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(
            r.body["error"]["fields"][field].is_string(),
            "{field}: {}",
            r.body
        );
    }
    let r = admin
        .post(
            "/api/v2/roles",
            json!({"name": "Night", "grants": [{"permissions": ["tools.use"], "everywhere": true}]}),
        )
        .await?;
    let role = r.body["id"].as_i64().context("role")?;
    let g = w.group(&mut admin, ADMINS, &[role], &[]).await?;
    let role_path = format!("/api/v2/roles/{role}");
    assert_eq!(
        admin.send(Method::DELETE, &role_path, None).await?.status,
        StatusCode::CONFLICT
    );
    let r = admin
        .send(
            Method::DELETE,
            &format!("/api/v2/auth/microsoft/groups/{g}"),
            None,
        )
        .await?;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    assert_eq!(
        admin.send(Method::DELETE, &role_path, None).await?.status,
        StatusCode::NO_CONTENT
    );

    // Nobody else gets near it.
    let mut b = w.browser();
    w.set("microsoft.client_secret", json!(SECRET)).await?;
    w.set("microsoft.enabled", json!(true)).await?;
    let r = w.trip(&mut b, "sign-in", json!({})).await?;
    assert_eq!(r.body["result"], "signed_in");
    for path in ["/api/v2/auth/microsoft", "/api/v2/auth/microsoft/groups"] {
        assert_eq!(b.get(path).await?.status, StatusCode::FORBIDDEN);
    }
    let r = b.send(Method::POST, "/api/v2/auth/microsoft/test", None).await?;
    assert_eq!(r.status, StatusCode::FORBIDDEN);

    // The group goes: so do its members, and their API tokens.
    sqlx::query(
        "INSERT INTO api_tokens (user_id, name, token_hash, prefix, scope, expires_at)
         SELECT id, 'script', $1, 'sntl_abcd', 'read', now() + interval '90 days' FROM users WHERE source = 'entra'",
    )
    .bind(vec![7u8; 32])
    .execute(db.store.pool())
    .await?;
    let mut conn = db.store.pool().acquire().await?;
    let finds = sentinel_store::api_tokens::find(&mut conn, &[7; 32]).await?;
    assert!(finds.is_some());
    sqlx::query("UPDATE users SET last_sign_in_at = now() - interval '31 days' WHERE source = 'entra'")
        .execute(&mut *conn)
        .await?;
    let finds = sentinel_store::api_tokens::find(&mut conn, &[7; 32]).await?;
    assert!(finds.is_none(), "not seen for a month");
    drop(conn);
    let r = admin
        .send(
            Method::DELETE,
            &format!("/api/v2/auth/microsoft/groups/{network}"),
            None,
        )
        .await?;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    assert_eq!(b.get("/api/v2/auth/me").await?.status, StatusCode::UNAUTHORIZED);
    let roles = count(
        &db,
        "SELECT count(*) FROM user_roles r JOIN users u ON u.id = r.user_id WHERE u.source = 'entra'",
    )
    .await?;
    assert_eq!(roles, 0, "without a role, tokens are refused");
    db.drop_db().await?;
    Ok(())
}

/// Someone in Active Directory who also signs in with Microsoft is one
/// person, with what Active Directory gives.
#[tokio::test]
async fn one_person_in_both() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let w = World::new(&db).await?;
    let mut admin = w.admin().await?;
    let ad = serve_directory(directory::World::example()).await?;
    let password = json!("look-only");
    let changes = json!({
        "directory.enabled": true, "directory.servers": ad.server, "directory.ca": ad.ca,
        "directory.account": "svc-sentinel", "directory.password": password,
    });
    let r = admin
        .send(Method::PUT, "/api/v2/settings", Some(json!({"changes": changes})))
        .await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let sid = |account: &str| ad.world().of(account).sid_text();
    let sync = async |admin: &mut Browser| -> Result<()> {
        let r = admin
            .send(Method::POST, "/api/v2/auth/directory/sync", None)
            .await?;
        assert_eq!(r.status, StatusCode::NO_CONTENT, "{}", r.body);
        Ok(())
    };
    let user = async |id: i64| -> Result<(String, Option<String>, bool)> {
        Ok(
            sqlx::query_as("SELECT source, microsoft_id, disabled FROM users WHERE id = $1")
                .bind(id)
                .fetch_one(db.store.pool())
                .await?,
        )
    };

    // Jordan came in with Microsoft before Active Directory was used.
    w.group(&mut admin, NETWORK, &[1], &[]).await?;
    let jordan = json!({"onprem_sid": sid("jrivera"), "preferred_username": "jrivera@example.org"});
    let mut b = w.browser();
    let r = w.trip(&mut b, "sign-in", jordan.clone()).await?;
    assert_eq!(r.body["user"]["source"], "entra", "{}", r.body);
    let id = r.body["user"]["id"].as_i64().context("id")?;

    // The next sync knows them: the same account, with the roles of the
    // Active Directory group alone.
    let guid = ad.world().of("Sentinel-Network").guid;
    let r = admin
        .post(
            "/api/v2/auth/directory/groups",
            json!({"guid": guid, "role_ids": [OPERATOR]}),
        )
        .await?;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
    sync(&mut admin).await?;
    let (source, there, _) = user(id).await?;
    assert_eq!(source, "ad");
    assert_eq!(there, Some(format!("{TENANT}/{ALEX}")));
    let r = w.trip(&mut b, "sign-in", jordan.clone()).await?;
    assert_eq!(r.body["user"]["id"], id, "{}", r.body);
    let me = b.get("/api/v2/auth/me").await?.body;
    assert_eq!(
        (&me["access"]["roles"][0]["id"], &me["access"]["admin"]),
        (&json!(OPERATOR), &json!(false))
    );
    // Known by their id at Microsoft too, when it does not say the SID.
    let r = w.trip(&mut b, "sign-in", json!({})).await?;
    assert_eq!(r.body["user"]["id"], id);

    // Their Windows password alone would let someone else set up a second
    // step in their name.
    let sign_in = json!({"username": "jrivera", "password": "jrivera-password"});
    let mut p = w.browser();
    let r = p.post("/api/v2/auth/sign-in", sign_in.clone()).await?;
    assert_eq!(r.code(), "sign_in_refused", "{}", r.body);
    assert!(r.message().contains("Sign in with Microsoft"));
    sqlx::query("INSERT INTO passkeys (user_id, cred_id, name, credential) VALUES ($1, 'x', 'Laptop', '{}')")
        .bind(id)
        .execute(db.store.pool())
        .await?;
    let r = p.post("/api/v2/auth/sign-in", sign_in).await?;
    assert_eq!(
        (r.status, &r.body["next"]),
        (StatusCode::OK, &json!("mfa")),
        "{}",
        r.body
    );

    // Turned off in Windows: Microsoft does not help.
    ad.world().of("jrivera").control = 514;
    sync(&mut admin).await?;
    let r = w.trip(&mut b, "sign-in", jordan).await?;
    assert_eq!(r.code(), "sign_in_refused");
    assert!(r.message().contains("Windows account"), "{}", r.body);

    // Mei's Active Directory account was made by a sync before Microsoft
    // said who Mei is. The one Mei uses stays.
    let mei = json!({"oid": "00000000-0000-4000-8000-0000000000cc", "preferred_username": "mei@example.org"});
    let r = w.trip(&mut b, "sign-in", mei.clone()).await?;
    let id = r.body["user"]["id"].as_i64().context("id")?;
    let guid = ad.world().of("Sentinel-Viewers").guid;
    admin
        .post(
            "/api/v2/auth/directory/groups",
            json!({"guid": guid, "role_ids": [3]}),
        )
        .await?;
    sync(&mut admin).await?;
    assert_eq!(
        count(&db, "SELECT count(*) FROM users WHERE username = 'mchen'").await?,
        1
    );
    let mut now = mei;
    now["onprem_sid"] = json!(sid("mchen"));
    let r = w.trip(&mut b, "sign-in", now).await?;
    assert_eq!(r.body["user"]["id"], id, "{}", r.body);
    assert_eq!(user(id).await?.0, "ad");
    assert_eq!(
        count(&db, "SELECT count(*) FROM users WHERE username = 'mchen'").await?,
        0
    );
    sync(&mut admin).await?;
    let me = b.get("/api/v2/auth/me").await?.body;
    assert_eq!(me["access"]["roles"][0]["id"], 3, "{me}");
    db.drop_db().await?;
    Ok(())
}
