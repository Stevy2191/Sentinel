//! Graphs of any values, and saved ones (phase 3, H8), against a test database
//! (they skip without one; see `scripts/test-db.sh`).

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
    async fn new(db: &TestDb, name: &str, role: i32) -> Result<Self> {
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
                    username: name,
                    display_name: "",
                    email: None,
                    password: &pw,
                    must_change_password: false,
                },
                &Actor::system("test"),
                &Origin::default(),
            )
            .await?;
        sqlx::query(
            "UPDATE user_roles SET role_id = $2 WHERE user_id = (SELECT id FROM users WHERE username = $1)",
        )
        .bind(name)
        .bind(role)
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
                Some(json!({"username": name, "password": PASSWORD})),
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

/// Two hosts with a value each, and a port of the first; the ids of the
/// hosts and of the values. An hour of readings, 0 to 59.
async fn measured(c: &mut Client) -> Result<([i64; 2], [i64; 3])> {
    let mut hosts = [0; 2];
    for (n, name) in ["core-sw-01", "ahv-01"].into_iter().enumerate() {
        let body = json!({"folder_id": 1, "name": name, "address": format!("10.20.0.{}", n + 2)});
        hosts[n] = c.ok("POST", "/api/v2/hosts", Some(body)).await?["id"]
            .as_i64()
            .unwrap_or_default();
    }
    let ids: Vec<i64> = sqlx::query_scalar(
        "WITH port AS (
             INSERT INTO interfaces (host_id, key, name, long_name, description, if_index, if_type, admin_status, oper_status, kind)
             VALUES ($1, 'k', 'Te1/1/1', 'TenGigabit 1/1/1', 'To the Annex', 1, 6, 'up', 'up', 'physical') RETURNING id)
         INSERT INTO series (host_id, service, metric, instance, kind, unit)
         SELECT $1, '', 'rtt_avg', '', 'gauge', 'ms'
         UNION ALL SELECT $1, '@device', 'port.in', (SELECT id::TEXT FROM port), 'gauge', 'bps'
         UNION ALL SELECT $2, '', 'rtt_avg', '', 'gauge', 'ms'
         RETURNING id",
    )
    .bind(hosts[0])
    .bind(hosts[1])
    .fetch_all(c.state.store.pool())
    .await?;
    sqlx::query(
        "INSERT INTO metrics (series_id, at, value)
         SELECT s, to_timestamp((floor(extract(epoch FROM now()) / 300) * 300) - 3600 + n * 60), n
         FROM unnest($1::BIGINT[]) s, generate_series(0, 59) n",
    )
    .bind(&ids)
    .execute(c.state.store.pool())
    .await?;
    Ok((hosts, [ids[0], ids[1], ids[2]]))
}

