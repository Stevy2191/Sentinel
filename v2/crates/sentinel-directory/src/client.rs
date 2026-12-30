//! Talking to the domain controllers.

use std::sync::{Arc, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use ldap3::adapters::{Adapter, EntriesOnly, PagedResults};
use ldap3::{
    Ldap, LdapConnAsync, LdapConnSettings, LdapError, Scope, SearchEntry, SearchOptions, ldap_escape,
};
use secrecy::{ExposeSecret, SecretString};
use uuid::Uuid;

use crate::entry::{ATTRIBUTES, Entry, Kind, Sid, text};
use crate::tls::{self, Complaint};
use crate::{Error, OutOfUse};

const CONNECT: Duration = Duration::from_secs(5);
const ANSWER: Duration = Duration::from_secs(10);
/// A large group with groups in it takes the directory a while.
const MEMBERS: Duration = Duration::from_secs(60);
const PAGE: i32 = 500;
/// "In this group, or in a group in it, however deep".
const IN_CHAIN: &str = "memberOf:1.2.840.113556.1.4.1941:";
const PERSON: &str = "(objectCategory=person)(objectClass=user)";

/// Where the directory is and how to look into it.
#[derive(Debug, Clone)]
pub struct Config {
    /// Domain controllers, `name` or `name:port`, tried in order.
    pub servers: Vec<String>,
    /// The account that looks people up: a name, `name@domain`,
    /// `DOMAIN\name` or a distinguished name.
    pub account: String,
    /// Its password.
    pub password: SecretString,
    /// Certificates to believe (PEM); without, those the system does.
    pub ca: Option<String>,
}

/// What the directory says about a password.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PasswordAnswer {
    /// Right.
    Right,
    /// Wrong.
    Wrong,
    /// Right, but it has to be changed before it can be used.
    MustChange,
    /// Right, but the account cannot be used now: turned off, expired, or not
    /// at this hour.
    Refused,
    /// The domain has locked the account, whatever the password.
    Locked,
}

/// When the domain locks an account.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lockout {
    /// After so many wrong passwords; 0: never.
    pub after: i32,
    /// It forgets them after so many seconds.
    pub window_seconds: i64,
}

/// Active Directory.
#[derive(Debug, Clone)]
pub struct Directory {
    config: Config,
}

/// A connection, signed in as the account that looks people up.
pub struct Connection {
    ldap: Ldap,
    server: String,
    /// `DC=example,DC=org`.
    base: String,
}

impl std::fmt::Debug for Connection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Connection")
            .field("server", &self.server)
            .field("base", &self.base)
            .finish_non_exhaustive()
    }
}

impl Directory {
    /// Checks what can be checked without asking.
    pub fn new(config: Config) -> Result<Self, Error> {
        if config.servers.is_empty() {
            return Err(Error::Config("No domain controller is set.".to_owned()));
        }
        // An empty password would "work": the server takes it as a visitor
        // who does not say who they are.
        if config.account.trim().is_empty() || config.password.expose_secret().is_empty() {
            return Err(Error::Config(
                "The account to look people up with is not set.".to_owned(),
            ));
        }
        if let Some(ca) = &config.ca {
            tls::check_certificates(ca)?;
        }
        Ok(Self { config })
    }

    /// The first server that answers.
    pub async fn connect(&self) -> Result<Connection, Error> {
        let mut last = None;
        for server in &self.config.servers {
            match self.connect_to(server).await {
                Ok(c) => return Ok(c),
                // The next one would refuse it too, and count it as another
                // wrong password.
                Err(e @ (Error::Account(_) | Error::Config(_))) => return Err(e),
                Err(e) => {
                    tracing::warn!(%server, error = %e, "a domain controller did not answer");
                    last = Some(match e {
                        Error::Unreachable(why) => Error::Unreachable(format!("{server}: {why}")),
                        Error::Certificate(why) => Error::Certificate(format!("{server}: {why}")),
                        e => e,
                    });
                }
            }
        }
        Err(last.unwrap_or_else(|| Error::Config("No domain controller is set.".to_owned())))
    }

    /// Every server and what is wrong with it. Stops asking when the
    /// account is refused, so that a wrong password does not lock it.
    pub async fn check(&self) -> Vec<(String, Result<Connection, Error>)> {
        let mut all = Vec::new();
        let mut refused = None;
        for server in &self.config.servers {
            let result = match &refused {
                Some(e) => Err(Error::clone(e)),
                None => self.connect_to(server).await,
            };
            if let Err(e @ Error::Account(_)) = &result {
                refused = Some(e.clone());
            }
            all.push((server.clone(), result));
        }
        all
    }

