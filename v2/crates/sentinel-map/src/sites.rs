//! The organization view: one box per site and the links between sites.
//!
//! Two layouts. Up to 16 sites stand **around** the main one, with straight
//! lines. More stand in **rows** below it and hang from shared trunk lines,
//! because a ring of 100 boxes cannot be read. Like the network map, it is
//! checked at the end; why nothing can overlap is told in
//! `v2/docs/dev/network-map.md`.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use serde::{Deserialize, Serialize};

use crate::drawing::{Point, Rect};

/// A site.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Site {
    /// Its id.
    pub id: i64,
    /// How many devices it has.
    pub devices: usize,
}

/// What is drawn.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sites {
    /// The sites.
    pub sites: Vec<Site>,
    /// Which of them are linked.
    pub links: Vec<(i64, i64)>,
    /// The sites with a line to the internet. Only that of the main one is
    /// drawn.
    pub internet: BTreeSet<i64>,
    /// The main one, when somebody chose it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub center: Option<i64>,
}

/// How the sites stand.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Shape {
    Around,
    /// In rows of this many.
    Rows(usize),
}

/// What the view remembers, so that sites stay where they are.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SitePlaces {
    /// The main site.
    pub main: i64,
    /// Somebody chose it.
    #[serde(default)]
    by_hand: bool,
    shape: Shape,
    /// How many sites there were when all of them got their places.
    laid: usize,
    /// The slot of every site that leads to the main one; around it, that
    /// of every site.
    slots: BTreeMap<i64, usize>,
    /// And of those that do not, in rows of their own.
    loose: BTreeMap<i64, usize>,
}

/// A site as a box.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SiteBox {
    /// Which one.
    pub site: i64,
    /// Where it is.
    pub rect: Rect,
    /// The site that it is reached through, one step closer to the main one.
    pub through: Option<i64>,
}

/// All links between two sites.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SiteLine {
    /// One site.
    pub a: i64,
    /// The other.
    pub b: i64,
    /// The way of the line. One that comes from a shared line begins there.
    pub path: Vec<Point>,
    /// The room for its words; in rows they are in the box.
    pub label: Option<Rect>,
}

/// The finished view.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SiteDrawing {
    /// Its size.
    pub width: i32,
    /// Its size.
    pub height: i32,
    /// The main site.
    pub main: Option<i64>,
    /// Sites stand in rows, and the words of links are in their boxes.
    pub rows: bool,
    /// The boxes are small, with room for two lines of words.
    pub small: bool,
    /// The boxes.
    pub boxes: Vec<SiteBox>,
    /// The internet.
    pub internet: Option<Rect>,
    /// The line to it.
    pub internet_path: Vec<Point>,
    /// The room for the words of that line.
    pub internet_label: Option<Rect>,
    /// Lines that several sites share.
    pub trunks: Vec<Vec<Point>>,
    /// The lines.
    pub lines: Vec<SiteLine>,
    /// Links that there was no room for.
    pub more: usize,
    /// Above the sites that no way to the main one was found for.
    pub not_linked: Option<Rect>,
    /// Only boxes: no view without a fault was found.
    pub plain: bool,
}

const PAD: i32 = 24;
/// What a screen shows without scrolling.
const SCREEN: (f64, f64) = (1300.0, 730.0);
const MAIN: (i32, i32) = (232, 62);
const LABEL: (i32, i32) = (126, 22);

/// Around the main site: five by five cells, the outer ones for sites.
const CELL: (i32, i32) = (270, 118);
const AROUND_BOX: (i32, i32) = (184, 62);
/// The order in which cells are taken: a few sites spread out well, and one
/// more moves nobody. The internet has the fourth from the top left.
const RING: [(i32, i32); 16] = [
    (0, 2),
    (4, 2),
    (2, 4),
    (0, 4),
    (4, 4),
    (0, 0),
    (4, 0),
    (1, 4),
    (3, 4),
    (0, 1),
    (4, 1),
    (0, 3),
    (4, 3),
    (1, 0),
    (3, 0),
    (2, 0),
];
const INTERNET: (i32, i32) = (132, 34);

/// From a shared line down to a box.
const DROP: i32 = 14;
/// Between two tracks of a channel, and between two lanes.
const TRACK: i32 = 8;
/// More lines than this beside the trunks could not be followed.
const MOST: usize = 40;
/// And than this from one site.
const MOST_OF_ONE: usize = 6;

/// How large boxes in rows are.
#[derive(Clone, Copy)]
struct Size {
    w: i32,
    h: i32,
    gap: i32,
}

impl Size {
    /// The least room below a row.
    fn below(self) -> i32 {
        if self.h < 60 { 14 } else { 18 }
    }
}

