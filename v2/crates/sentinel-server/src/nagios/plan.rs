//! What an import does: from the files, the person's choices and what is in
//! Sentinel already. No database and no changes here.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::net::IpAddr;
use std::sync::Arc;

use sentinel_mibs::Mibs;
use sentinel_nagios::{Config, Host, Service, split};
use sentinel_store::nagios::{KnownHost, KnownService, Person};
use serde::{Deserialize, Serialize};
use serde_json::json;
use utoipa::ToSchema;

use super::checks::{self, Becomes, Target, Waits};
use crate::hosts::{self, CheckMode, HostInput, Link};
use crate::services::{SecretChanges, ServiceInput, ServiceKind};
use crate::time_periods::{self, Day, Hours, Special, TimePeriodInput};

/// Most parents of a host and dependencies of a service.
const MAX_LINKS: usize = 20;

/// One of Nagios's files.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ImportFile {
    /// Name, for messages.
    pub name: String,
    /// Its text.
    pub text: String,
}

/// What the person chose.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct Choices {
    /// Folder for hosts no host group places elsewhere.
    pub folder_id: i64,
    /// Folder by Nagios host group. A host in several takes the first, by
    /// name.
    #[serde(default)]
    pub folders: BTreeMap<String, i64>,
    /// Hosts to leave out, by their name in Nagios.
    #[serde(default)]
    pub without: BTreeSet<String>,
    /// Leave hosts that are in Sentinel already as they are, instead of
    /// adding the checks they lack.
    #[serde(default)]
    pub leave_existing: bool,
    /// Keep Nagios's check intervals of hosts, instead of the folder's.
    #[serde(default)]
    pub intervals: bool,
    /// By Nagios command; those left out are `auto`.
    #[serde(default)]
    pub commands: BTreeMap<String, CommandChoice>,
    /// Account by Nagios contact; null for nobody. Those left out are
    /// matched by email, then by sign-in name.
    #[serde(default)]
    pub people: BTreeMap<String, Option<i64>>,
    /// Make the host groups.
    #[serde(default = "yes")]
    pub host_groups: bool,
    /// Make user groups of contact groups.
    #[serde(default = "yes")]
    pub user_groups: bool,
    /// Make the time periods.
    #[serde(default = "yes")]
    pub time_periods: bool,
}

const fn yes() -> bool {
    true
}

/// What to do with the checks of a command.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum CommandChoice {
    /// Sentinel's own check where there is one; the others are left out.
    #[default]
    Auto,
    /// Leave them all out.
    Skip,
    /// Push checks for those Sentinel cannot do itself: something else has
    /// to report in.
    Push,
}

/// An import to look at.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[schema(as = NagiosImportRequest)]
pub struct ImportRequest {
    /// Nagios's files: `objects.cache` alone, or the configuration files.
    pub files: Vec<ImportFile>,
    /// Choices.
    pub choices: Choices,
}

/// What an import does, or did.
#[derive(Debug, Clone, Default, Serialize, ToSchema)]
pub struct PlanView {
    /// Identifies this plan; send it back to do exactly this.
    pub preview_id: String,
    /// True once it is done.
    pub applied: bool,
    /// How much.
    pub counts: Counts,
    /// Hosts, by name.
    pub hosts: Vec<HostPlan>,
    /// The commands their checks use, by name.
    pub commands: Vec<CommandPlan>,
    /// Host groups, by name.
    pub host_groups: Vec<GroupPlan>,
    /// Contact groups, by name.
    pub user_groups: Vec<UserGroupPlan>,
    /// Contacts, by name.
    pub contacts: Vec<ContactPlan>,
    /// Time periods, by name.
    pub time_periods: Vec<PeriodPlan>,
    /// What could not be read.
    pub warnings: Vec<WarningView>,
    /// How many definitions of other kinds were in the files.
    #[schema(value_type = Object)]
    pub others: BTreeMap<String, usize>,
}

/// Totals.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, ToSchema)]
pub struct Counts {
    /// New hosts.
    pub hosts_new: usize,
    /// Hosts that are here already.
    pub hosts_existing: usize,
    /// Hosts left out.
    pub hosts_out: usize,
    /// New services.
    pub services_new: usize,
    /// Services that are here already.
    pub services_existing: usize,
    /// Checks Sentinel cannot do yet.
    pub services_waiting: usize,
    /// Checks left out for another reason.
    pub services_out: usize,
}

/// What becomes of something.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// It is made.
    New,
    /// It is here already.
    Existing,
    /// Sentinel cannot do it yet.
    Waiting,
    /// It is left out.
    #[default]
    Out,
}

