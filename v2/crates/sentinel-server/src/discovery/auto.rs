//! Rules that add found devices by themselves (phase 4, E5). They look at
//! what a scan found when it is done, add no more than their limit, and say
//! what they did. Developer notes: `v2/docs/dev/discovery.md`.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::net::Ipv4Addr;

use sentinel_store::audit::{Actor, Origin};
use sentinel_store::auto_add::{self as store, Rule, RuleFields};
use sentinel_store::discovery::{self, Row, Run, Which};
use sentinel_store::{StoreError, users};
use sqlx::PgConnection;

use super::inbox::{Wish, as_host, folder_of, name_of, shared};
use super::ranges::Ranges;
use super::{Scanner, now};
use crate::access::{Access, Permission};
use crate::alerts::actions::glob;
use crate::alerts::{server_name, text_setting};
use crate::connections::maker::maker;
use crate::hosts::{HostError, Hosts};
use crate::mail::Email;
use crate::services::{ServiceKind, Services};

/// What a limit counts, in seconds.
pub const DAY: i64 = 86_400;
/// Hosts named in an email; the page has all of them.
const NAMED: usize = 50;

/// A rule, ready to compare devices with.
#[derive(Debug)]
pub struct Match<'a> {
    fields: &'a RuleFields,
    ranges: Option<Ranges>,
}

impl<'a> Match<'a> {
    /// `None` for one that nothing can match: its ranges are not valid (any
    /// more), or it asks for nothing.
    pub fn new(fields: &'a RuleFields) -> Option<Self> {
        let ranges = if fields.ranges.is_empty() {
            None
        } else {
            Some(Ranges::read(&fields.ranges, &[]).ok()?)
        };
        let any = ranges.is_some() || !fields.maker.is_empty() || !fields.name_like.is_empty();
        any.then_some(Self { fields, ranges })
    }

    /// Whether a device has everything that the rule asks for.
    pub fn holds(&self, r: &Row) -> bool {
        let f = &r.found;
        let here = |ranges: &Ranges| {
            let a: Result<Ipv4Addr, _> = f.is.address.parse();
            a.is_ok_and(|a| ranges.contains(a))
        };
        let part = self.fields.maker.to_lowercase();
        let made = || {
            let card = f.is.mac.as_deref().and_then(maker);
            [f.facts.get("vendor").map(String::as_str), card]
                .into_iter()
                .flatten()
                .any(|m| m.to_lowercase().contains(&part))
        };
        let called = || {
            let name = name_of(f);
            [Some(name.as_str()), f.dns.as_deref()]
                .into_iter()
                .flatten()
                .any(|n| glob(&self.fields.name_like, n))
        };
        self.ranges.as_ref().is_none_or(here)
            && (part.is_empty() || made())
            && (self.fields.name_like.is_empty() || called())
    }
}

/// What a rule did after a scan.
#[derive(Debug, Default)]
struct Did {
    added: Vec<String>,
    not: Vec<String>,
}

fn why(e: &HostError) -> String {
    match e {
        HostError::Services(fields) => fields.values().cloned().collect::<Vec<_>>().join(" "),
        HostError::Store(_) => "The database refused it. The log of the server says why.".to_owned(),
        e => e.to_string(),
    }
}