fn size(sites: usize) -> Size {
    if sites > 60 {
        Size {
            w: 126,
            h: 40,
            gap: 10,
        }
    } else {
        Size {
            w: 204,
            h: 62,
            gap: 14,
        }
    }
}

/// Draws the sites. `old` is what the last drawing remembered.
pub fn sites(net: &Sites, old: Option<&SitePlaces>) -> (SiteDrawing, Option<SitePlaces>) {
    let graph = Graph::of(net);
    let chosen = net
        .center
        .filter(|c| graph.next.get(c).is_some_and(|n| !n.is_empty()));
    let kept = old.filter(|o| !o.by_hand);
    let Some(main) = chosen.or_else(|| graph.main(kept)) else {
        return (SiteDrawing::default(), None);
    };
    let remember = |p: SitePlaces| SitePlaces {
        by_hand: chosen.is_some(),
        ..p
    };
    let tree = graph.tree(main);
    let internet = net.internet.contains(&main);
    if graph.ids.len() <= RING.len() + 1 {
        let kept = old.filter(|o| o.main == main && o.shape == Shape::Around);
        let tries = [kept, None];
        for kept in tries.iter().take(if kept.is_some() { 2 } else { 1 }) {
            let Some(places) = graph.around(&tree, *kept, internet) else {
                continue;
            };
            let d = ring(&graph, &tree, &places, internet);
            if check(net, &d).is_empty() {
                return (d, Some(remember(places)));
            }
        }
    }
    let places = graph.in_rows(&tree, old.filter(|o| o.main == main));
    let d = rows(&graph, &tree, &places, internet);
    if check(net, &d).is_empty() {
        return (d, Some(remember(places)));
    }
    (plain(&graph, main), Some(remember(places)))
}

/// The sites and their links, without doubles.
struct Graph {
    ids: Vec<i64>,
    devices: BTreeMap<i64, usize>,
    /// Pairs, the smaller id first.
    pairs: BTreeSet<(i64, i64)>,
    next: BTreeMap<i64, BTreeSet<i64>>,
}

/// How each site is reached from the main one.
struct Tree {
    main: i64,
    through: BTreeMap<i64, i64>,
}

impl Tree {
    fn linked(&self, site: i64) -> bool {
        site == self.main || self.through.contains_key(&site)
    }
}

impl Graph {
    fn of(net: &Sites) -> Self {
        let devices: BTreeMap<i64, usize> = net.sites.iter().map(|s| (s.id, s.devices)).collect();
        let pairs: BTreeSet<(i64, i64)> = net
            .links
            .iter()
            .filter(|(a, b)| a != b && devices.contains_key(a) && devices.contains_key(b))
            .map(|(a, b)| (*a.min(b), *a.max(b)))
            .collect();
        let mut next: BTreeMap<i64, BTreeSet<i64>> =
            devices.keys().map(|id| (*id, BTreeSet::new())).collect();
        for (a, b) in &pairs {
            next.entry(*a).or_default().insert(*b);
            next.entry(*b).or_default().insert(*a);
        }
        Self {
            ids: devices.keys().copied().collect(),
            devices,
            pairs,
            next,
        }
    }

    /// The site with the most links; it stays that while it has any.
    fn main(&self, old: Option<&SitePlaces>) -> Option<i64> {
        let links = |id: &i64| self.next.get(id).map_or(0, BTreeSet::len);
        let kept = old.map(|o| o.main).filter(|m| links(m) > 0);
        kept.or_else(|| {
            let key = |id: &i64| (links(id), self.devices.get(id).copied(), std::cmp::Reverse(*id));
            self.ids.iter().copied().max_by_key(key)
        })
    }

    fn tree(&self, main: i64) -> Tree {
        Tree {
            main,
            through: self.walk(main, &BTreeSet::new()),
        }
    }

    /// Every site that can be reached from one, and the site before it.
    fn walk(&self, from: i64, without: &BTreeSet<i64>) -> BTreeMap<i64, i64> {
        let mut through = BTreeMap::new();
        let mut todo = VecDeque::from([from]);
        while let Some(at) = todo.pop_front() {
            for n in self.next.get(&at).into_iter().flatten() {
                if *n != from && !without.contains(n) && !through.contains_key(n) {
                    through.insert(*n, at);
                    todo.push_back(*n);
                }
            }
        }
        through
    }

