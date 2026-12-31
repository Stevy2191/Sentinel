//! From a plan to a drawing: which sites stand where, what every line may
//! use, and at the end the check that nothing went wrong.

use std::collections::{BTreeMap, BTreeSet};

use crate::check::{check, fits};
use crate::drawing::{Caption, Drawing, Frame, Grid, GridRow, Line, Node, Noted, Point, Rect, Sign, Zoned};
use crate::hand::{Applied, Put};
use crate::keep::{Area, LONE, Places, Slot};
use crate::network::{Network, Tier};
use crate::place::{Placed, Shape, place};
use crate::plan::{Ground, Join, Plan, survey};
use crate::route::{ACROSS, Bridge, Item, Owner, PAIR, Routed, Row, Spot, Trouble, WORDS, Wire, route};

/// Half a column, and the space between two boxes.
const HALF: i32 = 88;
const BETWEEN: i32 = 32;
/// The height of a box.
const BOX: i32 = 44;
/// Inside a frame, beside its boxes.
const MARGIN: i32 = 24;
/// The room for the name of a site, and the narrowest frame it fits in with
/// a line beside it.
const TITLE: (i32, i32) = (150, 16);
/// The name of a site can take two lines.
const TWO: i32 = 30;
const NARROWEST: i32 = 360;
/// Between two frames, and beside them; and when a line with words goes
/// straight from one to the next.
const APART: i32 = 40;
const ACROSS_APART: i32 = 112;
/// Beside the rows that all sites share, for their names.
const NAMES: i32 = 128;
/// What a screen shows without scrolling.
const SCREEN: (f64, f64) = (1400.0, 760.0);
/// More lines than this from one switch to the next row share a trunk.
const ALONE: usize = 3;

/// What someone can choose about a map.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Options {
    /// Switches below the same one, and with nothing below them, before the
    /// rest are folded.
    pub fold: usize,
}

impl Default for Options {
    fn default() -> Self {
        Self { fold: 12 }
    }
}

/// A drawing, and where everything stands in it. Hand the places in again
/// the next time, and nothing moves that does not have to.
pub type Laid = (Drawing, Places);

/// Draws a network. `old` is what the last drawing remembered, `now` the time
/// in unix seconds. When a drawing does not keep the promises, everything is
/// laid out again; and when that does not either, which no test has ever
/// seen, it is a plain grid of boxes without lines.
pub fn layout(network: &Network, old: Option<&Places>, options: Options, now: i64) -> Laid {
    let good = |l: &Laid| check(network, &l.0).is_empty();
    draw(network, old, options, now)
        .filter(good)
        .or_else(|| tidy(network, old, options).filter(good))
        .unwrap_or_else(|| (plain(network), old.cloned().unwrap_or_default()))
}

/// The same, with everything that people put somewhere by hand.
pub fn layout_by_hand(
    network: &Network,
    old: Option<&Places>,
    puts: &[Put],
    options: Options,
    now: i64,
) -> (Laid, Applied) {
    let mut old = old.cloned();
    let mut applied = Applied::default();
    if let Some(places) = &mut old {
        applied = places.apply(puts);
    }
    let mut laid = layout(network, old.as_ref(), options, now);
    // What was not on the map before has a place only now.
    let mut places = laid.1.clone();
    let late = places.apply(puts);
    if late.changed && !laid.0.plain {
        laid = layout(network, Some(&places), options, now);
    }
    applied.changed |= late.changed;
    applied.refused = late.refused;
    (laid, applied)
}

/// Lays everything out again, except for what somebody pinned, the notes and
/// the zones. `None` when no way was found for a line.
pub fn tidy(network: &Network, old: Option<&Places>, options: Options) -> Option<Laid> {
    lines(network, Places::fresh(network, options, old))
}

/// The drawing as it comes out, whatever is wrong with it. For tests; `None`
/// when no way was found for a line.
pub fn draw(network: &Network, old: Option<&Places>, options: Options, now: i64) -> Option<Laid> {
    let places = match old {
        Some(old) => old.update(network, options, now),
        None => Places::fresh(network, options, None),
    };
    lines(network, places)
}

fn lines(network: &Network, mut places: Places) -> Option<Laid> {
    let survey = survey(network, Some(places.hub));
    let (plan, of) = places.plan(network, &survey);
    let mut page = Page::of(&places, &of);
    for _ in 0..60 {
        match page.lines(&plan) {
            Ok(done) => {
                for (a, area) in places.areas.iter_mut().enumerate() {
                    area.wider = page.wider.get(&a).copied().unwrap_or(0);
                    area.across = done.across.contains(&a);
                }
                let mut all: BTreeMap<(usize, i32), i32> = page.heights;
                all.extend(done.heights);
                places.heights = all.into_iter().map(|((b, r), h)| (b, r, h)).collect();
                places.trunks.extend(done.trunks);
                return Some((done.drawing, places));
            }
            // Block numbers are frame numbers.
            Err(Trouble::Narrow(f)) => *page.wider.entry(f).or_default() += 24,
            Err(Trouble::Stuck) => return None,
        }
    }
    None
}