    async fn open(&self, server: &str) -> Result<Ldap, Error> {
        let complaint = Complaint::default();
        let config = tls::config(self.config.ca.as_deref(), complaint.clone())?;
        let settings = LdapConnSettings::new()
            .set_conn_timeout(CONNECT)
            .set_config(Arc::new(config));
        let url = format!("ldaps://{server}");
        let opened = LdapConnAsync::with_settings(settings, &url).await;
        if let Some(why) = complaint.lock().unwrap_or_else(PoisonError::into_inner).take() {
            return Err(Error::Certificate(why));
        }
        let (conn, ldap) = opened.map_err(failed)?;
        tokio::spawn(async move {
            if let Err(e) = conn.drive().await {
                tracing::debug!(error = %e, "a connection to Active Directory ended");
            }
        });
        Ok(ldap)
    }

    async fn connect_to(&self, server: &str) -> Result<Connection, Error> {
        let mut ldap = self.open(server).await?;
        // Everyone may ask which domain this is.
        let found = ldap
            .with_timeout(ANSWER)
            .search("", Scope::Base, "(objectClass=*)", vec!["defaultNamingContext"])
            .await
            .and_then(ldap3::SearchResult::success)
            .map_err(failed)?;
        let base = found
            .0
            .into_iter()
            .next()
            .and_then(|e| text(&SearchEntry::construct(e), "defaultNamingContext"))
            .ok_or_else(|| Error::Answer(format!("{server} is not a domain controller.")))?;
        let name = full_account(&self.config.account, &base);
        let answer = ldap
            .with_timeout(ANSWER)
            .simple_bind(&name, self.config.password.expose_secret())
            .await
            .map_err(failed)?;
        if answer.rc != 0 {
            return Err(if answer.rc == 49 {
                Error::Account(why_refused(&answer.text).to_owned())
            } else {
                Error::Answer(format!(
                    "{server} did not take the sign-in (error {}).",
                    answer.rc
                ))
            });
        }
        Ok(Connection {
            ldap,
            server: server.to_owned(),
            base,
        })
    }

    /// Asks the server of `found` whether this is the person's password.
    ///
    /// An empty one is refused here: the server would answer "yes" to it,
    /// as it does not say who somebody is.
    pub async fn check_password(
        &self,
        found: &Connection,
        person: &Entry,
        password: &SecretString,
    ) -> Result<PasswordAnswer, Error> {
        let password = password.expose_secret();
        if password.is_empty() || person.dn.is_empty() {
            return Ok(PasswordAnswer::Wrong);
        }
        // A connection of its own: the other stays who it is.
        let mut ldap = self.open(&found.server).await?;
        let answer = ldap
            .with_timeout(ANSWER)
            .simple_bind(&person.dn, password)
            .await
            .map_err(failed)?;
        let _ = ldap.unbind().await;
        match answer.rc {
            0 => Ok(PasswordAnswer::Right),
            49 => Ok(match sub_error(&answer.text) {
                Some("532" | "773") => PasswordAnswer::MustChange,
                Some("530" | "531" | "533" | "701") => PasswordAnswer::Refused,
                Some("775") => PasswordAnswer::Locked,
                _ => PasswordAnswer::Wrong,
            }),
            rc => Err(Error::Answer(format!(
                "{} did not answer about a password (error {rc}).",
                found.server
            ))),
        }
    }
}

impl Connection {
    /// Which server answered.
    pub fn server(&self) -> &str {
        &self.server
    }

    /// The domain, such as `example.org`.
    pub fn domain(&self) -> String {
        domain_of(&self.base)
    }

    async fn search(
        &mut self,
        base: &str,
        scope: Scope,
        filter: &str,
        attributes: &[&str],
        most: i32,
    ) -> Result<Vec<SearchEntry>, Error> {
        let found = self
            .ldap
            .with_timeout(ANSWER)
            .with_search_options(SearchOptions::new().sizelimit(most))
            .search(base, scope, filter, attributes.to_vec())
            .await
            .map_err(failed)?;
        match found.1.rc {
            // 4: there are more than asked for.
            0 | 4 => {}
            // No such object.
            32 => return Ok(Vec::new()),
            rc => {
                return Err(Error::Answer(format!(
                    "{} did not answer a search (error {rc}).",
                    self.server
                )));
            }
        }
        Ok(found
            .0
            .into_iter()
            .filter(|e| !e.is_ref() && !e.is_intermediate())
            .map(SearchEntry::construct)
            .collect())
    }

