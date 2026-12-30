//! Is there a newer Sentinel? Once a day this asks the registry which build
//! the image `edge` is, and GitHub what changed since the one that runs, for
//! the About page. Both are public: nothing about this install is sent, and
//! `updates.look` turns it off. Developer notes: `v2/docs/dev/updates.md`;
//! user-facing: `v2/help/about-sentinel.md`.

use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::Duration;

use reqwest::header::{ACCEPT, AUTHORIZATION, HeaderMap, HeaderValue};
use reqwest::{Method, Url};
use sentinel_notify::Outbound;
use sentinel_notify::outbound::{Call, SendError};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::health::now;
use crate::settings::{SettingDef, Settings};

/// Whether to look by itself.
pub const SETTING: &str = "updates.look";
/// How often it looks (seconds).
const EVERY: i64 = 86_400;
/// How often it sees whether that is due; also when it tries again.
const TICK: Duration = Duration::from_secs(3600);
/// Asking again sooner than this gives the last answer (seconds).
const FRESH: i64 = 20;
/// How many changes are read; GitHub gives no more at once.
const CHANGES: usize = 100;
/// A list of that many changes is about half a megabyte.
const ANSWER_LIMIT: usize = 4 * 1024 * 1024;

/// Which build something is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct Build {
    /// The commit it was made from.
    pub commit: String,
    /// The time of that commit (RFC 3339).
    pub at: String,
}

impl Build {
    /// `None` unless both parts are what they should be. Pure.
    fn new(commit: &str, at: &str) -> Option<Self> {
        let is_commit = commit.len() == 40 && commit.bytes().all(|b| b.is_ascii_hexdigit());
        let time: jiff::Timestamp = at.parse().ok()?;
        is_commit.then(|| Self {
            commit: commit.to_owned(),
            at: time.to_string(),
        })
    }

    /// Whether this one was made after `other`. Pure.
    fn is_after(&self, other: &Self) -> bool {
        let time = |b: &Self| b.at.parse::<jiff::Timestamp>().ok();
        self.commit != other.commit && time(self) > time(other)
    }
}

/// The build that runs; `None` when somebody built it themselves.
pub fn installed() -> Option<Build> {
    let build = std::env::var("SENTINEL_BUILD").ok()?;
    let (commit, at) = build.trim().split_once(' ')?;
    Build::new(commit, at.trim())
}

/// One change since the build that runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct Change {
    /// What it is.
    pub title: String,
    /// Its commit.
    pub commit: String,
}

/// A build that is newer than the one that runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct Newer {
    /// Which.
    pub build: Build,
    /// What changed, newest first. Empty when GitHub did not say.
    pub changes: Vec<Change>,
    /// There are more changes than these.
    pub more: bool,
}

/// What the last look found.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, ToSchema)]
#[schema(as = UpdateFound)]
pub struct Found {
    /// When (RFC 3339); `None` before the first.
    pub checked_at: Option<String>,
    /// Why the last look failed. `newer` is then from the one before.
    pub error: Option<String>,
    /// The newer build, if there is one.
    pub newer: Option<Newer>,
}

#[derive(Debug, Default)]
struct Last {
    /// Unix seconds of the last try.
    tried: i64,
    failed: bool,
    found: Found,
}

fn last() -> &'static Mutex<Last> {
    static LAST: OnceLock<Mutex<Last>> = OnceLock::new();
    LAST.get_or_init(Mutex::default)
}

/// What the last look found.
pub fn found() -> Found {
    last()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .found
        .clone()
}

/// Where to ask.
#[derive(Debug, Clone)]
pub struct Sources {
    /// The registry with the images.
    pub registry: String,
    /// The API of GitHub.
    pub github: String,
}

impl Default for Sources {
    fn default() -> Self {
        Self {
            registry: "https://ghcr.io".to_owned(),
            github: "https://api.github.com".to_owned(),
        }
    }
}

#[derive(Deserialize)]
struct Token {
    token: String,
}

#[derive(Deserialize)]
struct Index {
    #[serde(default)]
    annotations: std::collections::HashMap<String, String>,
}

#[derive(Deserialize)]
struct Commit {
    sha: String,
    commit: Message,
}

#[derive(Deserialize)]
struct Message {
    message: String,
}

async fn ask<T: serde::de::DeserializeOwned>(
    out: &Outbound,
    system: &str,
    address: &str,
    accept: &'static str,
    token: Option<&str>,
) -> Result<T, SendError> {
    let url = Url::parse(address).map_err(|e| SendError::not_sent(e.to_string()))?;
    let mut headers = HeaderMap::new();
    headers.insert(ACCEPT, HeaderValue::from_static(accept));
    if let Some(token) = token {
        let mut value = HeaderValue::from_str(&format!("Bearer {token}"))
            .map_err(|_| SendError::not_sent(format!("{system} gave a token that cannot be used.")))?;
        value.set_sensitive(true);
        headers.insert(AUTHORIZATION, value);
    }
    let answer = out
        .call(Call {
            system,
            method: Method::GET,
            url,
            headers,
            body: None,
            secrets: Vec::new(),
        })
        .await?;
    serde_json::from_slice(&answer.body).map_err(|_| {
        SendError::not_sent(format!(
            "{system} gave an answer that Sentinel does not understand."
        ))
    })
}