/// The boxes of an area as they are drawn.
#[derive(Debug, Clone, Default)]
struct Boxes {
    /// Cell, row, half column of its left edge.
    slots: Vec<(usize, usize, i32)>,
    units: i32,
    /// Every row, also those where nothing stands.
    rows: BTreeSet<usize>,
    /// The row above which it says that nothing is linked.
    not_linked: Option<usize>,
    /// Number, row, half column, half columns.
    notes: Vec<(i64, usize, i32, i32)>,
    /// Number, first and last row, half column, half columns.
    zones: Vec<(i64, usize, usize, i32, i32)>,
    /// How many rows there are for devices with links.
    own: usize,
}

impl Boxes {
    fn of(area: &Area, slots: impl Iterator<Item = (usize, Slot)>) -> Self {
        // Devices without links come right below the others.
        let own = area.rows.range(..LONE).next_back().map_or(0, |r| r + 1);
        let row = |r: i32| usize::try_from(if r >= LONE { own + r - LONE } else { r }).unwrap_or(0);
        let lone = area.rows.range(LONE..).next().map(|r| row(*r));
        Self {
            own: row(own),
            slots: slots.map(|(c, s)| (c, row(s.row), s.column)).collect(),
            units: area.units,
            rows: area.rows.iter().map(|r| row(*r)).collect(),
            not_linked: lone.filter(|_| own > 0),
            notes: area
                .notes
                .iter()
                .map(|n| (n.id, row(n.slot.row), n.slot.column, n.units))
                .collect(),
            zones: area
                .zones
                .iter()
                .map(|z| {
                    let last = row(z.slot.row + z.rows - 1);
                    (z.id, row(z.slot.row), last, z.slot.column, z.units)
                })
                .collect(),
        }
    }
}

/// Where the blocks stand.
#[derive(Clone)]
struct Page {
    placed: Vec<Boxes>,
    /// Frames next to each other, from the top down, as block numbers.
    bands: Vec<(usize, Vec<usize>)>,
    /// Room that turned out to be missing beside the boxes of a block.
    wider: BTreeMap<usize, i32>,
    /// Frames with a line straight into the one to their right.
    across: BTreeSet<usize>,
    /// The least room above a row, by band and row.
    heights: BTreeMap<(usize, i32), i32>,
    /// What [`Places::trunks`] says.
    trunks: BTreeSet<(i64, u8, bool)>,
}

/// Rows of a band that hold no boxes, for [`Page::heights`]. A row of boxes
/// is three times its number, and has the names above it right before.
const NAME: i32 = -1;
const EDGE: i32 = i32::MAX;

/// A block on the page.
struct Stand {
    block: usize,
    from: i32,
    to: i32,
    /// The left edge of its first half column.
    x: i32,
}

fn width(units: i32) -> i32 {
    (units * HALF - BETWEEN + 2 * MARGIN).max(NARROWEST)
}

fn rows(p: &Placed) -> BTreeSet<usize> {
    p.slots.iter().map(|s| s.1).collect()
}

/// A layout from nothing.
pub struct Arranged {
    pub placed: Vec<Placed>,
    /// Frames next to each other, from the top down, as block numbers.
    pub bands: Vec<Vec<usize>>,
}

const WIDE: [i32; 9] = [i32::MAX, 96, 64, 48, 32, 24, 16, 12, 8];
const COLUMNS: [usize; 8] = [12, 10, 8, 6, 5, 4, 3, 2];

fn shapes() -> impl Iterator<Item = Shape> {
    WIDE.into_iter()
        .flat_map(|wide| COLUMNS.into_iter().map(move |columns| Shape { columns, wide }))
}

/// How much smaller than life it is when all of it is on a screen.
fn scale((w, h): (f64, f64)) -> f64 {
    (w / SCREEN.0).max(h / SCREEN.1).max(1.0)
}

/// Tries several shapes and takes the one that is largest on a screen.
pub fn arrange(plan: &Plan) -> Arranged {
    let mut best: Option<(f64, Arranged)> = None;
    for shape in shapes() {
        let placed: Vec<Placed> = (0..plan.blocks.len()).map(|b| place(plan, b, shape)).collect();
        let frames: Vec<usize> = (0..placed.len())
            .filter(|b| plan.blocks[*b].ground != Ground::Shared)
            .collect();
        for n in 1..=frames.len().clamp(1, 16) {
            let bands = bands(plan, &placed, &frames, n);
            let scale = scale(size(&placed, &bands, plan));
            // Only a clear gain is worth taking rows apart.
            if best.as_ref().is_none_or(|b| scale < b.0 * 0.95) {
                let placed = placed.clone();
                best = Some((scale, Arranged { placed, bands }));
            }
        }
    }
    best.map_or(
        Arranged {
            placed: Vec::new(),
            bands: Vec::new(),
        },
        |b| b.1,
    )
}

/// Which frames stand next to each other when only that is new, around the
/// one in the middle: so many half columns and rows each block has.
pub fn deal(plan: &Plan, sizes: &[(i32, usize)]) -> Vec<Vec<usize>> {
    let placed: Vec<Placed> = sizes
        .iter()
        .map(|(units, rows)| Placed {
            slots: (0..*rows).map(|r| (0, r, 0)).collect(),
            units: *units,
            ..Placed::default()
        })
        .collect();
    let frames: Vec<usize> = (0..placed.len())
        .filter(|b| plan.blocks[*b].ground != Ground::Shared)
        .collect();
    let mut best: Option<(f64, Vec<Vec<usize>>)> = None;
    for n in 1..=frames.len().clamp(1, 16) {
        let bands = bands(plan, &placed, &frames, n);
        let scale = scale(size(&placed, &bands, plan));
        if best.as_ref().is_none_or(|b| scale < b.0 * 0.95) {
            best = Some((scale, bands));
        }
    }
    best.map(|b| b.1).unwrap_or_default()
}

