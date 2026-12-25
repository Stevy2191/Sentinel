//! Copies of the backups elsewhere, on a share or in S3 storage (phase 4,
//! H3). What is there is compared with what is here, so nothing has to be
//! remembered: a new server given an old place adds to it. Developer notes:
//! `v2/docs/dev/backups.md`.

use std::collections::BTreeMap;
use std::time::Duration;

use secrecy::ExposeSecret;
use sentinel_backup::BackupError;
use sentinel_backup::shelf::{Kept, dated, surplus_of};
use sentinel_offsite::{Client, OffsiteError, Place, S3, Smb};
use sentinel_probes::names::ExactNames;
use sentinel_store::StoreError;
use serde_json::Value;

use super::{Backups, BackupsError, setting};
use crate::health::now;
use crate::settings::{REGISTRY, SettingDef, Settings, SettingsError};

/// How often it looks whether they are all there.
const LOOK: i64 = 3600;

/// Why there are no copies.
#[derive(Debug, thiserror::Error)]
pub enum CopiesError {
    /// The other side.
    #[error(transparent)]
    Offsite(#[from] OffsiteError),
    /// This side.
    #[error(transparent)]
    Backups(#[from] BackupsError),
}

impl From<SettingsError> for CopiesError {
    fn from(e: SettingsError) -> Self {
        Self::Backups(e.into())
    }
}

impl From<StoreError> for CopiesError {
    fn from(e: StoreError) -> Self {
        Self::Backups(e.into())
    }
}

impl From<BackupError> for CopiesError {
    fn from(e: BackupError) -> Self {
        Self::Backups(e.into())
    }
}

/// Where the copies go, from the settings with `changes` on top; `None` when
/// there are to be none.
pub async fn place(
    settings: &Settings,
    changes: &[(&'static SettingDef, Value)],
) -> Result<Option<Place>, CopiesError> {
    let text = async |key: &'static str| {
        let def = setting(key)?;
        let new = changes.iter().find(|(d, _)| d.key == key);
        let v = match new {
            Some((_, v)) => v.as_str().unwrap_or_default().to_owned(),
            None if def.secret => settings
                .get_secret(def)
                .await?
                .map(|s| s.expose_secret().to_owned())
                .unwrap_or_default(),
            None => settings.get(def).await?.as_str().unwrap_or_default().to_owned(),
        };
        Ok::<_, SettingsError>(v)
    };
    match text("backup.copies").await?.as_str() {
        "share" => Ok(Some(Place::Smb(Smb::new(
            &text("backup.share_path").await?,
            &text("backup.share_user").await?,
            &text("backup.share_password").await?,
        )?))),
        "s3" => {
            // As in `sentinel_notify::outbound`, but a file takes longer.
            let client = Client::builder()
                .user_agent(concat!("Sentinel/", env!("CARGO_PKG_VERSION")))
                .no_proxy()
                .dns_resolver(ExactNames)
                .redirect(reqwest::redirect::Policy::none())
                .connect_timeout(Duration::from_secs(10))
                .build()
                .map_err(|e| OffsiteError::new(format!("setting up HTTP failed: {e}")))?;
            Ok(Some(Place::S3(S3::new(
                client,
                &text("backup.s3_url").await?,
                &text("backup.s3_region").await?,
                &text("backup.s3_bucket").await?,
                &text("backup.s3_folder").await?,
                &text("backup.s3_key_id").await?,
                &text("backup.s3_secret").await?,
            )?)))
        }
        _ => Ok(None),
    }
}

/// Copies whenever there is a new backup or a setting has changed, and looks
/// every hour.
pub fn spawn(backups: Backups) {
    tokio::spawn(async move {
        let mut every = tokio::time::interval(Duration::from_secs(20));
        every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let (mut last, mut looked) = (None, 0);
        loop {
            every.tick().await;
            let mark = match backups.mark().await {
                Ok(m) => Some(m),
                Err(e) => {
                    tracing::warn!(error = %e, "looking for copies to make failed");
                    continue;
                }
            };
            if mark == last && now() - looked < LOOK {
                continue;
            }
            (last, looked) = (mark, now());
            if let Err(e) = backups.copy_elsewhere().await {
                tracing::warn!(error = %e, "copying the backups elsewhere failed");
            }
        }
    });
}

impl Backups {
    /// Writes a small file there, looks for it and removes it.
    pub async fn try_place(&self, place: &Place) -> Result<(), CopiesError> {
        const NAME: &str = "sentinel-test";
        self.check_place()?;
        let path = self.shelf.dir().join(".copy-test");
        std::fs::write(&path, "Sentinel can write here.\n").map_err(BackupError::io("write", &path))?;
        let put = place.put(NAME, &path).await;
        let _ = std::fs::remove_file(&path);
        put?;
        let there = place.list().await?.iter().any(|c| c.name == NAME);
        place.remove(NAME).await?;
        if !there {
            return Err(OffsiteError::new("the file that was written there is not in the list").into());
        }
        Ok(())
    }

    /// What decides whether there is something to copy: the settings, sealed
    /// as they are, and the names of the backups.
    async fn mark(&self) -> Result<(BTreeMap<&'static str, Option<Value>>, Vec<String>), StoreError> {
        let mut raw = BTreeMap::new();
        for def in REGISTRY.iter().filter(|d| d.key.starts_with("backup.")) {
            raw.insert(def.key, self.store.setting(def.key).await?);
        }
        let kept = self.shelf.list().unwrap_or_default();
        Ok((raw, kept.into_iter().map(|k| k.name).collect()))
    }

    /// Brings the copies up to date, and records how that went.
    pub async fn copy_elsewhere(&self) -> Result<(), CopiesError> {
        let place = match place(&self.settings, &[]).await {
            Ok(None) => return Ok(()),
            Ok(Some(p)) => Ok(p),
            // A setting is missing.
            Err(CopiesError::Offsite(e)) => Err(e),
            Err(e) => return Err(e),
        };
        let name = place.as_ref().map(Place::describe).unwrap_or_default();
        let done = match &place {
            Ok(p) => self.copy_to(p).await,
            Err(e) => Err(e.clone().into()),
        };
        let mut conn = self.store.pool().acquire().await.map_err(StoreError::from)?;
        match &done {
            Ok((files, bytes)) => {
                sentinel_store::backups::copied(&mut conn, &name, *files, *bytes).await?;
            }
            Err(e) => sentinel_store::backups::copying_failed(&mut conn, &name, &e.to_string()).await?,
        }
        done.map(|_| ())
    }

    /// How many are there afterwards, and their size.
    async fn copy_to(&self, place: &Place) -> Result<(i64, i64), CopiesError> {
        let (keep, zone) = (self.keep().await?, self.zone().await?);
        let here: Vec<Kept> = self
            .shelf
            .list()?
            .into_iter()
            .filter(|k| k.header.is_some())
            .collect();
        // Only what Sentinel named: the folder may hold other files.
        let mut there: BTreeMap<String, u64> = place
            .list()
            .await?
            .into_iter()
            .filter(|c| dated(&c.name).is_some())
            .map(|c| (c.name, c.bytes))
            .collect();
        let mut names: Vec<&String> = here.iter().map(|k| &k.name).chain(there.keys()).collect();
        names.sort_unstable();
        names.dedup();
        let all = names
            .into_iter()
            .filter_map(|n| dated(n).map(|(at, why)| (n.clone(), at, why)))
            .collect();
        let gone = surplus_of(all, keep, &zone);
        // The newest first: it matters most.
        for k in here.iter().filter(|k| !gone.contains(&k.name)) {
            if there.get(&k.name) == Some(&k.bytes) {
                continue;
            }
            // Removed since: there was a newer one.
            let Some(path) = self.shelf.path(&k.name) else {
                continue;
            };
            place.put(&k.name, &path).await?;
            tracing::info!(file = %k.name, to = %place.describe(), "copied a backup");
            there.insert(k.name.clone(), k.bytes);
        }
        for name in gone {
            if there.remove(&name).is_some() {
                place.remove(&name).await?;
                tracing::info!(file = %name, at = %place.describe(), "removed an old copy");
            }
        }
        let count = |n: u64| i64::try_from(n).unwrap_or(i64::MAX);
        Ok((count(there.len() as u64), count(there.values().sum())))
    }
}
