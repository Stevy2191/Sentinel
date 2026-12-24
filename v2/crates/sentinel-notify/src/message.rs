//! What is sent, before a channel gives it its own form.

use std::collections::BTreeMap;

/// What a message is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A problem opened, or is still open.
    Problem,
    /// A problem is over.
    Recovery,
    /// Someone acknowledged a problem.
    Acknowledged,
    /// Someone commented on a problem, or it got worse.
    Update,
    /// "Send test" was pressed.
    Test,
}

impl Kind {
    /// The word used in webhooks.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Problem => "problem",
            Self::Recovery => "recovery",
            Self::Acknowledged => "acknowledged",
            Self::Update => "update",
            Self::Test => "test",
        }
    }
}

/// How bad the problem is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    /// Good to know.
    Info,
    /// Look at it when there is time.
    Warning,
    /// Look at it today.
    Average,
    /// Look at it now.
    High,
    /// Everything stops.
    Disaster,
}

impl Severity {
    /// Reads the word Sentinel stores.
    pub fn parse(word: &str) -> Option<Self> {
        [
            Self::Info,
            Self::Warning,
            Self::Average,
            Self::High,
            Self::Disaster,
        ]
        .into_iter()
        .find(|s| s.as_str() == word)
    }

    /// The word Sentinel stores, also used in webhooks.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Info => "information",
            Self::Warning => "warning",
            Self::Average => "average",
            Self::High => "high",
            Self::Disaster => "disaster",
        }
    }
}

/// A link under the message, such as "Open" or "Acknowledge".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    /// Text of the link or button.
    pub label: String,
    /// `https://` (or `http://`) address in Sentinel.
    pub url: String,
}

/// One message. All text is plain text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    /// What it is about.
    pub kind: Kind,
    /// Severity of the problem.
    pub severity: Severity,
    /// Subject, one line.
    pub subject: String,
    /// Text, one or more lines.
    pub text: String,
    /// Links under the text, the most useful first.
    pub links: Vec<Link>,
    /// The same for every message about one problem and for no other, so
    /// that services with incidents of their own (SIGNL4, PagerDuty) keep
    /// them together. Letters, digits and dashes.
    pub key: Option<String>,
    /// Macros for webhook templates, without braces (`HOST.NAME`).
    pub values: BTreeMap<String, String>,
}

impl Message {
    pub(crate) fn clean_subject(&self) -> String {
        clean(&self.subject)
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    }

    pub(crate) fn clean_text(&self) -> String {
        clean(self.text.trim_end())
    }

    /// The text with its links under it, for channels without buttons.
    pub(crate) fn text_with_links(&self) -> String {
        let links = self.links.iter().map(|l| format!("{}: {}", l.label, l.url));
        let mut parts = vec![self.clean_text()];
        parts.extend(links);
        parts.join("\n")
    }
}

/// Green when it is over, else by severity: `0xRRGGBB`.
pub(crate) fn color(m: &Message) -> u32 {
    match (m.kind, m.severity) {
        (Kind::Recovery, _) => 0x34_d3_99,
        (Kind::Acknowledged | Kind::Update | Kind::Test, _) => 0x60_a5_fa,
        (_, Severity::High | Severity::Disaster) => 0xf8_71_71,
        (_, Severity::Average | Severity::Warning) => 0xfb_bf_24,
        (_, Severity::Info) => 0x94_a3_b8,
    }
}

/// Removes characters that hide or reorder text (control characters other
/// than line breaks and tabs, and the Unicode direction overrides).
pub(crate) fn clean(text: &str) -> String {
    text.replace("\r\n", "\n")
        .chars()
        .filter(|c| {
            matches!(c, '\n' | '\t')
                || !(c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
        })
        .collect()
}

/// Shortens text to at most `max` bytes, ending in "…" when it was cut.
pub(crate) fn cut(text: &str, max: usize) -> String {
    const DOTS: &str = "…";
    if text.len() <= max {
        return text.to_owned();
    }
    let mut end = max.saturating_sub(DOTS.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}{DOTS}", text[..end].trim_end())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cutting_respects_characters() {
        assert_eq!(cut("short", 5), "short");
        assert_eq!(cut("shorter", 6), "sho…");
        assert_eq!(cut("ééééé", 8), "éé…");
        assert_eq!(cut("abc", 0), "…");
        assert!(cut(&"é".repeat(100), 51).len() <= 51);
    }

    #[test]
    fn hidden_characters_go() {
        assert_eq!(clean("a\u{202e}b\u{7}c\r\nd\te\u{1b}[31m"), "abc\nd\te[31m");
    }
}
