//! At which site hosts run, against a test database (they skip without one;
//! see `scripts/test-db.sh`). The tables of the switches are made up.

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
use sentinel_server::connections::{self, whereabouts};
use sentinel_server::ingest::{CheckResult, Judge, Verdict};
use sentinel_server::secrets::{KeyRing, SecretKey};
use sentinel_server::settings::Settings;
use sentinel_server::{AppState, app, moved};
use sentinel_state::HostState;
use sentinel_store::audit::{Actor, Origin};
use sentinel_store::stations::{self, HasAddress, OnPort, Whole};
use sentinel_store::telling;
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

const MIN: i64 = 60;

/// Two sites with one switch each. Port 1 of a switch leads to the other one;
/// servers are on ports from 2 on.
struct Net {
    db: TestDb,
    c: Client,
    judge: Judge,
    hq: i64,
    recovery: i64,
    /// The switch of each site and its ports.
    sw: [(i64, Vec<i64>); 2],
    servers: Vec<i64>,
    start: i64,
    now: i64,
    /// What the switch of each site has: (server, port).
    table: [Vec<(usize, usize)>; 2],
    /// What else it has: (station, port).
    others: [Vec<(u8, usize)>; 2],
    /// That switch does not answer.
    silent: [bool; 2],
}

const HQ: usize = 0;
const RECOVERY: usize = 1;

fn mac(server: usize) -> String {
    format!("02:00:00:00:00:{:02x}", server + 1)
}

impl Net {
    async fn new() -> Result<Option<Self>> {
        let Some(db) = TestDb::migrated().await? else {
            return Ok(None);
        };
        let mut c = Client::new(&db).await?;
        let mut sites = Vec::new();
        for name in ["HQ", "Recovery site"] {
            let site = json!({"name": name, "parent_id": 1, "site": {}});
            let made = c.ok("POST", "/api/v2/folders", Some(site)).await?;
            sites.push(made["id"].as_i64().unwrap_or(0));
        }
        let mut hosts = Vec::new();
        for (name, site, n) in [
            ("core-sw-01", 0, 1),
            ("recovery-sw-01", 1, 2),
            ("app-01", 0, 11),
            ("db-01", 0, 12),
            ("files-01", 0, 13),
        ] {
            let host = json!({"name": name, "folder_id": sites[site], "address": format!("10.20.0.{n}"),
                              "check": {"mode": "icmp"}});
            let made = c.ok("POST", "/api/v2/hosts", Some(host)).await?;
            hosts.push(made["id"].as_i64().unwrap_or(0));
        }
        let pool = db.store.pool();
        sqlx::query("UPDATE hosts SET kind = 'network' WHERE name LIKE '%-sw-01'")
            .execute(pool)
            .await?;
        sqlx::query(
            "INSERT INTO host_tags (host_id, group_id, choice_id, source)
             SELECT h.id, g.id, c.id, 'manual' FROM hosts h, tag_groups g JOIN tag_choices c ON c.group_id = g.id
             WHERE h.id = ANY($1) AND g.built_in = 'category' AND c.built_in = 'servers'
             ON CONFLICT (host_id, group_id) DO UPDATE SET choice_id = EXCLUDED.choice_id",
        )
        .bind(&hosts[2..])
        .execute(pool)
        .await?;
        let mut sw = Vec::new();
        for id in &hosts[..2] {
            let ports: Vec<i64> = sqlx::query_scalar(
                "INSERT INTO interfaces (host_id, key, name, if_index, kind, admin_status, oper_status)
                 SELECT $1, n::TEXT, '0/' || n, n, 'physical', 'up', 'up' FROM generate_series(1, 5) n RETURNING id",
            )
            .bind(id)
            .fetch_all(pool)
            .await?;
            sw.push((*id, ports));
        }
        sqlx::query(
            "INSERT INTO links (a_host_id, a_port_id, b_host_id, b_port_id, basis, sources, first_seen, last_seen)
             VALUES ($1, $2, $3, $4, 'both_ends', '{lldp}', now(), now())",
        )
        .bind(sw[0].0)
        .bind(sw[0].1[0])
        .bind(sw[1].0)
        .bind(sw[1].1[0])
        .execute(pool)
        .await?;
        let start = sentinel_server::health::now() - 7 * 86_400;
        let (b, a) = (sw.remove(1), sw.remove(0));
        let mut net = Self {
            db,
            c,
            judge: Judge::default(),
            hq: sites[0],
            recovery: sites[1],
            sw: [a, b],
            servers: hosts[2..].to_vec(),
            start,
            now: start,
            table: [vec![(0, 1), (1, 2), (2, 3)], vec![(0, 0), (1, 0), (2, 0)]],
            others: [Vec::new(), Vec::new()],
            silent: [false, false],
        };
        for h in hosts {
            net.is(h, HostState::Up).await?;
        }
        Ok(Some(net))
    }