/// What a check waits for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum WaitsFor {
    /// Checks of network devices over SNMP.
    Snmp,
    /// The agent on servers.
    Agent,
    /// Someone to say what reports in.
    Reports,
}

/// A host.
#[derive(Debug, Clone, Default, Serialize, ToSchema)]
pub struct HostPlan {
    /// Its name.
    pub name: String,
    /// What becomes of it.
    pub outcome: Outcome,
    /// The host in Sentinel, when it is here already or was made.
    pub host_id: Option<i64>,
    /// Address or DNS name.
    pub address: String,
    /// How Sentinel sees whether it is up.
    pub check: Option<CheckMode>,
    /// Port, for TCP.
    pub check_port: Option<u16>,
    /// Folder of a new host.
    pub folder_id: Option<i64>,
    /// The hosts it is reached through.
    pub parents: Vec<String>,
    /// Alerts about it stay off, as in Nagios.
    pub alerts_off: bool,
    /// Worth knowing.
    pub notes: Vec<String>,
    /// Its services, by name.
    pub services: Vec<ServicePlan>,
    /// Inputs for the import.
    #[serde(skip)]
    pub(crate) make: Option<Box<NewHost>>,
}

/// A new host as it is made.
#[derive(Debug, Clone, Default)]
pub(crate) struct NewHost {
    pub input: HostInput,
    pub settings: Vec<(&'static str, u64)>,
}

/// A service.
#[derive(Debug, Clone, Default, Serialize, ToSchema)]
pub struct ServicePlan {
    /// Its name.
    pub name: String,
    /// The Nagios command; what it was given is not shown, since that may
    /// hold passwords.
    pub command: String,
    /// What becomes of it.
    pub outcome: Outcome,
    /// What waits.
    pub waits_for: Option<WaitsFor>,
    /// The kind of check.
    pub kind: Option<ServiceKind>,
    /// Worth knowing, or why it is left out.
    pub notes: Vec<String>,
    /// Services it depends on: `host / service`.
    pub depends_on: Vec<String>,
    /// Inputs for the import.
    #[serde(skip)]
    pub(crate) make: Option<Box<ServiceInput>>,
    /// The service that is here already.
    #[serde(skip)]
    pub(crate) id: Option<i64>,
    /// [`ServicePlan::depends_on`] as pairs.
    #[serde(skip)]
    pub(crate) needs: Vec<(String, String)>,
}

/// The checks that use a command.
#[derive(Debug, Clone, Default, Serialize, ToSchema)]
pub struct CommandPlan {
    /// The command.
    pub name: String,
    /// What was chosen.
    pub choice: CommandChoice,
    /// The kinds of check they become.
    pub kinds: Vec<ServiceKind>,
    /// How many checks use it.
    pub checks: usize,
    /// How many of them come over, or are here already.
    pub over: usize,
    /// Why others do not, most frequent first.
    pub reasons: Vec<Reason>,
}

/// Why checks do not come over.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct Reason {
    /// What waits; null when it is `text`.
    pub waits_for: Option<WaitsFor>,
    /// In words.
    pub text: String,
    /// How many.
    pub checks: usize,
}

/// A host group.
#[derive(Debug, Clone, Default, Serialize, ToSchema)]
pub struct GroupPlan {
    /// Its name.
    pub name: String,
    /// What it stands for.
    pub description: String,
    /// What becomes of it.
    pub outcome: Outcome,
    /// How many of its hosts are in Sentinel afterwards.
    pub hosts: usize,
    /// The folder chosen for its hosts.
    pub folder_id: Option<i64>,
    #[serde(skip)]
    pub(crate) members: Vec<String>,
}

/// A contact group.
#[derive(Debug, Clone, Default, Serialize, ToSchema)]
pub struct UserGroupPlan {
    /// Its name.
    pub name: String,
    /// What it stands for.
    pub description: String,
    /// What becomes of it.
    pub outcome: Outcome,
    /// People in it who have an account.
    pub members: Vec<String>,
    /// Contacts in it who have none.
    pub missing: Vec<String>,
    #[serde(skip)]
    pub(crate) ids: Vec<i64>,
}

/// A contact.
#[derive(Debug, Clone, Default, Serialize, ToSchema)]
pub struct ContactPlan {
    /// Its name.
    pub name: String,
    /// Their name.
    pub alias: String,
    /// Email.
    pub email: String,
    /// Their account.
    pub user_id: Option<i64>,
}

