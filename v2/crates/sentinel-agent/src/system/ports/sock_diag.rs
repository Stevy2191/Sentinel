//! The kernel's own list of sockets, as `ss` reads it. It says which control
//! group opened each, so no look into the programs of others is needed, which
//! only root may do.

use std::collections::{HashMap, HashSet};
use std::io;
use std::net::IpAddr;
use std::ops::RangeInclusive;
use std::os::unix::fs::DirEntryExt;
use std::path::Path;
use std::time::Duration;

use rustix::net::netlink::{SOCK_DIAG, SocketAddrNetlink};
use rustix::net::sockopt::{Timeout, set_socket_timeout};
use rustix::net::{AddressFamily, RecvFlags, SendFlags, SocketFlags, SocketType, recv, sendto, socket_with};

use super::Open;
use crate::system::linux;

/// Where the groups of version 2 are, and where next to those of version 1.
/// The kernel's numbers are of these.
const GROUPS: [&str; 2] = ["/sys/fs/cgroup", "/sys/fs/cgroup/unified"];
const MOMENT: &str = "/proc/sys/net/ipv4/ip_local_port_range";
/// More control groups than this are not looked at.
const MOST_GROUPS: usize = 20_000;

/// `AF_INET` and `AF_INET6`.
const FAMILIES: [u8; 2] = [2, 10];
/// The number of the protocol, and the state in which its sockets wait:
/// `TCP_LISTEN`, and `TCP_CLOSE` for a UDP one without a partner.
const PROTOCOLS: [(u8, u32); 2] = [(6, 1 << 10), (17, 1 << 7)];

/// `SOCK_DIAG_BY_FAMILY`, and `NLM_F_REQUEST | NLM_F_DUMP`.
const QUESTION: (u16, u16) = (20, 0x301);
/// `NLMSG_ERROR` and `NLMSG_DONE`.
const ERROR: u16 = 2;
const DONE: u16 = 3;
/// How long the header of a message is, and `inet_diag_msg` behind it.
const HEADER: usize = 16;
const ABOUT: usize = 72;
/// `INET_DIAG_CGROUP_ID`, since Linux 5.8.
const GROUP: u16 = 21;

/// A socket, as the kernel lists it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Listed {
    address: IpAddr,
    port: u16,
    /// The number of its control group's folder.
    group: Option<u64>,
}

/// The control groups that were found, by the number of their folder.
#[derive(Debug, Default)]
pub struct Source {
    groups: HashMap<u64, String>,
}

impl Source {
    pub fn read(
        &mut self,
        container: impl Fn(&str) -> Option<String>,
    ) -> io::Result<(Vec<Open>, RangeInclusive<u16>)> {
        let mut all = Vec::new();
        for (protocol, states) in PROTOCOLS {
            for family in FAMILIES {
                match ask(family, protocol, states) {
                    Ok(found) => all.extend(found.into_iter().map(|l| (protocol == 17, l))),
                    // A kernel without this part, or without IPv6.
                    Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                    Err(e) => return Err(e),
                }
            }
        }
        let ids: HashSet<u64> = all.iter().filter_map(|(_, l)| l.group).collect();
        if ids.iter().any(|id| !self.groups.contains_key(id)) {
            let top = GROUPS.map(Path::new);
            let top = top.into_iter().find(|t| t.join("cgroup.procs").exists());
            self.groups = top.map(|t| groups(t, &ids)).unwrap_or_default();
        }
        let open = all.into_iter().filter_map(|(udp, l)| {
            let group = l.group.and_then(|id| self.groups.get(&id));
            // What a person started goes when that person does.
            if group.is_some_and(|g| g.starts_with("user.slice")) {
                return None;
            }
            Some(Open {
                udp,
                address: l.address,
                port: l.port,
                program: group.and_then(|g| program(g, &container)),
            })
        });
        let open = open.collect();
        Ok((open, linux::from(MOMENT, moment)?))
    }
}

