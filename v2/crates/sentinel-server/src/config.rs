//! Server configuration from environment variables.
//!
//! Everything is read once at startup and checked together: a bad start
//! lists every problem at once, each naming its variable, instead of
//! stopping at the first. Values that hold secrets (the database URL, the
//! secret key) can also be given as a file with the `_FILE` suffix, for
//! Docker and Kubernetes secrets, and are never printed.
//!
//! Variables that seed settings (see [`crate::settings::REGISTRY`]) are
//! checked here too; they set a setting's first value only.
//! The full list is in `v2/help/configuration.md`.

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

use secrecy::{ExposeSecret, SecretString};
use serde_json::Value;

use crate::settings::{REGISTRY, SettingDef};

/// Default folder for the generated key file.
pub const DEFAULT_SECRETS_DIR: &str = "/var/lib/sentinel/secrets";

/// Default folder of the built web UI.
pub const DEFAULT_WEB_DIR: &str = "/usr/share/sentinel/web";

/// Default folder of the backups.
pub const DEFAULT_BACKUP_DIR: &str = "/var/lib/sentinel/backups";

/// Every variable the server reads (settings seeds are added from the
/// registry). Anything else starting with `SENTINEL_` gets a warning, which
/// catches typos.
const VARS: &[&str] = &[
    "SENTINEL_DATABASE_URL",
    "SENTINEL_DATABASE_URL_FILE",
    "SENTINEL_DATABASE_PASSWORD",
    "SENTINEL_DATABASE_PASSWORD_FILE",
    "SENTINEL_DATABASE_MAX_CONNECTIONS",
    "SENTINEL_DATABASE_WAIT_SECONDS",
    "SENTINEL_LISTEN",
    "SENTINEL_SECRETS_DIR",
    "SENTINEL_SECRET_KEY",
    "SENTINEL_SECRET_KEY_FILE",
    "SENTINEL_WEB_DIR",
    "SENTINEL_TRUSTED_PROXIES",
    "SENTINEL_CHECKS",
    "SENTINEL_BACKUP_DIR",
    "SENTINEL_BACKUP_KEY",
    "SENTINEL_BACKUP_KEY_FILE",
    "SENTINEL_BACKUP_BEFORE_UPDATE",
    "SENTINEL_PG_DIR",
    "SENTINEL_BUILD",
    "SENTINEL_V1_DATABASE_URL",
    "SENTINEL_V1_DATABASE_URL_FILE",
];

/// A setting's first value, taken from its environment variable.
#[derive(Debug, Clone)]
pub struct Seed {
    /// The setting.
    pub def: &'static SettingDef,
    /// Its value. Secret settings arrive as a JSON string and are sealed
    /// before they are stored.
    pub value: SeedValue,
}

/// A seed's value, kept secret where the setting is.
#[derive(Clone)]
pub enum SeedValue {
    /// A plain setting's JSON value.
    Plain(Value),
    /// A secret setting's text.
    Secret(SecretString),
}

impl std::fmt::Debug for SeedValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Plain(v) => write!(f, "Plain({v})"),
            Self::Secret(_) => f.write_str("Secret(redacted)"),
        }
    }
}