/// The same for one block alone.
pub fn arrange_one(plan: &Plan, block: usize) -> Placed {
    let mut best: Option<(f64, Placed)> = None;
    for shape in shapes() {
        let p = place(plan, block, shape);
        let h = rows(&p).len() as i32 * (BOX + 40) + 110;
        let scale = scale((f64::from(width(p.units)), f64::from(h)));
        if best.as_ref().is_none_or(|b| scale < b.0 * 0.95) {
            best = Some((scale, p));
        }
    }
    best.map(|b| b.1).unwrap_or_default()
}

/// Which band a new frame joins, or a new one below all others. Sizes are in
/// half columns and rows.
pub fn beside_or_below(bands: &[Vec<(i32, i32)>], new: (i32, i32)) -> usize {
    let page = |at: usize| {
        let (mut w, mut h) = (0, 0);
        for b in 0..bands.len().max(at + 1) {
            let own = bands.get(b).into_iter().flatten();
            let all: Vec<_> = own.chain((b == at).then_some(&new)).collect();
            w = w.max(all.iter().map(|s| width(s.0) + APART).sum());
            h += all.iter().map(|s| s.1).max().unwrap_or(0) * (BOX + 40) + 70;
        }
        scale((f64::from(w), f64::from(h)))
    };
    let all = 0..=bands.len();
    all.rev()
        .min_by(|a, b| page(*a).total_cmp(&page(*b)))
        .unwrap_or(0)
}

impl Page {
    /// `of` says which place each cell is.
    fn of(places: &Places, of: &[(usize, usize)]) -> Self {
        let mut bands: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for (a, area) in places.areas.iter().enumerate() {
            if area.ground != Ground::Shared {
                bands.entry(area.band).or_default().push(a);
            }
        }
        let numbered = |f: fn(&Area) -> bool| {
            let all = places.areas.iter().enumerate();
            all.filter(move |(_, a)| f(a)).map(|(i, _)| i).collect()
        };
        Self {
            placed: places
                .areas
                .iter()
                .enumerate()
                .map(|(a, area)| {
                    let own = of.iter().enumerate().filter(|(_, o)| o.0 == a);
                    Boxes::of(area, own.map(|(c, o)| (c, area.places[o.1].slot)))
                })
                .collect(),
            bands: bands.into_iter().collect(),
            wider: places
                .areas
                .iter()
                .enumerate()
                .map(|(a, area)| (a, area.wider))
                .collect(),
            across: numbered(|a| a.across),
            trunks: places.trunks.clone(),
            heights: places.heights.iter().map(|(b, r, h)| ((*b, *r), *h)).collect(),
        }
    }

    /// The frames of a band next to each other, from `x`.
    fn stand(&self, blocks: &[usize]) -> (Vec<Stand>, i32) {
        let (mut x, mut end) = (0, 0);
        let mut out = Vec::new();
        for b in blocks {
            let Some(p) = self.placed.get(*b) else { continue };
            let extra = self.wider.get(b).copied().unwrap_or(0);
            let w = width(p.units);
            let inner = p.units * HALF - BETWEEN;
            let left = ((w - inner) / 2 + 7) / 8 * 8;
            out.push(Stand {
                block: *b,
                from: x,
                to: x + w + extra,
                x: x + left,
            });
            end = x + w + extra;
            x = end
                + if self.across.contains(b) {
                    ACROSS_APART
                } else {
                    APART
                };
        }
        (out, end)
    }

    fn lines(&self, plan: &Plan) -> Result<Finished, Trouble> {
        let shared = (0..plan.blocks.len()).find(|b| plan.blocks[*b].ground == Ground::Shared);
        let bands: Vec<(usize, (Vec<Stand>, i32))> =
            self.bands.iter().map(|(n, b)| (*n, self.stand(b))).collect();
        let top = shared.map(|b| self.stand(&[b]));
        let names = if top.is_some() { NAMES } else { 0 };
        let widest = bands
            .iter()
            .map(|b| b.1.1)
            .max()
            .unwrap_or(0)
            .max(top.as_ref().map_or(0, |t| t.1));
        // The site in the middle, if there is one: its band, how wide that is,
        // and where in it the middle of the site is. It gets some empty room on
        // its shorter side for it, as long as all of it is still life-size.
        let center = bands.iter().find_map(|(n, (stands, w))| {
            let s = stands.iter().find(|s| Some(s.block) == plan.center)?;
            Some((*n, *w, (s.from + s.to) / 2))
        });
        let widest = center.map_or(widest, |(_, w, at)| {
            widest.max((2 * at.max(w - at)).min(SCREEN.0 as i32))
        });
        // Everything is in the middle of the page, on the lattice. The
        // shared rows need room for their names on the left.
        let middle = |w: i32| (widest - w) / 2 / 8 * 8;
        let left = APART.max(top.as_ref().map_or(0, |t| names - middle(t.1)));

        let within = |x: i32, w: i32| x.clamp(0, (widest - w).max(0)).div_euclid(8) * 8;
        let from = |n: usize, w: i32| match center {
            Some((c, _, at)) if c == n => within(widest / 2 - at, w),
            _ => middle(w),
        };
        // What all share stands above it.
        let above = |w: i32| center.map_or(middle(w), |(n, all, at)| within(from(n, all) + at - w / 2, w));

        let mut stack = Stack::default();
        if let Some((stands, w)) = &top {
            stack.shared(plan, self, stands, left + above(*w));
        }
        for (n, (stands, w)) in &bands {
            stack.number = *n;
            stack.band(plan, self, stands, left + from(*n, *w));
        }
        let (wires, bridges, kinds, trunks) = connect(plan, &stack, &self.trunks);
        let block = |c: usize| plan.cells[c].block;
        let mut across: BTreeSet<usize> = bridges
            .iter()
            .filter(|b| block(b.left) != block(b.right))
            .map(|b| block(b.left))
            .collect();
        // Gaps get their width once. A line that goes straight later has its
        // words only if there happens to be room.
        if !self.heights.is_empty() {
            across.clone_from(&self.across);
        }
        across.extend(&self.across);
        if across != self.across {
            return Self {
                across,
                ..self.clone()
            }
            .lines(plan);
        }
        let ways = route(&stack.rows, &stack.spots, &wires, &bridges)?;
        let mut drawing = stack.drawing(plan, &wires, &bridges, &kinds, &ways, left + widest + APART);
        name_lines(plan, &mut drawing);
        widen_titles(&mut drawing);
        let heights = stack
            .keys
            .iter()
            .copied()
            .zip(ways.above.iter().copied())
            .collect();
        Ok(Finished {
            drawing,
            heights,
            across,
            trunks,
        })
    }
}