#[tokio::test]
async fn values_are_found_and_drawn() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db, "noc", 1).await?;
    let ([core, ahv], [rtt, port, other]) = measured(&mut c).await?;

    // By the port's name, its description, or what people call the value.
    for q in ["core%20te1/1/1", "annex%20traffic", "PORT.IN"] {
        let found = c.ok("GET", &format!("/api/v2/graphs/values?q={q}"), None).await?;
        assert_eq!(found.as_array().map(Vec::len), Some(1), "{q}: {found}");
        assert_eq!(
            (&found[0]["id"], &found[0]["instance"]),
            (&json!(port), &json!("Te1/1/1"))
        );
        assert_eq!(
            (&found[0]["device"], &found[0]["service"]),
            (&json!(true), &json!(""))
        );
    }
    // What people type is no pattern.
    assert_eq!(
        c.ok("GET", "/api/v2/graphs/values?q=%25%25", None).await?,
        json!([])
    );
    let of_host = c
        .ok("GET", &format!("/api/v2/graphs/values?host={core}"), None)
        .await?;
    assert_eq!(of_host.as_array().map(Vec::len), Some(2));
    for bad in ["", "?q=a", "?ids=1,x", "?ids=1,2,3,4,5,6,7,8,9"] {
        let r = c
            .send("GET", &format!("/api/v2/graphs/values{bad}"), None)
            .await?;
        assert_eq!(r.status, StatusCode::BAD_REQUEST, "{bad}");
    }

    // A problem that is open, a downtime, and one of long ago.
    sqlx::query(
        "INSERT INTO problems (host_id, service, severity, output, opened_at, last_change_at, closed_at) VALUES
             ($1, 'Ping', 'high', 'x', now() - INTERVAL '20 minutes', now(), NULL),
             ($1, 'SSH', 'high', 'x', now() - INTERVAL '9 days', now(), now() - INTERVAL '8 days')",
    )
    .bind(core)
    .execute(db.store.pool())
    .await?;
    sqlx::query(
        "WITH d AS (INSERT INTO downtimes (starts_at, ends_at, reason, author)
                    VALUES (now() - INTERVAL '40 minutes', now() + INTERVAL '1 hour', 'New firmware', 'noc') RETURNING id)
         INSERT INTO downtime_hosts (downtime_id, host_id, starts_at, ends_at)
         SELECT id, $1, now() - INTERVAL '40 minutes', now() + INTERVAL '1 hour' FROM d",
    )
    .bind(ahv)
    .execute(db.store.pool())
    .await?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_secs();
    let ask = format!(
        "/api/v2/graphs/data?from={}&to={now}&ids={other},{port},999999",
        now - 7200
    );
    let g = c.ok("GET", &ask, None).await?;
    let lines = g["lines"].as_array().cloned().unwrap_or_default();
    assert_eq!(lines.len(), 2, "{g}");
    assert_eq!((&lines[0]["id"], &lines[1]["id"]), (&json!(other), &json!(port)));
    assert_eq!(lines[0]["points"].as_array().map(Vec::len), Some(60));
    assert_eq!(
        (&lines[0]["low"], &lines[0]["average"], &lines[0]["high"]),
        (&json!(0.0), &json!(29.5), &json!(59.0))
    );
    // Of the averages 2, 7, 12 ... 57.
    let p95 = lines[0]["p95"].as_f64().unwrap_or_default();
    assert!((p95 - 54.25).abs() < 1e-9, "{p95}");
    let spans = g["spans"].as_array().cloned().unwrap_or_default();
    assert_eq!(spans.len(), 2, "{g}");
    assert_eq!(
        (&spans[0]["kind"], &spans[0]["what"], &spans[0]["to"]),
        (&json!("problem"), &json!("Ping"), &Value::Null)
    );
    assert_eq!(
        (&spans[1]["kind"], &spans[1]["what"]),
        (&json!("downtime"), &json!("New firmware"))
    );

    for (from, to) in [(100, 100), (-5, 100), (0, 999_999_999)] {
        let r = c
            .send(
                "GET",
                &format!("/api/v2/graphs/data?from={from}&to={to}&ids={rtt}"),
                None,
            )
            .await?;
        assert_eq!(r.status, StatusCode::BAD_REQUEST, "{from} to {to}");
    }

    // Someone who sees another folder finds nothing of these hosts.
    let mut v = Client::new(&db, "annex", 3).await?;
    sqlx::query(
        "WITH f AS (INSERT INTO folders (parent_id, name) VALUES (1, 'Annex') RETURNING id)
         INSERT INTO user_scopes (user_id, folder_id) SELECT u.id, f.id FROM users u, f WHERE u.username = 'annex'",
    )
    .execute(db.store.pool())
    .await?;
    assert_eq!(
        v.ok("GET", "/api/v2/graphs/values?q=core", None).await?,
        json!([])
    );
    let g = v.ok("GET", &ask, None).await?;
    assert_eq!((&g["lines"], &g["spans"]), (&json!([]), &json!([])));
    Ok(())
}