    /// Cells around the main site. `None` when there are too few.
    fn around(&self, tree: &Tree, old: Option<&SitePlaces>, internet: bool) -> Option<SitePlaces> {
        let cells = RING.len() - usize::from(internet);
        let mut slots: BTreeMap<i64, usize> = old.map(|o| o.slots.clone()).unwrap_or_default();
        slots.retain(|id, s| *id != tree.main && self.devices.contains_key(id) && *s < cells);
        let mut new: Vec<i64> = self.ids.clone();
        new.retain(|id| *id != tree.main && !slots.contains_key(id));
        // First those that hang from the main one, then what is behind them.
        new.sort_by_key(|id| (depth(tree, *id), *id));
        for id in new {
            let taken: BTreeSet<usize> = slots.values().copied().collect();
            let mut free = (0..cells).filter(|s| !taken.contains(s));
            let beside = tree
                .through
                .get(&id)
                .and_then(|t| slots.get(t))
                .and_then(|t| free.clone().find(|s| next_to(RING.get(*s), RING.get(*t))));
            slots.insert(id, beside.or_else(|| free.next())?);
        }
        Some(SitePlaces {
            main: tree.main,
            by_hand: false,
            shape: Shape::Around,
            laid: self.ids.len(),
            slots,
            loose: BTreeMap::new(),
        })
    }

    /// Slots in rows. Those of before stay, until there are twice as many
    /// sites or half.
    fn in_rows(&self, tree: &Tree, old: Option<&SitePlaces>) -> SitePlaces {
        let n = self.ids.len();
        let kept = old.and_then(|o| match o.shape {
            Shape::Rows(cols) if n <= o.laid * 2 && n * 2 >= o.laid && size(n).w == size(o.laid).w => {
                Some((cols, o))
            }
            _ => None,
        });
        let (cols, laid) = kept.map_or_else(|| (columns(n), n), |(cols, o)| (cols, o.laid));
        let stay = |of: &BTreeMap<i64, usize>, linked: bool| {
            let mut s = of.clone();
            s.retain(|id, _| *id != tree.main && self.devices.contains_key(id) && tree.linked(*id) == linked);
            s
        };
        let mut slots = kept.map(|(_, o)| stay(&o.slots, true)).unwrap_or_default();
        let mut loose = kept.map(|(_, o)| stay(&o.loose, false)).unwrap_or_default();

        let half = cols / 2;
        for group in self.groups(tree.main, &tree.through, &BTreeSet::new()) {
            seat(&group, &mut slots, half);
        }
        let mut seen: BTreeSet<i64> = tree.through.keys().copied().chain([tree.main]).collect();
        let mut rest: Vec<i64> = self.ids.iter().copied().filter(|id| !seen.contains(id)).collect();
        // The best linked first, so that the others stand beside it.
        rest.sort_by_key(|id| (std::cmp::Reverse(self.next.get(id).map_or(0, BTreeSet::len)), *id));
        for id in rest {
            if seen.contains(&id) {
                continue;
            }
            let through = self.walk(id, &seen);
            seen.insert(id);
            seen.extend(through.keys());
            let mut beside = through.iter().filter(|(_, t)| **t == id).map(|(c, _)| *c);
            let left = beside.next();
            let mut skip = BTreeSet::from([id]);
            let mut group: Vec<i64> = left.into_iter().chain([id]).collect();
            skip.extend(left);
            let mut others = self.groups(id, &through, &skip);
            if let Some(first) = others.first() {
                group.extend(first);
                others.remove(0);
            }
            seat(&group, &mut loose, half);
            for g in others {
                seat(&g, &mut loose, half);
            }
        }
        SitePlaces {
            main: tree.main,
            by_hand: false,
            shape: Shape::Rows(cols),
            laid,
            slots,
            loose,
        }
    }

    /// Sites that should stand beside each other, for every site that hangs
    /// from `from`: one of those behind it, itself, and another with what is
    /// behind that one.
    fn groups(&self, from: i64, through: &BTreeMap<i64, i64>, skip: &BTreeSet<i64>) -> Vec<Vec<i64>> {
        let mut behind: BTreeMap<i64, Vec<i64>> = BTreeMap::new();
        for (id, t) in through {
            behind.entry(*t).or_default().push(*id);
        }
        let mut out = Vec::new();
        let mut todo: VecDeque<i64> = behind.get(&from).into_iter().flatten().copied().collect();
        let mut done = skip.clone();
        while let Some(id) = todo.pop_front() {
            if done.contains(&id) {
                todo.extend(
                    behind
                        .get(&id)
                        .into_iter()
                        .flatten()
                        .filter(|b| !done.contains(b)),
                );
                continue;
            }
            done.insert(id);
            let mut group = VecDeque::from([id]);
            let mut at = id;
            while let Some(n) = behind
                .get(&at)
                .and_then(|b| b.iter().find(|x| !done.contains(x)))
                .copied()
            {
                group.push_back(n);
                done.insert(n);
                at = n;
            }
            if let Some(n) = behind.get(&id).and_then(|b| b.iter().find(|x| !done.contains(x))) {
                group.push_front(*n);
                done.insert(*n);
            }
            for m in &group {
                todo.extend(behind.get(m).into_iter().flatten().filter(|b| !done.contains(b)));
            }
            out.push(group.into());
        }
        out
    }
}

