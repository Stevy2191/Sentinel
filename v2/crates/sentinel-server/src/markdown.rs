//! Markdown notes to safe HTML. Notes on folders and hosts are written by
//! people (and later imported), so the HTML is sanitized: raw HTML in the
//! Markdown is shown as text, and the result goes through `ammonia`
//! (no scripts, styles or event handlers; links only to http, https and
//! mailto, opened with `rel="noopener noreferrer"`).

use std::borrow::Cow;
use std::collections::HashMap;

use pulldown_cmark::{CowStr, Event, Options, Parser, Tag, TagEnd, html};
use serde::Serialize;
use utoipa::ToSchema;

/// Markdown's parts; raw HTML becomes text, so `<script>` shows as typed.
fn parts(markdown: &str) -> impl Iterator<Item = Event<'_>> {
    let options = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    Parser::new_ext(markdown, options).map(|e| match e {
        Event::Html(t) | Event::InlineHtml(t) => Event::Text(t),
        e => e,
    })
}

/// Renders Markdown as sanitized HTML.
pub fn render(markdown: &str) -> String {
    let events = parts(markdown);
    let mut out = String::with_capacity(markdown.len() * 3 / 2);
    html::push_html(&mut out, events);
    ammonia::Builder::default()
        .url_schemes(["http", "https", "mailto"].into())
        .link_rel(Some("noopener noreferrer"))
        .clean(&out)
        .to_string()
}

/// A part of an article under one heading, for search.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct Section {
    /// The heading's id; empty for the text above the first one.
    pub id: String,
    /// The heading.
    pub title: String,
    /// 1 to 6; 1 for the text above the first heading.
    pub level: u8,
    /// Its text without Markdown.
    pub text: String,
}

/// An article as the Help pages show it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Article {
    /// Safe HTML.
    pub html: String,
    /// Its parts.
    pub sections: Vec<Section>,
    /// Other articles it links to.
    pub links: Vec<String>,
}

/// Where pictures of articles are. No others show: one from elsewhere would
/// tell its server who reads the article, and when.
pub const IMAGES: &str = "/api/v2/help/images/";

fn is_image(src: &str) -> bool {
    src.strip_prefix(IMAGES)
        .is_some_and(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()))
}

/// The id GitHub gives a heading, as for the articles that come with
/// Sentinel (`web/build/help.ts`).
fn heading_id(text: &str) -> String {
    text.trim()
        .to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric() || c.is_whitespace() || matches!(c, '_' | '-'))
        .map(|c| if c.is_whitespace() { '-' } else { c })
        .collect()
}

/// `alerts.md#delivery-log` is the article `alerts`, at a heading.
fn article_link(url: &str) -> Option<(&str, &str)> {
    let (file, heading) = url.split_once('#').unwrap_or((url, ""));
    let slug = file.strip_suffix(".md")?;
    let fine = !slug.is_empty()
        && slug
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    fine.then_some((slug, heading))
}

