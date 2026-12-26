//! What nobody needs to see to know what changed: passwords, keys, SNMP
//! communities. A word too many hidden is a nuisance, one too few a leak, so
//! this goes by words that announce a secret, whatever the command.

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
    const WORDS: [&str; 24] = [
        "password",
        "passwd",
        "secret",
        "key",
        "key-string",
        "md5",
        "psk",
        "passphrase",
        "community",
        "auth",
        "priv",
        "set-key",
        "server-key",
        "digest-key",
        "message-digest-key",
        "auth-md5",
        "auth-sha",
        "priv-des",
        "priv-aes128",
        "snmptrap",
        "pin",
        "credential",
        "token",
        "wpa-psk",
    ];
    const ENDS: [&str; 6] = ["-password", "-passwd", "-secret", "-key", "-psk", "-passphrase"];
    let word = word.to_ascii_lowercase();
    WORDS.contains(&word.as_str()) || ENDS.iter().any(|e| word.ends_with(e))
}

/// Words between the one that announces and the secret: how it is written.
fn how(word: &str) -> bool {
    const WORDS: [&str; 22] = [
        "encrypted",
        "unencrypted",
        "local",
        "remote",
        "ascii",
        "hex",
        "text",
        "level",
        "md5",
        "sha",
        "sha1",
        "sha256",
        "sha512",
        "sha-256",
        "hmac-md5",
        "hmac-sha-256",
        "des",
        "3des",
        "aes",
        "key-string",
        "auth",
        "acct",
    ];
    let word = word.to_ascii_lowercase();
    WORDS.contains(&word.as_str()) || word.len() <= 3 && word.bytes().all(|b| b.is_ascii_digit())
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
            while at + 1 < count && how(word(at)) {
                at += 1;
            }
            // EdgeSwitch: `radius server key auth "10.20.0.17" encrypted ...`.
            if let Some(e) = (at..count).find(|e| word(*e) == "encrypted" && e + 1 < count) {
                at = e + 1;
            }
            if at < count {
                hide[at] = true;
                // A password may have spaces, and nothing follows it.
                let ends = ["password", "secret", "key-string"].contains(&lower.as_str());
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
        const KNOWN: [&str; 12] = [
            "version", "1", "2c", "3", "traps", "informs", "auth", "noauth", "priv", "vrf", "udp-port",
            "inform",
        ];
        if let Some(i) = (3..count).find(|i| !KNOWN.contains(&word(*i)) && word(i - 1) != "vrf") {
            hide[i] = true;
        }
    }
    // `standby 1 authentication letmein`.
    if ["standby", "vrrp", "glbp"].contains(&first)
        && let Some(i) = (0..count).find(|i| word(*i) == "authentication")
        && i + 1 < count
    {
        hide[count - 1] = true;
    }
    in_links(&put(line, &all, &hide))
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

/// `ftp://user:password@10.20.0.5`.
fn in_links(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(i) = rest.find("://") {
        let (before, after) = rest.split_at(i + 3);
        out.push_str(before);
        let end = after
            .find(|c: char| c.is_whitespace() || c == '/' || c == '"')
            .unwrap_or(after.len());
        rest = after;
        if let Some(at) = after[..end].rfind('@')
            && let Some(colon) = after[..at].find(':')
        {
            out.push_str(&after[..=colon]);
            out.push_str(HIDDEN);
            rest = &after[at..];
        }
    }
    out.push_str(rest);
    out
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
    if word(0) != "set" || all.len() < 3 {
        return same(line.to_owned());
    }
    let name = word(1).trim_start_matches("un").to_ascii_lowercase();
    let encrypted = word(2) == "ENC";
    let community = name == "name" && section.starts_with("config system snmp community");
    let secret = encrypted
        || community
        || (announces(&name) && !["key", "auth", "pin", "token"].contains(&name.as_str()))
        || [
            "psksecret",
            "secret-key",
            "private-key",
            "passcode",
            "key",
            "auth-pwd",
            "priv-pwd",
            "seed",
        ]
        .contains(&name.as_str());
    if !secret {
        return same(in_links(line));
    }
    // A public key ends with "-key" as well: hiding it does no harm.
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