/// The build that `edge` is now.
async fn published(out: &Outbound, from: &Sources) -> Result<Build, SendError> {
    const NAME: &str = "stevy2191/sentinel";
    let system = "The registry with Sentinel's images";
    let registry = &from.registry;
    // Anybody gets such a token; the registry wants one all the same.
    let address = format!("{registry}/token?scope=repository:{NAME}:pull");
    let Token { token } = ask(out, system, &address, "application/json", None).await?;
    let address = format!("{registry}/v2/{NAME}/manifests/edge");
    let accept = "application/vnd.oci.image.index.v1+json";
    let index: Index = ask(out, system, &address, accept, Some(&token)).await?;
    // `.github/workflows/v2-image.yml` writes them.
    let part = |key: &str| index.annotations.get(key).map_or("", String::as_str);
    Build::new(
        part("org.opencontainers.image.revision"),
        part("org.opencontainers.image.created"),
    )
    .ok_or_else(|| SendError::not_sent(format!("{system} does not say which build is the newest.")))
}

/// A commit's first line, without the task it belongs to ("P5-C4: ") and the
/// number of its pull request (" (#391)"). Pure.
fn title(message: &str) -> String {
    let line = message.lines().next().unwrap_or_default().trim();
    let line = match line.rsplit_once(" (#") {
        Some((before, n)) if n.strip_suffix(')').is_some_and(|n| n.parse::<u32>().is_ok()) => before,
        _ => line,
    };
    let line = match line.split_once(": ") {
        Some((task, rest)) if is_task(task) => rest,
        _ => line,
    };
    line.chars().filter(|c| !c.is_control()).take(200).collect()
}

/// `P5-C4`: a phase and a task of its plan. Pure.
fn is_task(word: &str) -> bool {
    let mut parts = word.split('-');
    let phase = parts.next().and_then(|p| p.strip_prefix('P'));
    phase.is_some_and(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
        && parts
            .next()
            .is_some_and(|t| t.starts_with(|c: char| c.is_ascii_uppercase()))
}

/// What came after the build `mine`, newest first, and whether there is more. Pure.
fn since(mine: &Build, commits: Vec<Commit>) -> (Vec<Change>, bool) {
    let known = commits.iter().position(|c| c.sha == mine.commit);
    let end = known.unwrap_or(commits.len());
    let changes = commits
        .into_iter()
        .take(end)
        .map(|c| Change {
            title: title(&c.commit.message),
            commit: c.sha,
        })
        .collect();
    (changes, known.is_none())
}

/// Looks whether there is a newer build than `mine`.
pub async fn look(out: &Outbound, from: &Sources, mine: &Build) -> Result<Option<Newer>, SendError> {
    let build = published(out, from).await?;
    if !build.is_after(mine) {
        return Ok(None);
    }
    let address = format!(
        "{}/repos/Stevy2191/Sentinel/commits?sha={}&per_page={CHANGES}",
        from.github, build.commit
    );
    // That there is an update is worth knowing without what is in it.
    let (changes, more) = match ask(out, "GitHub", &address, "application/vnd.github+json", None).await {
        Ok(commits) => since(mine, commits),
        Err(e) => {
            tracing::warn!(error = %e, "what is new in the newer Sentinel could not be read");
            (Vec::new(), true)
        }
    };
    Ok(Some(Newer { build, changes, more }))
}

/// Looks now and remembers what it found, unless that was just done.
pub async fn check(out: &Outbound, from: &Sources, mine: &Build) -> Found {
    {
        let mut l = last().lock().unwrap_or_else(PoisonError::into_inner);
        if now() - l.tried < FRESH {
            return l.found.clone();
        }
        l.tried = now();
    }
    let result = look(out, from, mine).await;
    let mut l = last().lock().unwrap_or_else(PoisonError::into_inner);
    l.failed = result.is_err();
    match result {
        Ok(newer) => {
            l.found = Found {
                checked_at: Some(jiff::Timestamp::now().to_string()),
                error: None,
                newer,
            }
        }
        Err(e) => l.found.error = Some(e.message),
    }
    l.found.clone()
}

/// Whether `updates.look` is on.
pub async fn is_on(settings: &Settings) -> bool {
    match SettingDef::find(SETTING) {
        // Without the database it does not look.
        Some(def) => settings.get(def).await.is_ok_and(|v| v.as_bool() == Some(true)),
        None => false,
    }
}

/// Looks once a day, and again after an hour when that failed.
pub fn spawn(settings: Settings, out: Outbound) {
    let Some(mine) = installed() else {
        return;
    };
    let out = out.with_body_limit(ANSWER_LIMIT);
    tokio::spawn(async move {
        // Not in the middle of starting.
        tokio::time::sleep(Duration::from_secs(60)).await;
        let mut every = tokio::time::interval(TICK);
        every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            every.tick().await;
            let due = {
                let l = last().lock().unwrap_or_else(PoisonError::into_inner);
                l.failed || now() - l.tried >= EVERY
            };
            if due && is_on(&settings).await {
                let found = check(&out, &Sources::default(), &mine).await;
                if let Some(error) = found.error {
                    tracing::warn!(error, "looking for a newer Sentinel failed");
                }
            }
        }
    });
}