    async fn is(&mut self, host: i64, state: HostState) -> Result<()> {
        // Three in a row are sure.
        for ago in [2, 1, 0] {
            let r = CheckResult {
                host_id: host,
                service: String::new(),
                at: self.now - ago,
                verdict: Verdict::Host(state),
                output: String::new(),
                values: Vec::new(),
                passive: false,
            };
            let _ = self.judge.result(&self.db.store, &r).await?;
        }
        Ok(())
    }

    /// Both switches are read, and everything is looked at.
    async fn read(&mut self) -> Result<()> {
        let mut conn = self.db.store.pool().acquire().await?;
        for site in [HQ, RECOVERY] {
            if self.silent[site] {
                continue;
            }
            let (id, ports) = &self.sw[site];
            let table: Vec<OnPort> = self.table[site]
                .iter()
                .map(|(server, port)| OnPort {
                    vlan: 10,
                    mac: mac(*server),
                    interface_id: ports[*port],
                })
                .chain(self.others[site].iter().map(|(n, port)| OnPort {
                    vlan: 10,
                    mac: format!("02:00:00:00:01:{n:02x}"),
                    interface_id: ports[*port],
                }))
                .collect();
            stations::sync_macs(&mut conn, *id, &table, &Whole::All, self.now).await?;
            if site == HQ {
                let arp: Vec<HasAddress> = (0..3)
                    .map(|n| HasAddress {
                        interface_id: None,
                        address: format!("10.20.0.{}", 11 + n),
                        mac: mac(n),
                    })
                    .collect();
                stations::sync_arp(&mut conn, *id, &arp, true, self.now).await?;
            }
        }
        drop(conn);
        whereabouts::round(&self.db.store, self.now).await?;
        moved::round(&self.db.store, &mut self.judge, self.now).await?;
        Ok(())
    }

    /// So many readings, five minutes apart.
    async fn readings(&mut self, n: usize) -> Result<()> {
        for _ in 0..n {
            self.now += 5 * MIN;
            self.read().await?;
        }
        Ok(())
    }

    fn move_to(&mut self, site: usize, servers: &[usize]) {
        for t in &mut self.table {
            t.retain(|(s, _)| !servers.contains(s));
        }
        for s in servers {
            self.table[site].push((*s, s + 1));
            self.table[1 - site].push((*s, 0));
        }
    }

    /// Every problem of servers that moved: headline, told, over.
    async fn told(&self) -> Result<Vec<(String, bool, bool)>> {
        Ok(sqlx::query_as(
            "SELECT p.output, p.announced, p.closed_at IS NOT NULL FROM problems p
             WHERE p.service LIKE 'Running at %' ORDER BY p.id",
        )
        .fetch_all(self.db.store.pool())
        .await?)
    }

    async fn where_is(&mut self, server: usize) -> Result<Value> {
        let url = format!("/api/v2/hosts/{}/whereabouts", self.servers[server]);
        self.c.ok("GET", &url, None).await
    }
}

