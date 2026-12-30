//! Which machine this is: what the server matches with a host.

use std::net::{IpAddr, ToSocketAddrs, UdpSocket};
#[cfg(target_os = "linux")]
use std::path::Path;

use sentinel_core::agent::messages::{Machine, Os};

/// The machine's UUID, written here before each start of the service
/// (`package/which-machine.sh`): on Linux only root may read it, and the agent
/// is not root.
#[cfg(target_os = "linux")]
const UUID: &str = "/run/sentinel-agent/machine-uuid";

/// What can be found out. Nothing here is needed to start; the server asks a
/// person when it is too little.
#[cfg(target_os = "linux")]
pub fn this() -> Machine {
    let line = |path: &str| {
        std::fs::read_to_string(path)
            .map(|t| t.trim().to_owned())
            .unwrap_or_default()
    };
    let release = std::fs::read_to_string("/etc/os-release")
        .or_else(|_| std::fs::read_to_string("/usr/lib/os-release"))
        .unwrap_or_default();
    let uuid = std::fs::read_to_string(UUID)
        .or_else(|_| std::fs::read_to_string("/sys/class/dmi/id/product_uuid"))
        .ok()
        .map(|t| t.trim().to_owned())
        .filter(|t| !t.is_empty());
    Machine {
        hostname: line("/proc/sys/kernel/hostname"),
        os: Os::Linux,
        os_name: pretty_name(&release).unwrap_or_else(|| "Linux".to_owned()),
        kernel: line("/proc/sys/kernel/osrelease"),
        arch: std::env::consts::ARCH.to_owned(),
        uuid,
        macs: macs(Path::new("/sys/class/net")),
        address: None,
    }
}

#[cfg(windows)]
pub fn this() -> Machine {
    use winreg::RegKey;
    use winreg::enums::HKEY_LOCAL_MACHINE;

    let local = RegKey::predef(HKEY_LOCAL_MACHINE);
    let text = |key: &str, name: &str| {
        local
            .open_subkey(key)
            .and_then(|k| k.get_value::<String, _>(name))
            .unwrap_or_default()
    };
    let version = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
    let revision: u32 = local
        .open_subkey(version)
        .and_then(|k| k.get_value("UBR"))
        .unwrap_or_default();
    Machine {
        hostname: text(r"SYSTEM\CurrentControlSet\Services\Tcpip\Parameters", "Hostname"),
        os: Os::Windows,
        os_name: text(version, "ProductName"),
        kernel: format!("10.0.{}.{revision}", text(version, "CurrentBuild")),
        arch: std::env::consts::ARCH.to_owned(),
        uuid: sentinel_winapi::firmware_table()
            .ok()
            .and_then(|t| smbios_uuid(&t)),
        // The UUID is enough to tell a machine; D1 reads the network cards.
        macs: Vec::new(),
        address: None,
    }
}

/// The address from which this host reaches the server. Nothing is sent: the
/// system only picks the way.
pub fn address_toward(server: &str) -> Option<IpAddr> {
    let (secure, rest) = match server.split_once("://")? {
        ("https", rest) => (true, rest),
        (_, rest) => (false, rest),
    };
    let host = rest.split('/').next()?;
    let has_port = host
        .rsplit_once(':')
        .is_some_and(|(_, port)| port.parse::<u16>().is_ok());
    let host = if has_port {
        host.to_owned()
    } else {
        format!("{host}:{}", if secure { 443 } else { 80 })
    };
    let to = host.to_socket_addrs().ok()?.next()?;
    let from = if to.is_ipv4() { "0.0.0.0:0" } else { "[::]:0" };
    let socket = UdpSocket::bind(from).ok()?;
    socket.connect(to).ok()?;
    socket.local_addr().ok().map(|a| a.ip())
}

#[cfg(target_os = "linux")]
fn pretty_name(release: &str) -> Option<String> {
    let value = release.lines().find_map(|l| l.strip_prefix("PRETTY_NAME="))?;
    let value = value.trim().trim_matches(['"', '\'']);
    (!value.is_empty()).then(|| value.to_owned())
}

/// Of the cards that are hardware, or that a hypervisor shows as such. Those
/// of containers, bridges and VPNs say nothing about the machine.
#[cfg(target_os = "linux")]
fn macs(net: &Path) -> Vec<[u8; 6]> {
    let mut macs: Vec<[u8; 6]> = std::fs::read_dir(net)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|card| card.path().join("device").exists())
        .filter_map(|card| std::fs::read_to_string(card.path().join("address")).ok())
        .filter_map(|text| mac(text.trim()))
        .collect();
    macs.sort_unstable();
    macs.dedup();
    macs.truncate(sentinel_core::agent::messages::MAX_MACS);
    macs
}

