//! File systems and disks of a Linux system.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::Path;

use sentinel_core::agent::catalog;

use super::linux::from;
use super::{Disk, float, percent};
use crate::sample::Point;

/// File systems that are on a disk here. One from another host is left out:
/// asking waits forever when that host is away. So are those that only exist
/// in memory.
const ON_DISK: [&str; 15] = [
    "bcachefs", "btrfs", "exfat", "ext2", "ext3", "ext4", "f2fs", "fuseblk", "jfs", "ntfs", "ntfs3",
    "reiserfs", "vfat", "xfs", "zfs",
];

/// Where containers, packages and sticks come and go.
const PASSING: [&str; 7] = [
    "/media/",
    "/run/",
    "/snap/",
    "/var/lib/containers/",
    "/var/lib/docker/",
    "/var/lib/kubelet/",
    "/var/snap/",
];

const MAX_FILE_SYSTEMS: usize = 64;
const MAX_DISKS: usize = 48;

/// A line of `/proc/self/mountinfo`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Mount {
    /// The device, or something like it: the same for the same file system.
    device: String,
    folder: String,
    kind: String,
    source: String,
}

/// How full a file system is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Space {
    used: u64,
    /// What people who are not root can still write.
    left: u64,
    inodes: u64,
    inodes_used: u64,
}

pub fn file_systems() -> io::Result<Vec<Point>> {
    let mounts = from("/proc/self/mountinfo", |text| Some(mounts(text)))?;
    Ok(points(&mounts, |folder| {
        // A container has single files of its host mounted.
        let s = Path::new(folder)
            .is_dir()
            .then(|| rustix::fs::statvfs(folder).ok())??;
        let bytes = |blocks: u64| blocks.saturating_mul(s.f_frsize);
        Some(Space {
            used: bytes(s.f_blocks.saturating_sub(s.f_bfree)),
            left: bytes(s.f_bavail),
            inodes: s.f_files,
            inodes_used: s.f_files.saturating_sub(s.f_ffree),
        })
    }))
}

/// Each file system once, at the shortest of its folders.
fn mounts(text: &str) -> Vec<Mount> {
    let all: Vec<Mount> = text.lines().filter_map(mount).collect();
    // Mounted when someone looks: asking would keep it there for good.
    let on_demand: BTreeSet<&str> = all
        .iter()
        .filter(|m| m.kind == "autofs")
        .map(|m| m.folder.as_str())
        .collect();
    let mut once: BTreeMap<&str, &Mount> = BTreeMap::new();
    for m in &all {
        if !ON_DISK.contains(&m.kind.as_str())
            || PASSING.iter().any(|p| m.folder.starts_with(p))
            || on_demand.contains(m.folder.as_str())
        {
            continue;
        }
        let kept = once.entry(&m.device).or_insert(m);
        if m.folder.len() < kept.folder.len() {
            *kept = m;
        }
    }
    let mut found: Vec<Mount> = once.into_values().cloned().collect();
    found.sort_unstable_by(|a, b| a.folder.cmp(&b.folder));
    found.truncate(MAX_FILE_SYSTEMS);
    found
}

/// `36 35 98:0 / /mnt rw,noatime master:1 - ext4 /dev/sda1 rw`. How many
/// fields come before the dash differs.
fn mount(line: &str) -> Option<Mount> {
    let (first, last) = line.split_once(" - ")?;
    let mut first = first.split(' ').skip(2);
    let mut last = last.split(' ');
    Some(Mount {
        device: first.next()?.to_owned(),
        folder: plain(first.nth(1)?),
        kind: last.next()?.to_owned(),
        source: plain(last.next()?),
    })
}

