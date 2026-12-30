//! The button "Update Sentinel" on the page About. Sentinel may not touch
//! Docker: it makes a backup, then puts a file among its backups, and a small
//! service of the machine (`deploy/update.sh`) does the rest and tells here how
//! it goes. Developer notes: `v2/docs/dev/updates.md`.

use std::fs;
use std::io::Read;
use std::path::Path;

use sentinel_backup::file::{Contents, Reason};
use sentinel_store::audit::{Actor, Origin};
use serde::{Deserialize, Serialize};
use serde_json::json;
use utoipa::ToSchema;

use super::BackupsError;
use super::desk::{Desk, Work};
use crate::health::{now, uptime};

/// That it is there asks for an update.
const WANTED: &str = "update-wanted";
/// What the service tells.
const STATUS: &str = "update-status";
/// The service picks up a wish at once (seconds).
const PATIENCE: i64 = 60;
/// Longer than an update can take (seconds); then the service was stopped.
const LONGEST: i64 = 2 * 3600;
/// How long the page tells what became of it (seconds).
const TOLD: i64 = 86_400;
/// The backup of an update counts for the start of the new version when it is
/// this young (seconds).
const YOUNG: i64 = 3600;

/// How far an update is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = UpdateStep)]
pub enum Step {
    /// The backup is being made.
    BackingUp,
    /// The new version is being downloaded.
    Downloading,
    /// The new version is about to start.
    Restarting,
    /// The new version runs; the service sees whether it works.
    Checking,
    /// Done.
    Updated,
    /// It did not work.
    Failed,
}

/// An update that is under way, or the last one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct Progress {
    /// How far.
    pub step: Step,
    /// Since when (Unix seconds).
    pub at: i64,
    /// Why it failed.
    pub error: Option<String>,
}

impl Progress {
    fn new(step: Step, at: i64) -> Self {
        Self {
            step,
            at,
            error: None,
        }
    }

    fn failed(at: i64, why: impl Into<String>) -> Self {
        Self {
            step: Step::Failed,
            at,
            error: Some(why.into()),
        }
    }

    /// Not at its end yet.
    fn runs(&self) -> bool {
        !matches!(self.step, Step::Updated | Step::Failed)
    }
}

/// What the service tells.
#[derive(Debug, Deserialize)]
struct Status {
    state: String,
    at: i64,
}

fn status(dir: &Path) -> Option<Status> {
    let mut text = String::new();
    let file = fs::File::open(dir.join(STATUS)).ok()?;
    file.take(1024).read_to_string(&mut text).ok()?;
    serde_json::from_str(&text).ok()
}

/// Whether the service of the machine is there.
pub fn is_ready(desk: &Desk) -> bool {
    status(desk.backups().shelf().dir()).is_some()
}

/// How far the service is, in our words. Pure.
fn tell(s: &Status, now: i64, uptime: i64) -> Option<Progress> {
    let since = now - s.at;
    let failed = |why: &str| Some(Progress::failed(s.at, why));
    let told = match s.state.as_str() {
        "downloading" | "restarting" if since > LONGEST => {
            failed("The update stopped halfway. On the server, \"journalctl -u sentinel-update\" shows why.")
        }
        "downloading" => Some(Progress::new(Step::Downloading, s.at)),
        // This one started since then, so it is the new one.
        "restarting" if uptime < since => Some(Progress::new(Step::Checking, s.at)),
        "restarting" => Some(Progress::new(Step::Restarting, s.at)),
        "updated" => Some(Progress::new(Step::Updated, s.at)),
        "same" => failed(
            "There was nothing newer to download. If SENTINEL_IMAGE is set in .env, Sentinel stays at that version.",
        ),
        "no_download" => failed("The new version could not be downloaded. Can the server reach ghcr.io?"),
        "no_folder" => failed(
            "The folder with Sentinel's compose.yaml was not found. Run \"sudo sh setup.sh --updates on\" in it.",
        ),
        "went_back" => failed(
            "The new version did not start, so the one before runs again. On the server, \
             \"journalctl -u sentinel-update\" shows why.",
        ),
        "slow" | "broken" => failed(
            "The new version did not start in time. On the server, \"journalctl -u sentinel-update\" shows why.",
        ),
        _ => None,
    };
    told.filter(|p| p.runs() || since < TOLD)
}