/// A time period.
#[derive(Debug, Clone, Default, Serialize, ToSchema)]
pub struct PeriodPlan {
    /// Its name.
    pub name: String,
    /// What becomes of it.
    pub outcome: Outcome,
    /// What does not come along, or why it is left out.
    pub notes: Vec<String>,
    #[serde(skip)]
    pub(crate) make: Option<TimePeriodInput>,
}

/// Something that could not be read.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct WarningView {
    /// File.
    pub file: String,
    /// Line; 0 for the whole file.
    pub line: usize,
    /// What is wrong.
    pub text: String,
}

/// What is in Sentinel already.
#[derive(Debug, Clone, Default)]
pub struct World {
    /// Hosts.
    pub hosts: Vec<KnownHost>,
    /// Services.
    pub services: Vec<KnownService>,
    /// Accounts.
    pub people: Vec<Person>,
    /// Names of host groups.
    pub host_groups: Vec<String>,
    /// Names of user groups.
    pub user_groups: Vec<String>,
    /// Names of time periods.
    pub time_periods: Vec<String>,
    /// Names of values, for checks over SNMP.
    pub mibs: Option<Arc<Mibs>>,
}

/// Without regard to case, as Sentinel's names are unique.
fn key(name: &str) -> String {
    name.trim().to_lowercase()
}

fn has(names: &[String], name: &str) -> bool {
    names.iter().any(|n| key(n) == key(name))
}

/// Works out the whole import.
pub fn plan(config: &Config, choices: &Choices, world: &World) -> PlanView {
    let folder_of = folders(config, choices);
    let mut hosts = hosts_of(config, choices, world, &folder_of);
    services_of(config, choices, world, &mut hosts);
    parents(config, &mut hosts);
    dependencies(config, &mut hosts);
    let contacts = contacts(config, choices, world);
    let mut view = PlanView {
        commands: commands(&hosts, choices),
        host_groups: host_groups(config, choices, world, &hosts),
        user_groups: user_groups(config, choices, world, &contacts),
        time_periods: periods(config, choices, world),
        contacts,
        warnings: config
            .warnings
            .iter()
            .map(|w| WarningView {
                file: w.file.clone(),
                line: w.line,
                text: w.text.clone(),
            })
            .collect(),
        others: config.others.clone(),
        ..PlanView::default()
    };
    for h in &hosts {
        match h.outcome {
            Outcome::New => view.counts.hosts_new += 1,
            Outcome::Existing => view.counts.hosts_existing += 1,
            Outcome::Waiting | Outcome::Out => view.counts.hosts_out += 1,
        }
        for s in &h.services {
            match s.outcome {
                Outcome::New => view.counts.services_new += 1,
                Outcome::Existing => view.counts.services_existing += 1,
                Outcome::Waiting => view.counts.services_waiting += 1,
                Outcome::Out => view.counts.services_out += 1,
            }
        }
    }
    view.hosts = hosts;
    view
}

/// The folder each host goes to when a host group says so.
fn folders<'a>(config: &'a Config, choices: &Choices) -> HashMap<&'a str, i64> {
    let mut out = HashMap::new();
    let mut groups: Vec<_> = config.host_groups.iter().collect();
    groups.sort_by_key(|g| key(&g.name));
    for g in groups {
        if let Some(folder) = choices.folders.get(&g.name) {
            for h in &g.hosts {
                out.entry(h.as_str()).or_insert(*folder);
            }
        }
    }
    out
}

fn hosts_of(
    config: &Config,
    choices: &Choices,
    world: &World,
    folder_of: &HashMap<&str, i64>,
) -> Vec<HostPlan> {
    let by_name: HashMap<String, &KnownHost> = world.hosts.iter().map(|h| (key(&h.name), h)).collect();
    // An address says which host it is only when one host here and one in
    // Nagios have it.
    let mut by_address: HashMap<&str, Vec<&KnownHost>> = HashMap::new();
    for h in &world.hosts {
        if let Some(a) = &h.address {
            by_address.entry(a).or_default().push(h);
        }
    }
    let mut asked: HashMap<&str, usize> = HashMap::new();
    for h in &config.hosts {
        *asked.entry(h.address.as_str()).or_default() += 1;
    }
    let mut taken = HashSet::new();
    let mut out: Vec<HostPlan> = config
        .hosts
        .iter()
        .map(|h| {
            let mut p = HostPlan {
                name: h.name.clone(),
                address: h.address.clone(),
                ..HostPlan::default()
            };
            if choices.without.contains(&h.name) {
                p.notes.push("You leave it out.".to_owned());
                return p;
            }
            if !taken.insert(key(&h.name)) {
                p.notes
                    .push("Another host in Nagios has this name in other capitals.".to_owned());
                return p;
            }
            let known = by_name.get(&key(&h.name)).copied().or_else(|| {
                let same = by_address.get(h.address.as_str())?;
                match same.as_slice() {
                    [one] if asked[h.address.as_str()] == 1 => Some(*one),
                    _ => None,
                }
            });
            if let Some(known) = known {
                p.outcome = Outcome::Existing;
                p.host_id = Some(known.id);
                if key(&known.name) != key(&h.name) {
                    p.notes.push(format!("It is {} in Sentinel.", known.name));
                }
                return p;
            }
            new_host(config, choices, world, h, folder_of, &mut p);
            p
        })
        .collect();
    out.sort_by_key(|h| key(&h.name));
    out
}

