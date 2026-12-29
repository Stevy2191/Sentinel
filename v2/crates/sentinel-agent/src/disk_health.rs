//! What the disks of a Linux host say about themselves (S.M.A.R.T., phase 5,
//! D5): whether they will hold, how warm and how worn they are.
//!
//! Only root may ask a disk. So `sentinel-agent look-at-disks` does that in a
//! service of its own, once an hour, with `smartctl` of the host's
//! smartmontools. It writes down what it found, and the agent reports that. It
//! takes no word from the agent or the server, changes nothing on a disk, and
//! does not wake one that sleeps.

#![allow(
    clippy::disallowed_types,
    reason = "it asks smartctl of the system with fixed words, see clippy.toml"
)]

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::Context;
use sentinel_core::agent::catalog;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::files::write_for_group;
use crate::sample::Point;
use crate::scripts::output;
use crate::system::{Word, float};

/// The service makes the folder. It is root's, and the agent may read it.
const FOUND: &str = "/var/lib/sentinel-agent-disks/found.json";
const PROGRAMS: [&str; 2] = ["/usr/sbin/smartctl", "/usr/bin/smartctl"];
const LIMIT: Duration = Duration::from_secs(30);
/// What is read of one answer.
const MOST: u64 = 1 << 20;
const DISKS: usize = 64;
/// What smartctl is told to end with when a disk sleeps. It never ends so
/// otherwise: these two bits do not go together.
const ASLEEP: i32 = 3;
/// The agent looks this often whether something else was found.
const EVERY: Duration = Duration::from_secs(25);
/// What a disk said longer ago says nothing about now, but for one that sleeps.
const OLD: u64 = 26 * 3600;

/// From here on a disk is worn: this much of what its maker promises to write.
const WORN: f64 = 90.0;
/// Too warm (°C). NVMe drives know that themselves.
const HOT_HARD_DISK: f64 = 60.0;
const HOT_SSD: f64 = 70.0;
/// It is so until it is this much cooler, or it would come and go.
const COOLER: f64 = 5.0;

/// Those that a hypervisor makes up. The real ones are the matter of its host.
const MADE_UP: [&str; 5] = ["qemu", "vbox", "vmware", "virtual", "elastic block store"];

