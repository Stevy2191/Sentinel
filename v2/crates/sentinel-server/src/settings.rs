//! Settings: the registry of every setting Sentinel knows, and the service
//! that reads and writes them.
//!
//! Rules (kept from v1, where they were learned the hard way):
//! - **Env seeds once, the stored value wins.** A setting's environment
//!   variable only sets its first value. After that an admin's change in
//!   Settings is kept, even if the variable is still set.
//! - **Resolve per use.** Read a setting when you need it
//!   ([`Settings::get`]), never once at construction, so a change applies
//!   without a restart.
//! - **Secret settings** (passwords, tokens) are sealed with the key ring
//!   before they reach the database and are never returned by `get`.
//!
//! To add a setting: add a [`SettingDef`] to [`REGISTRY`], document it in
//! `v2/help/configuration.md`, and read it with [`Settings::get`].

use std::sync::Arc;

use secrecy::{ExposeSecret, SecretString};
use sentinel_store::audit::{Actor, AuditEvent, Change, ChangeAction, Origin, Outcome, audit, record_change};
use sentinel_store::settings as store_settings;
use sentinel_store::{Store, StoreError};
use serde_json::{Value, json};

use crate::config::{Seed, SeedValue};
use crate::secrets::{KeyRing, SecretsError};

/// What values a setting accepts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// An `http://` or `https://` URL; a trailing `/` is removed.
    Url,
    /// Text up to this many characters.
    Text(usize),
    /// An id such as `3f0a7c1e-52b8-4d6f-9c3a-1b2c3d4e5f60`.
    Guid,
    /// A time of day, `HH:MM`.
    Time,
    /// A TCP port, 1 to 65535.
    Port,
    /// `true` or `false`.
    Bool,
    /// A list of addresses, networks and DNS names ([`crate::tools::targets`]).
    Targets,
    /// A list of addresses and networks, `192.0.2.0/24, 2001:db8::/32`.
    Networks,
    /// Domain controllers, `dc01.example.org, dc02.example.org`.
    Servers,
    /// Certificates to trust, as PEM text of several lines.
    Certificates,
    /// One of these words (lowercase).
    Choice(&'static [&'static str]),
    /// A whole number from `min` to `max`.
    Int {
        /// Smallest accepted.
        min: i64,
        /// Largest accepted.
        max: i64,
    },
}

/// One setting.
#[derive(Debug)]
pub struct SettingDef {
    /// Key in the `settings` table, dotted lower snake case.
    pub key: &'static str,
    /// Environment variable that seeds the first value, if any.
    pub env: Option<&'static str>,
    /// Accepted values.
    pub kind: Kind,
    /// Value used while nothing is stored (`null` = not set).
    pub default: fn() -> Value,
    /// Stored sealed, never returned by [`Settings::get`].
    pub secret: bool,
}

fn null() -> Value {
    Value::Null
}
fn yes() -> Value {
    Value::Bool(true)
}
fn no() -> Value {
    Value::Bool(false)
}
fn idle_minutes() -> Value {
    json!(480)
}
fn concurrency_icmp() -> Value {
    json!(64)
}
fn concurrency_tcp() -> Value {
    json!(128)
}
fn concurrency_http() -> Value {
    json!(128)
}
fn concurrency_dns() -> Value {
    json!(32)
}
fn concurrency_snmp() -> Value {
    json!(64)
}
fn concurrency_latency() -> Value {
    json!(500)
}
fn raw_days() -> Value {
    json!(30)
}
fn five_minute_days() -> Value {
    json!(365)
}
fn hourly_days() -> Value {
    json!(1825)
}
fn state_history_days() -> Value {
    json!(365)
}
fn digest_seconds() -> Value {
    Value::from(10)
}

fn ack_link_hours() -> Value {
    Value::from(24)
}

fn retired_after_days() -> Value {
    Value::from(30)
}

fn storm_messages() -> Value {
    Value::from(20)
}

fn openstreetmap() -> Value {
    json!("openstreetmap")
}

fn tiles_off() -> Value {
    json!("off")
}

fn backup_time() -> Value {
    json!("02:00")
}
fn backup_contents() -> Value {
    json!("full")
}
fn backup_daily() -> Value {
    json!(14)
}
fn backup_weekly() -> Value {
    json!(8)
}
fn backup_monthly() -> Value {
    json!(12)
}
fn backup_copies() -> Value {
    json!("none")
}
fn delivery_log_days() -> Value {
    json!(90)
}
fn device_configs_days() -> Value {
    json!(730)
}
fn server_name() -> Value {
    json!("Sentinel")
}
fn dark() -> Value {
    json!("dark")
}
fn smtp_port() -> Value {
    json!(587)
}

fn smtp_security() -> Value {
    json!("starttls")
}

