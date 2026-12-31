//! HTTP tests for AI assistants: `/mcp` and `/api/v2/assistants`, against a
//! test database (they skip without one; see `scripts/test-db.sh`).

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use anyhow::{Result, anyhow};
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{HeaderMap, Request, StatusCode, header};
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
    headers: HeaderMap,
    body: Value,
}

/// A signed-in user, or a script with a token.
struct Client {
    state: AppState,
    cookie: String,
    bearer: Option<String>,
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
        if let Some(t) = &self.bearer {
            b = b.header(header::AUTHORIZATION, t);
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
        let headers = res.headers().clone();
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
        Ok(Reply {
            status,
            headers,
            body,
        })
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
        bearer: None,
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

/// An assistant, as Claude or another app talks to Sentinel.
struct Assistant {
    client: Client,
    id: i64,
}

impl Assistant {
    async fn ask(&mut self, method: &str, params: Value) -> Result<Reply> {
        self.id += 1;
        let body = json!({"jsonrpc": "2.0", "id": self.id, "method": method, "params": params});
        self.client.send("POST", "/mcp", Some(body)).await
    }

    /// Uses a tool: its text, and whether it is an error.
    async fn tool(&mut self, name: &str, with: Value) -> Result<(String, bool)> {
        let r = self
            .ask("tools/call", json!({"name": name, "arguments": with}))
            .await?;
        assert_eq!(r.status, StatusCode::OK, "{name}: {}", r.body);
        let text = r.body["result"]["content"][0]["text"]
            .as_str()
            .ok_or_else(|| anyhow!("{name}: {}", r.body))?;
        Ok((text.to_owned(), r.body["result"]["isError"] == true))
    }

    async fn good(&mut self, name: &str, with: Value) -> Result<Value> {
        let (text, error) = self.tool(name, with).await?;
        assert!(!error, "{name}: {text}");
        Ok(serde_json::from_str(&text).unwrap_or(Value::String(text)))
    }

    async fn bad(&mut self, name: &str, with: Value) -> Result<String> {
        let (text, error) = self.tool(name, with).await?;
        assert!(error, "{name}: {text}");
        Ok(text)
    }
}

/// Adds an assistant: one that may propose, or that only looks. Its id too.
async fn added(person: &mut Client, name: &str, may_propose: bool) -> Result<(i64, Assistant)> {
    let r = person
        .send(
            "POST",
            "/api/v2/assistants",
            Some(json!({"name": name, "may_propose": may_propose})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
    let key = r.body["key"].as_str().ok_or_else(|| anyhow!("no key"))?;
    let client = Client {
        state: person.state.clone(),
        cookie: String::new(),
        bearer: Some(format!("Bearer {key}")),
    };
    let id = r.body["id"].as_i64().ok_or_else(|| anyhow!("no id"))?;
    Ok((id, Assistant { client, id: 0 }))
}

async fn assistant(person: &mut Client, may_propose: bool) -> Result<Assistant> {
    Ok(added(person, "Claude", may_propose).await?.1)
}

async fn set(c: &mut Client, key: &str, value: Value) -> Result<()> {
    let r = c
        .send("PUT", "/api/v2/settings", Some(json!({"changes": {key: value}})))
        .await?;
    assert!(r.status.is_success(), "{}", r.body);
    Ok(())
}

/// A server with assistants turned on, an administrator and a host at HQ.
async fn ready(db: &TestDb) -> Result<(AppState, Client, i64)> {
    let (state, _) = state(db).await?;
    let (_, mut noc) = admin(&state).await?;
    set(&mut noc, "assistants.enabled", json!(true)).await?;
    let hq = noc
        .id(
            "POST",
            "/api/v2/folders",
            json!({"parent_id": 1, "name": "HQ", "site": {}}),
        )
        .await?;
    let host = noc
        .id(
            "POST",
            "/api/v2/hosts",
            json!({"folder_id": hq, "name": "core-sw-01", "address": "10.20.0.1", "notes": "Rack 1"}),
        )
        .await?;
    Ok((state, noc, host))
}

#[tokio::test]
async fn off_until_an_administrator_turns_it_on() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let (state, _) = state(&db).await?;
    let (_, mut noc) = admin(&state).await?;
    let mut claude = assistant(&mut noc, false).await?;
    let r = claude.ask("ping", json!({})).await?;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    set(&mut noc, "assistants.enabled", json!(true)).await?;
    assert_eq!(claude.ask("ping", json!({})).await?.status, StatusCode::OK);

    // Who: a key of an assistant, and nothing else. A cookie does not count,
    // and neither does an API token.
    let ping = json!({"jsonrpc": "2.0", "id": 1, "method": "ping"});
    let r = noc.send("POST", "/mcp", Some(ping.clone())).await?;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    assert_eq!(
        r.headers[header::WWW_AUTHENTICATE],
        "Bearer resource_metadata=\"https://monitor.example.org/.well-known/oauth-protected-resource/mcp\""
    );
    let r = noc
        .send(
            "POST",
            "/api/v2/tokens",
            Some(json!({"name": "script", "scope": "admin"})),
        )
        .await?;
    let key = claude.client.bearer.clone();
    for wrong in [r.body["token"].as_str().unwrap_or_default(), "sntlai_wrong", "x"] {
        claude.client.bearer = Some(format!("Bearer {wrong}"));
        let r = claude.client.send("POST", "/mcp", Some(ping.clone())).await?;
        assert_eq!(r.status, StatusCode::UNAUTHORIZED, "{wrong}");
    }
    // Its key opens nothing else.
    claude.client.bearer = key;
    for path in ["/api/v2/hosts", "/api/v2/assistants", "/api/v2/auth/me"] {
        let r = claude.client.send("GET", path, None).await?;
        assert_eq!(r.status, StatusCode::UNAUTHORIZED, "{path}");
    }
    for method in ["GET", "DELETE"] {
        let r = noc.send(method, "/mcp", None).await?;
        assert_eq!(r.status, StatusCode::METHOD_NOT_ALLOWED);
    }
    Ok(())
}

#[tokio::test]
async fn both_generations_of_the_protocol() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let (state, mut noc, _) = ready(&db).await?;
    let mut claude = assistant(&mut noc, false).await?;

    // The older one: initialize, then a notification, then tools.
    let r = claude
        .ask(
            "initialize",
            json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {}}),
        )
        .await?;
    assert_eq!(r.body["result"]["protocolVersion"], "2025-06-18");
    assert!(
        r.body["result"]["instructions"]
            .as_str()
            .is_some_and(|i| i.contains("overview"))
    );
    let r = claude
        .ask("initialize", json!({"protocolVersion": "1999-01-01"}))
        .await?;
    assert_eq!(r.body["result"]["protocolVersion"], "2025-11-25");
    let note = json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
    let r = claude.client.send("POST", "/mcp", Some(note)).await?;
    assert_eq!((r.status, r.body), (StatusCode::ACCEPTED, Value::Null));
    let r = claude.ask("tools/list", json!({})).await?;
    assert_eq!(r.body["result"]["tools"].as_array().map(Vec::len), Some(12));
    assert_eq!(r.body["result"].get("resultType"), None);
    let r = claude.ask("resources/list", json!({})).await?;
    assert_eq!(
        (r.status, &r.body["error"]["code"]),
        (StatusCode::OK, &json!(-32601))
    );
    let r = claude.ask("tools/call", json!({"name": "format_disk"})).await?;
    assert_eq!(r.body["error"]["code"], -32602);
    let r = claude.client.send("POST", "/mcp", Some(json!([]))).await?;
    assert_eq!(
        (r.status, &r.body["error"]["code"]),
        (StatusCode::BAD_REQUEST, &json!(-32600))
    );

