//! What can be looked for on an address, and the check each becomes.

use serde::Serialize;
use utoipa::ToSchema;

/// Something that can answer on an address.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
pub struct Look {
    /// Its key in a policy.
    pub key: &'static str,
    /// What people call it, and its check.
    pub name: &'static str,
    /// Its port.
    pub port: u16,
}

const fn look(key: &'static str, name: &'static str, port: u16) -> Look {
    Look { key, name, port }
}

/// The key of SNMP, which is asked over UDP and tells what the device is.
pub const SNMP: &str = "snmp";

/// Everything that can be looked for, in the order it is shown. Names are
/// those of the checks that Add host offers.
pub const LOOKS: [Look; 9] = [
    look(SNMP, "SNMP", 161),
    look("https", "Web page (HTTPS)", 443),
    look("http", "Web page (HTTP)", 80),
    look("ssh", "SSH", 22),
    look("rdp", "Remote Desktop", 3389),
    look("smb", "File sharing (SMB)", 445),
    look("dns", "DNS server", 53),
    look("smtp", "Mail server (SMTP)", 25),
    look("printing", "Printing", 9100),
];

/// Those that are tried on an address that does not answer to a ping, as
/// far as they are looked for: servers and PCs often answer only there.
const KNOCK: [&str; 3] = ["https", "ssh", "rdp"];

/// The one with this key.
pub fn find(key: &str) -> Option<&'static Look> {
    LOOKS.iter().find(|l| l.key == key)
}

/// The TCP ones of a policy.
pub fn over_tcp(look_for: &[String]) -> impl Iterator<Item = &'static Look> + '_ {
    LOOKS
        .iter()
        .filter(|l| l.key != SNMP && look_for.iter().any(|k| k == l.key))
}

/// Which of them to try when there is no answer to a ping.
pub fn knock(look_for: &[String]) -> impl Iterator<Item = &'static Look> + '_ {
    over_tcp(look_for).filter(|l| KNOCK.contains(&l.key))
}
