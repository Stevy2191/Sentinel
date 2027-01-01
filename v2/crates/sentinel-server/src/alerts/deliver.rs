//! Sends what is in the outbox (phase 2, D1): each message is claimed for a
//! while, tried, and tried again up to three times with longer and longer
//! waits. A server that stops in the middle sends it again after the claim
//! runs out: rather a message twice than never.

use std::time::Instant;

use futures_util::StreamExt;
use futures_util::stream;
use sentinel_notify::{Kind, Message, Outbound, Retry, Severity, sms};
use sentinel_store::alerts::{self as store, Channel, Outgoing, Pace};
use sentinel_store::{Store, StoreError};
use serde_json::json;

use super::channels::{self, Ready};
use super::digest;
use super::email::{self, Link, Parts};
use super::{ack, number_setting};
use crate::mail::{Email, MailError, Mailer};
use crate::settings::Settings;

/// Waits before the second, third and fourth try, in seconds.
pub const RETRY_AFTER: [i32; 3] = [30, 120, 600];
/// Addresses taken at a time, and sent to at the same time.
const BATCH: i64 = 20;
const AT_ONCE: usize = 5;
/// How long a claim lasts: longer than a batch can take
/// (`BATCH / AT_ONCE * SEND_TIMEOUT`).
const LEASE: i32 = 180;

/// The storm guard's window, and how often an address hears of news in one
/// (seconds).
const STORM_WINDOW: i32 = 600;
const STORM_EVERY: i32 = 300;

/// How messages to one address wait for each other.
async fn pace(settings: &Settings) -> Pace {
    let every = number_setting(settings, "alerts.digest_seconds")
        .await
        .unwrap_or(10);
    let storm_after = number_setting(settings, "alerts.storm_messages")
        .await
        .unwrap_or(20);
    Pace {
        every: i32::try_from(every).unwrap_or(10),
        storm_after,
        window: STORM_WINDOW,
        storm_every: STORM_EVERY,
    }
}

/// Sends every message that is due; returns how many it sent or tried to.
pub async fn send_due(
    store_: &Store,
    settings: &Settings,
    mailer: &Mailer,
    outbound: &Outbound,
) -> Result<usize, StoreError> {
    let pace = pace(settings).await;
    let mut tries = 0;
    loop {
        let mut tx = store_.pool().begin().await?;
        let taken = store::claim(&mut tx, BATCH, LEASE, pace).await?;
        let known = if taken.is_empty() {
            Vec::new()
        } else {
            store::channels(&mut tx).await?
        };
        tx.commit().await?;
        if taken.is_empty() {
            return Ok(tries);
        }
        let mut batches: Vec<(i64, Vec<Outgoing>)> = Vec::new();
        for (batch, m) in taken {
            match batches.last_mut().filter(|(id, _)| *id == batch) {
                Some((_, b)) => b.push(m),
                None => batches.push((batch, vec![m])),
            }
        }
        tries += batches.len();
        let server = super::server_name(settings).await;
        let by = By {
            store: store_,
            settings,
            mailer,
            outbound,
            channels: &known,
            server: &server,
        };
        let done: Vec<Result<(), StoreError>> = stream::iter(batches)
            .map(|(id, b)| one(&by, id, b))
            .buffer_unordered(AT_ONCE)
            .collect()
            .await;
        for r in done {
            r?;
        }
    }
}

/// What it takes to send.
struct By<'a> {
    store: &'a Store,
    settings: &'a Settings,
    mailer: &'a Mailer,
    outbound: &'a Outbound,
    channels: &'a [Channel],
    /// This server's name.
    server: &'a str,
}

/// Why a try failed.
struct Failed {
    why: String,
    retry: Retry,
}

impl Failed {
    fn for_good(why: impl Into<String>) -> Self {
        Self {
            why: why.into(),
            retry: Retry::No,
        }
    }
}

impl By<'_> {
    /// One try; what the other side said.
    async fn send(&self, m: &Outgoing) -> Result<String, Failed> {
        let channel = self
            .channels
            .iter()
            .find(|c| Some(c.id) == m.channel_id)
            .ok_or_else(|| Failed::for_good("The channel was deleted."))?;
        // A test is how people find out whether to turn it on.
        if !channel.enabled && m.kind != "test" {
            return Err(Failed::for_good("The channel is turned off."));
        }
        match channels::ready(self.settings.keys(), channel).map_err(Failed::for_good)? {
            Ready::Email => {
                let links: Vec<Link> = serde_json::from_value(m.links.clone()).unwrap_or_default();
                let parts = Parts {
                    kind: &m.kind,
                    severity: m.severity.as_deref(),
                    body: &m.body,
                    links: &links,
                    why: m.macros["ALERT.WHY"].as_str().unwrap_or_default(),
                };
                self.mail(Email {
                    to: m.address.clone(),
                    subject: m.subject.clone(),
                    body: email::plain(&parts),
                    html: Some(email::html(&parts)),
                    attachments: Vec::new(),
                })
                .await
            }
            Ready::Sms(s) => {
                let mail = sms::email(&s, &m.address, &message(m, self.server))
                    .map_err(|e| Failed::for_good(e.message))?;
                // Gateways put a subject into the text.
                self.mail(Email {
                    to: mail.to,
                    subject: String::new(),
                    body: mail.text,
                    html: None,
                    attachments: Vec::new(),
                })
                .await
            }
            Ready::Http(sender) => match sender
                .send(self.outbound, &m.address, &message(m, self.server))
                .await
            {
                Ok(r) if r.answer.is_empty() => Ok(format!("Accepted ({}).", r.status)),
                Ok(r) => Ok(format!("Accepted ({}): {}", r.status, r.answer)),
                Err(e) => Err(Failed {
                    why: if e.answer.is_empty() {
                        e.message
                    } else {
                        format!("{} {}", e.message, e.answer)
                    },
                    retry: e.retry,
                }),
            },
        }
    }

    async fn mail(&self, email: Email) -> Result<String, Failed> {
        match self.mailer.send(self.settings, email).await {
            Ok(()) => Ok("The mail server accepted it.".to_owned()),
            Err(e) => Err(Failed {
                why: e.to_string(),
                retry: match e {
                    // Trying again would not help.
                    MailError::BadAddress(_) | MailError::NotConfigured(_) => Retry::No,
                    _ => Retry::Yes,
                },
            }),
        }
    }
}