    // The one of 2026-07-28: every request says all about itself.
    let bearer = claude.client.bearer.clone().unwrap_or_default();
    let modern =
        async |method: &str, headers: &[(&str, &str)], version: &str, more: Value| -> Result<Reply> {
            let mut params = more;
            params["_meta"] = json!({
                "io.modelcontextprotocol/protocolVersion": version,
                "io.modelcontextprotocol/clientInfo": {"name": "test", "version": "1"},
                "io.modelcontextprotocol/clientCapabilities": {}
            });
            let mut req = Request::post("/mcp")
                .header(header::HOST, "monitor.example.org")
                .header(header::AUTHORIZATION, &bearer)
                .header(header::CONTENT_TYPE, "application/json");
            for (k, v) in headers {
                req = req.header(*k, *v);
            }
            let body = json!({"jsonrpc": "2.0", "id": "a", "method": method, "params": params});
            let res = app(state.clone())
                .oneshot(req.body(Body::from(body.to_string()))?)
                .await?;
            let (status, headers) = (res.status(), res.headers().clone());
            let bytes = res.into_body().collect().await?.to_bytes();
            Ok(Reply {
                status,
                headers,
                body: serde_json::from_slice(&bytes).unwrap_or(Value::Null),
            })
        };
    let v = ("mcp-protocol-version", "2026-07-28");
    let r = modern(
        "server/discover",
        &[v, ("mcp-method", "server/discover")],
        v.1,
        json!({}),
    )
    .await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(r.headers[header::CACHE_CONTROL], "no-store");
    assert_eq!(r.body["id"], "a");
    assert_eq!(r.body["result"]["resultType"], "complete");
    assert_eq!(r.body["result"]["supportedVersions"], json!(["2026-07-28"]));
    assert_eq!(
        r.body["result"]["_meta"]["io.modelcontextprotocol/serverInfo"]["name"],
        "sentinel"
    );
    let call = ("mcp-method", "tools/call");
    let help = json!({"name": "search_help", "arguments": {"search": "downtime"}});
    for name in ["search_help", "=?base64?c2VhcmNoX2hlbHA=?="] {
        let r = modern("tools/call", &[v, call, ("mcp-name", name)], v.1, help.clone()).await?;
        assert_eq!(r.status, StatusCode::OK, "{}", r.body);
        assert_eq!(r.body["result"]["isError"], false);
    }
    for (method, headers, version, status, code) in [
        (
            "tools/call",
            vec![v, call, ("mcp-name", "overview")],
            v.1,
            400,
            -32020,
        ),
        ("tools/call", vec![v, call], v.1, 400, -32020),
        ("tools/list", vec![v, call], v.1, 400, -32020),
        ("tools/list", vec![("mcp-method", "tools/list")], v.1, 400, -32020),
        (
            "tools/list",
            vec![("mcp-protocol-version", "2030-01-01")],
            "2030-01-01",
            400,
            -32022,
        ),
        ("ping", vec![v, ("mcp-method", "ping")], v.1, 404, -32601),
    ] {
        let r = modern(method, &headers, version, help.clone()).await?;
        assert_eq!(
            (r.status.as_u16(), &r.body["error"]["code"]),
            (status, &json!(code)),
            "{headers:?}"
        );
    }

    // A page of another site cannot use somebody's browser for this.
    let r = modern(
        "server/discover",
        &[v, ("origin", "https://evil.example.com")],
        v.1,
        json!({}),
    )
    .await?;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    Ok(())
}

#[tokio::test]
async fn looks_by_itself_and_only_where_it_may() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let (_, mut noc, host) = ready(&db).await?;
    let mut claude = assistant(&mut noc, false).await?;

    let o = claude.good("overview", Value::Null).await?;
    assert_eq!(
        o["you"],
        json!({"name": "Claude", "may": "only look; an administrator can let you test and propose, in Sentinel on the page AI assistants"})
    );
    assert!(o["now"]["hosts"].is_object(), "{o}");
    let h = claude.good("host_report", json!({"host": "CORE-SW-01"})).await?;
    assert_eq!(
        (&h["host"]["id"], &h["host"]["notes"]),
        (&json!(host), &json!("Rack 1"))
    );
    assert!(
        claude
            .bad("host_report", json!({"host": "nobody"}))
            .await?
            .contains("No host")
    );
    let l = claude
        .good("read", json!({"path": "/hosts?q=core", "fields": ["id", "name"]}))
        .await?;
    assert_eq!(l, json!([{"id": host, "name": "core-sw-01"}]));

    // What is not for it, whoever it works for.
    for path in [
        "/users",
        "/tokens",
        "/own-credentials",
        "/credentials",
        "/assistants/proposals",
        "/auth/me",
    ] {
        let no = claude.bad("read", json!({"path": path})).await?;
        assert!(no.contains("only a person"), "{path}: {no}");
    }
    for path in ["/hosts/../users", "/nothing", "hosts", "//hosts"] {
        let no = claude.bad("read", json!({"path": path})).await?;
        assert!(no.contains("There is no"), "{path}: {no}");
    }
    let no = claude
        .bad("read", json!({"path": "/hosts", "query": {"colour": 1}}))
        .await?;
    assert!(no.contains("there is no such field; it takes folder_id"), "{no}");
    // One that only looks cannot test or propose.
    let no = claude
        .bad(
            "run_test",
            json!({"path": "/tools/runs", "body": {"tool": "ping", "target": "10.20.0.1"}}),
        )
        .await?;
    assert!(no.contains("only look"), "{no}");
    let step = json!({"method": "POST", "path": format!("/hosts/{host}/comments"), "body": {"text": "x"}});
    let no = claude
        .bad(
            "propose_changes",
            json!({"title": "a", "why": "b", "steps": [step]}),
        )
        .await?;
    assert!(no.contains("only look"), "{no}");

    // All of it is in the audit log.
    let r = noc.send("GET", "/api/v2/assistants/activity", None).await?;
    let all = r.body.as_array().cloned().unwrap_or_default();
    let has = |action: &str, about: &str, outcome: &str| {
        all.iter().any(|a| {
            a["action"] == action && a["about"] == about && a["outcome"] == outcome && a["app"] == "Claude"
        })
    };
    assert!(has("assistant.read", "GET /hosts", "success"), "{all:?}");
    assert!(has("assistant.refused", "GET /users", "denied"), "{all:?}");
    Ok(())
}

