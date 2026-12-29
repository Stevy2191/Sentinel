//! Sentinel's own backups (phase 4, H1): every night, before an update
//! changes the database, and when somebody asks. The file, its key and
//! `pg_dump` are in `sentinel-backup`; this module decides when, records what
//! became of it and removes old ones. Developer notes:
//! `v2/docs/dev/backups.md`; user-facing: `v2/help/backups.md`.

pub mod copies;
pub mod desk;
pub mod restore;
pub mod update;

use std::fs::File;
use std::io::BufWriter;
use std::sync::Arc;
use std::time::Duration;

use jiff::Timestamp;
use jiff::civil::Time;
use jiff::tz::TimeZone;
use secrecy::ExposeSecret;
use sentinel_backup::BackupError;
use sentinel_backup::file::{Contents, FORMAT, Header, Reason, Sealed, Writer};
use sentinel_backup::key::BackupKey;
use sentinel_backup::pg::{self, Target};
use sentinel_backup::shelf::{Keep, Shelf};
use sentinel_store::audit::{Actor, Origin};
use sentinel_store::backups::{Run, Trial, Versions};
use sentinel_store::{Store, StoreError};

use crate::config::Config;
use crate::health::now;
use crate::secrets::{SecretsError, load_or_create_backup_key};
use crate::settings::{BACKUP_KEY_ID_SETTING, SettingDef, Settings, SettingsError};

/// After a nightly backup failed, the next try.
const RETRY: i64 = 3600;

/// How often a backup is tried: once a week, and a while less, so that the
/// hour does not wander.
const TRIAL_EVERY: i64 = 7 * 86_400 - 6 * 3600;

