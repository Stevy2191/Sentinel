//! `.snmprec` files: one `OID|TAG|VALUE` a line, as the Python simulator of
//! v1 has them, so its recordings still work.
//!
//! Tags are the BER tags in decimal (`2` INTEGER, `4` OCTET STRING, `6` OID,
//! `64` IpAddress, `65` Counter32, `66` Gauge32, `67` TimeTicks, `70`
//! Counter64), with `x` after them for a value in hex and `:numeric` for a
//! counter that grows (`rate=1000,initial=5`). Lines that start with `#` are
//! comments, or a quirk of the device: see [`crate::device::Quirks`].

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::time::Duration;

use anyhow::{Context, bail};
use async_snmp::{ErrorStatus, Oid, Value};
use bytes::Bytes;

use crate::device::{Cell, Quirks, Tree};

/// What a file holds.
#[derive(Debug, Clone, Default)]
pub struct Recording {
    /// The values.
    pub tree: Tree,
    /// How the device misbehaves.
    pub quirks: Quirks,
}

/// Reads a file's text.
pub fn parse(text: &str) -> anyhow::Result<Recording> {
    let mut rec = Recording::default();
    for (n, line) in text.lines().enumerate() {
        let line = line.trim_end_matches('\r');
        if line.trim().is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix('#') {
            quirk(rest.trim(), &mut rec.quirks).with_context(|| format!("line {}", n + 1))?;
            continue;
        }
        let (oid, cell) = row(line).with_context(|| format!("line {}", n + 1))?;
        rec.tree.insert(oid, cell);
    }
    Ok(rec)
}

/// A quirk line, without the `#`. Anything that is not one is a comment.
fn quirk(line: &str, q: &mut Quirks) -> anyhow::Result<()> {
    let mut words = line.split_whitespace();
    let (Some(kind), Some(arg)) = (words.next(), words.next()) else {
        return Ok(());
    };
    match kind {
        "refuse" => {
            let status = match words.next() {
                Some("badValue") => ErrorStatus::BadValue,
                Some("noSuchName") => ErrorStatus::NoSuchName,
                Some("genErr") => ErrorStatus::GenErr,
                other => bail!("unknown error {other:?}"),
            };
            q.refuse.push((Oid::parse(arg)?, status));
        }
        "delay-ms" => q.delay = Duration::from_millis(arg.parse()?),
        "only-v1" => q.only_v1 = arg == "yes",
        "max-values" => q.max_values = Some(arg.parse()?),
        _ => {}
    }
    Ok(())
}

fn row(line: &str) -> anyhow::Result<(Oid, Cell)> {
    let mut parts = line.splitn(3, '|');
    let (Some(oid), Some(tag), Some(text)) = (parts.next(), parts.next(), parts.next()) else {
        bail!("not OID|TAG|VALUE");
    };
    let oid = Oid::parse(oid.trim_start_matches('.'))?;
    if let Some(tag) = tag.strip_suffix(":numeric") {
        return Ok((oid, growing(tag, text)?));
    }
    let (tag, bytes) = match tag.strip_suffix('x') {
        Some(tag) => (tag, unhex(text)?),
        None => (tag, text.as_bytes().to_vec()),
    };
    let value = match tag {
        "2" => Value::Integer(text.parse()?),
        "4" => Value::OctetString(bytes.into()),
        "5" => Value::Null,
        "6" => Value::ObjectIdentifier(Oid::parse(text.trim_start_matches('.'))?),
        "64" => {
            let ip = match <[u8; 4]>::try_from(bytes.as_slice()) {
                Ok(raw) if line.contains("|64x|") => raw,
                _ => text.parse::<std::net::Ipv4Addr>()?.octets(),
            };
            Value::IpAddress(ip)
        }
        "65" => Value::Counter32(text.parse()?),
        "66" => Value::Gauge32(text.parse()?),
        "67" => Value::TimeTicks(text.parse()?),
        "68" => Value::Opaque(bytes.into()),
        "70" => Value::Counter64(text.parse()?),
        other => bail!("unknown tag {other}"),
    };
    Ok((oid, Cell::Fixed(value)))
}