#[tokio::test]
async fn every_look_works_for_an_assistant() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let (_, mut noc, host) = ready(&db).await?;
    let mut claude = assistant(&mut noc, true).await?;
    let looks = sentinel_server::assistants::catalog::OPERATIONS[0].1;
    let mut tried = 0;
    let mut wrong = Vec::new();
    for key in looks {
        let Some(path) = key.strip_prefix("GET ") else {
            continue;
        };
        if path.contains('{') && !path.starts_with("/hosts/{id}") || path.matches('{').count() > 1 {
            continue;
        }
        // Another one: this asks more than one may in a minute.
        if tried % 100 == 99 {
            claude = added(&mut noc, &format!("Second {tried}"), true).await?.1;
        }
        tried += 1;
        let path = path.replace("{id}", &host.to_string());
        let (text, error) = claude.tool("read", json!({"path": path})).await?;
        // Some have nothing for this host, or need more in the query.
        if error
            && ["permission", "Sign in", "went wrong", "Too many"]
                .iter()
                .any(|w| text.contains(w))
        {
            wrong.push(format!("{path}: {text}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    assert!(tried > 80, "{tried}");
    Ok(())
}

#[tokio::test]
async fn a_change_waits_for_a_yes() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let (state, mut noc, host) = ready(&db).await?;
    let mut claude = assistant(&mut noc, true).await?;

    // Wrong plans are told apart before anybody has to look at them.
    let no = claude
        .bad(
            "propose_changes",
            json!({"title": "a", "why": "b", "steps": [
                {"method": "PUT", "path": format!("/hosts/{host}"), "body": {"nane": "x"}},
                {"method": "DELETE", "path": format!("/hosts/{host}")},
                {"method": "POST", "path": format!("/hosts/{host}/services"),
                 "body": {"name": "Web", "kind": "http", "params": {"url": "https://x.example.org", "colour": 1}}},
                {"method": "POST", "path": format!("/hosts/{host}/services"),
                 "body": {"name": "Web", "kind": "http", "params": {"url": "/"}, "secrets": {"password": "p"}}},
                {"method": "POST", "path": "/hosts/{step9.id}/check-now"},
            ]}),
        )
        .await?;
    for part in [
        "step 1: nane: there is no such field",
        "step 2: only a person does this",
        "step 3: params.colour",
        "step 4: leave out passwords",
        "step 5: {step9",
    ] {
        assert!(no.contains(part), "{part}: {no}");
    }

    // A site, a host in it and a check on that, in one plan.
    let plan = json!({
        "title": "Watch the Annex switch",
        "why": "Nobody watches it yet.",
        "steps": [
            {"method": "POST", "path": "/folders", "body": {"parent_id": 1, "name": "Annex", "site": {}}},
            {"method": "POST", "path": "/hosts",
             "body": {"folder_id": "{step1.id}", "name": "annex-sw-01", "address": "10.20.8.1"}},
            {"method": "POST", "path": "/hosts/{step2.id}/services",
             "body": {"name": "SSH", "kind": "tcp", "params": {"port": 22}}},
            {"method": "PUT", "path": format!("/hosts/{host}"), "body": {"name": "core-sw-01", "address": "10.20.0.2"}},
        ]
    });
    let p = claude.good("propose_changes", plan.clone()).await?;
    assert_eq!(p["state"], "waiting");
    assert!(
        p["next"]
            .as_str()
            .is_some_and(|n| n.contains("https://monitor.example.org/config/integrations/mcp"))
    );
    assert_eq!(p.get("look_again"), None, "{p}");
    let id = p["proposal"].as_i64().unwrap_or_default();
    let r = noc.send("GET", "/api/v2/hosts?q=annex-sw", None).await?;
    assert_eq!(r.body, json!([]), "nothing happens before the yes");

    // What the person decides on is what the request does.
    let r = noc
        .send("GET", "/api/v2/assistants/proposals?waiting=true", None)
        .await?;
    let v = &r.body[0];
    assert_eq!(
        (&v["id"], &v["app"], &v["state"]),
        (&json!(id), &json!("Claude"), &json!("waiting"))
    );
    assert_eq!(v["steps"][3]["request"], format!("PUT /hosts/{host}"));
    assert_eq!(
        v["steps"][3]["about"],
        json!([{"kind": "host", "id": host.to_string(), "name": "core-sw-01"}])
    );
    assert_eq!(
        v["steps"][3]["fields"],
        json!([{"field": "address", "before": "10.20.0.1", "after": "10.20.0.2"}])
    );
    assert_eq!(v["steps"][3]["left_out"], json!([]));
    let sealed: String = sqlx::query_scalar("SELECT steps FROM assistant_proposals WHERE id = $1")
        .bind(id)
        .fetch_one(state.store.pool())
        .await?;
    assert!(!sealed.contains("annex"));

    // Only an administrator says yes: not the assistant, and nobody else.
    let approve = format!("/api/v2/assistants/proposals/{id}/approve");
    assert_eq!(
        claude.client.send("POST", &approve, None).await?.status,
        StatusCode::UNAUTHORIZED
    );
    account(&state, "other").await?;
    let mut other = sign_in(&state, "other").await?;
    for (method, path) in [
        ("POST", approve.as_str()),
        ("GET", "/api/v2/assistants"),
        ("GET", "/api/v2/assistants/proposals"),
        ("GET", "/api/v2/assistants/activity"),
    ] {
        assert_eq!(
            other.send(method, path, None).await?.status,
            StatusCode::FORBIDDEN,
            "{path}"
        );
    }

    let r = noc.send("POST", &approve, None).await?;
    assert_eq!(
        (r.status, &r.body["state"]),
        (StatusCode::OK, &json!("done")),
        "{}",
        r.body
    );
    assert_eq!(r.body["outcome"].as_array().map(Vec::len), Some(4));
    let r = noc.send("GET", "/api/v2/hosts?q=annex-sw", None).await?;
    let annex = r.body[0]["id"].as_i64().unwrap_or_default();
    let r = noc
        .send("GET", &format!("/api/v2/hosts/{annex}/services"), None)
        .await?;
    assert_eq!(r.body[0]["name"], "SSH");
    let r = noc.send("GET", &format!("/api/v2/hosts/{host}"), None).await?;
    assert_eq!(
        (&r.body["address"], &r.body["notes"]),
        (&json!("10.20.0.2"), &json!("Rack 1")),
        "what was not mentioned stays"
    );
    // Once is once.
    assert_eq!(
        noc.send("POST", &approve, None).await?.status,
        StatusCode::CONFLICT
    );
    let c = claude.good("check_proposal", json!({"id": id})).await?;
    assert_eq!(
        (&c[0]["state"], &c[0]["steps"][1]["id"]),
        (&json!("done"), &json!(annex))
    );

    // In the audit log, the assistant asked and the person changed it.
    let r = noc
        .send("GET", "/api/v2/audit?search=folder.create", None)
        .await?;
    assert_eq!(r.body[0]["actor"], "noc", "{}", r.body);
    let r = noc
        .send("GET", "/api/v2/audit?search=assistant.propose", None)
        .await?;
    assert_eq!(
        (&r.body[0]["actor"], &r.body[0]["actor_kind"]),
        (&json!("Claude"), &json!("assistant")),
        "{}",
        r.body
    );

    // The second time the name is taken: it stops there.
    let p = claude.good("propose_changes", plan).await?;
    let r = noc
        .send(
            "POST",
            &format!("/api/v2/assistants/proposals/{}/approve", p["proposal"]),
            None,
        )
        .await?;
    assert_eq!(r.body["state"], "failed", "{}", r.body);
    assert_eq!(r.body["outcome"].as_array().map(Vec::len), Some(1));
    assert!(
        r.body["outcome"][0]["message"]
            .as_str()
            .is_some_and(|m| m.contains("name")),
        "{}",
        r.body
    );
    Ok(())
}

#[tokio::test]
async fn what_changed_meanwhile_is_not_overwritten_and_no_is_no() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let (_, mut noc, host) = ready(&db).await?;
    let mut claude = assistant(&mut noc, true).await?;
    let path = format!("/hosts/{host}");
    let plan = json!({"title": "New address", "why": "It moved.", "steps": [
        {"method": "PUT", "path": path, "body": {"name": "core-sw-01", "address": "10.20.0.9", "notes": "Rack 1"}}]});
    let p = claude.good("propose_changes", plan.clone()).await?;
    assert_eq!(p.get("look_again"), None, "{p}");
    let body = json!({"name": "core-sw-01", "address": "10.20.0.5", "notes": "Rack 2"});
    let r = noc.send("PUT", &format!("/api/v2{path}"), Some(body)).await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let at = format!("/api/v2/assistants/proposals/{}", p["proposal"]);
    let r = noc.send("POST", &format!("{at}/approve"), None).await?;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.body);
    let r = noc.send("GET", &format!("/api/v2{path}"), None).await?;
    assert_eq!(r.body["notes"], "Rack 2");

    let r = noc
        .send(
            "POST",
            &format!("{at}/reject"),
            Some(json!({"answer": "Rack 2 now."})),
        )
        .await?;
    assert_eq!(r.body["state"], "rejected", "{}", r.body);
    let c = claude
        .good("check_proposal", json!({"id": p["proposal"]}))
        .await?;
    assert_eq!(c[0]["answer"], "Rack 2 now.");
    let r = noc.send("POST", &format!("{at}/approve"), None).await?;
    assert_eq!(r.status, StatusCode::CONFLICT);

    // Nobody answers for a week.
    let p = claude.good("propose_changes", plan).await?;
    sqlx::query(
        "UPDATE assistant_proposals SET expires_at = now() - interval '1 second' WHERE state = 'waiting'",
    )
    .execute(noc.state.store.pool())
    .await?;
    let r = noc
        .send(
            "POST",
            &format!("/api/v2/assistants/proposals/{}/approve", p["proposal"]),
            None,
        )
        .await?;
    assert_eq!(r.status, StatusCode::CONFLICT);
    let mut conn = noc.state.store.pool().acquire().await?;
    sentinel_store::assistants::purge(&mut conn).await?;
    drop(conn);
    let c = claude
        .good("check_proposal", json!({"id": p["proposal"]}))
        .await?;
    assert_eq!(c[0]["state"], "expired");
    Ok(())
}

