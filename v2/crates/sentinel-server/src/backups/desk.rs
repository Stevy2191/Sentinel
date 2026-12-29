//! Backups for the web interface: what runs now, and what became of the last
//! thing somebody started. A backup or a restore takes longer than a
//! request may, so it goes on by itself and the page asks how it is.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use sentinel_backup::BackupError;
use sentinel_backup::file::{Contents, Header, Reason};
use sentinel_backup::key::BackupKey;
use sentinel_store::StoreError;
use sentinel_store::audit::{Actor, AuditEvent, Origin, Outcome};
use serde::Serialize;
use serde_json::json;
use utoipa::ToSchema;

use super::restore::{self, RestoreFailed};
use super::{Backups, BackupsError};
use crate::config::Config;
use crate::health::now;

/// What somebody started.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum Work {
    /// A backup.
    Backup,
    /// A restore. When it is done the server starts anew.
    Restore,
    /// The backup before an update.
    Update,
}

/// A piece of work that runs or ran.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Job {
    /// Which.
    pub what: Work,
    /// Began (Unix seconds).
    pub started_at: i64,
    /// It still runs.
    pub running: bool,
    /// Why it failed.
    pub error: Option<String>,
    /// Ended (Unix seconds).
    #[serde(skip)]
    pub ended_at: i64,
}

/// Whether a backup can be restored from the web interface.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Fit {
    /// Yes.
    Ready,
    /// Made with a key that is not on this server. Only the command takes
    /// another key: whoever can make a file that opens here could read every
    /// password that Sentinel stores, which no administrator can.
    OtherKey,
    /// Made by a newer Sentinel.
    Newer,
}

/// The backup sent to an empty server.
#[derive(Debug)]
struct First {
    /// The id of its upload.
    id: String,
    /// The file, once it is complete.
    file: Option<PathBuf>,
}

/// See the module's documentation. Cheap to clone.
#[derive(Debug, Clone)]
pub struct Desk {
    backups: Backups,
    config: Arc<Config>,
    job: Arc<Mutex<Option<Job>>>,
    first: Arc<Mutex<Option<First>>>,
}

impl Desk {
    /// With the server's configuration.
    pub fn new(backups: Backups, config: Arc<Config>) -> Self {
        Self {
            backups,
            config,
            job: Arc::default(),
            first: Arc::default(),
        }
    }

    /// The backups themselves.
    pub fn backups(&self) -> &Backups {
        &self.backups
    }

