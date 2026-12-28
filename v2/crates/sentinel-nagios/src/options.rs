//! Plugin options, read as `getopt_long` does.

/// An option a plugin knows.
#[derive(Debug, Clone, Copy)]
pub struct Opt {
    /// Letter, or `'\0'` for none.
    pub short: char,
    /// Long name, or empty.
    pub long: &'static str,
    /// Takes a value: `Some(true)` always, `Some(false)` only when joined
    /// (`-S1.2`, `--ssl=1.2`), `None` never.
    pub value: Option<bool>,
}

/// What was on the command line.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Parsed {
    /// Options by letter (or long name when it has none), in order.
    pub given: Vec<(String, String)>,
    /// The rest.
    pub rest: Vec<String>,
}

impl Parsed {
    /// The last value of an option.
    pub fn get(&self, name: &str) -> Option<&str> {
        self.given
            .iter()
            .rev()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }

    /// Every value of an option.
    pub fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a str> {
        self.given
            .iter()
            .filter(move |(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }

    /// It was given.
    pub fn has(&self, name: &str) -> bool {
        self.get(name).is_some()
    }
}

fn key(o: &Opt) -> String {
    if o.short == '\0' {
        o.long.to_owned()
    } else {
        o.short.to_string()
    }
}

/// Reads the words after the plugin's name. An option it does not know is
/// the error.
pub fn parse(words: &[String], known: &[Opt]) -> Result<Parsed, String> {
    let mut out = Parsed::default();
    let mut words = words.iter();
    while let Some(word) = words.next() {
        if word == "--" {
            out.rest.extend(words.cloned());
            break;
        }
        if let Some(long) = word.strip_prefix("--") {
            let (name, joined) = match long.split_once('=') {
                Some((n, v)) => (n, Some(v.to_owned())),
                None => (long, None),
            };
            let exact = known.iter().find(|o| o.long == name);
            let mut close = known
                .iter()
                .filter(|o| !o.long.is_empty() && o.long.starts_with(name));
            let o = match (exact, close.next(), close.next()) {
                (Some(o), ..) | (None, Some(o), None) => o,
                _ => return Err(format!("--{name}")),
            };
            let value = match (o.value, joined) {
                (Some(true), None) => words.next().cloned().ok_or_else(|| format!("--{name}"))?,
                (_, v) => v.unwrap_or_default(),
            };
            out.given.push((key(o), value));
        } else if let Some(letters) = word.strip_prefix('-').filter(|l| !l.is_empty()) {
            for (at, c) in letters.char_indices() {
                let o = known
                    .iter()
                    .find(|o| o.short == c)
                    .ok_or_else(|| format!("-{c}"))?;
                let joined = &letters[at + c.len_utf8()..];
                match o.value {
                    None => out.given.push((key(o), String::new())),
                    Some(needed) => {
                        let value = if joined.is_empty() && needed {
                            words.next().cloned().ok_or_else(|| format!("-{c}"))?
                        } else {
                            joined.to_owned()
                        };
                        out.given.push((key(o), value));
                        break;
                    }
                }
            }
        } else {
            out.rest.push(word.clone());
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const KNOWN: &[Opt] = &[
        Opt {
            short: 'H',
            long: "hostname",
            value: Some(true),
        },
        Opt {
            short: 'S',
            long: "ssl",
            value: Some(false),
        },
        Opt {
            short: 'N',
            long: "no-body",
            value: None,
        },
        Opt {
            short: 'w',
            long: "warning",
            value: Some(true),
        },
        Opt {
            short: '\0',
            long: "sni",
            value: None,
        },
    ];

    fn words(s: &str) -> Vec<String> {
        s.split(' ').map(str::to_owned).collect()
    }

    #[test]
    fn every_way_to_write_them() {
        let p = parse(
            &words("-H a -w5 --warn=6 -NS1.2 --sni 10.20.0.2 --hostname b"),
            KNOWN,
        )
        .unwrap_or_default();
        assert_eq!(p.get("H"), Some("b"));
        assert_eq!(p.all("w").collect::<Vec<_>>(), ["5", "6"]);
        assert_eq!(p.get("S"), Some("1.2"));
        assert!(p.has("N") && p.has("sni"));
        assert_eq!(p.rest, ["10.20.0.2"]);
        let p = parse(&words("-S -w 1"), KNOWN).unwrap_or_default();
        assert_eq!((p.get("S"), p.get("w")), (Some(""), Some("1")));
        assert_eq!(parse(&words("-x"), KNOWN), Err("-x".to_owned()));
        assert_eq!(parse(&words("-w"), KNOWN), Err("-w".to_owned()));
        assert_eq!(parse(&words("--s"), KNOWN), Err("--s".to_owned()));
    }
}
