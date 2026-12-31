//! Sign-ins for devices (phase 3, B1), against a test database (they skip
//! without one; see `scripts/test-db.sh`).

use std::net::SocketAddr;
use std::sync::Arc;

use anyhow::Result;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use secrecy::SecretString;
use sentinel_server::accounts::breach::BreachChecker;
use sentinel_server::accounts::password::Hasher;
use sentinel_server::accounts::{Accounts, NewAccount};
use sentinel_server::api::security::default_trusted_proxies;
use sentinel_server::credentials::Places;
use sentinel_server::rules::Evaluator;
use sentinel_server::secrets::{KeyRing, SecretKey};
use sentinel_server::settings::Settings;
use sentinel_server::versions;
use sentinel_server::{AppState, app};
use sentinel_store::audit::{Actor, Origin};
use sentinel_store::testing::TestDb;
use serde_json::{Value, json};
use tower::ServiceExt;

const PASSWORD: &str = "correct horse battery staple";

struct Reply {
    status: StatusCode,
    body: Value,
}

/// A signed-in client.
struct Client {
    state: AppState,
    cookie: String,
}

impl Client {
    async fn new(db: &TestDb) -> Result<Self> {
        let store = db.store.clone();
        let settings = Settings::new(store.clone(), Arc::new(KeyRing::new(SecretKey::generate()?)));
        let accounts = Accounts::with(
            store.clone(),
            settings.clone(),
            Hasher::with_params(1024, 1)?,
            BreachChecker::with_api("http://127.0.0.1:1"),
        );
        let push = sentinel_server::push::PushIntake::default();
        let state = AppState {
            store,
            settings,
            accounts,
            web_dir: None,
            trusted_proxies: default_trusted_proxies().into(),
            checks: None,
            push,
            live: sentinel_server::live::Live::default(),
            snmp: sentinel_snmp::Snmp::default(),
            tools: sentinel_server::tools::Tools::default(),
        };
        let pw = SecretString::from(PASSWORD);
        state
            .accounts
            .create_local(
                &NewAccount {
                    username: "noc",
                    display_name: "",
                    email: None,
                    password: &pw,
                    must_change_password: false,
                },
                &Actor::system("test"),
                &Origin::default(),
            )
            .await?;
        // New accounts are Viewers; these tests change things.
        sqlx::query("UPDATE user_roles SET role_id = 1")
            .execute(state.store.pool())
            .await?;
        let mut client = Self {
            state,
            cookie: String::new(),
        };
        let r = client
            .send(
                "POST",
                "/api/v2/auth/sign-in",
                Some(json!({"username": "noc", "password": PASSWORD})),
            )
            .await?;
        assert_eq!(r.status, StatusCode::OK, "{}", r.body);
        sqlx::query("UPDATE sessions SET mfa_pending = false, mfa_at = now() WHERE mfa_pending")
            .execute(client.state.store.pool())
            .await?;
        Ok(client)
    }

    async fn send(&mut self, method: &str, path: &str, body: Option<Value>) -> Result<Reply> {
        let mut b = Request::builder()
            .method(method)
            .uri(path)
            .header(header::HOST, "monitor.example.org");
        if !self.cookie.is_empty() {
            b = b.header(header::COOKIE, &self.cookie);
        }
        let mut req = match body {
            Some(v) => b
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(v.to_string()))?,
            None => b.body(Body::empty())?,
        };
        let addr: SocketAddr = "10.20.1.50:40000".parse()?;
        req.extensions_mut().insert(ConnectInfo(addr));
        let res = app(self.state.clone()).oneshot(req).await?;
        let status = res.status();
        if let Some(c) = res
            .headers()
            .get(header::SET_COOKIE)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.split(';').next())
        {
            c.clone_into(&mut self.cookie);
        }
        let bytes = res.into_body().collect().await?.to_bytes();
        let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        Ok(Reply { status, body })
    }

    async fn ok(&mut self, method: &str, path: &str, body: Option<Value>) -> Result<Value> {
        let r = self.send(method, path, body).await?;
        assert!(r.status.is_success(), "{method} {path}: {} {}", r.status, r.body);
        Ok(r.body)
    }
}

fn id(v: &Value) -> i64 {
    v["id"].as_i64().unwrap_or_default()
}

/// Makes a mess of most things, and returns to the version before it.
fn v3(name: &str, folder: i64) -> Value {
    json!({"name": name, "kind": "snmp_v3", "user": "sentinel", "auth": "sha256", "auth_password": "authpass123",
           "privacy": "aes256", "privacy_password": "privpass123", "folders": [folder]})
}

const URL: &str = "/api/v2/credentials";
const SETTING: &str = "settings/snmp.credentials";

async fn folder(c: &mut Client, name: &str, parent: i64) -> Result<i64> {
    let body = json!({"name": name, "parent_id": parent});
    Ok(id(&c.ok("POST", "/api/v2/folders", Some(body)).await?))
}