/// The name of a site gets all the room there is, up to the first line that
/// comes into its frame. A line that is new takes some of it away again, and
/// nothing moves.
fn widen_titles(d: &mut Drawing) {
    for f in &mut d.frames {
        let t = f.title;
        let mut end = f.rect.right() - 12;
        let mut stop = |x: i32, y: (i32, i32)| {
            if x > t.x && y.0 < t.bottom() + 4 && y.1 > t.y - 4 {
                end = end.min(x - 12);
            }
        };
        for l in &d.lines {
            for (p, q) in l.path.iter().zip(l.path.iter().skip(1)) {
                stop(p.x.min(q.x), (p.y.min(q.y), p.y.max(q.y)));
            }
            if let Some(r) = l.label {
                stop(r.x, (r.y, r.bottom()));
            }
        }
        f.title.w = t.w.max(end - t.x);
    }
}

/// Room for the names of lines that have none above their box: anywhere on
/// the line where nothing else is, on its longest part first.
fn name_lines(plan: &Plan, d: &mut Drawing) {
    let named: BTreeSet<i64> = plan
        .joins
        .iter()
        .filter(|j| j.named)
        .flat_map(|j| j.links.iter().copied())
        .collect();
    for i in 0..d.lines.len() {
        let line = &d.lines[i];
        if line.label.is_some() || !line.links.iter().any(|l| named.contains(l)) {
            continue;
        }
        let mut parts: Vec<(Point, Point)> = line
            .path
            .iter()
            .copied()
            .zip(line.path.iter().skip(1).copied())
            .collect();
        let long = |(p, q): &(Point, Point)| (p.x - q.x).abs() + (p.y - q.y).abs();
        parts.sort_by_key(|p| -long(p));
        let spot = parts.iter().find_map(|part| {
            let (p, q) = *part;
            let far = long(part) / 2;
            // From the middle outward.
            let steps = (0..=far / STEP).flat_map(|n| [n * STEP, -n * STEP]);
            steps
                .map(|s| {
                    let (dx, dy) = if p.y == q.y { (s, 0) } else { (0, s) };
                    let (x, y) = (i32::midpoint(p.x, q.x) + dx, i32::midpoint(p.y, q.y) + dy);
                    Rect::new(x - WORDS.0 / 2, y - WORDS.1 / 2, WORDS.0, WORDS.1)
                })
                .find(|r| r.x >= 0 && r.right() <= d.width && fits(d, i, r))
        });
        d.lines[i].label = spot;
    }
}

/// The others around the one in the middle: what it is linked to first, so
/// that this comes nearest, and as much on one side as on the other.
fn around(plan: &Plan, placed: &[Placed], frames: &[usize], n: usize, center: usize) -> Vec<Vec<usize>> {
    let wide = |b: usize| width(placed[b].units) + APART;
    let linked: BTreeSet<usize> = plan
        .joins
        .iter()
        .map(|j| (plan.cells[j.a].block, plan.cells[j.b].block))
        .filter_map(|(a, b)| {
            if a == center {
                Some(b)
            } else {
                (b == center).then_some(a)
            }
        })
        .collect();
    let mut others: Vec<usize> = frames.iter().copied().filter(|b| *b != center).collect();
    others.sort_by_key(|b| !linked.contains(b));
    let sum: i32 = frames.iter().map(|b| wide(*b)).sum();
    let widest = frames.iter().map(|b| wide(*b)).max().unwrap_or(0);
    let most = (sum / i32::try_from(n).unwrap_or(1)).max(widest);
    let middle = n / 2;
    // By band: what is to the left of its middle, and to the right.
    let mut sides = vec![[Vec::new(), Vec::new()]; n];
    let mut widths = vec![[0, 0]; n];
    let own = |r: usize| if r == middle { wide(center) } else { 0 };
    // The band in the middle first, then those next to it.
    let mut rows: Vec<usize> = (0..n).collect();
    rows.sort_by_key(|r| (r.abs_diff(middle), std::cmp::Reverse(*r)));
    for b in others {
        let total = |r: usize| own(r) + widths[r][0] + widths[r][1];
        let row = rows
            .iter()
            .copied()
            .find(|r| total(*r) + wide(b) <= most)
            .or_else(|| rows.iter().copied().min_by_key(|r| total(*r)));
        let Some(r) = row else { continue };
        let side = usize::from(widths[r][1] < widths[r][0]);
        widths[r][side] += wide(b);
        sides[r][side].push(b);
    }
    sides
        .into_iter()
        .enumerate()
        .map(|(r, [mut left, right])| {
            left.reverse();
            left.extend((r == middle).then_some(center));
            left.extend(right);
            left
        })
        .filter(|b| !b.is_empty())
        .collect()
}