/// A space is `\040`, and so on.
fn plain(text: &str) -> String {
    let mut out = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let [first, after @ ..] = rest {
        let code = after.get(..3).filter(|_| *first == b'\\').and_then(|digits| {
            let digits = std::str::from_utf8(digits).ok()?;
            u8::from_str_radix(digits, 8).ok()
        });
        match code {
            Some(byte) => {
                out.push(byte);
                rest = &after[3..];
            }
            None => {
                out.push(*first);
                rest = after;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn points(mounts: &[Mount], ask: impl Fn(&str) -> Option<Space>) -> Vec<Point> {
    // The parts of a ZFS pool share its space, and each knows only what is in
    // itself. So a pool counts as one, at the first of its folders.
    let mut found: Vec<(&str, Space)> = Vec::new();
    let mut pools: BTreeMap<&str, usize> = BTreeMap::new();
    for m in mounts {
        let Some(space) = ask(&m.folder) else { continue };
        if m.kind != "zfs" {
            found.push((&m.folder, space));
            continue;
        }
        let pool = m.source.split('/').next().unwrap_or_default();
        if let Some((_, whole)) = pools.get(pool).and_then(|at| found.get_mut(*at)) {
            whole.used = whole.used.saturating_add(space.used);
            whole.left = whole.left.max(space.left);
        } else {
            pools.insert(pool, found.len());
            // It makes places for files as it needs them.
            let space = Space { inodes: 0, ..space };
            found.push((&m.folder, space));
        }
    }
    let mut points = Vec::with_capacity(found.len() * 4);
    for (folder, space) in found {
        // As `df` counts: what is kept for root is not left.
        let total = space.used.saturating_add(space.left);
        if total == 0 {
            continue;
        }
        points.push(Point::of(catalog::STORAGE, folder, percent(space.used, total)));
        points.push(Point::of(catalog::STORAGE_USED, folder, float(space.used)));
        points.push(Point::of(catalog::STORAGE_TOTAL, folder, float(total)));
        if space.inodes > 0 {
            let used = percent(space.inodes_used, space.inodes);
            points.push(Point::of(catalog::INODES, folder, used));
        }
    }
    points
}

pub fn counters() -> io::Result<BTreeMap<String, Disk>> {
    // Those that are hardware, or that a hypervisor shows as such: not their
    // parts, nor what is made of them, which would count everything twice.
    let real = |name: &str| Path::new("/sys/block").join(name).join("device").exists();
    from("/proc/diskstats", |text| Some(disks(text, real)))
}

fn disks(text: &str, real: impl Fn(&str) -> bool) -> BTreeMap<String, Disk> {
    text.lines()
        .filter_map(disk)
        .filter(|(name, _)| !name.starts_with("sr") && !name.starts_with("fd") && real(name))
        .take(MAX_DISKS)
        .map(|(name, disk)| (name.to_owned(), disk))
        .collect()
}

/// Two numbers of the device and its name; then reads: done, merged, sectors,
/// milliseconds; the same of writes; then waiting now, and milliseconds with
/// something to do.
fn disk(line: &str) -> Option<(&str, Disk)> {
    /// Always 512 bytes here, whatever the disk itself has.
    const SECTOR: u64 = 512;
    let mut fields = line.split_whitespace().skip(2);
    let name = fields.next()?;
    let n: Vec<u64> = fields.map_while(|f| f.parse().ok()).collect();
    let n: &[u64; 10] = n.first_chunk()?;
    Some((
        name,
        Disk {
            read_bytes: n[2].checked_mul(SECTOR)?,
            written_bytes: n[6].checked_mul(SECTOR)?,
            done: n[0].checked_add(n[4])?,
            took_ms: n[3].checked_add(n[7])?,
            busy_ms: n[9],
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MOUNTS: &str = "\
22 29 0:21 / /proc rw,relatime - proc proc rw
29 1 8:2 / / rw,relatime shared:1 - ext4 /dev/sda2 rw
30 29 8:2 /var/lib/x /var/lib/x rw shared:1 master:3 - ext4 /dev/sda2 rw
31 29 8:17 / /srv/my\\040files rw - xfs /dev/sdb1 rw
32 29 0:50 / /mnt/nas rw - nfs4 10.20.0.5:/data rw
33 29 7:1 / /snap/core/1 ro - squashfs /dev/loop1 ro
34 29 8:33 / /media/stick rw - vfat /dev/sdc1 rw
35 29 0:40 / /backup rw - autofs systemd-1 rw
36 35 8:49 / /backup rw - ext4 /dev/sdd1 rw
37 29 0:60 / /tank/data rw - zfs tank/data rw
38 29 0:61 / /tank rw - zfs tank rw
39 29 0:62 / /home rw - zfs tank/home rw
";

    fn folders(mounts: &[Mount]) -> Vec<&str> {
        mounts.iter().map(|m| m.folder.as_str()).collect()
    }

    #[test]
    fn what_is_on_a_disk_here_counts_once() {
        let found = mounts(MOUNTS);
        assert_eq!(
            folders(&found),
            ["/", "/home", "/srv/my files", "/tank", "/tank/data"]
        );
    }

    #[test]
    fn odd_lines_do_no_harm() {
        assert_eq!(mount(""), None);
        assert_eq!(mount("1 2 - ext4"), None);
        assert_eq!(plain("a\\040b\\011\\13"), "a b\t\\13");
        assert_eq!(plain("\\999\\"), "\\999\\");
    }

    #[test]
    fn a_pool_counts_as_one() {
        let of = |points: &[Point], metric, folder: &str| {
            let found = points.iter().find(|p| p.metric == metric && p.instance == folder);
            found.map(|p| p.value)
        };
        let points = points(&mounts(MOUNTS), |folder| {
            Some(match folder {
                // 10 % is kept for root.
                "/" => Space {
                    used: 45,
                    left: 45,
                    inodes: 200,
                    inodes_used: 50,
                },
                "/home" => Space {
                    used: 200,
                    left: 100,
                    inodes: 9,
                    inodes_used: 1,
                },
                "/tank/data" => Space {
                    used: 100,
                    left: 100,
                    ..Space::default()
                },
                "/tank" => Space {
                    left: 100,
                    ..Space::default()
                },
                _ => return None,
            })
        });
        assert_eq!(of(&points, catalog::STORAGE, "/"), Some(50.0));
        assert_eq!(of(&points, catalog::INODES, "/"), Some(25.0));
        assert_eq!(of(&points, catalog::STORAGE, "/home"), Some(75.0));
        assert_eq!(of(&points, catalog::STORAGE_TOTAL, "/home"), Some(400.0));
        assert_eq!(of(&points, catalog::INODES, "/home"), None);
        assert_eq!(of(&points, catalog::STORAGE, "/tank"), None);
        assert_eq!(of(&points, catalog::STORAGE, "/srv/my files"), None);
    }

    #[test]
    fn whole_disks_count_and_their_parts_do_not() {
        let text = "\
   8       0 sda 100 5 2000 300 50 5 1000 200 0 400 500 0 0 0 0 0 0
   8       1 sda1 100 5 2000 300 50 5 1000 200 0 400 500
  11       0 sr0 1 0 1 1 0 0 0 0 0 1 1
   7       0 loop0 1 0 1 1 0 0 0 0 0 1 1
   8      16 sdb 1 2 3
";
        let found = disks(text, |name| ["sda", "sr0", "sdb"].contains(&name));
        let sda = Disk {
            read_bytes: 1_024_000,
            written_bytes: 512_000,
            done: 150,
            took_ms: 500,
            busy_ms: 400,
        };
        assert_eq!(found, BTreeMap::from([("sda".to_owned(), sda)]));
    }
}