async fn host(c: &mut Client, name: &str, folder: i64) -> Result<i64> {
    let body = json!({"name": name, "folder_id": folder, "address": "10.20.0.1", "check": {"mode": "icmp"}});
    Ok(id(&c.ok("POST", "/api/v2/hosts", Some(body)).await?))
}

async fn usable(db: &TestDb, host: i64) -> Result<Vec<i64>> {
    let mut conn = db.store.pool().acquire().await?;
    let eval = Evaluator::load(&mut conn).await?;
    Ok(Places::load(&mut conn).await?.usable(&eval, host))
}

#[tokio::test]
async fn secrets_go_in_and_never_out() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let made = c.ok("POST", URL, Some(v3("network-ro", 1))).await?;
    let one = format!("{URL}/{}", id(&made));
    assert_eq!(made["secrets_set"], json!(["auth_password", "privacy_password"]));
    assert_eq!(
        (&made["encrypted"], &made["user"]),
        (&json!(true), &json!("sentinel"))
    );
    assert_eq!(made["folders"], json!([{"id": 1, "name": "All hosts"}]));

    // The name of another is taken, also in capitals.
    let v2 = json!({"name": "legacy-ro", "kind": "snmp_v2c", "community": "not-a-real-one", "folders": [1]});
    let legacy = id(&c.ok("POST", URL, Some(v2.clone())).await?);
    let r = c.send("POST", URL, Some(v3("Legacy-RO", 1))).await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.body);
    assert!(r.body["error"]["fields"]["name"].is_string(), "{}", r.body);
    // Later kinds are reserved, and it needs a place that exists.
    for (field, change) in [
        ("kind", json!({"kind": "web"})),
        ("folders", json!({"folders": []})),
        ("folders", json!({"folders": [999_999]})),
        ("host_groups", json!({"host_groups": [999_999]})),
    ] {
        let mut body = v3("other", 1);
        for (k, v) in change.as_object().into_iter().flatten() {
            body[k] = v.clone();
        }
        let r = c.send("POST", URL, Some(body)).await?;
        assert!(
            r.body["error"]["fields"][field].is_string(),
            "{field}: {}",
            r.body
        );
    }

    // What is left out stays; what is sent is new.
    let before: Vec<u8> = sqlx::query_scalar("SELECT secrets FROM credentials WHERE id = $1")
        .bind(id(&made))
        .fetch_one(db.store.pool())
        .await?;
    let mut change = v3("core-ro", 1);
    let o = change.as_object_mut().expect("object");
    o.remove("auth_password");
    o.remove("privacy_password");
    let r = c.ok("PUT", &one, Some(change.clone())).await?;
    assert_eq!(
        (&r["name"], &r["secrets_set"]),
        (&json!("core-ro"), &made["secrets_set"])
    );
    let after: Vec<u8> = sqlx::query_scalar("SELECT secrets FROM credentials WHERE id = $1")
        .bind(id(&made))
        .fetch_one(db.store.pool())
        .await?;
    assert_eq!(before, after);
    change["auth_password"] = json!("anotherpass1");
    c.ok("PUT", &one, Some(change)).await?;

    // Nowhere in the answers, the audit log or the versions.
    versions::save_now(&db.store).await?;
    let mut said = c.ok("GET", URL, None).await?.to_string();
    said += &c.ok("GET", &one, None).await?.to_string();
    let logged: Vec<String> = sqlx::query_scalar(
        "SELECT detail::TEXT FROM audit_log UNION ALL SELECT coalesce(before::TEXT, '') || coalesce(after::TEXT, '')
         FROM config_changes UNION ALL SELECT doc::TEXT FROM config_versions",
    )
    .fetch_all(db.store.pool())
    .await?;
    said += &logged.join("");
    assert!(said.contains("core-ro") && said.contains("legacy-ro"));
    for secret in ["authpass123", "privpass123", "anotherpass1", "not-a-real-one"] {
        assert!(!said.contains(secret), "{secret}");
    }

    let r = c.send("DELETE", &format!("{URL}/{legacy}"), None).await?;
    assert!(r.status.is_success(), "{}", r.body);
    sqlx::query("UPDATE user_roles SET role_id = (SELECT id FROM roles WHERE name = 'Viewer')")
        .execute(db.store.pool())
        .await?;
    for path in [URL.to_owned(), one, format!("{URL}/choices")] {
        assert_eq!(c.send("GET", &path, None).await?.status, StatusCode::FORBIDDEN);
    }
    Ok(db.drop_db().await?)
}