/// A message as the channels want it.
fn message(m: &Outgoing, server: &str) -> Message {
    let links: Vec<Link> = serde_json::from_value(m.links.clone()).unwrap_or_default();
    let values = m.macros.as_object().into_iter().flatten();
    Message {
        kind: match m.kind.as_str() {
            "recovery" => Kind::Recovery,
            "update" if m.acknowledged => Kind::Acknowledged,
            "update" => Kind::Update,
            "test" => Kind::Test,
            _ => Kind::Problem,
        },
        severity: m
            .severity
            .as_deref()
            .and_then(Severity::parse)
            .unwrap_or(Severity::Info),
        subject: m.subject.clone(),
        text: m.body.clone(),
        links: links
            .into_iter()
            .map(|l| sentinel_notify::Link {
                label: l.label,
                url: l.url,
            })
            .collect(),
        values: values
            .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())))
            .collect(),
        key: m.problem_id.map(|id| format!("{}-problem-{id}", slug(server))),
    }
}

/// `sentinel-hq` for `Sentinel HQ`: two servers can use one SIGNL4 team.
fn slug(name: &str) -> String {
    let words: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                ' '
            }
        })
        .collect();
    words.split_whitespace().collect::<Vec<_>>().join("-")
}

/// Seconds until the next try after this many; `None`: that was the last.
/// Pure.
fn next_try(attempts: i32, retry: Retry) -> Option<i32> {
    let wait = usize::try_from(attempts - 1)
        .ok()
        .and_then(|i| RETRY_AFTER.get(i).copied())?;
    match retry {
        Retry::No => None,
        Retry::Yes => Some(wait),
        // The other side said when to come back.
        Retry::After(d) => Some(wait.max(i32::try_from(d.as_secs()).unwrap_or(i32::MAX))),
    }
}

/// Sends one batch as one message, and writes down for each of its
/// messages what came of it.
async fn one(by: &By<'_>, id: i64, batch: Vec<Outgoing>) -> Result<(), StoreError> {
    let Some(mut m) = digest::merge(batch.clone()) else {
        return Ok(());
    };
    if let Some(channel) = by.channels.iter().find(|c| Some(c.id) == m.channel_id)
        && ack::is_private(channel)
        && let Some(link) = ack::link(by.store, by.settings, id, &m).await?
        && let Some(links) = m.links.as_array_mut()
    {
        links.push(json!(link));
    }
    let begun = Instant::now();
    let answer = by.send(&m).await;
    let took = i32::try_from(begun.elapsed().as_millis()).unwrap_or(i32::MAX);
    // A batch is tried as often as the newest message in it needs, so that
    // it stays together.
    let next = answer.as_ref().err().and_then(|e| next_try(m.attempts, e.retry));
    let said: String = answer
        .as_ref()
        .unwrap_or_else(|e| &e.why)
        .chars()
        .filter(|c| !c.is_control())
        .take(1_000)
        .collect();
    let mut tx = by.store.pool().begin().await?;
    if answer.is_err() && next.is_none() {
        tracing::warn!(
            message = m.id,
            messages = batch.len(),
            channel = m.channel,
            error = said,
            "an alert could not be delivered"
        );
    }
    for m in &batch {
        store::tried(&mut tx, m.id, answer.is_ok(), &said, took, next).await?;
        if let (true, Some(problem)) = (answer.is_err() && next.is_none(), m.problem_id) {
            let detail = json!({"person": m.recipient, "channel": m.channel, "error": said});
            store::note_failure(&mut tx, problem, &detail).await?;
        }
    }
    tx.commit().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn slugs() {
        assert_eq!(slug("Sentinel (HQ)"), "sentinel-hq");
        assert_eq!(slug("é"), "");
    }

    #[test]
    fn waits_between_tries() {
        assert_eq!(next_try(1, Retry::Yes), Some(30));
        assert_eq!(next_try(3, Retry::Yes), Some(600));
        assert_eq!(next_try(4, Retry::Yes), None);
        assert_eq!(next_try(1, Retry::No), None);
        assert_eq!(next_try(1, Retry::After(Duration::from_secs(5))), Some(30));
        assert_eq!(next_try(1, Retry::After(Duration::from_secs(900))), Some(900));
    }
}
