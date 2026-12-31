//! MIB files over the API: adding, looking up, deleting.
//! They need a database (`SENTINEL_TEST_DATABASE_URL`; the tests pass
//! without one; see `scripts/test-db.sh`).

use std::net::SocketAddr;
use std::sync::Arc;

use anyhow::{Context, Result};
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Request, StatusCode, header};
use base64::Engine;
use http_body_util::BodyExt;
use secrecy::SecretString;
use sentinel_server::accounts::breach::BreachChecker;
use sentinel_server::accounts::password::Hasher;
use sentinel_server::accounts::{Accounts, NewAccount};
use sentinel_server::api::security::default_trusted_proxies;
use sentinel_server::secrets::{KeyRing, SecretKey};
use sentinel_server::settings::Settings;
use sentinel_server::{AppState, app};
use sentinel_simdevice::{Access, Cell, Device, serve};
use sentinel_store::audit::{Actor, Origin};
use sentinel_store::snmp_devices::{self, SnmpDevice};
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

const URL: &str = "/api/v2/mibs";

fn file(name: &str, content: &[u8]) -> Value {
    json!({ "name": name, "content": base64::engine::general_purpose::STANDARD.encode(content) })
}

const POWER: &str = r#"EXAMPLE-POWER-MIB DEFINITIONS ::= BEGIN
IMPORTS OBJECT-TYPE, Integer32 FROM SNMPv2-SMI
        examplePower FROM EXAMPLE-PRODUCTS-MIB;
exLoad OBJECT-TYPE
    SYNTAX Integer32 (0..100) UNITS "percent" MAX-ACCESS read-only STATUS current
    DESCRIPTION "How much is used."
    ::= { examplePower 1 }
END
"#;
const PRODUCTS: &str = "EXAMPLE-PRODUCTS-MIB DEFINITIONS ::= BEGIN
IMPORTS enterprises FROM SNMPv2-SMI;
examplePower OBJECT IDENTIFIER ::= { enterprises 99999 }
END
";