/// Renders an article: headings get ids, `name.md` links to other articles,
/// and its own pictures show.
pub fn article(title: &str, markdown: &str) -> Article {
    let mut events: Vec<Event<'_>> = parts(markdown).collect();
    let mut sections = vec![Section {
        id: String::new(),
        title: title.to_owned(),
        level: 1,
        text: String::new(),
    }];
    let mut links: Vec<String> = Vec::new();
    let mut ids: HashMap<String, usize> = HashMap::new();
    // The heading we are in: where it began, and its text.
    let mut heading: Option<(usize, String)> = None;
    let mut found = Vec::new();
    for (i, e) in events.iter_mut().enumerate() {
        match e {
            Event::Start(Tag::Heading { .. }) => heading = Some((i, String::new())),
            Event::End(TagEnd::Heading(level)) => {
                let (at, text) = heading.take().unwrap_or_default();
                let base = heading_id(&text);
                let n = ids.entry(base.clone()).or_default();
                let id = if *n == 0 { base } else { format!("{base}-{n}") };
                *n += 1;
                found.push((at, id.clone()));
                sections.push(Section {
                    id,
                    title: text.trim().to_owned(),
                    level: *level as u8,
                    text: String::new(),
                });
            }
            Event::Start(Tag::Link { dest_url, .. }) => {
                if let Some((slug, at)) = article_link(dest_url) {
                    if !links.iter().any(|l| l == slug) {
                        links.push(slug.to_owned());
                    }
                    let at = if at.is_empty() {
                        String::new()
                    } else {
                        format!("#{at}")
                    };
                    *dest_url = CowStr::from(format!("/help/{slug}{at}"));
                }
            }
            Event::Text(t) | Event::Code(t) => match (&mut heading, sections.last_mut()) {
                (Some((_, h)), _) => h.push_str(t),
                (None, Some(s)) => s.text.push_str(t),
                _ => {}
            },
            Event::End(
                TagEnd::Strong | TagEnd::Emphasis | TagEnd::Strikethrough | TagEnd::Link | TagEnd::Image,
            ) => {}
            Event::SoftBreak | Event::HardBreak | Event::End(_) => {
                match (&mut heading, sections.last_mut()) {
                    (Some(_), _) => {}
                    (None, Some(s)) if !s.text.ends_with(' ') => s.text.push(' '),
                    _ => {}
                }
            }
            _ => {}
        }
    }
    for (at, new) in found {
        if let Some(Event::Start(Tag::Heading { id, .. })) = events.get_mut(at) {
            *id = Some(CowStr::from(new));
        }
    }
    for s in &mut sections {
        s.text = s.text.split_whitespace().collect::<Vec<_>>().join(" ");
    }
    let mut out = String::with_capacity(markdown.len() * 3 / 2);
    html::push_html(&mut out, events.into_iter());
    let mut clean = ammonia::Builder::default();
    clean
        .url_schemes(["http", "https", "mailto"].into())
        .link_rel(Some("noopener noreferrer"))
        .attribute_filter(|element, attribute, value| match (element, attribute) {
            ("img", "src") => is_image(value).then_some(Cow::Borrowed(value)),
            _ => Some(Cow::Borrowed(value)),
        });
    for h in ["h1", "h2", "h3", "h4", "h5", "h6"] {
        clean.add_tag_attributes(h, ["id"]);
    }
    Article {
        html: clean.clean(&out).to_string(),
        sections,
        links,
    }
}

#[cfg(test)]
mod tests {
    use super::{article, render};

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

    #[test]
    fn articles_have_headings_links_and_their_own_pictures() {
        let a = article(
            "Fiber is cut",
            "Call **them**.\n\n## Who to call?\n\nSee [alerts](alerts.md#delivery-log) and\n\
             [us](our-list.md).\n\n## Who to call?\n\n![rack](/api/v2/help/images/12)\n\
             ![x](https://example.org/x.png) ![y](/api/v2/help/images/12/../../users)\n\n<b>raw</b>",
        );
        let ids: Vec<_> = a.sections.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, ["", "who-to-call", "who-to-call-1"]);
        assert_eq!(a.sections[0].text, "Call them.");
        assert_eq!(a.sections[1].text, "See alerts and us.");
        assert_eq!(a.links, ["alerts", "our-list"]);
        assert!(a.html.contains(r#"<h2 id="who-to-call-1">"#), "{}", a.html);
        assert!(
            a.html.contains(r#"href="/help/alerts#delivery-log""#),
            "{}",
            a.html
        );
        assert!(a.html.contains(r#"src="/api/v2/help/images/12""#), "{}", a.html);
        assert!(
            !a.html.contains("example.org") && !a.html.contains("users"),
            "{}",
            a.html
        );
        assert!(a.html.contains("&lt;b&gt;raw"), "{}", a.html);
    }
}