/// What one look found.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
struct Found {
    /// When that was (seconds since 1970).
    at: u64,
    /// Why no disk could be asked.
    failed: Option<String>,
    disks: Vec<Disk>,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
struct Disk {
    /// `sda`
    name: String,
    /// Which one it is: another may have its name after the next start.
    id: String,
    /// It was not asked, because that would have woken it.
    asleep: bool,
    /// Why it did not answer this time.
    silent: Option<String>,
    /// What it said the last time that it was asked.
    said: Option<Said>,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
struct Said {
    at: u64,
    model: String,
    serial: String,
    /// `hard disk`, `SSD` or `NVMe`
    kind: String,
    size: Option<f64>,
    /// See [`catalog::DISK_HEALTH`].
    health: String,
    /// Its own verdict.
    passed: bool,
    hot: bool,
    temperature: Option<f64>,
    wear: Option<f64>,
    /// Seconds.
    powered: Option<f64>,
    unread: Option<f64>,
    replaced: Option<f64>,
}

/// Asks every disk once, and writes it down.
pub fn look() -> anyhow::Result<()> {
    // It sees the disks of its host, which are the matter of the host.
    if Path::new("/run/systemd/container").exists() {
        return Ok(());
    }
    let file = Path::new(FOUND);
    let before = read(file).unwrap_or_default();
    let real = real(Path::new("/sys/block"));
    let mut found = Found {
        at: clock(),
        ..Found::default()
    };
    match PROGRAMS.iter().find(|p| Path::new(p).exists()) {
        None if real.is_empty() => {}
        None => {
            found.failed = Some("smartmontools is not installed".to_owned());
            found.disks = before.disks;
        }
        Some(program) => {
            for (name, id, spins) in real {
                let answer = ask(program, &name);
                let known = before.disks.iter().find(|d| d.name == name && d.id == id);
                found
                    .disks
                    .extend(disk(&name, &id, spins, answer, known, found.at));
            }
        }
    }
    let text = serde_json::to_vec(&found)?;
    write_for_group(file, &text).with_context(|| format!("{FOUND} cannot be written"))
}

fn read(file: &Path) -> Option<Found> {
    serde_json::from_slice(&fs::read(file).ok()?).ok()
}

fn clock() -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.unwrap_or_default().as_secs()
}

/// The disks that are hardware: their name, which one that is, and whether
/// they spin.
fn real(block: &Path) -> Vec<(String, String, bool)> {
    let word = |path: PathBuf| fs::read_to_string(path).unwrap_or_default().trim().to_owned();
    let mut names: Vec<String> = fs::read_dir(block)
        .into_iter()
        .flat_map(|all| all.flatten())
        .filter_map(|e| e.file_name().into_string().ok())
        // Others have no S.M.A.R.T.: CDs, cards, disks of a virtual machine.
        .filter(|n| n.starts_with("sd") || n.starts_with("nvme"))
        .collect();
    names.sort_unstable();
    let mut seen = BTreeSet::new();
    names
        .into_iter()
        .filter_map(|name| {
            let about = block.join(&name);
            // Parts of one NVMe drive have the same.
            let device = fs::canonicalize(about.join("device")).ok()?;
            let what = format!("{} {}", word(device.join("vendor")), word(device.join("model")));
            // Those on USB come and go.
            let usb = device
                .components()
                .any(|c| c.as_os_str().to_string_lossy().starts_with("usb"));
            if usb || made_up(&what) || !seen.insert(device.clone()) {
                return None;
            }
            let id = [about.join("wwid"), device.join("wwid")]
                .into_iter()
                .map(word)
                .find(|id| !id.is_empty());
            // Without one, it is the same as long as the system runs.
            let id = id.unwrap_or_else(|| word("/proc/sys/kernel/random/boot_id".into()));
            let spins = word(about.join("queue/rotational")) == "1";
            Some((name, id, spins))
        })
        .take(DISKS)
        .collect()
}

fn made_up(model: &str) -> bool {
    let model = model.to_lowercase();
    MADE_UP.iter().any(|m| model.contains(m))
}

/// What a disk answered.
#[derive(Debug, PartialEq)]
enum Answer {
    Asleep,
    Says(Value),
}

fn ask(program: &str, name: &str) -> Result<Answer, String> {
    let mut command = Command::new(program);
    command
        .args(["--json", "--nocheck=standby,3", "-i", "-H", "-A"])
        .arg(format!("/dev/{name}"))
        .env_clear()
        .env("LC_ALL", "C")
        .current_dir("/");
    let (status, out, _) = output(command, LIMIT, MOST)?;
    // How it ends otherwise tells of old errors too, so only the answer counts.
    answer(status.code(), &out)
}

fn answer(code: Option<i32>, out: &str) -> Result<Answer, String> {
    if code == Some(ASLEEP) {
        return Ok(Answer::Asleep);
    }
    let says: Value =
        serde_json::from_str(out).map_err(|_| "smartmontools 7.0 or newer is needed".to_owned())?;
    let messages = says.pointer("/smartctl/messages").and_then(Value::as_array);
    let messages: Vec<&str> = messages
        .into_iter()
        .flatten()
        .filter_map(|m| m.get("string")?.as_str())
        .collect();
    if messages.iter().any(|m| m.contains("mode, exit(")) {
        return Ok(Answer::Asleep);
    }
    if says.get("device").is_none() {
        let why = messages.first().copied().unwrap_or("it does not answer");
        return Err(why.to_owned());
    }
    Ok(Answer::Says(says))
}

/// `None` for one that has no S.M.A.R.T.
fn disk(
    name: &str,
    id: &str,
    spins: bool,
    answer: Result<Answer, String>,
    known: Option<&Disk>,
    at: u64,
) -> Option<Disk> {
    let last = known.and_then(|k| k.said.clone());
    let mut disk = Disk {
        name: name.to_owned(),
        id: id.to_owned(),
        ..Disk::default()
    };
    match answer {
        Ok(Answer::Says(says)) => match said(&says, spins, last.as_ref(), at) {
            Some(said) => disk.said = Some(said),
            // One that said something before has not lost it.
            None => {
                disk.said = Some(last?);
                disk.silent = Some("it does not say how it is".to_owned());
            }
        },
        Ok(Answer::Asleep) => (disk.asleep, disk.said) = (true, last),
        Err(why) => (disk.silent, disk.said) = (Some(clean(&why)), last),
    }
    Some(disk)
}

fn clean(text: &str) -> String {
    let good = |c: char| if c.is_control() { ' ' } else { c };
    let text: String = text.chars().map(good).take(200).collect();
    text.trim().to_owned()
}

/// What `smartctl --json` tells of one disk.
fn said(says: &Value, spins: bool, last: Option<&Said>, at: u64) -> Option<Said> {
    let number = |path: &str| says.pointer(path).and_then(Value::as_f64);
    let text = |path: &str| clean(says.pointer(path).and_then(Value::as_str).unwrap_or_default());
    let passed = says.pointer("/smart_status/passed")?.as_bool()?;
    let model = Some(text("/model_name")).filter(|m| !m.is_empty());
    let model = model.unwrap_or_else(|| text("/scsi_model_name"));
    if made_up(&model) {
        return None;
    }
    let log = says.get("nvme_smart_health_information_log");
    // 0 is an SSD; an old disk does not say how fast it turns.
    let turns = number("/rotation_rate").map_or(spins, |n| n > 0.0);
    let kind = match (log.is_some(), turns) {
        (true, _) => "NVMe",
        (false, true) => "hard disk",
        (false, false) => "SSD",
    };
    let table = says
        .pointer("/ata_smart_attributes/table")
        .and_then(Value::as_array);
    let table: Vec<&Value> = table.into_iter().flatten().collect();
    let attribute = |id: u64| {
        let found = table
            .iter()
            .find(|a| a.get("id").and_then(Value::as_u64) == Some(id))?;
        raw(found)
    };
    // SSDs count something else here, each maker its own.
    let (unread, replaced) = if turns {
        let unread = [attribute(197), attribute(198)].into_iter().flatten();
        let replaced = attribute(5).or_else(|| number("/scsi_grown_defect_list"));
        (unread.reduce(f64::max), replaced)
    } else {
        (None, None)
    };
    let wear = number("/nvme_smart_health_information_log/percentage_used")
        .or_else(|| number("/endurance_used/current_percent"))
        .or_else(|| number("/scsi_percentage_used_endurance_indicator"))
        .or_else(|| table.iter().find_map(|a| wear(a)))
        .filter(|_| !turns);
    let temperature = number("/temperature/current").filter(|t| *t > 0.0);
    let warned = log.and_then(|l| l.get("critical_warning")?.as_u64());
    let hot = match (warned, temperature) {
        (Some(bits), _) => bits & 2 != 0,
        (None, None) => false,
        (None, Some(t)) => {
            let limit = if turns { HOT_HARD_DISK } else { HOT_SSD };
            let was = last.is_some_and(|l| l.hot);
            t >= if was { limit - COOLER } else { limit }
        }
    };
    let failing = match warned {
        Some(bits) => nvme_failing(bits),
        None if !passed => Some("it says so itself"),
        None => None,
    };
    let health = if let Some(why) = failing {
        format!("failing, {why}")
    } else if let Some(bad) = sectors(unread, replaced) {
        format!("bad sectors, {bad}")
    } else if let Some(wear) = wear.filter(|w| *w >= WORN) {
        format!("worn, {wear:.0} % of its life is used")
    } else if hot {
        match temperature {
            Some(t) => format!("hot, {t:.0} °C"),
            None => "hot".to_owned(),
        }
    } else {
        "healthy".to_owned()
    };
    Some(Said {
        at,
        model,
        serial: text("/serial_number"),
        kind: kind.to_owned(),
        size: number("/user_capacity/bytes"),
        health,
        passed: failing.is_none(),
        hot,
        temperature,
        wear,
        powered: number("/power_on_time/hours").map(|h| h * 3600.0),
        unread,
        replaced,
    })
}

/// The bits of an NVMe drive's warning, but for that of its temperature.
fn nvme_failing(bits: u64) -> Option<&'static str> {
    [
        (4, "it is not reliable any more"),
        (8, "it takes no more writes"),
        (1, "its spare space is used up"),
        (16, "its memory for a power loss does not work"),
    ]
    .into_iter()
    .find(|(bit, _)| bits & bit != 0)
    .map(|(_, why)| why)
}

