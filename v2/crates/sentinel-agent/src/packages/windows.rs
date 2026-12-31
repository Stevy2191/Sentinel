//! What Windows Update knows (phase 5, F2). It is asked without the network:
//! Windows itself looks for new updates about once a day.

use std::collections::BTreeSet;
use std::io;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use sentinel_winapi::{PastUpdate, Updates, WaitingUpdate};

use super::{Found, MOST, Update, clock, write};
use crate::clock::day;
use crate::scripts::output;

/// Security Updates, in every language.
const SECURITY: &str = "0fa1201d-4330-4fa8-8ae9-b877473b6441";
/// What Defender brings itself, several times a day.
const DEFINITIONS: &str = "e0789628-ce08-4437-be74-2495b842f43b";
const DAY: u64 = 86_400;
/// What failed longer ago than this is no news.
const PAST: u64 = 30 * DAY;
/// So many that failed are named.
const FAILED: usize = 5;

/// The first look, after a start of the agent.
const FIRST: Duration = Duration::from_secs(60);
const AGAIN: Duration = Duration::from_secs(3 * 3600);
/// Windows Update can take minutes where it is never used.
const LIMIT: Duration = Duration::from_secs(900);

pub const NOBODY: &str = "failed, nobody looked for a day; the agent's log says why";

pub fn found_file() -> PathBuf {
    crate::config::Paths::usual().state.join("updates.json")
}

pub fn look_here() -> Option<Found> {
    Some(found(
        sentinel_winapi::updates(),
        sentinel_winapi::restart_waits(),
        clock(),
    ))
}

/// Whether Windows has not been started again since that look.
pub fn since_start(found: &Found, now: u64) -> bool {
    found.at + sentinel_winapi::uptime_ms() / 1000 > now
}

/// Starts the looks: a program of its own, because Windows Update takes
/// memory and keeps it, and sometimes never answers.
#[derive(Debug, Default)]
pub struct Looks {
    due: Option<Instant>,
    busy: Arc<AtomicBool>,
}

impl Looks {
    pub fn keep(&mut self, now: Instant) {
        let due = *self.due.get_or_insert(now + FIRST);
        if now < due || self.busy.swap(true, Ordering::Relaxed) {
            return;
        }
        self.due = Some(now + AGAIN);
        let busy = Arc::clone(&self.busy);
        let work = move || {
            if let Err(why) = start() {
                tracing::warn!(error = %why, "the agent cannot look for updates");
                let failed = Found {
                    at: clock(),
                    failed: Some(why),
                    restart: restart(sentinel_winapi::restart_waits()),
                    ..Found::default()
                };
                let _ = write(failed);
            }
            busy.store(false, Ordering::Relaxed);
        };
        if let Err(e) = std::thread::Builder::new().name("updates".into()).spawn(work) {
            tracing::warn!(error = %e, "the agent cannot look for updates");
            self.busy.store(false, Ordering::Relaxed);
        }
    }
}

fn start() -> Result<(), String> {
    let program = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut command = Command::new(program);
    command.arg("look-for-updates");
    let (status, _, errors) = output(command, LIMIT, MOST)?;
    if status.success() {
        return Ok(());
    }
    Err(errors.lines().next().unwrap_or("it did not say why").to_owned())
}

fn restart(waits: bool) -> Option<String> {
    waits.then(|| "an update was installed and waits for it".to_owned())
}

pub fn found(asked: io::Result<Updates>, waits: bool, now: u64) -> Found {
    let mut found = Found {
        at: now,
        restart: restart(waits),
        ..Found::default()
    };
    match asked {
        Err(e) => found.failed = Some(why(&e)),
        Ok(all) => {
            found.looked = all.looked.map(seconds);
            let definitions =
                |u: &WaitingUpdate| u.categories.iter().any(|c| c.eq_ignore_ascii_case(DEFINITIONS));
            found.waiting = all
                .waiting
                .iter()
                .filter(|u| !definitions(u))
                .map(update)
                .collect();
            let done = |p: &&PastUpdate| matches!(p.result, 2 | 3);
            found.installed = all.past.iter().filter(done).map(|p| seconds(p.at)).max();
            found.not_installed = Some(not_installed(all.past, now));
        }
    }
    found
}

/// `The service cannot be started (0x80070422)`.
fn why(e: &io::Error) -> String {
    let text = e.to_string();
    let text = text.split(" (os error").next().unwrap_or_default();
    match e.raw_os_error() {
        Some(code) => format!("Windows Update: {} (0x{code:08X})", text.trim_end_matches('.')),
        None => format!("Windows Update: {text}"),
    }
}

/// From days since the end of 1899.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a time since 1970 fits"
)]
fn seconds(days: f64) -> u64 {
    ((days - 25_569.0) * 86_400.0).max(0.0).round() as u64
}

fn update(u: &WaitingUpdate) -> Update {
    let security = !u.severity.is_empty() || u.categories.iter().any(|c| c.eq_ignore_ascii_case(SECURITY));
    let articles: Vec<String> = u.articles.iter().map(|n| format!("KB{n}")).collect();
    Update::of(&plain(&u.title), &articles.join(" "), security)
}