/// Deals the frames out over so many bands.
fn bands(plan: &Plan, placed: &[Placed], frames: &[usize], n: usize) -> Vec<Vec<usize>> {
    if let Some(center) = plan.center {
        // As many above it as below.
        return around(plan, placed, frames, n - (n + 1) % 2, center);
    }
    let mut order = frames.to_vec();
    order.sort_by_key(|b| !plan.blocks[*b].main);
    let sum: i32 = order.iter().map(|b| width(placed[*b].units) + APART).sum();
    let widest = order
        .iter()
        .map(|b| width(placed[*b].units) + APART)
        .max()
        .unwrap_or(0);
    let most = (sum / i32::try_from(n).unwrap_or(1)).max(widest);
    let mut out: Vec<(i32, Vec<usize>)> = Vec::new();
    for b in order {
        let w = width(placed[b].units) + APART;
        match out.last_mut() {
            Some((sum, band)) if *sum + w <= most => {
                *sum += w;
                band.push(b);
            }
            _ => out.push((w, vec![b])),
        }
    }
    let mut out: Vec<Vec<usize>> = out.into_iter().map(|b| b.1).collect();
    // The main site in the middle, below what it shares with the others.
    if let [band] = out.as_mut_slice()
        && band.len() > 2
        && plan.blocks.iter().any(|b| b.ground == Ground::Shared)
        && band.first().is_some_and(|b| plan.blocks[*b].main)
    {
        let main = band.remove(0);
        band.insert(band.len() / 2, main);
    }
    out
}

/// About how large a page gets.
fn size(placed: &[Placed], bands: &[Vec<usize>], plan: &Plan) -> (f64, f64) {
    let mut w = 0;
    let mut h = 40;
    let each = BOX + 40;
    for (b, p) in placed.iter().enumerate() {
        if plan.blocks[b].ground == Ground::Shared {
            w = w.max(width(p.units));
            h += rows(p).len() as i32 * (each + 20);
        }
    }
    for band in bands {
        w = w.max(band.iter().map(|b| width(placed[*b].units) + APART).sum());
        let used: BTreeSet<usize> = band.iter().flat_map(|b| rows(&placed[*b])).collect();
        h += used.len() as i32 * each + 70;
    }
    (f64::from(w), f64::from(h))
}

/// A drawing, and what is worth remembering of it.
struct Finished {
    drawing: Drawing,
    /// How high the space above each of its rows is.
    heights: Vec<((usize, i32), i32)>,
    /// The frames with a line straight into the next.
    across: BTreeSet<usize>,
    trunks: BTreeSet<(i64, u8, bool)>,
}

/// The slots of a block.
struct Slots {
    block: usize,
    /// Its first half column, and how many there are.
    x: i32,
    units: i32,
    /// The number of each row, and the row of the page.
    rows: Vec<(usize, usize)>,
}

/// The rows of the page from the top down, and where everything is in them.
#[derive(Default)]
struct Stack {
    rows: Vec<Row>,
    spots: BTreeMap<usize, Spot>,
    /// Frames: block, from, to, first and last row.
    frames: Vec<(usize, i32, i32, usize, usize)>,
    captions: Vec<(Caption, i32, i32, usize)>,
    /// Number, from, to, row.
    notes: Vec<(i64, i32, i32, usize)>,
    /// Number, from, to, the row of its name and its last row.
    zones: Vec<(i64, i32, i32, usize, usize)>,
    grids: Vec<Slots>,
    /// The band that is being built, and what each row is called.
    number: usize,
    keys: Vec<(usize, i32)>,
}

impl Stack {
    fn push(&mut self, page: &Page, key: i32, row: Row) {
        let key = (self.number, key);
        self.keys.push(key);
        self.rows.push(Row {
            kept: page.heights.get(&key).copied().unwrap_or(0),
            ..row
        });
    }