#[tokio::test]
async fn a_host_only_gets_credentials_meant_for_it() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let hq = folder(&mut c, "HQ", 1).await?;
    let room = folder(&mut c, "Server room", hq).await?;
    let annex = folder(&mut c, "Annex", 1).await?;
    let core = host(&mut c, "core-sw-01", room).await?;
    let other = host(&mut c, "annex-sw-01", annex).await?;
    let hq_only = id(&c.ok("POST", URL, Some(v3("hq-ro", hq))).await?);
    let all = id(&c.ok("POST", URL, Some(v3("all-ro", 1))).await?);
    let group = id(&c
        .ok(
            "POST",
            "/api/v2/host-groups",
            Some(json!({"name": "UPSes", "conditions": [], "hosts": [other]})),
        )
        .await?);
    let mut power = v3("power", 1);
    power["folders"] = json!([]);
    power["host_groups"] = json!([group]);
    let power = id(&c.ok("POST", URL, Some(power)).await?);

    // What can be chosen, and where.
    let allowed = |v: &Value| -> Vec<(String, String)> {
        v.as_array()
            .into_iter()
            .flatten()
            .map(|x| {
                (
                    x["name"].as_str().unwrap_or_default().to_owned(),
                    x["allowed"].as_str().unwrap_or_default().to_owned(),
                )
            })
            .collect()
    };
    let pairs = |p: [(&str, &str); 3]| p.map(|(a, b)| (a.to_owned(), b.to_owned())).to_vec();
    for (query, want) in [
        (
            String::new(),
            [("all-ro", "yes"), ("hq-ro", "yes"), ("power", "yes")],
        ),
        (
            format!("?folder_id={room}"),
            [("all-ro", "yes"), ("hq-ro", "yes"), ("power", "some")],
        ),
        (
            "?folder_id=1".to_owned(),
            [("all-ro", "yes"), ("hq-ro", "some"), ("power", "some")],
        ),
        (
            format!("?folder_id={annex}"),
            [("all-ro", "yes"), ("hq-ro", "no"), ("power", "some")],
        ),
        (
            format!("?host_id={other}"),
            [("all-ro", "yes"), ("hq-ro", "no"), ("power", "yes")],
        ),
    ] {
        let r = c.ok("GET", &format!("{URL}/choices{query}"), None).await?;
        assert_eq!(allowed(&r), pairs(want), "{query}");
    }

    // Elsewhere it is refused, on a folder, a host and many hosts at once.
    let set = |ids: Value| Some(json!({"value": ids}));
    for path in [
        format!("/api/v2/folders/{annex}/{SETTING}"),
        format!("/api/v2/hosts/{other}/{SETTING}"),
    ] {
        let r = c.send("PUT", &path, set(json!([all, hq_only]))).await?;
        assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{path}");
        assert!(r.body.to_string().contains("hq-ro"), "{}", r.body);
    }
    let bulk =
        json!({"host_ids": [core, other], "settings": [{"key": "snmp.credentials", "value": [hq_only]}]});
    let r = c
        .send("POST", "/api/v2/hosts/bulk/preview", Some(bulk.clone()))
        .await?;
    assert!(r.body.to_string().contains("annex-sw-01"), "{}", r.body);
    let mut moving = bulk;
    moving["folder_id"] = json!(hq);
    let r = c.ok("POST", "/api/v2/hosts/bulk/preview", Some(moving)).await?;
    assert!(r.to_string().contains("hq-ro (set on the host)"), "{r}");
    let r = c
        .send(
            "PUT",
            &format!("/api/v2/hosts/{core}/{SETTING}"),
            set(json!([999_999])),
        )
        .await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.body);

    // A list for everything, in order; each host gets its part of it.
    c.ok(
        "PUT",
        &format!("/api/v2/folders/1/{SETTING}"),
        set(json!([power, hq_only, all])),
    )
    .await?;
    assert_eq!(usable(&db, core).await?, [hq_only, all]);
    assert_eq!(usable(&db, other).await?, [power, all]);
    let shown = c.ok("GET", &format!("{URL}/{hq_only}"), None).await?;
    assert_eq!(
        (&shown["hosts"], &shown["used_by"]),
        (&json!(1), &json!(["the folder All hosts"]))
    );
    // Someone moves the host: the credential does not come along.
    c.ok(
        "POST",
        &format!("/api/v2/hosts/{core}/move"),
        Some(json!({"folder_id": annex})),
    )
    .await?;
    assert_eq!(usable(&db, core).await?, [all]);

    // In use, and used as a place.
    let r = c.send("DELETE", &format!("{URL}/{all}"), None).await?;
    assert_eq!(r.status, StatusCode::CONFLICT);
    assert!(r.body.to_string().contains("the folder All hosts"), "{}", r.body);
    for path in [format!("/api/v2/folders/{room}"), format!("/api/v2/folders/{hq}")] {
        let r = c.send("DELETE", &path, None).await?;
        let want = if path.ends_with(&format!("/{hq}")) {
            StatusCode::CONFLICT
        } else {
            StatusCode::NO_CONTENT
        };
        assert_eq!(r.status, want, "{path} {}", r.body);
    }
    let r = c
        .send("DELETE", &format!("/api/v2/host-groups/{group}"), None)
        .await?;
    assert_eq!(r.status, StatusCode::CONFLICT);
    assert!(r.body.to_string().contains("power"), "{}", r.body);
    c.ok("DELETE", &format!("/api/v2/folders/1/{SETTING}"), None)
        .await?;
    c.ok("DELETE", &format!("{URL}/{all}"), None).await?;
    Ok(db.drop_db().await?)
}