fn new_host(
    config: &Config,
    choices: &Choices,
    world: &World,
    h: &Host,
    folder_of: &HashMap<&str, i64>,
    p: &mut HostPlan,
) {
    let address = if h.address.is_empty() { &h.name } else { &h.address };
    p.address.clone_from(address);
    let ip = address.parse::<IpAddr>().ok();
    if ip.is_some_and(|ip| ip.is_loopback()) || key(address) == "localhost" {
        p.notes.push(
            "This is the Nagios server itself. To keep watching it, add it with its own address.".to_owned(),
        );
        return;
    }
    let mut input = HostInput {
        name: h.name.trim().to_owned(),
        ..HostInput::default()
    };
    if ip.is_some() {
        input.address = Some(address.clone());
    } else {
        input.dns_name = Some(address.clone());
    }
    let becomes = if h.active {
        let target = Target {
            host: h,
            service: None,
            commands: &config.commands,
            users: &config.users,
            mibs: world.mibs.as_deref(),
        };
        checks::check(&h.check_command, target)
    } else {
        Becomes::Nothing
    };
    input.check_mode = CheckMode::Icmp;
    match becomes {
        Becomes::Check(c) => {
            let port = c.params.get("port").and_then(serde_json::Value::as_u64);
            let port = match c.kind {
                ServiceKind::Http => c.params.get("url").and_then(|u| u.as_str()).and_then(port_of),
                ServiceKind::Tcp | ServiceKind::Tls => port.and_then(|p| u16::try_from(p).ok()),
                _ => None,
            };
            if let Some(port) = port {
                input.check_mode = CheckMode::Tcp;
                input.check_port = Some(port);
            } else if c.kind != ServiceKind::Icmp {
                p.notes.push(PINGS.to_owned());
            }
        }
        Becomes::Nothing => input.check_mode = CheckMode::None,
        Becomes::Later(_) | Becomes::No(_) => p.notes.push(PINGS.to_owned()),
    }
    let mut notes = Vec::new();
    if key(&h.alias) != key(&h.name) && !h.alias.is_empty() {
        notes.push(h.alias.clone());
    }
    if !h.notes.is_empty() && !h.notes.contains("$HOST") {
        notes.push(h.notes.clone());
    }
    input.notes = notes.join("\n\n");
    for url in &h.urls {
        let web = url.starts_with("http://") || url.starts_with("https://");
        if web && !url.contains('$') && input.links.iter().all(|l| l.url != *url) {
            let link = Link {
                title: "From Nagios".to_owned(),
                url: url.clone(),
            };
            let mut with = input.clone();
            with.links.push(link.clone());
            if hosts::problem(&with).is_none() {
                input.links.push(link);
            }
        }
    }
    if let Some(why) = hosts::problem(&input) {
        p.notes = vec![why];
        return;
    }
    let mut settings = Vec::new();
    if choices.intervals && input.check_mode != CheckMode::None {
        for (setting, minutes) in [
            ("check.interval_seconds", h.check_interval),
            ("check.retry_interval_seconds", h.retry_interval),
        ] {
            if let Some(m) = minutes.filter(|m| *m > 0.0) {
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let seconds = (m * 60.0).round().clamp(10.0, 86_400.0) as u64;
                settings.push((setting, seconds));
            }
        }
        if let Some(n) = h.max_attempts {
            settings.push(("check.max_attempts", u64::from(n.clamp(1, 10))));
        }
    }
    p.outcome = Outcome::New;
    p.check = Some(input.check_mode);
    p.check_port = input.check_port;
    p.folder_id = Some(
        folder_of
            .get(h.name.as_str())
            .copied()
            .unwrap_or(choices.folder_id),
    );
    p.alerts_off = !h.notifies;
    p.make = Some(Box::new(NewHost { input, settings }));
}

