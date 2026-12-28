//! What a terminal would show. Devices draw "--More--" and wipe it again
//! with backspaces, and may send anything else; what is left here are lines
//! of plain text.

/// Longest line. A certificate in one line is shorter.
const LONGEST: usize = 64 * 1024;
/// Most lines. A configuration has some ten thousand; a device that sends
/// nothing but line ends would fill the memory, as every line takes some.
const MOST: usize = 200_000;
/// Prompts and questions are shorter than this.
const PROMPT: usize = 1024;

#[derive(Debug, Default, Clone, Copy, PartialEq)]
enum Escape {
    #[default]
    No,
    /// After ESC.
    Began,
    /// In `ESC [ ...`.
    Csi,
    /// In `ESC ] ...`, until BEL or ESC.
    Osc,
    /// One more byte, as after `ESC (`.
    Skip,
}

/// Turns bytes into lines.
#[derive(Debug, Default)]
pub(crate) struct Screen {
    lines: Vec<String>,
    /// The line the cursor is in.
    line: Vec<u8>,
    at: usize,
    /// Something was written over: what is at its end may be the wiping.
    over: bool,
    escape: Escape,
}

impl Screen {
    /// Takes what came.
    pub(crate) fn feed(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.byte(b);
        }
    }

    fn byte(&mut self, b: u8) {
        match self.escape {
            Escape::No => {}
            Escape::Began => {
                self.escape = match b {
                    b'[' => Escape::Csi,
                    b']' => Escape::Osc,
                    b'(' | b')' | b'#' => Escape::Skip,
                    _ => Escape::No,
                };
                return;
            }
            Escape::Csi => {
                if (0x40..=0x7e).contains(&b) {
                    self.escape = Escape::No;
                    if b == b'K' {
                        self.line.truncate(self.at);
                    }
                }
                return;
            }
            Escape::Osc => {
                if b == 0x07 {
                    self.escape = Escape::No;
                } else if b == 0x1b {
                    self.escape = Escape::Began;
                }
                return;
            }
            Escape::Skip => {
                self.escape = Escape::No;
                return;
            }
        }
        match b {
            0x1b => self.escape = Escape::Began,
            b'\n' if self.too_many() => {}
            b'\n' => {
                let line = self.current();
                self.lines.push(line);
                self.wipe();
            }
            b'\r' => self.at = 0,
            0x08 => self.at = self.at.saturating_sub(1),
            b'\t' => self.put(b'\t'),
            0..=0x1f | 0x7f => {}
            _ => self.put(b),
        }
    }

    fn put(&mut self, b: u8) {
        if let Some(there) = self.line.get_mut(self.at) {
            *there = b;
            self.over = true;
        } else if self.line.len() < LONGEST {
            self.line.push(b);
        } else {
            return;
        }
        self.at += 1;
    }

    /// The line the cursor is in: a prompt, once the device waits.
    pub(crate) fn current(&self) -> String {
        let text: String = String::from_utf8_lossy(&self.line)
            .chars()
            .filter(|c| !unseen(*c))
            .collect();
        if self.over {
            text.trim_end().to_owned()
        } else {
            text
        }
    }

    /// The same, when it is short enough for a prompt: this is looked at each
    /// time something came.
    pub(crate) fn prompt(&self) -> String {
        if self.line.len() > PROMPT {
            String::new()
        } else {
            self.current()
        }
    }

    /// Whether it sent more lines than any device has.
    pub(crate) fn too_many(&self) -> bool {
        self.lines.len() >= MOST
    }

    /// The lines that are done.
    pub(crate) fn lines(&self) -> &[String] {
        &self.lines
    }

    /// Forgets that line: it was a question that is answered.
    pub(crate) fn wipe(&mut self) {
        self.line.clear();
        self.at = 0;
        self.over = false;
    }

    /// The lines so far, and begins again.
    pub(crate) fn take(&mut self) -> Vec<String> {
        self.wipe();
        std::mem::take(&mut self.lines)
    }
}

/// Characters that cannot be seen or that turn the text around.
fn unseen(c: char) -> bool {
    c.is_control() && c != '\t'
        || matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(bytes: &[u8]) -> Vec<String> {
        let mut s = Screen::default();
        s.feed(bytes);
        s.take()
    }

    #[test]
    fn pagers_leave_nothing_behind() {
        // Cisco, FortiGate, and one that wipes with an escape sequence.
        assert_eq!(
            lines(b"a\r\n --More-- \x08\x08\x08\x08\x08\x08\x08\x08\x08\x08          \x08\x08\x08\x08\x08\x08\x08\x08\x08\x08 b c\r\n"),
            ["a", " b c"]
        );
        assert_eq!(
            lines(b"a\r\n--More-- \r         \r    set b\r\n"),
            ["a", "    set b"]
        );
        assert_eq!(lines(b"--More--\r\x1b[Kb\r\n"), ["b"]);
        assert_eq!(lines(b"one\r\r\ntwo\n"), ["one", "two"]);
    }

    #[test]
    fn there_is_an_end() {
        let mut s = Screen::default();
        s.feed(&vec![b'\n'; MOST - 1]);
        assert!(!s.too_many());
        s.feed(&vec![b'\n'; 1000]);
        assert!(s.too_many());
        assert_eq!(s.lines().len(), MOST);
        s.take();
        s.feed(&[b'>'; PROMPT]);
        assert_eq!(s.prompt().len(), PROMPT);
        s.feed(b">");
        assert_eq!(s.prompt(), "");
        assert_eq!(s.current().len(), PROMPT + 1);
    }

    #[test]
    fn nothing_strange_gets_through() {
        assert_eq!(
            lines(b"\x1b[1;31mred\x1b[0m\x07\x00 \x1b]0;title\x07x\n"),
            ["red x"]
        );
        assert_eq!(lines("a\u{202e}b é\n".as_bytes()), ["ab é"]);
        assert_eq!(lines(b"\xff\n"), ["\u{fffd}"]);
        assert_eq!(lines(&[b'x'; LONGEST + 5]).len(), 0);
    }
}