/// A client that reads the long answers.
pub fn client() -> Result<Outbound, SendError> {
    Ok(Outbound::new(sentinel_probes::names::ExactNames)?.with_body_limit(ANSWER_LIMIT))
}

#[cfg(test)]
mod tests {
    use super::*;

    const OLD: &str = "1111111111111111111111111111111111111111";
    const NEW: &str = "2222222222222222222222222222222222222222";

    fn commit(sha: &str, message: &str) -> Commit {
        Commit {
            sha: sha.to_owned(),
            commit: Message {
                message: message.to_owned(),
            },
        }
    }

    #[test]
    fn a_title_is_for_people() {
        for (message, expected) in [
            (
                "P5-C4: Update agents from Sentinel (Windows) (#391)\n\nMore.",
                "Update agents from Sentinel (Windows)",
            ),
            (
                "README: Sentinel 2 as it is today (#394)",
                "README: Sentinel 2 as it is today",
            ),
            (
                "Two-step sign-in can be turned off",
                "Two-step sign-in can be turned off",
            ),
            ("Ping: P1-A2: both (#x)", "Ping: P1-A2: both (#x)"),
            ("", ""),
        ] {
            assert_eq!(title(message), expected);
        }
    }

    #[test]
    fn newer_goes_by_the_time() {
        let old = Build::new(OLD, "2026-12-27T18:00:00-06:00").expect("valid");
        // Earlier by the clock on the wall, later in fact.
        let new = Build::new(NEW, "2026-12-28T00:00:01Z").expect("valid");
        assert!(new.is_after(&old) && !old.is_after(&new) && !new.is_after(&new));
        assert_eq!(Build::new("edge", "2026-12-28T00:00:01Z"), None);
        assert_eq!(Build::new(NEW, "yesterday"), None);
    }

    #[test]
    fn changes_end_where_the_installed_build_is() {
        let mine = Build::new(OLD, "2026-12-27T18:00:00Z").expect("valid");
        let all = || {
            vec![
                commit(NEW, "B (#2)"),
                commit("33", "A"),
                commit(OLD, "Mine"),
                commit("44", "Before"),
            ]
        };
        let (changes, more) = since(&mine, all());
        assert_eq!(
            changes.iter().map(|c| c.title.as_str()).collect::<Vec<_>>(),
            ["B", "A"]
        );
        assert!(!more);
        let (changes, more) = since(&mine, all().into_iter().take(2).collect());
        assert!(more && changes.len() == 2);
    }

    #[tokio::test]
    async fn it_asks_both_and_can_do_without_the_changes() -> anyhow::Result<()> {
        use axum::extract::Path;
        use axum::http::{HeaderMap, StatusCode};
        use axum::routing::get;
        use axum::{Json, Router};
        use serde_json::json;

        let router = Router::new()
            .route(
                "/token",
                get(|| async { Json(json!({ "token": "for-anybody" })) }),
            )
            .route(
                "/v2/stevy2191/sentinel/manifests/edge",
                get(|h: HeaderMap| async move {
                    if h.get("authorization").is_none_or(|v| v != "Bearer for-anybody") {
                        return Err(StatusCode::UNAUTHORIZED);
                    }
                    Ok(Json(
                        json!({ "schemaVersion": 2, "manifests": [], "annotations": {
                        "org.opencontainers.image.revision": NEW,
                        "org.opencontainers.image.created": "2026-12-28T15:00:08-06:00",
                    } }),
                    ))
                }),
            )
            .route(
                "/{how}/repos/Stevy2191/Sentinel/commits",
                get(|Path(how): Path<String>| async move {
                    if how == "busy" {
                        return Err(StatusCode::FORBIDDEN);
                    }
                    Ok(Json(json!([
                        { "sha": NEW, "commit": { "message": "P5-D3: Open ports (#393)" } },
                        { "sha": OLD, "commit": { "message": "Before" } },
                    ])))
                }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let registry = format!("http://{}", listener.local_addr()?);
        tokio::spawn(async move { axum::serve(listener, router).await });
        let from = |how: &str| Sources {
            registry: registry.clone(),
            github: format!("{registry}/{how}"),
        };
        let out = client()?;
        let mine = Build::new(OLD, "2026-12-27T10:00:00Z").expect("valid");

        let newer = look(&out, &from("ok"), &mine).await?.expect("a newer one");
        assert_eq!(newer.build.commit, NEW);
        assert_eq!(newer.changes.len(), 1);
        assert_eq!(newer.changes[0].title, "Open ports");
        assert!(!newer.more);

        let newer = look(&out, &from("busy"), &mine).await?.expect("a newer one");
        assert!(newer.changes.is_empty() && newer.more);

        assert_eq!(look(&out, &from("ok"), &newer.build).await?, None);
        Ok(())
    }
}