    /// The rows of these blocks, which stand next to each other.
    fn boxes(&mut self, plan: &Plan, page: &Page, stands: &[Stand], x: i32, title: Option<usize>) {
        let mut used: BTreeMap<usize, usize> = BTreeMap::new();
        let mut apart: BTreeSet<usize> = BTreeSet::new();
        for s in stands {
            used.extend(page.placed[s.block].rows.iter().map(|r| (*r, 0)));
            apart.extend(page.placed[s.block].not_linked);
        }
        let owner = |s: &Stand| {
            if title.is_some() {
                Owner::Frame(s.block)
            } else {
                Owner::Outside
            }
        };
        let framed: Vec<(i32, i32, usize)> = if title.is_some() {
            stands.iter().map(|s| (x + s.from, x + s.to, s.block)).collect()
        } else {
            Vec::new()
        };
        let zones = |r: usize| {
            let all = stands
                .iter()
                .flat_map(|s| page.placed[s.block].zones.iter().map(move |z| (s, z)));
            all.filter(move |(_, z)| z.1 == r)
        };
        for (r, at) in &mut used {
            let key = i32::try_from(*r).unwrap_or(0) * 3;
            if apart.contains(r) {
                let mut row = Row {
                    height: 16,
                    above: 24,
                    frames: framed.clone(),
                    ..Row::default()
                };
                for s in stands
                    .iter()
                    .filter(|s| page.placed[s.block].not_linked == Some(*r))
                {
                    let owner = owner(s);
                    let from = x + s.from + 12;
                    row.items.push(Item {
                        from,
                        to: from + 100,
                        owner,
                        cell: None,
                    });
                    self.captions
                        .push((Caption::NotLinked, from, 100, self.rows.len()));
                }
                self.push(page, key + 1, row);
            }
            let named = zones(*r).next().is_some();
            if named {
                let mut row = Row {
                    height: 16,
                    above: 24,
                    frames: framed.clone(),
                    ..Row::default()
                };
                for (s, z) in zones(*r) {
                    let from = x + s.x + z.3 * HALF;
                    row.items.push(Item {
                        from,
                        to: from + TITLE.0,
                        owner: owner(s),
                        cell: None,
                    });
                }
                self.push(page, key + 2, row);
            }
            *at = self.rows.len();
            let first = title.is_some_and(|t| t + 1 == *at) || apart.contains(r) || named;
            let above = if first {
                16
            } else if self.rows.is_empty() {
                24
            } else {
                40
            };
            self.push(
                page,
                key + 3,
                Row {
                    height: BOX,
                    above,
                    frames: framed.clone(),
                    ..Row::default()
                },
            );
        }
        for s in stands {
            let owner = owner(s);
            let at = |r: &usize| used.get(r).copied().unwrap_or(0);
            let own = &page.placed[s.block];
            let rows = own.rows.range(..own.own).map(|r| (*r, at(r))).collect();
            self.grids.push(Slots {
                block: s.block,
                x: x + s.x,
                units: own.units,
                rows,
            });
            for (id, r, u, units) in &page.placed[s.block].notes {
                let from = x + s.x + u * HALF;
                let to = from + units * HALF - BETWEEN;
                self.notes.push((*id, from, to, at(r)));
                self.rows[at(r)].items.push(Item {
                    from,
                    to,
                    owner,
                    cell: None,
                });
            }
            for (id, first, last, u, units) in &page.placed[s.block].zones {
                let from = x + s.x + u * HALF;
                let to = from + units * HALF - BETWEEN;
                self.zones.push((*id, from, to, at(first) - 1, at(last)));
            }
            for (c, r, u) in &page.placed[s.block].slots {
                let row = used.get(r).copied().unwrap_or(0);
                let from = x + s.x + u * HALF;
                let to = from + plan.cells[*c].units * HALF - BETWEEN;
                let height = if plan.cells[*c].tier == Tier::Internet {
                    32
                } else {
                    BOX
                };
                self.spots.insert(
                    *c,
                    Spot {
                        row,
                        from,
                        to,
                        height,
                        owner,
                        title: title.unwrap_or(usize::MAX),
                    },
                );
                self.rows[row].items.push(Item {
                    from,
                    to,
                    owner,
                    cell: Some(*c),
                });
            }
        }
    }

    /// What all sites share, with the names of its rows on the left.
    fn shared(&mut self, plan: &Plan, page: &Page, stands: &[Stand], x: i32) {
        self.boxes(plan, page, stands, x, None);
        for (i, row) in self.rows.iter_mut().enumerate() {
            let tier = row.items.iter().find_map(|i| i.cell).map(|c| plan.cells[c].tier);
            let again = |c: &(Caption, i32, i32, usize)| Some(c.0) == tier.map(Caption::Tier);
            if let Some(t) = tier
                && !self.captions.iter().any(again)
            {
                row.items.push(Item {
                    from: 12,
                    to: 108,
                    owner: Owner::Outside,
                    cell: None,
                });
                self.captions.push((Caption::Tier(t), 12, 96, i));
            }
        }
    }

    /// Frames next to each other: a row for their names, the boxes, and the
    /// lower edge.
    fn band(&mut self, plan: &Plan, page: &Page, stands: &[Stand], x: i32) {
        let title = self.rows.len();
        let frames: Vec<(i32, i32, usize)> = stands.iter().map(|s| (x + s.from, x + s.to, s.block)).collect();
        let names = frames.iter().map(|f| Item {
            from: f.0 + 12,
            to: f.0 + 12 + TITLE.0,
            owner: Owner::Frame(f.2),
            cell: None,
        });
        let above = if title == 0 { 16 } else { 32 };
        let row = Row {
            height: 10 + TWO,
            above,
            items: names.collect(),
            frames: frames.clone(),
            ..Row::default()
        };
        self.push(page, NAME, row);
        self.boxes(plan, page, stands, x, Some(title));
        let last = self.rows.len();
        let row = Row {
            above: 16,
            frames: frames.clone(),
            ..Row::default()
        };
        self.push(page, EDGE, row);
        for row in &mut self.rows[title..] {
            row.band = Some((title, last));
        }
        self.frames
            .extend(frames.iter().map(|f| (f.2, f.0, f.1, title, last)));
    }

