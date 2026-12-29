//! Signing in to devices over SSH (phase 4, G1): what the server keeps of a
//! device around [`sentinel_ssh`], its identity above all. Developer notes:
//! `v2/docs/dev/config-backup.md`.

use std::net::SocketAddr;

use sentinel_ssh::{Answer, Device, HostKey, Limits, SshError};
use sentinel_store::audit::{self, Actor, AuditEvent, Origin, Outcome};
use sentinel_store::{StoreError, ssh_keys};
use serde_json::json;
use sqlx::PgConnection;

use crate::rules::Evaluator;

/// Old encryption may be used for a device.
pub const OLD_ENCRYPTION: &str = "ssh.old_encryption";
/// Where a device answers.
pub const PORT: &str = "ssh.port";

/// What is known of a host's device before a sign-in.
#[derive(Debug, Clone)]
pub struct Before {
    known: Option<HostKey>,
    old_encryption: bool,
}

impl Before {
    /// Reads it.
    pub async fn load(conn: &mut PgConnection, eval: &Evaluator, host: i64) -> Result<Self, StoreError> {
        Ok(Self {
            known: ssh_keys::get(conn, host).await?.map(|k| HostKey {
                kind: k.kind,
                fingerprint: k.fingerprint,
            }),
            old_encryption: eval
                .value(host, OLD_ENCRYPTION)
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
        })
    }

    /// The device must have this key, whatever is known of it.
    #[must_use]
    pub fn must_be(mut self, key: HostKey) -> Self {
        self.known = Some(key);
        self
    }

    /// The key it had before.
    pub fn known(&self) -> Option<&HostKey> {
        self.known.as_ref()
    }

    /// The device at this address.
    pub fn device(&self, to: SocketAddr, limits: Limits) -> Device<'_> {
        Device {
            to,
            known: self.known.as_ref(),
            old_encryption: self.old_encryption,
            limits,
        }
    }
}

/// Keeps the identity a device showed. The first one counts once a sign-in
/// worked: a computer that was there by mistake is not remembered.
pub async fn note<T>(conn: &mut PgConnection, host: i64, answer: &Answer<T>) -> Result<(), StoreError> {
    match (&answer.got, &answer.key) {
        (Err(SshError::KeyChanged(new)), _) => {
            if ssh_keys::differs(conn, host, &new.kind, &new.fingerprint).await? {
                let event = AuditEvent {
                    action: "ssh.key_changed",
                    outcome: Outcome::Failure,
                    target: Some(("host", &host.to_string())),
                    detail: json!({ "kind": new.kind, "fingerprint": new.fingerprint }),
                };
                audit::audit(conn, &Actor::system("ssh"), &Origin::default(), &event).await?;
            }
        }
        (Ok(_), Some(key)) => ssh_keys::seen(conn, host, &key.kind, &key.fingerprint).await?,
        _ => {}
    }
    Ok(())
}
