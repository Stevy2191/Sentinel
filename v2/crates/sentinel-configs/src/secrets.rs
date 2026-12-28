//! What nobody needs to see to know what changed: passwords, keys, SNMP
//! communities. A word too many hidden is a nuisance, one too few a leak, so
//! this goes by words that announce a secret, whatever the command.

use std::net::IpAddr;

use crate::Dialect;

/// Stands for a secret.
pub const HIDDEN: &str = "••••••";

/// A line with its secrets hidden.
pub(crate) struct Hidden {
    pub(crate) shown: String,
    /// The device writes the secret in another way each time, so that it
    /// looks changed when it is not.
    pub(crate) rewritten: bool,
}

pub(crate) fn hide(dialect: Dialect, lines: &[&str], sections: &[Option<String>]) -> Vec<Hidden> {
    let mut block = false;
    lines
        .iter()
        .zip(sections)
        .map(|(line, section)| {
            let section = section.as_deref().unwrap_or_default();
            if dialect == Dialect::Fortinet {
                fortinet(line, section, &mut block)
            } else {
                Hidden {
                    shown: by_words(line, section),
                    rewritten: false,
                }
            }
        })
        .collect()
}

/// A word and the bytes it is at. Quotes keep a text together.
#[derive(Clone, Copy)]
struct Word<'a> {
    text: &'a str,
    from: usize,
    to: usize,
}

fn words(line: &str) -> Vec<Word<'_>> {
    let mut out = Vec::new();
    let mut from = None;
    let mut quoted = false;
    let mut escaped = false;
    for (i, c) in line.char_indices() {
        if c.is_whitespace() && !quoted {
            if let Some(from) = from.take() {
                out.push(Word {
                    text: &line[from..i],
                    from,
                    to: i,
                });
            }
            continue;
        }
        from.get_or_insert(i);
        if c == '"' && !escaped {
            quoted = !quoted;
        }
        escaped = c == '\\' && !escaped;
    }
    if let Some(from) = from {
        out.push(Word {
            text: &line[from..],
            from,
            to: line.len(),
        });
    }
    out
}

/// Whether a word says that a secret follows.
fn announces(word: &str) -> bool {
    const WORDS: [&str; 26] = [
        "password",
        "passwd",
        "secret",
        "key",
        "key-string",
        "key-octet-string",
        "md5",
        "psk",
        "passphrase",
        "community",
        "community-group",
        "auth",
        "priv",
        "set-key",
        "server-key",
        "digest-key",
        "message-digest-key",
        "snmptrap",
        "pin",
        "credential",
        "token",
        "wpa-psk",
        "cipher",
        "authenticator",
        "shared-secret",
        "session-key",
    ];
    // `auth-sha512`, `priv-aes256`, `priv-des-key`.
    const STARTS: [&str; 4] = ["auth-md5", "auth-sha", "priv-des", "priv-aes"];
    const ENDS: [&str; 6] = ["-password", "-passwd", "-secret", "-key", "-psk", "-passphrase"];
    let word = word.to_ascii_lowercase();
    WORDS.contains(&word.as_str())
        || STARTS.iter().any(|s| word.starts_with(s))
        || ENDS.iter().any(|e| word.ends_with(e))
}

/// Words between the one that announces and the secret: how it is written.
fn how(word: &str) -> bool {
    const WORDS: [&str; 19] = [
        "encrypted",
        "unencrypted",
        "local",
        "remote",
        "ascii",
        "hex",
        "text",
        "level",
        "md5",
        "key-string",
        "auth",
        "acct",
        "inbound",
        "outbound",
        "esp",
        "ah",
        "size",
        "40bit",
        "128bit",
    ];
    // `sha`, `sha-256`, `hmac-sha2-256`, `cmac-aes-128`, `des56`. No more than
    // that: a password may begin like one of them.
    let method = |w: &str| {
        let w = w.trim_start_matches("hmac-").trim_start_matches("cmac-");
        ["sha", "aes", "3des", "des", "md5"]
            .iter()
            .filter_map(|m| w.strip_prefix(m))
            .any(|rest| rest.bytes().all(|b| b.is_ascii_digit() || b == b'-'))
    };
    let word = word.to_ascii_lowercase();
    WORDS.contains(&word.as_str())
        || method(&word)
        || word.len() <= 3 && word.bytes().all(|b| b.is_ascii_digit())
}