/// The server's startup configuration.
#[derive(Debug, Clone)]
pub struct Config {
    /// `SENTINEL_DATABASE_URL`. Holds a password; never print it.
    pub database_url: SecretString,
    /// `SENTINEL_DATABASE_PASSWORD`: the database password on its own, used
    /// in place of one in the URL. Any characters work, with no URL escaping.
    pub database_password: Option<SecretString>,
    /// `SENTINEL_DATABASE_MAX_CONNECTIONS`, default 20.
    pub database_max_connections: u32,
    /// `SENTINEL_DATABASE_WAIT_SECONDS`, default 60.
    pub database_wait: Duration,
    /// `SENTINEL_LISTEN`, default `127.0.0.1:3101`.
    pub listen: SocketAddr,
    /// `SENTINEL_SECRETS_DIR`, default [`DEFAULT_SECRETS_DIR`].
    pub secrets_dir: PathBuf,
    /// `SENTINEL_WEB_DIR`, default [`DEFAULT_WEB_DIR`]: the built web UI.
    pub web_dir: PathBuf,
    /// `SENTINEL_TRUSTED_PROXIES`: proxies whose `X-Forwarded-*` headers
    /// are believed. Default: this machine only (loopback).
    pub trusted_proxies: Vec<ipnet::IpNet>,
    /// `SENTINEL_CHECKS`, default `on`. `off` serves the UI and API without
    /// running any check (the demo database, a restored copy).
    pub checks: bool,
    /// `SENTINEL_SECRET_KEY`; when set, no key file is used.
    pub secret_key: Option<SecretString>,
    /// `SENTINEL_BACKUP_DIR`, default [`DEFAULT_BACKUP_DIR`].
    pub backup_dir: PathBuf,
    /// `SENTINEL_BACKUP_KEY`; when set, no backup key file is used.
    pub backup_key: Option<SecretString>,
    /// `SENTINEL_BACKUP_BEFORE_UPDATE`, default `on`: back up before a new
    /// version changes the database.
    pub backup_before_update: bool,
    /// `SENTINEL_PG_DIR`: a folder with `pg_dump` and `pg_restore` in `bin`
    /// and what they need in `lib`. Unset: they are on the `PATH`.
    pub pg_dir: Option<PathBuf>,
    /// `SENTINEL_V1_DATABASE_URL`: Sentinel 1's database, only for the
    /// command `compare-v1`. Holds a password; never print it.
    pub v1_database_url: Option<SecretString>,
    /// First values for settings, from their environment variables.
    pub seeds: Vec<Seed>,
    /// `SENTINEL_*` variables that Sentinel does not know (likely typos).
    pub unknown_vars: Vec<String>,
}

/// Every problem found in the environment, one per line.
#[derive(Debug, thiserror::Error)]
#[error("the server configuration has {} problem(s):\n  - {}", .0.len(), .0.join("\n  - "))]
pub struct ConfigErrors(pub Vec<String>);

impl Config {
    /// Reads the process environment.
    pub fn from_env() -> Result<Self, ConfigErrors> {
        Self::from_vars(std::env::vars_os().filter_map(|(k, v)| {
            // Non-UTF-8 values are reported as a problem below.
            let k = k.into_string().ok()?;
            Some((k, v.into_string().unwrap_or_else(|_| "\u{FFFD}".to_owned())))
        }))
    }

