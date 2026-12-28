//! A drawing as a picture, to look at the layout without the web app. The
//! page draws the same numbers with its own colors.

use std::fmt::Write as _;

use crate::drawing::{Caption, Drawing, Noted, Rect, Sign};

/// Words for a picture.
pub trait Words {
    /// The two lines in a box, and its state.
    fn node(&self, devices: &[i64]) -> (String, String, State);
    /// The name of a site.
    fn site(&self, site: Option<i64>) -> String;
    /// What stands on a line, and its state.
    fn line(&self, links: &[i64]) -> (String, State);
}

/// How something is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum State {
    /// Good.
    Ok,
    /// Not in use.
    Quiet,
    /// Not the best.
    Warning,
    /// Cut off by something else.
    Unreachable,
    /// Down.
    Down,
}

impl State {
    fn stroke(self) -> &'static str {
        match self {
            Self::Ok => "#22c55e",
            Self::Quiet => "#64748b",
            Self::Warning => "#f59e0b",
            Self::Unreachable => "#a78bfa",
            Self::Down => "#ef4444",
        }
    }
    fn text(self) -> &'static str {
        match self {
            Self::Ok => "#86efac",
            Self::Quiet => "#94a3b8",
            Self::Warning => "#fcd34d",
            Self::Unreachable => "#ddd6fe",
            Self::Down => "#fecaca",
        }
    }
}