#[tokio::test]
async fn files_are_added_looked_up_and_deleted() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let all = c.ok("GET", URL, None).await?;
    assert_eq!(all["files"], json!([]));
    let shipped = all["shipped"].as_array().context("a list")?;
    assert!(shipped.iter().any(|m| m["name"] == "IF-MIB" && m["values"] == 53));

    // The file it needs is named.
    let added = c
        .ok(
            "POST",
            URL,
            Some(json!({ "files": [
                file("power.mib", POWER.as_bytes()),
                file("readme.txt", b"Hello"),
                file("if.mib", b"IF-MIB DEFINITIONS ::= BEGIN END"),
                file("again.mib", POWER.as_bytes()),
            ] })),
        )
        .await?;
    let short: Vec<(&str, &str, &str)> = added
        .as_array()
        .context("a list")?
        .iter()
        .map(|f| {
            let t = |k: &str| f[k].as_str().unwrap_or_default();
            (t("file"), t("result"), t("message"))
        })
        .collect();
    assert_eq!(
        short,
        [
            ("power.mib", "added", ""),
            ("readme.txt", "refused", "There is no MIB in this file."),
            ("if.mib", "shipped", ""),
            (
                "again.mib",
                "refused",
                "EXAMPLE-POWER-MIB is in another of these files too."
            ),
        ]
    );
    assert_eq!(added[0]["modules"][0]["missing"], json!(["EXAMPLE-PRODUCTS-MIB"]));
    let search = format!("{URL}/search?q=exload");
    assert_eq!(c.ok("GET", &search, None).await?, json!([]));

    // With it, everything has its place.
    let added = c
        .ok(
            "POST",
            URL,
            Some(json!({ "files": [file("products.my", PRODUCTS.as_bytes())] })),
        )
        .await?;
    assert_eq!(added[0]["result"], "added");
    let found = c.ok("GET", &search, None).await?;
    assert_eq!(found[0]["oid"], "1.3.6.1.4.1.99999.1");
    assert_eq!(
        (&found[0]["units"], &found[0]["kind"]),
        (&json!("percent"), &json!("value"))
    );
    let there = c.ok("GET", &format!("{URL}/tree?at=examplePower"), None).await?;
    assert_eq!(there["below"][0]["name"], "exLoad");
    let above = there["above"].as_array().context("a list")?;
    assert_eq!(above.last().context("some")?["name"], "enterprises");
    let module = c
        .ok("GET", &format!("{URL}/modules/EXAMPLE-POWER-MIB"), None)
        .await?;
    assert_eq!(module["values"][0]["name"], "exLoad");
    let r = c.send("GET", &format!("{URL}/tree?at=noSuchThing"), None).await?;
    assert_eq!(r.status, StatusCode::NOT_FOUND);

    // The same module again takes the place of the file.
    let broken = POWER.replace("::= { examplePower 1 }", "::= examplePower 1 }");
    let added = c
        .ok(
            "POST",
            URL,
            Some(json!({ "files": [file("power2.mib", broken.as_bytes())] })),
        )
        .await?;
    assert_eq!(added[0]["result"], "replaced");
    let line = |p: &Value| p["line"] == 7 && p["serious"] == true;
    let problems = added[0]["problems"].as_array().context("a list")?;
    assert!(problems.iter().any(line), "{problems:?}");
    let all = c.ok("GET", URL, None).await?;
    let files = all["files"].as_array().context("a list")?;
    assert_eq!(files.len(), 2);
    assert_eq!(
        (&files[0]["file"], &files[0]["added_by"]),
        (&json!("power2.mib"), &json!("noc"))
    );
    let one = format!("{URL}/{}", files[0]["id"]);
    let again = c.ok("GET", &format!("{one}/problems"), None).await?;
    assert_eq!(&again, &added[0]["problems"]);

    c.ok("DELETE", &one, None).await?;
    assert_eq!(c.send("DELETE", &one, None).await?.status, StatusCode::NOT_FOUND);
    assert_eq!(c.ok("GET", &search, None).await?, json!([]));

    // Only those who may change settings.
    sqlx::query("UPDATE user_roles SET role_id = (SELECT id FROM roles WHERE name = 'Viewer')")
        .execute(db.store.pool())
        .await?;
    c.ok("GET", URL, None).await?;
    let upload = json!({ "files": [file("products.my", PRODUCTS.as_bytes())] });
    let r = c.send("POST", URL, Some(upload)).await?;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    let left = files
        .iter()
        .find(|f| f["file"] == "products.my")
        .context("there")?;
    let r = c.send("DELETE", &format!("{URL}/{}", left["id"]), None).await?;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    Ok(())
}

/// Adds a host whose device is `sim` and has answered before.
async fn host(c: &mut Client, db: &TestDb, port: u16) -> Result<i64> {
    let id = |v: Value| v["id"].as_i64().context("an id");
    let new =
        json!({"name": "core-sw-01", "folder_id": 1, "address": "10.20.0.7", "check": {"mode": "icmp"}});
    let host = id(c.ok("POST", "/api/v2/hosts", Some(new)).await?)?;
    let site = json!({"name": "site", "kind": "snmp_v2c", "community": "site-ro", "folders": [1]});
    let credential = id(c.ok("POST", "/api/v2/credentials", Some(site)).await?)?;
    c.ok(
        "PUT",
        &format!("/api/v2/hosts/{host}/settings/snmp.port"),
        Some(json!({ "value": port })),
    )
    .await?;
    let mut conn = db.store.pool().acquire().await?;
    sqlx::query("UPDATE hosts SET address = '127.0.0.1' WHERE id = $1")
        .bind(host)
        .execute(&mut *conn)
        .await?;
    snmp_devices::answered(&mut conn, host, credential).await?;
    Ok(host)
}