#[tokio::test]
async fn people_limited_to_a_site_see_only_what_it_can_use() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let hq = folder(&mut c, "HQ", 1).await?;
    let annex = folder(&mut c, "Annex", 1).await?;
    let core = host(&mut c, "core-sw-01", hq).await?;
    for (name, at) in [("hq-ro", hq), ("annex-ro", annex)] {
        c.ok("POST", URL, Some(v3(name, at))).await?;
    }
    sqlx::query("DELETE FROM user_roles")
        .execute(db.store.pool())
        .await?;
    sqlx::query(
        "WITH r AS (INSERT INTO roles (name) VALUES ('Site admin') RETURNING id),
              g AS (INSERT INTO role_grants (role_id, permissions, everywhere)
                    SELECT id, '{inventory.edit,credentials.manage}', true FROM r)
         INSERT INTO user_roles (user_id, role_id) SELECT u.id, r.id FROM users u, r WHERE u.username = 'noc'",
    )
    .execute(db.store.pool())
    .await?;
    sqlx::query(
        "INSERT INTO user_scopes (user_id, folder_id) SELECT id, $1 FROM users WHERE username = 'noc'",
    )
    .bind(annex)
    .execute(db.store.pool())
    .await?;
    let r = c.ok("GET", &format!("{URL}/choices"), None).await?;
    assert_eq!(r.as_array().map(Vec::len), Some(1), "{r}");
    assert_eq!(r[0]["name"], "annex-ro");
    for query in [format!("host_id={core}"), format!("folder_id={hq}")] {
        let r = c.send("GET", &format!("{URL}/choices?{query}"), None).await?;
        assert_eq!(r.status, StatusCode::NOT_FOUND);
    }
    assert_eq!(c.send("GET", URL, None).await?.status, StatusCode::FORBIDDEN);
    Ok(db.drop_db().await?)
}

#[tokio::test]
async fn versions_keep_credentials_by_name() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let hq = folder(&mut c, "HQ", 1).await?;
    let ro = id(&c.ok("POST", URL, Some(v3("network-ro", hq))).await?);
    let old = id(&c.ok("POST", URL, Some(v3("old-ro", 1))).await?);
    let set = |ids: Value| Some(json!({"value": ids}));
    let there = format!("/api/v2/folders/{hq}/{SETTING}");
    c.ok("PUT", &there, set(json!([ro, old]))).await?;
    let rule = json!({"conditions": [], "settings": {"snmp.credentials": [old], "snmp.port": 1161}});
    let rule = id(&c
        .ok("POST", "/api/v2/rule-sets/access.snmp/rules", Some(rule))
        .await?);
    versions::save_now(&db.store).await?;
    let list = "/api/v2/config-versions";
    let good = id(&c.ok("GET", list, None).await?[0]);
    let doc = c.ok("GET", &format!("{list}/{good}/document"), None).await?;
    assert_eq!(doc["credentials"][0]["folders"], json!(["HQ"]));
    assert_eq!(
        doc["folders"][1]["settings"]["snmp.credentials"],
        json!(["network-ro", "old-ro"])
    );

    // A new name, another place, one gone and one more.
    c.ok("PUT", &format!("{URL}/{ro}"), Some(v3("core-ro", 1)))
        .await?;
    c.ok("PUT", &there, set(json!([ro]))).await?;
    c.ok("DELETE", &format!("/api/v2/rules/{rule}"), None).await?;
    c.ok("DELETE", &format!("{URL}/{old}"), None).await?;
    let newer = id(&c.ok("POST", URL, Some(v3("newer-ro", 1))).await?);

    let plan = c.ok("POST", &format!("{list}/{good}/preview"), None).await?;
    let done = c
        .ok(
            "POST",
            &format!("{list}/{good}/restore"),
            Some(json!({"based_on": plan["based_on"]})),
        )
        .await?;
    let kept = done["kept"].to_string();
    for name in ["old-ro", "newer-ro"] {
        assert!(kept.contains(name), "{done:#}");
    }
    let all = c.ok("GET", URL, None).await?;
    let names: Vec<&str> = all
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|x| x["name"].as_str())
        .collect();
    assert_eq!(names, ["network-ro", "newer-ro"]);
    assert_eq!(all[0]["id"], json!(ro));
    assert_eq!(all[0]["folders"][0]["id"], json!(hq));
    assert_eq!(
        all[0]["secrets_set"],
        json!(["auth_password", "privacy_password"])
    );
    assert_eq!(all[1]["id"], json!(newer));
    Ok(db.drop_db().await?)
}