impl Scanner {
    /// Adds what a run found and a rule matches. What cannot be added stays
    /// in the inbox, with the reason.
    pub(super) async fn add_matches(&self, run: &Run) -> Result<(), StoreError> {
        let mut conn = self.store.pool().acquire().await?;
        let rules = store::rules(&mut conn).await?;
        let ready: Vec<(&Rule, Match<'_>)> = rules
            .iter()
            .filter(|r| r.fields.enabled)
            .filter_map(|r| Some((r, Match::new(&r.fields)?)))
            .collect();
        let open = Which {
            open: true,
            ..Which::default()
        };
        let mut rows = discovery::found(&mut conn, &open).await?;
        let begun = run.started_at.unwrap_or(run.queued_at);
        rows.retain(|r| r.ignored_at.is_none() && r.scan_id == Some(run.scan_id) && r.last_seen >= begun);
        let shared = shared(&mut conn).await?;
        let unwanted = store::unwanted(&mut conn).await?;
        let mut counts = store::counts(&mut conn, now() - DAY).await?;
        let mut did: BTreeMap<i64, Did> = BTreeMap::new();
        for r in &rows {
            let Some((rule, _)) = ready.iter().find(|(_, m)| m.holds(r)) else {
                store::not_added(&mut conn, r.id, None).await?;
                continue;
            };
            let of = did.entry(rule.id).or_default();
            let n = counts.entry(rule.id).or_default();
            let what = format!("{} ({})", name_of(&r.found), r.found.is.address);
            let done = if unwanted.contains(&r.found.is.address) {
                Err("Someone deleted a host that was added at this address.".to_owned())
            } else if *n >= i64::from(rule.fields.daily_limit) {
                Err(format!(
                    "Its limit of {} in 24 hours is reached.",
                    rule.fields.daily_limit
                ))
            } else {
                self.add_one(rule, r, &shared).await
            };
            match done {
                Ok(()) => {
                    *n += 1;
                    of.added.push(what);
                }
                Err(e) => {
                    let e = format!("“{}” did not add it: {e}", rule.fields.name);
                    store::not_added(&mut conn, r.id, Some(&e)).await?;
                    of.not.push(what);
                }
            }
        }
        for (rule, _) in &ready {
            let Some(did) = did.get(&rule.id).filter(|d| !d.added.is_empty()) else {
                continue;
            };
            tracing::info!(rule = rule.id, hosts = did.added.len(), "a rule added hosts");
            if let Some(user) = rule.fields.tell_user_id {
                self.tell(&mut conn, user, rule, did).await?;
            }
        }
        Ok(())
    }

    async fn add_one(
        &self,
        rule: &Rule,
        r: &Row,
        shared: &std::collections::BTreeSet<String>,
    ) -> Result<(), String> {
        let (host, services) = as_host(r, Wish::default(), shared)?;
        let maker = Services::new(self.store.clone(), self.keys.clone());
        let hosts = Hosts::new(self.store.clone());
        let reads = services.iter().any(|s| s.kind == ServiceKind::Snmp);
        let credential = r.found.credential_id.filter(|_| reads);
        let folder = rule.fields.folder_id.unwrap_or_else(|| folder_of(r));
        let actor = Actor::system(&format!("rule “{}”", rule.fields.name));
        let done: Result<(), HostError> = async {
            let mut tx = self.store.pool().begin().await?;
            let (made, _) = hosts
                .create_with_services_in(
                    &mut tx,
                    &Access::system(),
                    folder,
                    &host,
                    ((&maker, &services), credential),
                    (&actor, &Origin::default()),
                )
                .await?;
            store::note(&mut tx, rule, (made.id, &made.name), &r.found.is.address, now()).await?;
            discovery::forget(&mut tx, &[r.id]).await?;
            tx.commit().await?;
            Ok(())
        }
        .await;
        done.map_err(|e| {
            if let HostError::Store(e) = &e {
                tracing::error!(rule = rule.id, error = %e, "a rule could not add a host");
            }
            why(&e)
        })
    }

    /// An email to who asked for it, as long as they may see every site.
    async fn tell(
        &self,
        conn: &mut PgConnection,
        user: i64,
        rule: &Rule,
        did: &Did,
    ) -> Result<(), StoreError> {
        let Some((settings, mailer)) = &self.mail else {
            return Ok(());
        };
        let Some(to) = users::get(conn, user).await?.filter(|u| !u.disabled) else {
            return Ok(());
        };
        let access = Access::read(conn, user).await?;
        let Some(to) = to
            .email
            .filter(|_| access.can_everywhere(Permission::InventoryEdit) && access.scope.is_all())
        else {
            return Ok(());
        };
        let from = server_name(settings).await;
        let url = text_setting(settings, "general.external_url").await;
        let email = Email {
            to,
            subject: subject(&from, did.added.len()),
            body: body(&rule.fields.name, did, url.as_deref()),
            html: None,
            attachments: Vec::new(),
        };
        if let Err(e) = mailer.send(settings, email).await {
            tracing::warn!(rule = rule.id, error = %e, "the email about added hosts was not sent");
        }
        Ok(())
    }
}

fn subject(from: &str, n: usize) -> String {
    format!("[{from}] {n} new {} added", if n == 1 { "host" } else { "hosts" })
}

fn body(rule: &str, did: &Did, url: Option<&str>) -> String {
    let mut out = format!("The rule “{rule}” added:\n\n");
    let list = |all: &[String], out: &mut String| {
        for one in all.iter().take(NAMED) {
            let _ = writeln!(out, "- {one}");
        }
        if all.len() > NAMED {
            let _ = writeln!(out, "- and {} more", all.len() - NAMED);
        }
    };
    list(&did.added, &mut out);
    if !did.not.is_empty() {
        out.push_str("\nIt matches these too, but they wait in the inbox, with the reason:\n\n");
        list(&did.not, &mut out);
    }
    if let Some(url) = url {
        let _ = write!(
            out,
            "\n{}/config/discovery?tab=added\n",
            url.trim_end_matches('/')
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use sentinel_store::discovery::{Found, Identity};

    use super::*;

    fn row(address: &str, dns: Option<&str>, vendor: Option<&str>, mac: Option<&str>) -> Row {
        Row {
            id: 1,
            found: Found {
                is: Identity {
                    address: address.to_owned(),
                    mac: mac.map(str::to_owned),
                    ..Identity::default()
                },
                dns: dns.map(str::to_owned),
                facts: vendor
                    .map(|v| ("vendor".to_owned(), v.to_owned()))
                    .into_iter()
                    .collect(),
                ..Found::default()
            },
            scan_id: None,
            first_seen: 0,
            last_seen: 0,
            ignored_at: None,
            ignored_by: String::new(),
            ignored_why: String::new(),
            not_added: None,
        }
    }

    fn rule(ranges: &[&str], maker: &str, name_like: &str) -> RuleFields {
        RuleFields {
            ranges: ranges.iter().map(|r| (*r).to_owned()).collect(),
            maker: maker.to_owned(),
            name_like: name_like.to_owned(),
            ..RuleFields::default()
        }
    }

    #[test]
    fn everything_a_rule_asks_for_must_hold() {
        let sw = row(
            "10.20.40.14",
            Some("annex-acc-04.example.org"),
            Some("Cisco"),
            None,
        );
        let holds = |f: &RuleFields, r: &Row| Match::new(f).is_some_and(|m| m.holds(r));
        assert!(holds(&rule(&["10.20.40.0/24"], "", ""), &sw));
        assert!(holds(&rule(&["10.20.40.0/24"], "cisco", "ANNEX-*"), &sw));
        assert!(holds(&rule(&[], "", "*.example.org"), &sw));
        assert!(!holds(&rule(&["10.20.41.0/24"], "cisco", ""), &sw));
        assert!(!holds(&rule(&[], "eaton", "annex-*"), &sw));
        assert!(!holds(&rule(&[], "", "annex"), &sw), "the whole name");
        // Its network card says who made it, too.
        let quiet = row("10.20.10.88", None, None, Some("00:00:0c:00:00:01"));
        assert!(holds(&rule(&[], "Cisco", ""), &quiet));
        assert!(!holds(&rule(&[], "Cisco", "annex-*"), &quiet));
        // One that asks for nothing, or nonsense, adds nothing.
        assert!(!holds(&rule(&[], "", ""), &sw));
        assert!(!holds(&rule(&["here"], "", ""), &sw));
    }

    #[test]
    fn the_email_says_what_was_added_and_what_waits() {
        let did = Did {
            added: (1..=52).map(|n| format!("sw-{n:02} (10.20.0.{n})")).collect(),
            not: vec!["sw-99 (10.20.0.99)".to_owned()],
        };
        let text = body("Annex", &did, Some("https://monitor.example.org/"));
        assert!(text.contains("- sw-50 (10.20.0.50)\n- and 2 more\n"), "{text}");
        assert!(
            text.contains("wait in the inbox, with the reason:\n\n- sw-99"),
            "{text}"
        );
        assert!(text.ends_with("https://monitor.example.org/config/discovery?tab=added\n"));
        assert_eq!(subject("Sentinel", 1), "[Sentinel] 1 new host added");
    }
}