#[tokio::test]
async fn a_device_is_asked_by_name() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let sim = Device::from_text(include_str!(
        "../../sentinel-simdevice/devices/edgeswitch.snmprec"
    ))?;
    let sim = serve("127.0.0.1:0".parse()?, sim, Access::community("site-ro")).await?;
    let host = host(&mut c, &db, sim.addr.port()).await?;
    let url = format!("/api/v2/hosts/{host}/tools/snmp");

    let r = c.ok("POST", &url, Some(json!({"at": "sysName"}))).await?;
    assert_eq!(
        (&r["ok"], &r["credential"]),
        (&json!(true), &json!("site")),
        "{r:#}"
    );
    assert_eq!(r["values"][0]["name"], "SNMPv2-MIB::sysName.0");
    assert_eq!(r["message"], "core-sw-01 gave 1 value.");
    let r = c
        .ok("POST", &url, Some(json!({"at": "ifOperStatus", "walk": true})))
        .await?;
    assert_eq!(r["more"], false);
    let first = &r["values"][0];
    assert!(
        first["name"]
            .as_str()
            .unwrap_or_default()
            .starts_with("IF-MIB::ifOperStatus."),
        "{first}"
    );
    assert!(
        ["up (1)", "down (2)"].iter().any(|v| first["value"] == *v),
        "{first}"
    );
    let r = c.ok("POST", &url, Some(json!({"at": "ifOperStatus"}))).await?;
    assert_eq!(
        (&r["ok"], &r["values"]),
        (&json!(true), &json!([])),
        "a column has no value itself"
    );

    // A check of one value takes the name too, and keeps the number.
    let checks = format!("/api/v2/hosts/{host}/services");
    let up = |oid: &str| {
        json!({"name": "Up for", "kind": "snmp",
               "params": {"part": "value", "oid": oid, "warn_low": 30_000}})
    };
    for (oid, says) in [
        ("noSuchName.0", "a name from a MIB file"),
        ("1.3.6.1.6.3.18.1.1.1.2.1", "a password"),
        ("1.3.6.1.4.1.4413.1.1.8.1.7.1.8.1", "a password"),
    ] {
        let r = c.send("POST", &checks, Some(up(oid))).await?;
        assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(r.body.to_string().contains(says), "{}", r.body);
    }
    let made = c.ok("POST", &checks, Some(up("sysUpTime.0"))).await?;
    assert_eq!(made["params"]["oid"], "1.3.6.1.2.1.1.3.0", "{made:#}");
    let change = json!({"name": "Name", "params": {"part": "value", "oid": "SNMPv2-MIB::sysName.0",
                        "expect": "core-sw-01", "compare": "is"}});
    let made = c
        .ok("PUT", &format!("/api/v2/services/{}", made["id"]), Some(change))
        .await?;
    assert_eq!(made["params"]["oid"], "1.3.6.1.2.1.1.5.0", "{made:#}");

    let r = c.send("POST", &url, Some(json!({"at": "noSuchName"}))).await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    let asked: i64 = sqlx::query_scalar("SELECT count(*) FROM audit_log WHERE action = 'tools.snmp'")
        .fetch_one(db.store.pool())
        .await?;
    assert_eq!(asked, 3);
    sqlx::query("UPDATE user_roles SET role_id = (SELECT id FROM roles WHERE name = 'Viewer')")
        .execute(db.store.pool())
        .await?;
    let r = c.send("POST", &url, Some(json!({"at": "sysName"}))).await?;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    Ok(())
}

const COOLER: &str = r#"EXAMPLE-COOLER-MIB DEFINITIONS ::= BEGIN
IMPORTS OBJECT-TYPE, Integer32, Counter32, enterprises FROM SNMPv2-SMI
        DisplayString FROM SNMPv2-TC;
exCooler OBJECT IDENTIFIER ::= { enterprises 32473 9 }
exCoolerMode OBJECT-TYPE
    SYNTAX INTEGER { cooling(1), heating(2) } MAX-ACCESS read-only STATUS current
    DESCRIPTION "What it does." ::= { exCooler 1 }
exCoolerTemperature OBJECT-TYPE
    SYNTAX Integer32 UNITS "0.1 degrees Celsius" MAX-ACCESS read-only STATUS current
    DESCRIPTION "How cold it is." ::= { exCooler 2 }
