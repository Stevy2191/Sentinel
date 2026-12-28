//! Restores (phase 4, H2). The server becomes the one the backup was made
//! on: its database, its secret key and its backup key. All of it happens
//! beside the database in use; only a complete and checked one takes its
//! place. A restore that fails changes nothing.
//!
//! Whoever runs this cannot change the running server's memory, and need not:
//! the server notices that its database was replaced and starts anew
//! ([`Store::replaced`]).

use std::fs::File;
use std::path::Path;

use secrecy::ExposeSecret;
use sentinel_backup::BackupError;
use sentinel_backup::file::{Contents, Header, Reader, Sealed, peek};
use sentinel_backup::key::BackupKey;
use sentinel_backup::pg::{self, Target};
use sentinel_backup::shelf::Shelf;
use sentinel_store::restore::{Databases, RestoreError, Restored, newest_migration};
use sentinel_store::{DbConfig, Store, StoreError};

use super::{BackupsError, lock};
use crate::config::Config;
use crate::secrets::{self, SecretKey, SecretsError};
use crate::settings::{BACKUP_KEY_ID_SETTING, KEY_ID_SETTING};

/// Why a backup was not restored.
#[derive(Debug, thiserror::Error)]
pub enum RestoreFailed {
    /// Made by a newer version.
    #[error(
        "this backup was made by a newer Sentinel ({0}). Update this server first, then restore the backup"
    )]
    Newer(String),
    /// It needs a key that is not here.
    #[error("this backup was made with another backup key ({0}); enter the key that belongs to it")]
    KeyNeeded(String),
    /// The secret key is set from outside, to another one.
    #[error(
        "SENTINEL_SECRET_KEY is set to another key than the one the backup was made with. Remove it from \
         the environment and start Sentinel again; the key in the backup is used then"
    )]
    SecretKeySet,
    /// The database in the backup does not belong to the key in it.
    #[error("the backup does not fit together: its database was used with another secret key")]
    WrongSecretKey,
    /// The file or its key.
    #[error(transparent)]
    Backup(#[from] BackupError),
    /// Keys on this server.
    #[error(transparent)]
    Key(#[from] SecretsError),
    /// The database server.
    #[error(transparent)]
    Database(#[from] RestoreError),
    /// The rest.
    #[error(transparent)]
    Other(#[from] BackupsError),
}

impl From<StoreError> for RestoreFailed {
    fn from(e: StoreError) -> Self {
        Self::Database(e.into())
    }
}

/// How the server reaches its database, from its configuration.
pub fn db_config(config: &Config, max_connections: u32) -> DbConfig {
    DbConfig {
        url: config.database_url.expose_secret().to_owned(),
        password: config
            .database_password
            .as_ref()
            .map(|p| p.expose_secret().to_owned()),
        max_connections,
        wait: config.database_wait,
    }
}

/// What a backup says about itself, for the question whether to restore it.
pub fn look(file: &Path) -> Result<Header, RestoreFailed> {
    let header = peek(File::open(file).map_err(BackupError::io("read", file))?)?;
    if header.schema > newest_migration() {
        return Err(RestoreFailed::Newer(header.sentinel));
    }
    Ok(header)
}

/// The key for a backup, if this server has it: its own one, or one from
/// before a restore.
pub fn known_key(config: &Config, header: &Header) -> Result<Option<BackupKey>, SecretsError> {
    secrets::known_backup_key(
        config.backup_key.as_ref(),
        &config.secrets_dir,
        &header.backup_key_id,
    )
}

/// What was restored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Done {
    /// Hosts in it.
    pub hosts: i64,
    /// People in it.
    pub people: i64,
    /// Where its audit log is broken, if it is.
    pub audit_log_broken: bool,
}

/// Restores `file`. The server that uses the database starts anew by itself
/// after this returns.
pub async fn restore(
    config: &Config,
    file: &Path,
    key: BackupKey,
    asked_by: &str,
) -> Result<Done, RestoreFailed> {
    let header = look(file)?;
    // The key is checked before anything is touched.
    let open = File::open(file).map_err(BackupError::io("read", file))?;
    let (reader, sealed) = Reader::open(open, &key)?;
    let secret = SecretKey::from_base64(&sealed.secret_key, "the key in the backup")?;
    if let Some(set) = &config.secret_key
        && SecretKey::from_base64(set.expose_secret(), "SENTINEL_SECRET_KEY")?.key_id() != secret.key_id()
    {
        return Err(RestoreFailed::SecretKeySet);
    }
    // No backup is made meanwhile; without a place for them none is anyway.
    let shelf = Shelf::new(&config.backup_dir);
    let _lock = match shelf.check() {
        Ok(()) => Some(lock(&shelf)?),
        Err(_) => None,
    };
    let mut databases = Databases::connect(&db_config(config, 4)).await?;
    // The keys lie ready before the databases change places. Which of them
    // counts, the database says: see `secrets::adopt`.
    let ready = secrets::lay_ready(&config.secrets_dir, &secret, &key)?;
    let restored = into_new(config, &mut databases, header, reader, &sealed, file, asked_by).await;
    let result = match restored {
        Ok((store, done)) => databases.swap(store).await.map(|()| done).map_err(Into::into),
        Err(e) => Err(e),
    };
    if result.is_err() {
        ready.remove();
        if let Err(e) = databases.abandon().await {
            tracing::warn!(error = %e, "removing the unfinished database failed");
        }
    }
    result
}

/// Restores `file` beside the database in use, checks it like a real restore
/// and throws it away again.
pub async fn trial(config: &Config, file: &Path) -> Result<Done, RestoreFailed> {
    let header = look(file)?;
    let key = known_key(config, &header)?.ok_or(BackupError::WrongKeyOrDamaged)?;
    let open = File::open(file).map_err(BackupError::io("read", file))?;
    let (reader, sealed) = Reader::open(open, &key)?;
    let shelf = Shelf::new(&config.backup_dir);
    let _lock = lock(&shelf)?;
    let mut databases = Databases::connect(&db_config(config, 4)).await?;
    let result = into_new(config, &mut databases, header, reader, &sealed, file, "").await;
    let result = match result {
        Ok((store, done)) => {
            store.pool().close().await;
            Ok(done)
        }
        Err(e) => Err(e),
    };
    databases.abandon().await?;
    result
}

async fn into_new(
    config: &Config,
    databases: &mut Databases,
    header: Header,
    mut reader: Reader<File>,
    sealed: &Sealed,
    file: &Path,
    asked_by: &str,
) -> Result<(Store, Done), RestoreFailed> {
    databases.prepare(&header.timescale).await?;
    let to = Target::new(
        config.database_url.expose_secret(),
        config.database_password.as_ref().map(|p| p.expose_secret()),
        config.pg_dir.clone(),
    )?
    .database(&databases.restoring());
    let (tell, told) = tokio::sync::oneshot::channel();
    std::thread::spawn(move || {
        let _ = tell.send(pg::restore(&to, &mut reader, pg::LIMIT));
    });
    told.await.unwrap_or(Err(BackupError::TimedOut("pg_restore")))?;

    let store = databases
        .open_restored(header.contents == Contents::Settings, header.created_at)
        .await?;
    let checked = check(&store, sealed).await?;
    let stored = serde_json::json!(header.backup_key_id);
    store
        .set_setting(BACKUP_KEY_ID_SETTING, &stored, "restore")
        .await?;
    let name = file
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    store
        .settle_restored(&Restored {
            backup_at: header.created_at,
            contents: header.contents.word().to_owned(),
            file: name,
            asked_by: asked_by.to_owned(),
        })
        .await?;
    Ok((store, checked))
}

/// Whether the restored database is one that Sentinel can work with.
async fn check(store: &Store, sealed: &Sealed) -> Result<Done, RestoreFailed> {
    let secret = SecretKey::from_base64(&sealed.secret_key, "the key in the backup")?;
    let used = store.setting(KEY_ID_SETTING).await?;
    if used.is_some_and(|k| k.as_str() != Some(secret.key_id().as_str())) {
        return Err(RestoreFailed::WrongSecretKey);
    }
    let (hosts, people) = store.restored_counts().await?;
    // A log that was broken before must not make the backup useless.
    let audit_log_broken = store.verify_audit_chain().await?.is_some();
    Ok(Done {
        hosts,
        people,
        audit_log_broken,
    })
}

/// Goes back to the database from before the last restore.
pub async fn undo(config: &Config) -> Result<(), RestoreFailed> {
    Ok(Databases::connect(&db_config(config, 4)).await?.undo().await?)
}
