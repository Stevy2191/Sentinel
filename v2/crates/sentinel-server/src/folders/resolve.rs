//! Inherited settings: which ones exist, and the order a value is found
//! in. A setting resolves to the first value found in:
//!
//! **host override > rule (most specific first) > folder (nearest first) >
//! device profile default > global default**
//!
//! and the answer says where it came from, so the UI can show "set here",
//! "inherited from HQ" or "global default". Hosts arrive with C2, rules
//! with C5 and device profiles with phase 3; each fills its layer of
//! [`Layers`] and nothing else changes.

use sentinel_profiles::format::Limits;
use serde::Serialize;
use serde_json::{Value, json};

use crate::devices::port_check;
use crate::rules::levels_key;

/// The kind of value an inherited setting takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValueKind {
    /// A whole number from `min` to `max`.
    Int {
        /// Smallest accepted.
        min: i64,
        /// Largest accepted.
        max: i64,
    },
    /// An IANA time zone name, such as `America/Chicago` (checked against
    /// the database's list).
    TimeZone,
    /// A link to a host's own web page: `http://` or `https://` with the
    /// placeholders `{address}` and `{dns_name}`, or empty for none.
    WebLink,
    /// The address of one of your own Help articles (`our-...`, checked
    /// against the database), or empty for none.
    Runbook,
    /// Credentials to try, in order: a list of ids (checked against the
    /// database).
    Credentials,
    /// From when on a value is WARNING or CRITICAL ([`Limits`]). `null`, the
    /// global default, leaves that to the device's profile; levels without a
    /// number mean never.
    Levels {
        /// Smallest level accepted.
        min: i32,
        /// Largest level accepted.
        max: i32,
    },
    /// What ports can be for: a list of [`PORT_ROLES`].
    PortRoles,
    /// Yes or no.
    Bool,
    /// One of these words.
    Choice(&'static [&'static str]),
}

/// What a port can be for. Keep in step with the CHECK of `interfaces.role`.
pub const PORT_ROLES: [&str; 8] = [
    "uplink",
    "network_link",
    "wan",
    "server",
    "access_point",
    "phone",
    "access",
    "unused",
];

const fn levels(key: &'static str, min: i32, max: i32) -> InheritedDef {
    InheritedDef {
        key,
        kind: ValueKind::Levels { min, max },
        default: || Value::Null,
    }
}

/// What fills up, so that "full in 5 days" means something.
const FILLS_UP: &str = "levels.storage_pct";
/// What can be compared with how it was. Errors and the like are 0 most of
/// the time.
const CHANGES: [&str; 5] = [
    "levels.cpu_pct",
    "levels.temperature",
    "levels.power",
    "levels.ups_load",
    "levels.port_used",
];

/// Levels that are never a problem.
pub fn never() -> Value {
    json!({"for_minutes": 0})
}

/// The setting that silences the default of this one when it is set
/// ([`port_check::OVER_AN_HOUR`]).
pub fn silenced_by(key: &str) -> Option<String> {
    let mut all = port_check::OVER_AN_HOUR.iter();
    all.find(|(h, _)| levels_key(h) == key)
        .map(|(_, now)| levels_key(now))
}

/// Most credentials a host tries. Each wrong one costs a wait.
const MAX_CREDENTIALS: usize = 5;

/// One setting that folders (and later rules and hosts) can set.
#[derive(Debug)]
pub struct InheritedDef {
    /// Key, dotted lower snake case.
    pub key: &'static str,
    /// Accepted values.
    pub kind: ValueKind,
    /// The global default.
    pub default: fn() -> Value,
}