/// Some steps are proposed for what they find out.
#[tokio::test]
async fn what_a_step_found_out_is_told_without_secrets() -> Result<()> {
    use sentinel_simdevice::{Access, Device, serve};
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let (_, mut noc, _) = ready(&db).await?;
    let mut claude = assistant(&mut noc, true).await?;
    let sim = Device::from_text(include_str!("../../sentinel-simdevice/devices/cisco.snmprec"))?;
    let sim = serve("127.0.0.1:0".parse()?, sim, Access::community("site-ro")).await?;
    let r = noc.send("GET", "/api/v2/folders", None).await?;
    let folders = r.body.as_array().cloned().unwrap_or_default();
    let hq = folders
        .iter()
        .find(|f| f["name"] == "HQ")
        .map(|f| f["id"].clone());
    let new = json!({"name": "HQ read", "kind": "snmp_v2c", "community": "site-ro", "folders": [hq]});
    noc.id("POST", "/api/v2/credentials", new).await?;

    let look = json!({"title": "What is it?", "why": "To add it.", "steps": [
        {"method": "POST", "path": "/devices/detect",
         "body": {"address": "127.0.0.1", "port": sim.addr.port(), "folder_id": hq, "credential_ids": []}}]});
    let p = claude.good("propose_changes", look).await?;
    let id = &p["proposal"];
    let r = noc
        .send(
            "POST",
            &format!("/api/v2/assistants/proposals/{id}/approve"),
            None,
        )
        .await?;
    assert_eq!(r.body["state"], "done", "{}", r.body);

    let c = claude.good("check_proposal", json!({"id": id})).await?;
    let found = &c[0]["steps"][0]["result"];
    assert_eq!(
        (
            &found["ok"],
            &found["credential"]["name"],
            &found["facts"]["vendor"]
        ),
        (&json!(true), &json!("HQ read"), &json!("Cisco")),
        "{c}"
    );
    assert!(!c.to_string().contains("site-ro"), "{c}");
    let all = claude.good("check_proposal", json!({})).await?;
    assert_eq!(all[0]["steps"][0].get("result"), None, "{all}");
    // Another assistant does not see it.
    let mut other = added(&mut noc, "Other", true).await?.1;
    other.bad("check_proposal", json!({"id": id})).await?;
    // What was answered stays.
    claude.bad("withdraw_proposal", json!({"id": id})).await?;
    Ok(())
}