/// Every setting. Keep in step with `v2/help/configuration.md`.
pub static REGISTRY: &[SettingDef] = &[
    SettingDef {
        key: "general.external_url",
        env: Some("SENTINEL_EXTERNAL_URL"),
        kind: Kind::Url,
        default: null,
        secret: false,
    },
    SettingDef {
        key: "general.server_name",
        env: Some("SENTINEL_SERVER_NAME"),
        kind: Kind::Text(64),
        default: server_name,
        secret: false,
    },
    SettingDef {
        key: "look.theme",
        env: None,
        kind: Kind::Choice(&["dark", "light", "system"]),
        default: dark,
        secret: false,
    },
    SettingDef {
        key: "look.fun",
        env: None,
        kind: Kind::Bool,
        default: yes,
        secret: false,
    },
    SettingDef {
        key: "look.eye",
        env: None,
        kind: Kind::Bool,
        default: yes,
        secret: false,
    },
    SettingDef {
        key: "maps.tiles",
        env: None,
        kind: Kind::Choice(&["off", "openstreetmap", "own"]),
        default: tiles_off,
        secret: false,
    },
    SettingDef {
        key: "maps.tiles_url",
        env: None,
        kind: Kind::Text(500),
        default: null,
        secret: false,
    },
    SettingDef {
        key: "maps.tiles_credit",
        env: None,
        kind: Kind::Text(200),
        default: null,
        secret: false,
    },
    // On from the start, unlike the map: nothing is sent until somebody
    // chooses Search, with the name of who gets the address below it.
    SettingDef {
        key: "maps.search",
        env: None,
        kind: Kind::Choice(&["off", "openstreetmap", "own"]),
        default: openstreetmap,
        secret: false,
    },
    SettingDef {
        key: "maps.search_url",
        env: None,
        kind: Kind::Text(500),
        default: null,
        secret: false,
    },
    SettingDef {
        key: "assistants.enabled",
        env: None,
        kind: Kind::Bool,
        default: no,
        secret: false,
    },
    // Where apps on the internet reach `/mcp`, if that is not the external
    // address: then only that needs to be published.
    SettingDef {
        key: "assistants.address",
        env: None,
        kind: Kind::Url,
        default: null,
        secret: false,
    },
    SettingDef {
        key: "smtp.host",
        env: Some("SENTINEL_SMTP_HOST"),
        kind: Kind::Text(253),
        default: null,
        secret: false,
    },
    SettingDef {
        key: "smtp.port",
        env: Some("SENTINEL_SMTP_PORT"),
        kind: Kind::Port,
        default: smtp_port,
        secret: false,
    },
    SettingDef {
        key: "smtp.security",
        env: Some("SENTINEL_SMTP_SECURITY"),
        kind: Kind::Choice(&["starttls", "tls", "none"]),
        default: smtp_security,
        secret: false,
    },
    SettingDef {
        key: "smtp.username",
        env: Some("SENTINEL_SMTP_USERNAME"),
        kind: Kind::Text(256),
        default: null,
        secret: false,
    },
    SettingDef {
        key: "smtp.password",
        env: Some("SENTINEL_SMTP_PASSWORD"),
        kind: Kind::Text(1024),
        default: null,
        secret: true,
    },
    SettingDef {
        key: "smtp.from",
        env: Some("SENTINEL_SMTP_FROM"),
        kind: Kind::Text(320),
        default: null,
        secret: false,
    },
    SettingDef {
        key: crate::heartbeat::SETTING,
        env: Some("SENTINEL_HEARTBEAT_URL"),
        kind: Kind::Url,
        default: null,
        secret: true,
    },
    SettingDef {
        key: crate::updates::SETTING,
        env: Some("SENTINEL_UPDATES_LOOK"),
        kind: Kind::Bool,
        default: yes,
        secret: false,
    },
    SettingDef {
        key: crate::on_call::SETTING,
        env: None,
        kind: Kind::Bool,
        default: no,
        secret: false,
    },
    SettingDef {
        key: "security.session_idle_minutes",
        env: Some("SENTINEL_SESSION_IDLE_MINUTES"),
        kind: Kind::Int { min: 0, max: 43_200 },
        default: idle_minutes,
        secret: false,
    },
    SettingDef {
        key: crate::accounts::local::NETWORKS,
        env: None,
        kind: Kind::Networks,
        default: null,
        secret: false,
    },
    SettingDef {
        key: crate::accounts::local::NOTICE,
        env: None,
        kind: Kind::Bool,
        default: yes,
        secret: false,
    },
    SettingDef {
        key: "security.breached_password_check_online",
        env: Some("SENTINEL_BREACHED_PASSWORD_CHECK_ONLINE"),
        kind: Kind::Bool,
        default: yes,
        secret: false,
    },
    SettingDef {
        key: "microsoft.enabled",
        env: None,
        kind: Kind::Bool,
        default: no,
        secret: false,
    },
    SettingDef {
        key: "microsoft.tenant_id",
        env: None,
        kind: Kind::Guid,
        default: null,
        secret: false,
    },
    SettingDef {
        key: "microsoft.client_id",
        env: None,
        kind: Kind::Guid,
        default: null,
        secret: false,
    },
    SettingDef {
        key: "microsoft.client_secret",
        env: None,
        kind: Kind::Text(1024),
        default: null,
        secret: true,
    },
    SettingDef {
        key: "microsoft.always_second_step",
        env: None,
        kind: Kind::Bool,
        default: no,
        secret: false,
    },
    SettingDef {
        key: "retention.metrics_raw_days",
        env: Some("SENTINEL_RETENTION_METRICS_RAW_DAYS"),
        kind: Kind::Int { min: 3, max: 3650 },
        default: raw_days,
        secret: false,
    },
    SettingDef {
        key: "retention.metrics_5m_days",
        env: Some("SENTINEL_RETENTION_METRICS_5M_DAYS"),
        kind: Kind::Int { min: 8, max: 3650 },
        default: five_minute_days,
        secret: false,
    },
    SettingDef {
        key: "retention.metrics_1h_days",
        env: Some("SENTINEL_RETENTION_METRICS_1H_DAYS"),
        kind: Kind::Int { min: 91, max: 7300 },
        default: hourly_days,
        secret: false,
    },
    SettingDef {
        key: "retention.state_history_days",
        env: Some("SENTINEL_RETENTION_STATE_HISTORY_DAYS"),
        kind: Kind::Int { min: 7, max: 3650 },
        default: state_history_days,
        secret: false,
    },
    SettingDef {
        key: "retention.delivery_log_days",
        env: Some("SENTINEL_RETENTION_DELIVERY_LOG_DAYS"),
        kind: Kind::Int { min: 7, max: 3650 },
        default: delivery_log_days,
        secret: false,
    },
    SettingDef {
        key: "retention.device_configs_days",
        env: Some("SENTINEL_RETENTION_DEVICE_CONFIGS_DAYS"),
        kind: Kind::Int { min: 30, max: 7300 },
        default: device_configs_days,
        secret: false,
    },
    SettingDef {
        key: "backup.nightly",
        env: Some("SENTINEL_BACKUP_NIGHTLY"),
        kind: Kind::Bool,
        default: yes,
        secret: false,
    },
    SettingDef {
        key: "backup.trial",
        env: Some("SENTINEL_BACKUP_TRIAL"),
        kind: Kind::Bool,
        default: yes,
        secret: false,
    },
    SettingDef {
        key: "backup.time",
        env: Some("SENTINEL_BACKUP_TIME"),
        kind: Kind::Time,
        default: backup_time,
        secret: false,
    },
    SettingDef {
        key: "directory.enabled",
        env: None,
        kind: Kind::Bool,
        default: no,
        secret: false,
    },
    SettingDef {
        key: "directory.servers",
        env: None,
        kind: Kind::Servers,
        default: null,
        secret: false,
    },
    SettingDef {
        key: "directory.account",
        env: None,
        kind: Kind::Text(256),
        default: null,
        secret: false,
    },
    SettingDef {
        key: "directory.password",
        env: None,
        kind: Kind::Text(1024),
        default: null,
        secret: true,
    },
    SettingDef {
        key: "directory.ca",
        env: None,
        kind: Kind::Certificates,
        default: null,
        secret: false,
    },
    SettingDef {
        key: "backup.contents",
        env: Some("SENTINEL_BACKUP_CONTENTS"),
        kind: Kind::Choice(&["full", "settings"]),
        default: backup_contents,
        secret: false,
    },
    SettingDef {
        key: "backup.keep_daily",
        env: Some("SENTINEL_BACKUP_KEEP_DAILY"),
        kind: Kind::Int { min: 1, max: 366 },
        default: backup_daily,
        secret: false,
    },
    SettingDef {
        key: "backup.keep_weekly",
        env: Some("SENTINEL_BACKUP_KEEP_WEEKLY"),
        kind: Kind::Int { min: 0, max: 260 },
        default: backup_weekly,
        secret: false,
    },
    SettingDef {
        key: "backup.keep_monthly",
        env: Some("SENTINEL_BACKUP_KEEP_MONTHLY"),
        kind: Kind::Int { min: 0, max: 120 },
        default: backup_monthly,
        secret: false,
    },
    SettingDef {
        key: "backup.copies",
        env: None,
        kind: Kind::Choice(&["none", "share", "s3"]),
        default: backup_copies,
        secret: false,
    },
    SettingDef {
        key: "backup.share_path",
        env: None,
        kind: Kind::Text(1024),
        default: null,
        secret: false,
    },
    SettingDef {
        key: "backup.share_user",
        env: None,
        kind: Kind::Text(256),
        default: null,
        secret: false,
    },
    SettingDef {
        key: "backup.share_password",
        env: None,
        kind: Kind::Text(1024),
        default: null,
        secret: true,
    },
    SettingDef {
        key: "backup.s3_url",
        env: None,
        kind: Kind::Url,
        default: null,
        secret: false,
    },
    SettingDef {
        key: "backup.s3_region",
        env: None,
        kind: Kind::Text(64),
        default: null,
        secret: false,
    },
    SettingDef {
        key: "backup.s3_bucket",
        env: None,
        kind: Kind::Text(63),
        default: null,
        secret: false,
    },
    SettingDef {
        key: "backup.s3_folder",
        env: None,
        kind: Kind::Text(512),
        default: null,
        secret: false,
    },
    SettingDef {
        key: "backup.s3_key_id",
        env: None,
        kind: Kind::Text(256),
        default: null,
        secret: false,
    },
    SettingDef {
        key: "backup.s3_secret",
        env: None,
        kind: Kind::Text(1024),
        default: null,
        secret: true,
    },
    SettingDef {
        key: "hosts.retired_after_days",
        env: Some("SENTINEL_HOSTS_RETIRED_AFTER_DAYS"),
        kind: Kind::Int { min: 7, max: 3650 },
        default: retired_after_days,
        secret: false,
    },
    SettingDef {
        key: "alerts.digest_seconds",
        env: Some("SENTINEL_ALERTS_DIGEST_SECONDS"),
        kind: Kind::Int { min: 0, max: 600 },
        default: digest_seconds,
        secret: false,
    },
    SettingDef {
        key: "alerts.jokes",
        env: None,
        kind: Kind::Bool,
        default: no,
        secret: false,
    },
    SettingDef {
        key: "changes.review_all",
        env: Some("SENTINEL_CHANGES_REVIEW_ALL"),
        kind: Kind::Bool,
        default: no,
        secret: false,
    },
    SettingDef {
        key: "alerts.storm_messages",
        env: Some("SENTINEL_ALERTS_STORM_MESSAGES"),
        kind: Kind::Int { min: 3, max: 1000 },
        default: storm_messages,
        secret: false,
    },
    SettingDef {
        key: "alerts.ack_link_hours",
        env: Some("SENTINEL_ALERTS_ACK_LINK_HOURS"),
        kind: Kind::Int { min: 0, max: 168 },
        default: ack_link_hours,
        secret: false,
    },
    SettingDef {
        key: crate::tools::targets::SETTING,
        env: Some("SENTINEL_TOOLS_TARGETS"),
        kind: Kind::Targets,
        default: null,
        secret: false,
    },
    SettingDef {
        key: "scheduler.concurrency_icmp",
        env: Some("SENTINEL_CONCURRENCY_ICMP"),
        kind: Kind::Int { min: 1, max: 1024 },
        default: concurrency_icmp,
        secret: false,
    },
    SettingDef {
        key: "scheduler.concurrency_tcp",
        env: Some("SENTINEL_CONCURRENCY_TCP"),
        kind: Kind::Int { min: 1, max: 2048 },
        default: concurrency_tcp,
        secret: false,
    },
    SettingDef {
        key: "scheduler.concurrency_http",
        env: Some("SENTINEL_CONCURRENCY_HTTP"),
        kind: Kind::Int { min: 1, max: 2048 },
        default: concurrency_http,
        secret: false,
    },
    SettingDef {
        key: "scheduler.concurrency_dns",
        env: Some("SENTINEL_CONCURRENCY_DNS"),
        kind: Kind::Int { min: 1, max: 1024 },
        default: concurrency_dns,
        secret: false,
    },
    SettingDef {
        key: "scheduler.concurrency_snmp",
        env: Some("SENTINEL_CONCURRENCY_SNMP"),
        kind: Kind::Int { min: 1, max: 1024 },
        default: concurrency_snmp,
        secret: false,
    },
    SettingDef {
        key: "scheduler.concurrency_latency",
        env: Some("SENTINEL_CONCURRENCY_LATENCY"),
        kind: Kind::Int { min: 1, max: 1024 },
        default: concurrency_latency,
        secret: false,
    },
];