fn depth(tree: &Tree, mut id: i64) -> usize {
    let mut n = 0;
    while let Some(t) = tree.through.get(&id) {
        id = *t;
        n += 1;
    }
    if id == tree.main { n } else { usize::MAX }
}

fn next_to(a: Option<&(i32, i32)>, b: Option<&(i32, i32)>) -> bool {
    a.zip(b)
        .is_some_and(|(a, b)| (a.0 - b.0).abs() + (a.1 - b.1).abs() == 1)
}

/// Slots for those of a group that have none yet, in halves of rows: beside
/// one that has a slot, else where all of them fit, else one by one.
fn seat(group: &[i64], slots: &mut BTreeMap<i64, usize>, half: usize) {
    let new: Vec<i64> = group
        .iter()
        .copied()
        .filter(|id| !slots.contains_key(id))
        .collect();
    let mut taken: BTreeSet<usize> = slots.values().copied().collect();
    if new.len() == group.len() {
        let n = group.len();
        if n <= half {
            let fits = |s: &usize| s % half + n <= half && (*s..s + n).all(|x| !taken.contains(&x));
            if let Some(first) = (0..).find(fits) {
                slots.extend(group.iter().copied().zip(first..));
                return;
            }
        }
    }
    for id in new {
        let at = group.iter().position(|g| *g == id);
        let near = at.and_then(|i| {
            let left = i
                .checked_sub(1)
                .and_then(|i| group.get(i))
                .and_then(|g| slots.get(g));
            let right = group.get(i + 1).and_then(|g| slots.get(g));
            let after = left.map(|s| s + 1).filter(|s| s % half != 0);
            let before = right.and_then(|s| (s % half != 0).then(|| s - 1));
            [after, before].into_iter().flatten().find(|s| !taken.contains(s))
        });
        let Some(s) = near.or_else(|| (0..).find(|s| !taken.contains(s))) else {
            return;
        };
        slots.insert(id, s);
        taken.insert(s);
    }
}

/// How many stand in a row, so that all of them are as large as possible.
fn columns(sites: usize) -> usize {
    let s = size(sites);
    let scale = |cols: usize| {
        // The main one stands above them.
        let rows = as_i32(sites.saturating_sub(1).div_ceil(cols));
        let cols = as_i32(cols);
        let w = f64::from(2 * PAD + cols * (s.w + s.gap) + 40);
        let h = f64::from(2 * PAD + MAIN.1 + 24 + rows * (s.h + DROP + s.below()));
        (SCREEN.0 / w).min(SCREEN.1 / h)
    };
    (4..=30)
        .step_by(2)
        .max_by(|a, b| scale(*a).total_cmp(&scale(*b)).then(b.cmp(a)))
        .unwrap_or(8)
}

fn as_i32(n: usize) -> i32 {
    i32::try_from(n).unwrap_or(i32::MAX)
}

fn at(x: i32, y: i32) -> Point {
    Point { x, y }
}

fn middle(r: &Rect) -> Point {
    at(r.center(), r.y + r.h / 2)
}

fn around_point(p: Point, (w, h): (i32, i32)) -> Rect {
    Rect::new(p.x - w / 2, p.y - h / 2, w, h)
}

fn ring(graph: &Graph, tree: &Tree, places: &SitePlaces, internet: bool) -> SiteDrawing {
    let cell = |c: (i32, i32)| at(c.0 * CELL.0, c.1 * CELL.1);
    let mut d = SiteDrawing {
        main: Some(tree.main),
        ..SiteDrawing::default()
    };
    let mut put = |site: i64, rect: Rect| {
        d.boxes.push(SiteBox {
            site,
            rect,
            through: tree.through.get(&site).copied(),
        });
    };
    put(tree.main, around_point(cell((2, 2)), MAIN));
    for (id, s) in &places.slots {
        if let Some(c) = RING.get(*s) {
            put(*id, around_point(cell(*c), AROUND_BOX));
        }
    }
    let rects: BTreeMap<i64, Rect> = d.boxes.iter().map(|b| (b.site, b.rect)).collect();
    for (a, b) in &graph.pairs {
        let (Some(ra), Some(rb)) = (rects.get(a), rects.get(b)) else {
            continue;
        };
        let path = between(ra, rb);
        let label = (*a == tree.main || *b == tree.main).then(|| label_on(&path));
        d.lines.push(SiteLine {
            a: *a,
            b: *b,
            path,
            label,
        });
    }
    if internet {
        let r = around_point(cell((2, 0)), INTERNET);
        if let Some(main) = rects.get(&tree.main) {
            d.internet_path = between(&r, main);
            d.internet_label = Some(label_on(&d.internet_path));
        }
        d.internet = Some(r);
    }
    finish(&mut d);
    d
}