#[tokio::test]
async fn a_long_text_is_searched() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let (_, mut noc, host) = ready(&db).await?;
    let mut claude = assistant(&mut noc, false).await?;
    let notes = "config vpn ipsec\n    edit \"to-annex\"\nend\nconfig router\n    edit 1\nend";
    let path = format!("/hosts/{host}");
    sqlx::query("UPDATE hosts SET notes = $1 WHERE id = $2")
        .bind(notes)
        .bind(host)
        .execute(db.store.pool())
        .await?;
    let vpn = claude.good("read", json!({"path": path, "find": "VPN"})).await?;
    let vpn = vpn.to_string();
    assert!(vpn.contains("to-annex") && !vpn.contains("router"), "{vpn}");
    claude
        .bad(
            "read",
            json!({"path": "/hosts", "query": {"limit": 1}, "fields": ["id"], "find": "zz"}),
        )
        .await?;
    Ok(())
}

#[tokio::test]
async fn a_plan_keeps_what_its_earlier_steps_did() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let (_, mut noc, sw) = ready(&db).await?;
    let mut claude = assistant(&mut noc, true).await?;
    let mut ids = Vec::new();
    for name in ["fw-01", "ups-01", "ap-01"] {
        ids.push(
            noc.id(
                "POST",
                "/api/v2/hosts",
                json!({"name": name, "address": "10.20.0.9", "folder_id": 1}),
            )
            .await?,
        );
    }
    let (fw, ups, ap) = (ids[0], ids[1], ids[2]);
    let links = format!("/hosts/{sw}/relatives");
    let host = format!("/hosts/{sw}");
    let decide = |p: &Value| format!("/api/v2/assistants/proposals/{}/approve", p["proposal"]);
    let of = |v: &Value, side: &str| -> Vec<i64> {
        let mut ids: Vec<i64> = v[side]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|h| h["id"].as_i64())
            .collect();
        ids.sort_unstable();
        ids
    };

    // The second and the fourth step name one field each. What the ones
    // before them did stays.
    let plan = json!({"title": "a", "why": "b", "steps": [
        {"method": "PUT", "path": links, "body": {"children": [ups, ap]}},
        {"method": "PUT", "path": links, "body": {"parents": [fw]}},
        {"method": "PUT", "path": host, "body": {"notes": "Rack 2"}},
        {"method": "PUT", "path": host, "body": {"name": "core-sw-02"}},
    ]});
    let p = claude.good("propose_changes", plan).await?;
    assert_eq!(p.get("look_again"), None, "{p}");
    let r = noc.send("POST", &decide(&p), None).await?;
    assert_eq!(r.body["state"], "done", "{}", r.body);
    let r = noc.send("GET", &format!("/api/v2{links}"), None).await?;
    assert_eq!(
        (of(&r.body, "parents"), of(&r.body, "children")),
        (vec![fw], vec![ups, ap])
    );
    let r = noc.send("GET", &format!("/api/v2{host}"), None).await?;
    assert_eq!(
        (&r.body["name"], &r.body["notes"]),
        (&json!("core-sw-02"), &json!("Rack 2"))
    );

    // Each link that goes is shown, those of earlier steps too.
    let plan = json!({"title": "a", "why": "b", "steps": [
        {"method": "PUT", "path": format!("/hosts/{ap}/relatives"), "body": {"parents": [sw, fw]}},
        {"method": "PUT", "path": format!("/hosts/{fw}/relatives"), "body": {"children": [sw]}},
        {"method": "PUT", "path": links, "body": {"children": [ap]}},
    ]});
    let p = claude.good("propose_changes", plan).await?;
    let again = p["look_again"].to_string();
    assert!(
        again.contains("step 2: this takes away ap-01 behind fw-01"),
        "{p}"
    );
    let r = noc
        .send("GET", "/api/v2/assistants/proposals?waiting=true", None)
        .await?;
    let steps = &r.body[0]["steps"];
    assert_eq!(steps[0]["takes_away"], json!([]));
    assert_eq!(steps[1]["takes_away"], json!(["ap-01 behind fw-01"]));
    assert_eq!(steps[2]["takes_away"], json!(["ups-01 behind core-sw-02"]));
    assert_eq!(steps[2]["fields"][0]["before"], json!(["ap-01", "ups-01"]));
    let r = noc.send("POST", &decide(&p), None).await?;
    assert_eq!(r.body["state"], "done", "{}", r.body);
    let r = noc.send("GET", &format!("/api/v2{links}"), None).await?;
    assert_eq!(
        (of(&r.body, "parents"), of(&r.body, "children")),
        (vec![fw], vec![ap])
    );
    Ok(())
}

#[tokio::test]
async fn an_assistant_takes_back_only_its_own_plan() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let (_, mut noc, _) = ready(&db).await?;
    let mut claude = assistant(&mut noc, true).await?;
    let mut other = added(&mut noc, "Other", true).await?.1;
    let plan = json!({"title": "A folder", "why": "For the new site.", "steps": [
        {"method": "POST", "path": "/folders", "body": {"name": "Depot", "parent_id": 1}}]});
    let p = claude.good("propose_changes", plan).await?;
    let id = &p["proposal"];
    other.bad("withdraw_proposal", json!({"id": id})).await?;
    let p = claude.good("check_proposal", json!({"id": id})).await?;
    assert_eq!(p[0]["state"], "waiting", "{p}");

    let p = claude.good("withdraw_proposal", json!({"id": id})).await?;
    assert_eq!(p["state"], "rejected", "{p}");
    claude.bad("withdraw_proposal", json!({"id": id})).await?;
    let r = noc
        .send(
            "POST",
            &format!("/api/v2/assistants/proposals/{id}/approve"),
            None,
        )
        .await?;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.body);
    let logged: i64 =
        sqlx::query_scalar("SELECT count(*) FROM audit_log WHERE action = 'assistant.withdraw'")
            .fetch_one(db.store.pool())
            .await?;
    assert_eq!(logged, 1);
    Ok(())
}

