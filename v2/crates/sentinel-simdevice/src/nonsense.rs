//! Devices and files that make no sense, for tests: what comes from outside
//! may be anything, and nothing may stop or fail over it.
//!
//! Everything follows from a number, so a failure can be tried again.

use async_snmp::{Oid, Value};

use crate::device::{Cell, Tree};

/// Numbers by chance, the same ones each time (xorshift).
#[derive(Debug, Clone)]
pub struct Dice(u64);

impl Dice {
    /// Another number, another row of throws.
    pub fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1)
    }

    /// Any number.
    pub fn any(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    /// Below `n`.
    pub fn below(&mut self, n: usize) -> usize {
        usize::try_from(self.any() >> 1).unwrap_or(0) % n.max(1)
    }

    /// True once in `n` throws.
    pub fn one_in(&mut self, n: usize) -> bool {
        self.below(n) == 0
    }

    fn pick<T: Copy>(&mut self, of: &[T]) -> T {
        of[self.below(of.len())]
    }
}

/// How many rounds a test makes: `few` as part of the suite, and
/// `SENTINEL_NONSENSE=20` times as many when someone goes looking.
pub fn rounds(few: u64) -> u64 {
    let more = std::env::var("SENTINEL_NONSENSE").ok();
    few * more.and_then(|n| n.parse().ok()).unwrap_or(1)
}

/// Any value that SNMP can carry, the worst ones more often.
pub fn value(dice: &mut Dice) -> Value {
    const TEXTS: [&[u8]; 9] = [
        b"",
        b"\0",
        b"a\0b\0\0",
        b"\xff\xfe\xfd",
        "\u{202e}gnp.exe \u{200b}\u{feff}".as_bytes(),
        b"<script>alert(1)</script>",
        b"'; DROP TABLE hosts; --",
        b"{label} {{ macro }} %s %n",
        b"\x1b[2J\r\n\r\n",
    ];
    let small = |d: &mut Dice| u32::try_from(d.below(300)).unwrap_or(0);
    match dice.below(12) {
        0 => Value::Integer(dice.pick(&[i32::MIN, -1, 0, 1, i32::MAX])),
        1 => Value::Integer(i32::try_from(dice.below(300)).unwrap_or(0)),
        2 => Value::Gauge32(dice.pick(&[0, u32::MAX])),
        3 => Value::Counter32(dice.pick(&[0, u32::MAX])),
        4 => Value::Counter64(dice.pick(&[0, 1 << 53, u64::MAX])),
        5 => Value::TimeTicks(dice.pick(&[0, u32::MAX])),
        6 => Value::IpAddress([255, 0, 255, 0]),
        7 => Value::ObjectIdentifier(Oid::from_slice(&[1, 3, u32::MAX, 0, small(dice)])),
        8 => {
            let n = dice.pick(&[1, 6, 8, 11, 255, 1_300]);
            Value::OctetString(
                (0..n)
                    .map(|_| dice.any().to_le_bytes()[3])
                    .collect::<Vec<u8>>()
                    .into(),
            )
        }
        _ => Value::OctetString(dice.pick(&TEXTS).to_vec().into()),
    }
}

/// Puts nonsense in place of one in `n` values, takes some away, and adds
/// rows that nothing else knows.
pub fn spoil(tree: &mut Tree, dice: &mut Dice, n: usize) {
    let all: Vec<Oid> = tree.keys().cloned().collect();
    for oid in all {
        if !dice.one_in(n) {
            continue;
        }
        match dice.below(4) {
            0 => {
                tree.remove(&oid);
            }
            1 if oid.arcs().last() != Some(&0) => {
                let mut arcs = oid.arcs().to_vec();
                if let Some(last) = arcs.last_mut() {
                    *last = dice.pick(&[0, 1, 9_999, u32::MAX]);
                }
                if dice.one_in(3) {
                    arcs.extend([0, u32::MAX, 7]);
                }
                tree.insert(Oid::from_slice(&arcs), Cell::Fixed(value(dice)));
            }
            _ => {
                tree.insert(oid, Cell::Fixed(value(dice)));
            }
        }
    }
}

/// Changes a few bytes of a file or a message, or cuts or doubles a part.
pub fn garble(bytes: &mut Vec<u8>, dice: &mut Dice) {
    for _ in 0..=dice.below(4) {
        if bytes.is_empty() {
            return;
        }
        let at = dice.below(bytes.len());
        let end = (at + 1 + dice.below(60)).min(bytes.len());
        match dice.below(5) {
            0 => bytes[at] = dice.any().to_le_bytes()[2],
            1 => bytes[at] ^= 1 << dice.below(8),
            2 => {
                bytes.drain(at..end);
            }
            3 => {
                let part = bytes[at..end].to_vec();
                for _ in 0..=dice.below(20) {
                    bytes.splice(at..at, part.iter().copied());
                }
            }
            _ => bytes.truncate(at),
        }
    }
}