    /// What runs, or ran last.
    pub fn job(&self) -> Option<Job> {
        self.job.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    pub(super) fn begin(&self, what: Work) -> Result<(), BackupsError> {
        let mut job = self.job.lock().unwrap_or_else(PoisonError::into_inner);
        if job.as_ref().is_some_and(|j| j.running) {
            return Err(BackupsError::Busy);
        }
        *job = Some(Job {
            what,
            started_at: now(),
            running: true,
            error: None,
            ended_at: 0,
        });
        Ok(())
    }

    pub(super) fn end(&self, error: Option<String>) {
        if let Some(j) = &mut *self.job.lock().unwrap_or_else(PoisonError::into_inner) {
            j.running = false;
            j.error = error;
            j.ended_at = now();
        }
    }

    /// Whether this backup can be restored here.
    pub fn fit(&self, header: &Header) -> Fit {
        if header.schema > sentinel_store::restore::newest_migration() {
            return Fit::Newer;
        }
        match restore::known_key(&self.config, header) {
            Ok(Some(_)) => Fit::Ready,
            _ => Fit::OtherKey,
        }
    }

    /// Starts a backup.
    pub fn back_up(&self, contents: Contents, actor: Actor, origin: Origin) -> Result<(), BackupsError> {
        self.backups.check_place()?;
        self.begin(Work::Backup)?;
        let desk = self.clone();
        tokio::spawn(async move {
            let made = desk.backups.run(Reason::Manual, contents, &actor.name).await;
            if let Ok(m) = &made {
                let detail = json!({ "file": m.name, "bytes": m.bytes });
                if let Err(e) = desk.audit("backup.create", &actor, &origin, detail).await {
                    tracing::error!(error = %e, "writing a backup to the audit log failed");
                }
            }
            desk.end(made.err().map(|e| e.to_string()));
        });
        Ok(())
    }

    /// Starts a restore. When it succeeds, the server ends by itself.
    pub async fn restore(&self, file: PathBuf, actor: Actor, origin: Origin) -> Result<(), RestoreFailed> {
        let header = restore::look(&file)?;
        let Some(key) = restore::known_key(&self.config, &header)? else {
            return Err(RestoreFailed::KeyNeeded(header.backup_key_id));
        };
        self.restore_with(file, key, actor, origin).await
    }

    async fn restore_with(
        &self,
        file: PathBuf,
        key: BackupKey,
        actor: Actor,
        origin: Origin,
    ) -> Result<(), RestoreFailed> {
        self.begin(Work::Restore)?;
        // In the database that is about to go, which stays for a week; the
        // new one gets its own entry.
        let name = file
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let logged = self
            .audit("backup.restore_started", &actor, &origin, json!({ "file": name }))
            .await;
        if let Err(e) = logged {
            self.end(Some(e.to_string()));
            return Err(e.into());
        }
        let desk = self.clone();
        tokio::spawn(async move {
            match restore::restore(&desk.config, &file, key, &actor.name).await {
                // Still running, for whoever asks: until the server has
                // started anew, nothing here is right any more.
                Ok(_) => {}
                Err(e) => {
                    tracing::error!(error = %e, "the restore failed; nothing was changed");
                    desk.end(Some(e.to_string()));
                }
            }
        });
        Ok(())
    }

    /// Begins an upload to a server without accounts; whoever asks has shown
    /// the setup code. From then on its id, which nobody can guess, is enough.
    pub fn first_upload(&self) -> Result<String, BackupsError> {
        let id = self.start_upload()?;
        *self.first.lock().unwrap_or_else(PoisonError::into_inner) = Some(First {
            id: id.clone(),
            file: None,
        });
        Ok(id)
    }

    /// Whether this is the upload that [`Desk::first_upload`] began.
    pub fn is_first(&self, id: &str) -> bool {
        let first = self.first.lock().unwrap_or_else(PoisonError::into_inner);
        first.as_ref().is_some_and(|f| f.id == id)
    }

    /// Restores it with a key of another server. There is nothing here yet
    /// that the backup's maker could get at (see [`Fit::OtherKey`]).
    pub async fn restore_first(
        &self,
        id: &str,
        key: BackupKey,
        actor: Actor,
        origin: Origin,
    ) -> Result<(), RestoreFailed> {
        let shelf = self.backups.shelf();
        let file = {
            let mut first = self.first.lock().unwrap_or_else(PoisonError::into_inner);
            let first = first
                .as_mut()
                .filter(|f| f.id == id)
                .ok_or(BackupError::NotABackup)?;
            match &first.file {
                // A second try, after one that failed.
                Some(file) => file.clone(),
                None => {
                    let name = shelf.finish_upload(id)?;
                    first.file.insert(shelf.dir().join(name)).clone()
                }
            }
        };
        let header = restore::look(&file)?;
        if key.id() != header.backup_key_id {
            return Err(BackupError::WrongKeyOrDamaged.into());
        }
        self.restore_with(file, key, actor, origin).await
    }

    /// Begins an upload and gives its id.
    pub fn start_upload(&self) -> Result<String, BackupsError> {
        let mut bytes = [0_u8; 16];
        getrandom::fill(&mut bytes).map_err(|e| BackupError::Random(e.to_string()))?;
        let id: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        let shelf = self.backups.shelf();
        shelf.start_upload(&id).map_err(BackupsError::NoPlace)?;
        Ok(id)
    }

    /// Writes to the audit log.
    pub async fn audit(
        &self,
        action: &str,
        actor: &Actor,
        origin: &Origin,
        detail: serde_json::Value,
    ) -> Result<(), StoreError> {
        self.backups
            .store()
            .audit(
                actor,
                origin,
                &AuditEvent {
                    action,
                    outcome: Outcome::Success,
                    target: None,
                    detail,
                },
            )
            .await?;
        Ok(())
    }

    /// Adds a part to an upload; `at` is how much is there already, so that
    /// a part sent twice does not count twice.
    pub fn add_part(&self, id: &str, at: u64, part: &[u8]) -> Result<u64, BackupError> {
        use std::io::{Seek, SeekFrom, Write};
        let path = self.backups.shelf().upload(id).ok_or(BackupError::NotABackup)?;
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .map_err(BackupError::io("write", &path))?;
        let write = |f: &mut std::fs::File| {
            // What an interrupted part left is written again.
            if f.metadata()?.len() < at {
                return Err(std::io::Error::other("a part of the upload is missing"));
            }
            f.set_len(at)?;
            f.seek(SeekFrom::Start(at))?;
            f.write_all(part)?;
            Ok(at + part.len() as u64)
        };
        write(&mut f).map_err(BackupError::io("write", &path))
    }
}