    /// Who signs in with this name: the Windows name, `name@domain` or
    /// `DOMAIN\name`.
    pub async fn person(&mut self, typed: &str) -> Result<Option<Entry>, Error> {
        let typed = typed.trim();
        let name = typed.rsplit_once('\\').map_or(typed, |(_, n)| n);
        if name.is_empty() || name.chars().any(char::is_control) {
            return Ok(None);
        }
        let base = self.base.clone();
        let mut ways = vec![if name.contains('@') {
            format!("(userPrincipalName={})", ldap_escape(name))
        } else {
            format!("(sAMAccountName={})", ldap_escape(name))
        }];
        // Everyone also has name@domain, whatever their long name is.
        if let Some((short, domain)) = name.split_once('@')
            && domain.eq_ignore_ascii_case(&self.domain())
        {
            ways.push(format!("(sAMAccountName={})", ldap_escape(short)));
        }
        for way in ways {
            let found = self
                .search(&base, Scope::Subtree, &format!("(&{PERSON}{way})"), ATTRIBUTES, 2)
                .await?;
            match &found[..] {
                [] => {}
                [one] => return Entry::read(one, now()).map(Some),
                _ => {
                    return Err(Error::Answer(
                        "Two accounts in Active Directory have this name.".to_owned(),
                    ));
                }
            }
        }
        Ok(None)
    }

    /// The person or group with this id.
    pub async fn by_guid(&mut self, guid: Uuid) -> Result<Option<Entry>, Error> {
        let found = self
            .search(
                &format!("<GUID={guid}>"),
                Scope::Base,
                "(objectClass=*)",
                ATTRIBUTES,
                1,
            )
            .await?;
        found.first().map(|e| Entry::read(e, now())).transpose()
    }

    /// Groups and people whose name starts with this; groups first.
    pub async fn find(&mut self, text: &str) -> Result<Vec<Entry>, Error> {
        let text = ldap_escape(text.trim()).into_owned();
        if text.is_empty() {
            return Ok(Vec::new());
        }
        let base = self.base.clone();
        let mut all = Vec::new();
        for (what, most) in [
            (
                "(objectClass=group)(!(groupType=2))(!(groupType=4))(!(groupType=8))".to_owned(),
                20,
            ),
            (PERSON.to_owned(), 10),
        ] {
            let filter =
                format!("(&{what}(|(cn={text}*)(displayName={text}*)(sAMAccountName={text}*)(sn={text}*)))");
            let found = self
                .search(&base, Scope::Subtree, &filter, ATTRIBUTES, most)
                .await?;
            let mut some: Vec<Entry> = found.iter().filter_map(|e| Entry::read(e, now()).ok()).collect();
            some.sort_by_key(|e| e.name.to_lowercase());
            all.append(&mut some);
        }
        Ok(all)
    }

    /// Whether the person is in the group, directly or through others.
    pub async fn is_in(&mut self, person: &Entry, group: &Entry) -> Result<bool, Error> {
        let filter = in_group(group)?;
        let found = self
            .search(
                &format!("<GUID={}>", person.guid),
                Scope::Base,
                &filter,
                &["objectGUID"],
                1,
            )
            .await?;
        Ok(!found.is_empty())
    }

    /// Everyone in the group, directly or through others, those out of use
    /// included; at most `most`.
    pub async fn members(&mut self, group: &Entry, most: usize) -> Result<Vec<Entry>, Error> {
        let filter = format!("(&{PERSON}{})", in_group(group)?);
        let adapters: Vec<Box<dyn Adapter<_, _>>> =
            vec![Box::new(EntriesOnly::new()), Box::new(PagedResults::new(PAGE))];
        let base = self.base.clone();
        let read = async {
            let mut stream = self
                .ldap
                .streaming_search_with(adapters, &base, Scope::Subtree, &filter, ATTRIBUTES.to_vec())
                .await
                .map_err(failed)?;
            let mut all = Vec::new();
            while let Some(e) = stream.next().await.map_err(failed)? {
                if all.len() == most {
                    return Err(Error::TooMany(most));
                }
                all.push(Entry::read(&SearchEntry::construct(e), now())?);
            }
            // Half a list would sign out everybody who is not on it.
            stream.finish().await.success().map_err(failed)?;
            Ok(all)
        };
        tokio::time::timeout(MEMBERS, read)
            .await
            .map_err(|_| Error::Unreachable("It took too long to answer.".to_owned()))?
    }

    /// When the domain locks an account.
    pub async fn lockout(&mut self) -> Result<Lockout, Error> {
        let base = self.base.clone();
        let found = self
            .search(
                &base,
                Scope::Base,
                "(objectClass=*)",
                &["lockoutThreshold", "lockOutObservationWindow"],
                1,
            )
            .await?;
        let number = |what| {
            found
                .first()
                .and_then(|e| text(e, what))
                .and_then(|v| v.parse::<i64>().ok())
                .unwrap_or(0)
        };
        Ok(Lockout {
            after: i32::try_from(number("lockoutThreshold")).unwrap_or(0),
            // Written as a negative number of 100 ns steps.
            window_seconds: number("lockOutObservationWindow").saturating_abs() / 10_000_000,
        })
    }

