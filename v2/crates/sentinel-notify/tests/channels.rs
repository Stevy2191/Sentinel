//! The channels against a local server that records what it gets.

use std::collections::BTreeMap;
use std::error::Error;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use sentinel_notify::{Channel, Kind, Link, Message, Outbound, Retry, SendError, Severity};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

type Res = Result<(), Box<dyn Error>>;

struct Names;

impl Resolve for Names {
    fn resolve(&self, name: Name) -> Resolving {
        Box::pin(async move {
            let found: Vec<_> = tokio::net::lookup_host((name.as_str(), 0)).await?.collect();
            let addrs: Addrs = Box::new(found.into_iter());
            Ok(addrs)
        })
    }
}

#[derive(Debug, Clone, Default)]
struct Seen {
    head: String,
    body: Vec<u8>,
}

impl Seen {
    fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap_or_default()
    }
}

type Log = Arc<Mutex<Vec<Seen>>>;

/// Answers every request with `reply` and records it.
async fn fake(reply: impl Into<Vec<u8>>) -> std::io::Result<(String, Log)> {
    let reply = Arc::new(reply.into());
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let base = format!("http://{}", listener.local_addr()?);
    let log = Log::default();
    let seen = log.clone();
    tokio::spawn(async move {
        while let Ok((mut s, _)) = listener.accept().await {
            let (reply, seen) = (reply.clone(), seen.clone());
            tokio::spawn(async move {
                let mut got = Vec::new();
                let mut buf = [0_u8; 4096];
                loop {
                    let n = s.read(&mut buf).await.unwrap_or(0);
                    got.extend_from_slice(&buf[..n]);
                    let Some(end) = got.windows(4).position(|w| w == b"\r\n\r\n") else {
                        if n == 0 { return } else { continue }
                    };
                    let head = String::from_utf8_lossy(&got[..end]).to_ascii_lowercase();
                    let want: usize = head
                        .lines()
                        .find_map(|l| l.strip_prefix("content-length: ")?.parse().ok())
                        .unwrap_or(0);
                    if got.len() >= end + 4 + want || n == 0 {
                        let head = String::from_utf8_lossy(&got[..end]).into_owned();
                        if let Ok(mut log) = seen.lock() {
                            log.push(Seen {
                                head,
                                body: got[end + 4..].to_vec(),
                            });
                        }
                        break;
                    }
                }
                let _ = s.write_all(&reply).await;
                let _ = s.shutdown().await;
            });
        }
    });
    Ok((base, log))
}

fn reply(status: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 {status}\r\ncontent-length: {}\r\n\r\n{body}",
        body.len()
    )
}

fn only(log: &Log) -> Result<Seen, Box<dyn Error>> {
    let log = log.lock().map_err(|e| e.to_string())?;
    match log.as_slice() {
        [one] => Ok(one.clone()),
        other => Err(format!("{} requests", other.len()).into()),
    }
}

fn message() -> Message {
    Message {
        kind: Kind::Problem,
        severity: Severity::High,
        subject: "High: core-sw-01 is <@all> down".to_owned(),
        text: "Since 14:02 (12 min)\n\n[click](https://evil.example.org)".to_owned(),
        links: vec![
            Link {
                label: "Open".to_owned(),
                url: "https://sentinel.example.org/problems/1".to_owned(),
            },
            Link {
                label: "Acknowledge".to_owned(),
                url: "https://sentinel.example.org/ack/x".to_owned(),
            },
        ],
        key: Some("sentinel-problem-7".to_owned()),
        values: BTreeMap::from([("HOST.NAME".to_owned(), "core-sw-01".to_owned())]),
    }
}

fn channel(kind: &str, settings: Value) -> Result<Channel, Box<dyn Error>> {
    Ok(Channel::read(kind, settings).ok_or("unknown kind")??)
}

async fn failure(reply: impl Into<Vec<u8>>, path: &str) -> Result<SendError, Box<dyn Error>> {
    let (base, _) = fake(reply).await?;
    let hook = channel("webhook", json!({ "url": format!("{base}{path}") }))?;
    match hook.send(&Outbound::new(Names)?, "", &message()).await {
        Ok(r) => Err(format!("sent: {r:?}").into()),
        Err(e) => Ok(e),
    }
}