fn clean(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn short(s: &str, room: i32, size: f64) -> String {
    let most = (f64::from(room) / (size * 0.56)).max(1.0) as usize;
    if s.chars().count() <= most {
        return clean(s);
    }
    let cut: String = s.chars().take(most.saturating_sub(1)).collect();
    format!("{}…", clean(&cut))
}

fn rect(out: &mut String, r: &Rect, round: i32, rest: &str) {
    let _ = writeln!(
        out,
        r#"<rect x="{}" y="{}" width="{}" height="{}" rx="{round}" {rest}/>"#,
        r.x, r.y, r.w, r.h
    );
}

fn text(out: &mut String, x: i32, y: i32, size: f64, fill: &str, rest: &str, words: &str) {
    let _ = writeln!(
        out,
        r#"<text x="{x}" y="{y}" font-size="{size}" fill="{fill}" {rest}>{words}</text>"#
    );
}

/// The drawing as an SVG file.
pub fn svg(d: &Drawing, words: &dyn Words) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w} {h}" width="{w}" height="{h}" font-family="Inter, 'DejaVu Sans', sans-serif">"#,
        w = d.width,
        h = d.height
    );
    rect(
        &mut out,
        &Rect::new(0, 0, d.width, d.height),
        0,
        r##"fill="#0f172a""##,
    );
    for f in &d.frames {
        rect(&mut out, &f.rect, 12, r##"fill="#0b1120" stroke="#1e293b""##);
        let name = short(&words.site(f.site).to_uppercase(), f.title.w, 12.5);
        text(
            &mut out,
            f.title.x,
            f.title.y + 13,
            10.5,
            "#94a3b8",
            r#"font-weight="600""#,
            &name,
        );
    }
    for z in &d.zones {
        rect(&mut out, &z.rect, 10, r##"fill="#172033""##);
        text(
            &mut out,
            z.title.x,
            z.title.y + 12,
            10.5,
            "#94a3b8",
            "",
            &format!("Zone {}", z.id),
        );
    }
    for Noted { id, rect: r } in &d.notes {
        rect(&mut out, r, 4, r##"fill="#422006" stroke="#ca8a04""##);
        text(
            &mut out,
            r.x + 10,
            r.y + 26,
            11.0,
            "#fde68a",
            "",
            &format!("Note {id}"),
        );
    }
    for Sign { caption: c, rect: r } in &d.captions {
        let name = match c {
            Caption::Tier(t) => format!("{t:?}").to_uppercase(),
            Caption::NotLinked => "NOT LINKED".to_owned(),
        };
        text(
            &mut out,
            r.x,
            r.y + 12,
            10.5,
            "#64748b",
            r#"font-weight="600""#,
            &name,
        );
    }
    // The worst last, so that a trunk takes its color.
    let mut order: Vec<usize> = (0..d.lines.len()).collect();
    let look = |i: usize| d.lines.get(i).map(|l| (words.line(&l.links).1, l));
    order.sort_by_key(|i| look(*i).map(|(s, _)| s));
    // What a line crosses gets a gap, but not the lines of its own trunk.
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for i in order {
        let trunk = d.lines.get(i).and_then(|l| l.trunk);
        let mate = |g: &&mut Vec<usize>| trunk.is_some() && d.lines.get(g[0]).and_then(|l| l.trunk) == trunk;
        match groups.iter_mut().find(mate) {
            Some(g) => g.push(i),
            None => groups.push(vec![i]),
        }
    }
    for g in groups {
        for halo in [true, false] {
            for (state, l) in g.iter().filter_map(|i| look(*i)) {
                let path: Vec<String> = l.path.iter().map(|p| format!("{} {}", p.x, p.y)).collect();
                let path = format!("M{}", path.join(" L"));
                let thin = l.standby || l.pair;
                let state = if thin && state == State::Ok {
                    State::Quiet
                } else {
                    state
                };
                let dash = if thin || state == State::Down {
                    r#" stroke-dasharray="6 5""#
                } else {
                    ""
                };
                let wide = if thin { 2 } else { 3 };
                let (stroke, wide, dash) = if halo {
                    ("#0b1120", wide + 4, "")
                } else {
                    (state.stroke(), wide, dash)
                };
                if !halo && !dash.is_empty() {
                    // What is under a dashed line does not shine through.
                    let _ = writeln!(
                        out,
                        r##"<path d="{path}" fill="none" stroke="#0b1120" stroke-width="{wide}"/>"##
                    );
                }
                let _ = writeln!(
                    out,
                    r#"<path d="{path}" fill="none" stroke="{stroke}" stroke-width="{wide}" stroke-linejoin="round" shape-rendering="crispEdges"{dash}/>"#
                );
            }
        }
    }
    for l in &d.lines {
        let Some(r) = l.label else { continue };
        let (what, state) = words.line(&l.links);
        rect(&mut out, &r, r.h / 2, r##"fill="#0f172a" stroke="#334155""##);
        let what = if l.pair { "HA" } else { &what };
        let fill = if l.standby || l.pair {
            State::Quiet.text()
        } else {
            state.text()
        };
        text(
            &mut out,
            r.center(),
            r.y + r.h / 2 + 4,
            10.5,
            fill,
            r#"text-anchor="middle""#,
            &clean(what),
        );
    }
    for n in &d.nodes {
        let (name, more, state) = words.node(&n.devices);
        let r = &n.rect;
        let (round, look) = match (n.tier, state) {
            (crate::network::Tier::Internet, _) => {
                (r.h / 2, r##"fill="#2e1065" stroke="#a78bfa""##.to_owned())
            }
            _ if n.devices.len() > 1 => (
                8,
                format!(
                    r##"fill="#0b1120" stroke="{}" stroke-dasharray="4 3""##,
                    state.stroke()
                ),
            ),
            (_, State::Down) => (
                8,
                r##"fill="#450a0a" stroke="#ef4444" stroke-width="2""##.to_owned(),
            ),
            _ => (8, format!(r##"fill="#0f172a" stroke="{}""##, state.stroke())),
        };
        rect(&mut out, r, round, &look);
        let middle = r#"text-anchor="middle""#;
        let y = if more.is_empty() {
            r.y + r.h / 2 + 4
        } else {
            r.y + r.h / 2 - 3
        };
        let sign = match state {
            _ if n.tier == crate::network::Tier::Internet || n.devices.len() > 1 => "",
            State::Ok | State::Quiet => "✓ ",
            State::Warning => "▲ ",
            State::Unreachable => "? ",
            State::Down => "✕ ",
        };
        let name = short(&format!("{sign}{name}"), r.w - 12, 12.0);
        text(&mut out, r.center(), y, 12.0, "#e2e8f0", middle, &name);
        if !more.is_empty() {
            text(
                &mut out,
                r.center(),
                y + 15,
                10.5,
                "#94a3b8",
                middle,
                &short(&more, r.w - 12, 10.5),
            );
        }
    }
    out.push_str("</svg>\n");
    out
}