const PINGS: &str = "Nagios checked it in another way; Sentinel pings it.";

/// The port of a web address.
fn port_of(url: &str) -> Option<u16> {
    let url: url::Url = url.parse().ok()?;
    url.port_or_known_default()
}

fn services_of(config: &Config, choices: &Choices, world: &World, hosts: &mut [HostPlan]) {
    let mut here: HashMap<(i64, String), i64> = HashMap::new();
    for s in &world.services {
        here.insert((s.host_id, key(&s.name)), s.id);
    }
    let at: HashMap<String, usize> = hosts
        .iter()
        .enumerate()
        .map(|(n, h)| (h.name.clone(), n))
        .collect();
    let nagios: HashMap<&str, &Host> = config.hosts.iter().map(|h| (h.name.as_str(), h)).collect();
    let mut taken: HashSet<(usize, String)> = HashSet::new();
    for s in &config.services {
        let (Some(&n), Some(host)) = (at.get(&s.host), nagios.get(s.host.as_str())) else {
            continue;
        };
        let p = &mut hosts[n];
        let mut sp = ServicePlan {
            name: s.name.clone(),
            command: split(&s.check_command).0,
            ..ServicePlan::default()
        };
        if p.outcome == Outcome::Out {
            sp.notes.push("Its host is left out.".to_owned());
        } else if !taken.insert((n, key(&s.name))) {
            sp.notes
                .push("Another check of this host has this name in other capitals.".to_owned());
        } else if let Some(id) = p.host_id.and_then(|h| here.get(&(h, key(&s.name)))) {
            sp.outcome = Outcome::Existing;
            sp.id = Some(*id);
        } else if p.outcome == Outcome::Existing && choices.leave_existing {
            sp.notes.push("Its host stays as it is.".to_owned());
        } else {
            service(config, choices, world, host, s, &mut sp);
        }
        p.services.push(sp);
    }
    for h in hosts {
        h.services.sort_by_key(|s| key(&s.name));
    }
}

fn service(
    config: &Config,
    choices: &Choices,
    world: &World,
    host: &Host,
    s: &Service,
    sp: &mut ServicePlan,
) {
    let choice = choices.commands.get(&sp.command).copied().unwrap_or_default();
    if choice == CommandChoice::Skip {
        sp.notes.push("You leave this command out.".to_owned());
        return;
    }
    let becomes = if s.active {
        let target = Target {
            host,
            service: Some(s),
            commands: &config.commands,
            users: &config.users,
            mibs: world.mibs.as_deref(),
        };
        checks::check(&s.check_command, target)
    } else {
        Becomes::Later(Waits::Passive)
    };
    let (kind, params, secrets) = match becomes {
        Becomes::Check(c) => {
            sp.notes = c.notes;
            (c.kind, c.params, c.secrets)
        }
        _ if choice == CommandChoice::Push => {
            sp.notes
                .push("It waits for reports. Make an address for them on its page.".to_owned());
            (ServiceKind::Push, json!({}), SecretChanges::new())
        }
        Becomes::Later(w) => {
            sp.outcome = Outcome::Waiting;
            sp.waits_for = Some(match w {
                Waits::Snmp => WaitsFor::Snmp,
                Waits::Agent => WaitsFor::Agent,
                Waits::Passive => WaitsFor::Reports,
            });
            return;
        }
        Becomes::Nothing => {
            sp.notes.push("Nagios checks nothing here.".to_owned());
            return;
        }
        Becomes::No(why) => {
            sp.notes.push(why);
            return;
        }
    };
    let name = s.name.trim();
    if !(1..=128).contains(&name.chars().count()) || name.chars().any(char::is_control) {
        sp.notes = vec!["Its name is longer than 128 characters.".to_owned()];
        return;
    }
    if !s.notifies {
        sp.notes
            .push("Nagios sent no alerts about it; Sentinel does.".to_owned());
    }
    sp.outcome = Outcome::New;
    sp.kind = Some(kind);
    sp.make = Some(Box::new(ServiceInput {
        name: name.to_owned(),
        kind,
        params,
        secrets,
    }));
}

/// Whether `from` reaches `to` over `links`.
fn reaches<K: std::hash::Hash + Eq + Clone>(links: &HashMap<K, Vec<K>>, from: &K, to: &K) -> bool {
    let mut seen = HashSet::new();
    let mut next = vec![from.clone()];
    while let Some(k) = next.pop() {
        if k == *to {
            return true;
        }
        if seen.insert(k.clone()) {
            next.extend(links.get(&k).into_iter().flatten().cloned());
        }
    }
    false
}

