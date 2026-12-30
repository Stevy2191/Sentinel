//! An alert as an email: plain text, and the same as simple HTML with a
//! color for how bad it is and a button to the problem.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// Something to open from a message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[schema(as = EmailLink)]
pub struct Link {
    /// What it says.
    pub label: String,
    /// Where it goes.
    pub url: String,
}

/// One message.
#[derive(Debug, Clone, Copy)]
pub struct Parts<'a> {
    /// `problem`, `repeat`, `recovery`, `update` or `test`.
    pub kind: &'a str,
    /// The problem's severity.
    pub severity: Option<&'a str>,
    /// Text.
    pub body: &'a str,
    /// Links under it.
    pub links: &'a [Link],
    /// Why people get this.
    pub why: &'a str,
}

fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

fn color(p: &Parts<'_>) -> &'static str {
    match (p.kind, p.severity) {
        ("recovery", _) => "#16a34a",
        (_, Some("disaster")) => "#991b1b",
        (_, Some("high")) => "#dc2626",
        (_, Some("average")) => "#ea580c",
        (_, Some("warning")) => "#d97706",
        _ => "#2563eb",
    }
}

/// Plain text.
pub fn plain(p: &Parts<'_>) -> String {
    let mut out = p.body.to_owned();
    for l in p.links {
        out += &format!("\n\n{}: {}", l.label, l.url);
    }
    if !p.why.is_empty() {
        out += &format!("\n\n--\n{}", p.why);
    }
    out
}

/// HTML that also looks right in old mail programs: tables, styles on the
/// elements, no pictures.
pub fn html(p: &Parts<'_>) -> String {
    let font = "font-family:Segoe UI,Helvetica,Arial,sans-serif";
    let paragraphs: String = p
        .body
        .split("\n\n")
        .map(|t| {
            format!(
                "<p style=\"margin:0 0 16px\">{}</p>",
                escape(t).replace('\n', "<br>")
            )
        })
        .collect();
    let links: String = p
        .links
        .iter()
        .map(|l| {
            format!(
                "<a href=\"{}\" style=\"display:inline-block;margin:0 8px 8px 0;padding:10px 16px;\
                 background:#1d4ed8;color:#ffffff;text-decoration:none;border-radius:6px\">{}</a>",
                escape(&l.url),
                escape(&l.label)
            )
        })
        .collect();
    let why = if p.why.is_empty() {
        String::new()
    } else {
        format!(
            "<p style=\"margin:16px 0 0;font-size:12px;color:#64748b\">{}</p>",
            escape(p.why)
        )
    };
    format!(
        "<!doctype html><html lang=\"en\"><body style=\"margin:0;padding:16px;background:#f1f5f9\">\
         <table role=\"presentation\" cellpadding=\"0\" cellspacing=\"0\" align=\"center\" width=\"100%\" \
         style=\"max-width:600px;background:#ffffff\"><tr><td style=\"border-top:6px solid {};padding:24px;\
         {font};font-size:15px;line-height:1.5;color:#0f172a\">{paragraphs}{links}{why}</td></tr></table>\
         </body></html>",
        color(p)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_from_a_device_becomes_markup() {
        let links = [Link {
            label: "Open the problem".to_owned(),
            url: "https://monitor.example.org/problems/7".to_owned(),
        }];
        let p = Parts {
            kind: "problem",
            severity: Some("high"),
            body: "sw<img src=x onerror=\"a\"> & more\nsecond\n\nHost: a",
            links: &links,
            why: "Sent by <b>",
        };
        let h = html(&p);
        assert!(h.contains(
            "sw&lt;img src=x onerror=&quot;a&quot;&gt; &amp; more<br>second</p><p style=\"margin:0 0 16px\">Host: a"
        ));
        assert!(h.contains("href=\"https://monitor.example.org/problems/7\"") && h.contains("#dc2626"));
        assert!(!h.contains("<img") && !h.contains("<b>"));
        assert_eq!(
            plain(&p),
            "sw<img src=x onerror=\"a\"> & more\nsecond\n\nHost: a\n\n\
             Open the problem: https://monitor.example.org/problems/7\n\n--\nSent by <b>"
        );
    }
}
