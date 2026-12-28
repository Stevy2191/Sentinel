//! HTTP tests for rules, "Thresholds and settings" (task C5), against a
//! test database (they skip without one; see `scripts/test-db.sh`).

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use anyhow::{Result, anyhow};
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use secrecy::SecretString;
use sentinel_server::accounts::breach::BreachChecker;
use sentinel_server::accounts::password::Hasher;
use sentinel_server::accounts::{Accounts, NewAccount};
use sentinel_server::api::security::default_trusted_proxies;
use sentinel_server::mail::{Email, Mailer};
use sentinel_server::secrets::{KeyRing, SecretKey};
use sentinel_server::settings::{SettingDef, Settings};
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

/// A signed-in user.
struct Client {
    state: AppState,
    cookie: String,
}

impl Client {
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

    async fn id(&mut self, method: &str, path: &str, body: Value) -> Result<i64> {
        let r = self.send(method, path, Some(body)).await?;
        assert_eq!(r.status, StatusCode::CREATED, "{path}: {}", r.body);
        r.body["id"].as_i64().ok_or_else(|| anyhow!("no id"))
    }
}

type Outbox = Arc<Mutex<Vec<Email>>>;

/// A state with captured mail and the external URL set.
async fn state(db: &TestDb) -> Result<(AppState, Outbox)> {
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
    let def = SettingDef::find("general.external_url").ok_or_else(|| anyhow!("no setting"))?;
    settings
        .set(
            def,
            &json!("https://monitor.example.org"),
            &Actor::system("test"),
            &Origin::default(),
        )
        .await?;
    Ok((
        AppState {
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
        outbox,
    ))
}

/// Makes a local account (a Viewer) and returns its id.
async fn account(state: &AppState, username: &str) -> Result<i64> {
    let pw = SecretString::from(PASSWORD);
    let user = state
        .accounts
        .create_local(
            &NewAccount {
                username,
                display_name: "",
                email: None,
                password: &pw,
                must_change_password: false,
            },
            &Actor::system("test"),
            &Origin::default(),
        )
        .await?;
    Ok(user.0.id)
}

/// Signs in, with the second step just passed.
async fn sign_in(state: &AppState, username: &str) -> Result<Client> {
    let mut c = Client {
        state: state.clone(),
        cookie: String::new(),
    };
    let r = c
        .send(
            "POST",
            "/api/v2/auth/sign-in",
            Some(json!({"username": username, "password": PASSWORD})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    sqlx::query("UPDATE sessions SET mfa_pending = false, mfa_at = now() WHERE mfa_pending")
        .execute(state.store.pool())
        .await?;
    Ok(c)
}

/// An administrator (`noc`), signed in.
async fn admin(state: &AppState) -> Result<(i64, Client)> {
    let id = account(state, "noc").await?;
    sqlx::query("UPDATE user_roles SET role_id = 1 WHERE user_id = $1")
        .bind(id)
        .execute(state.store.pool())
        .await?;
    Ok((id, sign_in(state, "noc").await?))
}

/// HQ and Annex sites with a host each: (hq, annex, hq_host, annex_host).
async fn sites(c: &mut Client) -> Result<(i64, i64, i64, i64)> {
    let hq = c
        .id(
            "POST",
            "/api/v2/folders",
            json!({"parent_id": 1, "name": "HQ", "site": {}}),
        )
        .await?;
    let annex = c
        .id(
            "POST",
            "/api/v2/folders",
            json!({"parent_id": 1, "name": "Annex", "site": {}}),
        )
        .await?;
    let hq_host = c
        .id(
            "POST",
            "/api/v2/hosts",
            json!({"folder_id": hq, "name": "core-sw-01", "address": "10.20.0.2"}),
        )
        .await?;
    let annex_host = c
        .id(
            "POST",
            "/api/v2/hosts",
            json!({"folder_id": annex, "name": "annex-sw-01", "address": "10.20.8.2"}),
        )
        .await?;
    Ok((hq, annex, hq_host, annex_host))
}

/// Group id by name.
async fn group(c: &mut Client, name: &str) -> Result<Value> {
    let r = c.send("GET", "/api/v2/tags/groups", None).await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    r.body
        .as_array()
        .and_then(|a| a.iter().find(|g| g["name"] == name).cloned())
        .ok_or_else(|| anyhow!("no group {name}"))
}

/// A host's effective value and source kind for a setting.
async fn setting(c: &mut Client, host: i64, key: &str) -> Result<(Value, Value)> {
    let r = c
        .send("GET", &format!("/api/v2/hosts/{host}/settings"), None)
        .await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let s = r
        .body
        .as_array()
        .and_then(|a| a.iter().find(|s| s["key"] == key).cloned())
        .ok_or_else(|| anyhow!("no setting {key}"))?;
    Ok((s["value"].clone(), s["source"].clone()))
}

async fn rule(c: &mut Client, set: &str, body: Value) -> Result<i64> {
    c.id("POST", &format!("/api/v2/rule-sets/{set}/rules"), body)
        .await
}

const SET: &str = "/api/v2/rule-sets/checking.intervals/rules";

#[tokio::test]
async fn rules_give_settings_to_the_hosts_they_match() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let (state, _) = state(&db).await?;
    let (_, mut a) = admin(&state).await?;
    let (hq, _annex, core, edge) = sites(&mut a).await?;

    let sets = a.send("GET", "/api/v2/rule-sets", None).await?;
    assert_eq!(sets.status, StatusCode::OK, "{}", sets.body);
    let intervals = sets
        .body
        .as_array()
        .and_then(|s| s.iter().find(|s| s["key"] == "checking.intervals").cloned())
        .unwrap_or_default();
    assert_eq!(intervals["mode"], "merge");
    assert_eq!(intervals["settings"].as_array().map(Vec::len), Some(3));

    // Checks.
    let site = group(&mut a, "Site").await?;
    for (body, field) in [
        (json!({"settings": {}}), "settings"),
        (json!({"settings": {"time_zone": "UTC"}}), "settings"),
        (json!({"settings": {"check.interval_seconds": 5}}), "settings"),
        (
            json!({"settings": {"check.max_attempts": 2}, "host_name": "("}),
            "host_name",
        ),
        (
            json!({"settings": {"check.max_attempts": 2}, "expires_at": "soon"}),
            "expires_at",
        ),
        (
            json!({"settings": {"check.max_attempts": 2},
                   "conditions": [{"kind": "host_group", "host_group_id": 999_999}]}),
            "conditions",
        ),
    ] {
        let r = a.send("POST", SET, Some(body)).await?;
        assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.body);
        assert!(r.body["error"]["fields"][field].is_string(), "{}", r.body);
    }
    let r = a
        .send(
            "POST",
            "/api/v2/rule-sets/nope/rules",
            Some(json!({"settings": {"a": 1}})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::NOT_FOUND, "{}", r.body);

    // Rule 1: HQ hosts check every 30 s. Rule 2: everyone every 120 s, 5
    // attempts.
    let at_hq = rule(
        &mut a,
        "checking.intervals",
        json!({"conditions": [{"kind": "tag", "group_id": site["id"], "choice_id": hq}],
               "settings": {"check.interval_seconds": 30}, "note": "HQ is busy"}),
    )
    .await?;
    let everyone = rule(
        &mut a,
        "checking.intervals",
        json!({"settings": {"check.interval_seconds": 120, "check.max_attempts": 5}}),
    )
    .await?;
    let (v, src) = setting(&mut a, core, "check.interval_seconds").await?;
    assert_eq!(
        (v, &src["kind"], &src["rule_id"]),
        (json!(30), &json!("rule"), &json!(at_hq))
    );
    assert_eq!(setting(&mut a, core, "check.max_attempts").await?.0, json!(5));
    assert_eq!(
        setting(&mut a, edge, "check.interval_seconds").await?.0,
        json!(120)
    );

    // A rule beats a folder; a host override beats a rule.
    a.send(
        "PUT",
        &format!("/api/v2/folders/{hq}/settings/check.interval_seconds"),
        Some(json!({"value": 300})),
    )
    .await?;
    assert_eq!(
        setting(&mut a, core, "check.interval_seconds").await?.0,
        json!(30)
    );
    a.send(
        "PUT",
        &format!("/api/v2/hosts/{core}/settings/check.interval_seconds"),
        Some(json!({"value": 10})),
    )
    .await?;
    let (v, src) = setting(&mut a, core, "check.interval_seconds").await?;
    assert_eq!((v, src["kind"].clone()), (json!(10), json!("host")));
    a.send(
        "DELETE",
        &format!("/api/v2/hosts/{core}/settings/check.interval_seconds"),
        None,
    )
    .await?;

    // Rule explain says why a rule missed and what each gives.
    let r = a
        .send("GET", &format!("/api/v2/hosts/{edge}/rules"), None)
        .await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let set = r
        .body
        .as_array()
        .and_then(|s| s.iter().find(|s| s["rule_set"] == "checking.intervals").cloned())
        .unwrap_or_default();
    assert_eq!(set["rules"][0]["matched"], false);
    assert_eq!(set["rules"][0]["reason"], "Tag Site does not match");
    assert_eq!(
        set["rules"][1]["gives"],
        json!(["check.interval_seconds", "check.max_attempts"])
    );

    // Order matters; the order must list every rule once.
    let r = a
        .send(
            "PUT",
            "/api/v2/rule-sets/checking.intervals/order",
            Some(json!({"ids": [everyone]})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.body);
    let r = a
        .send(
            "PUT",
            "/api/v2/rule-sets/checking.intervals/order",
            Some(json!({"ids": [everyone, at_hq]})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(r.body[0]["matches"], 2, "{}", r.body);
    assert_eq!(
        setting(&mut a, core, "check.interval_seconds").await?.0,
        json!(120)
    );

    // Turned off and expired rules do not apply.
    let r = a
        .send(
            "PUT",
            &format!("/api/v2/rules/{everyone}"),
            Some(json!({"settings": {"check.interval_seconds": 120}, "enabled": false})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(r.body["matches"], 0);
    assert_eq!(
        setting(&mut a, core, "check.interval_seconds").await?.0,
        json!(30)
    );
    let old = rule(
        &mut a,
        "checking.intervals",
        json!({"settings": {"check.max_attempts": 9}, "expires_at": "2020-01-01T00:00:00Z"}),
    )
    .await?;
    let r = a.send("GET", &format!("/api/v2/rules/{old}"), None).await?;
    assert_eq!(r.body["expired"], true, "{}", r.body);
    assert_eq!(r.body["expires_at"], "2020-01-01T00:00:00Z");
    assert_eq!(setting(&mut a, core, "check.max_attempts").await?.0, json!(3));

    // Deleting closes the gap.
    let r = a
        .send("DELETE", &format!("/api/v2/rules/{everyone}"), None)
        .await?;
    assert_eq!(r.status, StatusCode::NO_CONTENT, "{}", r.body);
    let list = a.send("GET", SET, None).await?.body;
    assert_eq!(list[0]["id"], at_hq);
    assert_eq!(list[1]["position"], 1);
    assert_eq!(list[0]["conditions"][0]["choice"], "HQ");
    Ok(())
}

#[tokio::test]
async fn device_web_links_come_from_the_web_link_setting() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let (state, _) = state(&db).await?;
    let (_, mut a) = admin(&state).await?;
    let (_, _, core, edge) = sites(&mut a).await?;
    let link = |c: &Value| c["web_link"].clone();
    let h = a.send("GET", &format!("/api/v2/hosts/{core}"), None).await?.body;
    assert_eq!(link(&h), "https://10.20.0.2/");
    rule(
        &mut a,
        "access.web_link",
        json!({"host_name": "^ANNEX-", "settings": {"web.link": "http://{address}:8080/admin"}}),
    )
    .await?;
    let list = a.send("GET", "/api/v2/hosts", None).await?.body;
    let of = |id: i64| {
        list.as_array()
            .and_then(|a| a.iter().find(|h| h["id"] == id))
            .map(link)
            .unwrap_or_default()
    };
    assert_eq!(of(edge), "http://10.20.8.2:8080/admin");
    assert_eq!(of(core), "https://10.20.0.2/");
    // Empty turns the link off; only http and https are accepted.
    let r = a
        .send(
            "PUT",
            &format!("/api/v2/hosts/{core}/settings/web.link"),
            Some(json!({"value": "javascript:alert(1)"})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.body);
    a.send(
        "PUT",
        &format!("/api/v2/hosts/{core}/settings/web.link"),
        Some(json!({"value": ""})),
    )
    .await?;
    let h = a.send("GET", &format!("/api/v2/hosts/{core}"), None).await?.body;
    assert_eq!(link(&h), Value::Null);
    Ok(())
}

#[tokio::test]
async fn rules_are_changed_only_with_inventory_edit_everywhere() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let (state, _) = state(&db).await?;
    let (_, mut a) = admin(&state).await?;
    let (hq, _, _, _) = sites(&mut a).await?;
    let closet = a
        .id(
            "POST",
            "/api/v2/folders",
            json!({"parent_id": hq, "name": "Closet"}),
        )
        .await?;
    let servers = a
        .id(
            "POST",
            "/api/v2/host-groups",
            json!({"name": "Servers", "conditions": [{"kind": "folder", "folder_id": hq}]}),
        )
        .await?;
    let id = rule(
        &mut a,
        "checking.intervals",
        json!({"conditions": [{"kind": "folder", "folder_id": closet},
                              {"kind": "host_group", "host_group_id": servers}],
               "settings": {"check.max_attempts": 2}}),
    )
    .await?;

    // What a rule uses cannot be deleted under it.
    let r = a
        .send("DELETE", &format!("/api/v2/folders/{closet}"), None)
        .await?;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.body);
    assert!(
        r.body.to_string().contains("rule 1 in Intervals and attempts"),
        "{}",
        r.body
    );
    let r = a
        .send("DELETE", &format!("/api/v2/host-groups/{servers}"), None)
        .await?;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.body);

    // Viewers read; they and people limited to a site cannot change.
    account(&state, "viewer").await?;
    let mut v = sign_in(&state, "viewer").await?;
    assert_eq!(v.send("GET", SET, None).await?.status, StatusCode::OK);
    let body = json!({"settings": {"check.max_attempts": 4}});
    assert_eq!(
        v.send("POST", SET, Some(body.clone())).await?.status,
        StatusCode::FORBIDDEN
    );
    let local = account(&state, "local").await?;
    let editor = a
        .id(
            "POST",
            "/api/v2/roles",
            json!({"name": "Editor", "permissions": ["inventory.edit"]}),
        )
        .await?;
    let r = a
        .send(
            "PUT",
            &format!("/api/v2/users/{local}/access"),
            Some(json!({"role_ids": [editor], "scope": [hq]})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let mut l = sign_in(&state, "local").await?;
    let r = l.send("POST", SET, Some(body)).await?;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.body);
    let r = l.send("DELETE", &format!("/api/v2/rules/{id}"), None).await?;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.body);
    Ok(())
}

/// Levels: of one check, and where they come from.
#[tokio::test]
async fn one_check_can_have_other_levels() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let (state, _) = state(&db).await?;
    let (_, mut a) = admin(&state).await?;
    let (hq, _annex, core, edge) = sites(&mut a).await?;
    let services = format!("/api/v2/hosts/{core}/services");
    let mut ids = Vec::new();
    for disk in ["/", "/var"] {
        let params = json!({"part": "health", "metric": "storage_pct", "instance": disk});
        let body = json!({"name": format!("Storage {disk}"), "kind": "snmp", "params": params});
        ids.push(a.id("POST", &services, body).await?);
    }
    let set = "/api/v2/rule-sets/thresholds.device/rules";
    let levels = |warning: i64| json!({"high": {"warning": warning}, "for_minutes": 5});
    let stored = |warning: f64| json!({"high": {"warning": warning}, "for_minutes": 5});

    for (path, body, field) in [
        (
            set,
            json!({"settings": {"levels.storage_pct": levels(120)}}),
            "settings",
        ),
        (
            set,
            json!({"settings": {"levels.storage_pct": levels(80)}, "check_name": "("}),
            "check_name",
        ),
        (
            set,
            json!({"settings": {"levels.storage_pct": levels(80)}, "check_types": ["disk"]}),
            "check_types",
        ),
        (
            "/api/v2/rule-sets/general.time_zone/rules",
            json!({"settings": {"time_zone": "UTC"}, "check_name": "CPU"}),
            "check_name",
        ),
    ] {
        let r = a.send("POST", path, Some(body)).await?;
        assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.body);
        assert!(
            r.body["error"]["fields"][field].is_string(),
            "{field}: {}",
            r.body
        );
    }

    // The profile says, until something else does.
    assert_eq!(
        levels_of(&mut a, core, ids[0]).await?,
        (
            json!({"high": {"warning": 85.0, "critical": 95.0}, "for_minutes": 0,
                   "full_in_days": {"warning": 7.0, "critical": 2.0}}),
            json!({"kind": "profile", "profile": "Any SNMP device"})
        )
    );
    let r = a
        .send(
            "PUT",
            &format!("/api/v2/folders/{hq}/settings/levels.storage_pct"),
            Some(json!({"value": levels(70)})),
        )
        .await?;
    assert!(r.status.is_success(), "{}", r.body);
    assert_eq!(levels_of(&mut a, core, ids[0]).await?.1["kind"], "folder");
    let body = json!({"check_name": "/var$", "settings": {"levels.storage_pct": levels(60)}});
    let id = rule(&mut a, "thresholds.device", body).await?;
    assert_eq!(levels_of(&mut a, core, ids[0]).await?.0, stored(70.0));
    let from_rule = json!({"kind": "rule", "rule_id": id});
    assert_eq!(levels_of(&mut a, core, ids[1]).await?, (stored(60.0), from_rule));
    assert_eq!(
        setting(&mut a, core, "levels.storage_pct").await?.0,
        stored(70.0),
        "the host"
    );

    // The scheduler takes the same.
    let mut conn = state.store.pool().acquire().await?;
    let eval = sentinel_server::rules::Evaluator::load(&mut conn).await?;
    let check = |name| sentinel_server::rules::Check {
        name,
        kind: "snmp",
        port_role: None,
    };
    let warning = |name| {
        let limits = eval.levels(core, check(name), "storage_pct");
        limits.and_then(|l| l.high).and_then(|h| h.warning)
    };
    assert_eq!(
        (warning("Storage /"), warning("Storage /var")),
        (Some(70.0), Some(60.0))
    );
    drop(conn);

    // Its own come first; none at all is an answer too.
    let params = json!({"part": "health", "metric": "storage_pct", "instance": "/var", "levels": {}});
    let r = a
        .send(
            "PUT",
            &format!("/api/v2/services/{}", ids[1]),
            Some(json!({"name": "Storage /var", "params": params})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(
        levels_of(&mut a, core, ids[1]).await?,
        (json!({}), json!({"kind": "check"}))
    );

    // Only checks of that host.
    let r = a
        .send(
            "GET",
            &format!("/api/v2/hosts/{edge}/rules?service_id={}", ids[0]),
            None,
        )
        .await?;
    assert_eq!(r.status, StatusCode::NOT_FOUND, "{}", r.body);
    Ok(db.drop_db().await?)
}

/// The levels a check is judged by, and their source.
async fn levels_of(c: &mut Client, host: i64, service: i64) -> Result<(Value, Value)> {
    let path = format!("/api/v2/hosts/{host}/rules?service_id={service}");
    let r = c.send("GET", &path, None).await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let sets = r.body.as_array().cloned().unwrap_or_default();
    let mut levels = sets.iter().filter_map(|s| s["settings"].as_array()).flatten();
    let mut levels = levels
        .by_ref()
        .filter(|s| s["key"].as_str().is_some_and(|k| k.starts_with("levels.")));
    let one = levels.next().cloned().unwrap_or_default();
    assert!(levels.next().is_none(), "only those of its metric");
    Ok((one["value"].clone(), one["source"].clone()))
}
