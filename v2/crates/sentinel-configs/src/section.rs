//! Which part of a configuration a line is in: `interface Vlan99`, or
//! `config system interface > edit "lan"`.

use crate::Dialect;

/// For each line, its section; `None` is the top level.
pub(crate) fn of(dialect: Dialect, lines: &[&str]) -> Vec<Option<String>> {
    match dialect {
        Dialect::Cisco => cisco(lines),
        Dialect::Fortinet => fortinet(lines),
        Dialect::EdgeSwitch => edgeswitch(lines),
    }
}

/// A line that begins at the edge heads the indented ones below it.
fn cisco(lines: &[&str]) -> Vec<Option<String>> {
    let indented = |l: &&str| l.starts_with(' ');
    let mut head = None;
    lines
        .iter()
        .enumerate()
        .map(|(i, l)| {
            if !indented(l) {
                let heads = lines.get(i + 1).is_some_and(indented) && !l.is_empty() && *l != "!";
                // `vlan 20` alone is a section too: its name is optional.
                head = (heads || l.starts_with("interface ")).then(|| (*l).to_owned());
            }
            head.clone()
        })
        .collect()
}

fn fortinet(lines: &[&str]) -> Vec<Option<String>> {
    let mut open: Vec<String> = Vec::new();
    let mut quoted = false;
    lines
        .iter()
        .map(|l| {
            let word = l.trim();
            let here = |open: &[String]| (!open.is_empty()).then(|| open.join(" > "));
            // A certificate or a text over many lines is not a command.
            let inside = quoted;
            if quotes(l) % 2 == 1 {
                quoted = !quoted;
            }
            if inside {
                return here(&open);
            }
            if word.starts_with("config ") || word.starts_with("edit ") {
                open.push(word.to_owned());
                return here(&open);
            }
            let now = here(&open);
            if word == "next" || word == "end" {
                open.pop();
            }
            now
        })
        .collect()
}

/// Quotes that open or close a text.
pub(crate) fn quotes(line: &str) -> usize {
    let mut escaped = false;
    line.chars()
        .filter(|c| {
            let counts = *c == '"' && !escaped;
            escaped = *c == '\\' && !escaped;
            counts
        })
        .count()
}

fn edgeswitch(lines: &[&str]) -> Vec<Option<String>> {
    const HEADS: [&str; 5] = ["interface ", "vlan database", "line ", "router ", "class-map "];
    let mut open: Option<String> = None;
    lines
        .iter()
        .map(|l| {
            let word = l.trim();
            if HEADS.iter().any(|h| word.starts_with(h)) {
                open = Some(word.to_owned());
            }
            let now = open.clone();
            if word == "exit" {
                open = None;
            }
            now
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(dialect: Dialect, text: &str, line: &str) -> Option<String> {
        let lines: Vec<&str> = text.lines().collect();
        let i = lines.iter().position(|l| l.trim() == line).expect("there");
        of(dialect, &lines)[i].clone()
    }

    #[test]
    fn lines_know_where_they_are() {
        use sentinel_simdevice::ssh::configs::{CISCO_IOS, EDGESWITCH, FORTIGATE};
        let c = |l| at(Dialect::Cisco, CISCO_IOS, l);
        assert_eq!(
            c("description Lobby camera").as_deref(),
            Some("interface GigabitEthernet1/0/3")
        );
        assert_eq!(c("shutdown").as_deref(), Some("interface Vlan1"));
        assert_eq!(c("hostname acc-sw-01"), None);
        assert_eq!(c("ntp server 10.20.0.10"), None);
        let f = |l| at(Dialect::Fortinet, FORTIGATE, l);
        assert_eq!(
            f("set mode dhcp").as_deref(),
            Some("config system interface > edit \"wan\"")
        );
        assert_eq!(f("set admintimeout 10").as_deref(), Some("config system global"));
        assert_eq!(f("#global_vdom=1"), None);
        assert_eq!(
            f("set status enable").as_deref(),
            Some("config log syslogd setting")
        );
        let e = |l| at(Dialect::EdgeSwitch, EDGESWITCH, l);
        assert_eq!(e("description 'Desk 3'").as_deref(), Some("interface 0/3"));
        assert_eq!(e("network protocol none"), None);
        assert_eq!(e("vlan 20,30,99").as_deref(), Some("vlan database"));
    }
}
