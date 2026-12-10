//! Markdown notes to safe HTML. Notes on folders and hosts are written by
//! people (and later imported), so the HTML is sanitized: raw HTML in the
//! Markdown is shown as text, and the result goes through `ammonia`
//! (no scripts, styles or event handlers; links only to http, https and
//! mailto, opened with `rel="noopener noreferrer"`).

use pulldown_cmark::{Event, Options, Parser, html};

/// Renders Markdown as sanitized HTML.
pub fn render(markdown: &str) -> String {
    let options = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    // Raw HTML becomes text, so `<script>` shows as typed.
    let events = Parser::new_ext(markdown, options).map(|e| match e {
        Event::Html(t) | Event::InlineHtml(t) => Event::Text(t),
        e => e,
    });
    let mut out = String::with_capacity(markdown.len() * 3 / 2);
    html::push_html(&mut out, events);
    ammonia::Builder::default()
        .url_schemes(["http", "https", "mailto"].into())
        .link_rel(Some("noopener noreferrer"))
        .clean(&out)
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::render;

    #[test]
    fn renders_markdown() {
        assert_eq!(render("**Rack A**"), "<p><strong>Rack A</strong></p>\n");
        assert!(render("| a | b |\n| - | - |\n| 1 | 2 |").contains("<table>"));
    }

    #[test]
    fn strips_anything_active() {
        let html = render("<script>alert(1)</script>\n\n<img src=x onerror=alert(1)>");
        assert!(!html.contains("<script"), "{html}");
        assert!(!html.contains("<img"), "{html}");
        let html = render("[x](javascript:alert(1)) [y](https://example.org/runbook)");
        assert!(!html.contains("javascript:"), "{html}");
        assert!(html.contains(r#"href="https://example.org/runbook""#), "{html}");
        assert!(html.contains("noopener"), "{html}");
        assert!(!render("![a](data:image/png;base64,AAAA)").contains("data:"));
    }
}