#[tokio::test]
async fn teams_gets_a_card_with_plain_text() -> Res {
    let (base, log) = fake(reply("202 Accepted", "")).await?;
    let teams = channel(
        "teams",
        json!({ "url": format!("{base}/workflows/abc?sig=secret") }),
    )?;
    let got = teams.send(&Outbound::new(Names)?, "", &message()).await?;
    assert_eq!(got.status, 202);
    let seen = only(&log)?;
    assert!(
        seen.head.starts_with("POST /workflows/abc?sig=secret "),
        "{}",
        seen.head
    );
    let v = seen.json();
    assert_eq!(v["type"], "message");
    let a = &v["attachments"][0];
    assert_eq!(a["contentType"], "application/vnd.microsoft.card.adaptive");
    let card = &a["content"];
    let blocks = card["body"].as_array().ok_or("no body")?;
    assert_eq!(blocks.len(), 4);
    // Text runs are shown as they are; nothing may be a Markdown TextBlock.
    assert!(blocks.iter().all(|b| b["type"] == "RichTextBlock"));
    assert_eq!(blocks[0]["inlines"][0]["color"], "Attention");
    assert_eq!(
        blocks[3]["inlines"][0]["text"],
        "[click](https://evil.example.org)"
    );
    assert_eq!(card["actions"][1]["title"], "Acknowledge");
    assert_eq!(card["actions"][1]["url"], "https://sentinel.example.org/ack/x");
    Ok(())
}