#[tokio::test]
async fn three_move_and_come_back() -> Result<()> {
    let Some(mut n) = Net::new().await? else {
        return Ok(());
    };
    n.readings(3).await?;
    let at = n.where_is(0).await?;
    assert_eq!(at["now"]["site"]["name"], "HQ", "{at}");
    assert_eq!(at["now"]["port"]["name"], "0/2");
    assert_eq!((&at["away"], &at["before"]), (&json!(false), &json!([])));

    // Two go. One reading there says nothing yet.
    n.move_to(RECOVERY, &[0, 1]);
    n.readings(1).await?;
    assert_eq!(n.where_is(0).await?["away"], false);
    assert!(n.told().await?.is_empty());
    let gone = n.now;
    n.readings(1).await?;
    let at = n.where_is(0).await?;
    assert_eq!(at["away"], true, "{at}");
    assert_eq!(at["now"]["site"]["name"], "Recovery site");
    assert_eq!(at["now"]["switch"]["name"], "recovery-sw-01");
    assert_eq!(at["now"]["since"], gone);
    assert_eq!(at["before"][0]["site"]["name"], "HQ");
    let says = |n: usize| format!("{n} servers of HQ are running at Recovery site.");
    assert_eq!(n.told().await?, [(says(2), true, false)]);

    // The list has the mark and the filter.
    let page =
        n.c.ok("GET", "/api/v2/status/hosts?away=true&sort=name", None)
            .await?;
    let marked: Vec<_> = page["items"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|h| {
            (
                h["name"].clone(),
                h["runs_at"]["name"].clone(),
                h["site"]["name"].clone(),
            )
        })
        .collect();
    let row = |name: &str| (json!(name), json!("Recovery site"), json!("HQ"));
    assert_eq!(marked, [row("app-01"), row("db-01")]);
    let others = n.c.ok("GET", "/api/v2/status/hosts?away=false", None).await?;
    assert_eq!(others["items"].as_array().map(Vec::len), Some(3));

    // The third follows: the same problem, one line more.
    n.move_to(RECOVERY, &[2]);
    n.readings(3).await?;
    assert_eq!(n.told().await?, [(says(3), true, false)]);
    let id: i64 = sqlx::query_scalar("SELECT id FROM problems WHERE service LIKE 'Running at %'")
        .fetch_one(n.db.store.pool())
        .await?;
    let about =
        n.c.ok("GET", &format!("/api/v2/problems/{id}/moved"), None)
            .await?;
    assert_eq!(about["home"]["id"], n.hq);
    assert_eq!(about["site"]["id"], n.recovery);
    assert_eq!(about["hosts"].as_array().map(Vec::len), Some(3), "{about}");

    // The one that has the check comes back first: nothing ends.
    n.move_to(HQ, &[0]);
    n.readings(3).await?;
    assert_eq!(n.where_is(0).await?["away"], false);
    assert_eq!(n.told().await?, [(says(2), true, false)]);
    n.move_to(HQ, &[1, 2]);
    n.readings(3).await?;
    let told = n.told().await?;
    assert_eq!(told.len(), 1);
    assert!(told[0].2, "{told:?}");
    let events: Vec<(String, Value)> = sqlx::query_as(
        "SELECT kind, detail -> 'host' FROM problem_events WHERE problem_id = $1 AND kind LIKE 'moved%' ORDER BY id",
    )
    .bind(id)
    .fetch_all(n.db.store.pool())
    .await?;
    let mut said: Vec<_> = events
        .iter()
        .map(|(k, h)| format!("{k} {}", h.as_str().unwrap_or("")))
        .collect();
    said[2..].sort();
    assert_eq!(
        said,
        [
            "moved files-01",
            "moved_back app-01",
            "moved_back db-01",
            "moved_back files-01"
        ]
    );
    // The check went with the last one, the list of the problem stays.
    let checks: i64 = sqlx::query_scalar("SELECT count(*) FROM services WHERE kind = 'moved'")
        .fetch_one(n.db.store.pool())
        .await?;
    assert_eq!(checks, 0);
    let about =
        n.c.ok("GET", &format!("/api/v2/problems/{id}/moved"), None)
            .await?;
    assert!(about["hosts"][0]["until"].is_i64(), "{about}");
    Ok(())
}

#[tokio::test]
async fn nobody_hears_of_a_copy_or_a_glitch() -> Result<()> {
    let Some(mut n) = Net::new().await? else {
        return Ok(());
    };
    n.readings(3).await?;
    // A copy for a test: the port over there has it, and HQ too.
    n.table[RECOVERY].retain(|(s, _)| *s != 0);
    n.table[RECOVERY].push((0, 1));
    n.readings(6).await?;
    let at = n.where_is(0).await?;
    assert_eq!(
        (&at["away"], &at["cannot_tell"]["why"]),
        (&json!(false), &json!("both"))
    );
    // One reading has another one elsewhere.
    n.move_to(HQ, &[0]);
    n.move_to(RECOVERY, &[1]);
    n.readings(1).await?;
    n.move_to(HQ, &[1]);
    n.readings(3).await?;
    // It moved and is down: it runs nowhere.
    n.move_to(RECOVERY, &[2]);
    n.is(n.servers[2], HostState::Down).await?;
    n.readings(4).await?;
    assert_eq!(n.where_is(2).await?["away"], false);
    assert!(n.told().await?.is_empty());
    Ok(())
}