/// Every inherited setting. Keep in step with `v2/help/folders-and-sites.md`.
pub static INHERITED: &[InheritedDef] = &[
    InheritedDef {
        key: "check.interval_seconds",
        kind: ValueKind::Int { min: 10, max: 86_400 },
        default: || json!(60),
    },
    InheritedDef {
        key: "check.retry_interval_seconds",
        kind: ValueKind::Int { min: 10, max: 86_400 },
        default: || json!(60),
    },
    InheritedDef {
        key: "check.max_attempts",
        kind: ValueKind::Int { min: 1, max: 10 },
        default: || json!(3),
    },
    InheritedDef {
        key: "agent.report_interval_seconds",
        kind: ValueKind::Int { min: 10, max: 3_600 },
        default: || json!(30),
    },
    InheritedDef {
        key: "time_zone",
        kind: ValueKind::TimeZone,
        default: || json!("UTC"),
    },
    InheritedDef {
        key: "web.link",
        kind: ValueKind::WebLink,
        default: || json!("https://{address}"),
    },
    InheritedDef {
        key: "help.runbook",
        kind: ValueKind::Runbook,
        default: || json!(""),
    },
    InheritedDef {
        key: "snmp.credentials",
        kind: ValueKind::Credentials,
        default: || json!([]),
    },
    InheritedDef {
        key: "snmp.port",
        kind: ValueKind::Int { min: 1, max: 65_535 },
        default: || json!(161),
    },
    InheritedDef {
        key: "ssh.credentials",
        kind: ValueKind::Credentials,
        default: || json!([]),
    },
    InheritedDef {
        key: "ssh.port",
        kind: ValueKind::Int { min: 1, max: 65_535 },
        default: || json!(22),
    },
    InheritedDef {
        key: "ssh.old_encryption",
        kind: ValueKind::Bool,
        default: || json!(false),
    },
    InheritedDef {
        key: "config.backup",
        kind: ValueKind::Bool,
        default: || json!(true),
    },
    InheritedDef {
        key: "config.system",
        kind: ValueKind::Choice(crate::configs::plan::SYSTEMS),
        default: || json!(crate::configs::plan::AUTO),
    },
    // `levels.` and the metric: see `crate::rules::Evaluator::levels`.
    levels("levels.cpu_pct", 0, 100),
    levels("levels.memory_pct", 0, 100),
    levels("levels.storage_pct", 0, 100),
    levels("levels.storage_inodes_pct", 0, 100),
    levels("levels.swap_pct", 0, 100),
    levels("levels.clock_difference", -100_000, 100_000),
    levels("levels.temperature", -100, 300),
    levels("levels.humidity", 0, 100),
    levels("levels.fan_speed", 0, 100_000),
    levels("levels.power", 0, 1_000_000),
    levels("levels.battery_charge", 0, 100),
    levels("levels.battery_minutes", 0, 100_000),
    levels("levels.ups_load", 0, 1000),
    levels("levels.supply_pct", 0, 100),
    InheritedDef {
        key: "levels.port_used",
        kind: ValueKind::Levels { min: 0, max: 100 },
        default: || json!({"high": {"warning": 80.0}, "for_minutes": 10}),
    },
    InheritedDef {
        key: "levels.port_errors",
        kind: ValueKind::Levels {
            min: 0,
            max: 1_000_000,
        },
        default: || json!({"high": {"warning": 1.0}, "for_minutes": 5}),
    },
    InheritedDef {
        key: "levels.port_discards",
        kind: ValueKind::Levels {
            min: 0,
            max: 1_000_000,
        },
        // A burst drops some, and is over soon. What goes on is below.
        default: never,
    },
    // Over the last hour. A good link has next to none: Ethernet allows about
    // one damaged packet in ten seconds at the most.
    InheritedDef {
        key: "levels.port_damaged",
        kind: ValueKind::Levels {
            min: 0,
            max: 1_000_000,
        },
        default: || json!({"high": {"warning": 0.1, "ok": 0.05}, "for_minutes": 0}),
    },
    // One in a thousand slows down copies of files, long before a port is full.
    InheritedDef {
        key: "levels.port_dropped",
        kind: ValueKind::Levels { min: 0, max: 100 },
        default: || json!({"high": {"warning": 0.1, "ok": 0.05}, "for_minutes": 0}),
    },
    InheritedDef {
        key: "ports.watch",
        kind: ValueKind::PortRoles,
        default: || json!(["uplink", "network_link", "wan"]),
    },
    InheritedDef {
        key: crate::moved::TELL,
        kind: ValueKind::Choice(&crate::moved::WHOM),
        default: || json!("servers"),
    },
];

