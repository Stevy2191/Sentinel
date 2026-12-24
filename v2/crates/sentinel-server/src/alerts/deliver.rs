//! Sends what is in the outbox (phase 2, D1): each message is claimed for a
//! while, tried, and tried again up to three times with longer and longer
//! waits. A server that stops in the middle sends it again after the claim
//! runs out: rather a message twice than never.

use std::time::Instant;

use futures_util::StreamExt;
use futures_util::stream;
use sentinel_store::alerts::{self as store, Outgoing};
use sentinel_store::{Store, StoreError};
use serde_json::json;

use super::email::{self, Link, Parts};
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
pub async fn send_due(store_: &Store, settings: &Settings, mailer: &Mailer) -> Result<usize, StoreError> {
    let mut tries = 0;
    loop {
        let mut tx = store_.pool().begin().await?;
        let batch = store::claim(&mut tx, BATCH, LEASE).await?;
        tx.commit().await?;
        if batch.is_empty() {
            return Ok(tries);
        }
        tries += batch.len();
        let done: Vec<Result<(), StoreError>> = stream::iter(batch)
            .map(|m| one(store_, settings, mailer, m))
            .buffer_unordered(AT_ONCE)
            .collect()
            .await;
        for r in done {
            r?;
        }
    }
}

async fn one(store_: &Store, settings: &Settings, mailer: &Mailer, m: Outgoing) -> Result<(), StoreError> {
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
    let next = usize::try_from(m.attempts - 1)
        .ok()
        .and_then(|i| RETRY_AFTER.get(i).copied())
        .filter(|_| again);
    let mut tx = store_.pool().begin().await?;
    let said: String = answer
        .as_ref()
        .unwrap_or_else(|e| e)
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