#[tokio::test]
async fn webex_posts_to_a_person_or_a_space() -> Res {
    let (base, log) = fake(reply("200 OK", r#"{"id":"1"}"#)).await?;
    let webex = channel(
        "webex",
        json!({ "token": "bot-token-1", "api_url": format!("{base}/v1/") }),
    )?;
    let out = Outbound::new(Names)?;
    webex.send(&out, "alex@example.org", &message()).await?;
    let seen = only(&log)?;
    assert!(seen.head.starts_with("POST /v1/messages "), "{}", seen.head);
    assert!(seen.head.contains("Bearer bot-token-1"), "{}", seen.head);
    let v = seen.json();
    assert_eq!(v["toPersonEmail"], "alex@example.org");
    let md = v["markdown"].as_str().unwrap_or_default();
    assert!(
        md.starts_with("**High: core-sw-01 is &lt;@all&gt; down**  \n"),
        "{md}"
    );
    assert!(md.ends_with("[Open](https://sentinel.example.org/problems/1) · [Acknowledge](https://sentinel.example.org/ack/x)"), "{md}");
    assert!(md.contains(r"\[click\]"), "{md}");

    webex
        .send(&out, "Y2lzY29zcGFyazovL3VzL1JPT00vMTIz", &message())
        .await?;
    let log = log.lock().map_err(|e| e.to_string())?;
    assert_eq!(log[1].json()["roomId"], "Y2lzY29zcGFyazovL3VzL1JPT00vMTIz");
    Ok(())
}

#[tokio::test]
async fn ntfy_publishes_to_the_topic() -> Res {
    let (base, log) = fake(reply("200 OK", "{}")).await?;
    let ntfy = channel("ntfy", json!({ "url": base, "token": "tk_abcdef" }))?;
    let out = Outbound::new(Names)?;
    ntfy.send(&out, "it-alerts", &message()).await?;
    let seen = only(&log)?;
    assert!(seen.head.starts_with("POST / "), "{}", seen.head);
    assert!(seen.head.contains("Bearer tk_abcdef"));
    let v = seen.json();
    assert_eq!(v["topic"], "it-alerts");
    assert_eq!(v["priority"], 4);
    assert_eq!(v["click"], "https://sentinel.example.org/problems/1");
    assert_eq!(v["actions"][1]["label"], "Acknowledge");
    let bad = ntfy.send(&out, "../other topic", &message()).await;
    assert!(matches!(bad, Err(SendError { retry: Retry::No, .. })), "{bad:?}");
    assert!(channel("ntfy", json!({}))?.check().is_ok());
    assert!(
        channel("ntfy", json!({ "url": "https://ntfy.sh/mytopic" }))?
            .check()
            .is_err()
    );
    assert!(
        channel("ntfy", json!({ "url": "http://10.20.0.9", "token": "tk_abcdef" }))?
            .check()
            .is_err()
    );
    Ok(())
}

#[tokio::test]
async fn a_webhook_fills_its_template() -> Res {
    let (base, log) = fake(reply("204 No Content", "")).await?;
    let hook = channel(
        "webhook",
        json!({
            "url": format!("{base}/in"), "method": "PUT",
            "headers": [{ "name": "X-Api-Key", "value": "k-123456" }],
            "template": r#"{"title":"{ALERT.SUBJECT}","host":"{HOST.NAME}","to":"{ALERT.SENDTO}"}"#,
        }),
    )?;
    hook.send(&Outbound::new(Names)?, "ops", &message()).await?;
    let seen = only(&log)?;
    assert!(seen.head.starts_with("PUT /in "), "{}", seen.head);
    assert!(seen.head.to_ascii_lowercase().contains("x-api-key: k-123456"));
    assert_eq!(
        seen.json(),
        json!({ "title": "High: core-sw-01 is <@all> down", "host": "core-sw-01", "to": "ops" })
    );
    Ok(())
}

#[tokio::test]
async fn failures_say_whether_to_try_again() -> Res {
    let e = failure(reply("404 Not Found", r#"{"message":"No such space"}"#), "/").await?;
    assert_eq!((e.status, e.retry), (Some(404), Retry::No));
    assert_eq!(e.message, "The webhook answered 404: No such space");

    let e = failure(reply("503 Busy", "later"), "/").await?;
    assert_eq!(
        (e.retry, e.maybe_done, e.answer.as_str()),
        (Retry::Yes, false, "later")
    );

    let e = failure(
        "HTTP/1.1 429 Slow\r\nretry-after: 30\r\ncontent-length: 0\r\n\r\n",
        "/",
    )
    .await?;
    assert_eq!(e.retry, Retry::After(Duration::from_secs(30)));
    let e = failure(
        "HTTP/1.1 429 Slow\r\nretry-after: 999999\r\ncontent-length: 0\r\n\r\n",
        "/",
    )
    .await?;
    assert_eq!(e.retry, Retry::After(Duration::from_secs(3600)));

    // The request went out, but no answer came back.
    let e = failure("", "/").await?;
    assert_eq!((e.status, e.retry, e.maybe_done), (None, Retry::Yes, true));

    // Nobody listens.
    let free = TcpListener::bind("127.0.0.1:0").await?.local_addr()?;
    let hook = channel("webhook", json!({ "url": format!("http://{free}/token-abcdef") }))?;
    let Err(e) = hook.send(&Outbound::new(Names)?, "", &message()).await else {
        return Err("sent to nobody".into());
    };
    assert_eq!((e.retry, e.maybe_done), (Retry::Yes, false));
    assert!(!e.message.contains("token-abcdef"), "{e}");
    Ok(())
}

#[tokio::test]
async fn redirects_are_not_followed() -> Res {
    let (other, log) = fake(reply("200 OK", "")).await?;
    let e = failure(
        format!("HTTP/1.1 307 Moved\r\nlocation: {other}/x?token=abcdef\r\ncontent-length: 0\r\n\r\n"),
        "/",
    )
    .await?;
    assert_eq!((e.status, e.retry), (Some(307), Retry::No));
    assert!(e.message.contains("redirect to 127.0.0.1"), "{e}");
    assert!(!e.message.contains("abcdef"), "{e}");
    assert!(log.lock().map_err(|e| e.to_string())?.is_empty());
    Ok(())
}

#[tokio::test]
async fn answers_are_cut_and_hold_no_secrets() -> Res {
    let e = failure(
        reply("400 Bad", "no hook at /hooks/s3cr3t-token here"),
        "/hooks/s3cr3t-token",
    )
    .await?;
    assert_eq!(e.answer, "no hook at *** here");
    let e = failure(
        reply("400 Bad", r#"{"error":"bad sig 12345678"}"#),
        "/h?sig=12345678",
    )
    .await?;
    assert_eq!(e.message, "The webhook answered 400: bad sig ***");

    // An endless answer: reading stops, the message counts as sent.
    let mut endless = b"HTTP/1.1 200 OK\r\ncontent-length: 50000000\r\n\r\n".to_vec();
    endless.resize(3_000_000, b'x');
    let (base, _) = fake(endless).await?;
    let hook = channel("webhook", json!({ "url": base }))?;
    let got = hook.send(&Outbound::new(Names)?, "", &message()).await?;
    assert!(got.answer.len() <= 2000);
    Ok(())
}

/// Sends the message as each of these kinds of event.
async fn sent(
    kind: &str,
    settings: Value,
    to: &str,
    log: &Log,
    events: &[Kind],
) -> Result<Vec<Seen>, Box<dyn Error>> {
    let c = channel(kind, settings)?;
    let out = Outbound::new(Names)?;
    for e in events {
        let m = Message {
            kind: *e,
            ..message()
        };
        c.send(&out, to, &m).await?;
    }
    let mut log = log.lock().map_err(|e| e.to_string())?;
    Ok(std::mem::take(&mut *log))
}

fn form(seen: &Seen) -> BTreeMap<String, String> {
    let text = String::from_utf8_lossy(&seen.body);
    reqwest::Url::parse(&format!("http://x/?{text}"))
        .map(|u| u.query_pairs().into_owned().collect())
        .unwrap_or_default()
}

const LIFE: [Kind; 3] = [Kind::Problem, Kind::Acknowledged, Kind::Recovery];

#[tokio::test]
async fn slack_and_discord_show_text_as_it_is() -> Res {
    let (base, log) = fake(reply("200 OK", "ok")).await?;
    let mut m = message();
    m.subject = "High: <!channel> *down*".to_owned();
    let out = Outbound::new(Names)?;
    channel("slack", json!({ "url": format!("{base}/services/T0/B0/x") }))?
        .send(&out, "", &m)
        .await?;
    let v = only(&log)?.json();
    assert_eq!(v["text"], "High: &lt;!channel&gt; *down*");
    assert_eq!(v["mrkdwn"], false);
    let blocks = &v["attachments"][0]["blocks"];
    assert_eq!(blocks[0]["text"]["type"], "plain_text");
    assert_eq!(
        blocks[1]["elements"][0]["text"],
        "<https://sentinel.example.org/problems/1|Open>  |  <https://sentinel.example.org/ack/x|Acknowledge>"
    );
    log.lock().map_err(|e| e.to_string())?.clear();

    m.text = "@everyone <@123> [click](https://evil.example.org)\n# big".to_owned();
    channel(
        "discord",
        json!({ "url": format!("{base}/api/webhooks/1/x?thread_id=9") }),
    )?
    .send(&out, "", &m)
    .await?;
    let seen = only(&log)?;
    assert!(
        seen.head
            .starts_with("POST /api/webhooks/1/x?thread_id=9&wait=true "),
        "{}",
        seen.head
    );
    let v = seen.json();
    assert_eq!(v["allowed_mentions"], json!({ "parse": [] }));
    let e = &v["embeds"][0];
    assert_eq!(e["title"], r"High: \<!channel\> \*down\*");
    assert_eq!(
        e["description"],
        "@everyone \\<@123\\> \\[click\\](https://evil.example.org)\n\\# big\n\n\
         [Open](https://sentinel.example.org/problems/1) · [Acknowledge](https://sentinel.example.org/ack/x)"
    );
    m.text = "<*>".repeat(3000);
    let v = {
        log.lock().map_err(|e| e.to_string())?.clear();
        channel("discord", json!({ "url": base }))?
            .send(&out, "", &m)
            .await?;
        only(&log)?.json()
    };
    let long = v["embeds"][0]["description"].as_str().unwrap_or_default();
    assert!(long.len() <= 4096 && long.ends_with("ack/x)"), "{}", long.len());
    Ok(())
}

#[tokio::test]
async fn alarm_services_follow_the_problem() -> Res {
    let (base, log) = fake(reply("202 Accepted", "{}")).await?;
    let s = json!({ "secret": "team-secret", "api_url": base });
    let got = sent("signl4", s, "", &log, &LIFE).await?;
    assert!(got[0].head.starts_with("POST /webhook/team-secret "));
    let states: Vec<Value> = got.iter().map(|s| s.json()["X-S4-Status"].clone()).collect();
    assert_eq!(states, ["New", "Acknowledged", "Resolved"]);
    assert!(
        got.iter()
            .all(|s| s.json()["X-S4-ExternalID"] == "sentinel-problem-7")
    );
    assert!(
        channel(
            "signl4",
            json!({ "secret": "https://connect.signl4.com/webhook/x" })
        )?
        .check()
        .is_err()
    );

    let key = "0123456789abcdef0123456789abcdef";
    let got = sent(
        "pagerduty",
        json!({ "key": key, "api_url": base }),
        "",
        &log,
        &LIFE,
    )
    .await?;
    assert!(got[0].head.starts_with("POST /v2/enqueue "));
    let v = got[0].json();
    assert_eq!(
        (&v["routing_key"], &v["event_action"]),
        (&json!(key), &json!("trigger"))
    );
    assert_eq!(v["payload"]["severity"], "error");
    assert_eq!(v["payload"]["source"], "core-sw-01");
    assert_eq!(v["links"][0]["href"], "https://sentinel.example.org/problems/1");
    assert_eq!(got[1].json()["event_action"], "acknowledge");
    assert_eq!(got[2].json()["event_action"], "resolve");
    assert_eq!(got[2].json()["dedup_key"], "sentinel-problem-7");
    Ok(())
}

#[tokio::test]
async fn text_messages_go_through_each_provider() -> Res {
    let (base, log) = fake(reply("201 Created", r#"{"sid":"SM123","body":"long"}"#)).await?;
    let one = [Kind::Problem];
    let to = "(555) 123-4567";
    let mut s = json!({ "account": "AC0123456789", "secret": "s3cret-token", "from": "555 765 4321", "api_url": base });
    let got = sent("twilio", s.clone(), to, &log, &one).await?;
    assert!(
        got[0]
            .head
            .starts_with("POST /2010-04-01/Accounts/AC0123456789/Messages.json ")
    );
    // "AC0123456789:s3cret-token"
    assert!(
        got[0].head.contains("Basic QUMwMTIzNDU2Nzg5OnMzY3JldC10b2tlbg=="),
        "{}",
        got[0].head
    );
    let f = form(&got[0]);
    assert_eq!(
        (f["To"].as_str(), f["From"].as_str()),
        ("+15551234567", "+15557654321")
    );
    assert!(f["Body"].len() <= 160 && f["Body"].starts_with("High: core-sw-01 is <@all> down"));
    assert!(f["Body"].ends_with("https://sentinel.example.org/problems/1"));
    s["from"] = json!("MG0123456789");
    s["api_key"] = json!("SK0123456789");
    let got = sent("twilio", s.clone(), to, &log, &one).await?;
    assert_eq!(form(&got[0])["MessagingServiceSid"], "MG0123456789");
    let r = channel("twilio", s)?
        .send(&Outbound::new(Names)?, to, &message())
        .await?;
    assert_eq!(r.answer, "Message SM123");
    log.lock().map_err(|e| e.to_string())?.clear();

    let s = json!({ "token": "KEY0123", "from": "+15557654321", "api_url": base });
    let got = sent("telnyx", s, to, &log, &one).await?;
    assert!(got[0].head.starts_with("POST /v2/messages ") && got[0].head.contains("Bearer KEY0123"));
    assert_eq!(got[0].json()["to"], "+15551234567");

    let s = json!({ "account": "MAXXXXXXXXXX", "secret": "token", "from": "+15557654321", "api_url": base });
    let got = sent("plivo", s.clone(), to, &log, &one).await?;
    assert!(got[0].head.starts_with("POST /v1/Account/MAXXXXXXXXXX/Message/ "));
    assert_eq!(got[0].json()["dst"], "+15551234567");
    let bad = channel("plivo", s)?
        .send(&Outbound::new(Names)?, "nobody", &message())
        .await;
    assert!(matches!(bad, Err(SendError { retry: Retry::No, .. })), "{bad:?}");
    Ok(())
}

#[tokio::test]
async fn pushover_sounds_until_someone_takes_it() -> Res {
    let (base, log) = fake(reply("200 OK", r#"{"status":1}"#)).await?;
    let (token, user) = ("a".repeat(30), "u".repeat(30));
    let c = channel(
        "pushover",
        json!({ "token": token, "emergency": true, "api_url": base }),
    )?;
    let out = Outbound::new(Names)?;
    let disaster = Message {
        severity: Severity::Disaster,
        ..message()
    };
    c.send(&out, &user, &message()).await?;
    c.send(&out, &user, &disaster).await?;
    c.send(
        &out,
        &user,
        &Message {
            kind: Kind::Acknowledged,
            ..disaster
        },
    )
    .await?;
    let got = std::mem::take(&mut *log.lock().map_err(|e| e.to_string())?);
    assert_eq!(got.len(), 4);
    assert_eq!(form(&got[0])["priority"], "1");
    let links = message().links;
    assert_eq!(form(&got[0])["url"], links[0].url);
    assert!(
        links
            .iter()
            .skip(1)
            .all(|l| form(&got[0])["message"].contains(&l.url))
    );
    let f = form(&got[1]);
    assert_eq!(
        (f["priority"].as_str(), f["retry"].as_str(), f["tags"].as_str()),
        ("2", "60", "sentinel-problem-7")
    );
    assert_eq!(form(&got[2])["priority"], "0");
    assert!(
        got[3]
            .head
            .starts_with("POST /1/receipts/cancel_by_tag/sentinel-problem-7.json "),
        "{}",
        got[3].head
    );
    assert!(c.check_address("alex").is_err());
    Ok(())
}

#[tokio::test]
async fn gotify_and_apprise_get_text_with_links() -> Res {
    let (base, log) = fake(reply("200 OK", "{}")).await?;
    let one = [Kind::Problem];
    let got = sent(
        "gotify",
        json!({ "url": base, "token": "A1b2C3" }),
        "",
        &log,
        &one,
    )
    .await?;
    assert!(got[0].head.starts_with("POST /message ") && got[0].head.contains("x-gotify-key: A1b2C3"));
    let v = got[0].json();
    assert_eq!(v["priority"], 8);
    assert_eq!(
        v["extras"]["client::notification"]["click"]["url"],
        "https://sentinel.example.org/problems/1"
    );
    let s =
        json!({ "url": base, "key": "it-team", "tag": "all", "user": "sentinel", "password": "pw-123456" });
    let got = sent("apprise", s, "", &log, &one).await?;
    assert!(got[0].head.starts_with("POST /notify/it-team ") && got[0].head.contains("Basic "));
    let v = got[0].json();
    assert_eq!(
        (&v["type"], &v["tag"], &v["format"]),
        (&json!("failure"), &json!("all"), &json!("text"))
    );
    assert!(
        v["body"]
            .as_str()
            .is_some_and(|b| b.ends_with("Acknowledge: https://sentinel.example.org/ack/x"))
    );

    // Tokens stay off the wire without encryption, also in the own network.
    for (kind, s) in [
        ("gotify", json!({ "url": "http://10.20.0.9", "token": "A1b2C3" })),
        (
            "apprise",
            json!({ "url": "http://10.20.0.9:8000", "key": "it-team" }),
        ),
    ] {
        assert!(channel(kind, s)?.check().is_err(), "{kind}");
    }
    let (base, _) = fake(reply("424 Failed", "{}")).await?;
    let c = channel("apprise", json!({ "url": base, "key": "it-team" }))?;
    let Err(e) = c.send(&Outbound::new(Names)?, "", &message()).await else {
        return Err("sent".into());
    };
    assert_eq!((e.retry, e.maybe_done), (Retry::No, true));
    Ok(())
}
