//! Sends what is in the outbox (phase 2, D1): each message is claimed for a
//! while, tried, and tried again up to three times with longer and longer
//! waits. A server that stops in the middle sends it again after the claim
//! runs out: rather a message twice than never.

use std::time::Instant;

use futures_util::StreamExt;
use futures_util::stream;
use sentinel_store::alerts::{self as store, Outgoing, Pace};
use sentinel_store::{Store, StoreError};
use serde_json::json;

use super::digest;
use super::email::{self, Link, Parts};
use crate::mail::{Email, MailError, Mailer};
use crate::settings::{SettingDef, Settings};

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

async fn number(settings: &Settings, key: &str) -> Option<i64> {
    settings.get(SettingDef::find(key)?).await.ok()?.as_i64()
}

/// How messages to one address wait for each other.
async fn pace(settings: &Settings) -> Pace {
    let every = number(settings, "alerts.digest_seconds").await.unwrap_or(10);
    let storm_after = number(settings, "alerts.storm_messages").await.unwrap_or(20);
    Pace {
        every: i32::try_from(every).unwrap_or(10),
        storm_after,
        window: STORM_WINDOW,
        storm_every: STORM_EVERY,
    }
}

/// Sends every message that is due; returns how many it sent or tried to.
pub async fn send_due(store_: &Store, settings: &Settings, mailer: &Mailer) -> Result<usize, StoreError> {
    let pace = pace(settings).await;
    let mut tries = 0;
    loop {
        let mut tx = store_.pool().begin().await?;
        let taken = store::claim(&mut tx, BATCH, LEASE, pace).await?;
        tx.commit().await?;
        if taken.is_empty() {
            return Ok(tries);
        }
        let mut batches: Vec<Vec<Outgoing>> = Vec::new();
        let mut last = None;
        for (batch, m) in taken {
            match batches.last_mut().filter(|_| last == Some(batch)) {
                Some(b) => b.push(m),
                None => batches.push(vec![m]),
            }
            last = Some(batch);
        }
        tries += batches.len();
        let done: Vec<Result<(), StoreError>> = stream::iter(batches)
            .map(|b| one(store_, settings, mailer, b))
            .buffer_unordered(AT_ONCE)
            .collect()
            .await;
        for r in done {
            r?;
        }
    }
}

/// Sends one batch as one message, and writes down for each of its
/// messages what came of it.
async fn one(
    store_: &Store,
    settings: &Settings,
    mailer: &Mailer,
    batch: Vec<Outgoing>,
) -> Result<(), StoreError> {
    let Some(m) = digest::merge(batch.clone()) else {
        return Ok(());
    };
    let begun = Instant::now();
    let (answer, again) = match m.channel_kind.as_str() {
        "email" => {
            let links: Vec<Link> = serde_json::from_value(m.links.clone()).unwrap_or_default();
            let parts = Parts {
                kind: &m.kind,
                severity: m.severity.as_deref(),
                body: &m.body,
                links: &links,
                why: m.macros["ALERT.WHY"].as_str().unwrap_or_default(),
            };
            let email = Email {
                to: m.address.clone(),
                subject: m.subject.clone(),
                body: email::plain(&parts),
                html: Some(email::html(&parts)),
            };
            match mailer.send(settings, email).await {
                Ok(()) => (Ok("The mail server accepted it.".to_owned()), false),
                // Trying again would not help.
                Err(e @ (MailError::BadAddress(_) | MailError::NotConfigured(_))) => {
                    (Err(e.to_string()), false)
                }
                Err(e) => (Err(e.to_string()), true),
            }
        }
        kind => (Err(format!("Nothing here can send by {kind}.")), false),
    };
    let took = i32::try_from(begun.elapsed().as_millis()).unwrap_or(i32::MAX);
    let said: String = answer
        .as_ref()
        .unwrap_or_else(|e| e)
        .chars()
        .filter(|c| !c.is_control())
        .take(1_000)
        .collect();
    let mut tx = store_.pool().begin().await?;
    // A batch is tried as often as the newest message in it needs, so that
    // it stays together.
    let next = usize::try_from(m.attempts - 1)
        .ok()
        .and_then(|i| RETRY_AFTER.get(i).copied())
        .filter(|_| again);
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