/// The update that is under way, or what became of the last one.
pub fn progress(desk: &Desk) -> Option<Progress> {
    let dir = desk.backups().shelf().dir();
    let of_service = status(dir).and_then(|s| {
        let up = i64::try_from(uptime()).unwrap_or(i64::MAX);
        tell(&s, now(), up)
    });
    let Some(job) = desk.job().filter(|j| j.what == Work::Update) else {
        return of_service;
    };
    if job.running {
        return Some(Progress::new(Step::BackingUp, job.started_at));
    }
    if let Some(why) = job.error {
        return Some(Progress::failed(
            job.started_at,
            format!("The backup failed, so nothing was updated: {why}"),
        ));
    }
    // What it told before this wish says nothing about it.
    let waits = dir.join(WANTED).exists() || status(dir).is_none_or(|s| s.at < job.started_at);
    if !waits {
        return of_service;
    }
    if now() - job.ended_at > PATIENCE {
        return Some(Progress::failed(
            job.started_at,
            "The service that updates Sentinel does not answer. On the server, run \
             \"sudo sh setup.sh --updates on\" again.",
        ));
    }
    Some(Progress::new(Step::Downloading, job.ended_at))
}

/// Why no update was started.
#[derive(Debug, thiserror::Error)]
pub enum NotStarted {
    /// The service of the machine is not there.
    #[error("Sentinel cannot update itself here yet. On the server, run \"sudo sh setup.sh --updates on\".")]
    NoService,
    /// One runs.
    #[error("An update runs already.")]
    Runs,
    /// There can be no backup now.
    #[error(transparent)]
    Backup(#[from] BackupsError),
}

/// Makes a backup, and then asks the service of the machine for the update.
pub fn start(desk: &Desk, actor: Actor, origin: Origin) -> Result<(), NotStarted> {
    if !is_ready(desk) {
        return Err(NotStarted::NoService);
    }
    if progress(desk).is_some_and(|p| p.runs()) {
        return Err(NotStarted::Runs);
    }
    desk.backups().check_place()?;
    desk.begin(Work::Update)?;
    let desk = desk.clone();
    tokio::spawn(async move {
        let ended = back_up_and_ask(&desk, &actor, &origin).await;
        if let Err(why) = &ended {
            tracing::error!(error = %why, "Sentinel was not updated");
        }
        desk.end(ended.err());
    });
    Ok(())
}

async fn back_up_and_ask(desk: &Desk, actor: &Actor, origin: &Origin) -> Result<(), String> {
    let backups = desk.backups();
    // All of it: an older version cannot use a changed database.
    let made = backups
        .run(Reason::Update, Contents::Full, &actor.name)
        .await
        .map_err(|e| e.to_string())?;
    desk.audit("sentinel.update", actor, origin, json!({ "file": made.name }))
        .await
        .map_err(|e| e.to_string())?;
    fs::write(backups.shelf().dir().join(WANTED), "").map_err(|e| e.to_string())
}

/// Whether the backup that the button made is there for this start already, so
/// that the new version does not make the same again. `schema` is what the
/// database is at before it is changed.
pub fn is_backed_up(backups: &super::Backups, schema: i64) -> bool {
    backups.shelf().list().is_ok_and(|kept| {
        kept.iter().filter_map(|k| k.header.as_ref()).any(|h| {
            h.reason == Reason::Update
                && h.contents == Contents::Full
                && h.schema == schema
                && (0..YOUNG).contains(&(now() - h.created_at))
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_says_how_far_the_service_is() {
        let step = |state: &str, since: i64, uptime: i64| {
            let s = Status {
                state: state.to_owned(),
                at: 100_000 - since,
            };
            tell(&s, 100_000, uptime).map(|p| p.step)
        };
        assert_eq!(step("ready", 5, 900), None);
        assert_eq!(step("downloading", 5, 900), Some(Step::Downloading));
        assert_eq!(step("restarting", 5, 900), Some(Step::Restarting));
        assert_eq!(step("restarting", 20, 8), Some(Step::Checking));
        assert_eq!(step("restarting", LONGEST + 1, 8), Some(Step::Failed));
        assert_eq!(step("updated", 60, 50), Some(Step::Updated));
        assert_eq!(step("updated", TOLD + 1, 50), None);
        assert_eq!(step("something else", 5, 50), None);
    }

    /// Every word of the script has its meaning here.
    #[test]
    fn the_script_and_the_server_use_the_same_words() -> std::io::Result<()> {
        let script = fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../deploy/update.sh"))?;
        let words: Vec<_> = script
            .lines()
            .filter_map(|l| l.trim().strip_prefix("tell "))
            .collect();
        assert!(words.len() > 8, "{words:?}");
        for word in words {
            let s = Status {
                state: word.to_owned(),
                at: 100,
            };
            assert_eq!(tell(&s, 101, 50).is_none(), word == "ready", "{word}");
        }
        assert!(script.contains(WANTED) && script.contains(STATUS));
        Ok(())
    }
}