/// Internal setting: fingerprint of the key that sealed this database's
/// secrets. Not in the registry (no env, never edited).
pub const KEY_ID_SETTING: &str = "secrets.key_id";

/// The fingerprint of the key backups are encrypted with. Like
/// [`KEY_ID_SETTING`] it is not a setting that people see. After a restore
/// it says which of the keys on this server is the right one.
pub const BACKUP_KEY_ID_SETTING: &str = "backup.key_id";

impl SettingDef {
    /// Finds a setting by key.
    pub fn find(key: &str) -> Option<&'static SettingDef> {
        REGISTRY.iter().find(|d| d.key == key)
    }

    /// Parses text (from an environment variable) into this setting's JSON
    /// value. Error messages never include the text of a secret setting.
    pub fn parse(&self, raw: &str) -> Result<Value, String> {
        let raw = raw.trim();
        let shown = if self.secret {
            "the value".to_owned()
        } else {
            format!("{raw:?}")
        };
        match self.kind {
            Kind::Url => {
                let ok = (raw.starts_with("https://") || raw.starts_with("http://"))
                    && raw.len() > "https://".len()
                    && !raw.chars().any(char::is_whitespace);
                if !ok {
                    return Err(format!(
                        "{shown} is not a URL; it must start with https:// or http://"
                    ));
                }
                Ok(json!(raw.trim_end_matches('/')))
            }
            Kind::Text(max) => {
                if raw.chars().count() > max {
                    return Err(format!("{shown} is longer than {max} characters"));
                }
                if raw.chars().any(char::is_control) {
                    return Err(format!("{shown} contains control characters"));
                }
                Ok(json!(raw))
            }
            Kind::Targets if raw.len() > 4000 => Err("the list is longer than 4000 characters".to_owned()),
            Kind::Targets => crate::tools::targets::Targets::read(raw).map(|t| json!(t.text())),
            Kind::Networks => crate::accounts::local::networks(raw).map(|all| {
                let all: Vec<String> = all.iter().map(ToString::to_string).collect();
                json!(all.join(", "))
            }),
            Kind::Servers => crate::directory::check_servers(raw).map(|t| json!(t)),
            Kind::Certificates if raw.len() > 100_000 => Err("this is too long".to_owned()),
            Kind::Certificates => match sentinel_directory::check_certificates(raw) {
                Ok(_) => Ok(json!(raw)),
                Err(e) => Err(e.to_string()),
            },
            Kind::Guid => {
                if crate::microsoft::groups::is_guid(raw) {
                    Ok(json!(raw.to_ascii_lowercase()))
                } else {
                    Err(format!(
                        "{shown} is not an ID such as 3f0a7c1e-52b8-4d6f-9c3a-1b2c3d4e5f60"
                    ))
                }
            }
            Kind::Time => match raw.split_once(':') {
                Some((h, m))
                    if h.len() == 2
                        && m.len() == 2
                        && raw.bytes().all(|b| b == b':' || b.is_ascii_digit())
                        && h < "24"
                        && m < "60" =>
                {
                    Ok(json!(raw))
                }
                _ => Err(format!("{shown} is not a time of day such as 02:00")),
            },
            Kind::Port => match raw.parse::<u16>() {
                Ok(p) if p > 0 => Ok(json!(p)),
                _ => Err(format!("{shown} is not a port number (1 to 65535)")),
            },
            Kind::Bool => match raw.to_ascii_lowercase().as_str() {
                "true" | "1" | "yes" | "on" => Ok(json!(true)),
                "false" | "0" | "no" | "off" => Ok(json!(false)),
                _ => Err(format!("{shown} is not true or false")),
            },
            Kind::Choice(words) => {
                let word = raw.to_ascii_lowercase();
                if words.contains(&word.as_str()) {
                    Ok(json!(word))
                } else {
                    Err(format!("{shown} is not one of: {}", words.join(", ")))
                }
            }
            Kind::Int { min, max } => match raw.parse::<i64>() {
                Ok(n) if (min..=max).contains(&n) => Ok(json!(n)),
                _ => Err(format!("{shown} is not a whole number from {min} to {max}")),
            },
        }
    }

    /// Checks a JSON value (from the API) against this setting's kind.
    pub fn validate(&self, value: &Value) -> Result<Value, String> {
        match (self.kind, value) {
            (_, Value::Null) => Ok(Value::Null),
            (Kind::Port | Kind::Int { .. }, Value::Number(n)) => self.parse(&n.to_string()),
            (Kind::Bool, Value::Bool(b)) => Ok(json!(b)),
            (
                Kind::Url
                | Kind::Text(_)
                | Kind::Guid
                | Kind::Time
                | Kind::Targets
                | Kind::Networks
                | Kind::Servers
                | Kind::Certificates
                | Kind::Choice(_),
                Value::String(s),
            ) => self.parse(s),
            _ => Err("has the wrong type".to_owned()),
        }
    }

    /// Only an Administrator may change it, even though others may hold
    /// *Manage settings*: password reset links are built from the address
    /// and sent through the mail server, so whoever sets those could
    /// collect the links; Microsoft and Active Directory decide who gets in
    /// as whom; where local accounts may sign in from, and who hears of it,
    /// guards the administrators; backups are
    /// for administrators altogether; the targets of the network tools guard
    /// what is next to this server; the maps' background lets everyone's
    /// browser load pictures from another server; and AI assistants open
    /// what everybody sees to programs elsewhere.
    pub fn admin_only(&self) -> bool {
        self.key == "general.external_url"
            || self.key.starts_with("smtp.")
            || self.key == crate::accounts::local::NETWORKS
            || self.key == crate::accounts::local::NOTICE
            || self.key.starts_with("microsoft.")
            || self.key.starts_with("directory.")
            || self.key.starts_with("backup.")
            || self.key == crate::tools::targets::SETTING
            || self.key.starts_with("maps.")
            || self.key.starts_with("assistants.")
    }

    fn context(&self) -> String {
        format!("setting:{}", self.key)
    }
}

