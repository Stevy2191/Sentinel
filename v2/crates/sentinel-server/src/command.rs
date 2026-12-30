//! What the `sentinel` command does besides backups and restores: hosts out
//! to a file and in from one, and a way back in for somebody who cannot sign
//! in. Whoever can run it on the server has the database and its key too, so
//! it asks for no sign-in; the audit log says that it was the command.
//! Developer notes: `v2/docs/dev/command-line.md`; user-facing:
//! `v2/help/command-line.md`.

use std::collections::HashMap;

use anyhow::Context as _;
use secrecy::SecretString;
use sentinel_store::audit::{self, Actor, AuditEvent, Origin, Outcome};
use sentinel_store::{Store, StoreError, folders, hosts, labels, users};
use serde_json::json;
use zeroize::Zeroizing;

use crate::access::{Access, Scope};
use crate::accounts::Accounts;
use crate::csv::Csv;
use crate::hosts::{HostInput, Hosts};
use crate::labels::Labels;
use crate::roles::{Roles, UserInput};
use crate::several;

/// Most hosts in one file.
const MOST: usize = 5_000;
/// Letters and digits that nobody mixes up when typing them over.
const LETTERS: &[u8; 32] = b"abcdefghjkmnpqrstuvwxyzACDEFGHJK";

/// Who did it, for the audit log.
pub fn actor() -> Actor {
    Actor::system("command line")
}

/// Hosts as a table.
#[derive(Debug)]
pub struct Export {
    /// The file.
    pub csv: String,
    /// So many are in it.
    pub hosts: usize,
    /// So many have neither an address nor a DNS name, such as websites and
    /// jobs, and are not.
    pub left_out: usize,
}

/// Every host with an address or a DNS name, in the columns that
/// [`import_hosts`] and Add several read.
pub async fn export_hosts(store: &Store) -> Result<Export, StoreError> {
    let mut conn = store.pool().acquire().await?;
    let places: HashMap<i64, String> = crate::folders::views(&folders::list(&mut conn).await?)
        .into_iter()
        .map(|f| (f.id, f.path.join(" / ")))
        .collect();
    let mut own: HashMap<i64, Vec<String>> = HashMap::new();
    // Those that Sentinel sets come back by themselves.
    for l in labels::list(&mut conn, None)
        .await?
        .into_iter()
        .filter(|l| !l.automatic)
    {
        own.entry(l.host_id)
            .or_default()
            .push(format!("{}:{}", l.key, l.value));
    }
    let mut all = hosts::list(&mut conn).await?;
    all.sort_by_key(|h| h.name.to_lowercase());
    let mut csv = Csv::new(&["Name", "Address", "DNS name", "Site", "Labels"]);
    let (mut count, mut left_out) = (0, 0);
    for h in &all {
        if h.address.is_none() && h.dns_name.is_none() {
            left_out += 1;
            continue;
        }
        count += 1;
        csv.row(&[
            &h.name,
            &h.address.map(|a| a.addr().to_string()).unwrap_or_default(),
            h.dns_name.as_deref().unwrap_or_default(),
            places.get(&h.folder_id).map_or("", String::as_str),
            &own.remove(&h.id).unwrap_or_default().join("; "),
        ]);
    }
    let detail = json!({ "hosts": count });
    let event = AuditEvent {
        action: "hosts.export",
        outcome: Outcome::Success,
        target: None,
        detail,
    };
    audit::audit(&mut conn, &actor(), &Origin::default(), &event).await?;
    Ok(Export {
        csv: csv.into_text(),
        hosts: count,
        left_out,
    })
}

/// What an import did, or would do.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Import {
    /// Hosts that are new.
    pub added: Vec<String>,
    /// So many were here already and stay as they are.
    pub here: usize,
    /// Lines that cannot be read or added: (line, why).
    pub wrong: Vec<(usize, String)>,
}

