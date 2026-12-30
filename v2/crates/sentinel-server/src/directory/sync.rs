//! Keeping up with the directory: every 15 minutes, and when asked.
//!
//! First everything is read, then everything is written in one go. If
//! anything could not be read, nothing changes: half an answer would sign
//! people out who may be here.

use std::collections::BTreeMap;
use std::time::Duration;

use sentinel_directory::{Connection, Entry, Kind};
use sentinel_store::audit::{Actor, Origin};
use sentinel_store::directory::{self as db, Group};
use uuid::Uuid;

use super::people::{bring_in, out_word, put_out, record_user_groups, user_groups_now};
use super::{ActiveDirectory, DirectoryError, MOST_PEOPLE};

/// How often.
pub const EVERY: Duration = Duration::from_secs(15 * 60);
/// While it fails.
const AGAIN: Duration = Duration::from_secs(5 * 60);

/// The name in the audit log.
pub(super) const ACTOR: &str = "Active Directory";

/// What the directory says.
struct Read {
    /// Each group's name now; `None`: gone.
    groups: Vec<(i64, Option<String>)>,
    /// Everyone in a group, and in which.
    people: BTreeMap<Uuid, (Entry, Vec<i64>)>,
    /// Accounts here that are in no group, and why.
    out: Vec<(i64, &'static str)>,
}

async fn read(
    c: &mut Connection,
    groups: &[Group],
    accounts: &[(i64, String)],
) -> Result<Read, DirectoryError> {
    let mut found = Read {
        groups: Vec::new(),
        people: BTreeMap::new(),
        out: Vec::new(),
    };
    for g in groups {
        let entry = c.by_guid(g.guid).await?;
        found.groups.push((g.id, entry.as_ref().map(|e| e.name.clone())));
        let people = match entry {
            None => Vec::new(),
            Some(e) if e.kind == Kind::Person => vec![e],
            Some(e) => match c.members(&e, MOST_PEOPLE).await {
                Err(sentinel_directory::Error::TooMany(_)) => return Err(DirectoryError::TooMany(e.name)),
                all => all?,
            },
        };
        for p in people {
            found
                .people
                .entry(p.guid)
                .or_insert_with(|| (p, Vec::new()))
                .1
                .push(g.id);
        }
    }
    for (id, guid) in accounts {
        let Ok(guid) = Uuid::parse_str(guid) else { continue };
        if found.people.contains_key(&guid) {
            continue;
        }
        found.out.push((
            *id,
            match c.by_guid(guid).await? {
                None => "gone",
                Some(e) => e.out_of_use.map_or("no_group", out_word),
            },
        ));
    }
    Ok(found)
}

impl ActiveDirectory {
    /// Brings everyone up to date. How it went is recorded.
    pub async fn sync(&self) -> Result<(), DirectoryError> {
        let _one = self.syncing.lock().await;
        let result = self.sync_now().await;
        let why = result.as_ref().err().map(|e| {
            if e.is_internal() {
                tracing::error!(error = %e, "bringing accounts up to date with Active Directory failed");
                "Sentinel had a problem of its own; its log says more.".to_owned()
            } else {
                e.to_string()
            }
        });
        let mut tx = self.store.pool().begin().await?;
        let new = db::record_sync(&mut tx, why.as_deref()).await?;
        tx.commit().await?;
        if let Some(why) = why.filter(|_| new) {
            tracing::warn!(%why, "accounts are not up to date with Active Directory");
        }
        result
    }

    async fn sync_now(&self) -> Result<(), DirectoryError> {
        let directory = self.open().await?;
        let mut conn = self.store.pool().acquire().await?;
        let groups = db::groups(&mut conn).await?;
        let accounts = db::accounts(&mut conn).await?;
        // Not kept while the directory thinks.
        drop(conn);
        let mut c = directory.connect().await?;
        let found = read(&mut c, &groups, &accounts).await;
        c.close().await;
        let found = found?;

        let (actor, origin) = (Actor::system(ACTOR), Origin::default());
        let mut tx = self.store.pool().begin().await?;
        db::lock(&mut tx).await?;
        for (id, name) in &found.groups {
            db::seen_group(&mut tx, *id, name.as_deref()).await?;
        }
        // Someone may have changed them meanwhile.
        let all = db::groups(&mut tx).await?;
        let were = user_groups_now(&mut tx).await?;
        for (person, mut mine) in found.people.into_values() {
            mine.retain(|id| all.iter().any(|g| g.id == *id));
            let why = person
                .out_of_use
                .map(out_word)
                .or_else(|| mine.is_empty().then_some("no_group"));
            match why {
                None => {
                    bring_in(&mut tx, &person, &mine, &all, &actor, &origin).await?;
                }
                // Nobody needs an account who never had one.
                Some(why) => {
                    if let Some(a) = db::account(&mut tx, db::By::Guid(person.guid)).await? {
                        put_out(&mut tx, a.id, why, &all, &actor, &origin).await?;
                    }
                }
            }
        }
        for (id, why) in found.out {
            put_out(&mut tx, id, why, &all, &actor, &origin).await?;
        }
        record_user_groups(&mut tx, &were, &actor, &origin).await?;
        tx.commit().await?;
        Ok(())
    }
}

/// Syncs every 15 minutes while it is on, at start and when
/// [`ActiveDirectory::wake`] asks.
pub fn spawn(directory: ActiveDirectory) {
    tokio::spawn(async move {
        loop {
            let wait = match directory.is_on().await {
                Ok(true) => match directory.sync().await {
                    Ok(()) => EVERY,
                    Err(_) => AGAIN,
                },
                Ok(false) => EVERY,
                Err(e) => {
                    tracing::warn!(error = %e, "reading the settings of Active Directory failed");
                    AGAIN
                }
            };
            tokio::select! {
                () = tokio::time::sleep(wait) => {}
                () = directory.wake.notified() => {}
            }
        }
    });
}
