//! People and groups as the directory describes them.

use std::fmt;

use ldap3::SearchEntry;
use uuid::Uuid;

use crate::Error;

/// What is asked about every person and group.
pub(crate) const ATTRIBUTES: &[&str] = &[
    "objectClass",
    "objectGUID",
    "objectSid",
    "sAMAccountName",
    "userPrincipalName",
    "displayName",
    "cn",
    "mail",
    "userAccountControl",
    "accountExpires",
];

/// `userAccountControl`: turned off.
const DISABLED: u32 = 0x2;
/// 1601 to 1970, in the 100 ns steps of `accountExpires`.
const EPOCH: i64 = 116_444_736_000_000_000;

/// A security identifier, such as `S-1-5-21-1-2-3-512`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Sid(String);

impl Sid {
    /// From the bytes of `objectSid`.
    pub fn from_bytes(b: &[u8]) -> Option<Self> {
        let (&[revision, count, ref authority @ ..], rest) = b.split_first_chunk::<8>()?;
        if revision != 1 || rest.len() != usize::from(count) * 4 {
            return None;
        }
        let authority = authority.iter().fold(0u64, |n, b| n << 8 | u64::from(*b));
        let mut text = format!("S-1-{authority}");
        for part in rest.as_chunks::<4>().0 {
            let n = u32::from_le_bytes(*part);
            text.push_str(&format!("-{n}"));
        }
        Some(Self(text))
    }

    /// The text form.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The last number: which one of its domain.
    pub fn rid(&self) -> Option<u32> {
        self.0.rsplit('-').next()?.parse().ok()
    }

    /// One of the groups every Windows has (`BUILTIN\...`).
    fn is_builtin(&self) -> bool {
        self.0.starts_with("S-1-5-32-")
    }

    /// Another one of the same domain.
    pub(crate) fn sibling(&self, rid: u32) -> Option<Self> {
        let (domain, _) = self.0.rsplit_once('-')?;
        Some(Self(format!("{domain}-{rid}")))
    }
}

impl fmt::Display for Sid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A person or a group.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A group.
    Group,
    /// Somebody's account.
    Person,
}

/// Why an account cannot be used at the moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutOfUse {
    /// Turned off.
    Disabled,
    /// Its last day is over.
    Expired,
}

/// Someone or a group in the directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Which of the two.
    pub kind: Kind,
    /// Never changes and is never used again, unlike every name.
    pub guid: Uuid,
    /// What Windows knows it by.
    pub sid: Sid,
    /// Where it is now. Changes when it is moved or renamed.
    pub dn: String,
    /// The Windows name (`sAMAccountName`).
    pub account: String,
    /// The long sign-in name, such as `alex@example.org`.
    pub principal: Option<String>,
    /// The name for people.
    pub name: String,
    /// Email.
    pub email: Option<String>,
    /// Why it cannot be used.
    pub out_of_use: Option<OutOfUse>,
}

impl Entry {
    pub(crate) fn read(e: &SearchEntry, now: i64) -> Result<Self, Error> {
        let what = |what: &str| Error::Answer(format!("Active Directory gave no {what} for {}.", e.dn));
        let guid = bytes(e, "objectGUID")
            .and_then(|b| <[u8; 16]>::try_from(b).ok())
            .map(Uuid::from_bytes_le)
            .ok_or_else(|| what("objectGUID"))?;
        let sid = bytes(e, "objectSid")
            .and_then(Sid::from_bytes)
            .ok_or_else(|| what("objectSid"))?;
        let account = text(e, "sAMAccountName").ok_or_else(|| what("sAMAccountName"))?;
        let group = values(e, "objectClass").any(|c| c.eq_ignore_ascii_case("group"));
        let name = if group { None } else { text(e, "displayName") };
        // Without this value nobody can say that the account may be used.
        let out_of_use = if group {
            None
        } else {
            let control: i64 = text(e, "userAccountControl")
                .and_then(|v| v.parse().ok())
                .ok_or_else(|| what("userAccountControl"))?;
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let control = control as u32;
            if control & DISABLED != 0 {
                Some(OutOfUse::Disabled)
            } else if text(e, "accountExpires")
                .and_then(|v| v.parse().ok())
                .is_some_and(|at| expired(at, now))
            {
                Some(OutOfUse::Expired)
            } else {
                None
            }
        };
        Ok(Self {
            kind: if group { Kind::Group } else { Kind::Person },
            guid,
            sid,
            dn: e.dn.clone(),
            principal: text(e, "userPrincipalName"),
            name: name.or_else(|| text(e, "cn")).unwrap_or_else(|| account.clone()),
            account,
            email: text(e, "mail"),
            out_of_use,
        })
    }

    /// Why this group must not give anyone access to Sentinel: groups with
    /// power over Windows, and those everybody is in.
    pub fn refused(&self) -> Option<&'static str> {
        if self.kind != Kind::Group {
            return None;
        }
        match self.sid.rid() {
            _ if self.sid.is_builtin() => {
                Some("A group that is built into Windows cannot be used here. Make a group for Sentinel.")
            }
            // Domain, Schema and Enterprise Admins, Cert Publishers, domain
            // controllers, Group Policy Creator Owners, (Enterprise) Key Admins.
            Some(498 | 512 | 516..=522 | 526 | 527) => {
                Some("A built-in administrator group cannot be used here. Make a group for Sentinel.")
            }
            Some(513..=515) => Some("Everybody is in this group. Make a group for Sentinel."),
            _ => None,
        }
    }

    /// The folders it is in, outermost first: `example.org / Staff / IT`.
    pub fn place(&self) -> String {
        let mut domain = Vec::new();
        let mut folders = Vec::new();
        for part in split_dn(&self.dn).into_iter().skip(1) {
            match part.split_once('=') {
                Some((k, v)) if k.eq_ignore_ascii_case("dc") => domain.push(v.to_owned()),
                Some((_, v)) => folders.push(v.replace('\\', "")),
                None => {}
            }
        }
        folders.push(domain.join("."));
        folders.reverse();
        folders.join(" / ")
    }
}

