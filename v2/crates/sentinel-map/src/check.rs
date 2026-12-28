//! Tests a finished drawing against the first three promises of the map:
//! no box touches another, no words cover anything, and no line runs
//! through what is not its own or on top of another line. It shares no code
//! with the layout, so that one mistake cannot be in both, and it looks
//! only at the numbers that will be drawn.

use std::collections::{BTreeMap, BTreeSet};

use crate::drawing::{Drawing, Point, Rect};
use crate::network::Network;

/// Between boxes, frames and words.
pub const APART: i32 = 16;
/// From the middle of a line to a box that is not its own.
pub const CLEAR: i32 = 6;
/// Between two lines side by side.
pub const LINES: i32 = 7;
/// From the words on a line to anything else.
pub const WORDS: i32 = 3;

/// Something wrong with a drawing. Only places in its lists, never a name:
/// this may go into a bug report.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Fault {
    /// Two things are too close.
    #[error("{0} {1} and {2} {3} are closer than {APART} px")]
    Close(&'static str, usize, &'static str, usize),
    /// Something sticks out of the drawing.
    #[error("{0} {1} is outside the drawing")]
    Outside(&'static str, usize),
    /// A box is in the wrong frame, or on the edge of one.
    #[error("box {0} is not inside the frame of its site")]
    Frame(usize),
    /// Words that cover something.
    #[error("the words of line {0} cover {1} {2}")]
    Covered(usize, &'static str, usize),
    /// Words that are not on their own line.
    #[error("the words of line {0} are not on it")]
    Adrift(usize),
    /// A line through something.
    #[error("line {0} runs through {1} {2}")]
    Through(usize, &'static str, usize),
    /// Two lines on top of each other.
    #[error("lines {0} and {1} run on top of each other")]
    Together(usize, usize),
    /// Two lines seem to be joined.
    #[error("lines {0} and {1} touch at a corner")]
    Corner(usize, usize),
    /// A line that does not go from one of its boxes to the other.
    #[error("line {0} does not join its two boxes in right angles")]
    Loose(usize),
    /// Lines share a way without leaving the same box.
    #[error("lines {0} and {1} share a trunk without a box in common")]
    Trunk(usize, usize),
    /// The last piece of a line is not its own.
    #[error("line {0} has no piece of its own at the box")]
    NoOwn(usize),
    /// A device that is not there, or there twice.
    #[error("device {0} is drawn {1} times")]
    Device(i64, usize),
    /// A cable that is not there, twice, or between the wrong boxes.
    #[error("link {0} is missing, drawn twice or at the wrong box")]
    Link(i64),
}

/// How far two rectangles are apart; below zero when they overlap.
fn gap(a: &Rect, b: &Rect) -> i32 {
    let x = (b.x - a.right()).max(a.x - b.right());
    let y = (b.y - a.bottom()).max(a.y - b.bottom());
    x.max(y)
}

/// The rectangle that a piece of a line covers.
fn cover(p: Point, q: Point) -> Rect {
    Rect::new(p.x.min(q.x), p.y.min(q.y), (p.x - q.x).abs(), (p.y - q.y).abs())
}

fn inside(a: &Rect, b: &Rect) -> bool {
    a.x >= b.x && a.y >= b.y && a.right() <= b.right() && a.bottom() <= b.bottom()
}

/// A piece of a line, for looking along one direction at a time.
struct Piece {
    line: usize,
    /// Where it is across its direction.
    at: i32,
    from: i32,
    to: i32,
}

/// Everything that is wrong with a drawing of this network; empty when it
/// keeps the promises.
pub fn check(network: &Network, d: &Drawing) -> Vec<Fault> {
    let mut faults = Vec::new();
    boxes(d, &mut faults);
    zones(d, &mut faults);
    content(network, d, &mut faults);
    lines(d, &mut faults);
    words(d, &mut faults);
    faults
}

fn boxes(d: &Drawing, faults: &mut Vec<Fault>) {
    let page = Rect::new(0, 0, d.width, d.height);
    let mut solid: Vec<(&'static str, usize, Rect)> = Vec::new();
    solid.extend(d.nodes.iter().enumerate().map(|(i, n)| ("box", i, n.rect)));
    solid.extend(d.frames.iter().enumerate().map(|(i, f)| ("title", i, f.title)));
    solid.extend(signs(d));
    for (what, i, r) in &solid {
        if !inside(r, &page) || r.w <= 0 || r.h <= 0 {
            faults.push(Fault::Outside(what, *i));
        }
    }
    solid.sort_by_key(|s| s.2.x);
    for (n, a) in solid.iter().enumerate() {
        for b in solid
            .iter()
            .skip(n + 1)
            .take_while(|b| b.2.x < a.2.right() + APART)
        {
            if gap(&a.2, &b.2) < APART {
                faults.push(Fault::Close(a.0, a.1, b.0, b.1));
            }
        }
    }
    for (i, f) in d.frames.iter().enumerate() {
        if !inside(&f.rect, &page) {
            faults.push(Fault::Outside("frame", i));
        }
        if !inside(&f.title, &f.rect) {
            faults.push(Fault::Outside("title", i));
        }
        for (j, g) in d.frames.iter().enumerate().skip(i + 1) {
            if gap(&f.rect, &g.rect) < APART {
                faults.push(Fault::Close("frame", i, "frame", j));
            }
        }
        // A box or a caption is well inside a frame, or well outside it.
        let inner = Rect::new(f.rect.x + 8, f.rect.y + 8, f.rect.w - 16, f.rect.h - 16);
        for (what, j, c) in signs(d) {
            if gap(&c, &f.rect) < APART && !inside(&c, &inner) {
                faults.push(Fault::Close(what, j, "frame", i));
            }
        }
        for (j, z) in d.zones.iter().enumerate() {
            if gap(&z.rect, &f.rect) < 4 && !inside(&z.rect, &f.rect) {
                faults.push(Fault::Close("zone", j, "frame", i));
            }
        }
        for (j, n) in d.nodes.iter().enumerate() {
            if gap(&n.rect, &f.rect) < APART && !inside(&n.rect, &inner) {
                faults.push(Fault::Close("box", j, "frame", i));
            }
        }
    }
}

/// A zone has whole boxes in it, and its own name.
fn zones(d: &Drawing, faults: &mut Vec<Fault>) {
    for (i, z) in d.zones.iter().enumerate() {
        if !inside(&z.title, &z.rect) {
            faults.push(Fault::Outside("zone", i));
        }
        let boxes = d.nodes.iter().enumerate().map(|(j, n)| ("box", j, n.rect));
        for (what, j, r) in boxes.chain(signs(d)) {
            if gap(&r, &z.rect) < WORDS && !inside(&r, &z.rect) {
                faults.push(Fault::Close("zone", i, what, j));
            }
        }
        for (j, y) in d.zones.iter().enumerate().skip(i + 1) {
            if gap(&z.rect, &y.rect) < WORDS {
                faults.push(Fault::Close("zone", i, "zone", j));
            }
        }
    }
}

/// Words that belong to no box and no line.
fn signs(d: &Drawing) -> impl Iterator<Item = (&'static str, usize, Rect)> + '_ {
    let captions = d.captions.iter().enumerate().map(|(i, c)| ("caption", i, c.rect));
    let notes = d.notes.iter().enumerate().map(|(i, n)| ("note", i, n.rect));
    let names = d
        .zones
        .iter()
        .enumerate()
        .map(|(i, z)| ("name of zone", i, z.title));
    captions.chain(notes).chain(names)
}

/// Every device and every cable is drawn once, in the right place.
fn content(network: &Network, d: &Drawing, faults: &mut Vec<Fault>) {
    let mut drawn: BTreeMap<i64, Vec<usize>> = network.devices.iter().map(|x| (x.id, Vec::new())).collect();
    for (i, n) in d.nodes.iter().enumerate() {
        for id in &n.devices {
            drawn.entry(*id).or_default().push(i);
        }
    }
    let site: BTreeMap<i64, Option<i64>> = network.devices.iter().map(|x| (x.id, x.site)).collect();
    for (id, at) in &drawn {
        if at.len() != 1 || !site.contains_key(id) {
            faults.push(Fault::Device(*id, at.len()));
        }
    }
    for (i, n) in d.nodes.iter().enumerate() {
        for f in d.frames.iter().filter(|f| inside(&n.rect, &f.rect)) {
            if n.devices
                .iter()
                .any(|x| site.get(x).is_some_and(|s| *s != f.site))
            {
                faults.push(Fault::Frame(i));
            }
        }
    }
    if d.plain {
        return;
    }
    let mut seen: BTreeMap<i64, Vec<usize>> = BTreeMap::new();
    for (i, l) in d.lines.iter().enumerate() {
        for id in &l.links {
            seen.entry(*id).or_default().push(i);
        }
    }
    for l in &network.links {
        let (Some([a]), Some([b])) = (
            drawn.get(&l.a).map(Vec::as_slice),
            drawn.get(&l.b).map(Vec::as_slice),
        ) else {
            continue; // told above, or a cable to nowhere
        };
        let right = match seen.get(&l.id).map(Vec::as_slice) {
            None => a == b, // folded into the same box
            Some([i]) => d
                .lines
                .get(*i)
                .is_some_and(|x| (x.from, x.to) == (*a, *b) || (x.to, x.from) == (*a, *b)),
            Some(_) => false,
        };
        if !right {
            faults.push(Fault::Link(l.id));
        }
    }
}

/// Whether a point is on the edge of a box, and not on its corner.
fn on_edge(p: Point, r: &Rect) -> bool {
    let across = p.x > r.x && p.x < r.right() && (p.y == r.y || p.y == r.bottom());
    let down = p.y > r.y && p.y < r.bottom() && (p.x == r.x || p.x == r.right());
    across || down
}

fn lines(d: &Drawing, faults: &mut Vec<Fault>) {
    // Pieces from left to right, and pieces from top to bottom.
    let mut flat: Vec<Piece> = Vec::new();
    let mut tall: Vec<Piece> = Vec::new();
    let page = Rect::new(0, 0, d.width, d.height);
    for (i, l) in d.lines.iter().enumerate() {
        let ends = (
            l.path.first(),
            l.path.last(),
            d.nodes.get(l.from),
            d.nodes.get(l.to),
        );
        let (Some(first), Some(last), Some(from), Some(to)) = ends else {
            faults.push(Fault::Loose(i));
            continue;
        };
        let mut good =
            l.path.len() > 1 && l.from != l.to && on_edge(*first, &from.rect) && on_edge(*last, &to.rect);
        for (p, q) in l.path.iter().zip(l.path.iter().skip(1)) {
            let r = cover(*p, *q);
            good &= (r.w == 0) != (r.h == 0);
            if !inside(&r, &page) {
                faults.push(Fault::Outside("line", i));
            }
            for (j, n) in d.nodes.iter().enumerate() {
                let own = j == l.from || j == l.to;
                let room = gap(&r, &n.rect);
                if room < if own { 0 } else { CLEAR } {
                    faults.push(Fault::Through(i, "box", j));
                }
            }
            for (j, f) in d.frames.iter().enumerate() {
                if gap(&r, &f.title) < CLEAR {
                    faults.push(Fault::Through(i, "title", j));
                }
                let along = if r.w == 0 {
                    r.y < f.rect.bottom()
                        && r.bottom() > f.rect.y
                        && ((r.x - f.rect.x).abs() < CLEAR || (r.x - f.rect.right()).abs() < CLEAR)
                } else {
                    r.x < f.rect.right()
                        && r.right() > f.rect.x
                        && ((r.y - f.rect.y).abs() < CLEAR || (r.y - f.rect.bottom()).abs() < CLEAR)
                };
                let mine = inside(&from.rect, &f.rect) || inside(&to.rect, &f.rect);
                if along || (!mine && gap(&r, &f.rect) < 0) {
                    faults.push(Fault::Through(i, "frame", j));
                }
            }
            for (what, j, c) in signs(d) {
                if gap(&r, &c) < CLEAR {
                    faults.push(Fault::Through(i, what, j));
                }
            }
            if r.w == 0 {
                tall.push(Piece {
                    line: i,
                    at: p.x,
                    from: r.y,
                    to: r.bottom(),
                });
            } else {
                flat.push(Piece {
                    line: i,
                    at: p.y,
                    from: r.x,
                    to: r.right(),
                });
            }
        }
        if !good {
            faults.push(Fault::Loose(i));
        }
    }

    let friends = |a: usize, b: usize| {
        let (Some(a), Some(b)) = (d.lines.get(a), d.lines.get(b)) else {
            return false;
        };
        a.trunk.is_some() && a.trunk == b.trunk
    };
    let mut told: BTreeSet<(usize, usize)> = BTreeSet::new();
    for pieces in [&mut flat, &mut tall] {
        pieces.sort_by_key(|p| (p.at, p.from, p.line));
        for (n, a) in pieces.iter().enumerate() {
            for b in pieces.iter().skip(n + 1).take_while(|b| b.at < a.at + LINES) {
                let pair = (a.line.min(b.line), a.line.max(b.line));
                if a.line != b.line
                    && a.from < b.to
                    && b.from < a.to
                    && !friends(a.line, b.line)
                    && told.insert(pair)
                {
                    faults.push(Fault::Together(pair.0, pair.1));
                }
            }
        }
    }
    // A line that ends or turns on another one looks as if it were joined.
    told.clear();
    for f in &flat {
        let start = tall.partition_point(|t| t.at < f.from);
        for t in tall.iter().skip(start).take_while(|t| t.at <= f.to) {
            let turn = t.at == f.from || t.at == f.to || t.from == f.at || t.to == f.at;
            let pair = (f.line.min(t.line), f.line.max(t.line));
            if f.line != t.line
                && turn
                && t.from <= f.at
                && t.to >= f.at
                && !friends(f.line, t.line)
                && told.insert(pair)
            {
                faults.push(Fault::Corner(pair.0, pair.1));
            }
        }
    }
    trunks(d, faults);
}

/// Lines of one trunk leave the same box, and end in a piece of their own.
fn trunks(d: &Drawing, faults: &mut Vec<Fault>) {
    let mut by: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
    for (i, l) in d.lines.iter().enumerate() {
        if let Some(t) = l.trunk {
            by.entry(t).or_default().push(i);
        }
    }
    for of in by.values() {
        let ends: Vec<(usize, usize, usize)> = of
            .iter()
            .filter_map(|i| d.lines.get(*i).map(|l| (*i, l.from, l.to)))
            .collect();
        let Some(&(first, a, b)) = ends.first() else {
            continue;
        };
        // The box they share: one end of the first line that all others have.
        let shared = [a, b]
            .into_iter()
            .find(|n| ends.iter().all(|e| e.1 == *n || e.2 == *n));
        let Some(shared) = shared else {
            let other = ends
                .iter()
                .find(|e| ![e.1, e.2].iter().any(|n| *n == a || *n == b))
                .or(ends.last());
            faults.push(Fault::Trunk(first, other.map_or(first, |e| e.0)));
            continue;
        };
        // Where each comes in at its own box: no two at the same point.
        let mut points: BTreeMap<Point, usize> = BTreeMap::new();
        for (i, from, _) in &ends {
            let Some(l) = d.lines.get(*i) else { continue };
            let end = if *from == shared {
                l.path.last()
            } else {
                l.path.first()
            };
            if let Some(p) = end
                && points.insert(*p, *i).is_some()
            {
                faults.push(Fault::NoOwn(*i));
            }
        }
    }
}

fn labels(d: &Drawing) -> impl Iterator<Item = (usize, Rect)> {
    d.lines
        .iter()
        .enumerate()
        .filter_map(|(i, l)| l.label.map(|r| (i, r)))
}

fn words(d: &Drawing, faults: &mut Vec<Fault>) {
    for (i, r) in labels(d) {
        // Each two only once.
        around(d, i, &r, i + 1, faults);
    }
}

/// Whether the words of this line can stand there.
pub fn fits(d: &Drawing, line: usize, r: &Rect) -> bool {
    let mut faults = Vec::new();
    around(d, line, r, 0, &mut faults);
    faults.is_empty()
}

/// What is wrong with the words of line `i` there. Words of other lines
/// count from line `first` on.
fn around(d: &Drawing, i: usize, r: &Rect, first: usize, faults: &mut Vec<Fault>) {
    let Some(own) = d.lines.get(i) else { return };
    // Its line goes right through it.
    let on = own.path.iter().zip(own.path.iter().skip(1)).any(|(p, q)| {
        let c = cover(*p, *q);
        let across = c.h == 0 && c.y > r.y + 2 && c.y < r.bottom() - 2 && c.x < r.x && c.right() > r.right();
        let down = c.w == 0 && c.x > r.x + 2 && c.x < r.right() - 2 && c.y < r.y && c.bottom() > r.bottom();
        across || down
    });
    if !on {
        faults.push(Fault::Adrift(i));
    }
    for (j, s) in labels(d).filter(|(j, _)| *j >= first && *j != i) {
        if gap(r, &s) < WORDS {
            faults.push(Fault::Covered(i, "the words of line", j));
        }
    }
    for (j, b) in d.nodes.iter().enumerate() {
        if gap(r, &b.rect) < WORDS - 1 {
            faults.push(Fault::Covered(i, "box", j));
        }
    }
    for (j, f) in d.frames.iter().enumerate() {
        let edge = gap(r, &f.rect) < WORDS && !inside(r, &f.rect);
        if edge || gap(r, &f.title) < WORDS {
            faults.push(Fault::Covered(i, "frame", j));
        }
    }
    for (what, j, c) in signs(d) {
        if gap(r, &c) < WORDS {
            faults.push(Fault::Covered(i, what, j));
        }
    }
    for (j, l) in d.lines.iter().enumerate().filter(|(j, _)| *j != i) {
        // Of a trunk's lines, only its own may come this way.
        if l.path
            .iter()
            .zip(l.path.iter().skip(1))
            .any(|(p, q)| gap(&cover(*p, *q), r) < WORDS)
        {
            faults.push(Fault::Covered(i, "line", j));
        }
    }
}
