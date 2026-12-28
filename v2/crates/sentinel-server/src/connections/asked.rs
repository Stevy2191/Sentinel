//! What someone who looks for a device typed: a name, an address, a MAC
//! address in any way of writing it or a part of it, a maker or a serial
//! number. No database here. Developer notes: `v2/docs/dev/find-a-device.md`.

use std::net::IpAddr;

use sentinel_store::find::Asks;

/// Reads one question. `whole`: a line of a list, where only the whole name
/// counts (with or without its domain) and not a part of it.
pub fn read(n: i32, text: &str, whole: bool, asks: &mut Asks) {
    let text = text.trim().to_lowercase();
    let mut ask = |kind: &str, pattern: String, rank: i32| {
        asks.n.push(n);
        asks.kind.push(kind.to_owned());
        asks.pattern.push(pattern);
        asks.rank.push(rank);
    };
    if text.is_empty() {
        return;
    }
    if let Ok(ip) = text.parse::<IpAddr>() {
        ask("address", ip.to_string(), 0);
        return;
    }
    if !whole && is_start_of_address(&text) {
        ask("address", format!("{text}%"), 1);
        return;
    }
    let digits: String = text
        .chars()
        .filter(|c| !matches!(c, ':' | '.' | '-' | ' '))
        .collect();
    let is_mac = (4..=12).contains(&digits.len()) && digits.chars().all(|c| c.is_ascii_hexdigit());
    if is_mac && digits.len() == 12 {
        ask("mac", digits, 0);
        return;
    }
    if is_mac {
        ask("mac", format!("%{digits}"), 1);
        if !whole {
            ask("mac", format!("{digits}%"), 2);
        }
    }
    let name = escaped(&text);
    ask("name", name.clone(), 0);
    ask("name", format!("{name}.%"), 0);
    if !whole && text.chars().count() > 1 {
        ask("name", format!("%{name}%"), 3);
        // Of IPv6, as far as it was typed.
        if text.contains(':') {
            ask("address", format!("{name}%"), 3);
        }
    }
}

/// `10.20.` or `10.20.3`: two or three numbers of an address.
fn is_start_of_address(text: &str) -> bool {
    let parts: Vec<&str> = text.split('.').collect();
    let (last, first) = parts.split_last().unwrap_or((&"", &[]));
    let number = |p: &&str| p.len() <= 3 && p.parse::<u8>().is_ok();
    (1..=3).contains(&first.len()) && first.iter().all(&number) && (last.is_empty() || number(last))
}

/// Without a meaning for `LIKE`.
pub fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if matches!(c, '\\' | '%' | '_') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// What a line of a list says to look for: what comes before the first tab,
/// comma or semicolon, without quotation marks.
pub fn of_line(line: &str) -> &str {
    line.trim()
        .split(['\t', ',', ';'])
        .next()
        .unwrap_or_default()
        .trim()
        .trim_matches('"')
        .trim()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(text: &str, whole: bool) -> Vec<String> {
        let mut a = Asks::default();
        read(0, text, whole, &mut a);
        a.kind
            .iter()
            .zip(&a.pattern)
            .map(|(k, p)| format!("{k} {p}"))
            .collect()
    }

    #[test]
    fn a_mac_address_in_any_way_of_writing_it() {
        for text in [
            "3c:22:fb:9a:10:4e",
            "3C-22-FB-9A-10-4E",
            "3c22.fb9a.104e",
            " 3c22fb9a104e ",
            "3c22fb-9a104e",
        ] {
            assert_eq!(asked(text, false), ["mac 3c22fb9a104e"], "{text}");
        }
        assert_eq!(
            asked("10:4E", false),
            [
                "mac %104e",
                "mac 104e%",
                "name 10:4e",
                "name 10:4e.%",
                "name %10:4e%",
                "address 10:4e%"
            ]
        );
        assert_eq!(asked("104e", true), ["mac %104e", "name 104e", "name 104e.%"]);
    }

    #[test]
    fn an_address_or_its_start() {
        assert_eq!(asked("10.20.30.4", false), ["address 10.20.30.4"]);
        assert_eq!(asked("10.20.30.4", true), ["address 10.20.30.4"]);
        assert_eq!(asked("10.20.30.", false), ["address 10.20.30.%"]);
        assert_eq!(asked("10.20", false), ["address 10.20%"]);
        assert_eq!(asked("2001:DB8::0:7", false), ["address 2001:db8::7"]);
        assert!(asked("10.20.300", false)[0].starts_with("mac"));
    }

    #[test]
    fn a_name() {
        assert_eq!(
            asked("PC_7%", false),
            ["name pc\\_7\\%", "name pc\\_7\\%.%", "name %pc\\_7\\%%"]
        );
        assert_eq!(asked("pc-7", true), ["name pc-7", "name pc-7.%"]);
        assert_eq!(asked("  ", false), Vec::<String>::new());
        assert_eq!(asked("x", false), ["name x", "name x.%"]);
    }

    #[test]
    fn a_line_of_a_list() {
        assert_eq!(of_line(" \"pc-7\", room 3"), "pc-7");
        assert_eq!(of_line("3c22fb9a104e\tJane"), "3c22fb9a104e");
        assert_eq!(of_line("  "), "");
    }
}
