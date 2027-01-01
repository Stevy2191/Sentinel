//! Two rules for local accounts only, whose password is all there is
//! outside of Sentinel: the networks they may sign in from, and telling the
//! other administrators when one of them signs in.

use std::net::IpAddr;

use ipnet::IpNet;
use sentinel_store::StoreError;
use sentinel_store::roles;
use sentinel_store::users::User;
use serde_json::Value;

use super::Accounts;
use crate::mail::{Email, MailError};
use crate::settings::{SettingDef, SettingsError};

/// The networks local accounts may sign in from; empty: any.
pub const NETWORKS: &str = "security.local_networks";
/// Whether the other administrators hear of an administrator's sign-in.
pub const NOTICE: &str = "security.admin_sign_in_notice";

/// Reads a list of addresses and networks.
pub fn networks(list: &str) -> Result<Vec<IpNet>, String> {
    if list.len() > 4000 {
        return Err("the list is longer than 4000 characters".to_owned());
    }
    list.split(|c: char| c.is_whitespace() || matches!(c, ',' | ';'))
        .filter(|part| !part.is_empty())
        .map(|part| {
            part.parse::<IpNet>()
                .map(|n| n.trunc())
                .or_else(|_| part.parse::<IpAddr>().map(IpNet::from))
                .map_err(|_| format!("{part} is not an address or network such as 192.0.2.0/24."))
        })
        .collect()
}

/// Whether an address is in one of the networks; in no list means any.
pub fn allows(networks: &[IpNet], from: Option<IpAddr>) -> bool {
    networks.is_empty() || from.is_some_and(|ip| networks.iter().any(|n| n.contains(&ip.to_canonical())))
}

impl Accounts {
    /// Whether local accounts may sign in from here.
    pub(super) async fn local_may_come_from(&self, from: Option<IpAddr>) -> Result<bool, SettingsError> {
        let def = SettingDef::find(NETWORKS).ok_or(SettingsError::Misuse(NETWORKS))?;
        let list = self.settings.get(def).await?;
        match networks(list.as_str().unwrap_or_default()) {
            Ok(all) => Ok(allows(&all, from)),
            // Saved values were checked; a damaged one lets nobody in.
            Err(why) => Err(SettingsError::Invalid { key: NETWORKS, why }),
        }
    }

    /// Tells the other administrators by email that one with a local account
    /// signed in. Does not wait for the mail server.
    pub fn tell_of_sign_in(&self, user: &User, from: Option<IpAddr>) {
        if user.source != "local" {
            return;
        }
        let (me, user) = (self.clone(), user.clone());
        tokio::spawn(async move {
            if let Err(e) = me.tell_now(&user, from).await {
                tracing::warn!(error = %e, "telling the administrators of a sign-in failed");
            }
        });
    }

    async fn tell_now(&self, user: &User, from: Option<IpAddr>) -> Result<(), TellError> {
        let def = SettingDef::find(NOTICE).ok_or(SettingsError::Misuse(NOTICE))?;
        if self.settings.get(def).await? != Value::Bool(true) {
            return Ok(());
        }
        let mut conn = self.store.pool().acquire().await.map_err(StoreError::from)?;
        let admins = roles::admins(&mut conn).await?;
        drop(conn);
        if !admins.iter().any(|a| a.id == user.id) {
            return Ok(());
        }
        let server = crate::alerts::server_name(&self.settings).await;
        let from = from.map_or_else(
            || "an unknown address".to_owned(),
            |ip| ip.to_canonical().to_string(),
        );
        let when = jiff::Timestamp::now().strftime("%Y-%m-%d %H:%M UTC").to_string();
        for to in admins
            .into_iter()
            .filter(|a| a.id != user.id)
            .filter_map(|a| a.email)
        {
            let sent = self
                .send_mail(Email {
                    to,
                    subject: format!("{server}: {} signed in", user.username),
                    body: format!(
                        "The local administrator account {} signed in to {server} from {from} at {when}.\n\n\
                         If that was not expected, turn the account off in Admin > Users and roles, and look at \
                         what it did in Admin > Audit log.\n",
                        user.username
                    ),
                    html: None,
                    attachments: Vec::new(),
                })
                .await;
            match sent {
                // Without email there is nobody to tell.
                Err(MailError::NotConfigured(_)) => return Ok(()),
                Err(e) => tracing::warn!(error = %e, "telling an administrator of a sign-in failed"),
                Ok(()) => {}
            }
        }
        Ok(())
    }
}

#[derive(Debug, thiserror::Error)]
enum TellError {
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    Settings(#[from] SettingsError),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_of_networks() {
        let all = networks("192.0.2.7/24; 198.51.100.4\n2001:db8::/32").expect("a list");
        let text: Vec<String> = all.iter().map(ToString::to_string).collect();
        assert_eq!(text, ["192.0.2.0/24", "198.51.100.4/32", "2001:db8::/32"]);
        let from = |ip: &str| Some(ip.parse().expect("address"));
        assert!(allows(&all, from("192.0.2.200")) && allows(&all, from("2001:db8::1")));
        assert!(allows(&all, from("::ffff:198.51.100.4")));
        assert!(!allows(&all, from("203.0.113.1")) && !allows(&all, None));
        assert!(allows(&[], from("203.0.113.1")) && allows(&[], None));
        assert!(networks("office").is_err_and(|e| e.contains("office is not")));
    }
}