impl InheritedDef {
    /// Finds a setting by key.
    pub fn find(key: &str) -> Option<&'static InheritedDef> {
        INHERITED.iter().find(|d| d.key == key)
    }

    /// Checks the shape of a value. A time zone's name is checked against
    /// the database separately.
    pub fn check(&self, value: &Value) -> Result<Value, String> {
        match (self.kind, value) {
            (ValueKind::Int { min, max }, Value::Number(n)) => match n.as_i64() {
                Some(v) if (min..=max).contains(&v) => Ok(json!(v)),
                _ => Err(format!("must be a whole number from {min} to {max}")),
            },
            (ValueKind::Int { min, max }, _) => Err(format!("must be a whole number from {min} to {max}")),
            (ValueKind::TimeZone, Value::String(s)) if !s.trim().is_empty() && s.len() <= 64 => {
                Ok(json!(s.trim()))
            }
            (ValueKind::TimeZone, _) => Err("must be a time zone name such as America/Chicago".to_owned()),
            (ValueKind::WebLink, Value::String(s)) => check_web_link(s.trim()).map(|()| json!(s.trim())),
            (ValueKind::WebLink, _) => Err(WEB_LINK_RULE.to_owned()),
            (ValueKind::Runbook, Value::String(s)) if s.len() <= 80 => Ok(json!(s.trim())),
            (ValueKind::Runbook, _) => Err("must be one of your own Help articles, or empty".to_owned()),
            (ValueKind::Credentials, v) => {
                let ids: Option<Vec<i64>> = v.as_array().and_then(|a| a.iter().map(Value::as_i64).collect());
                match ids {
                    Some(ids)
                        if ids.len() <= MAX_CREDENTIALS
                            && ids.iter().enumerate().all(|(i, id)| !ids[..i].contains(id)) =>
                    {
                        Ok(json!(ids))
                    }
                    _ => Err(format!(
                        "must be a list of at most {MAX_CREDENTIALS} different credentials"
                    )),
                }
            }
            (ValueKind::Bool, Value::Bool(_)) => Ok(value.clone()),
            (ValueKind::Bool, _) => Err("must be true or false".to_owned()),
            (ValueKind::Choice(of), Value::String(s)) if of.contains(&s.as_str()) => Ok(value.clone()),
            (ValueKind::Choice(of), _) => Err(format!("must be one of {}", of.join(", "))),
            (ValueKind::PortRoles, v) => port_roles(v)
                .map(|r| json!(r))
                .ok_or_else(|| format!("must be a list of what ports are for: {}", PORT_ROLES.join(", "))),
            (ValueKind::Levels { min, max }, v) => {
                let limits: Limits = serde_json::from_value(v.clone())
                    .ok()
                    .filter(|_| v.is_object())
                    .ok_or("must be levels: high and low with warning and critical, and for_minutes")?;
                if let Some(wrong) = limits.wrong() {
                    return Err(wrong.to_owned());
                }
                if limits.full_in_days.is_some() && self.key != FILLS_UP {
                    return Err("full_in_days is for storage".to_owned());
                }
                if limits.change.is_some() && !CHANGES.contains(&self.key) {
                    return Err("change is not for this value".to_owned());
                }
                let pairs = [limits.high, limits.low].into_iter().flatten();
                let mut numbers = pairs.flat_map(|p| [p.warning, p.critical, p.ok]).flatten();
                if !numbers.all(|n| (f64::from(min)..=f64::from(max)).contains(&n)) {
                    return Err(format!("needs levels from {min} to {max}"));
                }
                Ok(json!(limits))
            }
        }
    }
}

/// The roles in a list, each once and in the order of [`PORT_ROLES`]; `None`
/// when it has anything else.
pub fn port_roles(v: &Value) -> Option<Vec<&'static str>> {
    let given: Vec<&str> = v.as_array()?.iter().map(Value::as_str).collect::<Option<_>>()?;
    if given.iter().any(|g| !PORT_ROLES.contains(g)) {
        return None;
    }
    Some(PORT_ROLES.into_iter().filter(|r| given.contains(r)).collect())
}

const WEB_LINK_RULE: &str =
    "must start with http:// or https:// (placeholders {address} and {dns_name}), or be empty for no link";

