//! Disks that work together, so that one may break: RAID of Linux, and the
//! pools of ZFS. What a controller of its own does is not seen here.

use std::fs;
use std::io;
use std::path::Path;

use sentinel_core::agent::catalog;

use super::Word;

/// More than this many is nothing for a person.
const MOST: usize = 64;

/// How each is. In a container there are none: it sees those of its host,
/// which are the matter of the host.
pub fn read() -> io::Result<Vec<Word>> {
    if Path::new("/run/systemd/container").exists() {
        return Ok(Vec::new());
    }
    let mut all = arrays(Path::new("/sys/block"))?;
    all.extend(pools(Path::new("/proc/spl/kstat/zfs"))?);
    let word = |(name, state): (String, String)| Word::of(catalog::RAID_STATE, &name, &state);
    Ok(all.into_iter().take(MOST).map(word).collect())
}

/// The names in a folder, in order; none when there is no such folder.
fn names(folder: &Path) -> io::Result<Vec<String>> {
    let entries = match fs::read_dir(folder) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        entries => entries?,
    };
    let mut names: Vec<String> = entries
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .collect();
    names.sort_unstable();
    Ok(names)
}

fn arrays(block: &Path) -> io::Result<Vec<(String, String)>> {
    let names = names(block)?.into_iter().filter(|n| n.starts_with("md"));
    Ok(names
        .filter_map(|name| {
            let about = block.join(&name).join("md");
            let read = |file: &str| fs::read_to_string(about.join(file)).ok();
            let state = array(read)?;
            Some((name, state))
        })
        .collect())
}

/// `None` for one that is no array: what a controller keeps its own notes in,
/// or a name without disks.
fn array(read: impl Fn(&str) -> Option<String>) -> Option<String> {
    let word = |file: &str| read(file).map(|t| t.trim().to_owned());
    let state = word("array_state")?;
    if state == "clear" || word("level")? == "container" {
        return None;
    }
    if ["inactive", "broken"].contains(&state.as_str()) {
        return Some(format!("failed, {state}"));
    }
    let missing = word("degraded").and_then(|n| n.parse::<u32>().ok()).unwrap_or(0);
    let done = word("sync_completed").and_then(|t| share(&t));
    let done = done.map_or_else(String::new, |n| format!(" {n} %"));
    let action = word("sync_action").unwrap_or_default();
    let of = match missing {
        0 => String::new(),
        1 => "1 disk is missing".to_owned(),
        n => format!("{n} disks are missing"),
    };
    Some(match (action.as_str(), missing) {
        ("recover" | "reshape", _) if done.is_empty() => "rebuilding".to_owned(),
        ("recover" | "reshape", _) => format!("rebuilding,{done}"),
        (_, 1..) => format!("degraded, {of}"),
        ("check" | "repair", 0) => format!("healthy, being checked{done}"),
        ("resync", 0) => format!("healthy, being compared{done}"),
        _ => "healthy".to_owned(),
    })
}

/// `1234 / 5678`, in percent.
fn share(text: &str) -> Option<u64> {
    let (done, all) = text.split_once('/')?;
    let (done, all): (u64, u64) = (done.trim().parse().ok()?, all.trim().parse().ok()?);
    done.checked_mul(100)?.checked_div(all)
}

fn pools(zfs: &Path) -> io::Result<Vec<(String, String)>> {
    let state = |name: String| {
        let state = fs::read_to_string(zfs.join(&name).join("state")).ok()?;
        let state = match state.trim() {
            "ONLINE" => "healthy".to_owned(),
            "DEGRADED" => "degraded, see zpool status".to_owned(),
            other => format!("failed, {}", other.to_lowercase()),
        };
        Some((name, state))
    };
    Ok(names(zfs)?.into_iter().filter_map(state).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is(files: &[(&str, &str)]) -> Option<String> {
        array(|file| {
            let found = files.iter().find(|(name, _)| *name == file);
            found.map(|(_, text)| format!("{text}\n"))
        })
    }

    #[test]
    fn an_array_says_how_it_is() {
        let mirror = |degraded, action, done| {
            is(&[
                ("array_state", "clean"),
                ("level", "raid1"),
                ("degraded", degraded),
                ("sync_action", action),
                ("sync_completed", done),
            ])
        };
        let says = |text: &str| Some(text.to_owned());
        assert_eq!(mirror("0", "idle", "none"), says("healthy"));
        assert_eq!(
            mirror("0", "check", "50 / 200"),
            says("healthy, being checked 25 %")
        );
        assert_eq!(mirror("0", "resync", "delayed"), says("healthy, being compared"));
        assert_eq!(mirror("1", "idle", "none"), says("degraded, 1 disk is missing"));
        assert_eq!(
            mirror("2", "frozen", "none"),
            says("degraded, 2 disks are missing")
        );
        assert_eq!(mirror("1", "recover", "120 / 1000"), says("rebuilding, 12 %"));
        assert_eq!(mirror("1", "recover", "delayed"), says("rebuilding"));
        // One without a spare part has none of these.
        assert_eq!(
            is(&[("array_state", "active"), ("level", "raid0")]),
            says("healthy")
        );
        assert_eq!(
            is(&[("array_state", "inactive"), ("level", "raid5")]),
            says("failed, inactive")
        );
        assert_eq!(is(&[("array_state", "inactive"), ("level", "container")]), None);
        assert_eq!(is(&[("array_state", "clear"), ("level", "")]), None);
        assert_eq!(is(&[]), None);
    }

    #[test]
    fn folders_are_read() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        assert_eq!(arrays(&dir.path().join("none"))?, []);
        for (path, text) in [
            ("md0/md/array_state", "clean\n"),
            ("md0/md/level", "raid1\n"),
            ("sda/size", "1\n"),
            ("rpool/state", "ONLINE\n"),
            ("tank/state", "DEGRADED\n"),
            ("old/state", "SUSPENDED\n"),
        ] {
            let path = dir.path().join(path);
            path.parent().map_or(Ok(()), fs::create_dir_all)?;
            fs::write(path, text)?;
        }
        let pair = |a: &str, b: &str| (a.to_owned(), b.to_owned());
        assert_eq!(arrays(dir.path())?, [pair("md0", "healthy")]);
        assert_eq!(
            pools(dir.path())?,
            [
                pair("old", "failed, suspended"),
                pair("rpool", "healthy"),
                pair("tank", "degraded, see zpool status"),
            ]
        );
        Ok(())
    }
}