fn moment(text: &str) -> Option<RangeInclusive<u16>> {
    let (first, last) = text.trim().split_once(char::is_whitespace)?;
    Some(first.parse().ok()?..=last.trim().parse().ok()?)
}

/// `system.slice/nginx.service` is `nginx`.
fn program(group: &str, container: impl Fn(&str) -> Option<String>) -> Option<String> {
    if let Some(id) = linux::container(group) {
        return Some(container(id).map_or_else(|| "a container".to_owned(), |n| format!("container {n}")));
    }
    let unit = |part: &str| {
        let ends = [".service", ".socket", ".scope"];
        ends.iter()
            .find_map(|end| part.strip_suffix(end).map(str::to_owned))
    };
    match group.rsplit('/').find_map(unit)?.as_str() {
        // It opens ports for services that start when somebody comes.
        "init" => Some("systemd".to_owned()),
        name => Some(name.to_owned()),
    }
}

/// The paths of these control groups, without looking further than needed.
fn groups(top: &Path, wanted: &HashSet<u64>) -> HashMap<u64, String> {
    let mut found = HashMap::new();
    let mut waiting = vec![top.to_owned()];
    let mut looked = 0;
    while let Some(folder) = waiting.pop() {
        for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
            if !entry.file_type().is_ok_and(|t| t.is_dir()) || looked >= MOST_GROUPS {
                continue;
            }
            looked += 1;
            let path = entry.path();
            if wanted.contains(&entry.ino()) {
                let name = path.strip_prefix(top).unwrap_or(&path);
                found.insert(entry.ino(), name.to_string_lossy().into_owned());
            }
            waiting.push(path);
        }
    }
    found
}

fn ask(family: u8, protocol: u8, states: u32) -> io::Result<Vec<Listed>> {
    let socket = socket_with(
        AddressFamily::NETLINK,
        SocketType::RAW,
        SocketFlags::CLOEXEC,
        Some(SOCK_DIAG),
    )?;
    set_socket_timeout(&socket, Timeout::Recv, Some(Duration::from_secs(2)))?;

    // `inet_diag_req_v2`: all sockets, so its 48 bytes about one are 0.
    let mut question = vec![0; HEADER + 56];
    let length = u32::try_from(question.len()).unwrap_or_default();
    question[..4].copy_from_slice(&length.to_ne_bytes());
    question[4..6].copy_from_slice(&QUESTION.0.to_ne_bytes());
    question[6..8].copy_from_slice(&QUESTION.1.to_ne_bytes());
    question[HEADER] = family;
    question[HEADER + 1] = protocol;
    question[HEADER + 4..HEADER + 8].copy_from_slice(&states.to_ne_bytes());
    sendto(
        &socket,
        &question,
        SendFlags::empty(),
        &SocketAddrNetlink::new(0, 0),
    )?;

    let mut all = Vec::new();
    let mut buffer = vec![0u8; 64 * 1024];
    loop {
        let (length, _) = recv(&socket, buffer.as_mut_slice(), RecvFlags::empty())?;
        if length == 0 || answer(&buffer[..length], &mut all)? {
            return Ok(all);
        }
    }
}

/// Reads the messages of one answer. Whether they were the last.
fn answer(mut bytes: &[u8], all: &mut Vec<Listed>) -> io::Result<bool> {
    let short = || io::Error::new(io::ErrorKind::InvalidData, "an odd answer of the kernel");
    while !bytes.is_empty() {
        let length = usize::try_from(n32(bytes, 0).ok_or_else(short)?).map_err(|_| short())?;
        let kind = n16(bytes, 4).ok_or_else(short)?;
        let message = bytes.get(HEADER..length).ok_or_else(short)?;
        match kind {
            DONE => return Ok(true),
            ERROR => {
                let code = n32(message, 0).ok_or_else(short)?.cast_signed();
                return Err(io::Error::from_raw_os_error(code.saturating_neg()));
            }
            _ => all.extend(listed(message)),
        }
        bytes = bytes.get(length.next_multiple_of(4)..).unwrap_or_default();
    }
    Ok(false)
}