    /// Reads configuration from name/value pairs (the environment, or a
    /// test's list).
    pub fn from_vars(vars: impl IntoIterator<Item = (String, String)>) -> Result<Self, ConfigErrors> {
        let vars: BTreeMap<String, String> = vars
            .into_iter()
            .filter(|(k, _)| k.starts_with("SENTINEL_"))
            .collect();
        let mut errors = Vec::new();
        let get = |name: &str| vars.get(name).map(String::as_str).filter(|v| !v.is_empty());

        for (k, v) in &vars {
            if v.contains('\u{FFFD}') {
                errors.push(format!("{k} is not valid UTF-8 text"));
            }
        }

        let database_url = secret_var(&vars, "SENTINEL_DATABASE_URL", &mut errors);
        if database_url.is_none() && !errors.iter().any(|e| e.contains("SENTINEL_DATABASE_URL")) {
            errors.push(
                "SENTINEL_DATABASE_URL is not set; it must point at PostgreSQL 16 with \
                 TimescaleDB, for example postgres://sentinel:PASSWORD@db:5432/sentinel"
                    .to_owned(),
            );
        }
        if let Some(url) = &database_url {
            let u = url.expose_secret();
            if !(u.starts_with("postgres://") || u.starts_with("postgresql://")) {
                errors.push("SENTINEL_DATABASE_URL must start with postgres:// or postgresql://".to_owned());
            }
        }

        let database_password = secret_var(&vars, "SENTINEL_DATABASE_PASSWORD", &mut errors);

        let database_max_connections = number(
            get("SENTINEL_DATABASE_MAX_CONNECTIONS"),
            "SENTINEL_DATABASE_MAX_CONNECTIONS",
            20,
            1,
            1000,
            &mut errors,
        );
        let wait = number(
            get("SENTINEL_DATABASE_WAIT_SECONDS"),
            "SENTINEL_DATABASE_WAIT_SECONDS",
            60,
            0,
            3600,
            &mut errors,
        );

        let listen = match get("SENTINEL_LISTEN") {
            None => SocketAddr::from(([127, 0, 0, 1], 3101)),
            Some(v) => v.parse().unwrap_or_else(|_| {
                errors.push(format!(
                    "SENTINEL_LISTEN is {v:?}; it must be an address and port such as \
                     127.0.0.1:3101 or 0.0.0.0:3101"
                ));
                SocketAddr::from(([127, 0, 0, 1], 3101))
            }),
        };

        let secrets_dir = PathBuf::from(get("SENTINEL_SECRETS_DIR").unwrap_or(DEFAULT_SECRETS_DIR));
        if !secrets_dir.is_absolute() {
            errors.push(format!(
                "SENTINEL_SECRETS_DIR is {:?}; it must be an absolute path",
                secrets_dir.display().to_string()
            ));
        }
        let secret_key = secret_var(&vars, "SENTINEL_SECRET_KEY", &mut errors);
        let web_dir = PathBuf::from(get("SENTINEL_WEB_DIR").unwrap_or(DEFAULT_WEB_DIR));
        let trusted_proxies = match get("SENTINEL_TRUSTED_PROXIES") {
            None => crate::api::security::default_trusted_proxies(),
            Some(v) if v.trim().eq_ignore_ascii_case("none") => Vec::new(),
            Some(v) => parse_networks(v).unwrap_or_else(|bad| {
                errors.push(format!(
                    "SENTINEL_TRUSTED_PROXIES: {bad:?} is not an address or network; use a \
                     comma-separated list such as 10.20.9.5, 172.18.0.0/16, or none"
                ));
                Vec::new()
            }),
        };

        let mut on = |name: &str| match get(name).map(str::to_ascii_lowercase).as_deref() {
            None | Some("on") => true,
            Some("off") => false,
            Some(v) => {
                errors.push(format!("{name} is {v:?}; it must be on or off"));
                true
            }
        };
        let checks = on("SENTINEL_CHECKS");
        let backup_before_update = on("SENTINEL_BACKUP_BEFORE_UPDATE");
        let backup_dir = PathBuf::from(get("SENTINEL_BACKUP_DIR").unwrap_or(DEFAULT_BACKUP_DIR));
        let pg_dir = get("SENTINEL_PG_DIR").map(PathBuf::from);
        for (name, dir) in [
            ("SENTINEL_BACKUP_DIR", Some(&backup_dir)),
            ("SENTINEL_PG_DIR", pg_dir.as_ref()),
        ] {
            if let Some(dir) = dir.filter(|d| !d.is_absolute()) {
                errors.push(format!(
                    "{name} is {:?}; it must be an absolute path",
                    dir.display().to_string()
                ));
            }
        }
        let backup_key = secret_var(&vars, "SENTINEL_BACKUP_KEY", &mut errors);
        let v1_database_url = secret_var(&vars, "SENTINEL_V1_DATABASE_URL", &mut errors);

        let mut seeds = Vec::new();
        for def in REGISTRY {
            let Some(env) = def.env else { continue };
            let Some(raw) = get(env) else { continue };
            match def.parse(raw) {
                Ok(v) if def.secret => seeds.push(Seed {
                    def,
                    value: SeedValue::Secret(SecretString::from(v.as_str().unwrap_or_default().to_owned())),
                }),
                Ok(v) => seeds.push(Seed {
                    def,
                    value: SeedValue::Plain(v),
                }),
                Err(why) => errors.push(format!("{env}: {why}")),
            }
        }

        let unknown_vars = vars
            .keys()
            .filter(|k| !VARS.contains(&k.as_str()) && !REGISTRY.iter().any(|d| d.env == Some(k.as_str())))
            .filter(|k| !k.starts_with("SENTINEL_TEST_"))
            .cloned()
            .collect();

        if !errors.is_empty() {
            return Err(ConfigErrors(errors));
        }
        Ok(Self {
            database_url: database_url.unwrap_or_else(|| SecretString::from(String::new())),
            database_password,
            database_max_connections,
            database_wait: Duration::from_secs(wait.into()),
            listen,
            secrets_dir,
            web_dir,
            trusted_proxies,
            checks,
            secret_key,
            backup_dir,
            backup_key,
            backup_before_update,
            pg_dir,
            v1_database_url,
            seeds,
            unknown_vars,
        })
    }
}