/// `accountExpires` in 100 ns since 1601; 0 and the largest number: never.
fn expired(at: i64, now: i64) -> bool {
    at != 0 && at != i64::MAX && (at - EPOCH) / 10_000_000 <= now
}

/// The parts of a distinguished name; `\,` does not end one.
fn split_dn(dn: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut from = 0;
    let mut escaped = false;
    for (i, c) in dn.char_indices() {
        if escaped {
            escaped = false;
        } else if c == '\\' {
            escaped = true;
        } else if c == ',' {
            parts.push(&dn[from..i]);
            from = i + 1;
        }
    }
    parts.push(&dn[from..]);
    parts
}

fn values<'a>(e: &'a SearchEntry, name: &str) -> impl Iterator<Item = &'a str> {
    e.attrs
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map_or(&[][..], |(_, v)| v)
        .iter()
        .map(String::as_str)
}

/// The first value, trimmed, if it says something.
pub(crate) fn text(e: &SearchEntry, name: &str) -> Option<String> {
    values(e, name)
        .map(|v| {
            v.chars()
                .filter(|c| !c.is_control())
                .collect::<String>()
                .trim()
                .to_owned()
        })
        .find(|v| !v.is_empty())
}

/// Bytes that happen to be text come as text.
fn bytes<'a>(e: &'a SearchEntry, name: &str) -> Option<&'a [u8]> {
    e.bin_attrs
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .and_then(|(_, v)| v.first())
        .map(Vec::as_slice)
        .or_else(|| values(e, name).next().map(str::as_bytes))
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    fn sid(rid: u32) -> Vec<u8> {
        let mut b = vec![1, 5, 0, 0, 0, 0, 0, 5];
        for n in [21, 1, 2, 3, rid] {
            b.extend(n.to_le_bytes());
        }
        b
    }

    fn entry(class: &str, more: &[(&str, &str)], rid: u32) -> SearchEntry {
        let mut attrs = HashMap::from([
            ("objectClass".to_owned(), vec!["top".to_owned(), class.to_owned()]),
            ("sAMAccountName".to_owned(), vec!["amorgan".to_owned()]),
            // Sixteen bytes that are text.
            ("objectGUID".to_owned(), vec!["0123456789abcdef".to_owned()]),
        ]);
        for (k, v) in more {
            attrs.insert((*k).to_owned(), vec![(*v).to_owned()]);
        }
        SearchEntry {
            dn: r"CN=Morgan\, Alex,OU=IT,OU=Staff,DC=example,DC=org".to_owned(),
            attrs,
            bin_attrs: HashMap::from([("objectSid".to_owned(), vec![sid(rid)])]),
        }
    }

    #[test]
    fn reads_a_person() {
        let e = entry(
            "user",
            &[
                ("userAccountControl", "512"),
                ("displayName", " Alex Morgan "),
                ("mail", ""),
            ],
            1104,
        );
        let p = Entry::read(&e, 0).expect("a person");
        assert_eq!(
            (p.kind, p.name.as_str(), p.email.as_deref()),
            (Kind::Person, "Alex Morgan", None)
        );
        assert_eq!(p.sid.as_str(), "S-1-5-21-1-2-3-1104");
        assert_eq!(p.guid.to_string(), "33323130-3534-3736-3839-616263646566");
        assert_eq!(p.out_of_use, None);
        assert_eq!(p.refused(), None);
    }

    #[test]
    fn an_account_out_of_use() {
        let state =
            |more: &[(&str, &str)], now| Entry::read(&entry("user", more, 1104), now).map(|p| p.out_of_use);
        assert_eq!(
            state(&[("userAccountControl", "514")], 0),
            Ok(Some(OutOfUse::Disabled))
        );
        // 2026-01-01.
        let expires = ("accountExpires", "134116992000000000");
        assert_eq!(
            state(&[("userAccountControl", "512"), expires], 1_767_225_599),
            Ok(None)
        );
        assert_eq!(
            state(&[("userAccountControl", "512"), expires], 1_767_225_600),
            Ok(Some(OutOfUse::Expired))
        );
        for never in ["0", "9223372036854775807"] {
            assert_eq!(
                state(
                    &[("userAccountControl", "512"), ("accountExpires", never)],
                    i64::MAX / 100
                ),
                Ok(None)
            );
        }
        // Not allowed to read it: nobody gets in on a guess.
        assert!(state(&[], 0).is_err());
    }

    #[test]
    fn built_in_groups_are_refused() {
        let group = |rid| Entry::read(&entry("group", &[], rid), 0).expect("a group");
        for rid in [512, 518, 519, 513, 515] {
            assert!(group(rid).refused().is_some(), "{rid}");
        }
        assert_eq!(group(1105).refused(), None);
        let mut builtin = group(1105);
        builtin.sid = Sid("S-1-5-32-544".to_owned());
        assert!(builtin.refused().is_some());
        assert_eq!(group(1105).place(), "example.org / Staff / IT");
    }

    #[test]
    fn a_sid_that_is_cut_off() {
        assert_eq!(Sid::from_bytes(&sid(1)[..20]), None);
        assert_eq!(Sid::from_bytes(&[]), None);
    }
}
