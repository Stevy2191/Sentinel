//! Whether two addresses are one device. Two proposals for one device are a
//! nuisance; two devices in one proposal are worse, because one of them is
//! never seen. So where it is not sure, they are two.

use sentinel_store::discovery::{Found, Identity};

/// Serial numbers that makers leave in when they have none.
const NO_SERIAL: [&str; 12] = [
    "to be filled by o.e.m.",
    "default string",
    "system serial number",
    "chassis serial number",
    "not specified",
    "not available",
    "not applicable",
    "unspecified",
    "unknown",
    "123456789",
    "0123456789",
    "1234567890",
];

/// Whether a serial number is one of a kind.
pub fn tells(serial: &str) -> bool {
    let s = serial.trim().to_lowercase();
    let first = s.chars().next();
    s.len() >= 5 && !s.chars().all(|c| Some(c) == first) && !NO_SERIAL.contains(&s.as_str())
}

/// Whether two are one device.
pub fn device(a: &Identity, b: &Identity) -> bool {
    if let (Some(x), Some(y)) = (&a.serial, &b.serial) {
        return x == y;
    }
    if let (Some(x), Some(y)) = (&a.chassis, &b.chassis) {
        return x == y;
    }
    // One of its other addresses, as it says itself. Not two that share one:
    // every server with containers has the same address inside.
    if a.addresses.contains(&b.address) || b.addresses.contains(&a.address) {
        return true;
    }
    match (&a.mac, &b.mac) {
        (Some(x), Some(y)) => x == y,
        // An address that was given to another device since.
        _ => a.address == b.address,
    }
}

/// Whether a host is this device. The other addresses of a host were typed in
/// by people, so one that both have says enough.
pub fn host(host: &Identity, found: &Identity) -> bool {
    let differ = |a: &Option<String>, b: &Option<String>| a.is_some() && b.is_some() && a != b;
    device(host, found)
        || (!differ(&host.serial, &found.serial)
            && !differ(&host.chassis, &found.chassis)
            && !host.addresses.is_disjoint(&found.addresses))
}

/// What is known after a device was seen again. It stays at the address it
/// was found at as long as that is its own. `both`: it was seen there in the
/// same run.
pub fn merged(old: Found, new: Found, both: bool) -> Found {
    let moved = new.is.address != old.is.address;
    let still = !moved
        || both
        || new.is.addresses.contains(&old.is.address)
        || old.is.addresses.contains(&new.is.address);
    // It answered over SNMP before, and not here or not now: that is no
    // reason to forget what it said.
    let says_less = new.profile.is_none() && old.profile.is_some();
    let same_place = !moved || new.profile.is_some() == old.profile.is_some();
    if still && (says_less || (moved && same_place)) {
        let mut kept = old;
        let all = new.is.addresses.into_iter().chain([new.is.address]);
        kept.is.addresses.extend(all);
        kept.is.addresses.remove(&kept.is.address);
        if !moved {
            kept.is.mac = new.is.mac.or(kept.is.mac);
            kept.dns = new.dns.or(kept.dns);
            kept.netbios = new.netbios.or(kept.netbios);
        }
        return kept;
    }
    let mut now = new;
    if still && moved {
        now.is.addresses.insert(old.is.address);
    }
    now.dns = now.dns.or(old.dns);
    now.netbios = now.netbios.or(old.netbios);
    now.is.mac = now.is.mac.or(old.is.mac);
    now
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(address: &str, others: &[&str]) -> Identity {
        Identity {
            address: address.to_owned(),
            addresses: others.iter().map(|a| (*a).to_owned()).collect(),
            ..Identity::default()
        }
    }

    fn with(mut i: Identity, serial: &str, chassis: &str, mac: &str) -> Identity {
        let some = |t: &str| (!t.is_empty()).then(|| t.to_owned());
        (i.serial, i.chassis, i.mac) = (some(serial), some(chassis), some(mac));
        i
    }

    #[test]
    fn one_device_with_many_addresses() {
        let core = with(
            at("10.20.0.1", &["10.20.1.1"]),
            "FOC1234",
            "02:00:00:00:00:01",
            "",
        );
        let same = |b: &Identity| device(&core, b) && device(b, &core);
        assert!(
            same(&with(at("10.20.9.9", &[]), "FOC1234", "", "")),
            "its serial number"
        );
        assert!(
            same(&with(at("10.20.9.9", &[]), "", "02:00:00:00:00:01", "")),
            "its chassis"
        );
        assert!(same(&at("10.20.1.1", &[])), "one of its own addresses");
        assert!(
            !same(&with(at("10.20.1.1", &[]), "FOC9999", "", "")),
            "another serial number"
        );
        assert!(
            !same(&at("10.20.0.2", &["10.20.1.1"])),
            "an address that both have"
        );
    }

    #[test]
    fn an_address_that_was_given_to_another() {
        let pc = |mac: &str| with(at("10.20.0.50", &[]), "", "", mac);
        assert!(!device(&pc("02:00:00:00:00:0a"), &pc("02:00:00:00:00:0b")));
        assert!(device(&pc("02:00:00:00:00:0a"), &pc("")));
        let moved = with(at("10.20.0.77", &[]), "", "", "02:00:00:00:00:0a");
        assert!(device(&pc("02:00:00:00:00:0a"), &moved));
    }

    #[test]
    fn serial_numbers_that_tell_nothing() {
        for s in ["", "0", "0000000000", "To Be Filled By O.E.M.", "Unknown", "1234"] {
            assert!(!tells(s), "{s}");
        }
        assert!(tells("FOC1234X0AB"));
    }

    fn found(is: Identity, profile: Option<&str>) -> Found {
        Found {
            is,
            profile: profile.map(str::to_owned),
            ..Found::default()
        }
    }

    #[test]
    fn it_stays_where_it_was_found() {
        let old = found(at("10.20.0.1", &["10.20.1.1"]), Some("cisco"));
        let now = merged(
            old.clone(),
            found(at("10.20.1.1", &["10.20.0.1", "10.20.2.1"]), Some("cisco")),
            false,
        );
        assert_eq!(now.is, at("10.20.0.1", &["10.20.1.1", "10.20.2.1"]));
        // It does not answer over SNMP at its other address, or just now.
        let now = merged(old.clone(), found(at("10.20.1.1", &[]), None), false);
        assert_eq!(
            (now.is.address.as_str(), now.profile.as_deref()),
            ("10.20.0.1", Some("cisco"))
        );
        // It answers only at its other one.
        let now = merged(
            found(at("10.20.0.1", &[]), None),
            found(at("10.20.1.1", &["10.20.0.1"]), Some("cisco")),
            false,
        );
        assert_eq!(now.is, at("10.20.1.1", &["10.20.0.1"]));
        // It moved.
        let now = merged(
            old.clone(),
            found(at("10.20.0.9", &["10.20.1.1"]), Some("cisco")),
            false,
        );
        assert_eq!(now.is, at("10.20.0.9", &["10.20.1.1"]));
        // It has both.
        let now = merged(old, found(at("10.20.0.9", &[]), Some("cisco")), true);
        assert_eq!(now.is, at("10.20.0.1", &["10.20.0.9", "10.20.1.1"]));
    }
}