fn check_web_link(s: &str) -> Result<(), String> {
    if s.is_empty() {
        return Ok(());
    }
    let lower = s.to_ascii_lowercase();
    let rest = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"))
        .ok_or_else(|| WEB_LINK_RULE.to_owned())?;
    if rest.is_empty()
        || s.len() > 200
        || s.chars()
            .any(|c| c.is_whitespace() || c.is_control() || c == '"' || c == '<' || c == '>')
    {
        return Err(WEB_LINK_RULE.to_owned());
    }
    // Braces only as the two placeholders.
    let bare = s.replace("{address}", "").replace("{dns_name}", "");
    if bare.contains(['{', '}']) {
        return Err(WEB_LINK_RULE.to_owned());
    }
    Ok(())
}

/// A host's web page link from the `web.link` setting, or none when the
/// setting is empty, a placeholder has no value, or the result is not an
/// `http`/`https` URL with a host. `{dns_name}` falls back to the address.
/// IPv6 addresses are put in brackets.
pub fn web_link(template: &str, address: Option<&str>, dns_name: Option<&str>) -> Option<String> {
    if template.is_empty() {
        return None;
    }
    let address = address.map(|a| {
        if a.contains(':') {
            format!("[{a}]")
        } else {
            a.to_owned()
        }
    });
    let mut out = template.to_owned();
    if out.contains("{address}") {
        out = out.replace("{address}", address.as_deref()?);
    }
    if out.contains("{dns_name}") {
        out = out.replace("{dns_name}", dns_name.or(address.as_deref())?);
    }
    let url = url::Url::parse(&out).ok()?;
    (matches!(url.scheme(), "http" | "https") && url.host_str().is_some_and(|h| !h.is_empty()))
        .then(|| url.to_string())
}

/// Where a resolved value came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Source {
    /// Set on the check itself.
    Check,
    /// Set on the host itself.
    Host,
    /// From a rule.
    Rule {
        /// The rule.
        rule_id: i64,
    },
    /// Set on a folder (the one asked about, or an ancestor).
    Folder {
        /// The folder.
        folder_id: i64,
        /// Its name.
        folder_name: String,
    },
    /// The device profile's default.
    Profile {
        /// Its name.
        profile: String,
    },
    /// The global default.
    Global,
}

/// The values one setting has at each level.
#[derive(Debug, Clone, Default)]
pub struct Layers {
    /// Set on the host.
    pub host: Option<Value>,
    /// From matching rules, most specific first.
    pub rules: Vec<(i64, Value)>,
    /// Set on folders, nearest first: (folder id, name, value).
    pub folders: Vec<(i64, String, Value)>,
    /// The device profile's default.
    pub profile: Option<(String, Value)>,
    /// The global default.
    pub global: Value,
}