/// Parents of new hosts. Hosts that are here already keep theirs, so a
/// circle can only be among new ones.
fn parents(config: &Config, hosts: &mut [HostPlan]) {
    let in_it: HashSet<String> = hosts
        .iter()
        .filter(|h| h.outcome != Outcome::Out)
        .map(|h| h.name.clone())
        .collect();
    let mut wanted: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for h in &config.hosts {
        wanted
            .entry(&h.name)
            .or_default()
            .extend(h.parents.iter().map(String::as_str));
    }
    for l in &config.host_links {
        wanted.entry(&l.host).or_default().insert(&l.needs);
    }
    let mut links: HashMap<String, Vec<String>> = HashMap::new();
    // The Sentinel hosts behind names, since two names can be one host.
    let ids: HashMap<String, Option<i64>> = hosts.iter().map(|h| (h.name.clone(), h.host_id)).collect();
    for h in hosts.iter_mut().filter(|h| h.outcome == Outcome::New) {
        let mut chosen: HashSet<i64> = HashSet::new();
        for p in wanted.get(h.name.as_str()).into_iter().flatten() {
            let p = (*p).to_owned();
            if !in_it.contains(&p) {
                if ids.contains_key(&p) {
                    h.notes
                        .push(format!("{p}, which it is reached through, is left out."));
                }
                continue;
            }
            if let Some(Some(id)) = ids.get(&p)
                && !chosen.insert(*id)
            {
                continue;
            }
            if h.parents.len() == MAX_LINKS {
                h.notes.push("Only 20 of its parents come along.".to_owned());
                break;
            }
            if reaches(&links, &p, &h.name) {
                h.notes.push(format!(
                    "{p} is not its parent here: they would be behind each other."
                ));
                continue;
            }
            links.entry(h.name.clone()).or_default().push(p.clone());
            h.parents.push(p);
        }
    }
}

type Pair = (String, String);

/// What new services depend on.
fn dependencies(config: &Config, hosts: &mut [HostPlan]) {
    let in_it: HashSet<Pair> = hosts
        .iter()
        .flat_map(|h| {
            h.services
                .iter()
                .filter(|s| matches!(s.outcome, Outcome::New | Outcome::Existing))
                .map(|s| (h.name.clone(), s.name.clone()))
        })
        .collect();
    let mut wanted: HashMap<&Pair, Vec<&Pair>> = HashMap::new();
    for l in &config.service_links {
        if in_it.contains(&l.needs) {
            wanted.entry(&l.service).or_default().push(&l.needs);
        }
    }
    let mut links: HashMap<Pair, Vec<Pair>> = HashMap::new();
    for h in hosts {
        for s in h.services.iter_mut().filter(|s| s.outcome == Outcome::New) {
            let me = (h.name.clone(), s.name.clone());
            for need in wanted.get(&me).into_iter().flatten() {
                if s.needs.len() == MAX_LINKS {
                    s.notes
                        .push("Only 20 of the services it depends on come along.".to_owned());
                    break;
                }
                if reaches(&links, *need, &me) {
                    s.notes.push(format!(
                        "It does not depend on {} here: they would depend on each other.",
                        need.1
                    ));
                    continue;
                }
                links.entry(me.clone()).or_default().push((*need).clone());
                s.depends_on.push(format!("{} / {}", need.0, need.1));
                s.needs.push((*need).clone());
            }
        }
    }
}

fn commands(hosts: &[HostPlan], choices: &Choices) -> Vec<CommandPlan> {
    let mut out: BTreeMap<&str, CommandPlan> = BTreeMap::new();
    for h in hosts.iter().filter(|h| h.outcome != Outcome::Out) {
        for s in &h.services {
            let c = out.entry(&s.command).or_insert_with(|| CommandPlan {
                name: s.command.clone(),
                choice: choices.commands.get(&s.command).copied().unwrap_or_default(),
                ..CommandPlan::default()
            });
            c.checks += 1;
            if let Some(k) = s.kind
                && !c.kinds.contains(&k)
            {
                c.kinds.push(k);
            }
            if matches!(s.outcome, Outcome::New | Outcome::Existing) {
                c.over += 1;
                continue;
            }
            let text = s.notes.first().cloned().unwrap_or_default();
            match c
                .reasons
                .iter_mut()
                .find(|r| r.waits_for == s.waits_for && r.text == text)
            {
                Some(r) => r.checks += 1,
                None => c.reasons.push(Reason {
                    waits_for: s.waits_for,
                    text,
                    checks: 1,
                }),
            }
        }
    }
    let mut out: Vec<_> = out.into_values().collect();
    for c in &mut out {
        c.reasons.sort_by_key(|r| std::cmp::Reverse(r.checks));
    }
    out
}