/// A straight line from the edge of one box to that of another.
fn between(a: &Rect, b: &Rect) -> Vec<Point> {
    let (p, q) = (middle(a), middle(b));
    vec![leave(a, p, q), leave(b, q, p)]
}

/// Where the line from the middle of a box to somewhere outside leaves it.
fn leave(r: &Rect, from: Point, to: Point) -> Point {
    let (dx, dy) = (f64::from(to.x - from.x), f64::from(to.y - from.y));
    let part = |half: i32, d: f64| {
        if d == 0.0 {
            f64::INFINITY
        } else {
            f64::from(half) / d.abs()
        }
    };
    let t = part(r.w / 2, dx).min(part(r.h / 2, dy)).min(1.0);
    #[allow(clippy::cast_possible_truncation)]
    at(from.x + (dx * t).round() as i32, from.y + (dy * t).round() as i32)
}

fn label_on(path: &[Point]) -> Rect {
    let (p, q) = (path.first().copied(), path.last().copied());
    let (p, q) = (p.unwrap_or(at(0, 0)), q.unwrap_or(at(0, 0)));
    around_point(at(i32::midpoint(p.x, q.x), i32::midpoint(p.y, q.y)), LABEL)
}

/// Moves everything to the corner, and measures it.
fn finish(d: &mut SiteDrawing) {
    let points = |d: &SiteDrawing| -> Vec<Point> {
        let paths = d
            .lines
            .iter()
            .map(|l| &l.path)
            .chain(&d.trunks)
            .chain([&d.internet_path]);
        let rects = d
            .boxes
            .iter()
            .map(|b| b.rect)
            .chain(d.internet)
            .chain(d.not_linked);
        let labels = d.lines.iter().filter_map(|l| l.label).chain(d.internet_label);
        paths
            .flatten()
            .copied()
            .chain(
                rects
                    .chain(labels)
                    .flat_map(|r| [at(r.x, r.y), at(r.right(), r.bottom())]),
            )
            .collect()
    };
    let all = points(d);
    let (dx, dy) = (
        PAD - all.iter().map(|p| p.x).min().unwrap_or(0),
        PAD - all.iter().map(|p| p.y).min().unwrap_or(0),
    );
    let push = |p: &mut Point| {
        p.x += dx;
        p.y += dy;
    };
    let push_rect = |r: &mut Rect| {
        r.x += dx;
        r.y += dy;
    };
    let paths = d.lines.iter_mut().map(|l| &mut l.path);
    paths
        .chain(&mut d.trunks)
        .chain([&mut d.internet_path])
        .flatten()
        .for_each(push);
    d.lines
        .iter_mut()
        .filter_map(|l| l.label.as_mut())
        .for_each(push_rect);
    d.boxes.iter_mut().map(|b| &mut b.rect).for_each(push_rect);
    [&mut d.internet, &mut d.internet_label, &mut d.not_linked]
        .into_iter()
        .flatten()
        .for_each(push_rect);
    d.width = all.iter().map(|p| p.x + dx).max().unwrap_or(0) + PAD;
    d.height = all.iter().map(|p| p.y + dy).max().unwrap_or(0) + PAD;
}

/// A line that no trunk and no neighbor carries.
struct Extra {
    a: i64,
    b: i64,
    /// Where it leaves each box, as (row, x).
    ends: [(usize, i32); 2],
    /// The lane that it changes rows in.
    lane: i32,
}