/// A maker may put more numbers behind the first: `8 (0 2)`.
fn raw(attribute: &Value) -> Option<f64> {
    let text = attribute.pointer("/raw/string")?.as_str()?;
    let digits = text.split(|c: char| !c.is_ascii_digit()).next()?;
    digits.parse().ok()
}

/// How much of an SSD's life is used, from an attribute that counts from 100 down.
fn wear(attribute: &Value) -> Option<f64> {
    const NAMES: [&str; 6] = [
        "SSD_Life_Left",
        "Percent_Lifetime_Remain",
        "Percent_Life_Remaining",
        "Remaining_Lifetime_Perc",
        "Media_Wearout_Indicator",
        "Wear_Leveling_Count",
    ];
    let name = attribute.get("name")?.as_str()?;
    let left = attribute.get("value")?.as_f64()?;
    (NAMES.contains(&name) && left <= 100.0).then_some(100.0 - left)
}

fn sectors(unread: Option<f64>, replaced: Option<f64>) -> Option<String> {
    let some = |n: Option<f64>| n.filter(|n| *n > 0.0);
    let were = |n: f64| if n > 1.0 { "were" } else { "was" };
    match (some(unread), some(replaced)) {
        (None, None) => None,
        (Some(u), None) => Some(format!("{u} could not be read")),
        (None, Some(r)) => Some(format!("{r} {} replaced", were(r))),
        (Some(u), Some(r)) => Some(format!("{u} could not be read and {r} {} replaced", were(r))),
    }
}