/// The servers share a busy port at HQ. The link at the recovery site has no
/// neighbor, as with a provider in between, and fewer stations than that port.
async fn quiet_link() -> Result<Option<Net>> {
    let Some(mut n) = Net::new().await? else {
        return Ok(None);
    };
    sqlx::query("DELETE FROM links")
        .execute(n.db.store.pool())
        .await?;
    n.table[HQ] = vec![(0, 1), (1, 1), (2, 1)];
    // 1 to 40 are other machines on that port, 50 to 59 PCs, 70 to 79 belong
    // to the recovery site.
    n.others[HQ] = (1..=40).map(|m| (m, 1)).chain((50..60).map(|m| (m, 2))).collect();
    n.others[HQ].extend((70..80).map(|m| (m, 0)));
    n.others[RECOVERY] = (70..80).map(|m| (m, 1 + usize::from(m % 2))).collect();
    n.others[RECOVERY].extend([(50, 0), (51, 0), (52, 0)]);
    Ok(Some(n))
}

#[tokio::test]
async fn a_link_that_nobody_told_of_is_no_place() -> Result<()> {
    let Some(mut n) = quiet_link().await? else {
        return Ok(());
    };
    n.readings(12).await?;
    let at = n.where_is(0).await?;
    assert_eq!(at["now"]["site"]["name"], "HQ", "{at}");
    assert_eq!(
        (&at["away"], &at["cannot_tell"], &at["before"]),
        (&json!(false), &Value::Null, &json!([]))
    );
    assert_eq!(n.told().await?, []);

    // What an earlier version made of it is taken back, and its problem ends.
    let pool = n.db.store.pool().clone();
    sqlx::query("UPDATE host_stays SET until = now() - INTERVAL '7 days'")
        .execute(&pool)
        .await?;
    sqlx::query(
        "INSERT INTO host_stays (host_id, site_id, switch_id, port_id, since, seen, away)
         SELECT unnest($1::BIGINT[]), $2, $3, $4, to_timestamp($5), to_timestamp($5), true",
    )
    .bind(&n.servers)
    .bind(n.recovery)
    .bind(n.sw[RECOVERY].0)
    .bind(n.sw[RECOVERY].1[0])
    .bind(n.now as f64)
    .execute(&pool)
    .await?;
    moved::round(&n.db.store, &mut n.judge, n.now).await?;
    assert_eq!(n.told().await?.len(), 1);
    n.readings(1).await?;
    let at = n.where_is(0).await?;
    assert_eq!(at["now"]["site"]["name"], "HQ", "{at}");
    assert_eq!((&at["away"], &at["before"]), (&json!(false), &json!([])));
    assert!(n.told().await?.iter().all(|t| t.2));

    // A real move is told: first two of them, then HQ goes silent and the
    // third follows.
    n.move_to(RECOVERY, &[0, 1]);
    for (_, port) in n.table[RECOVERY].iter_mut().filter(|(s, _)| *s < 2) {
        *port = 1;
    }
    n.readings(3).await?;
    assert_eq!(n.where_is(0).await?["away"], true);
    assert_eq!(n.where_is(2).await?["away"], false);
    n.silent[HQ] = true;
    n.move_to(RECOVERY, &[2]);
    n.others[RECOVERY].retain(|(_, port)| *port != 0);
    n.readings(5).await?;
    assert_eq!(n.where_is(2).await?["away"], true);
    let last = n.told().await?.pop();
    let says = "3 servers of HQ are running at Recovery site.".to_owned();
    assert_eq!(last, Some((says, true, false)));
    Ok(())
}

#[tokio::test]
async fn a_new_network_card_and_a_wrong_folder() -> Result<()> {
    let Some(mut n) = Net::new().await? else {
        return Ok(());
    };
    // One that never was at HQ.
    n.move_to(RECOVERY, &[2]);
    n.readings(3).await?;
    let at = n.where_is(2).await?;
    assert_eq!((&at["away"], &at["always_there"]), (&json!(false), &json!(false)));
    // The whole site is down; the router there gives the address to a new card.
    n.silent[HQ] = true;
    n.table[RECOVERY] = vec![(2, 3)];
    let new = "02:00:00:00:00:99";
    for _ in 0..4 {
        n.now += 5 * MIN;
        n.is(n.sw[HQ].0, HostState::Down).await?;
        n.is(n.servers[0], HostState::Up).await?;
        let mut conn = n.db.store.pool().acquire().await?;
        let (sw, ports) = &n.sw[RECOVERY];
        let table = [OnPort {
            vlan: 10,
            mac: new.to_owned(),
            interface_id: ports[1],
        }];
        stations::sync_macs(&mut conn, *sw, &table, &Whole::All, n.now).await?;
        let arp = [HasAddress {
            interface_id: None,
            address: "10.20.0.11".to_owned(),
            mac: new.to_owned(),
        }];
        stations::sync_arp(&mut conn, *sw, &arp, true, n.now).await?;
        drop(conn);
        whereabouts::round(&n.db.store, n.now).await?;
    }
    assert_eq!(n.where_is(0).await?["away"], true);
    assert_eq!(n.where_is(1).await?["away"], false);
    Ok(())
}