/// An `inet_diag_msg` with what comes behind it.
fn listed(message: &[u8]) -> Option<Listed> {
    let address = message.get(8..24)?;
    let address = if *message.first()? == FAMILIES[0] {
        IpAddr::from(*address.first_chunk::<4>()?)
    } else {
        IpAddr::from(*address.first_chunk::<16>()?)
    };
    let mut more = message.get(ABOUT..)?;
    let mut group = None;
    while let (Some(length), Some(kind)) = (n16(more, 0), n16(more, 2)) {
        let length = usize::from(length).max(4);
        if kind == GROUP {
            let id = more.get(4..length).and_then(|b| b.first_chunk::<8>());
            group = id.map(|b| u64::from_ne_bytes(*b));
        }
        more = more.get(length.next_multiple_of(4)..).unwrap_or_default();
    }
    Some(Listed {
        address,
        port: u16::from_be_bytes(*message.get(4..)?.first_chunk()?),
        group,
    })
}

fn n16(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_ne_bytes(*bytes.get(at..)?.first_chunk()?))
}

fn n32(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_ne_bytes(*bytes.get(at..)?.first_chunk()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_control_group_says_what_listens() {
        let id = "ab".repeat(32);
        let web = |i: &str| (i == id).then(|| "web".to_owned());
        let is = |group: &str| program(group, web);
        assert_eq!(is("system.slice/nginx.service").as_deref(), Some("nginx"));
        assert_eq!(is("system.slice/app.service/workers").as_deref(), Some("app"));
        assert_eq!(is("system.slice/ssh.socket").as_deref(), Some("ssh"));
        assert_eq!(is("init.scope").as_deref(), Some("systemd"));
        assert_eq!(
            is(&format!("system.slice/docker-{id}.scope")).as_deref(),
            Some("container web")
        );
        assert_eq!(is("something"), None);
    }

    #[test]
    fn the_folders_have_numbers() -> io::Result<()> {
        let top = tempfile::tempdir()?;
        let unit = top.path().join("system.slice/db.service");
        std::fs::create_dir_all(&unit)?;
        let id = std::os::unix::fs::MetadataExt::ino(&std::fs::metadata(&unit)?);
        let found = groups(top.path(), &HashSet::from([id]));
        assert_eq!(found, HashMap::from([(id, "system.slice/db.service".to_owned())]));
        Ok(())
    }

    #[test]
    fn a_damaged_answer_is_an_error() {
        let mut all = Vec::new();
        assert!(answer(&[1, 2], &mut all).is_err());
        // Longer than it is.
        let mut odd = vec![0; HEADER];
        odd[0] = 200;
        assert!(answer(&odd, &mut all).is_err());
        // Shorter than its own header.
        odd[0] = 4;
        assert!(answer(&odd, &mut all).is_err());
        // The kernel says no.
        let mut no = vec![0; HEADER + 4];
        no[0] = 20;
        no[4] = 2;
        no[HEADER..].copy_from_slice(&(-2i32).to_ne_bytes());
        let error = answer(&no, &mut all).expect_err("an error");
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
        assert!(all.is_empty());
    }

    #[test]
    fn what_comes_behind_is_read() {
        let mut m = vec![0; ABOUT];
        m[0] = 2;
        m[4..6].copy_from_slice(&443u16.to_be_bytes());
        m[8..12].copy_from_slice(&[10, 0, 0, 1]);
        // One that says nothing here, of an odd length, and then the group.
        m.extend([5, 0, 8, 0, 1, 0, 0, 0]);
        m.extend([12, 0, 21, 0]);
        m.extend(77u64.to_ne_bytes());
        let is = Listed {
            address: [10, 0, 0, 1].into(),
            port: 443,
            group: Some(77),
        };
        assert_eq!(listed(&m), Some(is));
        assert_eq!(moment("32768\t60999\n"), Some(32_768..=60_999));
    }
}