fn rows(graph: &Graph, tree: &Tree, places: &SitePlaces, internet: bool) -> SiteDrawing {
    let cols = match places.shape {
        Shape::Rows(cols) => cols,
        Shape::Around => columns(graph.ids.len()),
    };
    let s = size(places.laid.max(1));
    let half = cols / 2;
    // The rows of those without a way to the main site come last.
    let first_loose = places.slots.values().max().map_or(0, |m| m / cols + 1);
    let spots: BTreeMap<i64, usize> = places
        .slots
        .iter()
        .map(|(id, x)| (*id, *x))
        .chain(places.loose.iter().map(|(id, x)| (*id, x + first_loose * cols)))
        .collect();
    let row = |id: &i64| spots.get(id).map(|x| x / cols);
    let count = spots.values().max().map_or(0, |m| m / cols + 1);

    let mut d = SiteDrawing {
        main: Some(tree.main),
        rows: true,
        small: s.h < 60,
        ..SiteDrawing::default()
    };
    // Which lines need a way of their own.
    let mut free: Vec<(i64, i64)> = Vec::new();
    for (a, b) in &graph.pairs {
        if *a == tree.main || *b == tree.main {
            continue;
        }
        let beside = spots
            .get(a)
            .zip(spots.get(b))
            .is_some_and(|(x, y)| x.abs_diff(*y) == 1 && x.max(y) % half != 0);
        if !beside {
            free.push((*a, *b));
        }
    }
    // A way that some site is reached by goes before a second one.
    free.sort_by_key(|(a, b)| {
        let needed = tree.through.get(a) == Some(b) || tree.through.get(b) == Some(a);
        (!needed, *a, *b)
    });
    let all = free.len();
    let mut of: BTreeMap<i64, usize> = BTreeMap::new();
    free.retain(|(a, b)| {
        let fits = [a, b]
            .iter()
            .all(|id| of.get(id).copied().unwrap_or(0) < MOST_OF_ONE);
        for id in [a, b] {
            *of.entry(*id).or_default() += usize::from(fits);
        }
        fits
    });
    free.truncate(MOST);
    d.more = all - free.len();
    let lanes = free.iter().filter(|(a, b)| row(a) != row(b)).count();
    let side = 20 + as_i32(lanes.div_ceil(2)) * TRACK;

    // Every x.
    let step = s.w + s.gap;
    let width = |n: usize| as_i32(n) * step - s.gap;
    let center = width(half) + side;
    let left = |slot: usize| {
        let col = slot % cols;
        if col < half {
            as_i32(col) * step
        } else {
            center + side + as_i32(col - half) * step
        }
    };
    let mut ports: BTreeMap<i64, Vec<usize>> = BTreeMap::new();
    for (i, (a, b)) in free.iter().enumerate() {
        ports.entry(*a).or_default().push(i);
        ports.entry(*b).or_default().push(i);
    }
    let port = |id: i64, line: usize| {
        let all = ports.get(&id)?;
        let i = as_i32(all.iter().position(|l| *l == line)?) + 1;
        let slot = *spots.get(&id)?;
        // Never where the line from the trunk would be, one row further down.
        Some((slot / cols, left(slot) + s.w * i / (as_i32(all.len()) + 1)))
    };
    let mut lane = 0;
    let extras: Vec<Extra> = free
        .iter()
        .enumerate()
        .filter_map(|(i, (a, b))| {
            let ends = [port(*a, i)?, port(*b, i)?];
            let mut x = 0;
            if ends[0].0 != ends[1].0 {
                let n = lane / 2 * TRACK + 12;
                x = if lane % 2 == 0 { center - n } else { center + n };
                lane += 1;
            }
            Some(Extra {
                a: *a,
                b: *b,
                ends,
                lane: x,
            })
        })
        .collect();

    // In the space below each row, lines that would meet get tracks of
    // their own.
    let mut tracks: BTreeMap<(usize, usize), i32> = BTreeMap::new();
    let mut depths: Vec<i32> = Vec::new();
    for r in 0..count {
        let mut spans: Vec<(i32, i32, usize)> = Vec::new();
        for (i, e) in extras.iter().enumerate() {
            let [(ra, xa), (rb, xb)] = e.ends;
            if ra == rb && ra == r {
                spans.push((xa.min(xb), xa.max(xb), i));
            } else if ra != rb {
                for (at, x) in e.ends {
                    if at == r {
                        spans.push((x.min(e.lane), x.max(e.lane), i));
                    }
                }
            }
        }
        spans.sort_unstable();
        let mut ends: Vec<i32> = Vec::new();
        for (from, to, i) in spans {
            let t = ends.iter().position(|e| *e + 4 < from).unwrap_or(ends.len());
            if t == ends.len() {
                ends.push(to);
            } else if let Some(e) = ends.get_mut(t) {
                *e = to;
            }
            tracks.insert((r, i), as_i32(t));
        }
        depths.push(as_i32(ends.len()) * TRACK);
    }

    // Rows stand further apart when that fills the screen better.
    let wide = f64::from(2 * (center + PAD));
    let high = 2 * PAD + MAIN.1 + 24 + as_i32(count) * (s.h + DROP + s.below()) + depths.iter().sum::<i32>();
    #[allow(clippy::cast_possible_truncation)]
    let free_height = (wide * SCREEN.1 / SCREEN.0) as i32 - high;
    let apart = (free_height / as_i32(count.max(1))).clamp(0, 40);

    // Every y: that of the shared line above each row.
    let mut tops: Vec<i32> = Vec::new();
    let mut y = MAIN.1 + 24;
    for (r, depth) in depths.iter().enumerate() {
        if r == first_loose && !places.loose.is_empty() {
            d.not_linked = Some(Rect::new(0, y + 8, 260, 20));
            y += 28;
        }
        tops.push(y);
        y += DROP + s.h + depth + s.below() + apart;
    }
    let top = |r: usize| tops.get(r).copied().unwrap_or(0);
    let track = |r: usize, i: usize| {
        let t = tracks.get(&(r, i)).copied().unwrap_or(0);
        top(r) + DROP + s.h + TRACK + t * TRACK
    };

    let main = Rect::new(center - MAIN.0 / 2, 0, MAIN.0, MAIN.1);
    d.boxes.push(SiteBox {
        site: tree.main,
        rect: main,
        through: None,
    });
    let mut rects: BTreeMap<i64, Rect> = BTreeMap::new();
    for (id, slot) in &spots {
        let rect = Rect::new(left(*slot), top(slot / cols) + DROP, s.w, s.h);
        rects.insert(*id, rect);
        d.boxes.push(SiteBox {
            site: *id,
            rect,
            through: tree.through.get(id).copied(),
        });
    }

    // From the shared lines, and to the neighbors.
    let mut hang: BTreeMap<usize, (i32, i32)> = BTreeMap::new();
    let drawn: BTreeSet<(i64, i64)> = free.iter().copied().collect();
    for (a, b) in &graph.pairs {
        let one = if *a == tree.main {
            Some(b)
        } else {
            (*b == tree.main).then_some(a)
        };
        let path = if let Some((r, rect)) = one.and_then(|id| row(id).zip(rects.get(id))) {
            let x = rect.center();
            let span = hang.entry(r).or_insert((center, center));
            *span = (span.0.min(x), span.1.max(x));
            vec![at(x, top(r)), at(x, rect.y)]
        } else {
            let Some((ra, rb)) = rects.get(a).zip(rects.get(b)) else {
                continue;
            };
            let beside = ra.y == rb.y && (ra.x - rb.x).abs() == step && !drawn.contains(&(*a, *b));
            if !beside {
                continue;
            }
            let (l, r) = if ra.x < rb.x { (ra, rb) } else { (rb, ra) };
            vec![at(l.right(), middle(l).y), at(r.x, middle(r).y)]
        };
        d.lines.push(SiteLine {
            a: *a,
            b: *b,
            path,
            label: None,
        });
    }
    if let Some(last) = hang.keys().max() {
        d.trunks
            .push(vec![at(center, main.bottom()), at(center, top(*last))]);
    }
    for (r, (from, to)) in hang {
        d.trunks.push(vec![at(from, top(r)), at(to, top(r))]);
    }
    for (i, e) in extras.iter().enumerate() {
        let [(ra, xa), (rb, xb)] = e.ends;
        let down = |r: usize, x: i32| [at(x, top(r) + DROP + s.h), at(x, track(r, i))];
        let mut path = down(ra, xa).to_vec();
        if ra != rb {
            path.extend([at(e.lane, track(ra, i)), at(e.lane, track(rb, i))]);
        }
        path.extend(down(rb, xb).into_iter().rev());
        d.lines.push(SiteLine {
            a: e.a,
            b: e.b,
            path,
            label: None,
        });
    }
    d.lines.sort_by_key(|l| (l.a, l.b));
    if internet {
        let r = Rect::new(
            main.x - LABEL.0 - 32 - INTERNET.0,
            (MAIN.1 - INTERNET.1) / 2,
            INTERNET.0,
            INTERNET.1,
        );
        d.internet_path = vec![at(r.right(), MAIN.1 / 2), at(main.x, MAIN.1 / 2)];
        d.internet_label = Some(label_on(&d.internet_path));
        d.internet = Some(r);
    }
    finish(&mut d);
    d
}