/// A try goes where the credential may be used, and says what is wrong.
#[tokio::test]
async fn a_credential_is_tried_on_a_device() -> Result<()> {
    use sentinel_simdevice::{Access, Device, serve};
    const TEST: &str = "/api/v2/credentials/test";
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let sim = Device::from_text(include_str!(
        "../../sentinel-simdevice/devices/edgeswitch.snmprec"
    ))?;
    let sim = serve("127.0.0.1:0".parse()?, sim, Access::community("site-ro")).await?;
    let hq = folder(&mut c, "HQ", 1).await?;
    let annex = folder(&mut c, "Annex", 1).await?;
    let sw = host(&mut c, "core-sw-01", hq).await?;
    sqlx::query("UPDATE hosts SET address = '127.0.0.1' WHERE id = $1")
        .bind(sw)
        .execute(db.store.pool())
        .await?;
    let port = json!({"value": sim.addr.port()});
    c.ok(
        "PUT",
        &format!("/api/v2/hosts/{sw}/settings/snmp.port"),
        Some(port),
    )
    .await?;

    let new = |community: &str, folder: i64| json!({"name": "", "kind": "snmp_v2c", "community": community, "folders": [folder]});
    let body = json!({"host_id": sw, "credential": new("site-ro", hq)});
    let r = c.ok("POST", TEST, Some(body)).await?;
    assert_eq!(r["ok"], true, "{r}");
    assert_eq!(r["name"], "sim-edgeswitch");
    assert_eq!(r["message"], "core-sw-01 accepts it.");
    assert!(r["time_ms"].as_f64().is_some_and(|t| t > 0.0));

    // Not to a host elsewhere, and nothing is asked there.
    let asked = sim.device.requests();
    let body = json!({"host_id": sw, "credential": new("site-ro", annex)});
    let r = c.send("POST", TEST, Some(body)).await?;
    assert!(r.body["error"]["fields"]["host_id"].is_string(), "{}", r.body);
    assert_eq!(sim.device.requests(), asked);

    // A saved one remembers how it went; a change of it uses what is saved.
    let mut saved = new("wrong", hq);
    saved["name"] = json!("site");
    let one = id(&c.ok("POST", URL, Some(saved)).await?);
    let r = c
        .ok("POST", TEST, Some(json!({"host_id": sw, "credential_id": one})))
        .await?;
    assert_eq!((&r["ok"], &r["name"]), (&json!(false), &Value::Null));
    let said = r["message"].as_str().unwrap_or_default().to_owned();
    assert!(said.starts_with("No answer."), "{said}");
    let view = c.ok("GET", &format!("{URL}/{one}"), None).await?;
    assert_eq!(view["last_failed"]["error"], said);
    assert_eq!(view["last_failed"]["host"]["name"], "core-sw-01");
    let mut fixed = new("site-ro", hq);
    fixed["name"] = json!("site");
    c.ok("PUT", &format!("{URL}/{one}"), Some(fixed.clone())).await?;
    fixed.as_object_mut().expect("object").remove("community");
    let body = json!({"host_id": sw, "credential_id": one, "credential": fixed});
    assert_eq!(c.ok("POST", TEST, Some(body)).await?["ok"], true);
    let saved = json!({"host_id": sw, "credential_id": one});
    assert_eq!(c.ok("POST", TEST, Some(saved.clone())).await?["ok"], true);
    let view = c.ok("GET", &format!("{URL}/{one}"), None).await?;
    assert_eq!(view["last_worked"]["host"]["name"], "core-sw-01");

    let logged: Vec<(String, String)> = sqlx::query_as(
        "SELECT outcome, detail::TEXT FROM audit_log WHERE action = 'credential.test' ORDER BY id",
    )
    .fetch_all(db.store.pool())
    .await?;
    assert_eq!(logged.len(), 4);
    assert!(logged.iter().all(|(_, d)| !d.contains("site-ro")));

    // Accepted, but with nothing to read, is not good enough.
    sim.device.change(|tree| tree.clear());
    let r = c.ok("POST", TEST, Some(saved.clone())).await?;
    assert_eq!(r["ok"], false);
    let said = r["message"].as_str().unwrap_or_default();
    assert!(
        said.starts_with("The device answers, but gives no data."),
        "{said}"
    );

    // It is not for everyone.
    sqlx::query("UPDATE user_roles SET role_id = (SELECT id FROM roles WHERE name = 'Viewer')")
        .execute(db.store.pool())
        .await?;
    assert_eq!(
        c.send("POST", TEST, Some(saved)).await?.status,
        StatusCode::FORBIDDEN
    );
    Ok(db.drop_db().await?)
}