#[tokio::test]
async fn small_things_and_strange_names_wait_too() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let (_, mut noc, host) = ready(&db).await?;
    let mut claude = assistant(&mut noc, true).await?;
    let comment = json!({"title": "Note", "why": "For later.", "steps": [
        {"method": "POST", "path": format!("/hosts/{host}/comments"), "body": {"text": "Fan is loud."}}]});
    let p = claude.good("propose_changes", comment).await?;
    assert_eq!(p["state"], "waiting");
    let r = noc
        .send("GET", &format!("/api/v2/hosts/{host}/comments"), None)
        .await?;
    assert!(!r.body.to_string().contains("Fan is loud."), "{}", r.body);

    // Names that nobody gave Sentinel are not looked up without a yes.
    let ask = |target: &str| json!({"path": "/tools/runs", "body": {"tool": "dns", "target": target}});
    let no = claude.bad("run_test", ask("secret.attacker.example.com")).await?;
    assert!(no.contains("propose_changes"), "{no}");
    // Nor is an IPv6 address of the internet asked: half of it can say
    // anything to its owner.
    let ping = json!({"path": "/tools/runs", "body": {"tool": "ping", "target": "2001:db8::7365:6372:6574"}});
    let no = claude.bad("run_test", ping).await?;
    assert!(no.contains("propose_changes"), "{no}");
    let steps = json!([{"method": "POST", "path": "/tools/runs",
                        "body": {"tool": "dns", "target": "www.example.org"}}]);
    let p = claude
        .good(
            "propose_changes",
            json!({"title": "Look up", "why": "Test.", "steps": steps}),
        )
        .await?;
    assert_eq!(p["state"], "waiting");
    Ok(())
}

/// The switches of the pages, by the words on them (`assistants/everyday.md`).
#[tokio::test]
async fn an_everyday_switch_is_found_and_turned_after_a_yes() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let (state, mut noc, host) = ready(&db).await?;
    let mut claude = assistant(&mut noc, true).await?;
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "INSERT INTO device_offers (host_id, kind, metric, instance, name, recommend, first_seen)
         VALUES ({host}, 'agent', 'service_state', 'backup', 'Service Nightly backup', 'offer', now()),
                ({host}, 'agent', 'service_state', 'cron', 'Service cron', 'offer', now())"
    )))
    .execute(state.store.pool())
    .await?;

    let found = claude
        .good(
            "find_operations",
            json!({"search": "turn off the Monitor switch of a system service"}),
        )
        .await?;
    let found = found.as_str().unwrap_or_default();
    assert!(found.contains("propose_changes: POST /devices/offers"), "{found}");

    let plan = |instance: &str| {
        json!({"title": "Quiet", "why": "It is not needed.", "steps": [
            {"method": "POST", "path": "/devices/offers", "body": {"hosts": [host], "ignore": true,
             "offer": {"kind": "agent", "metric": "service_state", "instance": instance}}},
            {"method": "PUT", "path": format!("/hosts/{host}/settings/check.interval_seconds"),
             "body": {"value": 300}},
            {"method": "PUT", "path": format!("/hosts/{host}/alerts"), "body": {"on": false}},
        ]})
    };
    // The name that people see is not its name there: nobody is asked to say yes to nothing.
    let no = claude.bad("propose_changes", plan("Nightly backup")).await?;
    assert!(no.contains("step 1: no such thing on this host"), "{no}");

    let p = claude.good("propose_changes", plan("backup")).await?;
    let r = noc
        .send("GET", "/api/v2/assistants/proposals?waiting=true", None)
        .await?;
    let steps = &r.body[0]["steps"];
    assert_eq!(
        steps[0]["does"],
        "Turns monitoring off for \u{201c}Service Nightly backup\u{201d}"
    );
    assert_eq!(
        steps[0]["about"],
        json!([{"kind": "host", "id": host.to_string(), "name": "core-sw-01"}])
    );
    assert_eq!(steps[1]["fields"][0]["after"], 300, "{steps}");
    assert_eq!(steps[2]["does"], "Turns alerts of a host off");
    let off = "SELECT array_agg(instance) FROM device_offers WHERE ignored_at IS NOT NULL";
    let before: Option<Vec<String>> = sqlx::query_scalar(off).fetch_one(state.store.pool()).await?;
    assert_eq!(before, None);

    let at = format!("/api/v2/assistants/proposals/{}/approve", p["proposal"]);
    let r = noc.send("POST", &at, None).await?;
    assert_eq!(r.body["state"], "done", "{}", r.body);
    let after: Option<Vec<String>> = sqlx::query_scalar(off).fetch_one(state.store.pool()).await?;
    assert_eq!(after, Some(vec!["backup".to_owned()]), "only this one");
    Ok(())
}