exCoolerStarts OBJECT-TYPE
    SYNTAX Counter32 MAX-ACCESS read-only STATUS current
    DESCRIPTION "How often it started." ::= { exCooler 3 }
exCoolerHumidity OBJECT-TYPE
    SYNTAX Integer32 UNITS "percent" MAX-ACCESS read-only STATUS current
    DESCRIPTION "This model has none." ::= { exCooler 4 }
exCoolerFanTable OBJECT-TYPE
    SYNTAX SEQUENCE OF ExCoolerFanEntry MAX-ACCESS not-accessible STATUS current
    DESCRIPTION "Fans." ::= { exCooler 5 }
exCoolerFanEntry OBJECT-TYPE
    SYNTAX ExCoolerFanEntry MAX-ACCESS not-accessible STATUS current
    DESCRIPTION "A fan." INDEX { exCoolerFanIndex } ::= { exCoolerFanTable 1 }
ExCoolerFanEntry ::= SEQUENCE {
    exCoolerFanIndex Integer32, exCoolerFanName DisplayString, exCoolerFanState INTEGER }
exCoolerFanIndex OBJECT-TYPE
    SYNTAX Integer32 MAX-ACCESS not-accessible STATUS current
    DESCRIPTION "Which." ::= { exCoolerFanEntry 1 }
exCoolerFanName OBJECT-TYPE
    SYNTAX DisplayString MAX-ACCESS read-only STATUS current
    DESCRIPTION "Its name." ::= { exCoolerFanEntry 2 }
exCoolerFanState OBJECT-TYPE
    SYNTAX INTEGER { normal(1), failed(2), notPresent(3), resting(4) } MAX-ACCESS read-only STATUS current
    DESCRIPTION "How it is." ::= { exCoolerFanEntry 3 }
END
"#;

