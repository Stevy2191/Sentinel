//! Who made a device, by the first half of its MAC address: the IEEE's list
//! (MA-L), as `<6 hex digits>\t<name>` lines, built from
//! `https://standards-oui.ieee.org/oui/oui.csv`.

use std::collections::HashMap;
use std::io::Read;
use std::sync::LazyLock;

static LIST: &[u8] = include_bytes!("../../assets/oui.tsv.gz");
static MAKERS: LazyLock<HashMap<u32, Box<str>>> = LazyLock::new(|| {
    let mut text = String::new();
    if let Err(e) = flate2::read::GzDecoder::new(LIST).read_to_string(&mut text) {
        tracing::error!(error = %e, "the list of makers cannot be read");
    }
    text.lines()
        .filter_map(|l| {
            let (prefix, name) = l.split_once('\t')?;
            Some((u32::from_str_radix(prefix, 16).ok()?, name.trim().into()))
        })
        .collect()
});

/// The maker of a device with this MAC address (`02:00:00:aa:bb:cc`). `None`
/// for one that is made up, as phones do, and for those not on the list.
pub fn maker(mac: &str) -> Option<&'static str> {
    let digits: String = mac.chars().filter(char::is_ascii_hexdigit).take(6).collect();
    let prefix = u32::from_str_radix(&digits, 16).ok()?;
    MAKERS.get(&prefix).map(AsRef::as_ref)
}

/// The first halves (`00:00:0c:00:00:00`) of the makers with this in their
/// name, in any case.
pub fn prefixes(part: &str) -> Vec<String> {
    let part = part.trim().to_lowercase();
    if part.chars().count() < 3 {
        return Vec::new();
    }
    MAKERS
        .iter()
        .filter(|(_, name)| name.to_lowercase().contains(&part))
        .map(|(p, _)| {
            format!(
                "{:02x}:{:02x}:{:02x}:00:00:00",
                p >> 16 & 0xff,
                p >> 8 & 0xff,
                p & 0xff
            )
        })
        .collect()
}

/// The address was made up by the device itself, or by a hypervisor.
pub fn is_made_up(mac: &str) -> bool {
    mac.get(..2)
        .and_then(|b| u8::from_str_radix(b, 16).ok())
        .is_some_and(|b| b & 2 != 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn makers() {
        assert_eq!(maker("00:00:0c:12:34:56"), Some("Cisco Systems, Inc"));
        assert_eq!(maker("02:00:00:12:34:56"), None);
        assert_eq!(maker("nothing"), None);
        assert!(is_made_up("02:00:00:12:34:56") && !is_made_up("00:00:0c:12:34:56"));
        assert!(MAKERS.len() > 30_000);
        assert!(prefixes("cisco").contains(&"00:00:0c:00:00:00".to_owned()));
        assert!(prefixes("ci").is_empty());
    }
}