/// `2026-12 Cumulative Update for Windows Server 2022 (KB5048654) (20348.2966)`
/// without the month and what is in brackets with a number. That is the same
/// for the one of next month, which takes its place: a server that never gets
/// any has had a hole since the first.
fn plain(title: &str) -> String {
    let month = |w: &str| {
        w.len() == 7 && w.as_bytes()[4] == b'-' && w.bytes().filter(u8::is_ascii_digit).count() == 6
    };
    let mut rest = match title.split_once(' ') {
        Some((first, rest)) if month(first) => rest,
        _ => title,
    };
    let mut out = String::new();
    while let Some((before, after)) = rest.split_once('(') {
        let Some((within, behind)) = after.split_once(')') else {
            break;
        };
        out.push_str(before);
        if !within.bytes().any(|b| b.is_ascii_digit()) {
            out.push_str(&format!("({within})"));
        }
        rest = behind;
    }
    out.push_str(rest);
    let words = out.split_whitespace().filter(|w| !is_article(w));
    words
        .collect::<Vec<_>>()
        .join(" ")
        .trim_end_matches(" -")
        .to_owned()
}

fn is_article(word: &str) -> bool {
    word.strip_prefix("KB")
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// `Cumulative Update for Windows Server 2022: 0x800F0922 on 2026-12-10`, or
/// `none`. One that worked later does not count.
fn not_installed(mut past: Vec<PastUpdate>, now: u64) -> String {
    past.sort_by(|a, b| b.at.total_cmp(&a.at));
    let mut known = BTreeSet::new();
    let mut failed = Vec::new();
    for one in past {
        let at = seconds(one.at);
        let name = plain(&one.title);
        if known.insert(name.clone()) && one.result == 4 && now.saturating_sub(at) < PAST {
            failed.push(format!("{name}: 0x{:08X} on {}", one.error, day(at)));
        }
    }
    failed.truncate(FAILED);
    if failed.is_empty() {
        "none".to_owned()
    } else {
        failed.join(", ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_798_500_000;

    fn past(title: &str, ago: f64, result: i32) -> PastUpdate {
        #[allow(clippy::cast_precision_loss, reason = "a time")]
        let now = NOW as f64 / 86_400.0 + 25_569.0;
        PastUpdate {
            title: title.to_owned(),
            at: now - ago,
            result,
            error: if result == 4 {
                0x800F_0922_u32.cast_signed()
            } else {
                0
            },
        }
    }

    #[test]
    fn a_title_is_the_same_next_month() {
        for (title, is) in [
            (
                "2026-12 Cumulative Update for Windows Server 2025 for x64-based Systems (KB5072033) (26100.7462)",
                "Cumulative Update for Windows Server 2025 for x64-based Systems",
            ),
            (
                "Security Intelligence Update for Microsoft Defender Antivirus - KB2267602 (Version 1.443.9.0) - Current Channel (Broad)",
                "Security Intelligence Update for Microsoft Defender Antivirus - - Current Channel (Broad)",
            ),
            (
                "Update for Microsoft Defender Antivirus antimalware platform - KB4052623 (Version 4.18)",
                "Update for Microsoft Defender Antivirus antimalware platform",
            ),
            ("Broken (title", "Broken (title"),
        ] {
            assert_eq!(plain(title), is);
        }
    }

    #[test]
    fn what_defender_brings_does_not_count() {
        let one = |title: &str, category: &str, severity: &str| WaitingUpdate {
            title: title.to_owned(),
            articles: vec!["501".to_owned()],
            categories: vec![category.to_owned()],
            severity: severity.to_owned(),
        };
        let all = Updates {
            waiting: vec![
                one("2026-12 Cumulative Update (KB501)", &SECURITY.to_uppercase(), ""),
                one("Definitions", DEFINITIONS, ""),
                one("A driver", "x", ""),
                one("A tool", "x", "Critical"),
            ],
            past: vec![past("A", 3.0, 2), past("B", 1.0, 4)],
            looked: Some(25_570.5),
        };
        let found = found(Ok(all), true, NOW);
        assert_eq!(
            found.waiting,
            [
                Update::of("Cumulative Update", "KB501", true),
                Update::of("A driver", "KB501", false),
                Update::of("A tool", "KB501", true),
            ]
        );
        assert_eq!((found.looked, found.failed), (Some(129_600), None));
        assert_eq!(found.installed, Some(NOW - 3 * DAY));
        assert!(found.restart.is_some());
    }

    #[test]
    fn one_that_failed_is_told_until_it_works() {
        let all = |more: Option<PastUpdate>| {
            let title = "2026-12 Cumulative Update (KB501)";
            let mut all = vec![past(title, 2.0, 4), past(title, 3.0, 4), past("Old", 90.0, 4)];
            all.extend(more);
            not_installed(all, NOW)
        };
        let date = day(NOW - 2 * DAY);
        assert_eq!(all(None), format!("Cumulative Update: 0x800F0922 on {date}"));
        assert_eq!(
            all(Some(past("2026-12 Cumulative Update (KB501)", 1.0, 2))),
            "none"
        );
    }

    #[test]
    fn it_says_why_windows_update_failed() {
        let found = found(
            Err(io::Error::from_raw_os_error(0x8007_0422_u32.cast_signed())),
            false,
            NOW,
        );
        let why = found.failed.unwrap_or_default();
        assert!(
            why.starts_with("Windows Update: ") && why.ends_with("(0x80070422)"),
            "{why}"
        );
        assert_eq!((found.restart, found.not_installed), (None, None));
    }

    /// Asks the Windows that the test runs on. That may have its updates
    /// turned off, but it has to say so.
    #[test]
    fn this_windows_says_what_waits() {
        let found = found(
            sentinel_winapi::updates(),
            sentinel_winapi::restart_waits(),
            clock(),
        );
        println!("{found:?}");
        assert!(found.failed.is_none_or(|why| why.contains("(0x")));
    }
}
