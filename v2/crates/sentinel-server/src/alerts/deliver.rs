//! Sends what is in the outbox (phase 2, D1): each message is claimed for a
//! while, tried, and tried again up to three times with longer and longer
//! waits. A server that stops in the middle sends it again after the claim
//! runs out: rather a message twice than never.

use std::time::Instant;

use futures_util::StreamExt;
use futures_util::stream;
use sentinel_notify::{Kind, Link, Message, Outbound, Retry, Severity, sms};
use sentinel_store::alerts::{self as store, Channel, Outgoing};
use sentinel_store::{Store, StoreError};
use serde_json::{Value, json};

use super::channels::{self, Ready};
use crate::mail::{Email, MailError, Mailer};
use crate::settings::Settings;

/// Waits before the second, third and fourth try, in seconds.
pub const RETRY_AFTER: [i32; 3] = [30, 120, 600];
/// Messages taken at a time, and sent at the same time.
const BATCH: i64 = 20;
const AT_ONCE: usize = 5;
/// How long a claim lasts: longer than a batch can take
/// (`BATCH / AT_ONCE * SEND_TIMEOUT`).
const LEASE: i32 = 180;

/// Sends every message that is due; returns how many tries it made.
pub async fn send_due(
    store_: &Store,
    settings: &Settings,
    mailer: &Mailer,
    outbound: &Outbound,
) -> Result<usize, StoreError> {
    let mut tries = 0;
    loop {
        let mut tx = store_.pool().begin().await?;
        let batch = store::claim(&mut tx, BATCH, LEASE).await?;
        let known = if batch.is_empty() {
            Vec::new()
        } else {
            store::channels(&mut tx).await?
        };
        tx.commit().await?;
        if batch.is_empty() {
            return Ok(tries);
        }
        tries += batch.len();
        let by = By {
            store: store_,
            settings,
            mailer,
            outbound,
            channels: &known,
        };
        let done: Vec<Result<(), StoreError>> = stream::iter(batch)
            .map(|m| one(&by, m))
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
                self.mail(m.address.clone(), m.subject.clone(), m.body.clone())
                    .await
            }
            Ready::Sms(s) => {
                let mail =
                    sms::email(&s, &m.address, &message(m)).map_err(|e| Failed::for_good(e.message))?;
                // Gateways put a subject into the text.
                self.mail(mail.to, String::new(), mail.text).await
            }
            Ready::Http(sender) => match sender.send(self.outbound, &m.address, &message(m)).await {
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

    async fn mail(&self, to: String, subject: String, body: String) -> Result<String, Failed> {
        match self.mailer.send(self.settings, Email { to, subject, body }).await {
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
fn message(m: &Outgoing) -> Message {
    let link = |v: &Value| {
        Some(Link {
            label: v["label"].as_str()?.to_owned(),
            url: v["url"].as_str()?.to_owned(),
        })
    };
    let values = [
        (
            "EVENT.ID",
            m.problem_id.map(|id| id.to_string()).unwrap_or_default(),
        ),
        ("EVENT.NAME", m.problem.clone()),
        ("HOST.NAME", m.host.clone()),
        ("ACTION.NAME", m.action.clone()),
    ];
    Message {
        kind: match m.kind.as_str() {
            "recovery" => Kind::Recovery,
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
        links: m
            .links
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(link)
            .collect(),
        values: values.into_iter().map(|(k, v)| (k.to_owned(), v)).collect(),
    }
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

async fn one(by: &By<'_>, m: Outgoing) -> Result<(), StoreError> {
    let begun = Instant::now();
    let answer = by.send(&m).await;
    let took = i32::try_from(begun.elapsed().as_millis()).unwrap_or(i32::MAX);
    let next = answer.as_ref().err().and_then(|e| next_try(m.attempts, e.retry));
    let mut tx = by.store.pool().begin().await?;
    let said: String = answer
        .as_ref()
        .unwrap_or_else(|e| &e.why)
        .chars()
        .filter(|c| !c.is_control())
        .take(1_000)
        .collect();
    store::tried(&mut tx, m.id, answer.is_ok(), &said, took, next).await?;
    if answer.is_err() && next.is_none() {
        tracing::warn!(
            message = m.id,
            channel = m.channel,
            error = said,
            "an alert could not be delivered"
        );
        if let Some(problem) = m.problem_id {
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
    fn waits_between_tries() {
        assert_eq!(next_try(1, Retry::Yes), Some(30));
        assert_eq!(next_try(3, Retry::Yes), Some(600));
        assert_eq!(next_try(4, Retry::Yes), None);
        assert_eq!(next_try(1, Retry::No), None);
        assert_eq!(next_try(1, Retry::After(Duration::from_secs(5))), Some(30));
        assert_eq!(next_try(1, Retry::After(Duration::from_secs(900))), Some(900));
    }
}
