//! The MIB library as it is now (phase 3, G1). It is read when someone needs
//! it and let go when nobody has for a while. Developer notes:
//! `v2/docs/dev/mibs.md`.

use std::sync::{Arc, PoisonError, RwLock};
use std::time::{Duration, Instant};

use sentinel_mibs::{Mibs, Text};
use sentinel_store::mib_files::{self, MibSource};
use sentinel_store::{Store, StoreError};
use sqlx::PgConnection;
use tokio::sync::Semaphore;

/// How long reading may take. What takes longer goes on by itself, as a
/// thread cannot be stopped, and nothing else is read until it is done.
const LONGEST: Duration = Duration::from_secs(30);
/// How long it stays in memory after it was last used.
const IDLE: Duration = Duration::from_secs(600);

/// In the names of values that are passwords.
const PASSWORDS: [&str; 6] = [
    "community",
    "password",
    "passwd",
    "passphrase",
    "secret",
    "privatekey",
];

/// Whether the name of a text in a MIB says that it is a password. Makers have
/// places of their own for them, which only their names tell.
pub fn names_secret(name: &str) -> bool {
    let name = name.to_lowercase();
    // `tacacsServerKey`, `wlanPsk`.
    name.ends_with("key") || name.ends_with("psk") || PASSWORDS.iter().any(|p| name.contains(p))
}

/// Whether a text at this number may be a password: devices keep them there,
/// or its name says so.
pub fn secret(library: &Mibs, oid: &[u32]) -> bool {
    let called = |e: sentinel_mibs::Entry| e.base == "OCTET STRING" && names_secret(&e.name);
    sentinel_profiles::format::secret(oid).is_some() || library.entry_of(oid).is_some_and(called)
}

/// Reads one at a time: it takes a processor and memory.
static ONE: Semaphore = Semaphore::const_new(1);
static NOW: RwLock<Option<Held>> = RwLock::new(None);

struct Held {
    /// Which files it was read from ([`mib_files::stamp`]).
    stamp: String,
    mibs: Arc<Mibs>,
    used: Instant,
}

/// The library is not to be had.
#[derive(Debug, thiserror::Error)]
pub enum MibError {
    /// Reading takes too long.
    #[error("Reading the MIB files takes too long.")]
    Slow,
    /// They cannot be read.
    #[error("{0}")]
    Read(String),
    /// The database.
    #[error(transparent)]
    Store(#[from] StoreError),
}

fn held(stamp: &str) -> Option<Arc<Mibs>> {
    let mut now = NOW.write().unwrap_or_else(PoisonError::into_inner);
    let h = now.as_mut().filter(|h| h.stamp == stamp)?;
    h.used = Instant::now();
    Some(Arc::clone(&h.mibs))
}

/// Keeps it for the next one who asks.
pub fn keep(stamp: String, mibs: Arc<Mibs>) {
    let used = Instant::now();
    let before = NOW
        .write()
        .unwrap_or_else(PoisonError::into_inner)
        .replace(Held { stamp, mibs, used });
    if before.is_some() {
        // Its watcher looks after this one too.
        return;
    }
    tokio::spawn(async {
        loop {
            tokio::time::sleep(IDLE / 10).await;
            let mut now = NOW.write().unwrap_or_else(PoisonError::into_inner);
            if now.as_ref().is_none_or(|h| h.used.elapsed() > IDLE) {
                *now = None;
                return;
            }
        }
    });
}

/// Reads these files and those that ship.
pub async fn read(files: Vec<MibSource>) -> Result<Arc<Mibs>, MibError> {
    let start = Instant::now();
    let slot = tokio::time::timeout(LONGEST, ONE.acquire())
        .await
        .map_err(|_| MibError::Slow)?
        .map_err(|_| MibError::Slow)?;
    let reading = tokio::task::spawn_blocking(move || {
        // Held until it is really done.
        let _slot = slot;
        let texts: Vec<Text> = files
            .into_iter()
            .map(|f| Text {
                file: f.file_name,
                modules: f.modules,
                text: f.source.into(),
            })
            .collect();
        Mibs::read(&texts)
    });
    let left = LONGEST.saturating_sub(start.elapsed());
    match tokio::time::timeout(left, reading).await {
        Ok(Ok(Ok(mibs))) => Ok(Arc::new(mibs)),
        Ok(Ok(Err(e))) => Err(MibError::Read(e.to_string())),
        Ok(Err(e)) => Err(MibError::Read(e.to_string())),
        Err(_) => Err(MibError::Slow),
    }
}

/// The library with all that is in the database.
pub async fn current(store: &Store) -> Result<Arc<Mibs>, MibError> {
    let mut conn = store.pool().acquire().await.map_err(StoreError::from)?;
    let stamp = mib_files::stamp(&mut conn).await?;
    if let Some(mibs) = held(&stamp) {
        return Ok(mibs);
    }
    let files = mib_files::sources(&mut conn).await?;
    drop(conn);
    let mibs = read(files).await?;
    keep(stamp, Arc::clone(&mibs));
    Ok(mibs)
}

/// The library as it will be when this transaction is done, with its stamp
/// for [`keep`].
pub async fn after(conn: &mut PgConnection) -> Result<(String, Arc<Mibs>), MibError> {
    let stamp = mib_files::stamp(conn).await?;
    let mibs = read(mib_files::sources(conn).await?).await?;
    Ok((stamp, mibs))
}
