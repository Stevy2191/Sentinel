//! Who owns a `sysObjectID`: the vendors people have, by their number at
//! IANA.

use crate::Oid;

const ENTERPRISES: [u32; 6] = [1, 3, 6, 1, 4, 1];

const VENDORS: &[(u32, &str)] = &[
    (9, "Cisco"),
    (11, "HP"),
    (318, "APC"),
    (534, "Eaton"),
    (674, "Dell"),
    (850, "Tripp Lite"),
    (1347, "Kyocera"),
    (2435, "Brother"),
    (2636, "Juniper"),
    (4413, "Ubiquiti"),
    (4526, "Netgear"),
    (6486, "Alcatel-Lucent"),
    (6574, "Synology"),
    (11863, "TP-Link"),
    (12356, "Fortinet"),
    (14823, "Aruba"),
    (14988, "MikroTik"),
    (17713, "Cambium Networks"),
    (25053, "Ruckus"),
    (25461, "Palo Alto Networks"),
    (29671, "Cisco Meraki"),
    (41112, "Ubiquiti"),
    (47196, "Aruba"),
];

/// The number at IANA that a `sysObjectID` is under.
pub fn enterprise(object_id: &Oid) -> Option<u32> {
    object_id.0.strip_prefix(&ENTERPRISES)?.first().copied()
}

/// The vendor behind a `sysObjectID`. Many small devices run net-snmp
/// (8072), which says nothing about who made them.
pub fn vendor(object_id: &Oid) -> Option<&'static str> {
    let n = enterprise(object_id)?;
    VENDORS.iter().find(|(e, _)| *e == n).map(|(_, v)| *v)
}
