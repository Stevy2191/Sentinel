//! What tells one machine from another. All of it comes from the agent, so it
//! only counts for one that is trusted by its token or by a person.

use sentinel_core::agent::messages::{Machine, Os};
use sentinel_probes::tcp::printable;
use uuid::Uuid;

/// UUIDs that makers left in the BIOS of many machines.
const SHARED: [u128; 2] = [
    0x03000200_0400_0500_0006_000700080009,
    0x12345678_1234_5678_90ab_cddeefaabbcc,
];

/// Cards that many machines have with the same address.
const SHARED_MACS: [[u8; 3]; 2] = [
    // Docker's bridges.
    [0x02, 0x42, 0xac],
    // Cisco's VPN client.
    [0x00, 0x05, 0x9a],
];

/// The machine's own UUID, the same for both ways to write it: systems and
/// hypervisors do not agree on the order of the bytes in its first half.
pub fn uuid(text: &str) -> Option<Uuid> {
    let uuid = Uuid::parse_str(text.trim()).ok()?;
    let bytes = uuid.as_bytes();
    let swapped = Uuid::from_bytes_le(*bytes);
    let shared = bytes.iter().all(|b| *b == bytes[0])
        || SHARED
            .iter()
            .any(|s| [uuid, swapped].contains(&Uuid::from_u128(*s)));
    (!shared).then(|| uuid.min(swapped))
}

/// The addresses of cards that no other machine has, as text.
pub fn macs(all: &[[u8; 6]]) -> Vec<String> {
    let mut macs: Vec<String> = all
        .iter()
        // Never a group's address, nor an empty one.
        .filter(|m| m[0] & 1 == 0 && **m != [0; 6])
        .filter(|m| !SHARED_MACS.iter().any(|s| m.starts_with(s)))
        .map(|m| m.map(|b| format!("{b:02x}")).join(":"))
        .collect();
    macs.sort_unstable();
    macs.dedup();
    macs
}

/// A machine's texts, fit to keep and to show.
pub struct Said {
    pub hostname: String,
    pub os: &'static str,
    pub os_name: String,
    pub kernel: String,
    pub arch: String,
}

impl Said {
    pub fn new(machine: &Machine) -> Self {
        let text = |t: &str, max| printable(t.as_bytes(), max).trim().to_owned();
        Self {
            // As long as the name of a host.
            hostname: text(&machine.hostname, 128),
            os: match machine.os {
                Os::Linux => "linux",
                Os::Windows => "windows",
                Os::Unknown => "unknown",
            },
            os_name: text(&machine.os_name, 128),
            kernel: text(&machine.kernel, 128),
            arch: text(&machine.arch, 32),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_uuid_is_the_same_in_both_byte_orders() {
        let linux = uuid("4c4c4544-0051-3010-8052-b4c04f4b3132");
        assert!(linux.is_some());
        assert_eq!(linux, uuid("44454C4C-5100-1030-8052-B4C04F4B3132"));
        assert_ne!(linux, uuid("4c4c4544-0051-3010-8052-b4c04f4b3133"));
    }

    #[test]
    fn what_many_machines_have_says_nothing() {
        for shared in [
            "",
            "Not Specified",
            "00000000-0000-0000-0000-000000000000",
            "FFFFFFFF-FFFF-FFFF-FFFF-FFFFFFFFFFFF",
            "03000200-0400-0500-0006-000700080009",
            "00020003-0004-0005-0006-000700080009",
        ] {
            assert_eq!(uuid(shared), None, "{shared}");
        }
        let own = [0x52, 0x54, 0, 1, 2, 3];
        let all = [
            [0; 6],
            [0xff; 6],
            [0x01, 0, 0x5e, 0, 0, 1],
            [0x02, 0x42, 0xac, 0x11, 0, 2],
            [0x00, 0x05, 0x9a, 0x3c, 0x7a, 0x00],
            own,
            own,
        ];
        assert_eq!(macs(&all), ["52:54:00:01:02:03"]);
    }
}