/// Two ports at the end of a month, in a time zone of its own.
#[tokio::test]
async fn ports_are_added_up_by_month() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db, "noc", 1).await?;
    let (hosts, _) = measured(&mut c).await?;
    c.ok(
        "PUT",
        &format!("/api/v2/hosts/{}/settings/time_zone", hosts[0]),
        Some(json!({"value": "America/Chicago"})),
    )
    .await?;
    // At the end of a month these are older than single readings are kept.
    sqlx::query("SELECT remove_retention_policy('metrics')")
        .execute(c.state.store.pool())
        .await?;
    // The second port misses every other 5 minutes, as when polls drift.
    // All of it is in the last 100 hours of last month in Chicago, the last of
    // them being this month in UTC.
    let ports: Vec<i64> = sqlx::query_scalar(
        "WITH port AS (
             INSERT INTO interfaces (host_id, key, name, long_name, description, if_index, if_type, admin_status, oper_status, kind)
             SELECT $1, n::TEXT, n::TEXT, '', '', n, 6, 'up', 'up', 'physical' FROM generate_series(11, 12) n RETURNING id, if_index
         ), made AS (
             INSERT INTO series (host_id, service, metric, instance, kind, unit)
             SELECT $1, '@device', m, id::TEXT, 'gauge', 'bps' FROM port, unnest(ARRAY['port.in', 'port.out']) m
             RETURNING id, metric, instance
         ), month AS (SELECT date_trunc('month', now() AT TIME ZONE 'America/Chicago') AT TIME ZONE 'America/Chicago' AS at
         ), kept AS (
             INSERT INTO metrics (series_id, at, value)
             SELECT s.id, month.at - interval '100 hours' + n * interval '5 minutes' + interval '7 seconds',
                    CASE WHEN s.metric = 'port.out' THEN 800 WHEN n % 100 < 96 THEN 8000 ELSE 80000 END
             FROM made s JOIN port p ON p.id::TEXT = s.instance, month, generate_series(0, 1199) n
             WHERE p.if_index = 11 OR n % 2 = 0)
         SELECT id FROM port ORDER BY if_index",
    )
    .bind(hosts[0])
    .fetch_all(c.state.store.pool())
    .await?;
    // The database's own job may have been there before the readings.
    let mut tries = 0;
    while let Err(e) =
        sqlx::query("CALL refresh_continuous_aggregate('metrics_5m', NULL, now() - interval '1 hour')")
            .execute(c.state.store.pool())
            .await
    {
        tries += 1;
        if tries > 20 || !e.to_string().contains("concurrent refresh") {
            return Err(e.into());
        }
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    }
    let path = format!("/api/v2/hosts/{}/ports/months?ports=", hosts[0]);
    let one = c.ok("GET", &format!("{path}{}", ports[0]), None).await?;
    assert_eq!(one["time_zone"], "America/Chicago");
    assert_eq!(one["months"].as_array().map(Vec::len), Some(1), "{one}");
    let m = &one["months"][0];
    // 4 of 100 are above it, so they do not count for the 95th percentile.
    assert_eq!((&m["in_p95"], &m["out_p95"]), (&json!(8000.0), &json!(800.0)));
    assert_eq!(
        m["in_bytes"],
        json!((1152.0 * 8000.0 + 48.0 * 80000.0) * 300.0 / 8.0)
    );
    assert_eq!(m["out_bytes"], json!(1200.0 * 800.0 * 300.0 / 8.0));
    let share = m["measured"].as_f64().unwrap_or_default();
    assert!((100.0 / 745.0..=100.0 / 670.0).contains(&share), "{share}");
    // The gaps of the other one are filled, but for the very last.
    let both = c
        .ok("GET", &format!("{path}{},{}", ports[1], ports[0]), None)
        .await?;
    assert_eq!(both["months"][0]["in_p95"], 16000.0, "{both}");
    assert_eq!(
        both["months"][0]["out_bytes"],
        json!(2399.0 * 800.0 * 300.0 / 8.0),
        "{both}"
    );
    let bad = c.send("GET", &format!("{path}x"), None).await?;
    assert_eq!(bad.status, StatusCode::BAD_REQUEST);
    // Ports of another host say nothing.
    let other = format!("/api/v2/hosts/{}/ports/months?ports={}", hosts[1], ports[0]);
    assert_eq!(c.ok("GET", &other, None).await?["months"], json!([]));
    let values = format!("/api/v2/graphs/values?host={}&port={}", hosts[0], ports[0]);
    assert_eq!(
        c.ok("GET", &values, None).await?.as_array().map(Vec::len),
        Some(2)
    );
    Ok(())
}

