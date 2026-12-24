//! From definitions to hosts, services and the rest, with every list
//! worked out: host groups, `*`, and `!not-this-one`.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use crate::command::Macros;
use crate::read::{Definition, Read, Warning, day_and_hours};

/// Everything Nagios was told to watch.
#[derive(Debug, Clone, Default)]
pub struct Config {
    /// Hosts, by name.
    pub hosts: Vec<Host>,
    /// Services, one for each host they run on.
    pub services: Vec<Service>,
    /// Host groups.
    pub host_groups: Vec<HostGroup>,
    /// People.
    pub contacts: Vec<Contact>,
    /// Groups of people.
    pub contact_groups: Vec<ContactGroup>,
    /// Time periods.
    pub time_periods: Vec<TimePeriod>,
    /// Command lines by name.
    pub commands: BTreeMap<String, String>,
    /// Host dependencies: what a host needs, besides its parents.
    pub host_links: Vec<HostLink>,
    /// Service dependencies.
    pub service_links: Vec<ServiceLink>,
    /// How many there are of anything else, by kind.
    pub others: BTreeMap<String, usize>,
    /// `$USER1$` and so on, by name without `$`.
    pub users: HashMap<String, String>,
    /// What could not be read.
    pub warnings: Vec<Warning>,
}

/// A host.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Host {
    /// `host_name`.
    pub name: String,
    /// Its longer name.
    pub alias: String,
    /// Address or DNS name; its own name when it had none.
    pub address: String,
    /// Hosts it is reached through.
    pub parents: Vec<String>,
    /// How it is checked; empty: never.
    pub check_command: String,
    /// Nagios checks it by itself.
    pub active: bool,
    /// Nagios tells people about it.
    pub notifies: bool,
    /// Minutes between checks.
    pub check_interval: Option<f64>,
    /// Minutes until it tries again.
    pub retry_interval: Option<f64>,
    /// Tries before it counts.
    pub max_attempts: Option<u32>,
    /// Notes.
    pub notes: String,
    /// `notes_url` and `action_url`.
    pub urls: Vec<String>,
    /// Its own macros, such as `_HOSTSNMP`.
    pub custom: Macros,
}

/// A service on one host.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Service {
    /// Host.
    pub host: String,
    /// `service_description`.
    pub name: String,
    /// How it is checked.
    pub check_command: String,
    /// Nagios checks it by itself; else it waits for results.
    pub active: bool,
    /// Nagios tells people about it.
    pub notifies: bool,
    /// Its own macros, such as `_SERVICEPORT`.
    pub custom: Macros,
}

/// A group of hosts.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HostGroup {
    /// Name.
    pub name: String,
    /// Its longer name.
    pub alias: String,
    /// Members, those of groups inside it too.
    pub hosts: Vec<String>,
}

/// Someone Nagios writes to.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Contact {
    /// Name.
    pub name: String,
    /// Their full name.
    pub alias: String,
    /// Email.
    pub email: String,
}

/// A group of people.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ContactGroup {
    /// Name.
    pub name: String,
    /// Its longer name.
    pub alias: String,
    /// Names of its contacts.
    pub contacts: Vec<String>,
}

/// Named hours.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TimePeriod {
    /// Name.
    pub name: String,
    /// Its longer name.
    pub alias: String,
    /// Each day or date as written (lower case), and its hours.
    pub days: Vec<(String, Vec<(String, String)>)>,
    /// Periods taken out of it.
    pub exclude: Vec<String>,
}

/// A host that needs another.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct HostLink {
    /// This host
    pub host: String,
    /// needs this one.
    pub needs: String,
}

/// A service that needs another.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct ServiceLink {
    /// This service (host, name)
    pub service: (String, String),
    /// needs this one.
    pub needs: (String, String),
}

impl Host {
    /// What macros stand for on this host.
    pub fn macros(&self) -> Macros {
        let mut m = self.custom.clone();
        for (name, value) in [
            ("HOSTNAME", &self.name),
            ("HOSTDISPLAYNAME", &self.name),
            ("HOSTALIAS", &self.alias),
            ("HOSTADDRESS", &self.address),
        ] {
            m.insert(name.to_owned(), value.clone());
        }
        m
    }
}

