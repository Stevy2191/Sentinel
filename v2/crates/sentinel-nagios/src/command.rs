//! Command lines: macros filled in, and split the way a shell would.

use std::collections::HashMap;

/// What macros stand for: name without `$`, such as `HOSTADDRESS`.
pub type Macros = HashMap<String, String>;

/// Splits a `check_command` into the command's name and its arguments
/// (`check_ping!100,20%!500,60%`).
pub fn split(check: &str) -> (String, Vec<String>) {
    let mut parts = vec![String::new()];
    let mut chars = check.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if chars.peek() == Some(&'!') => {
                chars.next();
                if let Some(p) = parts.last_mut() {
                    p.push('!');
                }
            }
            '!' => parts.push(String::new()),
            c => {
                if let Some(p) = parts.last_mut() {
                    p.push(c);
                }
            }
        }
    }
    let name = parts.remove(0).trim().to_owned();
    (name, parts)
}

/// Fills in macros; `$$` is one `$`. Unknown ones stay as they are.
pub fn expand(text: &str, args: &[String], macros: &Macros) -> String {
    // Arguments can hold macros of their own.
    let with_args = replace(text, false, &|name| {
        let n: usize = name.strip_prefix("ARG")?.parse().ok()?;
        Some(args.get(n.checked_sub(1)?).cloned().unwrap_or_default())
    });
    replace(&with_args, true, &|name| macros.get(name).cloned())
}

fn replace(text: &str, last: bool, value: &dyn Fn(&str) -> Option<String>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('$') {
        out.push_str(&rest[..at]);
        rest = &rest[at + 1..];
        if let Some(r) = rest.strip_prefix('$') {
            out.push_str(if last { "$" } else { "$$" });
            rest = r;
            continue;
        }
        let name = rest.find('$').map(|end| &rest[..end]).filter(|n| {
            !n.is_empty()
                && n.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_-:.".contains(&b))
        });
        match name.and_then(|n| value(&n.to_ascii_uppercase()).map(|v| (n, v))) {
            Some((n, v)) => {
                out.push_str(&v);
                rest = &rest[n.len() + 1..];
            }
            None => {
                out.push('$');
                if let Some(n) = name {
                    out.push_str(n);
                    out.push('$');
                    rest = &rest[n.len() + 1..];
                }
            }
        }
    }
    out.push_str(rest);
    out
}

/// A command line in words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Shell {
    /// The words.
    Words(Vec<String>),
    /// It needs a shell: pipes, several commands, variables.
    Script,
}

/// Splits a line into words, with quotes.
impl Shell {
    /// Reads a command line.
    pub fn read(line: &str) -> Self {
        let mut words = Vec::new();
        let mut word: Option<String> = None;
        let mut chars = line.chars();
        let mut quote = None;
        while let Some(c) = chars.next() {
            match (quote, c) {
                (Some(q), c) if c == q => quote = None,
                (Some('"') | None, '\\') => {
                    if let Some(next) = chars.next() {
                        word.get_or_insert_default().push(next);
                    }
                }
                (Some('"') | None, '`') => return Self::Script,
                (Some(_), c) => word.get_or_insert_default().push(c),
                (None, '"' | '\'') => {
                    quote = Some(c);
                    word.get_or_insert_default();
                }
                (None, '|' | ';' | '&' | '<' | '>') => return Self::Script,
                (None, c) if c.is_whitespace() => words.extend(word.take()),
                (None, c) => word.get_or_insert_default().push(c),
            }
        }
        words.extend(word);
        if quote.is_some() {
            Self::Script
        } else {
            Self::Words(words)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_and_macros() {
        let (name, args) = split(r"check_http!-u /a\!b!$HOSTADDRESS$");
        assert_eq!(name, "check_http");
        assert_eq!(args, ["-u /a!b", "$HOSTADDRESS$"]);
        let macros: Macros = [("HOSTADDRESS".to_owned(), "10.20.0.2".to_owned())].into();
        assert_eq!(
            expand("$USER1$/check_x $ARG1$ -H $ARG2$ $ARG3$ -w 5$$", &args, &macros),
            "$USER1$/check_x -u /a!b -H 10.20.0.2  -w 5$"
        );
        assert_eq!(expand("a $ b $HOST", &[], &macros), "a $ b $HOST");
    }

    #[test]
    fn words() {
        let words = |s: &str| match Shell::read(s) {
            Shell::Words(w) => w,
            Shell::Script => Vec::new(),
        };
        assert_eq!(
            words(r#"check_x -s "two words" -e 'a|b;"c"' d\ e """#),
            ["check_x", "-s", "two words", "-e", "a|b;\"c\"", "d e", ""]
        );
        assert_eq!(Shell::read("a | b"), Shell::Script);
        assert_eq!(Shell::read("a 'b"), Shell::Script);
    }
}