#[tokio::test]
async fn graphs_are_saved_and_shared() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db, "noc", 1).await?;
    let mut v = Client::new(&db, "guest", 3).await?;
    let graph = |name: &str, shared: bool| json!({"name": name, "shared": shared, "content": {"series": [1, 2], "hours": 168, "draw": "line", "stack": true}});
    let own = c
        .ok("POST", "/api/v2/graphs", Some(graph(" Core uplinks ", false)))
        .await?;
    assert_eq!(
        (&own["name"], &own["mine"], &own["owner"]),
        (&json!("Core uplinks"), &json!(true), &json!("noc"))
    );
    let r = c
        .send("POST", "/api/v2/graphs", Some(graph("core UPLINKS", false)))
        .await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.body);
    let mut none = graph("None", false);
    none["content"]["series"] = json!([]);
    let r = c.send("POST", "/api/v2/graphs", Some(none)).await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);

    // Nobody else sees it until it is shared, and a Viewer changes nothing.
    let path = format!("/api/v2/graphs/{}", own["id"]);
    assert_eq!(v.ok("GET", "/api/v2/graphs", None).await?, json!([]));
    assert_eq!(v.send("DELETE", &path, None).await?.status, StatusCode::NOT_FOUND);
    c.ok("PUT", &path, Some(graph("Core uplinks", true))).await?;
    let seen = v.ok("GET", "/api/v2/graphs", None).await?;
    assert_eq!(
        (&seen[0]["mine"], &seen[0]["may_edit"]),
        (&json!(false), &json!(false))
    );
    assert_eq!(v.send("DELETE", &path, None).await?.status, StatusCode::FORBIDDEN);
    assert_eq!(
        v.send("PUT", &path, Some(graph("x", true))).await?.status,
        StatusCode::FORBIDDEN
    );

    // Viewers have their own, but do not share.
    let r = v
        .send("POST", "/api/v2/graphs", Some(graph("Mine", true)))
        .await?;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    v.ok("POST", "/api/v2/graphs", Some(graph("Mine", false))).await?;

    // A shared graph outlives its owner, a private one does not.
    sqlx::query("DELETE FROM users WHERE username = 'guest'")
        .execute(db.store.pool())
        .await?;
    sqlx::query("UPDATE saved_graphs SET owner_id = NULL WHERE shared")
        .execute(db.store.pool())
        .await?;
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM saved_graphs")
        .fetch_one(db.store.pool())
        .await?;
    assert_eq!(left, 1);
    // Someone has to see it.
    let r = c.send("PUT", &path, Some(graph("Core uplinks", false))).await?;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.body);
    assert_eq!(
        c.send("DELETE", &path, None).await?.status,
        StatusCode::NO_CONTENT
    );
    Ok(())
}

#[tokio::test]
async fn front_panels_are_put_right_by_model() -> Result<()> {
    let Some(db) = TestDb::migrated().await? else {
        return Ok(());
    };
    let mut c = Client::new(&db, "noc", 1).await?;
    let mut v = Client::new(&db, "guest", 3).await?;
    const PATH: &str = "/api/v2/front-panels";
    let panel = |model: &str, last: u32| json!({"model": model, "groups": [{"first": 1, "last": last, "kind": "sfp", "rows": 2}]});
    assert_eq!(
        v.send("PUT", PATH, Some(panel("ES-16", 12))).await?.status,
        StatusCode::FORBIDDEN
    );
    c.ok("PUT", PATH, Some(panel("ES-16", 12))).await?;
    // The same model, whatever its case.
    c.ok("PUT", PATH, Some(panel("es-16", 16))).await?;
    let all = v.ok("GET", PATH, None).await?;
    assert_eq!(all.as_array().map(Vec::len), Some(1), "{all}");
    assert_eq!(
        (&all[0]["groups"][0]["last"], &all[0]["saved_by"]),
        (&json!(16), &json!("noc"))
    );
    for bad in [panel("", 12), panel("ES-16", 0)] {
        let r = c.send("PUT", PATH, Some(bad)).await?;
        assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.body);
    }
    let one = format!("{PATH}?model=Es-16");
    assert_eq!(v.send("DELETE", &one, None).await?.status, StatusCode::FORBIDDEN);
    c.ok("DELETE", &one, None).await?;
    assert_eq!(c.send("DELETE", &one, None).await?.status, StatusCode::NOT_FOUND);
    let told: i64 = sqlx::query_scalar("SELECT count(*) FROM audit_log WHERE action LIKE 'front_panel.%'")
        .fetch_one(db.store.pool())
        .await?;
    assert_eq!(told, 3);
    Ok(())
}