/// Why there is no backup.
#[derive(Debug, thiserror::Error)]
pub enum BackupsError {
    /// Another one runs; two at once would only slow each other down.
    #[error("another backup is running; wait until it is done")]
    Busy,
    /// There is nowhere to put them.
    #[error(
        "there is no place for backups: {0}. With Docker Compose, get the newest compose.yaml, which \
         has a volume for them (see \"Backups\" in Help)"
    )]
    NoPlace(BackupError),
    /// The database is empty.
    #[error("the database is empty; there is nothing to back up yet")]
    Empty,
    /// The backup itself.
    #[error(transparent)]
    Backup(#[from] BackupError),
    /// The backup key.
    #[error(transparent)]
    Key(#[from] SecretsError),
    /// The database.
    #[error(transparent)]
    Store(#[from] StoreError),
    /// Settings.
    #[error(transparent)]
    Settings(#[from] SettingsError),
}

/// A backup that was made.
#[derive(Debug, Clone)]
pub struct Made {
    /// Its file name.
    pub name: String,
    /// Its size.
    pub bytes: u64,
    /// How long it took.
    pub seconds: i64,
}

/// Makes backups. Cheap to clone.
#[derive(Debug, Clone)]
pub struct Backups {
    store: Store,
    settings: Settings,
    shelf: Shelf,
    key: Arc<BackupKey>,
    from: Target,
    config: Arc<Config>,
}

fn setting(key: &'static str) -> Result<&'static SettingDef, SettingsError> {
    SettingDef::find(key).ok_or(SettingsError::Misuse(key))
}

impl Backups {
    /// With the server's configuration; makes the backup key on first use.
    pub fn new(config: &Config, store: Store, settings: Settings) -> Result<Self, BackupsError> {
        let password = config.database_password.as_ref().map(|p| p.expose_secret());
        Ok(Self {
            store,
            settings,
            shelf: Shelf::new(&config.backup_dir),
            key: Arc::new(load_or_create_backup_key(
                config.backup_key.as_ref(),
                &config.secrets_dir,
            )?),
            from: Target::new(
                config.database_url.expose_secret(),
                password,
                config.pg_dir.clone(),
            )?,
            config: Arc::new(config.clone()),
        })
    }

    /// The database they are of.
    pub fn store(&self) -> &Store {
        &self.store
    }

    /// Where they are.
    pub fn shelf(&self) -> &Shelf {
        &self.shelf
    }

    /// The key they are encrypted with.
    pub fn key(&self) -> &BackupKey {
        &self.key
    }

    /// Tells the database which key its backups are made with, so that
    /// [`crate::secrets::adopt`] finds it after a restore.
    pub async fn register_key(&self) -> Result<(), StoreError> {
        let id = serde_json::json!(self.key.id());
        if self.store.setting(BACKUP_KEY_ID_SETTING).await?.as_ref() != Some(&id) {
            self.store
                .set_setting(BACKUP_KEY_ID_SETTING, &id, "system")
                .await?;
        }
        Ok(())
    }

    /// Whether there is a place for them.
    pub fn check_place(&self) -> Result<(), BackupsError> {
        self.shelf.check().map_err(BackupsError::NoPlace)
    }

    /// What to back up, from the settings.
    pub async fn contents(&self) -> Result<Contents, BackupsError> {
        let v = self.settings.get(setting("backup.contents")?).await?;
        Ok(v.as_str().and_then(Contents::from_word).unwrap_or(Contents::Full))
    }

    async fn keep(&self) -> Result<Keep, BackupsError> {
        let mut n = [0_usize; 3];
        let keys = ["backup.keep_daily", "backup.keep_weekly", "backup.keep_monthly"];
        for (n, key) in n.iter_mut().zip(keys) {
            let v = self.settings.get(setting(key)?).await?;
            // Unreadable: rather keep too many.
            *n = v.as_u64().and_then(|v| usize::try_from(v).ok()).unwrap_or(366);
        }
        Ok(Keep {
            daily: n[0],
            weekly: n[1],
            monthly: n[2],
        })
    }

    async fn zone(&self) -> Result<TimeZone, BackupsError> {
        let mut conn = self.store.pool().acquire().await.map_err(StoreError::from)?;
        let name = sentinel_store::folders::top_time_zone(&mut conn).await?;
        Ok(TimeZone::get(&name).unwrap_or(TimeZone::UTC))
    }

    /// Makes a backup, records what became of it and removes those that are
    /// no longer kept. `asked_by` is empty for Sentinel itself.
    pub async fn run(
        &self,
        reason: Reason,
        contents: Contents,
        asked_by: &str,
    ) -> Result<Made, BackupsError> {
        let started = now();
        let made = self.make(reason, contents, started).await;
        if matches!(made, Err(BackupsError::Busy)) {
            return made;
        }
        let run = self.outcome(reason, contents, asked_by, started, &made);
        if let Err(e) = self.record(&run).await {
            tracing::warn!(error = %e, "recording a backup failed");
        }
        if made.is_ok() {
            self.prune().await;
        }
        made
    }

    /// The backup before the database is changed for a new version. The
    /// record of it may need that change, so it is given back for
    /// [`Backups::record`] afterwards.
    pub async fn before_update(&self) -> Result<Run, BackupsError> {
        let started = now();
        // All of it: the older version cannot use the changed database.
        let made = self.make(Reason::Update, Contents::Full, started).await;
        let run = self.outcome(Reason::Update, Contents::Full, "", started, &made);
        made.map(|_| run)
    }

    fn outcome(
        &self,
        reason: Reason,
        contents: Contents,
        asked_by: &str,
        started_at: i64,
        made: &Result<Made, BackupsError>,
    ) -> Run {
        match made {
            Ok(m) => tracing::info!(file = %m.name, bytes = m.bytes, seconds = m.seconds, "backup made"),
            Err(e) => tracing::error!(error = %e, reason = reason.word(), "backup failed"),
        }
        let made = made.as_ref();
        Run {
            reason: reason.word().to_owned(),
            contents: contents.word().to_owned(),
            asked_by: asked_by.to_owned(),
            started_at,
            finished_at: now(),
            file: made.ok().map(|m| m.name.clone()),
            bytes: made.ok().map(|m| i64::try_from(m.bytes).unwrap_or(i64::MAX)),
            error: made.err().map(ToString::to_string),
        }
    }

    /// Records what became of a backup.
    pub async fn record(&self, run: &Run) -> Result<(), StoreError> {
        let mut conn = self.store.pool().acquire().await?;
        sentinel_store::backups::record(&mut conn, run).await
    }

    async fn prune(&self) {
        let gone = async {
            let (keep, zone) = (self.keep().await?, self.zone().await?);
            Ok::<_, BackupsError>(self.shelf.prune(keep, &zone)?)
        };
        match gone.await {
            Ok(names) if names.is_empty() => {}
            Ok(names) => tracing::info!(files = names.join(", "), "removed old backups"),
            Err(e) => tracing::warn!(error = %e, "removing old backups failed"),
        }
    }

    async fn make(&self, reason: Reason, contents: Contents, started: i64) -> Result<Made, BackupsError> {
        self.check_place()?;
        let versions = self.store.versions().await?.ok_or(BackupsError::Empty)?;
        let (shelf, key, from) = (self.shelf.clone(), self.key.clone(), self.from.clone());
        let secret_key = self.settings.keys().for_backup();
        // A thread of its own, not one of the runtime's: a server that stops
        // does not wait for it, and pg_dump ends when nobody reads it.
        let (tell, told) = tokio::sync::oneshot::channel();
        std::thread::spawn(move || {
            let sealed = Sealed { secret_key };
            let _ = tell.send(write(
                &shelf, &key, &from, reason, contents, started, &versions, &sealed,
            ));
        });
        told.await
            .unwrap_or_else(|_| Err(BackupError::TimedOut("the backup").into()))
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "one step, told apart only by its thread"
)]
fn write(
    shelf: &Shelf,
    key: &BackupKey,
    from: &Target,
    reason: Reason,
    contents: Contents,
    started: i64,
    versions: &Versions,
    sealed: &Sealed,
) -> Result<Made, BackupsError> {
    // Held until the end, also against a command in another process.
    let _lock = lock(shelf)?;
    shelf.tidy();
    let header = Header {
        format: FORMAT,
        created_at: started,
        reason,
        contents,
        sentinel: sentinel_core::VERSION.to_owned(),
        schema: versions.schema,
        postgres: versions.postgres.clone(),
        timescale: versions.timescale.clone(),
        backup_key_id: key.id(),
    };
    let draft = shelf.start(started, reason)?;
    let mut out = Writer::new(BufWriter::new(&draft.file), key, &header, sealed)?;
    pg::dump(from, contents, &mut out, pg::LIMIT)?;
    out.finish().map_err(BackupError::io("write", shelf.dir()))?;
    let bytes = draft
        .file
        .metadata()
        .map_err(BackupError::io("read", shelf.dir()))?
        .len();
    Ok(Made {
        name: draft.keep()?,
        bytes,
        seconds: now() - started,
    })
}

fn lock(shelf: &Shelf) -> Result<File, BackupsError> {
    let path = shelf.dir().join(".lock");
    let file = File::create(&path).map_err(BackupError::io("write", &path))?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(std::fs::TryLockError::WouldBlock) => Err(BackupsError::Busy),
        Err(std::fs::TryLockError::Error(e)) => Err(BackupError::io("lock", &path)(e).into()),
    }
}

/// The last time before `now` that a nightly backup was to be made. Pure.
/// A time that the clocks skip counts an hour later; one that comes twice,
/// the first time.
pub(crate) fn last_due(now: i64, at: Time, zone: &TimeZone) -> i64 {
    let today = Timestamp::from_second(now)
        .unwrap_or_default()
        .to_zoned_datetime(zone.clone())
        .date();
    [Some(today), today.yesterday().ok()]
        .into_iter()
        .flatten()
        .filter_map(|d| d.to_datetime(at).to_zoned_datetime(zone.clone()).ok())
        .map(|z| z.timestamp().as_second())
        .find(|t| *t <= now)
        .unwrap_or(now)
}

/// Makes the nightly backups. One that was missed because the server was off
/// is made at the next start.
pub fn spawn(backups: Backups) {
    tokio::spawn(async move {
        let mut every = tokio::time::interval(Duration::from_secs(60));
        let (mut failed, mut looked) = (0, 0);
        loop {
            every.tick().await;
            if now() - looked >= 3600 {
                looked = now();
                match backups.store.forget_before_restore().await {
                    Ok(false) => {}
                    Ok(true) => tracing::info!("removed the database from before the last restore"),
                    Err(e) => {
                        tracing::warn!(error = %e, "removing the database from before a restore failed")
                    }
                }
            }
            if now() - failed < RETRY {
                continue;
            }
            match backups.nightly().await {
                Ok(()) => {
                    if let Err(e) = backups.weekly_trial().await {
                        failed = now();
                        tracing::warn!(error = %e, "trying a backup failed");
                    }
                }
                Err(BackupsError::Busy) => {}
                // Said once an hour, by `run` or here.
                Err(e) => {
                    failed = now();
                    if matches!(e, BackupsError::Store(_) | BackupsError::Settings(_)) {
                        tracing::warn!(error = %e, "looking for the nightly backup failed");
                    }
                }
            }
        }
    });
}

impl Backups {
    /// Makes the nightly backup if it is time.
    pub async fn nightly(&self) -> Result<(), BackupsError> {
        if self.settings.get(setting("backup.nightly")?).await?.as_bool() != Some(true) {
            return Ok(());
        }
        // A server that is not set up has nothing to lose.
        if self.store.user_count().await? == 0 {
            return Ok(());
        }
        let at = self.settings.get(setting("backup.time")?).await?;
        let at: Time = at
            .as_str()
            .and_then(|t| t.parse().ok())
            .unwrap_or(Time::constant(2, 0, 0, 0));
        let due = last_due(now(), at, &self.zone().await?);
        let made = self.shelf.list().unwrap_or_default();
        let is_made = |h: &Header| h.reason == Reason::Nightly && h.created_at >= due;
        if made.iter().filter_map(|k| k.header.as_ref()).any(is_made) {
            return Ok(());
        }
        self.run(Reason::Nightly, self.contents().await?, "")
            .await
            .map(|_| ())
    }
}

impl Backups {
    /// Tries the newest backup, if none was tried for a week. Needs room for
    /// a second database.
    pub async fn weekly_trial(&self) -> Result<(), BackupsError> {
        if self.settings.get(setting("backup.trial")?).await?.as_bool() != Some(true) {
            return Ok(());
        }
        let started = now();
        // One that was uploaded may be of another key, or of a newer Sentinel.
        let fits = |h: &Header| {
            h.schema <= sentinel_store::restore::newest_migration()
                && matches!(restore::known_key(&self.config, h), Ok(Some(_)))
        };
        let kept = self.shelf.list().unwrap_or_default();
        let Some(newest) = kept.into_iter().find(|k| k.header.as_ref().is_some_and(fits)) else {
            return Ok(());
        };
        let mut conn = self.store.pool().acquire().await.map_err(StoreError::from)?;
        let last = sentinel_store::backups::trials(&mut conn).await?;
        // One that failed is tried again as soon as there is another backup.
        if last.first().is_some_and(|t| {
            started - t.started_at < TRIAL_EVERY && (t.error.is_none() || t.file == newest.name)
        }) {
            return Ok(());
        }
        let size = sentinel_store::health::db_stats(&mut conn).await?.size_bytes;
        drop(conn);
        let need = u64::try_from(size).unwrap_or(0) * 5 / 4 + (1 << 30);
        let free = crate::machine::current().disk.map(|d| d.free_bytes);
        let done = match free {
            Some(free) if free < need => Err(format!(
                "there is not enough room to try it: it needs {} MB, and {} MB are free",
                need >> 20,
                free >> 20
            )),
            _ => match restore::trial(&self.config, &self.shelf.dir().join(&newest.name)).await {
                Err(restore::RestoreFailed::Other(BackupsError::Busy)) => return Ok(()),
                r => r.map_err(|e| e.to_string()),
            },
        };
        match &done {
            Ok(d) => tracing::info!(file = %newest.name, hosts = d.hosts, "tried a backup: it restores"),
            Err(e) => tracing::error!(file = %newest.name, error = %e, "a backup does not restore"),
        }
        let trial = Trial {
            file: newest.name,
            started_at: started,
            finished_at: now(),
            hosts: done.as_ref().ok().map(|d| d.hosts),
            error: done.err(),
        };
        let mut conn = self.store.pool().acquire().await.map_err(StoreError::from)?;
        Ok(sentinel_store::backups::record_trial(&mut conn, &trial).await?)
    }
}

/// Audits a backup made by a command.
pub async fn audit_command(store: &Store, made: &Made) -> Result<(), StoreError> {
    use sentinel_store::audit::{AuditEvent, Outcome};
    store
        .audit(
            &Actor::system("backup command"),
            &Origin::default(),
            &AuditEvent {
                action: "backup.create",
                outcome: Outcome::Success,
                target: None,
                detail: serde_json::json!({ "file": made.name, "bytes": made.bytes }),
            },
        )
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> i64 {
        text.parse::<Timestamp>().map_or(0, |t| t.as_second())
    }

    #[test]
    fn when_the_last_one_was_due() -> anyhow::Result<()> {
        let zone = TimeZone::get("America/Chicago")?;
        let two = Time::constant(2, 0, 0, 0);
        // 01:59 and 02:00 in the morning, in winter.
        let night = |now: &str| last_due(at(now), two, &zone);
        assert_eq!(night("2026-12-25T07:59:00Z"), at("2026-12-24T08:00:00Z"));
        assert_eq!(night("2026-12-25T08:00:00Z"), at("2026-12-25T08:00:00Z"));
        assert_eq!(night("2026-12-25T23:00:00Z"), at("2026-12-25T08:00:00Z"));
        // 2027-03-14: there is no 02:00, so it is 03:00.
        assert_eq!(night("2027-03-14T12:00:00Z"), at("2027-03-14T08:00:00Z"));
        // 2026-11-01: 01:30 comes twice; once is enough.
        let half = Time::constant(1, 30, 0, 0);
        for now in ["2026-11-01T06:40:00Z", "2026-11-01T07:40:00Z"] {
            assert_eq!(last_due(at(now), half, &zone), at("2026-11-01T06:30:00Z"));
        }
        Ok(())
    }
}