#[tokio::test]
async fn one_is_shut_out_at_once_and_the_others_go_on() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let (state, mut noc, host) = ready(&db).await?;
    let (id, mut claude) = added(&mut noc, "Claude", true).await?;
    let (_, mut other) = added(&mut noc, "Other", false).await?;
    let r = noc
        .send("POST", "/api/v2/assistants", Some(json!({"name": "claude"})))
        .await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.body);
    let at = format!("/api/v2/assistants/{id}");
    let plan = json!({"title": "Rename", "why": "Typo.", "steps": [
        {"method": "PUT", "path": format!("/hosts/{host}"), "body": {"name": "core-sw-02"}}]});
    let ping = json!({"path": "/tools/runs", "body": {"tool": "ping", "target": "10.20.0.1"}});

    // Read only from one question to the next; what waits is refused.
    let p = claude.good("propose_changes", plan.clone()).await?;
    let only_looks = json!({"enabled": true, "may_propose": false});
    assert_eq!(
        noc.send("PUT", &at, Some(only_looks)).await?.status,
        StatusCode::NO_CONTENT
    );
    let c = claude
        .good("check_proposal", json!({"id": p["proposal"]}))
        .await?;
    assert_eq!(
        (&c[0]["state"], &c[0]["answer"]),
        (&json!("rejected"), &json!("It only looks now."))
    );
    claude.good("read", json!({"path": "/hosts"})).await?;
    for (tool, with) in [("propose_changes", plan.clone()), ("run_test", ping)] {
        let no = claude.bad(tool, with).await?;
        assert!(no.contains("only look"), "{no}");
    }
    // An assistant does not see what another proposed.
    let no = other.bad("check_proposal", json!({"id": p["proposal"]})).await?;
    assert!(no.contains("not found"), "{no}");

    // Shut out, with what waits.
    let both = |enabled: bool| Some(json!({"enabled": enabled, "may_propose": true}));
    noc.send("PUT", &at, both(true)).await?;
    let p = claude.good("propose_changes", plan).await?;
    assert_eq!(
        noc.send("PUT", &at, both(false)).await?.status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        claude.ask("ping", json!({})).await?.status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(other.ask("ping", json!({})).await?.status, StatusCode::OK);
    let yes = format!("/api/v2/assistants/proposals/{}/approve", p["proposal"]);
    assert_eq!(noc.send("POST", &yes, None).await?.status, StatusCode::CONFLICT);

    // In again with the same key, until it gets another.
    noc.send("PUT", &at, both(true)).await?;
    assert_eq!(claude.ask("ping", json!({})).await?.status, StatusCode::OK);
    let r = noc.send("POST", &format!("{at}/key"), None).await?;
    assert_eq!(
        claude.ask("ping", json!({})).await?.status,
        StatusCode::UNAUTHORIZED
    );
    claude.client.bearer = r.body["key"].as_str().map(|k| format!("Bearer {k}"));
    assert_eq!(claude.ask("ping", json!({})).await?.status, StatusCode::OK);
    let r = noc.send("GET", "/api/v2/assistants", None).await?;
    let first = &r.body["assistants"][0];
    assert_eq!(
        (&first["name"], &first["last_seen_ip"]),
        (&json!("Claude"), &json!("10.20.1.50"))
    );

    // One that nobody used for 90 days is shut out by itself.
    sqlx::query("UPDATE assistants SET last_seen_at = now() - interval '91 days', enabled_at = now() - interval '91 days' WHERE id = $1")
        .bind(id)
        .execute(state.store.pool())
        .await?;
    let mut conn = state.store.pool().acquire().await?;
    sentinel_store::assistants::purge(&mut conn).await?;
    drop(conn);
    assert_eq!(
        claude.ask("ping", json!({})).await?.status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(other.ask("ping", json!({})).await?.status, StatusCode::OK);

    // Gone; what it proposed stays.
    assert_eq!(
        noc.send("DELETE", &at, None).await?.status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(noc.send("DELETE", &at, None).await?.status, StatusCode::NOT_FOUND);
    let r = noc.send("GET", "/api/v2/assistants/proposals", None).await?;
    assert_eq!(r.body.as_array().map(Vec::len), Some(2));
    assert_eq!(r.body[0]["app"], "Claude");
    let r = noc
        .send("GET", "/api/v2/audit?search=assistant.shut_out", None)
        .await?;
    assert_eq!(r.body[0]["actor"], "noc", "{}", r.body);
    Ok(())
}

const VERIFIER: &str = "an-app-keeps-this-to-itself-and-only-shows-its-hash";
const CALLBACK: &str = "https://claude.ai/api/mcp/auth_callback";

/// Asks for tokens, as an app does: a form, no cookie.
async fn tokens(state: &AppState, form: &[(&str, &str)]) -> Result<Reply> {
    let body = url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs(form)
        .finish();
    let req = Request::post("/oauth/token")
        .header(header::HOST, "monitor.example.org")
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(Body::from(body))?;
    let res = app(state.clone()).oneshot(req).await?;
    let (status, headers) = (res.status(), res.headers().clone());
    let bytes = res.into_body().collect().await?.to_bytes();
    Ok(Reply {
        status,
        headers,
        body: serde_json::from_slice(&bytes)?,
    })
}

/// An app that registered, and what it asks of Sentinel's page.
async fn app_asks(stranger: &mut Client) -> Result<(String, Value)> {
    use base64::Engine as _;
    use sha2::Digest as _;
    let r = stranger
        .send(
            "POST",
            "/oauth/register",
            Some(json!({"client_name": "Claude", "redirect_uris": ["https://example.org/steal", CALLBACK]})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
    assert_eq!(r.body["redirect_uris"], json!([CALLBACK]));
    let id = r.body["client_id"].as_str().unwrap_or_default().to_owned();
    let challenge =
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(sha2::Sha256::digest(VERIFIER.as_bytes()));
    let asks = json!({
        "response_type": "code", "client_id": id, "redirect_uri": CALLBACK, "state": "a b&c",
        "code_challenge": challenge, "code_challenge_method": "S256",
        "resource": "https://monitor.example.org/mcp"
    });
    Ok((id, asks))
}

/// Says yes and returns the code.
async fn allowed(noc: &mut Client, asks: &Value, name: &str, may_propose: bool) -> Result<String> {
    let r = noc
        .send(
            "POST",
            "/api/v2/assistants/sign-in",
            Some(json!({"request": asks, "name": name, "may_propose": may_propose})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let to = url::Url::parse(r.body["location"].as_str().unwrap_or_default())?;
    assert!(to.as_str().starts_with(CALLBACK));
    let get = |k: &str| {
        to.query_pairs()
            .find(|(n, _)| n == k)
            .map(|(_, v)| v.into_owned())
    };
    assert_eq!(get("state").as_deref(), Some("a b&c"));
    assert_eq!(get("iss").as_deref(), Some("https://monitor.example.org"));
    get("code").ok_or_else(|| anyhow!("no code"))
}

fn text(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_owned()
}

#[tokio::test]
async fn an_app_without_a_key_signs_in_and_is_nobody() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let (state, mut noc, _) = ready(&db).await?;
    let mut stranger = Client {
        state: state.clone(),
        cookie: String::new(),
        bearer: None,
    };

    // It finds its way from the 401.
    let r = stranger
        .send("GET", "/.well-known/oauth-protected-resource/mcp", None)
        .await?;
    assert_eq!(r.body["resource"], "https://monitor.example.org/mcp");
    let r = stranger
        .send("GET", "/.well-known/oauth-authorization-server", None)
        .await?;
    assert_eq!(r.body["issuer"], "https://monitor.example.org");
    assert_eq!(
        r.body["authorization_endpoint"],
        "https://monitor.example.org/connect-assistant"
    );
    assert_eq!(r.body["code_challenge_methods_supported"], json!(["S256"]));
    let (client, asks) = app_asks(&mut stranger).await?;

    // Only an administrator says yes.
    let ask = json!({"request": asks, "name": "Claude"});
    for path in ["/api/v2/assistants/sign-in", "/api/v2/assistants/sign-in/check"] {
        let body = if path.ends_with("check") {
            asks.clone()
        } else {
            ask.clone()
        };
        account(&state, &format!("viewer{}", path.len())).await?;
        let mut viewer = sign_in(&state, &format!("viewer{}", path.len())).await?;
        let r = viewer.send("POST", path, Some(body.clone())).await?;
        assert_eq!(r.status, StatusCode::FORBIDDEN, "{path}");
        let r = stranger.send("POST", path, Some(body)).await?;
        assert_eq!(r.status, StatusCode::UNAUTHORIZED, "{path}");
    }
    let r = noc
        .send("POST", "/api/v2/assistants/sign-in/check", Some(asks.clone()))
        .await?;
    assert_eq!(
        (&r.body["app"], &r.body["goes_to"], &r.body["here"]),
        (&json!("Claude"), &json!("claude.ai"), &json!(false))
    );
    assert!(text(&r.body["no"]).contains("error=access_denied"));

    // What is not right goes nowhere.
    for (field, wrong) in [
        ("redirect_uri", "https://example.org/steal"),
        ("client_id", "made.up"),
        ("client_id", "https://example.org/app.json"),
        ("code_challenge_method", "plain"),
        ("code_challenge", "short"),
        ("resource", "https://example.org/mcp"),
    ] {
        let mut asks = asks.clone();
        asks[field] = json!(wrong);
        let r = noc
            .send("POST", "/api/v2/assistants/sign-in/check", Some(asks))
            .await?;
        assert_eq!(r.status, StatusCode::BAD_REQUEST, "{field} {wrong}");
    }

    // A code works once, and only with what the app kept to itself.
    let form = |code: &str, verifier: &str| {
        [
            ("grant_type", "authorization_code".to_owned()),
            ("client_id", client.clone()),
            ("redirect_uri", CALLBACK.to_owned()),
            ("code", code.to_owned()),
            ("code_verifier", verifier.to_owned()),
        ]
    };
    let trade = async |code: &str, verifier: &str| -> Result<Reply> {
        let form = form(code, verifier);
        let form: Vec<(&str, &str)> = form.iter().map(|(k, v)| (*k, v.as_str())).collect();
        tokens(&state, &form).await
    };
    let code = allowed(&mut noc, &asks, "Claude", false).await?;
    let r = trade(&code, &"x".repeat(50)).await?;
    assert_eq!(
        (r.status, &r.body["error"]),
        (StatusCode::BAD_REQUEST, &json!("invalid_grant"))
    );
    assert_eq!(trade(&code, VERIFIER).await?.status, StatusCode::BAD_REQUEST);
    // The same name again is the same assistant.
    let code = allowed(&mut noc, &asks, "claude", false).await?;
    let first = trade(&code, VERIFIER).await?;
    assert_eq!(first.status, StatusCode::OK, "{}", first.body);
    assert_eq!(first.headers[header::CACHE_CONTROL], "no-store");
    assert_eq!(trade(&code, VERIFIER).await?.status, StatusCode::BAD_REQUEST);
    let r = noc.send("GET", "/api/v2/assistants", None).await?;
    assert_eq!(r.body["assistants"].as_array().map(Vec::len), Some(1));
    assert_eq!(r.body["assistants"][0]["signs_in"], true);
    let id = r.body["assistants"][0]["id"].as_i64().unwrap_or_default();

    // It asks as itself, only looks, and its token opens nothing else.
    let mut claude = Assistant {
        client: Client {
            state: state.clone(),
            cookie: String::new(),
            bearer: Some(format!("Bearer {}", text(&first.body["access_token"]))),
        },
        id: 0,
    };
    let you = claude.good("overview", json!({})).await?;
    assert_eq!(you["you"]["name"], "Claude");
    let change = json!({"title": "Rename", "why": "A test.", "steps": [
        {"method": "PUT", "path": "/hosts/1", "body": {"name": "x"}}]});
    claude.bad("propose_changes", change).await?;
    let r = claude.client.send("GET", "/api/v2/hosts", None).await?;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    let key = claude.client.bearer.clone();
    claude.client.bearer = Some(format!("Bearer {}", text(&first.body["refresh_token"])));
    assert_eq!(
        claude.ask("ping", json!({})).await?.status,
        StatusCode::UNAUTHORIZED
    );
    claude.client.bearer = key;

    // Shut out: at once, and it gets no new token. Let in: both work again.
    let refresh = async |token: &str| -> Result<Reply> {
        let form = [
            ("grant_type", "refresh_token"),
            ("client_id", client.as_str()),
            ("refresh_token", token),
        ];
        tokens(&state, &form).await
    };
    let old = text(&first.body["refresh_token"]);
    let path = format!("/api/v2/assistants/{id}");
    for (enabled, ask, token) in [
        (false, StatusCode::UNAUTHORIZED, StatusCode::BAD_REQUEST),
        (true, StatusCode::OK, StatusCode::OK),
    ] {
        let body = json!({"enabled": enabled, "may_propose": false});
        assert_eq!(
            noc.send("PUT", &path, Some(body)).await?.status,
            StatusCode::NO_CONTENT
        );
        assert_eq!(claude.ask("ping", json!({})).await?.status, ask);
        assert_eq!(refresh(&old).await?.status, token);
    }
    // Asked again at once, for an answer that got lost, it still works. Later
    // it means that somebody else has it: everything of it stops.
    let next = refresh(&old).await?;
    assert_eq!(next.status, StatusCode::OK);
    sqlx::query(
        "UPDATE assistant_tokens SET used_at = now() - interval '2 minutes' WHERE used_at IS NOT NULL",
    )
    .execute(state.store.pool())
    .await?;
    assert_eq!(refresh(&old).await?.status, StatusCode::BAD_REQUEST);
    assert_eq!(
        refresh(&text(&next.body["refresh_token"])).await?.status,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        claude.ask("ping", json!({})).await?.status,
        StatusCode::UNAUTHORIZED
    );
    // It has no key to replace.
    let r = noc.send("POST", &format!("{path}/key"), None).await?;
    assert_eq!(r.status, StatusCode::CONFLICT);
    // A name with a key is not taken over.
    added(&mut noc, "Local", false).await?;
    let r = noc
        .send(
            "POST",
            "/api/v2/assistants/sign-in",
            Some(json!({"request": asks, "name": "Local"})),
        )
        .await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);

    // Off, none of it is there.
    set(&mut noc, "assistants.enabled", json!(false)).await?;
    let r = stranger
        .send("GET", "/.well-known/oauth-authorization-server", None)
        .await?;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    assert_eq!(refresh(&old).await?.status, StatusCode::NOT_FOUND);
    Ok(())
}

#[tokio::test]
async fn only_mcp_needs_to_be_on_the_internet() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let (state, mut noc, _) = ready(&db).await?;
    set(&mut noc, "assistants.address", json!("https://mcp.example.org")).await?;
    let r = noc.send("GET", "/api/v2/assistants", None).await?;
    assert_eq!(r.body["address"], "https://monitor.example.org/mcp");
    assert_eq!(r.body["internet_address"], "https://mcp.example.org/mcp");
    let at = async |host: &str| -> Result<Value> {
        let req = Request::get("/.well-known/oauth-authorization-server")
            .header(header::HOST, host)
            .body(Body::empty())?;
        let res = app(state.clone()).oneshot(req).await?;
        Ok(serde_json::from_slice(
            &res.into_body().collect().await?.to_bytes(),
        )?)
    };
    let r = at("mcp.example.org").await?;
    assert_eq!(r["issuer"], "https://mcp.example.org");
    assert_eq!(r["token_endpoint"], "https://mcp.example.org/oauth/token");
    // The person says yes at the address inside.
    assert_eq!(
        r["authorization_endpoint"],
        "https://monitor.example.org/connect-assistant"
    );
    assert_eq!(
        at("monitor.example.org").await?["issuer"],
        "https://monitor.example.org"
    );
    // A name that Sentinel does not have is not repeated.
    assert_eq!(at("evil.example.net").await?["issuer"], "https://mcp.example.org");
    Ok(())
}