/// Why a name does not do for a group or a time period.
fn group_name(name: &str) -> bool {
    (1..=64).contains(&name.trim().chars().count()) && !name.chars().any(char::is_control)
}

fn description(alias: &str, name: &str) -> String {
    if key(alias) == key(name) {
        String::new()
    } else {
        alias.chars().filter(|c| !c.is_control()).take(500).collect()
    }
}

fn host_groups(config: &Config, choices: &Choices, world: &World, hosts: &[HostPlan]) -> Vec<GroupPlan> {
    let in_it: HashSet<&str> = hosts
        .iter()
        .filter(|h| h.outcome != Outcome::Out)
        .map(|h| h.name.as_str())
        .collect();
    let mut taken = HashSet::new();
    let mut out: Vec<_> = config
        .host_groups
        .iter()
        .map(|g| {
            let members: Vec<String> = g
                .hosts
                .iter()
                .filter(|h| in_it.contains(h.as_str()))
                .cloned()
                .collect();
            GroupPlan {
                name: g.name.clone(),
                description: description(&g.alias, &g.name),
                outcome: if has(&world.host_groups, &g.name) {
                    Outcome::Existing
                } else if choices.host_groups
                    && !members.is_empty()
                    && group_name(&g.name)
                    && taken.insert(key(&g.name))
                {
                    Outcome::New
                } else {
                    Outcome::Out
                },
                hosts: members.len(),
                folder_id: choices.folders.get(&g.name).copied(),
                members,
            }
        })
        .collect();
    out.sort_by_key(|g| key(&g.name));
    out
}

fn contacts(config: &Config, choices: &Choices, world: &World) -> Vec<ContactPlan> {
    let mut out: Vec<_> = config
        .contacts
        .iter()
        .map(|c| {
            let user_id = match choices.people.get(&c.name) {
                Some(chosen) => chosen.filter(|id| world.people.iter().any(|p| p.id == *id)),
                None => {
                    let mail = key(&c.email);
                    let by_mail = world
                        .people
                        .iter()
                        .find(|p| !mail.is_empty() && p.email.as_deref().is_some_and(|e| key(e) == mail));
                    by_mail
                        .or_else(|| world.people.iter().find(|p| key(&p.username) == key(&c.name)))
                        .map(|p| p.id)
                }
            };
            ContactPlan {
                name: c.name.clone(),
                alias: c.alias.clone(),
                email: c.email.clone(),
                user_id,
            }
        })
        .collect();
    out.sort_by_key(|c| key(&c.name));
    out
}

fn user_groups(
    config: &Config,
    choices: &Choices,
    world: &World,
    contacts: &[ContactPlan],
) -> Vec<UserGroupPlan> {
    let who: HashMap<&str, Option<i64>> = contacts.iter().map(|c| (c.name.as_str(), c.user_id)).collect();
    let mut taken = HashSet::new();
    let mut out: Vec<_> = config
        .contact_groups
        .iter()
        .map(|g| {
            let mut p = UserGroupPlan {
                name: g.name.clone(),
                description: description(&g.alias, &g.name),
                ..UserGroupPlan::default()
            };
            for c in &g.contacts {
                match who.get(c.as_str()).copied().flatten() {
                    Some(id) if !p.ids.contains(&id) => {
                        p.ids.push(id);
                        let name = world.people.iter().find(|p| p.id == id);
                        p.members.extend(name.map(|n| n.display_name.clone()));
                    }
                    Some(_) => {}
                    None => p.missing.push(c.clone()),
                }
            }
            p.outcome = if has(&world.user_groups, &g.name) {
                Outcome::Existing
            } else if choices.user_groups
                && !p.ids.is_empty()
                && group_name(&g.name)
                && taken.insert(key(&g.name))
            {
                Outcome::New
            } else {
                Outcome::Out
            };
            p
        })
        .collect();
    out.sort_by_key(|g| key(&g.name));
    out
}

const WEEK: [(&str, Day); 7] = [
    ("monday", Day::Mon),
    ("tuesday", Day::Tue),
    ("wednesday", Day::Wed),
    ("thursday", Day::Thu),
    ("friday", Day::Fri),
    ("saturday", Day::Sat),
    ("sunday", Day::Sun),
];

