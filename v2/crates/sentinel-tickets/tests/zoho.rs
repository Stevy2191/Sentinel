//! The Zoho Desk client against a local server that plays both the sign-in
//! server and the API.

use std::error::Error;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use sentinel_notify::{Outbound, Severity};
use sentinel_tickets::zoho::{self, Change, NewState, Servers, ZohoDesk};
use sentinel_tickets::{Field, NewTicket, Retry, Route, SendError, State};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

type Fallible<T = ()> = Result<T, Box<dyn Error>>;

struct Names;

impl Resolve for Names {
    fn resolve(&self, _: Name) -> Resolving {
        Box::pin(async {
            let none: Addrs = Box::new(std::iter::empty());
            Ok(none)
        })
    }
}

#[derive(Debug, Clone)]
struct Seen {
    /// `POST /api/v1/tickets`
    line: String,
    head: String,
    body: String,
}

impl Seen {
    fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap_or_default()
    }
}

/// Status and body for a request; an empty status hangs up.
type Reply = (&'static str, String);

struct Fake {
    base: String,
    log: Arc<Mutex<Vec<Seen>>>,
}

impl Fake {
    async fn start(answer: impl Fn(&Seen, usize) -> Reply + Send + Sync + 'static) -> Fallible<Self> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let base = format!("http://{}", listener.local_addr()?);
        let log: Arc<Mutex<Vec<Seen>>> = Arc::default();
        let (seen, answer) = (log.clone(), Arc::new(answer));
        tokio::spawn(async move {
            while let Ok((mut s, _)) = listener.accept().await {
                let (seen, answer) = (seen.clone(), answer.clone());
                tokio::spawn(async move {
                    let mut got = Vec::new();
                    let mut buf = [0_u8; 4096];
                    let req = loop {
                        let n = s.read(&mut buf).await.unwrap_or(0);
                        if n == 0 {
                            return;
                        }
                        got.extend_from_slice(&buf[..n]);
                        let text = String::from_utf8_lossy(&got).into_owned();
                        let Some((head, body)) = text.split_once("\r\n\r\n") else {
                            continue;
                        };
                        let want: usize = head
                            .to_ascii_lowercase()
                            .lines()
                            .find_map(|l| l.strip_prefix("content-length: ")?.parse().ok())
                            .unwrap_or(0);
                        if body.len() >= want {
                            let line = head.lines().next().unwrap_or_default();
                            break Seen {
                                line: line.trim_end_matches(" HTTP/1.1").to_owned(),
                                head: head.to_owned(),
                                body: body.to_owned(),
                            };
                        }
                    };
                    // How often this same request came before.
                    let before = seen
                        .lock()
                        .map(|mut l| {
                            let n = l.iter().filter(|x| x.line == req.line).count();
                            l.push(req.clone());
                            n
                        })
                        .unwrap_or_default();
                    let (status, body) = answer(&req, before);
                    if !status.is_empty() {
                        let head = format!(
                            "HTTP/1.1 {status}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                            body.len()
                        );
                        let _ = s.write_all(head.as_bytes()).await;
                        let _ = s.write_all(body.as_bytes()).await;
                    }
                    let _ = s.shutdown().await;
                });
            }
        });
        Ok(Self { base, log })
    }

    fn servers(&self) -> Servers {
        Servers {
            accounts: self.base.clone(),
            desk: self.base.clone(),
        }
    }

    fn desk(&self) -> Fallible<ZohoDesk> {
        let settings: zoho::Settings = serde_json::from_value(json!({
            "client": { "id": "1000.ABC", "secret": "client-secret" },
            "refresh_token": "refresh-token",
            "organization": "700",
            "contact_email": "sentinel@example.org",
        }))?;
        settings.check()?;
        Ok(ZohoDesk::with_servers(
            Outbound::new(Names)?,
            settings,
            self.servers(),
        ))
    }

    fn seen(&self) -> Fallible<Vec<Seen>> {
        Ok(self.log.lock().map_err(|e| e.to_string())?.clone())
    }

    fn lines(&self) -> Fallible<Vec<String>> {
        Ok(self.seen()?.into_iter().map(|s| s.line).collect())
    }
}

const TOKEN: &str = "POST /oauth/v2/token";

fn token(n: usize) -> Reply {
    let body = json!({ "access_token": format!("access-{n}-token"), "expires_in": 3600 });
    ("200 OK", body.to_string())
}

fn ticket(status: &str) -> Reply {
    let body = json!({
        "id": "9001", "ticketNumber": "101", "subject": "[Sentinel test] core-sw-01 is down",
        "status": status, "statusType": status, "assigneeId": "55",
        "webUrl": "https://desk.example.org/tickets/9001",
    });
    ("200 OK", body.to_string())
}

fn new_ticket() -> NewTicket {
    NewTicket {
        subject: "[Sentinel test] core-sw-01 is down".to_owned(),
        text: "Since 14:05\nName: <b>uplink</b>".to_owned(),
        link: Some("https://sentinel.example.org/problems/1".to_owned()),
        severity: Severity::High,
        route: Route {
            department: "11".to_owned(),
            assignee: Some("55".to_owned()),
            fields: [("category", "Network"), ("cf_type", "Incident")]
                .map(|(id, value)| Field {
                    id: id.to_owned(),
                    value: value.to_owned(),
                })
                .to_vec(),
        },
    }
}

fn error<T: std::fmt::Debug>(r: Result<T, SendError>) -> Fallible<SendError> {
    match r {
        Ok(v) => Err(format!("worked: {v:?}").into()),
        Err(e) => Ok(e),
    }
}

#[tokio::test]
async fn a_ticket_from_open_to_closed() -> Fallible {
    let fake = Fake::start(|r, n| match r.line.as_str() {
        TOKEN => token(n),
        l if l.starts_with("PATCH") && r.body.contains("Closed") => ticket("Closed"),
        _ => ticket("Open"),
    })
    .await?;
    let desk = fake.desk()?;
    let t = desk.open(&new_ticket()).await?;
    assert_eq!(
        (t.id.as_str(), t.number.as_str(), t.state),
        ("9001", "101", State::Open)
    );
    assert_eq!(t.url.as_deref(), Some("https://desk.example.org/tickets/9001"));
    let link = "https://sentinel.example.org/problems/1";
    desk.comment("9001", "\"Fixed\" by Alex <b>\nand Dana", Some(link))
        .await?;
    let closed = Change {
        resolution: Some("Back up after 12 min.\n\nNew <power> \"supply\" & cable".to_owned()),
        state: Some(NewState::Closed),
        ..Change::default()
    };
    assert_eq!(desk.change("9001", &closed).await?.state, State::Closed);
    let again = Change {
        state: Some(NewState::Open),
        ..Change::default()
    };
    assert_eq!(desk.change("9001", &again).await?.state, State::Open);

    // One access token for all of it.
    assert_eq!(
        fake.lines()?,
        [
            TOKEN,
            "POST /api/v1/tickets",
            "POST /api/v1/tickets/9001/comments",
            "PATCH /api/v1/tickets/9001?disableClosureNotification=true",
            "PATCH /api/v1/tickets/9001",
        ]
    );
    let seen = fake.seen()?;
    assert_eq!(
        seen[0].body,
        "grant_type=refresh_token&client_id=1000.ABC&client_secret=client-secret&refresh_token=refresh-token"
    );
    let head = seen[1].head.to_ascii_lowercase();
    assert!(
        head.contains("authorization: zoho-oauthtoken access-0-token"),
        "{head}"
    );
    assert!(head.contains("orgid: 700"), "{head}");
    assert_eq!(
        seen[1].json(),
        json!({
            "subject": "[Sentinel test] core-sw-01 is down",
            "description": "Since 14:05<br>Name: &lt;b&gt;uplink&lt;/b&gt;<br><br><a href=\"https://sentinel.example.org/problems/1\">https://sentinel.example.org/problems/1</a>",
            "departmentId": "11", "assigneeId": "55", "category": "Network",
            "cf": { "cf_type": "Incident" }, "priority": "High", "status": "Open",
            "contact": { "lastName": "Sentinel", "email": "sentinel@example.org" },
        })
    );
    assert_eq!(seen[2].json()["contentType"], "html");
    assert_eq!(
        seen[2].json()["content"],
        format!("\"Fixed\" by Alex &lt;b&gt;<br>and Dana<br><br><a href=\"{link}\">{link}</a>")
    );
    assert_eq!(seen[2].json()["isPublic"], false);
    assert_eq!(
        seen[3].json(),
        json!({ "status": "Closed", "resolution": "Back up after 12 min.\n\nNew <power> \"supply\" & cable" }),
        "text with line breaks, not HTML"
    );
    Ok(())
}

#[tokio::test]
async fn an_expired_token_is_replaced_once() -> Fallible {
    let refused = || {
        (
            "401 No",
            r#"{"errorCode":"INVALID_OAUTH","message":"bad access-0-token"}"#.to_owned(),
        )
    };
    let fake = Fake::start(move |r, n| match r.line.as_str() {
        TOKEN => token(n),
        _ if n == 0 => refused(),
        _ => ticket("Open"),
    })
    .await?;
    fake.desk()?.get("9001").await?;
    let seen = fake.seen()?;
    assert_eq!(
        fake.lines()?,
        [
            TOKEN,
            "GET /api/v1/tickets/9001?include=assignee",
            TOKEN,
            "GET /api/v1/tickets/9001?include=assignee"
        ]
    );
    assert!(seen[3].head.contains("access-1-token"));

    let fake = Fake::start(move |r, n| if r.line == TOKEN { token(n) } else { refused() }).await?;
    let e = error(fake.desk()?.get("9001").await)?;
    assert_eq!((e.status, e.retry), (Some(401), Retry::No));
    assert_eq!(fake.seen()?.len(), 4);
    Ok(())
}

#[tokio::test]
async fn many_requests_share_one_token() -> Fallible {
    let fake = Fake::start(|r, n| if r.line == TOKEN { token(n) } else { ticket("Open") }).await?;
    let desk = fake.desk()?;
    let (a, b, c) = tokio::join!(desk.get("1"), desk.get("2"), desk.get("3"));
    a.and(b).and(c)?;
    assert_eq!(fake.lines()?.iter().filter(|l| *l == TOKEN).count(), 1);
    Ok(())
}

#[tokio::test]
async fn sign_in_refusals_say_what_to_do() -> Fallible {
    let refuse = |status: &'static str, error: &'static str| async move {
        let fake = Fake::start(move |_, _| (status, json!({ "error": error }).to_string())).await?;
        self::error(fake.desk()?.get("1").await)
    };
    let e = refuse("200 OK", "invalid_code").await?;
    assert_eq!(e.retry, Retry::No);
    assert!(e.message.contains("Connect Zoho Desk again"), "{e}");
    let e = refuse("400 Bad", "Access Denied").await?;
    assert_eq!(e.retry, Retry::After(Duration::from_secs(600)));
    let e = refuse("200 OK", "invalid_client").await?;
    assert!(e.message.contains("data center"), "{e}");
    Ok(())
}

#[tokio::test]
async fn the_code_becomes_a_refresh_token() -> Fallible {
    let fake = Fake::start(|_, _| {
        let body = json!({ "access_token": "a", "refresh_token": "lasting", "expires_in": 3600 });
        ("200 OK", body.to_string())
    })
    .await?;
    let client = serde_json::from_value(json!({ "id": "1000.ABC", "secret": "client-secret" }))?;
    let out = Outbound::new(Names)?;
    let got = zoho::connect(&out, &fake.servers(), &client, &"1000.code".to_owned().into()).await?;
    assert_eq!(secrecy::ExposeSecret::expose_secret(&got), "lasting");
    let body = &fake.seen()?[0].body;
    assert!(body.starts_with("grant_type=authorization_code&"), "{body}");
    assert!(body.ends_with("&code=1000.code"), "{body}");
    Ok(())
}

#[tokio::test]
async fn an_unanswered_open_can_be_looked_up() -> Fallible {
    let fake = Fake::start(|r, n| match r.line.as_str() {
        TOKEN => token(n),
        "POST /api/v1/tickets" => ("", String::new()),
        _ => {
            let row = |id: &str, subject: &str| json!({ "id": id, "ticketNumber": id, "subject": subject, "status": "Open" });
            let body = json!({ "data": [
                row("2", "[Sentinel test] core-sw-01 is down"),
                row("1", "Something else"),
            ] });
            ("200 OK", body.to_string())
        }
    })
    .await?;
    let desk = fake.desk()?;
    let new = new_ticket();
    let e = error(desk.open(&new).await)?;
    assert_eq!((e.maybe_done, e.retry), (true, Retry::Yes));
    let range = ("2027-03-02T14:05:00.000Z", "2027-03-02T14:10:00.000Z");
    let found = desk.opened_since("11", &new.subject, range).await?;
    assert_eq!(found.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["2"]);
    let line = fake.lines()?.pop().unwrap_or_default();
    assert_eq!(
        line,
        "GET /api/v1/tickets/search?departmentId=11&createdTimeRange=2027-03-02T14%3A05%3A00.000Z%2C2027-03-02T14%3A10%3A00.000Z&sortBy=-createdTime&limit=100"
    );
    Ok(())
}

#[tokio::test]
async fn nothing_found_is_not_an_error() -> Fallible {
    let fake = Fake::start(|r, n| {
        if r.line == TOKEN {
            token(n)
        } else {
            ("204 No Content", String::new())
        }
    })
    .await?;
    let desk = fake.desk()?;
    assert!(desk.opened_since("11", "x", ("a", "b")).await?.is_empty());
    assert!(desk.departments().await?.is_empty());
    Ok(())
}

#[tokio::test]
async fn lists_for_the_settings_page() -> Fallible {
    let fake = Fake::start(|r, n| {
        let body = match r.line.as_str() {
            TOKEN => return token(n),
            "GET /api/v1/organizations" => json!({ "data": [{ "id": 700, "companyName": "Example" }] }),
            l if l.starts_with("GET /api/v1/departments?isEnabled=true&from=0&") => {
                let all: Vec<Value> = (1..=200)
                    .map(|i| json!({ "id": i.to_string(), "name": format!("D{i}") }))
                    .collect();
                json!({ "data": all })
            }
            l if l.starts_with("GET /api/v1/departments?isEnabled=true&from=200&") => {
                json!({ "data": [{ "id": "201", "name": "Last" }] })
            }
            _ => json!({ "data": [{ "id": "55", "firstName": "Alex", "lastName": "Morgan" }] }),
        };
        ("200 OK", body.to_string())
    })
    .await?;
    let desk = fake.desk()?;
    assert_eq!(desk.organizations().await?[0].id, "700");
    let all = desk.departments().await?;
    assert_eq!((all.len(), all[200].name.as_str()), (201, "Last"));
    assert_eq!(desk.agents("11").await?[0].name, "Alex Morgan");
    Ok(())
}

#[tokio::test]
async fn refusals_are_explained_and_ids_checked() -> Fallible {
    let fake = Fake::start(|r, n| match r.line.as_str() {
        TOKEN => token(n),
        "POST /api/v1/tickets" => (
            "422 No",
            r#"{"errorCode":"INVALID_DATA","message":"The data is invalid","errors":[{"fieldName":"/departmentId","errorType":"invalid"}]}"#.to_owned(),
        ),
        "GET /api/v1/tickets/1?include=assignee" => ("403 No", r#"{"errorCode":"SCOPE_MISMATCH","message":"x"}"#.to_owned()),
        _ => ("429 Slow", r#"{"errorCode":"THRESHOLD_EXCEEDED","message":"Too many"}"#.to_owned()),
    })
    .await?;
    let desk = fake.desk()?;
    let e = error(desk.open(&new_ticket()).await)?;
    assert_eq!(
        (e.message.as_str(), e.retry),
        ("Zoho Desk did not accept: departmentId.", Retry::No)
    );
    let e = error(desk.get("1").await)?;
    assert!(e.message.contains("Desk.tickets.ALL"), "{e}");
    assert_eq!(error(desk.get("2").await)?.retry, Retry::Yes);
    let before = fake.seen()?.len();
    let e = error(desk.get("1/../../agents").await)?;
    assert_eq!(e.retry, Retry::No);
    assert_eq!(fake.seen()?.len(), before);
    Ok(())
}

#[tokio::test]
async fn comments_come_oldest_first_as_plain_text() -> Fallible {
    let fake = Fake::start(|r, n| match r.line.as_str() {
        TOKEN => token(n),
        "GET /api/v1/tickets/9001/comments?sortBy=-commentedTime&include=plainText&limit=100" => (
            "200 OK",
            json!({ "data": [
                { "id": "2", "content": "<div>New <b>power</b> supply</div>", "contentType": "html",
                  "commenter": { "firstName": "Dana", "lastName": "Lee" } },
                { "id": "1", "content": "On my way", "contentType": "plainText",
                  "commenter": { "firstName": "Alex", "lastName": "Morgan" } },
            ] })
            .to_string(),
        ),
        _ => ("404 No", String::new()),
    })
    .await?;
    let all = fake.desk()?.comments("9001").await?;
    let texts: Vec<_> = all.iter().map(|c| (c.author.as_str(), c.text.as_str())).collect();
    assert_eq!(
        texts,
        [("Alex Morgan", "On my way"), ("Dana Lee", "New power supply")]
    );
    Ok(())
}

/// A ticket with custom fields: by id, and by the name people see.
fn filed(layout: &str, [area, kind, note]: [Option<&str>; 3]) -> Value {
    json!({
        "id": "1", "layoutId": layout, "category": null,
        // Longer together than the 64 KiB read from most systems.
        "description": "x".repeat(2000),
        "cf": { "cf_area_1": area, "cf_kind": kind, "cf_note": note, "cf_when": "2027-03-02", "cf_unused": null },
        "customFields": { "Main Area": area, "Kind": kind, "Note": note, "When": "2027-03-02", "Unused": null },
    })
}

#[tokio::test]
async fn fields_and_values_come_from_recent_tickets() -> Fallible {
    let fake = Fake::start(|r, n| {
        let rows: Vec<Value> = match r.line.as_str() {
            TOKEN => return token(n),
            l if l.contains("&from=0&") => (0..100)
                .map(|i| match i {
                    0 => filed("8", [Some("Other layout"), Some("Other layout"), None]),
                    1 => filed("7", [Some("Hardware"), None, Some("once")]),
                    2..50 => filed("7", [Some("Network"), Some("Wired"), None]),
                    _ => filed("7", [None, None, None]),
                })
                .collect(),
            // Asked for by name, so without the names people see.
            _ => vec![json!({ "id": "2", "layoutId": "7", "cf": { "cf_area_1": "Hardware", "cf_kind": "Printer" } })],
        };
        ("200 OK", json!({ "data": rows }).to_string())
    })
    .await?;
    let found = fake.desk()?.used_fields("11").await?;
    let names: Vec<(&str, &str)> = found
        .fields
        .iter()
        .map(|f| (f.id.as_str(), f.name.as_str()))
        .collect();
    assert_eq!(
        names,
        [
            ("cf_area_1", "Main Area"),
            ("cf_kind", "Kind"),
            ("category", "Category")
        ],
        "no notes, dates or empty ones"
    );
    assert_eq!(
        found.used,
        [
            ["Network", "Wired", ""],
            ["Hardware", "", ""],
            ["Hardware", "Printer", ""]
        ]
    );
    let lines = fake.lines()?;
    assert_eq!(lines.len(), 3, "a short page is the last: {lines:?}");
    assert!(
        lines[2].contains("&from=100&") && lines[2].contains("cf_area_1"),
        "{lines:?}"
    );
    Ok(())
}

#[tokio::test]
async fn an_answer_that_is_cut_off_is_not_an_empty_one() -> Fallible {
    let fake = Fake::start(|r, n| match r.line.as_str() {
        TOKEN => token(n),
        _ => ("200 OK", "{\"data\": [{\"id\": \"1".to_owned()),
    })
    .await?;
    let e = error(fake.desk()?.departments().await)?;
    assert!(e.message.contains("unexpected answer"), "{e:?}");
    Ok(())
}

#[tokio::test]
async fn only_fields_for_sorting_are_filled_in() -> Fallible {
    let fake = Fake::start(|_, n| token(n)).await?;
    let mut new = new_ticket();
    new.route.fields[0].id = "status".to_owned();
    let e = error(fake.desk()?.open(&new).await)?;
    assert!(e.message.contains("not a field"), "{e:?}");
    assert_eq!(fake.lines()?.len(), 0);
    Ok(())
}