/// Before a device is a host: what it is, with the credentials of the
/// folder it will be in.
#[tokio::test]
async fn a_device_says_what_it_is_before_it_is_added() -> Result<()> {
    use sentinel_simdevice::{Access, Device, serve};
    const DETECT: &str = "/api/v2/devices/detect";
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let sim = Device::from_text(include_str!("../../sentinel-simdevice/devices/cisco.snmprec"))?;
    let sim = serve("127.0.0.1:0".parse()?, sim, Access::community("site-ro")).await?;
    let hq = folder(&mut c, "HQ", 1).await?;
    let annex = folder(&mut c, "Annex", 1).await?;
    let look = |folder: i64, ids: &[i64]| {
        Some(
            json!({"address": "127.0.0.1", "port": sim.addr.port(), "folder_id": folder, "credential_ids": ids}),
        )
    };
    // Nothing to try yet.
    assert_eq!(
        c.send("POST", DETECT, look(hq, &[])).await?.status,
        StatusCode::CONFLICT
    );
    let mut made = Vec::new();
    for (name, community) in [("a-wrong", "wrong"), ("site", "site-ro")] {
        let new = json!({"name": name, "kind": "snmp_v2c", "community": community, "folders": [hq]});
        made.push(id(&c.ok("POST", URL, Some(new)).await?));
    }

    let r = c.ok("POST", DETECT, look(hq, &[])).await?;
    assert_eq!(r["ok"], true, "{r:#}");
    assert_eq!(r["credential"]["name"], "site");
    assert_eq!(r["tried"][0]["name"], "a-wrong");
    assert_eq!(r["profile"]["id"], "cisco-ios");
    let facts = &r["facts"];
    assert_eq!(
        (&facts["vendor"], &facts["model"]),
        (&json!("Cisco"), &json!("WS-C2960X-24TS-L"))
    );
    assert_eq!(
        (&facts["serial"], &facts["name"]),
        (&json!("SIMSERIAL002"), &json!("sim-cisco"))
    );
    assert!(r["uptime_seconds"].as_i64().is_some_and(|u| u >= 987_654));
    assert!(r["suggested_name"].is_string());

    // Only where the credential may be used: nothing is sent.
    let asked = sim.device.requests();
    let refused = c.send("POST", DETECT, look(annex, &[made[1]])).await?;
    assert!(
        refused.body["error"]["fields"]["credential_ids"].is_string(),
        "{}",
        refused.body
    );
    assert_eq!(
        c.send("POST", DETECT, look(annex, &[])).await?.status,
        StatusCode::CONFLICT
    );
    assert_eq!(sim.device.requests(), asked);
    let r = c.ok("POST", DETECT, look(hq, &made[..1])).await?;
    assert_eq!((&r["ok"], &r["profile"]), (&json!(false), &Value::Null));
    assert!(r["message"].as_str().is_some_and(|m| m.starts_with("No answer.")));
    assert_eq!(r["answered"], false);
    let logged: i64 = sqlx::query_scalar("SELECT count(*) FROM audit_log WHERE action = 'credential.detect'")
        .fetch_one(db.store.pool())
        .await?;
    assert_eq!(logged, 2);
    // It takes the credential and gives nothing: no green check for that.
    let mut all = Default::default();
    sim.device.change(|tree| all = std::mem::take(tree));
    let r = c.ok("POST", DETECT, look(hq, &made)).await?;
    assert_eq!((&r["ok"], &r["answered"]), (&json!(false), &json!(true)), "{r:#}");
    assert_eq!((&r["credential"], &r["offers"]), (&Value::Null, &json!([])));
    let said = r["message"].as_str().unwrap_or_default();
    assert!(
        said.starts_with("The device answers, but gives no data."),
        "{said}"
    );
    sim.device.change(|tree| *tree = all);
    // Where cloud servers keep their secrets, and other places without devices.
    for (path, extra) in [
        (DETECT, json!({"port": 161})),
        ("/api/v2/hosts/several/look", json!({})),
    ] {
        for address in ["169.254.169.254", "0.0.0.0", "224.0.0.1"] {
            let mut ask = json!({"address": address, "folder_id": hq});
            if let (Some(ask), Some(extra)) = (ask.as_object_mut(), extra.as_object()) {
                ask.extend(extra.clone());
            }
            let r = c.send("POST", path, Some(ask)).await?;
            assert!(
                r.body["error"]["fields"]["address"].is_string(),
                "{path}: {}",
                r.body
            );
        }
    }

    // Added with what was found, the host tries the credential that worked.
    let site = made[1];
    let add = |name: &str, folder: i64| {
        Some(
            json!({"name": name, "kind": "network", "address": "10.20.0.9", "folder_id": folder,
            "credential_id": site, "services": [
                {"kind": "snmp", "name": "CPU", "params": {"part": "health", "metric": "cpu_pct", "instance": ""}}]}),
        )
    };
    let new = c.ok("POST", "/api/v2/hosts", add("dist-sw-01", hq)).await?;
    let own = format!("/api/v2/hosts/{}/settings", id(&new));
    let tries = |all: &Value| {
        let found = all
            .as_array()
            .and_then(|a| a.iter().find(|s| s["key"] == "snmp.credentials"));
        found.map(|s| (s["value"].clone(), s["set_here"].clone()))
    };
    let set = c.ok("GET", &own, None).await?;
    assert_eq!(tries(&set), Some((json!([site]), json!(true))));
    // "SNMP answers" came along.
    let services = c
        .ok("GET", &format!("/api/v2/hosts/{}/services", id(&new)), None)
        .await?;
    assert_eq!(services.as_array().map(Vec::len), Some(2));
    // Nothing is added where it may not be used.
    let refused = c.send("POST", "/api/v2/hosts", add("annex-sw-01", annex)).await?;
    assert!(
        refused.body["error"]["fields"]["credential_id"].is_string(),
        "{}",
        refused.body
    );
    // A folder that tries it anyway is enough.
    let of_hq = format!("/api/v2/folders/{hq}/settings/snmp.credentials");
    c.ok("PUT", &of_hq, Some(json!({"value": made}))).await?;
    let new = c.ok("POST", "/api/v2/hosts", add("dist-sw-02", hq)).await?;
    let set = c
        .ok("GET", &format!("/api/v2/hosts/{}/settings", id(&new)), None)
        .await?;
    assert_eq!(tries(&set), Some((json!(made), json!(false))));

    // A host that was never read.
    let sw = host(&mut c, "core-sw-01", hq).await?;
    let known = c.ok("GET", &format!("/api/v2/hosts/{sw}/device"), None).await?;
    assert_eq!(known, json!({"device": null, "changes": []}));
    // Read, it says what type of host it is.
    sqlx::query("INSERT INTO snmp_devices (host_id, profile) VALUES ($1, 'ups')")
        .bind(sw)
        .execute(db.store.pool())
        .await?;
    let known = c.ok("GET", &format!("/api/v2/hosts/{sw}/device"), None).await?;
    assert_eq!(known["device"]["kind"], "ups");
    sqlx::query("UPDATE user_roles SET role_id = (SELECT id FROM roles WHERE name = 'Viewer')")
        .execute(db.store.pool())
        .await?;
    assert_eq!(
        c.send("POST", DETECT, look(hq, &[])).await?.status,
        StatusCode::FORBIDDEN
    );
    Ok(db.drop_db().await?)
}