const MONTHS: [&str; 12] = [
    "january",
    "february",
    "march",
    "april",
    "may",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
];

fn periods(config: &Config, choices: &Choices, world: &World) -> Vec<PeriodPlan> {
    let mut taken = HashSet::new();
    let mut out: Vec<_> = config
        .time_periods
        .iter()
        .map(|t| {
            let mut p = PeriodPlan {
                name: t.name.clone(),
                ..PeriodPlan::default()
            };
            if has(&world.time_periods, &t.name) {
                p.outcome = Outcome::Existing;
                return p;
            }
            let mut input = TimePeriodInput {
                name: t.name.trim().to_owned(),
                description: description(&t.alias, &t.name),
                time_zone: None,
                outside_of: None,
                hours: Vec::new(),
                dates: Vec::new(),
            };
            for (day, hours) in &t.days {
                if let Some((_, d)) = WEEK.iter().find(|(n, _)| n == day) {
                    weekly(&mut input.hours, *d, hours);
                } else if let Some(special) = date(day, hours) {
                    input.dates.push(special);
                } else {
                    p.notes.push(format!("\"{day}\" does not come along."));
                }
            }
            if always(&input) && t.exclude.is_empty() && p.notes.is_empty() {
                p.outcome = Outcome::Existing;
                p.notes.push("It is Always in Sentinel.".to_owned());
                return p;
            }
            for e in &t.exclude {
                p.notes.push(format!("The times of {e} are not taken out of it."));
            }
            if !choices.time_periods {
                return p;
            }
            if input.hours.is_empty() && input.dates.is_empty() {
                p.notes.insert(0, "It has no hours.".to_owned());
                return p;
            }
            if let Err(e) = time_periods::check(&input) {
                p.notes.insert(0, e.to_string());
                return p;
            }
            if taken.insert(key(&t.name)) {
                p.outcome = Outcome::New;
                p.make = Some(input);
            }
            p
        })
        .collect();
    out.sort_by_key(|t| key(&t.name));
    out
}

/// Days with the same hours share a row.
fn weekly(rows: &mut Vec<Hours>, day: Day, hours: &[(String, String)]) {
    for (from, to) in hours {
        if from == to {
            continue;
        }
        match rows.iter_mut().find(|r| r.from == *from && r.to == *to) {
            Some(r) => r.days.push(day),
            None => rows.push(Hours {
                days: vec![day],
                from: from.clone(),
                to: to.clone(),
            }),
        }
    }
}

fn always(p: &TimePeriodInput) -> bool {
    p.dates.is_empty()
        && matches!(p.hours.as_slice(), [h] if h.days.len() == 7 && h.from == "00:00" && h.to == "24:00")
}

/// `2026-12-24`, `2026-12-24 - 2027-01-02`, `december 25` and `december 24 -
/// 26`; other forms (the last Monday of a month, every third day) have no
/// equal here.
fn date(day: &str, hours: &[(String, String)]) -> Option<Special> {
    let (first, last, every_year) = match day.split_once(" - ") {
        None => one_day(day).map(|(d, y)| (d.clone(), d, y))?,
        Some((a, b)) => {
            let (first, yearly) = one_day(a)?;
            let last = match one_day(b) {
                Some((last, y)) if y == yearly => last,
                Some(_) => return None,
                // "december 24 - 26"
                None if yearly && b.bytes().all(|c| c.is_ascii_digit()) => {
                    one_day(&format!("{} {b}", a.split_once(' ')?.0))?.0
                }
                None => return None,
            };
            if last < first {
                return None;
            }
            (first, last, yearly)
        }
    };
    let (from, to) = match hours {
        [] => (None, None),
        [(a, b)] if a == b => (None, None),
        [(a, b)] => (Some(a.clone()), Some(b.clone())),
        _ => return None,
    };
    let name: String = day.chars().take(64).collect();
    Some(Special {
        name: name[..1].to_uppercase() + &name[1..],
        first,
        last: Some(last),
        every_year,
        from,
        to,
    })
}

/// A date and whether it comes back every year.
fn one_day(text: &str) -> Option<(String, bool)> {
    if text.parse::<jiff::civil::Date>().is_ok() {
        return Some((text.to_owned(), false));
    }
    let (month, day) = text.split_once(' ')?;
    let month = MONTHS.iter().position(|m| *m == month)? + 1;
    let day: u8 = day.trim().parse().ok()?;
    // A leap year, so that February 29 is a day.
    let date = format!("2028-{month:02}-{day:02}");
    date.parse::<jiff::civil::Date>().ok()?;
    Some((date, true))
}
