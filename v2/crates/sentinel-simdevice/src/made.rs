//! Switches out of thin air, for load runs: any number of them, each with
//! any number of ports, and counters that grow like those of a real one.

use async_snmp::{Oid, Value};
use bytes::Bytes;

use crate::device::{Cell, Quirks, Tree};
use crate::snmprec::Recording;

const SYSTEM: [u32; 7] = [1, 3, 6, 1, 2, 1, 1];
pub(crate) const IF_ENTRY: [u32; 9] = [1, 3, 6, 1, 2, 1, 2, 2, 1];
const IFX_ENTRY: [u32; 10] = [1, 3, 6, 1, 2, 1, 31, 1, 1, 1];
pub(crate) const LLDP_NEIGHBOR: [u32; 10] = [1, 0, 8802, 1, 1, 2, 1, 4, 1, 1];
/// The enterprise number that is set aside for examples (RFC 5612).
const EXAMPLE: [u32; 8] = [1, 3, 6, 1, 4, 1, 32473, 1];

pub(crate) fn text(s: String) -> Value {
    Value::OctetString(Bytes::from(s))
}

/// Switch number `n` with this many ports. Four of five ports are up; every
/// 24th is an uplink with much more traffic, to the same other switch. The same number is always the
/// same switch.
pub fn switch(n: u32, ports: u32) -> Recording {
    let mut tree = Tree::new();
    let mut put = |base: &[u32], tail: &[u32], cell: Cell| {
        tree.insert(Oid::from_slice(&[base, tail].concat()), cell);
    };
    let fixed = Cell::Fixed;
    let name = format!("lt-sw-{n:04}");
    put(&SYSTEM, &[1, 0], fixed(text("Load test switch, 1.0".to_owned())));
    put(
        &SYSTEM,
        &[2, 0],
        fixed(Value::ObjectIdentifier(Oid::from_slice(&EXAMPLE))),
    );
    put(&SYSTEM, &[3, 0], fixed(Value::TimeTicks(8_640_000 + n * 100)));
    put(&SYSTEM, &[4, 0], fixed(text(String::new())));
    put(&SYSTEM, &[5, 0], fixed(text(name)));
    put(&SYSTEM, &[6, 0], fixed(text("Load test".to_owned())));
    // One processor, and four temperatures and two fans.
    put(
        &[1, 3, 6, 1, 2, 1, 25, 3, 3, 1, 2],
        &[1],
        fixed(Value::Integer(i32::try_from(10 + n % 50).unwrap_or(10))),
    );
    for s in 1..=6 {
        let (name, kind, value) = if s <= 4 {
            (format!("Temp {s}"), 8, 30 + s)
        } else {
            (format!("Fan {}", s - 4), 10, 4000 + s)
        };
        for (column, v) in [(1, kind), (2, 9), (3, 0), (4, value), (5, 1)] {
            put(
                &[1, 3, 6, 1, 2, 1, 99, 1, 1, 1],
                &[column, s],
                fixed(Value::Integer(v.cast_signed())),
            );
        }
        put(&[1, 3, 6, 1, 2, 1, 47, 1, 1, 1, 1], &[7, s], fixed(text(name)));
    }
    for p in 1..=ports {
        let up = p % 5 != 0;
        let uplink = p % 24 == 0;
        // Between 100 bytes and 100 kB a second; uplinks a thousand times that.
        let busy = f64::from(100 + (n * 7919 + p * 104_729) % 100_000);
        let bytes = match (up, uplink) {
            (false, _) => 0.0,
            (true, false) => busy,
            (true, true) => busy * 1000.0,
        };
        let speed: u32 = if uplink { 10_000 } else { 1_000 };
        let count = |rate: f64| Cell::Counter32 {
            start: rate * 1000.0,
            rate,
        };
        let wide = |rate: f64| Cell::Counter64 {
            start: rate * 1000.0,
            rate,
        };
        let mac = [vec![2, 0], (n * 256 + p).to_be_bytes().to_vec()].concat();
        let state = Value::Integer(if up { 1 } else { 2 });
        let errors = if p % 17 == 0 { 0.2 } else { 0.0 };
        for (column, cell) in [
            (1, fixed(Value::Integer(i32::try_from(p).unwrap_or(i32::MAX)))),
            (2, fixed(text(format!("Port {p}")))),
            (3, fixed(Value::Integer(6))),
            (4, fixed(Value::Integer(1500))),
            (5, fixed(Value::Gauge32(speed.saturating_mul(1_000_000)))),
            (6, fixed(Value::OctetString(Bytes::from(mac)))),
            (7, fixed(Value::Integer(1))),
            (8, fixed(state)),
            (9, fixed(Value::TimeTicks(0))),
            (10, count(bytes)),
            (13, count(errors / 2.0)),
            (14, count(errors)),
            (16, count(bytes * 0.6)),
            (19, count(0.0)),
            (20, count(0.0)),
        ] {
            put(&IF_ENTRY, &[column, p], cell);
        }
        for (column, cell) in [
            (1, fixed(text(format!("0/{p}")))),
            (6, wide(bytes)),
            (7, wide(bytes / 800.0)),
            (8, wide(bytes / 80_000.0)),
            (9, wide(bytes / 80_000.0)),
            (10, wide(bytes * 0.6)),
            (11, wide(bytes / 1200.0)),
            (15, fixed(Value::Gauge32(speed))),
            (17, fixed(Value::Integer(1))),
            (
                18,
                fixed(text(if uplink {
                    format!("Uplink {p}")
                } else {
                    String::new()
                })),
            ),
        ] {
            put(&IFX_ENTRY, &[column, p], cell);
        }
        if uplink {
            // What it hears there over LLDP.
            for (column, v) in [
                (4, Value::Integer(4)),
                (5, Value::OctetString(Bytes::from_static(&[2, 1, 0, 0, 0, 1]))),
                (6, Value::Integer(5)),
                (7, text(format!("1/{n}"))),
                (9, text("lt-core".to_owned())),
                (12, Value::OctetString(Bytes::from_static(&[0x20]))),
            ] {
                put(&LLDP_NEIGHBOR, &[column, 0, p, 1], fixed(v));
            }
        }
    }
    Recording {
        tree,
        quirks: Quirks::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_switch_has_its_ports() {
        let s = switch(3, 50);
        let of = |base: &[u32]| {
            s.tree
                .keys()
                .filter(|o| o.starts_with(&Oid::from_slice(base)))
                .count()
        };
        assert_eq!((of(&SYSTEM), of(&IF_ENTRY), of(&IFX_ENTRY)), (6, 750, 500));
        assert_eq!(s.tree, switch(3, 50).tree, "always the same");
        assert_ne!(s.tree, switch(4, 50).tree);
    }
}