#[cfg(target_os = "linux")]
fn mac(text: &str) -> Option<[u8; 6]> {
    let mut parts = text.split(':').map(|p| u8::from_str_radix(p, 16).ok());
    let mut mac = [0; 6];
    for byte in &mut mac {
        *byte = parts.next()??;
    }
    (parts.next().is_none() && mac != [0; 6]).then_some(mac)
}

/// The UUID in what Windows hands out of the firmware: 8 bytes about the
/// table, then the table. Each entry is its kind, its length, a handle and its
/// fields, then texts up to two zeros. Kind 1 is the machine.
#[cfg(any(windows, test))]
fn smbios_uuid(raw: &[u8]) -> Option<String> {
    let mut rest = raw.get(8..)?;
    loop {
        let (kind, length) = (*rest.first()?, usize::from(*rest.get(1)?));
        if length < 4 {
            return None;
        }
        let (entry, after) = rest.split_at_checked(length)?;
        if kind == 1 {
            let id: [u8; 16] = entry.get(8..24)?.try_into().ok()?;
            let [a, b, c, d, e, f, g, h, tail @ ..] = id;
            if id == [0; 16] || id == [0xff; 16] {
                return None;
            }
            // The first three numbers are stored lowest byte first.
            let tail: String = tail[2..].iter().map(|b| format!("{b:02x}")).collect();
            return Some(format!(
                "{d:02x}{c:02x}{b:02x}{a:02x}-{f:02x}{e:02x}-{h:02x}{g:02x}-{:02x}{:02x}-{tail}",
                id[8], id[9]
            ));
        }
        let end = after.windows(2).position(|two| two == [0, 0])?;
        rest = &after[end + 2..];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_knows_the_address_toward_the_server() {
        let own = "127.0.0.1".parse().ok();
        assert_eq!(address_toward("http://127.0.0.1:3199/api/v2/agent"), own);
        assert_eq!(address_toward("https://127.0.0.1"), own);
        assert_eq!(address_toward("127.0.0.1"), None);
    }

    #[test]
    fn the_uuid_is_found_in_the_firmware() {
        let mut raw = vec![0; 8];
        // Another entry first, with a text.
        raw.extend([0, 5, 0, 0, 1]);
        raw.extend(b"maker\0\0");
        raw.extend([1, 27, 1, 0, 0, 0, 0, 0]);
        raw.extend([
            0x44, 0x45, 0x4c, 0x4c, 0x51, 0x00, 0x10, 0x30, 0x80, 0x52, 0xb4, 0xc0, 0x4f, 0x4b, 0x31, 0x32,
        ]);
        raw.extend([0, 0, 0, 0, 0]);
        let found = smbios_uuid(&raw);
        assert_eq!(found.as_deref(), Some("4c4c4544-0051-3010-8052-b4c04f4b3132"));
        // Cut off anywhere, it is no UUID and no panic.
        for end in 0..raw.len() - 5 {
            let _ = smbios_uuid(&raw[..end]);
        }
        assert_eq!(smbios_uuid(&raw[..30]), None);
        assert_eq!(smbios_uuid(&[0; 64]), None);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn only_real_cards_count() -> std::io::Result<()> {
        let net = tempfile::tempdir()?;
        for (name, address, real) in [
            ("eth0", "52:54:00:01:02:03\n", true),
            ("docker0", "02:42:00:00:00:01\n", false),
            ("ib0", "80:00:02:08:fe:80:00:00\n", true),
            ("odd", "00:00:00:00:00:00\n", true),
        ] {
            let card = net.path().join(name);
            std::fs::create_dir_all(if real { card.join("device") } else { card.clone() })?;
            std::fs::write(card.join("address"), address)?;
        }
        assert_eq!(macs(net.path()), [[0x52, 0x54, 0, 1, 2, 3]]);
        Ok(())
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_name_of_the_system() {
        let release = "NAME=\"Debian GNU/Linux\"\nPRETTY_NAME=\"Debian GNU/Linux 13 (trixie)\"\n";
        assert_eq!(
            pretty_name(release).as_deref(),
            Some("Debian GNU/Linux 13 (trixie)")
        );
        assert_eq!(pretty_name("ID=x\n"), None);
    }

    #[test]
    fn this_machine_has_a_name() {
        assert!(!this().hostname.is_empty());
    }
}
