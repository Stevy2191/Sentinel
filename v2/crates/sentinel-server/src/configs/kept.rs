//! How a configuration is kept: packed, then sealed for its host.

use std::io::{Read, Write};

use flate2::Compression;
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use sentinel_configs::{Config, clean, diff};
use sentinel_ssh::System;
use sentinel_store::StoreError;
use sentinel_store::device_configs::{self as store, Kept, NewConfig};
use sqlx::PgConnection;
use zeroize::Zeroizing;

use super::ConfigError;
use super::plan::dialect;
use crate::secrets::KeyRing;

/// Parts of a change that are named, and how much of each.
const PARTS: usize = 20;
const PART: usize = 200;

fn context(host: i64) -> String {
    format!("device-config:{host}")
}

fn pack(keys: &KeyRing, host: i64, text: &str) -> Result<Vec<u8>, ConfigError> {
    let mut z = ZlibEncoder::new(Vec::new(), Compression::default());
    z.write_all(text.as_bytes())?;
    let packed = Zeroizing::new(z.finish()?);
    Ok(keys.seal(&context(host), &packed)?)
}

/// Opens one. The text has secrets in it.
pub fn open(keys: &KeyRing, host: i64, kept: &Kept) -> Result<Zeroizing<String>, ConfigError> {
    let packed = keys.open(&context(host), &kept.sealed)?;
    let mut text = Zeroizing::new(String::new());
    ZlibDecoder::new(packed.as_slice()).read_to_string(&mut text)?;
    Ok(text)
}

/// Opens one and reads it.
pub fn read(keys: &KeyRing, host: i64, kept: &Kept) -> Result<Config, ConfigError> {
    let system = System::from_key(&kept.system).ok_or(ConfigError::Unknown)?;
    Ok(Config::read(dialect(system), &open(keys, host, kept)?))
}

fn count(n: usize) -> i32 {
    i32::try_from(n).unwrap_or(i32::MAX)
}

/// What came of a copy.
enum Compared {
    Same,
    New {
        sealed: Vec<u8>,
        lines: i32,
        changed: Option<(i32, i32)>,
        sections: Vec<String>,
    },
}

fn compare(
    keys: &KeyRing,
    host: i64,
    system: System,
    sent: &str,
    last: Option<&Kept>,
) -> Result<Compared, ConfigError> {
    let text = Zeroizing::new(clean(dialect(system), sent));
    let new = Config::read(dialect(system), &text);
    // One that cannot be opened any more, after a lost key, is no reason to
    // keep none.
    let old = last.and_then(|l| read(keys, host, l).ok());
    if old.as_ref().is_some_and(|o| o.same(&new)) {
        return Ok(Compared::Same);
    }
    let changed = old.map(|o| diff(&o, &new));
    let sections = changed.iter().flat_map(|d| d.sections()).flatten();
    Ok(Compared::New {
        sealed: pack(keys, host, &text)?,
        lines: count(new.len()),
        sections: sections
            .take(PARTS)
            .map(|s| s.chars().take(PART).collect())
            .collect(),
        changed: changed.map(|d| (count(d.added), count(d.removed))),
    })
}

/// Keeps what a device sent, when it is another one than the last.
pub async fn keep(
    conn: &mut PgConnection,
    keys: &std::sync::Arc<KeyRing>,
    host: i64,
    system: System,
    sent: Zeroizing<String>,
) -> Result<(), ConfigError> {
    let last = store::kept(&mut *conn, host, None).await?;
    let id = last.as_ref().map(|l| l.id);
    let keys = keys.clone();
    // A firewall can have a hundred thousand lines.
    let done = tokio::task::spawn_blocking(move || compare(&keys, host, system, &sent, last.as_ref()))
        .await
        .map_err(|e| ConfigError::Io(std::io::Error::other(e)))??;
    match done {
        Compared::Same => {
            if let Some(id) = id {
                store::seen(conn, id).await?;
            }
        }
        Compared::New {
            sealed,
            lines,
            changed,
            sections,
        } => {
            let new = NewConfig {
                host_id: host,
                system: system.key(),
                sealed: &sealed,
                lines,
                changed,
                sections: &sections,
            };
            store::add(conn, &new).await?;
        }
    }
    Ok(())
}

impl From<StoreError> for ConfigError {
    fn from(e: StoreError) -> Self {
        Self::Store(e)
    }
}