/// From a vendor's file to checks of a device: the whole way.
#[tokio::test]
async fn checks_are_made_out_of_a_mib() -> Result<()> {
    use sentinel_simdevice::Value as V;
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    c.ok(
        "POST",
        URL,
        Some(json!({ "files": [file("cooler.mib", COOLER.as_bytes())] })),
    )
    .await?;
    let sim = Device::from_text(include_str!(
        "../../sentinel-simdevice/devices/edgeswitch.snmprec"
    ))?;
    let sim = serve("127.0.0.1:0".parse()?, sim, Access::community("site-ro")).await?;
    let at = |n: &str| format!("1.3.6.1.4.1.32473.9.{n}");
    for (n, v) in [
        ("1.0", V::Integer(1)),
        ("2.0", V::Integer(215)),
        ("3.0", V::Counter32(7)),
        ("5.1.2.1", V::OctetString(b"Left".to_vec().into())),
        ("5.1.2.2", V::OctetString(b"Right".to_vec().into())),
        ("5.1.3.1", V::Integer(1)),
        ("5.1.3.2", V::Integer(2)),
    ] {
        sim.device.set(&at(n), Cell::Fixed(v))?;
    }
    let host = host(&mut c, &db, sim.addr.port()).await?;
    let look = json!({"host_id": host, "module": "EXAMPLE-COOLER-MIB"});
    let look_url = "/api/v2/snmp-checks/look";
    let r = c.send("POST", look_url, Some(look.clone())).await?;
    assert_eq!(
        r.status,
        StatusCode::CONFLICT,
        "nobody has looked at it: {}",
        r.body
    );
    let known = SnmpDevice {
        profile: Some("generic".to_owned()),
        object_id: Some("1.3.6.1.4.1.32473.9.77".to_owned()),
        description: Some("Cooler 3000".to_owned()),
        looked_at: Some(1),
        ..SnmpDevice::default()
    };
    let mut conn = db.store.pool().acquire().await?;
    snmp_devices::looked(&mut conn, host, &known).await?;
    drop(conn);

    let r = c.ok("POST", look_url, Some(look.clone())).await?;
    assert_eq!(r["message"], "core-sw-01 has 5 of the 6 values.", "{r:#}");
    let short: Vec<(&str, bool, u64)> = r["values"]
        .as_array()
        .context("a list")?
        .iter()
        .map(|v| {
            (
                v["check"]["name"].as_str().unwrap_or_default(),
                v["useful"] == true,
                v["rows"].as_u64().unwrap_or_default(),
            )
        })
        .collect();
    assert_eq!(
        short,
        [
            ("Temperature", true, 1),
            ("Fan state {label}", true, 2),
            ("Mode", false, 1),
            ("Fan name {label}", false, 2),
            ("Starts", false, 1),
        ]
    );
    let (temperature, fan) = (&r["values"][0]["check"], &r["values"][1]["check"]);
    assert_eq!(
        (&temperature["unit"], &temperature["scale"]),
        (&json!("C"), &json!(0.1))
    );
    assert_eq!(fan["label"], at("5.1.2"));
    assert_eq!(
        fan["states"][3],
        json!({"value": 4, "word": "resting", "state": null})
    );
    assert_eq!(
        r["values"][4]["not_a_check"],
        "It only counts up, so there is no value to compare."
    );

    // What someone chose, with limits of their own.
    let mut temperature = temperature.clone();
    temperature["thresholds"] = json!({"high": {"warning": 20, "critical": 30}});
    let make = "/api/v2/snmp-checks/profile";
    let body = json!({"host_id": host, "checks": [temperature, fan], "name": "Cooler 3000"});
    let made = c.ok("POST", make, Some(body)).await?;
    assert_eq!(
        (&made["id"], &made["adds_to"]),
        (&json!("cooler-3000"), &json!(false))
    );
    let source = made["source"].as_str().context("a file")?;
    assert!(source.contains("object_id: 1.3.6.1.4.1.32473.9.77"), "{source}");
    let profiles = "/api/v2/device-profiles";
    let try_it = json!({"host_id": host, "source": source});
    let tried = c.ok("POST", &format!("{profiles}/test"), Some(try_it)).await?;
    let mut got: Vec<(&str, &str, &str)> = tried["values"]
        .as_array()
        .context("a list")?
        .iter()
        .map(|v| {
            let t = |k: &str| v[k].as_str().unwrap_or_default();
            (t("name"), t("now"), t("state"))
        })
        .filter(|(n, ..)| *n == "Temperature" || n.starts_with("Fan state"))
        .collect();
    got.sort_unstable();
    let names: Vec<(&str, &str)> = got.iter().map(|(n, _, s)| (*n, *s)).collect();
    assert_eq!(
        names,
        [
            ("Fan state Left", "ok"),
            ("Fan state Right", "critical"),
            ("Temperature", "warning")
        ],
        "{got:?}"
    );

    // Once it is saved, more goes into the same one.
    let url = format!("{profiles}/cooler-3000");
    c.ok("PUT", &url, Some(json!({ "source": source }))).await?;
    let mut conn = db.store.pool().acquire().await?;
    let known = SnmpDevice {
        profile: Some("cooler-3000".to_owned()),
        ..known
    };
    snmp_devices::looked(&mut conn, host, &known).await?;
    drop(conn);
    let mode = r["values"][2]["check"].clone();
    let body = json!({"host_id": host, "checks": [mode.clone()]});
    let made = c.ok("POST", make, Some(body)).await?;
    assert_eq!(
        (&made["id"], &made["adds_to"]),
        (&json!("cooler-3000"), &json!(true))
    );
    let after = made["source"].as_str().context("a file")?;
    assert!(
        after.starts_with(source.trim_end()) && after.contains("ex_cooler_mode"),
        "{after}"
    );

    // What does not work is said with the check it is about.
    let mut twice = mode;
    twice["name"] = json!("Temperature");
    let body = json!({"host_id": host, "checks": [twice]});
    let r = c.send("POST", make, Some(body)).await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    let why = r.body["error"]["fields"]["checks"].to_string();
    assert!(why.contains("Temperature"), "{why}");
    c.ok("DELETE", &url, None).await?;
    Ok(())
}