fn growing(tag: &str, text: &str) -> anyhow::Result<Cell> {
    let args: BTreeMap<&str, &str> = text.split(',').filter_map(|p| p.split_once('=')).collect();
    let number = |key: &str| -> anyhow::Result<f64> { Ok(args.get(key).map_or(Ok(0.0), |v| v.parse())?) };
    let (start, rate) = (number("initial")?, number("rate")?);
    Ok(match tag {
        "65" => Cell::Counter32 { start, rate },
        "70" => Cell::Counter64 { start, rate },
        other => bail!("tag {other} cannot grow"),
    })
}

fn unhex(text: &str) -> anyhow::Result<Vec<u8>> {
    if !text.len().is_multiple_of(2) || !text.is_ascii() {
        bail!("not hex");
    }
    (0..text.len())
        .step_by(2)
        .map(|i| Ok(u8::from_str_radix(&text[i..i + 2], 16)?))
        .collect()
}

/// One value as a line, without the line end.
pub fn line(oid: &Oid, value: &Value) -> Option<String> {
    let (tag, text) = match value {
        Value::Integer(n) => ("2", n.to_string()),
        Value::OctetString(b) => return Some(string(oid, "4", b)),
        Value::Opaque(b) => return Some(string(oid, "68", b)),
        Value::Null => ("5", String::new()),
        Value::ObjectIdentifier(o) => ("6", o.to_string()),
        Value::IpAddress(ip) => ("64", std::net::Ipv4Addr::from(*ip).to_string()),
        Value::Counter32(n) => ("65", n.to_string()),
        Value::Gauge32(n) | Value::UInteger32(n) => ("66", n.to_string()),
        Value::TimeTicks(n) => ("67", n.to_string()),
        Value::Counter64(n) => ("70", n.to_string()),
        _ => return None,
    };
    Some(format!("{oid}|{tag}|{text}"))
}

/// Text as text where that is safe on a line, everything else in hex.
fn string(oid: &Oid, tag: &str, b: &Bytes) -> String {
    match std::str::from_utf8(b) {
        Ok(s) if s.chars().all(|c| !c.is_control()) => format!("{oid}|{tag}|{s}"),
        _ => {
            let mut out = format!("{oid}|{tag}x|");
            for x in b {
                let _ = write!(out, "{x:02x}");
            }
            out
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_survive_a_round_trip() {
        for l in [
            "1.3.6.1.2.1.1.5.0|4|core-sw-01",
            "1.3.6.1.2.1.2.2.1.6.1|4x|0200000000ff",
            "1.3.6.1.2.1.1.2.0|6|1.3.6.1.4.1.9.1.1208",
            "1.3.6.1.2.1.4.20.1.1.1|64|10.20.0.1",
            "1.3.6.1.2.1.2.2.1.10.1|65|4294967295",
            "1.3.6.1.2.1.31.1.1.1.6.1|70|18446744073709551615",
            "1.3.6.1.2.1.1.7.0|2|-5",
        ] {
            let rec = parse(l).expect(l);
            let (oid, cell) = rec.tree.iter().next().expect("one value");
            let Cell::Fixed(v) = cell else { panic!("{l}") };
            assert_eq!(line(oid, v).as_deref(), Some(l));
        }
    }

    #[test]
    fn quirks_counters_and_mistakes() {
        let rec = parse(
            "# recorded by hand\n# refuse 1.3.6.1.2.1.1.3 badValue\n# only-v1 yes\n\
             1.3.6.1.2.1.2.2.1.10.1|65:numeric|rate=12500,initial=7,wrap=1,max=4294967295\n",
        )
        .expect("parses");
        assert_eq!(rec.quirks.refuse.len(), 1);
        assert!(rec.quirks.only_v1);
        assert!(matches!(
            rec.tree.values().next(),
            Some(Cell::Counter32 { rate, .. }) if *rate == 12_500.0
        ));
        for bad in [
            "1.3.6|2",
            "1.3.6|99|1",
            "x|2|1",
            "1.3.6|4x|abc",
            "1.3.6|2|many",
            "# refuse 1.3 no",
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }
}