/// The first value in precedence order, and where it came from.
pub fn resolve(layers: Layers) -> (Value, Source) {
    if let Some(v) = layers.host {
        return (v, Source::Host);
    }
    if let Some((rule_id, v)) = layers.rules.into_iter().next() {
        return (v, Source::Rule { rule_id });
    }
    if let Some((folder_id, folder_name, v)) = layers.folders.into_iter().next() {
        return (
            v,
            Source::Folder {
                folder_id,
                folder_name,
            },
        );
    }
    if let Some((profile, v)) = layers.profile {
        return (v, Source::Profile { profile });
    }
    (layers.global, Source::Global)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folders() -> Vec<(i64, String, Value)> {
        vec![
            (5, "Server room".to_owned(), json!(30)),
            (2, "HQ".to_owned(), json!(120)),
        ]
    }

    #[test]
    fn precedence_is_host_rule_folder_profile_global() {
        let all = Layers {
            host: Some(json!(10)),
            rules: vec![(7, json!(20)), (8, json!(25))],
            folders: folders(),
            profile: Some(("Cisco Catalyst".to_owned(), json!(40))),
            global: json!(60),
        };
        assert_eq!(resolve(all.clone()), (json!(10), Source::Host));
        let no_host = Layers { host: None, ..all };
        assert_eq!(resolve(no_host.clone()), (json!(20), Source::Rule { rule_id: 7 }));
        let no_rule = Layers {
            rules: vec![],
            ..no_host
        };
        assert_eq!(
            resolve(no_rule.clone()),
            (
                json!(30),
                Source::Folder {
                    folder_id: 5,
                    folder_name: "Server room".to_owned()
                }
            )
        );
        let no_folder = Layers {
            folders: vec![],
            ..no_rule
        };
        assert_eq!(
            resolve(no_folder.clone()),
            (
                json!(40),
                Source::Profile {
                    profile: "Cisco Catalyst".to_owned()
                }
            )
        );
        let none = Layers {
            profile: None,
            ..no_folder
        };
        assert_eq!(resolve(none), (json!(60), Source::Global));
    }

    #[test]
    fn values_are_checked() {
        let interval = InheritedDef::find("check.interval_seconds").expect("registered");
        assert_eq!(interval.check(&json!(120)), Ok(json!(120)));
        assert!(interval.check(&json!(5)).is_err());
        assert!(interval.check(&json!(1.5)).is_err());
        assert!(interval.check(&json!("60")).is_err());
        let tz = InheritedDef::find("time_zone").expect("registered");
        assert_eq!(
            tz.check(&json!(" America/Chicago ")),
            Ok(json!("America/Chicago"))
        );
        assert!(tz.check(&json!(3)).is_err());
        assert!(InheritedDef::find("nope").is_none());
        let list = InheritedDef::find("snmp.credentials").expect("registered");
        assert_eq!(list.check(&json!([3, 1])), Ok(json!([3, 1])));
        for bad in [
            json!([1, 1]),
            json!([1, "2"]),
            json!(1),
            json!([1, 2, 3, 4, 5, 6]),
        ] {
            assert!(list.check(&bad).is_err(), "{bad}");
        }
        let cpu = InheritedDef::find("levels.cpu_pct").expect("registered");
        assert_eq!(
            cpu.check(&json!({"high": {"warning": 80, "critical": 95}, "for_minutes": 5})),
            Ok(json!({"high": {"warning": 80.0, "critical": 95.0}, "for_minutes": 5}))
        );
        assert_eq!(cpu.check(&json!({})), Ok(json!({"for_minutes": 0})), "never");
        for bad in [
            json!(null),
            json!([]),
            json!({"high": {}}),
            json!({"high": {"warning": 95, "critical": 80}}),
            json!({"high": {"warning": 80, "critical": 120}}),
            json!({"high": {"warning": "80"}}),
            json!({"for_minutes": 100_000}),
            json!({"above": 5}),
        ] {
            assert!(cpu.check(&bad).is_err(), "{bad}");
        }
        let web = InheritedDef::find("web.link").expect("registered");
        for ok in [
            "",
            "https://{address}",
            "http://{dns_name}:8080/admin",
            "HTTPS://10.20.0.1",
        ] {
            assert!(web.check(&json!(ok)).is_ok(), "{ok}");
        }
        for bad in [
            "javascript:alert(1)",
            "ftp://x",
            "https://",
            "https://{name}",
            "https://a b",
            "//x",
            "data:text/html,x",
        ] {
            assert!(web.check(&json!(bad)).is_err(), "{bad}");
        }
    }

    #[test]
    fn web_links_are_built_from_the_template() {
        assert_eq!(
            web_link("https://{address}", Some("10.20.0.1"), None).as_deref(),
            Some("https://10.20.0.1/")
        );
        assert_eq!(
            web_link("http://{address}:8080/", Some("2001:db8::1"), None).as_deref(),
            Some("http://[2001:db8::1]:8080/")
        );
        assert_eq!(
            web_link(
                "https://{dns_name}",
                Some("10.20.0.1"),
                Some("core-sw-01.example.org")
            )
            .as_deref(),
            Some("https://core-sw-01.example.org/")
        );
        assert_eq!(
            web_link("https://{dns_name}", Some("10.20.0.1"), None).as_deref(),
            Some("https://10.20.0.1/")
        );
        assert_eq!(web_link("https://{address}", None, None), None);
        assert_eq!(web_link("", Some("10.20.0.1"), None), None);
    }

    #[test]
    fn sources_serialize_with_a_kind() {
        assert_eq!(
            serde_json::to_value(Source::Global).ok(),
            Some(json!({"kind": "global"}))
        );
        assert_eq!(
            serde_json::to_value(Source::Folder {
                folder_id: 2,
                folder_name: "HQ".to_owned()
            })
            .ok(),
            Some(json!({"kind": "folder", "folder_id": 2, "folder_name": "HQ"}))
        );
    }
}