/// Adds the hosts of a list that are not here yet, each with a ping check.
/// All or nothing: with a wrong line, or when `save` is off, nothing is kept.
pub async fn import_hosts(store: &Store, text: &str, save: bool) -> anyhow::Result<Import> {
    let lines = several::read_most(text, MOST).map_err(anyhow::Error::msg)?;
    let (actor, origin, access) = (actor(), Origin::default(), Access::system());
    let mut tx = store.pool().begin().await?;
    let mut out = Import::default();
    for l in crate::api::several::place(&mut tx, &Scope::All, lines).await? {
        if l.host.is_some() {
            out.here += 1;
            continue;
        }
        if let Some(why) = l.error {
            out.wrong.push((l.line, why));
            continue;
        }
        let Some(folder) = l.folder else {
            let why = "It says no site, and no site has a network with this address.";
            out.wrong.push((l.line, why.to_owned()));
            continue;
        };
        let name = l
            .name
            .or_else(|| l.dns_name.clone())
            .or_else(|| l.address.clone());
        let input = HostInput {
            name: name.unwrap_or_default(),
            address: l.address,
            dns_name: l.dns_name,
            ..HostInput::default()
        };
        // One that fails takes back only itself, so that all are told.
        let mut one = sqlx::Acquire::begin(&mut *tx).await?;
        let made = async {
            let hosts = Hosts::new(store.clone());
            let host = hosts
                .create_in(&mut one, &access, folder.id, &input, &actor, &origin)
                .await
                .map_err(|e| e.to_string())?;
            let labels: Vec<(String, String)> = l.labels.into_iter().collect();
            if !labels.is_empty() {
                Labels::set_in(&mut one, &access.scope, host.id, &labels, &actor, &origin)
                    .await
                    .map_err(|e| e.to_string())?;
            }
            Ok::<_, String>(host.name)
        }
        .await;
        match made {
            Ok(name) => {
                one.commit().await?;
                out.added.push(name);
            }
            Err(why) => {
                one.rollback().await?;
                out.wrong.push((l.line, why));
            }
        }
    }
    if save && out.wrong.is_empty() {
        tx.commit().await?;
    } else {
        tx.rollback().await?;
    }
    Ok(out)
}

/// What to do for somebody who cannot sign in.
#[derive(Debug, Clone, Copy, Default)]
pub struct Reset {
    /// A new password.
    pub password: bool,
    /// Forget the authenticator app, passkeys and recovery codes.
    pub second_step: bool,
    /// Let a turned-off account sign in again.
    pub turn_on: bool,
}

/// What was done.
#[derive(Debug)]
pub struct ResetDone {
    /// The account's name, as it is written.
    pub username: String,
    /// The password for the next sign-in, which asks for another.
    pub password: Option<Zeroizing<String>>,
}

/// Lets somebody back in. Everything they were signed in with ends.
pub async fn reset_user(
    store: &Store,
    accounts: &Accounts,
    username: &str,
    what: Reset,
) -> anyhow::Result<ResetDone> {
    let mut conn = store.pool().acquire().await?;
    let user = users::sign_in_record(&mut conn, username)
        .await?
        .with_context(|| format!("there is no account {username:?}"))?
        .user;
    drop(conn);
    anyhow::ensure!(
        !what.password || user.source == "local",
        "{} signs in with an account from outside Sentinel; its password is set there. \
         Add --second-step to reset only the second step",
        user.username
    );
    anyhow::ensure!(
        !user.disabled || what.turn_on,
        "{} is turned off. Add --turn-on to let the account sign in again",
        user.username
    );
    let (actor, origin, access) = (actor(), Origin::default(), Access::system());
    let roles = Roles::new(store.clone());
    let password = if what.password {
        let new = new_password()?;
        let secret = SecretString::from(new.as_str());
        roles
            .reset_password(accounts, &access, user.id, &secret, &actor, &origin)
            .await?;
        Some(new)
    } else {
        None
    };
    if what.second_step {
        roles.reset_second_step(&access, user.id, &actor, &origin).await?;
    }
    if user.disabled {
        let input = UserInput {
            display_name: user.display_name,
            email: user.email,
            disabled: false,
            second_step_required: None,
        };
        roles
            .update_user(&access, user.id, &input, &actor, &origin)
            .await?;
    }
    Ok(ResetDone {
        username: user.username,
        password,
    })
}

/// 100 random bits, in groups of five letters.
fn new_password() -> anyhow::Result<Zeroizing<String>> {
    let mut random = Zeroizing::new([0_u8; 20]);
    getrandom::fill(&mut *random).context("no random numbers from the system")?;
    let mut out = Zeroizing::new(String::with_capacity(23));
    for (n, b) in random.iter().enumerate() {
        if n > 0 && n % 5 == 0 {
            out.push('-');
        }
        out.push(char::from(LETTERS[usize::from(b % 32)]));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passwords_are_long_and_differ() {
        let (a, b) = (new_password().expect("random"), new_password().expect("random"));
        assert_eq!(a.len(), 23);
        assert_ne!(*a, *b);
        assert!(crate::accounts::password::local_problems("alex", &a).is_empty());
    }
}