/// A grid of boxes without lines: what is shown when something went wrong.
fn plain(graph: &Graph, main: i64) -> SiteDrawing {
    let cols = columns(graph.ids.len());
    let s = size(graph.ids.len());
    let mut d = SiteDrawing {
        main: Some(main),
        rows: true,
        small: s.h < 60,
        plain: true,
        ..SiteDrawing::default()
    };
    for (i, id) in graph.ids.iter().enumerate() {
        let (r, c) = (as_i32(i / cols), as_i32(i % cols));
        d.boxes.push(SiteBox {
            site: *id,
            rect: Rect::new(c * (s.w + s.gap), r * (s.h + s.gap), s.w, s.h),
            through: None,
        });
    }
    finish(&mut d);
    d
}

/// What is wrong with a drawing: something overlaps, is missing, or is there
/// that should not be.
pub fn check(net: &Sites, d: &SiteDrawing) -> Vec<String> {
    let mut wrong = Vec::new();
    let graph = Graph::of(net);
    let shown: Vec<i64> = d
        .boxes
        .iter()
        .map(|b| b.site)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    if shown != graph.ids || d.boxes.len() != graph.ids.len() {
        wrong.push("not every site has one box".to_owned());
    }
    if !d.plain {
        let drawn: BTreeSet<(i64, i64)> = d.lines.iter().map(|l| (l.a, l.b)).collect();
        if !drawn.is_subset(&graph.pairs)
            || drawn.len() != d.lines.len()
            || drawn.len() + d.more != graph.pairs.len()
        {
            wrong.push("not every link has one line".to_owned());
        }
        if d.internet.is_some() != d.main.is_some_and(|m| net.internet.contains(&m)) {
            wrong.push("the internet".to_owned());
        }
    }

    // Boxes and words stand apart.
    let mut solid: Vec<(String, Rect)> = d
        .boxes
        .iter()
        .map(|b| (format!("site {}", b.site), b.rect))
        .collect();
    solid.extend(d.internet.map(|r| ("internet".to_owned(), r)));
    solid.extend(d.not_linked.map(|r| ("caption".to_owned(), r)));
    let boxes = solid.len();
    solid.extend(d.internet_label.map(|r| ("words internet".to_owned(), r)));
    for l in &d.lines {
        solid.extend(l.label.map(|r| (format!("words {}-{}", l.a, l.b), r)));
    }
    let page = Rect::new(0, 0, d.width, d.height);
    for (i, (name, r)) in solid.iter().enumerate() {
        if r.x < page.x || r.y < page.y || r.right() > page.right() || r.bottom() > page.bottom() {
            wrong.push(format!("{name} is not on the page"));
        }
        for (other, o) in solid.iter().skip(i + 1) {
            if r.x < o.right() && o.x < r.right() && r.y < o.bottom() && o.y < r.bottom() {
                wrong.push(format!("{name} covers {other}"));
            }
        }
    }

    // Lines keep away from both, but for their own.
    struct Part {
        name: String,
        own: [i64; 2],
        ends: (Point, Point),
    }
    let part = |name: &str, own: [i64; 2], path: &[Point]| -> Vec<Part> {
        path.windows(2)
            .filter_map(|w| match w {
                [p, q] => Some(Part {
                    name: name.to_owned(),
                    own,
                    ends: (*p, *q),
                }),
                _ => None,
            })
            .collect()
    };
    let mut parts: Vec<Part> = Vec::new();
    let main = d.main.unwrap_or(0);
    for t in &d.trunks {
        parts.extend(part("trunk", [main, main], t));
    }
    for l in &d.lines {
        parts.extend(part(&format!("words {}-{}", l.a, l.b), [l.a, l.b], &l.path));
    }
    parts.extend(part("words internet", [main, main], &d.internet_path));
    for p in &parts {
        for (i, (name, r)) in solid.iter().enumerate() {
            let own = if i < boxes {
                p.own.iter().any(|o| *name == format!("site {o}"))
                    || (p.name == "words internet" && name == "internet")
            } else {
                *name == p.name
            };
            // The caption is above the rows; only lines from there pass it.
            if !own && passes(p.ends, r) {
                wrong.push(format!("line {} goes through {name}", p.name));
            }
        }
    }
    for (i, p) in parts.iter().enumerate() {
        for q in parts.iter().skip(i + 1).filter(|q| q.name != p.name) {
            if along(p.ends, q.ends) {
                wrong.push(format!("lines {} and {} lie on each other", p.name, q.name));
            }
            // Straight lines at any angle must not cross; at right angles
            // the eye can follow both.
            if !d.rows && cross(p.ends, q.ends) {
                wrong.push(format!("lines {} and {} cross", p.name, q.name));
            }
        }
    }
    wrong
}