/// Lines in which such a word means something else.
fn harmless(line: &str) -> bool {
    const STARTS: [&str; 9] = [
        "key chain ",
        "tunnel key ",
        "crypto key ",
        "aaa ",
        "description ",
        "service password",
        "ip ssh ",
        "security passwords ",
        "password-policy",
    ];
    let line = line.trim_start();
    STARTS.iter().any(|s| line.starts_with(s))
}

/// A hash as Cisco and Unix write it.
fn is_hash(word: &str) -> bool {
    let mut parts = word.trim_matches('"').split('$');
    parts.next() == Some("")
        && parts
            .next()
            .is_some_and(|kind| !kind.is_empty() && kind.len() <= 3)
        && parts.next().is_some_and(|rest| !rest.is_empty())
}

/// Cisco and EdgeSwitch.
fn by_words(line: &str, section: &str) -> String {
    let all = words(line);
    let mut hide = vec![false; all.len()];
    let word = |i: usize| all.get(i).map_or("", |w: &Word<'_>| w.text);
    let count = all.len();
    for (i, w) in all.iter().enumerate() {
        if is_hash(w.text) {
            hide[i] = true;
        }
    }
    if !harmless(line) {
        let mut i = 0;
        while i < count {
            let lower = word(i).to_ascii_lowercase();
            // `key 1` in a key chain is its number, `key` alone nothing.
            let number = lower == "key" && section.starts_with("key chain ") && i + 2 == count;
            // `psk set-key ascii 0 ...`: the next word says it better.
            let before_another = lower == "psk" && announces(word(i + 1)) && i + 2 < count;
            if !announces(&lower) || number || before_another {
                i += 1;
                continue;
            }
            let mut at = i + 1;
            if lower == "community" {
                // Whatever follows is the name, unless the rights come first.
                at += usize::from(["ro", "rw", "su"].contains(&word(at)) && at + 1 < count);
            } else {
                while at + 1 < count && how(word(at)) {
                    at += 1;
                }
            }
            // EdgeSwitch: `radius server key auth 10.20.0.17 letmein`.
            let of_server = word(0) == "radius" && word(at).trim_matches('"').parse::<IpAddr>().is_ok();
            if of_server && at + 1 < count {
                at += 1;
            }
            // EdgeSwitch: `radius server key auth "10.20.0.17" encrypted ...`.
            if let Some(e) = (at..count).find(|e| word(*e) == "encrypted" && e + 1 < count) {
                at = e + 1;
            }
            if at < count {
                hide[at] = true;
                // A password may have spaces, and nothing follows it.
                let ends = ["password", "secret", "key-string"].contains(&lower.as_str())
                    || (lower == "key"
                        && ["key", "tacacs-server", "radius-server", "server-private"].contains(&word(0)));
                if ends && !all[at..].iter().any(|w| ["level", "encrypted"].contains(&w.text)) {
                    hide[at..].fill(true);
                }
            }
            i = at.max(i + 1);
        }
    }
    // `snmp-server host 10.20.0.15 version 2c example-trap`: no word says it.
    let first = word(0);
    if first == "snmp-server" && word(1) == "host" {
        const KNOWN: [&str; 13] = [
            "version", "1", "2", "2c", "3", "traps", "informs", "auth", "noauth", "priv", "vrf", "udp-port",
            "inform",
        ];
        if let Some(i) = (3..count).find(|i| !KNOWN.contains(&word(*i)) && word(i - 1) != "vrf") {
            hide[i] = true;
        }
    }
    // `standby 1 authentication letmein`.
    // `ip nhrp authentication letmein`, `ip ospf authentication encrypt ...`.
    if let Some(i) = (0..count).find(|i| word(*i) == "authentication")
        && i + 1 < count
    {
        let group = all[..i]
            .iter()
            .any(|w| ["standby", "vrrp", "glbp", "nhrp"].contains(&w.text));
        let written = ["text", "simple", "encrypt"].contains(&word(i + 1));
        if group {
            hide[count - 1] = true;
        }
        if written && i + 2 < count {
            hide[i + 2] = true;
        }
    }
    // A script types what a person would: ` action 1.0 cli command "..."`.
    let mut typed = None;
    if first == "action"
        && let Some(i) = (0..count).find(|i| word(*i) == "command")
        && i + 1 < count
    {
        const PLAIN: [&str; 8] = ["enable", "end", "exit", "write", "reload", "y", "n", ""];
        let text = word(i + 1).trim_matches('"');
        // A word alone may be the answer to "Password:".
        if text.contains(' ') {
            typed = Some((text, by_words(text, "")));
        } else if !PLAIN.contains(&text) {
            hide[i + 1] = true;
        }
    }
    if line.starts_with("event manager environment ") && count > 4 && telling(word(3)) {
        hide[4..].fill(true);
    }
    let shown = put(line, &all, &hide);
    in_links(&match typed {
        Some((text, better)) => shown.replacen(text, &better, 1),
        None => shown,
    })
}

/// Whether a name that somebody chose sounds like that of a secret.
fn telling(name: &str) -> bool {
    const PARTS: [&str; 13] = [
        "passw",
        "pwd",
        "_pw",
        "psk",
        "secret",
        "token",
        "passphrase",
        "community",
        "cred",
        "key",
        "cak",
        "signature",
        "auth",
    ];
    let name = name.to_ascii_lowercase();
    PARTS.iter().any(|p| name.contains(p))
}

/// The line with the words hidden that `hide` says; next to each other they
/// are one.
fn put(line: &str, all: &[Word<'_>], hide: &[bool]) -> String {
    let mut out = String::with_capacity(line.len());
    let mut end = 0;
    let mut before = false;
    for (w, hide) in all.iter().zip(hide) {
        if !(*hide && before) {
            out.push_str(&line[end..w.from]);
            out.push_str(if *hide { HIDDEN } else { w.text });
        }
        (end, before) = (w.to, *hide);
    }
    out.push_str(&line[end..]);
    out
}

/// `ftp://user:password@10.20.0.5` and `https://example.org/?token=...`.
fn in_links(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(i) = rest.find("://") {
        let (before, after) = rest.split_at(i + 3);
        out.push_str(before);
        let end = after
            .find(|c: char| c.is_whitespace() || c == '"')
            .unwrap_or(after.len());
        let mut link = &after[..end];
        rest = &after[end..];
        // The password may have a slash in it.
        if let Some(at) = link.rfind('@')
            && let Some(colon) = link[..at].find(':')
        {
            out.push_str(&link[..=colon]);
            out.push_str(HIDDEN);
            link = &link[at..];
        }
        let Some((path, asked)) = link.split_once('?') else {
            out.push_str(link);
            continue;
        };
        out.push_str(path);
        for (n, pair) in asked.split('&').enumerate() {
            out.push(if n == 0 { '?' } else { '&' });
            match pair.split_once('=') {
                Some((name, _)) if telling(name) => {
                    out.push_str(name);
                    out.push('=');
                    out.push_str(HIDDEN);
                }
                _ => out.push_str(pair),
            }
        }
    }
    out.push_str(rest);
    out
}

/// Whether the value of a Fortinet setting is a secret, by its name.
fn fortinet_secret(name: &str, value: &str, section: &str) -> bool {
    // `set passwd2`, `set auth-password-l1`.
    let name = name
        .strip_suffix("-l1")
        .or(name.strip_suffix("-l2"))
        .unwrap_or(name);
    let name = name.trim_end_matches(|c: char| c.is_ascii_digit());
    // In `config system snmp community`, also below `config global`; what is
    // sent to another service by an automation.
    let inside = |head: &str| section.contains(head);
    let by_place = match name {
        "name" => inside("config system snmp community"),
        "value" => inside("config http-headers"),
        "uri" => inside("config system automation-action"),
        "headers" | "http-headers" | "http-body" | "passcode" | "seed" => true,
        _ => false,
    };
    if by_place {
        return true;
    }
    // About a secret, not one: `set password-expire 0`.
    const ABOUT: [&str; 17] = [
        "-expire",
        "-policy",
        "-time",
        "-timeout",
        "-renewal",
        "-length",
        "-ttl",
        "-attribute",
        "-attr",
        "-required",
        "-type",
        "-encoding",
        "-mode",
        "-server",
        "-history",
        "-interval",
        "-status",
    ];
    if ["enable", "disable"].contains(&value) || ABOUT.iter().any(|a| name.ends_with(a)) {
        return false;
    }
    const PARTS: [&str; 7] = [
        "passw",
        "pwd",
        "psk",
        "secret",
        "token",
        "passphrase",
        "credential",
    ];
    // A public key ends like this as well: hiding it does no harm.
    const ENDS: [&str; 5] = ["key", "key-string", "community", "-cak", "md5"];
    name == "pin"
        || name.ends_with("-pin")
        || PARTS.iter().any(|p| name.contains(p))
        || ENDS.iter().any(|e| name.ends_with(e))
}

/// `set psksecret ENC ...`, and keys over many lines.
fn fortinet(line: &str, section: &str, block: &mut bool) -> Hidden {
    let same = |shown: String| Hidden {
        shown,
        rewritten: false,
    };
    if *block {
        if super::section::quotes(line) % 2 == 1 {
            *block = false;
        }
        return Hidden {
            shown: HIDDEN.to_owned(),
            rewritten: true,
        };
    }
    let all = words(line);
    let word = |i: usize| all.get(i).map_or("", |w: &Word<'_>| w.text);
    if !["set", "append"].contains(&word(0)) || all.len() < 3 {
        return same(line.to_owned());
    }
    let name = word(1).to_ascii_lowercase();
    let encrypted = word(2) == "ENC";
    if !encrypted && !fortinet_secret(&name, word(2), section) {
        // A script: what it types comes after the quote, line by line.
        if name == "script" {
            let from = all[2].from + usize::from(all[2].text.starts_with('"'));
            return same(format!(
                "{}{}",
                &line[..from],
                in_links(&by_words(&line[from..], ""))
            ));
        }
        return same(in_links(line));
    }
    let open = super::section::quotes(line) % 2 == 1;
    *block = open;
    let indent = &line[..all[2].from];
    let shown = if encrypted {
        format!("{indent}ENC {HIDDEN}")
    } else {
        format!("{indent}{HIDDEN}")
    };
    // An encrypted private key is wrapped anew each time, too.
    Hidden {
        shown,
        rewritten: encrypted || open,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Config;

    fn one(dialect: Dialect, line: &str) -> String {
        Config::read(dialect, line).shown()
    }

    #[test]
    fn cisco_secrets() {
        for (line, want) in [
            ("enable secret 5 $1$made$up", "enable secret 5 •"),
            ("enable password level 7 letmein", "enable password level 7 •"),
            (
                "username netadmin privilege 15 secret 9 $9$made$up",
                "username netadmin privilege 15 secret 9 •",
            ),
            ("username x password 0 two words", "username x password 0 •"),
            (" password 7 0822455D0A16", " password 7 •"),
            (
                "snmp-server community letmein RO 10",
                "snmp-server community • RO 10",
            ),
            (
                "snmp-server host 10.20.0.15 version 2c letmein",
                "snmp-server host 10.20.0.15 version 2c •",
            ),
            (
                "snmp-server host 10.20.0.15 letmein",
                "snmp-server host 10.20.0.15 •",
            ),
            (
                "snmp-server host 10.20.0.15 vrf Mgmt-vrf version 2c letmein cpu",
                "snmp-server host 10.20.0.15 vrf Mgmt-vrf version 2c • cpu",
            ),
            (
                "snmp-server user a g v3 auth sha letmein1 priv aes 128 letmein2",
                "snmp-server user a g v3 auth sha • priv aes 128 •",
            ),
            (
                "tacacs-server host 10.20.0.16 key 7 0011",
                "tacacs-server host 10.20.0.16 key 7 •",
            ),
            ("tacacs-server key letmein", "tacacs-server key •"),
            (" key 123456", " key •"),
            (" key 7 1111", " key 7 •"),
            (" server-key 7 1111", " server-key 7 •"),
            (
                "crypto isakmp key letmein address 10.20.0.1",
                "crypto isakmp key • address 10.20.0.1",
            ),
            (
                "crypto isakmp key 6 letmein address 10.20.0.1",
                "crypto isakmp key 6 • address 10.20.0.1",
            ),
            (" pre-shared-key local letmein", " pre-shared-key local •"),
            (
                " ip ospf message-digest-key 1 md5 7 0011",
                " ip ospf message-digest-key 1 md5 7 •",
            ),
            (
                " ip ospf authentication-key 7 0011",
                " ip ospf authentication-key 7 •",
            ),
            (
                " neighbor 10.20.0.1 password 7 0011",
                " neighbor 10.20.0.1 password 7 •",
            ),
            (
                "ntp authentication-key 1 md5 0011 7",
                "ntp authentication-key 1 md5 • 7",
            ),
            (" standby 1 authentication letmein", " standby 1 authentication •"),
            (
                " standby 1 authentication md5 key-string 7 0011",
                " standby 1 authentication md5 key-string 7 •",
            ),
            (
                " security wpa psk set-key ascii 0 letmein",
                " security wpa psk set-key ascii 0 •",
            ),
            (" ppp chap password 0 letmein", " ppp chap password 0 •"),
            (
                " path ftp://backup:letmein@10.20.0.5/$h",
                " path ftp://backup:•@10.20.0.5/$h",
            ),
            ("vtp password letmein", "vtp password •"),
        ] {
            let got = one(Dialect::Cisco, line);
            assert!(
                !got.contains("letmein") && !got.contains("0011") && !got.contains("$up"),
                "{line}: {got}"
            );
            assert_eq!(got.replace(HIDDEN, "•"), want, "{line}");
        }
        for line in [
            "service password-encryption",
            "aaa authentication login default group tacacs+ local",
            "aaa group server tacacs+ HQ",
            "key chain OSPF",
            "ip ssh version 2",
            " description key account password room",
            "crypto pki trustpoint TP-self-signed-1",
            " rsakeypair TP-self-signed-1",
            " tunnel key 5",
            "snmp-server location HQ",
            " spanning-tree portfast",
            " transport input ssh",
            "logging host 10.20.0.15",
        ] {
            assert_eq!(one(Dialect::Cisco, line), line);
        }
        let chain = Config::read(Dialect::Cisco, "key chain OSPF\n key 1\n  key-string 7 0011");
        assert_eq!(
            chain.shown(),
            format!("key chain OSPF\n key 1\n  key-string 7 {HIDDEN}")
        );
    }

    /// Found by the phase 4 security review: ways to write a secret that were
    /// shown before.
    #[test]
    fn less_common_ways() {
        let cisco = [
            "snmp-server user u g v3 auth sha-2 256 letmein priv aes 256 letmein",
            "snmp-server user u g v3 encrypted auth md5 letmein priv des56 letmein",
            "snmp-server community shadow RO",
            "ntp authentication-key 1 hmac-sha2-256 letmein",
            "ntp authentication-key 1 cmac-aes-128 letmein 7",
            "radius-server key shadow letmein",
            " set session-key inbound esp 256 cipher letmein authenticator letmein",
            " ip nhrp authentication letmein",
            " authentication text letmein",
            " encryption key 1 size 128bit 0 letmein transmit-key",
            "  key-octet-string letmein",
            " path scp://backup:letmein/letmein@10.20.0.5/x",
            " http get https://example.org/x?id=5&token=letmein",
            " action 1.0 cli command \"username x secret letmein\"",
            " action 2.0 cli command \"letmein\"",
            "event manager environment _backup_pw letmein",
        ];
        let edgeswitch = [
            "snmp-server community ro letmein",
            "snmp-server community-group letmein group",
            "snmp-server host 10.20.0.15 traps version 2 letmein",
            "snmp-server user u g auth-sha512 letmein priv-aes256 letmein",
            "radius server key auth 10.20.0.17 letmein",
            "ip ospf authentication encrypt letmein 1",
            "ip vrrp 1 authentication simple letmein",
        ];
        let fortinet = [
            "set passwd2 letmein",
            "set psksecret-remote letmein",
            "set authkey letmein",
            "set auth-password-l1 letmein",
            "set auth-token letmein",
            "set sim1-pin 1234 letmein",
            "set http-body \"letmein\"",
            "set url \"https://example.org/?key=letmein\"",
            "append password letmein",
            "set script \"set password letmein\"",
        ];
        for (dialect, lines) in [
            (Dialect::Cisco, &cisco[..]),
            (Dialect::EdgeSwitch, &edgeswitch[..]),
            (Dialect::Fortinet, &fortinet[..]),
        ] {
            for line in lines {
                let got = one(dialect, line);
                assert!(
                    !got.contains("letmein") && !got.contains("shadow"),
                    "{line}: {got}"
                );
            }
        }
        for (dialect, line) in [
            (Dialect::Cisco, " ip ospf authentication message-digest"),
            (Dialect::Cisco, " action 1.0 cli command \"enable\""),
            (Dialect::Cisco, " action 2.0 cli command \"show ip route\""),
            (Dialect::Cisco, " http get https://example.org:8443/x?id=5"),
            (Dialect::Fortinet, "    set passwd-policy \"users\""),
            (Dialect::Fortinet, "    set login-passwd enable"),
            (Dialect::Fortinet, "    set auth-type tunnel"),
        ] {
            assert_eq!(one(dialect, line), line);
        }
        // With virtual domains it is one level deeper.
        let deep =
            "config global\nconfig system snmp community\nedit 1\nset name \"letmein\"\nnext\nend\nend";
        assert!(!Config::read(Dialect::Fortinet, deep).shown().contains("letmein"));
        let sent = "config system automation-action\nedit \"x\"\nconfig http-headers\nedit 1\nset value \"Bearer letmein\"";
        assert!(!Config::read(Dialect::Fortinet, sent).shown().contains("letmein"));
    }

    /// The name of a section goes into alerts.
    #[test]
    fn sections_hold_no_secret() {
        let text = |vlan| format!("username x secret letmein\n autocommand show vlan {vlan}");
        let read = |vlan| Config::read(Dialect::Cisco, &text(vlan));
        let d = crate::diff(&read(1), &read(2));
        assert_eq!(d.sections(), [Some(format!("username x secret {HIDDEN}"))]);
    }

    #[test]
    fn edgeswitch_secrets() {
        for (line, want) in [
            (
                "username \"netadmin\" password 0011aa level 15 encrypted",
                "username \"netadmin\" password • level 15 encrypted",
            ),
            ("enable password 0011aa encrypted", "enable password • encrypted"),
            (
                "snmp-server community \"let me in\" ro",
                "snmp-server community • ro",
            ),
            (
                "snmptrap \"letmein\" ipaddr 10.20.0.15",
                "snmptrap • ipaddr 10.20.0.15",
            ),
            (
                "radius server key auth \"10.20.0.17\" encrypted 0011aa",
                "radius server key auth \"10.20.0.17\" encrypted •",
            ),
            (
                "tacacs-server key encrypted 0011aa",
                "tacacs-server key encrypted •",
            ),
        ] {
            assert_eq!(one(Dialect::EdgeSwitch, line).replace(HIDDEN, "•"), want);
        }
    }

    #[test]
    fn fortinet_secrets() {
        for (line, want) in [
            ("        set password ENC 0011aa==", "        set password ENC •"),
            ("        set psksecret letmein", "        set psksecret •"),
            ("    set secret ENC 0011aa", "    set secret ENC •"),
            ("    set passphrase \"let me in\"", "    set passphrase •"),
            ("    set auth-pwd ENC 0011", "    set auth-pwd ENC •"),
        ] {
            assert_eq!(one(Dialect::Fortinet, line).replace(HIDDEN, "•"), want);
        }
        for line in [
            "    set keylife 86400",
            "    set name \"Office\"",
            "    set password-expire 0",
        ] {
            assert_eq!(one(Dialect::Fortinet, line), line);
        }
    }

    /// The made-up configurations have nothing left that is a secret in them.
    #[test]
    fn whole_configurations() {
        use sentinel_simdevice::ssh::configs::{CISCO_IOS, EDGESWITCH, FORTIGATE, FORTISWITCH};
        for (dialect, text) in [
            (Dialect::Cisco, CISCO_IOS),
            (Dialect::Fortinet, FORTIGATE),
            (Dialect::EdgeSwitch, EDGESWITCH),
            (Dialect::Fortinet, FORTISWITCH),
        ] {
            let shown = Config::read(dialect, text).shown();
            assert!(shown.contains(HIDDEN));
            for secret in [
                "madeUpForTests0",
                "madeUpForTests1",
                "madeUpForTests2",
                "example-ro",
                "example-trap",
                "$made$",
                "0000000000\n",
                "2222222222",
            ] {
                assert!(!shown.contains(secret), "{secret}");
            }
        }
        let shown = Config::read(Dialect::Fortinet, FORTIGATE).shown();
        assert!(
            shown.contains("BEGIN CERTIFICATE") && !shown.contains("PRIVATE KEY"),
            "{shown}"
        );
        assert!(shown.contains("config log syslogd setting"));
    }
}