    /// Whether the account that looks people up is a domain administrator,
    /// which it does not have to be.
    pub async fn account_is_admin(&mut self, account: &str) -> Result<bool, Error> {
        let Some(me) = self.person(account).await? else {
            return Ok(false);
        };
        let Some(admins) = me.sid.sibling(512) else {
            return Ok(false);
        };
        match self.by_sid(&admins).await? {
            Some(group) => self.is_in(&me, &group).await,
            None => Ok(false),
        }
    }

    async fn by_sid(&mut self, sid: &Sid) -> Result<Option<Entry>, Error> {
        let found = self
            .search(
                &format!("<SID={sid}>"),
                Scope::Base,
                "(objectClass=*)",
                ATTRIBUTES,
                1,
            )
            .await?;
        found.first().map(|e| Entry::read(e, now())).transpose()
    }

    /// Says goodbye.
    pub async fn close(mut self) {
        let _ = self.ldap.unbind().await;
    }
}

/// Being in a group, or having it as the primary group, which `memberOf`
/// does not tell.
fn in_group(group: &Entry) -> Result<String, Error> {
    let rid = group
        .sid
        .rid()
        .filter(|_| group.kind == Kind::Group)
        .ok_or_else(|| Error::Answer(format!("{} is not a group.", group.name)))?;
    Ok(format!(
        "(|({IN_CHAIN}={})(primaryGroupID={rid}))",
        ldap_escape(group.dn.as_str())
    ))
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

/// `DC=example,DC=org` is `example.org`.
fn domain_of(base: &str) -> String {
    base.split(',')
        .filter_map(|p| p.trim().split_once('='))
        .filter(|(k, _)| k.eq_ignore_ascii_case("dc"))
        .map(|(_, v)| v)
        .collect::<Vec<_>>()
        .join(".")
}

/// A short name alone is not taken at a sign-in over LDAP.
fn full_account(account: &str, base: &str) -> String {
    let account = account.trim();
    if account.contains(['@', '\\', '=']) {
        account.to_owned()
    } else {
        format!("{account}@{}", domain_of(base))
    }
}

/// The number after `data` in `80090308: LdapErr: DSID-..., comment:
/// AcceptSecurityContext error, data 52e, v4563`.
fn sub_error(text: &str) -> Option<&str> {
    let (_, rest) = text.split_once("data ")?;
    rest.split(|c: char| !c.is_ascii_hexdigit()).next()
}

fn why_refused(text: &str) -> &'static str {
    match sub_error(text) {
        Some("532" | "773") => "its password has expired and must be changed.",
        Some("533") => "it is turned off.",
        Some("701") => "it has expired.",
        Some("775") => "it is locked after too many wrong passwords.",
        Some("530" | "531") => "it may not sign in at this hour or from here.",
        _ => "wrong name or password.",
    }
}

fn failed(e: LdapError) -> Error {
    match e {
        LdapError::Timeout { .. } => Error::Unreachable("It did not answer in time.".to_owned()),
        LdapError::Io { source } => Error::Unreachable(match source.kind() {
            std::io::ErrorKind::ConnectionRefused => {
                "It refused the connection. Is LDAPS (port 636) on? A domain controller needs a certificate for it."
                    .to_owned()
            }
            _ if source.to_string().contains("lookup") => "Its name was not found in DNS.".to_owned(),
            _ => format!("The connection failed: {source}."),
        }),
        LdapError::LdapResult { result } => {
            Error::Answer(format!("Active Directory refused a question (error {}).", result.rc))
        }
        other => Error::Unreachable(format!("The connection failed: {other}.")),
    }
}

impl OutOfUse {
    /// Why, for the person it is about.
    pub fn reason(self) -> &'static str {
        match self {
            Self::Disabled => "Turned off in Active Directory",
            Self::Expired => "Expired in Active Directory",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert_eq!(
            full_account("svc-sentinel", "DC=example,DC=org"),
            "svc-sentinel@example.org"
        );
        for whole in ["svc@example.org", r"EXAMPLE\svc", "CN=svc,DC=example,DC=org"] {
            assert_eq!(full_account(whole, "DC=example,DC=org"), whole);
        }
    }

    #[test]
    fn why_a_password_was_refused() {
        let text = "80090308: LdapErr: DSID-0C090439, comment: AcceptSecurityContext error, data 773, v4563";
        assert_eq!(sub_error(text), Some("773"));
        assert_eq!(sub_error("something else"), None);
    }

    #[test]
    fn nothing_without_an_account() {
        let config = |account: &str, password: &str| Config {
            servers: vec!["dc01.example.org".to_owned()],
            account: account.to_owned(),
            password: password.to_owned().into(),
            ca: None,
        };
        assert!(Directory::new(config("svc", "")).is_err());
        assert!(Directory::new(config(" ", "x")).is_err());
        assert!(Directory::new(config("svc", "x")).is_ok());
    }
}