/// Which side of a line a point is on.
fn side((a, b): (Point, Point), p: Point) -> i64 {
    let d = |x: i32, y: i32| i64::from(x) - i64::from(y);
    (d(b.x, a.x) * d(p.y, a.y) - d(b.y, a.y) * d(p.x, a.x)).signum()
}

fn cross(p: (Point, Point), q: (Point, Point)) -> bool {
    side(p, q.0) * side(p, q.1) < 0 && side(q, p.0) * side(q, p.1) < 0
}

/// Both lie on one straight line and share a part of it.
fn along(p: (Point, Point), q: (Point, Point)) -> bool {
    if side(p, q.0) != 0 || side(p, q.1) != 0 {
        return false;
    }
    let shared =
        |a: (i32, i32), b: (i32, i32)| a.1.max(a.0).min(b.1.max(b.0)) - a.0.min(a.1).max(b.0.min(b.1));
    let x = shared((p.0.x, p.1.x), (q.0.x, q.1.x));
    let y = shared((p.0.y, p.1.y), (q.0.y, q.1.y));
    x.max(y) > 0 && x.min(y) >= 0
}

/// The line comes into the rectangle, not only to its edge.
fn passes((p, q): (Point, Point), r: &Rect) -> bool {
    let inside = |a: Point| a.x > r.x && a.x < r.right() && a.y > r.y && a.y < r.bottom();
    if inside(p) || inside(q) {
        return true;
    }
    let corners = [
        at(r.x, r.y),
        at(r.right(), r.y),
        at(r.right(), r.bottom()),
        at(r.x, r.bottom()),
    ];
    cross((p, q), (corners[0], corners[2])) || cross((p, q), (corners[1], corners[3]))
}