#[tokio::test]
async fn ssh_signs_in_and_remembers_who_answered() -> Result<()> {
    use sentinel_simdevice::ssh::host_key;
    use sentinel_simdevice::{Cli, serve_ssh};
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let switch = serve_ssh(Cli::cisco(), host_key(false)?).await?;
    let core = host(&mut c, "core-sw-01", 1).await?;
    let ssh = json!({"name": "config-backup", "kind": "ssh", "user": "sentinel", "password": "example-password",
                     "enable": true, "enable_password": "example-enable", "folders": [1]});
    let made = c.ok("POST", URL, Some(ssh.clone())).await?;
    assert_eq!(made["secrets_set"], json!(["enable_password", "password"]));
    assert_eq!(
        (&made["sign_in"], &made["encrypted"]),
        (&json!("password"), &json!(true))
    );
    let snmp = id(&c.ok("POST", URL, Some(v3("network-ro", 1))).await?);

    // Each setting takes its own kind, and the choices say which those are.
    let set = |key: &str| format!("/api/v2/hosts/{core}/settings/{key}");
    for (key, wrong) in [("ssh.credentials", snmp), ("snmp.credentials", id(&made))] {
        let r = c.send("PUT", &set(key), Some(json!({"value": [wrong]}))).await?;
        assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{key}: {}", r.body);
    }
    c.ok(
        "PUT",
        &set("ssh.credentials"),
        Some(json!({"value": [id(&made)]})),
    )
    .await?;
    for (query, want) in [("", "network-ro"), ("?for=ssh", "config-backup")] {
        let r = c.ok("GET", &format!("{URL}/choices{query}"), None).await?;
        assert_eq!(
            (r.as_array().map(Vec::len), &r[0]["name"]),
            (Some(1), &json!(want))
        );
    }
    let now = c.ok("GET", &format!("{URL}/{}", id(&made)), None).await?;
    assert_eq!(
        (&now["hosts"], &now["used_by"]),
        (&json!(1), &json!(["the host core-sw-01"]))
    );
    let r = c.send("DELETE", &format!("{URL}/{}", id(&made)), None).await?;
    assert_eq!(r.status, StatusCode::CONFLICT);

    // The test goes to the port of the setting, and keeps who answered.
    c.ok(
        "PUT",
        &format!("/api/v2/hosts/{core}"),
        Some(
            json!({"name": "core-sw-01", "folder_id": 1, "address": "127.0.0.1", "check": {"mode": "icmp"}}),
        ),
    )
    .await?;
    c.ok(
        "PUT",
        &set("ssh.port"),
        Some(json!({"value": switch.addr.port()})),
    )
    .await?;
    let test = Some(json!({"host_id": core, "credential_id": id(&made)}));
    let r = c.ok("POST", &format!("{URL}/test"), test.clone()).await?;
    assert_eq!((&r["ok"], &r["name"]), (&json!(true), &json!("acc-sw-01")), "{r}");
    let key = async || -> Result<sentinel_store::ssh_keys::Known> {
        let mut conn = db.store.pool().acquire().await?;
        sentinel_store::ssh_keys::get(&mut conn, core)
            .await?
            .ok_or_else(|| anyhow::anyhow!("no key"))
    };
    let first = key().await?;
    assert!(first.fingerprint.starts_with("SHA256:") && first.new_kind.is_none());

    // Somebody else at that address gets no password, until a person says so.
    let other = serve_ssh(Cli::cisco(), host_key(false)?).await?;
    c.ok("PUT", &set("ssh.port"), Some(json!({"value": other.addr.port()})))
        .await?;
    for _ in 0..2 {
        let r = c.ok("POST", &format!("{URL}/test"), test.clone()).await?;
        assert!(
            r["message"]
                .as_str()
                .is_some_and(|m| m.contains("another SSH key")),
            "{r}"
        );
    }
    assert_eq!(other.seen().passwords, 0);
    let now = key().await?;
    assert_eq!(now.fingerprint, first.fingerprint);
    let told: i64 = sqlx::query_scalar("SELECT count(*) FROM audit_log WHERE action = 'ssh.key_changed'")
        .fetch_one(db.store.pool())
        .await?;
    assert_eq!(told, 1);
    let mut conn = db.store.pool().acquire().await?;
    let new = now.new_fingerprint.unwrap_or_default();
    assert_eq!(
        sentinel_store::ssh_keys::accept(&mut conn, core, "SHA256:x").await?,
        None
    );
    assert_eq!(
        sentinel_store::ssh_keys::accept(&mut conn, core, &new).await?,
        Some(first.fingerprint)
    );
    drop(conn);
    let r = c.ok("POST", &format!("{URL}/test"), test).await?;
    assert_eq!(r["ok"], true, "{r}");

    // With a key: its public half can be read, the rest not.
    let mine = host_key(false)?.to_openssh(Default::default())?;
    let with = json!({"name": "by-key", "kind": "ssh", "user": "sentinel", "sign_in": "key", "private_key": *mine, "folders": [1]});
    let made = c.ok("POST", URL, Some(with.clone())).await?;
    assert!(
        made["public_key"]
            .as_str()
            .is_some_and(|k| k.starts_with("ssh-ed25519 ")),
        "{made}"
    );
    assert_eq!(made["secrets_set"], json!(["private_key"]));
    let mut bad = with;
    bad["private_key"] = json!("hello");
    bad["name"] = json!("bad");
    let r = c.send("POST", URL, Some(bad)).await?;
    assert!(r.body["error"]["fields"]["private_key"].is_string(), "{}", r.body);
    let said = c.ok("GET", URL, None).await?.to_string();
    assert!(
        !said.contains("PRIVATE KEY") && !said.contains("example-"),
        "{said}"
    );
    Ok(db.drop_db().await?)
}