#[tokio::test]
async fn one_that_fails_while_it_is_away_is_told() -> Result<()> {
    let Some(mut n) = Net::new().await? else {
        return Ok(());
    };
    let pool = n.db.store.pool().clone();
    // All servers are reached through the switch at HQ.
    sqlx::query("INSERT INTO host_parents (host_id, parent_id) SELECT unnest($1::BIGINT[]), $2")
        .bind(&n.servers)
        .bind(n.sw[HQ].0)
        .execute(&pool)
        .await?;
    n.readings(3).await?;
    // HQ fails as a whole; two go on at the recovery site.
    n.silent[HQ] = true;
    n.table[RECOVERY] = vec![(0, 1), (1, 2)];
    let core = n.sw[HQ].0;
    n.is(core, HostState::Down).await?;
    n.is(n.servers[2], HostState::Down).await?;
    n.readings(4).await?;
    assert_eq!(n.where_is(0).await?["away"], true);
    let state = |id: i64| {
        sqlx::query_scalar::<_, String>("SELECT state FROM check_status WHERE host_id = $1 AND service = ''")
            .bind(id)
            .fetch_one(&pool)
    };
    assert_eq!(state(n.servers[2]).await?, "UNREACHABLE");
    // Now one of them fails there. HQ is still down, and it has nothing to do with it.
    n.now += MIN;
    n.is(n.sw[RECOVERY].0, HostState::Up).await?;
    n.is(n.servers[0], HostState::Down).await?;
    n.is(n.sw[RECOVERY].0, HostState::Up).await?;
    telling::settle(&mut *pool.acquire().await?, None, n.now).await?;
    assert_eq!(state(n.servers[0]).await?, "DOWN");
    let told: Vec<(bool, Option<i64>)> = sqlx::query_as(
        "SELECT announced, root_id FROM problems WHERE host_id = $1 AND service = '' AND closed_at IS NULL",
    )
    .bind(n.servers[0])
    .fetch_all(&pool)
    .await?;
    assert_eq!(told, [(true, None)]);
    // Neither does the one about the move.
    let moved: Vec<(bool, Option<i64>)> = sqlx::query_as(
        "SELECT announced, root_id FROM problems WHERE service LIKE 'Running at %' AND closed_at IS NULL",
    )
    .fetch_all(&pool)
    .await?;
    assert_eq!(moved, [(true, None)]);
    Ok(())
}

#[tokio::test]
async fn whom_it_tells_and_one_site_only() -> Result<()> {
    let Some(mut n) = Net::new().await? else {
        return Ok(());
    };
    let url = format!("/api/v2/hosts/{}/settings/site.tell_moved", n.servers[0]);
    n.c.ok("PUT", &url, Some(json!({"value": "none"}))).await?;
    // The settings are kept for a few seconds; the test does not wait.
    n.judge = Judge::default();
    n.readings(3).await?;
    n.move_to(RECOVERY, &[0]);
    n.readings(3).await?;
    // The mark shows, nobody is told.
    assert_eq!(n.where_is(0).await?["away"], true);
    assert!(n.told().await?.is_empty());
    n.c.ok("PUT", &url, Some(json!({"value": "all"}))).await?;
    n.judge = Judge::default();
    n.readings(1).await?;
    let one = "app-01 is running at Recovery site. It belongs to HQ.".to_owned();
    assert_eq!(n.told().await?, [(one, true, false)]);
    // Its check is nobody's to change.
    let check: i64 = sqlx::query_scalar("SELECT id FROM services WHERE kind = 'moved'")
        .fetch_one(n.db.store.pool())
        .await?;
    let gone =
        n.c.send("DELETE", &format!("/api/v2/services/{check}"), None)
            .await?;
    assert_eq!(gone.status, StatusCode::CONFLICT);
    // With one site there is nothing to say.
    sqlx::query("UPDATE folders SET is_site = false WHERE id = $1")
        .bind(n.recovery)
        .execute(n.db.store.pool())
        .await?;
    n.readings(2).await?;
    let at = n.where_is(0).await?;
    assert_eq!((&at["away"], &at["now"]), (&json!(false), &Value::Null));
    assert!(n.told().await?.iter().all(|t| t.2));
    connections::work_out(&n.db.store, n.now).await?;
    let _ = n.start;
    Ok(())
}
