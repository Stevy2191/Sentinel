//! Earlier versions of the configuration (phase 2, F2), against a test
//! database (they skip without one; see `scripts/test-db.sh`).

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
use sentinel_server::secrets::{KeyRing, SecretKey};
use sentinel_server::settings::Settings;
use sentinel_server::versions;
use sentinel_server::{AppState, app};
use sentinel_store::audit::{self, Actor, AuditEvent, Origin, Outcome};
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
#[tokio::test]
async fn going_back_to_a_version() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let post = "POST";
    assert!(versions::save_now(&db.store).await?, "the first version");
    assert!(!versions::save_now(&db.store).await?, "nothing changed");

    let folders = "/api/v2/folders";
    let site = json!({"address": "1 Main St", "networks": ["10.20.0.0/16"]});
    let hq = id(&c
        .ok(
            post,
            folders,
            Some(json!({"name": "HQ", "parent_id": 1, "site": site})),
        )
        .await?);
    let room = id(&c
        .ok(
            post,
            folders,
            Some(json!({"name": "Server room", "parent_id": hq})),
        )
        .await?);
    c.ok(
        "PUT",
        &format!("{folders}/{room}/settings/check.interval_seconds"),
        Some(json!({"value": 120})),
    )
    .await?;
    let owner = c
        .ok(
            post,
            "/api/v2/tags/groups",
            Some(json!({"name": "Shift", "choices": [{"name": "day"}, {"name": "night"}]})),
        )
        .await?;
    let shift = id(&owner);
    let night = id(&owner["choices"][1]);
    c.ok(
        "PUT",
        &format!("{folders}/{room}/tags/{shift}"),
        Some(json!({"choice_id": night})),
    )
    .await?;
    let host =
        json!({"name": "core-sw-01", "folder_id": room, "address": "10.20.0.1", "check": {"mode": "icmp"}});
    let host = id(&c.ok(post, "/api/v2/hosts", Some(host)).await?);
    let conditions = json!([{"kind": "folder", "folder_id": room}, {"kind": "tag", "group_id": shift, "choice_id": night}]);
    let core = json!({"name": "Core", "conditions": conditions, "hosts": [host]});
    let core = id(&c.ok(post, "/api/v2/host-groups", Some(core)).await?);
    let set = "/api/v2/rule-sets/checking.intervals/rules";
    let mut rules = Vec::new();
    for (n, conditions) in [
        json!([{"kind": "host_group", "host_group_id": core}]),
        json!([{"kind": "tag", "group_id": 4, "choice_id": hq}]),
        json!([]),
    ]
    .into_iter()
    .enumerate()
    {
        let r = json!({"conditions": conditions, "settings": {"check.max_attempts": n + 2}, "note": format!("rule {n}")});
        rules.push(id(&c.ok(post, set, Some(r)).await?));
    }
    let hours = json!({"name": "Nights", "hours": [{"days": ["mon"], "from": "22:00", "to": "06:00"}]});
    let nights = id(&c.ok(post, "/api/v2/time-periods", Some(hours)).await?);
    let channels = "/api/v2/alert-channels";
    let ntfy = json!({"kind": "ntfy", "name": "Phones", "address": "team-topic",
                      "settings": {"url": "https://ntfy.example.org", "token": "tk_not_a_real_one"}});
    let phones = id(&c.ok(post, channels, Some(ntfy.clone())).await?);
    let hook =
        json!({"kind": "webhook", "name": "Hook", "settings": {"url": "https://hooks.example.org/abc"}});
    let hook = id(&c.ok(post, channels, Some(hook)).await?);
    let text = json!({"channel_id": phones, "subject": "{HOST.NAME}", "body": "Look at it."});
    c.ok("PUT", "/api/v2/alert-templates/problem", Some(text)).await?;
    let action = json!({
        "name": "Night shift",
        "conditions": [{"kind": "folder", "ids": [room]}, {"kind": "tag", "group_id": shift, "choice_ids": [night]},
                       {"kind": "time_period", "id": nights}, {"kind": "host", "ids": [host]}],
        "steps": [{"kind": "send", "to": [{"kind": "channel", "id": phones}, {"kind": "everyone"}]}],
    });
    let action = id(&c.ok(post, "/api/v2/alert-actions", Some(action)).await?);

    assert!(versions::save_now(&db.store).await?);
    let list = "/api/v2/config-versions";
    let all = c.ok("GET", list, None).await?;
    let good = id(&all[0]);
    assert_eq!(all[0]["people"], json!(["noc"]));
    assert_eq!(
        (&all[0]["first"], &all[1]["first"]),
        (&json!(false), &json!(true))
    );
    let good_doc = c.ok("GET", &format!("{list}/{good}/document"), None).await?;
    let text = good_doc.to_string();
    assert!(
        text.contains("Server room") && !text.contains("tk_not") && !text.contains("hooks.example"),
        "{text}"
    );

    // The mess.
    c.ok("DELETE", &format!("/api/v2/alert-actions/{action}"), None)
        .await?;
    c.ok("DELETE", &format!("/api/v2/time-periods/{nights}"), None)
        .await?;
    c.ok("DELETE", &format!("{channels}/{hook}"), None).await?;
    let mut moved = ntfy.clone();
    moved["settings"] = json!({"url": "https://other.example.org", "token": "tk_a_new_one"});
    c.ok("PUT", &format!("{channels}/{phones}"), Some(moved)).await?;
    c.ok("DELETE", &format!("/api/v2/rules/{}", rules[0]), None)
        .await?;
    c.ok("DELETE", &format!("/api/v2/host-groups/{core}"), None)
        .await?;
    c.ok(
        "PUT",
        "/api/v2/rule-sets/checking.intervals/order",
        Some(json!({"ids": [rules[2], rules[1]]})),
    )
    .await?;
    c.ok(
        "PUT",
        &format!("{folders}/{hq}"),
        Some(json!({"name": "Old HQ", "site": null})),
    )
    .await
    .ok();
    let annex = id(&c
        .ok(post, folders, Some(json!({"name": "Annex", "parent_id": 1})))
        .await?);
    let lab = id(&c
        .ok(post, folders, Some(json!({"name": "Lab", "parent_id": 1})))
        .await?);
    c.ok(
        post,
        &format!("{folders}/{room}/move"),
        Some(json!({"parent_id": annex})),
    )
    .await?;
    let there =
        json!({"name": "lab-01", "folder_id": lab, "address": "10.20.0.2", "check": {"mode": "icmp"}});
    c.ok(post, "/api/v2/hosts", Some(there)).await?;
    let r = json!({"conditions": [{"kind": "folder", "folder_id": annex}], "settings": {"check.max_attempts": 9}});
    c.ok(post, set, Some(r)).await?;
    let renamed = json!({"name": "Hours", "choices": [{"id": owner["choices"][0]["id"], "name": "early"}, {"id": night, "name": "late"}]});
    c.ok("PUT", &format!("/api/v2/tags/groups/{shift}"), Some(renamed))
        .await?;
    // A new group with the old name is in the way.
    c.ok(
        post,
        "/api/v2/tags/groups",
        Some(json!({"name": "Shift", "choices": [{"name": "x"}]})),
    )
    .await?;

    let one = format!("{list}/{good}");
    let plan = c.ok(post, &format!("{one}/preview"), None).await?;
    let kept: Vec<&str> = plan["kept"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|k| k["name"].as_str())
        .collect();
    assert_eq!(kept, ["Hook", "Phones", "Lab"], "{plan:#}");
    assert!(
        plan["kept"][1]["why"]
            .as_str()
            .unwrap_or_default()
            .contains("token")
    );
    let said = plan["changes"].to_string();
    assert!(
        said.contains("Night shift") && said.contains("\"removed\"") && !said.contains("Lab"),
        "{plan:#}"
    );
    // Nothing happened yet.
    let now = c.ok("GET", folders, None).await?.to_string();
    assert!(now.contains("Annex"), "{now}");
    let r = c
        .send(post, &format!("{one}/restore"), Some(json!({"based_on": "x"})))
        .await?;
    assert_eq!(r.status, StatusCode::CONFLICT);

    let done = c
        .ok(
            post,
            &format!("{one}/restore"),
            Some(json!({"based_on": plan["based_on"]})),
        )
        .await?;
    assert_eq!(done, plan, "the preview is what happens");
    let all = c.ok("GET", list, None).await?;
    assert!(
        all[0]["restored_from"].is_i64() && all[0]["people"] == json!(["noc"]),
        "{}",
        all[0]
    );
    let mut doc = c
        .ok("GET", &format!("{list}/{}/document", id(&all[0])), None)
        .await?;
    let mut want = good_doc.clone();
    // What was kept is all that differs.
    let without = |v: &mut Value, part: &str, names: &[&str]| {
        if let Some(a) = v[part].as_array_mut() {
            a.retain(|x| !names.iter().any(|n| x["name"] == *n));
        }
    };
    for d in [&mut doc, &mut want] {
        without(d, "channels", &["Phones", "Hook"]);
        without(d, "folders", &["Lab"]);
    }
    assert_eq!(doc, want);

    // And forward again, to the mess.
    let mess = id(&all[1]);
    let plan = c.ok(post, &format!("{list}/{mess}/preview"), None).await?;
    let body = Some(json!({"based_on": plan["based_on"]}));
    let done = c.ok(post, &format!("{list}/{mess}/restore"), body).await?;
    assert_eq!(done["kept"], json!([]), "{done:#}");
    let mut texts = Vec::new();
    for v in [mess, id(&c.ok("GET", list, None).await?[0])] {
        texts.push(c.ok("GET", &format!("{list}/{v}/document"), None).await?);
    }
    assert_eq!(texts[0], texts[1]);
    let r = c.send(post, &format!("{list}/{mess}/preview"), None).await?;
    let body = Some(json!({"based_on": r.body["based_on"]}));
    let r = c
        .send(post, &format!("{list}/{mess}/restore"), body.clone())
        .await?;
    assert_eq!(r.status, StatusCode::CONFLICT, "nothing would change");

    // Only with a fresh second step, and only administrators.
    sqlx::query("UPDATE sessions SET mfa_at = now() - INTERVAL '1 hour'")
        .execute(db.store.pool())
        .await?;
    let r = c.send(post, &format!("{one}/restore"), body).await?;
    assert_eq!(r.body["error"]["code"], "mfa_step_up_required");
    sqlx::query("UPDATE user_roles SET role_id = (SELECT id FROM roles WHERE name = 'Viewer')")
        .execute(db.store.pool())
        .await?;
    for (method, path) in [
        ("GET", list.to_owned()),
        ("GET", format!("{one}/document")),
        (post, format!("{one}/preview")),
    ] {
        assert_eq!(c.send(method, &path, None).await?.status, StatusCode::FORBIDDEN);
    }
    Ok(db.drop_db().await?)
}