/// What the last look found, for the agent.
#[derive(Debug, Default)]
pub struct DiskHealth {
    read: Option<Instant>,
    found: Option<Found>,
}

impl DiskHealth {
    pub fn read(&mut self, now: Instant) -> (Vec<Word>, Vec<Point>) {
        if self.read.is_none_or(|at| now.duration_since(at) >= EVERY) {
            self.read = Some(now);
            self.found = read(Path::new(FOUND));
        }
        self.found.as_ref().map(|f| told(f, clock())).unwrap_or_default()
    }
}

fn told(found: &Found, now: u64) -> (Vec<Word>, Vec<Point>) {
    let (mut words, mut points) = (Vec::new(), Vec::new());
    let nobody = now.saturating_sub(found.at) > OLD;
    if nobody {
        let state = "failed, nobody looked for a day: systemctl status sentinel-agent-disks.timer";
        words.push(Word::of(catalog::DISKS_LOOKED, "", state));
    } else if let Some(why) = &found.failed {
        words.push(Word::of(catalog::DISKS_LOOKED, "", &format!("failed, {why}")));
    } else if !found.disks.is_empty() {
        words.push(Word::of(catalog::DISKS_LOOKED, "", "looked"));
    }
    for disk in &found.disks {
        let mut word = |metric, text: &str| {
            if !text.is_empty() {
                words.push(Word::of(metric, &disk.name, text));
            }
        };
        let power = match (&disk.silent, disk.asleep) {
            (Some(why), _) => format!("no answer, {why}"),
            (None, true) => "asleep".to_owned(),
            (None, false) => "awake".to_owned(),
        };
        word(catalog::DISK_POWER, &power);
        let Some(said) = &disk.said else { continue };
        let age = now.saturating_sub(said.at);
        let known = !nobody && (disk.asleep || age <= OLD);
        word(
            catalog::DISK_HEALTH,
            if known {
                &said.health
            } else {
                "unknown, it was not read for a day"
            },
        );
        word(
            catalog::DISK_VERDICT,
            if said.passed { "passed" } else { "failed" },
        );
        word(catalog::DISK_MODEL, &said.model);
        word(catalog::DISK_SERIAL, &said.serial);
        word(catalog::DISK_KIND, &said.kind);
        let fresh = known && !disk.asleep;
        points.extend(
            [
                (catalog::DISK_HEALTH_AGE, Some(float(age))),
                (catalog::DISK_SIZE, said.size),
                (catalog::DISK_TEMPERATURE, said.temperature.filter(|_| fresh)),
                (catalog::DISK_WEAR, said.wear),
                (catalog::DISK_POWERED_ON, said.powered),
                (catalog::DISK_SECTORS_UNREAD, said.unread),
                (catalog::DISK_SECTORS_REPLACED, said.replaced),
            ]
            .into_iter()
            .filter_map(|(metric, n)| Some(Point::of(metric, &disk.name, n?))),
        );
    }
    (words, points)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn hard_disk(replaced: &str, unread: &str, celsius: u64) -> Value {
        let attribute = |id: u64, raw: &str| json!({ "id": id, "name": "x", "value": 100, "raw": { "value": 9_000_000_000_u64, "string": raw } });
        json!({
            "device": { "name": "/dev/sda", "type": "sat", "protocol": "ATA" },
            "model_name": "Example HDD", "serial_number": "EXAMPLE01",
            "user_capacity": { "bytes": 8_000_000_000_000_u64 },
            "rotation_rate": 7200,
            "smart_status": { "passed": true },
            "ata_smart_attributes": { "table": [attribute(5, replaced), attribute(197, unread), attribute(198, "0")] },
            "power_on_time": { "hours": 100 },
            "temperature": { "current": celsius }
        })
    }

    fn nvme(warning: u64, used: u64) -> Value {
        json!({
            "device": { "name": "/dev/nvme0n1", "type": "nvme", "protocol": "NVMe" },
            "model_name": "Example NVMe",
            "smart_status": { "passed": warning == 0, "nvme": { "value": warning } },
            "nvme_smart_health_information_log": { "critical_warning": warning, "percentage_used": used },
            "temperature": { "current": 81 }
        })
    }

    fn health(says: &Value) -> String {
        said(says, false, None, 0).map(|s| s.health).unwrap_or_default()
    }

    #[test]
    fn a_disk_says_how_it_is() {
        let good = said(&hard_disk("0", "0", 39), true, None, 7);
        let good = good.expect("it says something");
        assert_eq!(
            (good.health.as_str(), good.kind.as_str(), good.at),
            ("healthy", "hard disk", 7)
        );
        assert_eq!((good.powered, good.wear), (Some(360_000.0), None));
        assert_eq!(
            health(&hard_disk("16 (0 3)", "8", 39)),
            "bad sectors, 8 could not be read and 16 were replaced"
        );
        assert_eq!(health(&hard_disk("1", "0", 39)), "bad sectors, 1 was replaced");
        let mut failing = hard_disk("0", "0", 39);
        failing["smart_status"]["passed"] = json!(false);
        assert_eq!(health(&failing), "failing, it says so itself");
        assert_eq!(health(&nvme(0, 31)), "healthy");
        assert_eq!(health(&nvme(0, 104)), "worn, 104 % of its life is used");
        // It says "failed" of its own heat too.
        assert_eq!(health(&nvme(2, 5)), "hot, 81 °C");
        assert_eq!(health(&nvme(6, 5)), "failing, it is not reliable any more");
    }

    #[test]
    fn an_ssd_counts_its_sectors_in_its_own_way() {
        let mut ssd = hard_disk("12", "1", 33);
        ssd["rotation_rate"] = json!(0);
        ssd["ata_smart_attributes"]["table"][2] = json!({ "id": 231, "name": "SSD_Life_Left", "value": 88 });
        let is = said(&ssd, false, None, 0).expect("it says something");
        assert_eq!((is.health.as_str(), is.kind.as_str()), ("healthy", "SSD"));
        assert_eq!((is.wear, is.replaced), (Some(12.0), None));
    }

    #[test]
    fn a_warm_disk_does_not_come_and_go() {
        let hot = |celsius, was| {
            let last = Said {
                hot: was,
                ..Said::default()
            };
            said(&hard_disk("0", "0", celsius), true, Some(&last), 0).is_some_and(|s| s.hot)
        };
        assert_eq!(
            [hot(59, false), hot(60, false), hot(58, true), hot(54, true)],
            [false, true, true, false]
        );
    }

    #[test]
    #[cfg(unix)]
    fn only_disks_inside_that_are_real_are_asked() {
        let folder = tempfile::tempdir().expect("a folder");
        let block = folder.path().join("block");
        let add = |name: &str, device: &str, model: &str, spins: &str| {
            let device = folder.path().join("devices").join(device);
            fs::create_dir_all(&device).expect("a folder");
            fs::write(device.join("model"), format!("{model}  \n")).expect("a file");
            fs::write(device.join("wwid"), format!("id of {model}\n")).expect("a file");
            fs::create_dir_all(block.join(name).join("queue")).expect("a folder");
            fs::write(block.join(name).join("queue/rotational"), spins).expect("a file");
            std::os::unix::fs::symlink(device, block.join(name).join("device")).expect("a link");
        };
        add("sda", "pci0/ata1/0:0:0:0", "Example HDD", "1\n");
        add("sdb", "pci0/usb2/2-1/6:0:0:0", "Example stick", "1\n");
        add("sdc", "pci0/virtio3/2:0:0:0", "QEMU HARDDISK", "1\n");
        add("nvme0n1", "pci0/nvme/nvme0", "Example NVMe", "0\n");
        add("nvme0n2", "pci0/nvme/nvme0", "Example NVMe", "0\n");
        add("sr0", "pci0/ata2/1:0:0:0", "Example DVD", "1\n");
        let is = |name: &str, id: &str, spins| (name.to_owned(), id.to_owned(), spins);
        assert_eq!(
            real(&block),
            [
                is("nvme0n1", "id of Example NVMe", false),
                is("sda", "id of Example HDD", true)
            ]
        );
        assert!(real(&folder.path().join("nothing")).is_empty());
    }

    #[test]
    fn what_has_no_smart_is_not_told() {
        let mut none = hard_disk("0", "0", 0);
        none.as_object_mut().expect("an object").remove("smart_status");
        assert_eq!(disk("sda", "a", true, Ok(Answer::Says(none)), None, 1), None);
        let mut virtual_one = hard_disk("0", "0", 31);
        virtual_one["model_name"] = json!("QEMU HARDDISK");
        assert_eq!(
            disk("sda", "a", true, Ok(Answer::Says(virtual_one)), None, 1),
            None
        );
    }

    #[test]
    fn smartctl_is_understood() {
        assert_eq!(answer(Some(3), "{}"), Ok(Answer::Asleep));
        let says = |text: &str| json!({ "smartctl": { "messages": [{ "string": text }] } }).to_string();
        let old = says("Device is in STANDBY mode, exit(2)");
        assert_eq!(answer(Some(2), &old), Ok(Answer::Asleep));
        let gone = "Smartctl open device: /dev/sda failed: No such device";
        assert_eq!(answer(Some(2), &says(gone)), Err(gone.to_owned()));
        assert!(answer(Some(1), "=======> UNRECOGNIZED OPTION: json").is_err());
    }

    #[test]
    fn a_disk_that_sleeps_is_as_it_was() {
        let awake = disk(
            "sda",
            "a",
            true,
            Ok(Answer::Says(hard_disk("0", "8", 41))),
            None,
            1_000,
        );
        let asleep = disk("sda", "a", true, Ok(Answer::Asleep), awake.as_ref(), 500_000);
        let silent = disk("sda", "a", true, Err("no".to_owned()), awake.as_ref(), 500_000);
        let new = disk("sda", "b", true, Ok(Answer::Asleep), None, 500_000);
        let texts = |disk: Option<Disk>, now| -> Vec<String> {
            let found = Found {
                at: 500_000,
                failed: None,
                disks: disk.into_iter().collect(),
            };
            let (words, _) = told(&found, now);
            words.into_iter().take(3).map(|w| w.text).collect()
        };
        let bad = "bad sectors, 8 could not be read";
        assert_eq!(texts(asleep.clone(), 500_100), ["looked", "asleep", bad]);
        let unknown = "unknown, it was not read for a day";
        assert_eq!(texts(silent, 500_100), ["looked", "no answer, no", unknown]);
        assert_eq!(texts(new, 500_100), ["looked", "asleep"]);
        // Nobody asks any more: that is no reason to call it well.
        assert_eq!(texts(asleep, 500_001 + OLD)[2], unknown);
        assert!(texts(None, 500_100).is_empty(), "no disks, nothing to say");
    }
}