    fn drawing(
        &self,
        plan: &Plan,
        wires: &[Wire],
        bridges: &[Bridge],
        kinds: &(Vec<Drawn>, Vec<usize>),
        ways: &Routed,
        width: i32,
    ) -> Drawing {
        let top = |r: usize| ways.tops.get(r).copied().unwrap_or(0);
        let mut d = Drawing {
            width: width.max(ways.right + 16),
            height: ways.height,
            ..Drawing::default()
        };
        d.center = plan.center.and_then(|b| match plan.blocks[b].ground {
            Ground::Site(site) => site,
            Ground::Shared => None,
        });
        for (block, from, to, first, last) in &self.frames {
            d.frames.push(Frame {
                site: match plan.blocks[*block].ground {
                    Ground::Site(site) => site,
                    Ground::Shared => None,
                },
                rect: Rect::new(*from, top(*first), to - from, top(*last) - top(*first)),
                title: Rect::new(from + 12, top(*first) + 10, TITLE.0, TWO),
            });
        }
        d.half = (HALF, BETWEEN);
        for g in &self.grids {
            let row = |(r, at): &(usize, usize)| GridRow {
                row: i32::try_from(*r).unwrap_or(0),
                y: top(*at),
            };
            d.grids.push(Grid {
                ground: plan.blocks[g.block].ground,
                x: g.x,
                units: g.units,
                rows: g.rows.iter().map(row).collect(),
            });
        }
        for (id, from, to, row) in &self.notes {
            d.notes.push(Noted {
                id: *id,
                rect: Rect::new(*from, top(*row), to - from, BOX),
            });
        }
        for (id, from, to, first, last) in &self.zones {
            let (y, end) = (top(*first), top(*last) + BOX);
            d.zones.push(Zoned {
                id: *id,
                rect: Rect::new(from - 12, y - 4, to - from + 24, end - y + 12),
                title: Rect::new(*from, y, TITLE.0, 16),
            });
        }
        for (c, x, w, row) in &self.captions {
            let height = self.rows.get(*row).map_or(16, |r| r.height);
            d.captions.push(Sign {
                caption: *c,
                rect: Rect::new(*x, top(*row) + (height - 16) / 2, *w, 16),
            });
        }
        for (c, cell) in plan.cells.iter().enumerate() {
            let Some(s) = self.spots.get(&c) else { continue };
            let y = top(s.row) + (BOX - s.height) / 2;
            d.nodes.push(Node {
                devices: cell.devices.clone(),
                tier: cell.tier,
                rect: Rect::new(s.from, y, s.to - s.from, s.height),
            });
        }
        let line = |join: &Join, from, to, trunk, way: &crate::route::Way| Line {
            links: join.links.clone(),
            from,
            to,
            standby: join.standby,
            pair: join.pair,
            path: way.path.iter().map(|(x, y)| Point { x: *x, y: *y }).collect(),
            trunk,
            label: way.words.map(|(x, y, w, h)| Rect::new(x, y, w, h)),
        };
        for ((w, k), way) in wires.iter().zip(&kinds.0).zip(&ways.wires) {
            let trunk = k.trunk.then(|| u32::try_from(w.net).unwrap_or(u32::MAX));
            d.lines.push(line(&plan.joins[k.join], w.up, w.down, trunk, way));
        }
        for ((b, k), way) in bridges.iter().zip(&kinds.1).zip(&ways.bridges) {
            d.lines.push(line(&plan.joins[*k], b.left, b.right, None, way));
        }
        d
    }
}

/// How finely a place for a name is looked for.
const STEP: i32 = 8;

/// Which cables a wire stands for.
struct Drawn {
    join: usize,
    trunk: bool,
}

/// The lines of a map, and what each stands for.
type Connected = (
    Vec<Wire>,
    Vec<Bridge>,
    (Vec<Drawn>, Vec<usize>),
    BTreeSet<(i64, u8, bool)>,
);