/// Parses `10.20.9.5, 172.18.0.0/16` (single addresses become /32 or
/// /128). Returns the first bad entry on error.
fn parse_networks(text: &str) -> Result<Vec<ipnet::IpNet>, String> {
    text.split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| {
            s.parse::<ipnet::IpNet>()
                .or_else(|_| s.parse::<std::net::IpAddr>().map(ipnet::IpNet::from))
                .map(|n| n.trunc())
                .map_err(|_| s.to_owned())
        })
        .collect()
}

/// A secret given either directly (`NAME`) or as a file (`NAME_FILE`).
fn secret_var(vars: &BTreeMap<String, String>, name: &str, errors: &mut Vec<String>) -> Option<SecretString> {
    let file_name = format!("{name}_FILE");
    let direct = vars.get(name).filter(|v| !v.is_empty());
    let file = vars.get(&file_name).filter(|v| !v.is_empty());
    match (direct, file) {
        (Some(_), Some(_)) => {
            errors.push(format!("set either {name} or {file_name}, not both"));
            None
        }
        (Some(v), None) => Some(SecretString::from(v.clone())),
        (None, Some(path)) => match std::fs::read_to_string(path) {
            Ok(text) => Some(SecretString::from(text.trim_end_matches(['\n', '\r']).to_owned())),
            Err(e) => {
                errors.push(format!("{file_name}: cannot read {path}: {e}"));
                None
            }
        },
        (None, None) => None,
    }
}