/// Someone who changes a rule holds the lock of the rules, then waits for
/// the audit log's. Going back holds the audit log's for long, so it must
/// have the others by then.
#[tokio::test]
async fn going_back_beside_someone_who_changes_rules() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db).await?;
    let lab = json!({"name": "Lab", "parent_id": 1});
    let lab = id(&c.ok("POST", "/api/v2/folders", Some(lab)).await?);
    versions::save_now(&db.store).await?;
    let annex = Some(json!({"name": "Annex"}));
    c.ok("PUT", &format!("/api/v2/folders/{lab}"), annex).await?;
    let rule = json!({"conditions": [], "settings": {"check.max_attempts": 4}, "note": ""});
    c.ok("POST", "/api/v2/rule-sets/checking.intervals/rules", Some(rule))
        .await?;
    versions::save_now(&db.store).await?;
    let first = id(&c.ok("GET", "/api/v2/config-versions", None).await?[1]);

    let mut other = db.store.pool().begin().await?;
    sentinel_store::rules::lock(&mut other).await?;
    let back = tokio::spawn(async move {
        c.send("POST", &format!("/api/v2/config-versions/{first}/preview"), None)
            .await
    });
    db.someone_waits_for_a_lock().await?;
    let done = AuditEvent {
        action: "rules.update",
        outcome: Outcome::Success,
        target: None,
        detail: json!({}),
    };
    audit::audit(&mut other, &Actor::system("test"), &Origin::default(), &done).await?;
    other.commit().await?;
    let r = back.await??;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(r.body["kept"], json!([]), "{}", r.body);
    Ok(db.drop_db().await?)
}
