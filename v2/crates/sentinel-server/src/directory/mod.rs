//! Sign-in with Active Directory: asking the domain controllers over LDAPS
//! ([`sentinel_directory`]), who gets in and with what, and keeping up with
//! them.
//!
//! [`groups`] says which groups give what; [`people`] brings one account up
//! to date with the directory; [`sync`] does that for everyone every 15
//! minutes; [`sign_in`] checks a password. Developer notes:
//! `v2/docs/dev/active-directory.md`; user-facing:
//! `v2/help/active-directory.md`.

pub mod groups;
mod people;
pub mod sign_in;
pub mod sync;

use std::sync::Arc;

pub(crate) use people::account_of;

use secrecy::SecretString;
use sentinel_directory::{Config, Connection, Entry, Kind};
use sentinel_store::directory::Group;
use sentinel_store::{Store, StoreError};
use serde_json::Value;
use tokio::sync::{Mutex, Notify};

use crate::settings::{SettingDef, Settings, SettingsError};

/// The most people one group may bring.
pub const MOST_PEOPLE: usize = 2000;

/// Why something with the directory did not work.
#[derive(Debug, thiserror::Error)]
pub enum DirectoryError {
    /// Something has to be set first.
    #[error("Fill in the domain controllers and the account to look people up with first.")]
    NotSetUp,
    /// The directory did not answer, or not as it should; says how, for
    /// administrators.
    #[error("{0}")]
    Directory(#[from] sentinel_directory::Error),
    /// Too many people in this group.
    #[error("{0} has more than {MOST_PEOPLE} people. Use a smaller group.")]
    TooMany(String),
    /// Database failure.
    #[error(transparent)]
    Store(#[from] StoreError),
    /// Settings failure.
    #[error(transparent)]
    Settings(#[from] SettingsError),
}

impl From<sqlx::Error> for DirectoryError {
    fn from(e: sqlx::Error) -> Self {
        Self::Store(e.into())
    }
}

impl DirectoryError {
    /// Sentinel's own trouble, not the directory's.
    pub fn is_internal(&self) -> bool {
        matches!(self, Self::Store(_) | Self::Settings(_))
    }
}

/// The service. Cheap to clone.
#[derive(Debug, Clone)]
pub struct ActiveDirectory {
    store: Store,
    settings: Settings,
    /// One sync at a time.
    syncing: Arc<Mutex<()>>,
    /// Asks for a sync now.
    wake: Arc<Notify>,
}

fn def(key: &'static str) -> Result<&'static SettingDef, SettingsError> {
    SettingDef::find(key).ok_or(SettingsError::Misuse(key))
}

/// The servers of a list, `dc01.example.org, dc02.example.org:3269`.
pub fn servers(list: &str) -> Vec<String> {
    list.split([',', ';', ' ', '\n', '\r', '\t'])
        .filter(|s| !s.is_empty())
        .map(|s| {
            let s = s.to_ascii_lowercase();
            s.strip_prefix("ldaps://")
                .unwrap_or(&s)
                .trim_end_matches('/')
                .to_owned()
        })
        .collect()
}

/// Checks a list of servers and writes it the usual way.
pub fn check_servers(list: &str) -> Result<String, String> {
    let all = servers(list);
    if all.len() > 10 {
        return Err("Enter at most 10 domain controllers.".to_owned());
    }
    for server in &all {
        if server.contains("://") {
            return Err(format!(
                "{server}: Leave out what comes before the name. Sentinel always uses LDAPS."
            ));
        }
        let (host, port) = match server.rsplit_once(':') {
            Some((h, p)) => (h, p.parse::<u16>().ok()),
            None => (server.as_str(), Some(636)),
        };
        let name = !host.is_empty()
            && host.len() <= 253
            && host.split('.').all(|l| {
                !l.is_empty()
                    && l.chars()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
            });
        if !name {
            return Err(format!("{server} is not a server name such as dc01.example.org."));
        }
        match port {
            None | Some(0) => return Err(format!("{server} has no valid port.")),
            Some(389 | 3268) => {
                return Err(format!(
                    "{server}: this port is not encrypted. Leave the port out to use LDAPS (636)."
                ));
            }
            Some(_) => {}
        }
    }
    Ok(all.join(", "))
}

impl ActiveDirectory {
    /// The service.
    pub fn new(store: Store, settings: Settings) -> Self {
        Self {
            store,
            settings,
            syncing: Arc::default(),
            wake: Arc::default(),
        }
    }

    async fn text(&self, key: &'static str) -> Result<Option<String>, SettingsError> {
        Ok(self
            .settings
            .get(def(key)?)
            .await?
            .as_str()
            .filter(|s| !s.is_empty())
            .map(str::to_owned))
    }

    /// Whether people sign in with it: switched on, and everything set.
    pub async fn is_on(&self) -> Result<bool, SettingsError> {
        Ok(
            self.settings.get(def("directory.enabled")?).await? == Value::Bool(true)
                && self.text("directory.servers").await?.is_some()
                && self.text("directory.account").await?.is_some()
                && self.settings.is_secret_set(def("directory.password")?).await?,
        )
    }

    /// The directory as it is set up, on or not.
    async fn open(&self) -> Result<sentinel_directory::Directory, DirectoryError> {
        let (Some(list), Some(account), Some(password)) = (
            self.text("directory.servers").await?,
            self.text("directory.account").await?,
            self.settings.get_secret(def("directory.password")?).await?,
        ) else {
            return Err(DirectoryError::NotSetUp);
        };
        Ok(sentinel_directory::Directory::new(Config {
            servers: servers(&list),
            account,
            password,
            ca: self.text("directory.ca").await?,
        })?)
    }

    /// Every server and what is wrong with it, and what could be better.
    pub async fn test(&self) -> Result<Test, DirectoryError> {
        let account = self.text("directory.account").await?.unwrap_or_default();
        let mut servers = Vec::new();
        let mut warnings = Vec::new();
        let mut asked = false;
        for (server, answer) in self.open().await?.check().await {
            let error = match answer {
                Ok(mut c) => {
                    if !asked {
                        asked = true;
                        if c.account_is_admin(&account).await.unwrap_or(false) {
                            warnings.push(format!(
                                "{account} is a domain administrator. Use an ordinary account: Sentinel only reads."
                            ));
                        }
                    }
                    c.close().await;
                    None
                }
                Err(e) => Some(e.to_string()),
            };
            servers.push((server, error));
        }
        Ok(Test { servers, warnings })
    }

    /// Groups and people whose name starts with this.
    pub async fn search(&self, text: &str) -> Result<Vec<Entry>, DirectoryError> {
        let mut c = self.open().await?.connect().await?;
        let found = c.find(text).await;
        c.close().await;
        Ok(found?)
    }

    /// Who signs in with a name, and the groups here that let them in.
    pub async fn who(&self, typed: &str) -> Result<Option<(Entry, Vec<Group>)>, DirectoryError> {
        let mut all = self.groups().await?;
        let mut c = self.open().await?.connect().await?;
        let found = async {
            let Some(person) = c.person(typed).await? else {
                return Ok(None);
            };
            let mine = memberships(&mut c, &person, &all).await?;
            all.retain(|g| mine.contains(&g.id));
            Ok(Some((person, all)))
        }
        .await;
        c.close().await;
        found
    }

    /// Asks for a sync now, without waiting for it.
    pub fn wake(&self) {
        self.wake.notify_one();
    }
}

/// What a test found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Test {
    /// Each server and what is wrong with it.
    pub servers: Vec<(String, Option<String>)>,
    /// Works, but could be better.
    pub warnings: Vec<String>,
}

/// The groups of `all` that someone is in, by id. A group that is gone lets
/// nobody in.
async fn memberships(
    c: &mut Connection,
    person: &Entry,
    all: &[Group],
) -> Result<Vec<i64>, sentinel_directory::Error> {
    let mut mine = Vec::new();
    for g in all {
        let inside = if g.guid == person.guid {
            true
        } else if g.kind == "person" {
            false
        } else {
            match c.by_guid(g.guid).await? {
                Some(group) if group.kind == Kind::Group => c.is_in(person, &group).await?,
                _ => false,
            }
        };
        if inside {
            mine.push(g.id);
        }
    }
    Ok(mine)
}

/// A password, for the checks.
type Password = SecretString;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_of_servers() {
        assert_eq!(
            check_servers(" ldaps://DC01.example.org/;dc02.example.org:3269\n").as_deref(),
            Ok("dc01.example.org, dc02.example.org:3269")
        );
        assert_eq!(check_servers("dc01, 192.0.2.4").as_deref(), Ok("dc01, 192.0.2.4"));
        for (bad, why) in [
            ("ldap://dc01.example.org", "Leave out"),
            ("dc01.example.org:389", "not encrypted"),
            ("dc01.example.org:x", "no valid port"),
            ("dc 01..org", "not a server name"),
        ] {
            assert!(check_servers(bad).is_err_and(|e| e.contains(why)), "{bad}");
        }
    }
}