/// Before a device is a host: who its neighbors are, and what it is behind.
#[tokio::test]
async fn a_device_tells_of_its_neighbors_before_it_is_added() -> Result<()> {
    use sentinel_simdevice::{Access, Device, serve};
    const AROUND: &str = "/api/v2/devices/around";
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let sim = Device::from_text(include_str!(
        "../../sentinel-simdevice/devices/edgeswitch.snmprec"
    ))?;
    let sim = serve("127.0.0.1:0".parse()?, sim, Access::community("site-ro")).await?;
    let hq = folder(&mut c, "HQ", 1).await?;
    let annex = folder(&mut c, "Annex", 1).await?;
    let new = json!({"name": "site", "kind": "snmp_v2c", "community": "site-ro", "folders": [hq]});
    let site = id(&c.ok("POST", URL, Some(new)).await?);
    let ask = |folder: i64, leads: bool| {
        Some(
            json!({"address": "127.0.0.1", "port": sim.addr.port(), "folder_id": folder,
                    "credential_id": site, "leads": leads}),
        )
    };
    // Nobody Sentinel knows, and it gave no address: nothing to add.
    let r = c.ok("POST", AROUND, ask(hq, true)).await?;
    assert_eq!(r, json!({"first": false, "near": []}));

    let core = json!({"folder_id": hq, "name": "sim-core", "kind": "network", "address": "10.20.0.1", "check_mode": "none"});
    let core = id(&c.ok("POST", "/api/v2/hosts", Some(core)).await?);
    let r = c.ok("POST", AROUND, ask(hq, true)).await?;
    let one = &r["near"][0];
    assert_eq!(
        (&one["host_id"], &one["name"], &one["ports"], &one["side"]),
        (&json!(core), &json!("sim-core"), &json!(["0/48"]), &Value::Null),
        "{r:#}"
    );
    // An access point is behind the switch it hears.
    let r = c.ok("POST", AROUND, ask(hq, false)).await?;
    assert_eq!(r["near"][0]["side"], "through");
    // So is a switch, once it is known where the core is.
    c.ok("PUT", "/api/v2/system/place", Some(json!({"host_id": core})))
        .await?;
    let r = c.ok("POST", AROUND, ask(hq, true)).await?;
    assert_eq!(r["near"][0]["side"], "through");

    // Only where the credential may be used: nothing is sent.
    let asked = sim.device.requests();
    let refused = c.send("POST", AROUND, ask(annex, true)).await?;
    assert_eq!(
        refused.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        refused.body
    );
    assert_eq!(sim.device.requests(), asked);
    Ok(db.drop_db().await?)
}