/// What kind of line every join becomes.
fn connect(plan: &Plan, stack: &Stack, before: &BTreeSet<(i64, u8, bool)>) -> Connected {
    let mut trunks = BTreeSet::new();
    let mut bridges = Vec::new();
    let mut of_bridges = Vec::new();
    // Joins that leave the same box in the same way: by box, way, and the
    // channel that they turn in.
    let mut bundles: BTreeMap<(usize, u8, bool), Vec<(usize, usize)>> = BTreeMap::new();
    let mut alone: Vec<(usize, usize, usize, usize)> = Vec::new();
    let outward = plan.outward_lines();
    let mut busy = vec![0; stack.rows.len() + 1];
    for (n, j) in plan.joins.iter().enumerate() {
        let (Some(a), Some(b)) = (stack.spots.get(&j.a), stack.spots.get(&j.b)) else {
            continue;
        };
        let (ba, bb) = (plan.cells[j.a].block, plan.cells[j.b].block);
        // Straight across when nothing stands between them, also from one
        // frame into the next.
        let (l, r, lc, rc) = if a.from < b.from {
            (a, b, j.a, j.b)
        } else {
            (b, a, j.b, j.a)
        };
        let row = &stack.rows[a.row];
        let clear = a.row == b.row
            && row.items.iter().all(|i| i.to <= l.to || i.from >= r.from)
            && row
                .frames
                .iter()
                .all(|f| f.1 <= l.to || f.0 >= r.from || f.2 == ba || f.2 == bb);
        if clear {
            // The words go in the middle: of the boxes of a pair, or of the
            // two frames.
            let edge = |block: usize| row.frames.iter().find(|f| f.2 == block);
            let (from, to, w) = if ba == bb {
                (l.to, r.from, if j.pair { PAIR } else { i32::MAX })
            } else {
                let (lb, rb) = (plan.cells[lc].block, plan.cells[rc].block);
                (
                    edge(lb).map_or(l.to, |f| f.1),
                    edge(rb).map_or(r.from, |f| f.0),
                    ACROSS + 16,
                )
            };
            let words = (to - from >= w).then(|| {
                let w = if ba == bb { PAIR } else { ACROSS };
                ((from + to - w) / 2, (from + to + w) / 2)
            });
            bridges.push(Bridge {
                left: lc,
                right: rc,
                row: a.row,
                words,
            });
            of_bridges.push(n);
        } else if ba == bb && a.row == b.row {
            {
                let apex = if busy[a.row] < busy[a.row + 1] {
                    a.row
                } else {
                    a.row + 1
                };
                busy[apex] += 1;
                alone.push((n, lc, rc, apex));
            }
        } else if ba == bb {
            let (up, down) = if a.row < b.row { (j.a, j.b) } else { (j.b, j.a) };
            let leaf = u8::from(plan.cells[down].tier == Tier::Access);
            bundles.entry((up, leaf, j.standby)).or_default().push((n, down));
        } else {
            let (up, down) = plan.outward(j, &outward);
            bundles.entry((up, 2, j.standby)).or_default().push((n, down));
        }
    }
    let mut wires = Vec::new();
    let mut drawn = Vec::new();
    let mut net = 0;
    // The channel above the frame of a cell, where lines to other frames turn.
    let entry = |c: usize| stack.spots.get(&c).map_or(0, |s| s.title.min(s.row));
    for ((up, way, standby), of) in &bundles {
        let Some(s) = stack.spots.get(up) else { continue };
        let row = s.row;
        let down = |c: &usize| stack.spots.get(c).is_some_and(|d| d.row > row);
        let apex = if *way < 2 || (s.owner == Owner::Outside && of.iter().all(|(_, c)| down(c))) {
            row + 1
        } else {
            of.iter()
                .map(|(_, c)| entry(*c))
                .min()
                .unwrap_or(0)
                .min(entry(*up))
        };
        let name = (
            plan.cells[*up].devices.first().copied().unwrap_or(0),
            *way,
            *standby,
        );
        let trunk = of.len() > ALONE || (*way == 1 && of.len() > 1) || before.contains(&name);
        if trunk {
            trunks.insert(name);
        }
        for (n, c) in of {
            let words = plan.cells[*c].tier != Tier::Access || *way == 2 || plan.joins[*n].named;
            wires.push(Wire {
                up: *up,
                down: *c,
                apex,
                net,
                words,
            });
            drawn.push(Drawn { join: *n, trunk });
            net += usize::from(!trunk);
        }
        net += usize::from(trunk);
    }
    for (n, up, down, apex) in alone {
        wires.push(Wire {
            up,
            down,
            apex,
            net,
            words: plan.joins[n].named,
        });
        drawn.push(Drawn {
            join: n,
            trunk: false,
        });
        net += 1;
    }
    (wires, bridges, (drawn, of_bridges), trunks)
}

/// The row each device belongs in.
pub fn tiers(network: &Network) -> BTreeMap<i64, Tier> {
    survey(network, None)
        .devices
        .iter()
        .map(|d| (d.id, d.tier))
        .collect()
}

/// Boxes in a grid, site by site, and no lines: true, but no map.
pub fn plain(network: &Network) -> Drawing {
    let mut sites: BTreeMap<Option<i64>, BTreeMap<i64, Tier>> = BTreeMap::new();
    for d in &network.devices {
        sites
            .entry(d.site)
            .or_default()
            .insert(d.id, d.tier.unwrap_or(Tier::Access));
    }
    let mut out = Drawing {
        plain: true,
        width: 40,
        height: 24,
        ..Drawing::default()
    };
    let most = sites.values().map(BTreeMap::len).max().unwrap_or(1);
    let columns = (2..12).find(|n| n * n >= most).unwrap_or(12);
    let step = (2 * HALF, BOX + 24);
    let w = i32::try_from(columns).unwrap_or(1) * step.0 - BETWEEN + 2 * MARGIN;
    for (site, devices) in sites {
        let y = out.height;
        for (i, (id, tier)) in devices.iter().enumerate() {
            let (c, r) = (
                i32::try_from(i % columns).unwrap_or(0),
                i32::try_from(i / columns).unwrap_or(0),
            );
            let rect = Rect::new(
                20 + MARGIN + c * step.0,
                y + 48 + r * step.1,
                step.0 - BETWEEN,
                BOX,
            );
            out.nodes.push(Node {
                devices: vec![*id],
                tier: *tier,
                rect,
            });
        }
        let rows = i32::try_from(devices.len().div_ceil(columns)).unwrap_or(1);
        let rect = Rect::new(20, y, w, 48 + rows * step.1);
        out.frames.push(Frame {
            site,
            rect,
            title: Rect::new(32, y + 12, TITLE.0, TITLE.1),
        });
        out.height += rect.h + 24;
        out.width = w + 40;
    }
    out
}