fn number(raw: Option<&str>, name: &str, default: u32, min: u32, max: u32, errors: &mut Vec<String>) -> u32 {
    match raw {
        None => default,
        Some(v) => match v.trim().parse::<u32>() {
            Ok(n) if (min..=max).contains(&n) => n,
            _ => {
                errors.push(format!(
                    "{name} is {v:?}; it must be a whole number from {min} to {max}"
                ));
                default
            }
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vars(list: &[(&str, &str)]) -> Vec<(String, String)> {
        list.iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    const URL: (&str, &str) = ("SENTINEL_DATABASE_URL", "postgres://sentinel:pw@db:5432/sentinel");

    #[test]
    fn defaults_need_only_the_database_url() -> anyhow::Result<()> {
        let c = Config::from_vars(vars(&[URL, ("PATH", "/usr/bin")]))?;
        assert_eq!(c.listen, SocketAddr::from(([127, 0, 0, 1], 3101)));
        assert_eq!(c.database_max_connections, 20);
        assert_eq!(c.database_wait, Duration::from_secs(60));
        assert_eq!(c.secrets_dir, PathBuf::from(DEFAULT_SECRETS_DIR));
        assert!(c.secret_key.is_none());
        assert!(c.seeds.is_empty());
        assert!(c.unknown_vars.is_empty());
        assert!(c.checks);
        Ok(())
    }

    #[test]
    fn checks_can_be_switched_off() -> anyhow::Result<()> {
        assert!(!Config::from_vars(vars(&[URL, ("SENTINEL_CHECKS", "Off")]))?.checks);
        assert!(Config::from_vars(vars(&[URL, ("SENTINEL_CHECKS", "on")]))?.checks);
        Ok(())
    }

    #[test]
    fn every_problem_is_reported_at_once() {
        let err = Config::from_vars(vars(&[
            ("SENTINEL_LISTEN", "everywhere"),
            ("SENTINEL_CHECKS", "maybe"),
            ("SENTINEL_DATABASE_MAX_CONNECTIONS", "0"),
            ("SENTINEL_DATABASE_WAIT_SECONDS", "soon"),
            ("SENTINEL_SECRETS_DIR", "relative/path"),
            ("SENTINEL_EXTERNAL_URL", "monitor.example.org"),
        ]))
        .expect_err("bad config");
        let msg = err.to_string();
        for needle in [
            "SENTINEL_DATABASE_URL is not set",
            "SENTINEL_LISTEN",
            "SENTINEL_CHECKS",
            "SENTINEL_DATABASE_MAX_CONNECTIONS",
            "SENTINEL_DATABASE_WAIT_SECONDS",
            "SENTINEL_SECRETS_DIR",
            "SENTINEL_EXTERNAL_URL",
        ] {
            assert!(msg.contains(needle), "missing {needle} in:\n{msg}");
        }
        assert_eq!(err.0.len(), 7, "{msg}");
    }

    #[test]
    fn the_database_password_can_be_given_on_its_own() -> anyhow::Result<()> {
        let c = Config::from_vars(vars(&[
            ("SENTINEL_DATABASE_URL", "postgres://sentinel@db:5432/sentinel"),
            ("SENTINEL_DATABASE_PASSWORD", "a/b@c:d#e"),
        ]))?;
        assert_eq!(
            c.database_password.as_ref().map(|p| p.expose_secret().to_owned()),
            Some("a/b@c:d#e".to_owned())
        );
        assert!(Config::from_vars(vars(&[URL]))?.database_password.is_none());
        Ok(())
    }

    #[test]
    fn secrets_are_never_printed() -> anyhow::Result<()> {
        let c = Config::from_vars(vars(&[
            (
                "SENTINEL_DATABASE_URL",
                "postgres://sentinel:hunter2-db@db/sentinel",
            ),
            ("SENTINEL_SECRET_KEY", "hunter2-key"),
            ("SENTINEL_DATABASE_PASSWORD", "hunter2-dbpw"),
            ("SENTINEL_SMTP_PASSWORD", "hunter2-smtp"),
        ]))?;
        let debug = format!("{c:?}");
        assert!(!debug.contains("hunter2"), "{debug}");
        Ok(())
    }

    #[test]
    fn a_bad_url_is_reported_without_echoing_it() {
        let err = Config::from_vars(vars(&[("SENTINEL_DATABASE_URL", "mysql://u:hunter2@db/x")]))
            .expect_err("bad scheme");
        let msg = err.to_string();
        assert!(msg.contains("postgres://"), "{msg}");
        assert!(!msg.contains("hunter2"), "{msg}");
    }

    #[test]
    fn trusted_proxies_default_to_loopback_and_can_be_listed() -> anyhow::Result<()> {
        let c = Config::from_vars(vars(&[URL]))?;
        let local: std::net::IpAddr = "127.0.0.1".parse()?;
        let lan: std::net::IpAddr = "10.20.0.1".parse()?;
        assert!(c.trusted_proxies.iter().any(|n| n.contains(&local)));
        assert!(!c.trusted_proxies.iter().any(|n| n.contains(&lan)));

        let c = Config::from_vars(vars(&[
            URL,
            ("SENTINEL_TRUSTED_PROXIES", "10.20.9.5, 172.18.0.0/16"),
        ]))?;
        assert_eq!(c.trusted_proxies.len(), 2);
        let c = Config::from_vars(vars(&[URL, ("SENTINEL_TRUSTED_PROXIES", "none")]))?;
        assert!(c.trusted_proxies.is_empty());

        let err = Config::from_vars(vars(&[
            URL,
            ("SENTINEL_TRUSTED_PROXIES", "10.20.9.5, proxy.example.org"),
        ]))
        .expect_err("bad entry");
        assert!(err.to_string().contains("proxy.example.org"), "{err}");
        Ok(())
    }

    #[test]
    fn secrets_can_come_from_files() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("db-url");
        std::fs::write(&path, "postgres://sentinel:pw@db/sentinel\n")?;
        let p = path.display().to_string();
        let c = Config::from_vars(vars(&[("SENTINEL_DATABASE_URL_FILE", &p)]))?;
        assert_eq!(
            c.database_url.expose_secret(),
            "postgres://sentinel:pw@db/sentinel"
        );

        let err = Config::from_vars(vars(&[URL, ("SENTINEL_DATABASE_URL_FILE", &p)])).expect_err("both");
        assert!(err.to_string().contains("not both"), "{err}");
        Ok(())
    }

    #[test]
    fn setting_seeds_are_parsed_and_unknown_vars_listed() -> anyhow::Result<()> {
        let c = Config::from_vars(vars(&[
            URL,
            ("SENTINEL_EXTERNAL_URL", "https://monitor.example.org/"),
            ("SENTINEL_LISTNE", "typo"),
            ("SENTINEL_TEST_DATABASE_URL", "ignored"),
        ]))?;
        assert_eq!(c.seeds.len(), 1);
        assert_eq!(c.seeds[0].def.key, "general.external_url");
        assert!(
            matches!(&c.seeds[0].value, SeedValue::Plain(v) if v == "https://monitor.example.org"),
            "{:?}",
            c.seeds[0].value
        );
        assert_eq!(c.unknown_vars, vec!["SENTINEL_LISTNE".to_owned()]);
        Ok(())
    }
}