/// Names in a list: `a,b`.
fn names(d: &Definition, key: &str) -> Vec<String> {
    d.fields
        .get(key)
        .map(|v| {
            v.split(',')
                .map(|n| n.trim().to_owned())
                .filter(|n| !n.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

fn text(d: &Definition, key: &str) -> String {
    d.fields.get(key).cloned().unwrap_or_default()
}

fn on(d: &Definition, key: &str) -> bool {
    d.fields.get(key).is_none_or(|v| v != "0")
}

fn number(d: &Definition, key: &str) -> Option<f64> {
    d.fields
        .get(key)?
        .parse()
        .ok()
        .filter(|n: &f64| n.is_finite() && *n >= 0.0)
}

fn custom(d: &Definition, prefix: &str) -> Macros {
    d.fields
        .iter()
        .filter_map(|(k, v)| {
            let k = k.strip_prefix('_')?;
            Some((format!("{prefix}{}", k.to_ascii_uppercase()), v.clone()))
        })
        .collect()
}

fn period(d: &Definition) -> TimePeriod {
    const NOT_DAYS: [&str; 6] = ["timeperiod_name", "alias", "name", "use", "register", "exclude"];
    let mut days = Vec::new();
    for line in &d.lines {
        let first = line
            .split_whitespace()
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase();
        if NOT_DAYS.contains(&first.as_str()) {
            continue;
        }
        let (day, hours) = day_and_hours(line);
        let two = |t: &str| {
            let (h, m) = t.trim().split_once(':')?;
            Some(format!(
                "{:02}:{:02}",
                h.parse::<u8>().ok()?,
                m.parse::<u8>().ok()?
            ))
        };
        let hours = hours
            .split(',')
            .filter_map(|h| {
                let (a, b) = h.split_once('-')?;
                Some((two(a)?, two(b)?))
            })
            .collect();
        let day = day
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_ascii_lowercase();
        days.push((day, hours));
    }
    TimePeriod {
        name: text(d, "timeperiod_name"),
        alias: text(d, "alias"),
        days,
        exclude: names(d, "exclude"),
    }
}

/// Host groups with their members, by name.
struct Groups {
    members: BTreeMap<String, BTreeSet<String>>,
}

impl Groups {
    fn new(all: &[&Definition], hosts: &BTreeMap<String, &Definition>) -> Self {
        let mut direct: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let mut inside: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for d in all {
            let name = text(d, "hostgroup_name");
            let mut in_it = BTreeSet::new();
            let mut not = BTreeSet::new();
            for m in names(d, "members") {
                if m == "*" {
                    in_it.extend(hosts.keys().cloned());
                } else if let Some(n) = m.strip_prefix('!') {
                    not.insert(n.trim().to_owned());
                } else {
                    in_it.insert(m);
                }
            }
            direct
                .entry(name.clone())
                .or_default()
                .extend(in_it.difference(&not).cloned());
            inside
                .entry(name)
                .or_default()
                .extend(names(d, "hostgroup_members"));
        }
        for (host, d) in hosts {
            for g in names(d, "hostgroups") {
                if let Some(members) = direct.get_mut(&g) {
                    members.insert(host.clone());
                }
            }
        }
        let mut members = BTreeMap::new();
        for name in direct.keys() {
            let mut all = BTreeSet::new();
            let mut seen = HashSet::new();
            let mut todo = vec![name.clone()];
            while let Some(g) = todo.pop() {
                if seen.insert(g.clone()) {
                    all.extend(direct.get(&g).into_iter().flatten().cloned());
                    todo.extend(inside.get(&g).into_iter().flatten().cloned());
                }
            }
            all.retain(|h| hosts.contains_key(h));
            members.insert(name.clone(), all);
        }
        Self { members }
    }

    /// The hosts two lists mean. The first of the answer are named
    /// themselves, the second come from a group.
    fn hosts(
        &self,
        host_list: &[String],
        group_list: &[String],
        hosts: &BTreeMap<String, &Definition>,
        missing: &mut Vec<String>,
    ) -> (BTreeSet<String>, BTreeSet<String>) {
        let mut named = BTreeSet::new();
        let mut grouped = BTreeSet::new();
        let mut not = BTreeSet::new();
        for h in host_list {
            if h == "*" {
                grouped.extend(hosts.keys().cloned());
            } else if let Some(h) = h.strip_prefix('!') {
                not.insert(h.trim().to_owned());
            } else if hosts.contains_key(h) {
                named.insert(h.clone());
            } else {
                missing.push(format!("the host {h}"));
            }
        }
        for g in group_list {
            if g == "*" {
                grouped.extend(self.members.values().flatten().cloned());
            } else if let Some(g) = g.strip_prefix('!') {
                not.extend(self.members.get(g.trim()).into_iter().flatten().cloned());
            } else if let Some(members) = self.members.get(g) {
                grouped.extend(members.iter().cloned());
            } else {
                missing.push(format!("the host group {g}"));
            }
        }
        named.retain(|h| !not.contains(h));
        grouped.retain(|h| !not.contains(h) && !named.contains(h));
        (named, grouped)
    }
}

/// Puts it all together.
pub(crate) fn build(r: Read) -> Config {
    let mut warnings = r.warnings;
    let mut warn = |d: &Definition, text: String| {
        warnings.push(Warning {
            file: r.files.get(d.file).cloned().unwrap_or_default(),
            line: d.line,
            text,
        });
    };
    let of = |kind: &'static str| r.definitions.iter().filter(move |d| d.kind == kind);
    let mut c = Config {
        users: r.users,
        ..Config::default()
    };

    let mut hosts: BTreeMap<String, &Definition> = BTreeMap::new();
    for d in of("host") {
        let name = text(d, "host_name");
        if name.is_empty() {
            warn(d, "This host has no host_name.".to_owned());
            continue;
        }
        // A definition can name several hosts.
        for name in name.split(',').map(str::trim).filter(|n| !n.is_empty()) {
            if hosts.contains_key(name) {
                warn(
                    d,
                    format!("The host {name} is defined twice; the first one counts."),
                );
            } else {
                hosts.insert(name.to_owned(), d);
            }
        }
    }
    // Links kept apart, as older configurations do.
    let mut urls: HashMap<String, Vec<String>> = HashMap::new();
    for d in of("hostextinfo") {
        for h in names(d, "host_name") {
            let more = [text(d, "notes_url"), text(d, "action_url")];
            urls.entry(h)
                .or_default()
                .extend(more.into_iter().filter(|u| !u.is_empty()));
        }
    }
    let group_definitions: Vec<&Definition> = of("hostgroup").collect();
    let groups = Groups::new(&group_definitions, &hosts);

    for (name, d) in &hosts {
        let address = text(d, "address");
        let mut links = vec![text(d, "notes_url"), text(d, "action_url")];
        links.retain(|u| !u.is_empty());
        links.extend(urls.remove(name).into_iter().flatten());
        c.hosts.push(Host {
            name: name.clone(),
            alias: text(d, "alias"),
            address: if address.is_empty() { name.clone() } else { address },
            parents: names(d, "parents")
                .into_iter()
                .filter(|p| hosts.contains_key(p))
                .collect(),
            check_command: text(d, "check_command"),
            active: on(d, "active_checks_enabled"),
            notifies: on(d, "notifications_enabled"),
            check_interval: number(d, "check_interval"),
            retry_interval: number(d, "retry_interval"),
            max_attempts: d.fields.get("max_check_attempts").and_then(|v| v.parse().ok()),
            notes: text(d, "notes"),
            urls: links,
            custom: custom(d, "_HOST"),
        });
    }

    let mut services: BTreeMap<(String, String), (bool, Service)> = BTreeMap::new();
    for d in of("service") {
        let name = text(d, "service_description");
        if name.is_empty() {
            warn(d, "This service has no service_description.".to_owned());
            continue;
        }
        let mut missing = Vec::new();
        let (named, grouped) = groups.hosts(
            &names(d, "host_name"),
            &names(d, "hostgroup_name"),
            &hosts,
            &mut missing,
        );
        if !missing.is_empty() {
            warn(
                d,
                format!(
                    "The service {name} is for {}, not in any file.",
                    missing.join(" and ")
                ),
            );
        }
        for (host, direct) in named
            .into_iter()
            .map(|h| (h, true))
            .chain(grouped.into_iter().map(|h| (h, false)))
        {
            let key = (host.clone(), name.clone());
            // One for the host itself beats one for its group.
            let replace = match services.get(&key) {
                None => true,
                Some((had_direct, _)) if direct && !had_direct => true,
                Some((had_direct, _)) => {
                    if direct == *had_direct {
                        warn(
                            d,
                            format!("{name} on {host} is defined twice; the first one counts."),
                        );
                    }
                    false
                }
            };
            if replace {
                let s = Service {
                    host,
                    name: name.clone(),
                    check_command: text(d, "check_command"),
                    active: on(d, "active_checks_enabled"),
                    notifies: on(d, "notifications_enabled"),
                    custom: custom(d, "_SERVICE"),
                };
                services.insert(key, (direct, s));
            }
        }
    }

    for d in &group_definitions {
        let name = text(d, "hostgroup_name");
        if name.is_empty() || c.host_groups.iter().any(|g| g.name == name) {
            continue;
        }
        c.host_groups.push(HostGroup {
            alias: text(d, "alias"),
            hosts: groups.members.get(&name).into_iter().flatten().cloned().collect(),
            name,
        });
    }

    let mut groups_of_contacts: BTreeMap<String, (String, BTreeSet<String>, Vec<String>)> = BTreeMap::new();
    for d in of("contactgroup") {
        let g = groups_of_contacts
            .entry(text(d, "contactgroup_name"))
            .or_default();
        g.0 = text(d, "alias");
        g.1.extend(names(d, "members"));
        g.2.extend(names(d, "contactgroup_members"));
    }
    for d in of("contact") {
        let name = text(d, "contact_name");
        if name.is_empty() {
            continue;
        }
        for g in names(d, "contactgroups") {
            if let Some(g) = groups_of_contacts.get_mut(&g) {
                g.1.insert(name.clone());
            }
        }
        c.contacts.push(Contact {
            alias: text(d, "alias"),
            email: text(d, "email"),
            name,
        });
    }
    for (name, (alias, ..)) in groups_of_contacts.iter().filter(|(n, _)| !n.is_empty()) {
        let mut contacts = BTreeSet::new();
        let mut seen = HashSet::new();
        let mut todo = vec![name.clone()];
        while let Some(g) = todo.pop() {
            if let Some((_, members, inside)) = groups_of_contacts.get(&g)
                && seen.insert(g)
            {
                contacts.extend(members.iter().cloned());
                todo.extend(inside.iter().cloned());
            }
        }
        if contacts.contains("*") {
            contacts = c.contacts.iter().map(|x| x.name.clone()).collect();
        }
        contacts.retain(|n| c.contacts.iter().any(|x| x.name == *n));
        c.contact_groups.push(ContactGroup {
            name: name.clone(),
            alias: alias.clone(),
            contacts: contacts.into_iter().collect(),
        });
    }

    for d in of("command") {
        c.commands
            .insert(text(d, "command_name"), text(d, "command_line"));
    }
    c.time_periods = of("timeperiod")
        .map(period)
        .filter(|p| !p.name.is_empty())
        .collect();

    let mut host_links = BTreeSet::new();
    let mut service_links = BTreeSet::new();
    let mut ignore = Vec::new();
    for d in r
        .definitions
        .iter()
        .filter(|d| d.kind == "hostdependency" || d.kind == "servicedependency")
    {
        let both = |a: &str, b: &str, ignore: &mut Vec<String>| {
            let (x, y) = groups.hosts(&names(d, a), &names(d, b), &hosts, ignore);
            x.into_iter().chain(y).collect::<Vec<_>>()
        };
        let needed = both("host_name", "hostgroup_name", &mut ignore);
        let needing = both("dependent_host_name", "dependent_hostgroup_name", &mut ignore);
        if d.kind == "hostdependency" {
            for host in &needing {
                host_links.extend(needed.iter().filter(|n| *n != host).map(|n| HostLink {
                    host: host.clone(),
                    needs: n.clone(),
                }));
            }
            continue;
        }
        let (on, by) = (
            names(d, "service_description"),
            names(d, "dependent_service_description"),
        );
        for n in &needed {
            // Without a dependent host, both are on the same one.
            let same = [n.clone()];
            for h in if needing.is_empty() {
                &same[..]
            } else {
                &needing[..]
            } {
                for needs in &on {
                    for service in &by {
                        let link = ServiceLink {
                            service: (h.clone(), service.clone()),
                            needs: (n.clone(), needs.clone()),
                        };
                        if link.service != link.needs
                            && services.contains_key(&link.service)
                            && services.contains_key(&link.needs)
                        {
                            service_links.insert(link);
                        }
                    }
                }
            }
        }
    }
    c.host_links = host_links.into_iter().collect();
    c.service_links = service_links.into_iter().collect();
    c.services = services.into_values().map(|(_, s)| s).collect();
    for d in &r.definitions {
        const KNOWN: [&str; 10] = [
            "host",
            "service",
            "hostgroup",
            "contact",
            "contactgroup",
            "command",
            "timeperiod",
            "hostdependency",
            "servicedependency",
            "hostextinfo",
        ];
        if !KNOWN.contains(&d.kind.as_str()) {
            *c.others.entry(d.kind.clone()).or_default() += 1;
        }
    }
    c.warnings = warnings;
    c
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Input, load};

    fn one(text: &str) -> Config {
        load(&[Input { name: "a.cfg", text }])
    }

    #[test]
    fn hosts_services_and_groups() {
        let c = one(
            "define host {\n host_name core-sw-01\n address 10.20.0.2\n hostgroups switches\n _SNMP public\n}\n\
             define host {\n host_name ap-01\n parents core-sw-01,gone\n notifications_enabled 0\n}\n\
             define host {\n host_name web-01\n parents core-sw-01\n}\n\
             define hostgroup {\n hostgroup_name switches\n alias All switches\n}\n\
             define hostgroup {\n hostgroup_name all\n members *,!web-01\n}\n\
             define hostgroup {\n hostgroup_name outer\n hostgroup_members switches\n members web-01\n}\n\
             define service {\n service_description PING\n hostgroup_name outer\n host_name !web-01\n check_command ping\n}\n\
             define service {\n service_description PING\n host_name core-sw-01\n check_command mine\n}\n\
             define service {\n service_description HTTP\n host_name web-01,nope\n active_checks_enabled 0\n _PATH /x\n}\n\
             define servicegroup {\n servicegroup_name x\n}\n",
        );
        assert_eq!(c.hosts.len(), 3);
        assert_eq!(c.hosts[0].address, "ap-01");
        assert_eq!(c.hosts[0].parents, ["core-sw-01"]);
        assert!(!c.hosts[0].notifies && c.hosts[1].notifies);
        assert_eq!(c.hosts[1].macros()["_HOSTSNMP"], "public");
        let group = |n: &str| {
            c.host_groups
                .iter()
                .find(|g| g.name == n)
                .map(|g| g.hosts.clone())
                .unwrap_or_default()
        };
        assert_eq!(group("switches"), ["core-sw-01"]);
        assert_eq!(group("all"), ["ap-01", "core-sw-01"]);
        assert_eq!(group("outer"), ["core-sw-01", "web-01"]);
        assert_eq!(c.services.len(), 2);
        assert_eq!(c.services[0].check_command, "mine");
        assert!(!c.services[1].active);
        assert_eq!(c.services[1].custom["_SERVICEPATH"], "/x");
        assert_eq!(c.others["servicegroup"], 1);
        assert_eq!(c.warnings.len(), 1, "{:?}", c.warnings);
    }

    #[test]
    fn dependencies_people_and_periods() {
        let c = one("define host {\n host_name a\n}\ndefine host {\n host_name b\n}\n\
             define service {\n service_description S\n host_name *\n}\n\
             define service {\n service_description T\n host_name *\n}\n\
             define servicedependency {\n host_name a\n service_description S\n dependent_service_description T\n}\n\
             define servicedependency {\n host_name a\n service_description S\n dependent_host_name b\n dependent_service_description S,T\n}\n\
             define hostdependency {\n host_name a\n dependent_host_name b\n}\n\
             define contact {\n contact_name sam\n email sam@example.org\n contactgroups net\n}\n\
             define contact {\n contact_name kim\n}\n\
             define contactgroup {\n contactgroup_name net\n}\n\
             define contactgroup {\n contactgroup_name all\n contactgroup_members net\n members kim,gone\n}\n\
             define timeperiod {\n timeperiod_name base\n register 0\n name base\n monday 00:00-24:00\n friday 9:00-17:00\n}\n\
             define timeperiod {\n timeperiod_name work\n use base\n exclude holidays\n monday 09:00-12:00, 13:00-17:00\n december 25 00:00-00:00\n day 1 - 15 00:00-24:00\n}\n");
        assert_eq!(c.service_links.len(), 3);
        assert_eq!(c.host_links.len(), 1);
        assert_eq!(c.contact_groups[0].contacts, ["kim", "sam"]);
        let w = &c.time_periods[0];
        assert_eq!(c.time_periods.len(), 1);
        assert_eq!(w.exclude, ["holidays"]);
        let day = |n: &str| {
            w.days
                .iter()
                .find(|(d, _)| d == n)
                .map(|(_, h)| h.clone())
                .unwrap_or_default()
        };
        assert_eq!(
            day("monday"),
            [("09:00".into(), "12:00".into()), ("13:00".into(), "17:00".into())]
        );
        assert_eq!(day("friday"), [("09:00".into(), "17:00".into())]);
        assert_eq!(day("day 1 - 15").len(), 1);
        assert_eq!(day("december 25"), [("00:00".into(), "00:00".into())]);
        assert!(c.warnings.is_empty(), "{:?}", c.warnings);
    }
}