/// The part of an address that says who gets the password.
fn server_of(key: &str, value: &Value) -> Value {
    match (key, value.as_str()) {
        ("backup.share_path", Some(path)) => {
            let server = path.split(['/', '\\']).find(|p| !p.trim().is_empty());
            json!(server.unwrap_or_default().trim().to_lowercase())
        }
        _ => value.clone(),
    }
}

fn place_error(key: &str, value: &Value) -> Option<String> {
    if key == "maps.tiles_url" {
        let ok = value.as_str().is_some_and(crate::maps::tiles::is_template);
        return (!ok).then(|| "Write it like https://maps.example.org/{z}/{x}/{y}.png.".to_owned());
    }
    if key == "maps.search_url" {
        let ok = value.as_str().is_some_and(crate::maps::search::is_server);
        return (!ok).then(|| "Write it like https://nominatim.example.org/search.".to_owned());
    }
    let path = value.as_str().filter(|_| key == "backup.share_path")?;
    sentinel_offsite::Smb::new(path, "anybody", "").err()?;
    Some(r"Write it like \\server\share\folder.".to_owned())
}

/// Errors from the settings service.
#[derive(Debug, thiserror::Error)]
pub enum SettingsError {
    /// Reading or writing the database failed.
    #[error(transparent)]
    Store(#[from] StoreError),
    /// Sealing or opening a secret failed.
    #[error(transparent)]
    Secrets(#[from] SecretsError),
    /// The value does not fit the setting.
    #[error("{key} {why}")]
    Invalid {
        /// The setting.
        key: &'static str,
        /// What is wrong.
        why: String,
    },
    /// Some of the values do not fit: (setting, why).
    #[error("some settings do not fit")]
    Several(Vec<(&'static str, String)>),
    /// A secret setting was read as plain, or the other way round.
    #[error("{0} is used the wrong way (secret settings go through get_secret and set_secret)")]
    Misuse(&'static str),
    /// The database's secrets were sealed with another key.
    #[error(
        "this database's secrets were encrypted with a different key (fingerprint {stored}), \
         but Sentinel started with key {loaded}. Restore the key file from the backup of the \
         secrets folder (or set SENTINEL_SECRET_KEY to the old key). If the old key is lost, \
         see \"Lost secret key\" in the configuration help"
    )]
    WrongKey {
        /// Fingerprint in the database.
        stored: String,
        /// Fingerprint of the loaded key.
        loaded: String,
    },
}

/// Reads and writes settings. Cheap to clone.
#[derive(Clone, Debug)]
pub struct Settings {
    store: Store,
    keys: Arc<KeyRing>,
}

impl Settings {
    /// The key ring, for other secrets kept in the database (MFA secrets).
    pub fn keys(&self) -> &KeyRing {
        &self.keys
    }

    /// The key ring, shared (for services that seal their own secrets).
    pub fn key_ring(&self) -> Arc<KeyRing> {
        self.keys.clone()
    }

    /// A settings service over the store, sealing secrets with `keys`.
    pub fn new(store: Store, keys: Arc<KeyRing>) -> Self {
        Self { store, keys }
    }

    /// Refuses to go on when the database's secrets were sealed with
    /// another key; records the key's fingerprint on first start. Both the
    /// first registration and a refused key are audited.
    pub async fn check_key(&self) -> Result<(), SettingsError> {
        let loaded = self.keys.key_id();
        let system = Actor::system("startup");
        let mut tx = self.store.pool().begin().await.map_err(StoreError::from)?;
        if store_settings::insert_if_absent(&mut tx, KEY_ID_SETTING, &json!(loaded), "system").await? {
            audit(
                &mut tx,
                &system,
                &Origin::default(),
                &AuditEvent {
                    action: "secrets.key_registered",
                    outcome: Outcome::Success,
                    target: None,
                    detail: json!({ "key_id": loaded }),
                },
            )
            .await?;
        }
        tx.commit().await.map_err(StoreError::from)?;

        let stored = self.store.setting(KEY_ID_SETTING).await?;
        match stored.as_ref().and_then(Value::as_str) {
            Some(s) if s == loaded => Ok(()),
            other => {
                let stored = other.unwrap_or("(unreadable)").to_owned();
                self.store
                    .audit(
                        &system,
                        &Origin::default(),
                        &AuditEvent {
                            action: "secrets.key_mismatch",
                            outcome: Outcome::Denied,
                            target: None,
                            detail: json!({ "stored_key_id": stored, "loaded_key_id": loaded }),
                        },
                    )
                    .await?;
                Err(SettingsError::WrongKey { stored, loaded })
            }
        }
    }

    /// Stores each seed whose setting has no value yet, recorded as a
    /// change by the system actor `env`. Returns the keys that were
    /// seeded; for the others the stored value wins.
    pub async fn apply_seeds(&self, seeds: &[Seed]) -> Result<Vec<&'static str>, SettingsError> {
        let mut seeded = Vec::new();
        let env = Actor::system("env");
        for seed in seeds {
            let value = match &seed.value {
                SeedValue::Plain(v) => v.clone(),
                SeedValue::Secret(s) => self.sealed(seed.def, s.expose_secret())?,
            };
            let mut tx = self.store.pool().begin().await.map_err(StoreError::from)?;
            let stored = store_settings::insert_if_absent(&mut tx, seed.def.key, &value, &env.name).await?;
            if stored {
                record_change(
                    &mut tx,
                    &env,
                    &Origin::default(),
                    &Change {
                        object_type: "setting",
                        object_id: seed.def.key,
                        action: ChangeAction::Create,
                        before: None,
                        after: Some(json!({ "value": value })),
                    },
                )
                .await?;
            }
            tx.commit().await.map_err(StoreError::from)?;
            if stored {
                tracing::info!(key = seed.def.key, "setting seeded from the environment");
                seeded.push(seed.def.key);
            } else {
                tracing::info!(
                    key = seed.def.key,
                    env = seed.def.env.unwrap_or_default(),
                    "kept the saved value; the environment variable only sets the first value \
                     (change it in Settings)"
                );
            }
        }
        Ok(seeded)
    }

    /// The current value of a plain setting: stored, else its default.
    pub async fn get(&self, def: &'static SettingDef) -> Result<Value, SettingsError> {
        if def.secret {
            return Err(SettingsError::Misuse(def.key));
        }
        Ok(self.store.setting(def.key).await?.unwrap_or_else(def.default))
    }

    /// Whether a secret setting has a value, without opening it (for the UI,
    /// which shows "set" but never the value).
    pub async fn is_secret_set(&self, def: &'static SettingDef) -> Result<bool, SettingsError> {
        if !def.secret {
            return Err(SettingsError::Misuse(def.key));
        }
        Ok(self.store.setting(def.key).await?.is_some_and(|v| !v.is_null()))
    }

    /// The plaintext of a secret setting, or `None` if not set.
    pub async fn get_secret(&self, def: &'static SettingDef) -> Result<Option<SecretString>, SettingsError> {
        if !def.secret {
            return Err(SettingsError::Misuse(def.key));
        }
        let Some(v) = self.store.setting(def.key).await? else {
            return Ok(None);
        };
        let Some(sealed) = v.get("sealed").and_then(Value::as_str) else {
            return Ok(None);
        };
        Ok(Some(self.keys.open_str(&def.context(), sealed)?))
    }

    /// Stores a plain setting after checking it, with its history and
    /// audit entry in the same transaction.
    pub async fn set(
        &self,
        def: &'static SettingDef,
        value: &Value,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<(), SettingsError> {
        if def.secret {
            return Err(SettingsError::Misuse(def.key));
        }
        let value = def
            .validate(value)
            .map_err(|why| SettingsError::Invalid { key: def.key, why })?;
        self.write(def, Some(value), actor, origin).await
    }

    /// Seals and stores a secret setting. The history shows that it
    /// changed, never the value.
    pub async fn set_secret(
        &self,
        def: &'static SettingDef,
        plaintext: &str,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<(), SettingsError> {
        if !def.secret {
            return Err(SettingsError::Misuse(def.key));
        }
        def.parse(plaintext)
            .map_err(|why| SettingsError::Invalid { key: def.key, why })?;
        let value = self.sealed(def, plaintext)?;
        self.write(def, Some(value), actor, origin).await
    }

    /// Stores several settings, secret ones too, or none of them if one does
    /// not fit. `null` or empty text goes back to the default. (The default
    /// is stored rather than the row removed: a missing row would take the
    /// environment variable again at the next start.) A value that stays
    /// the same is not recorded as a change.
    pub async fn set_many(
        &self,
        changes: &[(&'static SettingDef, Value)],
        actor: &Actor,
        origin: &Origin,
    ) -> Result<(), SettingsError> {
        let mut wrong = Vec::new();
        let mut ready = Vec::new();
        for (def, value) in changes {
            if value.is_null() || value.as_str().is_some_and(|s| s.trim().is_empty()) {
                ready.push((*def, (def.default)()));
                continue;
            }
            match (def.validate(value), value.as_str()) {
                (Err(why), _) => wrong.push((def.key, why)),
                (Ok(_), Some(plain)) if def.secret => ready.push((*def, self.sealed(def, plain)?)),
                (Ok(v), _) if def.key == "smtp.from" && !crate::mail::is_address(&v) => {
                    wrong.push((def.key, "This is not an email address.".to_owned()));
                }
                (Ok(v), _) => match place_error(def.key, &v) {
                    Some(why) => wrong.push((def.key, why)),
                    None => ready.push((*def, v)),
                },
            }
        }
        wrong.extend(self.retype(&ready).await?);
        for (keys, why) in [
            (
                ["maps.tiles", "maps.tiles_url"],
                "Type the address of your map server.",
            ),
            (
                ["maps.search", "maps.search_url"],
                "Type the address of your search server.",
            ),
        ] {
            if self.no_own_server(&ready, keys).await? && wrong.iter().all(|(k, _)| *k != keys[1]) {
                wrong.push((keys[1], why.to_owned()));
            }
        }
        if !wrong.is_empty() {
            return Err(SettingsError::Several(wrong));
        }
        let mut tx = self.store.pool().begin().await.map_err(StoreError::from)?;
        // In one order, so two saves at once cannot block each other.
        ready.sort_by_key(|(d, _)| d.key);
        for (def, value) in ready {
            Self::write_in(&mut tx, def, Some(value), actor, origin).await?;
        }
        tx.commit().await.map_err(StoreError::from)?;
        Ok(())
    }

    /// Whether the first of these would be a server of one's own that nobody
    /// named in the second.
    async fn no_own_server(
        &self,
        ready: &[(&'static SettingDef, Value)],
        keys: [&'static str; 2],
    ) -> Result<bool, SettingsError> {
        let mut now = [Value::Null, Value::Null];
        if !ready.iter().any(|(d, _)| keys.contains(&d.key)) {
            return Ok(false);
        }
        for (slot, key) in now.iter_mut().zip(keys) {
            *slot = match (ready.iter().find(|(d, _)| d.key == key), SettingDef::find(key)) {
                (Some((_, v)), _) => v.clone(),
                (None, Some(def)) => self.get(def).await?,
                (None, None) => Value::Null,
            };
        }
        Ok(now[0] == "own" && now[1].is_null())
    }

    /// A saved password goes only to the server it was typed for: which ones
    /// have to be typed again with these changes, and why.
    pub async fn retype(
        &self,
        changes: &[(&'static SettingDef, Value)],
    ) -> Result<Vec<(&'static str, String)>, SettingsError> {
        let mut out = Vec::new();
        for (secret, places, why) in [
            (
                "smtp.password",
                &["smtp.host", "smtp.security"][..],
                "Type the password again for the new mail server settings.",
            ),
            (
                "backup.share_password",
                &["backup.share_path"],
                "Type the password again for the new server.",
            ),
            (
                "backup.s3_secret",
                &["backup.s3_url"],
                "Type the secret key again for the new address.",
            ),
            (
                "directory.password",
                &["directory.servers", "directory.account"],
                "Type the password again for the new domain controllers or account.",
            ),
        ] {
            let secret = SettingDef::find(secret).ok_or(SettingsError::Misuse(secret))?;
            if changes.iter().any(|(d, _)| d.key == secret.key) || !self.is_secret_set(secret).await? {
                continue;
            }
            for (def, value) in changes.iter().filter(|(d, _)| places.contains(&d.key)) {
                let now = self.get(def).await?;
                let harmless = if def.key == "directory.servers" {
                    // Fewer servers, or another order.
                    let known = crate::directory::servers(now.as_str().unwrap_or_default());
                    crate::directory::servers(value.as_str().unwrap_or_default())
                        .iter()
                        .all(|s| known.contains(s))
                } else if def.key == "smtp.security" {
                    *value != json!("none")
                } else {
                    value.is_null()
                };
                if !harmless && server_of(def.key, &now) != server_of(def.key, value) {
                    out.push((secret.key, why.to_owned()));
                    break;
                }
            }
        }
        Ok(out)
    }

    /// Removes a setting's stored value, so its default applies again.
    pub async fn reset(
        &self,
        def: &'static SettingDef,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<(), SettingsError> {
        self.write(def, None, actor, origin).await
    }

    /// The one write path: change the row and record it, in one transaction.
    async fn write(
        &self,
        def: &'static SettingDef,
        value: Option<Value>,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<(), SettingsError> {
        let mut tx = self.store.pool().begin().await.map_err(StoreError::from)?;
        Self::write_in(&mut tx, def, value, actor, origin).await?;
        tx.commit().await.map_err(StoreError::from)?;
        Ok(())
    }

    async fn write_in(
        tx: &mut sqlx::PgConnection,
        def: &'static SettingDef,
        value: Option<Value>,
        actor: &Actor,
        origin: &Origin,
    ) -> Result<(), SettingsError> {
        let before = store_settings::get_for_update(tx, def.key).await?;
        let action = match (&before, &value) {
            (None, None) => return Ok(()),
            (Some(b), Some(v)) if b == v => return Ok(()),
            (None, Some(v)) if *v == (def.default)() => return Ok(()),
            (None, Some(_)) => ChangeAction::Create,
            (Some(_), Some(_)) => ChangeAction::Update,
            (Some(_), None) => ChangeAction::Delete,
        };
        match &value {
            Some(v) => store_settings::upsert(tx, def.key, v, &actor.name).await?,
            None => {
                store_settings::delete(tx, def.key).await?;
            }
        }
        record_change(
            tx,
            actor,
            origin,
            &Change {
                object_type: "setting",
                object_id: def.key,
                action,
                before: before.map(|v| json!({ "value": v })),
                after: value.map(|v| json!({ "value": v })),
            },
        )
        .await?;
        Ok(())
    }

    fn sealed(&self, def: &SettingDef, plaintext: &str) -> Result<Value, SettingsError> {
        Ok(json!({ "sealed": self.keys.seal_str(&def.context(), plaintext)? }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_keys_are_unique_and_well_formed() {
        let mut keys: Vec<_> = REGISTRY.iter().map(|d| d.key).collect();
        keys.sort_unstable();
        let before = keys.len();
        keys.dedup();
        assert_eq!(keys.len(), before, "duplicate setting key");
        for d in REGISTRY {
            assert!(
                d.key.split('.').all(|p| !p.is_empty()
                    && p.starts_with(|c: char| c.is_ascii_lowercase())
                    && p.chars()
                        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')),
                "{}",
                d.key
            );
            if let Some(env) = d.env {
                assert!(env.starts_with("SENTINEL_"), "{env}");
            }
            assert_ne!(d.key, KEY_ID_SETTING);
            assert_ne!(d.key, BACKUP_KEY_ID_SETTING);
        }
    }

    #[test]
    fn every_setting_is_documented() -> std::io::Result<()> {
        let help = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../help/configuration.md"
        ))?;
        for d in REGISTRY {
            assert!(
                help.contains(d.key),
                "{} missing from help/configuration.md",
                d.key
            );
            if let Some(env) = d.env {
                assert!(help.contains(env), "{env} missing from help/configuration.md");
            }
        }
        Ok(())
    }

    #[test]
    fn values_are_checked_by_kind() {
        let url = SettingDef::find("general.external_url").expect("registered");
        assert_eq!(
            url.parse("https://monitor.example.org/"),
            Ok(json!("https://monitor.example.org"))
        );
        assert!(url.parse("monitor.example.org").is_err());
        assert!(url.parse("https://").is_err());
        assert!(url.parse("https://a b").is_err());

        let port = SettingDef::find("smtp.port").expect("registered");
        assert_eq!(port.parse("25"), Ok(json!(25)));
        assert!(port.parse("0").is_err());
        assert!(port.parse("70000").is_err());
        assert_eq!(port.validate(&json!(465)), Ok(json!(465)));
        assert!(port.validate(&json!("465")).is_err());

        let security = SettingDef::find("smtp.security").expect("registered");
        assert_eq!(security.parse("TLS"), Ok(json!("tls")));
        assert!(security.parse("ssl").is_err());
        assert_eq!(security.validate(&json!("none")), Ok(json!("none")));

        let from = SettingDef::find("smtp.from").expect("registered");
        assert!(from.parse("sentinel@example.org").is_ok());
        assert!(from.parse("a\nb").is_err());
    }

    #[test]
    fn errors_for_secret_settings_do_not_echo_the_value() {
        let pw = SettingDef::find("smtp.password").expect("registered");
        let err = pw
            .parse(&format!("hunter2{}", "x".repeat(2000)))
            .expect_err("too long");
        assert!(!err.contains("hunter2"), "{err}");
    }
}
