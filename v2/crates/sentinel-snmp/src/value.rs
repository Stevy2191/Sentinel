//! What a device can answer with.

use std::borrow::Cow;
use std::net::Ipv4Addr;

use async_snmp::{Oid, Value as Wire};

/// One value. A device's "there is no such thing" is never one: such a
/// value is left out of the answer.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    /// A signed number; also states such as `up(1)`.
    Int(i64),
    /// Text or raw bytes; devices do not say which.
    Bytes(Vec<u8>),
    /// The name of something else.
    Oid(Oid),
    /// An IPv4 address.
    Ip(Ipv4Addr),
    /// A counter that starts again after 4,294,967,295.
    Counter32(u32),
    /// A counter that does not start again in practice.
    Counter64(u64),
    /// An amount that goes up and down.
    Gauge(u64),
    /// Hundredths of a second.
    Ticks(u32),
    /// A number with a fraction (Net-SNMP's opaque float).
    Float(f64),
}

impl Value {
    pub(crate) fn from_wire(v: Wire) -> Option<Self> {
        Some(match v {
            Wire::Integer(n) => Self::Int(n.into()),
            Wire::OctetString(b) | Wire::Nsap(b) => Self::Bytes(b.to_vec()),
            Wire::ObjectIdentifier(o) => Self::Oid(o),
            Wire::IpAddress(ip) => Self::Ip(ip.into()),
            Wire::Counter32(n) => Self::Counter32(n),
            Wire::Counter64(n) => Self::Counter64(n),
            Wire::Gauge32(n) | Wire::UInteger32(n) => Self::Gauge(n.into()),
            Wire::TimeTicks(n) => Self::Ticks(n),
            Wire::Opaque(_) => {
                if let Some(f) = v.as_opaque_float() {
                    Self::Float(f.into())
                } else if let Some(f) = v.as_opaque_double() {
                    Self::Float(f)
                } else if let Some(n) = v.as_opaque_counter64() {
                    Self::Counter64(n)
                } else if let Some(n) = v.as_opaque_i64() {
                    Self::Int(n)
                } else if let Some(n) = v.as_opaque_u64() {
                    Self::Gauge(n)
                } else if let Wire::Opaque(b) = v {
                    Self::Bytes(b.to_vec())
                } else {
                    return None;
                }
            }
            _ => return None,
        })
    }

    /// As a number, whatever kind of number it is. Not from text: some
    /// devices send numbers that way, and a profile says so when one does.
    pub fn number(&self) -> Option<f64> {
        match self {
            // Beyond 2^53 the last digits go; rates are worked out from
            // `counter`.
            #[allow(clippy::cast_precision_loss)]
            Self::Int(n) => Some(*n as f64),
            #[allow(clippy::cast_precision_loss)]
            Self::Counter64(n) | Self::Gauge(n) => Some(*n as f64),
            Self::Counter32(n) | Self::Ticks(n) => Some((*n).into()),
            Self::Float(f) => f.is_finite().then_some(*f),
            Self::Bytes(_) | Self::Oid(_) | Self::Ip(_) => None,
        }
    }

    /// A whole number of any kind, such as a state or an index.
    pub fn int(&self) -> Option<i64> {
        match self {
            Self::Int(n) => Some(*n),
            Self::Counter64(n) | Self::Gauge(n) => i64::try_from(*n).ok(),
            Self::Counter32(n) | Self::Ticks(n) => Some((*n).into()),
            _ => None,
        }
    }

    /// A counter, to work out a rate from two of them.
    pub fn counter(&self) -> Option<u64> {
        match self {
            Self::Counter32(n) => Some((*n).into()),
            Self::Counter64(n) | Self::Gauge(n) => Some(*n),
            Self::Int(n) => u64::try_from(*n).ok(),
            _ => None,
        }
    }

    /// Raw bytes, such as a MAC address.
    pub fn bytes(&self) -> Option<&[u8]> {
        match self {
            Self::Bytes(b) => Some(b),
            _ => None,
        }
    }

    /// Text that is safe to store and show: control characters become
    /// spaces, zeros at the end and spaces around it go, and so do characters
    /// that cannot be seen or turn the direction of the text around, which
    /// make one name look like another. Devices from before
    /// UTF-8 mostly mean Latin-1.
    pub fn text(&self) -> Option<String> {
        let Self::Bytes(b) = self else { return None };
        let b = b.strip_suffix(b"\0").unwrap_or(b);
        let raw: Cow<'_, str> = match std::str::from_utf8(b) {
            Ok(s) => s.into(),
            Err(_) => b.iter().map(|c| char::from(*c)).collect::<String>().into(),
        };
        let clean: String = raw
            .trim_end_matches('\0')
            .chars()
            .filter(|c| !unseen(*c))
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect();
        Some(clean.trim().to_owned())
    }
}

/// Zero width, marks and turns of the direction: with them, a name can look
/// like another one. For text from anywhere, not only from SNMP.
pub fn unseen(c: char) -> bool {
    matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_safe_to_show() {
        let t = |b: &[u8]| Value::Bytes(b.to_vec()).text();
        assert_eq!(t(b"core-sw-01\0").as_deref(), Some("core-sw-01"));
        assert_eq!(t(b" a\r\nb\x1b[0m ").as_deref(), Some("a  b [0m"));
        assert_eq!(t(b"Geb\xe4ude").as_deref(), Some("Geb\u{e4}ude"));
        assert_eq!(t("Gebäude".as_bytes()).as_deref(), Some("Gebäude"));
        assert_eq!(
            t("core\u{200b}-\u{202e}10-ws".as_bytes()).as_deref(),
            Some("core-10-ws")
        );
        assert_eq!(Value::Int(1).text(), None);
    }

    #[test]
    fn floats_in_opaque_values_are_numbers() {
        let wire = Wire::Opaque(vec![0x9f, 0x78, 0x04, 0x41, 0xbc, 0x00, 0x00].into());
        assert_eq!(Value::from_wire(wire).and_then(|v| v.number()), Some(23.5));
        assert_eq!(Value::from_wire(Wire::NoSuchInstance), None);
        assert_eq!(Value::Float(f64::NAN).number(), None);
    }
}
