//! From a plan to a drawing: which sites stand where, what every line may
//! use, and at the end the check that nothing went wrong.

use std::collections::{BTreeMap, BTreeSet};

use crate::check::check;
use crate::drawing::{Caption, Drawing, Frame, Line, Node, Point, Rect};
use crate::network::{Network, Tier};
use crate::place::{Placed, Shape, place};
use crate::plan::{Join, Plan, plan};
use crate::route::{ACROSS, Bridge, Item, Owner, PAIR, Routed, Row, Spot, Trouble, Wire, route};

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

/// Draws a network. When no drawing keeps the promises, which no test has
/// ever seen, it is a plain grid of boxes without lines.
pub fn layout(network: &Network, options: Options) -> Drawing {
    match draw(network, options) {
        Some(d) if check(network, &d).is_empty() => d,
        _ => plain(network),
    }
}

/// The drawing as it comes out, whatever is wrong with it. For tests; `None`
/// when no way was found for a line.
pub fn draw(network: &Network, options: Options) -> Option<Drawing> {
    let plan = plan(network, options.fold);
    let mut page = Page::best(&plan);
    for _ in 0..60 {
        match page.lines(&plan) {
            Ok(d) => return Some(d),
            // Block numbers are frame numbers.
            Err(Trouble::Narrow(f)) => *page.wider.entry(f).or_default() += 24,
            Err(Trouble::Stuck) => return None,
        }
    }
    None
}

/// Where the blocks stand.
#[derive(Clone)]
struct Page {
    placed: Vec<Placed>,
    /// Frames next to each other, from the top down, as block numbers.
    bands: Vec<Vec<usize>>,
    /// Room that turned out to be missing beside the boxes of a block.
    wider: BTreeMap<usize, i32>,
    /// Frames with a line straight into the one to their right.
    across: BTreeSet<usize>,
}

/// A block on the page.
struct Stand {
    block: usize,
    from: i32,
    to: i32,
    /// The left edge of its first half column.
    x: i32,
}

fn width(p: &Placed) -> i32 {
    (p.units * HALF - BETWEEN + 2 * MARGIN).max(NARROWEST)
}

fn rows(p: &Placed) -> BTreeSet<usize> {
    p.slots.iter().map(|s| s.1).collect()
}

impl Page {
    /// Tries several shapes and takes the one that is largest on a screen.
    fn best(plan: &Plan) -> Self {
        let mut best: Option<(f64, Self)> = None;
        for wide in [i32::MAX, 96, 64, 48, 32, 24, 16, 12, 8] {
            for columns in [12, 10, 8, 6, 5, 4, 3, 2] {
                let shape = Shape { columns, wide };
                let placed: Vec<Placed> = (0..plan.blocks.len()).map(|b| place(plan, b, shape)).collect();
                let frames: Vec<usize> = (0..placed.len())
                    .filter(|b| plan.blocks[*b].frame.is_some())
                    .collect();
                for n in 1..=frames.len().clamp(1, 16) {
                    let bands = bands(plan, &placed, &frames, n);
                    let size = size(&placed, &bands, plan);
                    let scale = (size.0 / SCREEN.0).max(size.1 / SCREEN.1).max(1.0);
                    // Only a clear gain is worth taking rows apart.
                    if best.as_ref().is_none_or(|b| scale < b.0 * 0.95) {
                        best = Some((
                            scale,
                            Self {
                                placed: placed.clone(),
                                bands,
                                wider: BTreeMap::new(),
                                across: BTreeSet::new(),
                            },
                        ));
                    }
                }
            }
        }
        best.map_or(
            Self {
                placed: Vec::new(),
                bands: Vec::new(),
                wider: BTreeMap::new(),
                across: BTreeSet::new(),
            },
            |b| b.1,
        )
    }

    /// The frames of a band next to each other, from `x`.
    fn stand(&self, blocks: &[usize]) -> (Vec<Stand>, i32) {
        let (mut x, mut end) = (0, 0);
        let mut out = Vec::new();
        for b in blocks {
            let Some(p) = self.placed.get(*b) else { continue };
            let extra = self.wider.get(b).copied().unwrap_or(0);
            let w = width(p);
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

    fn lines(&self, plan: &Plan) -> Result<Drawing, Trouble> {
        let shared = (0..plan.blocks.len()).find(|b| plan.blocks[*b].frame.is_none());
        let bands: Vec<(Vec<Stand>, i32)> = self.bands.iter().map(|b| self.stand(b)).collect();
        let top = shared.map(|b| self.stand(&[b]));
        let names = if top.is_some() { NAMES } else { 0 };
        let widest = bands
            .iter()
            .map(|b| b.1)
            .max()
            .unwrap_or(0)
            .max(top.as_ref().map_or(0, |t| t.1));
        // Everything is in the middle of the page, on the lattice. The
        // shared rows need room for their names on the left.
        let middle = |w: i32| (widest - w) / 2 / 8 * 8;
        let left = APART.max(top.as_ref().map_or(0, |t| names - middle(t.1)));

        let mut stack = Stack::default();
        if let Some((stands, w)) = &top {
            stack.shared(plan, self, stands, left + middle(*w));
        }
        for (stands, w) in &bands {
            stack.band(plan, self, stands, left + middle(*w));
        }
        let (wires, bridges, kinds) = connect(plan, &stack);
        let block = |c: usize| plan.cells[c].block;
        let across: BTreeSet<usize> = bridges
            .iter()
            .filter(|b| block(b.left) != block(b.right))
            .map(|b| block(b.left))
            .collect();
        if across != self.across && self.across.is_empty() {
            return Self {
                across,
                ..self.clone()
            }
            .lines(plan);
        }
        let ways = route(&stack.rows, &stack.spots, &wires, &bridges)?;
        Ok(stack.drawing(plan, &wires, &bridges, &kinds, &ways, left + widest + APART))
    }
}

/// Deals the frames out over so many bands.
fn bands(plan: &Plan, placed: &[Placed], frames: &[usize], n: usize) -> Vec<Vec<usize>> {
    let mut order = frames.to_vec();
    order.sort_by_key(|b| !plan.blocks[*b].main);
    let sum: i32 = order.iter().map(|b| width(&placed[*b]) + APART).sum();
    let widest = order
        .iter()
        .map(|b| width(&placed[*b]) + APART)
        .max()
        .unwrap_or(0);
    let most = (sum / i32::try_from(n).unwrap_or(1)).max(widest);
    let mut out: Vec<(i32, Vec<usize>)> = Vec::new();
    for b in order {
        let w = width(&placed[b]) + APART;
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
        && plan.blocks.iter().any(|b| b.frame.is_none())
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
        if plan.blocks[b].frame.is_none() {
            w = w.max(width(p));
            h += rows(p).len() as i32 * (each + 20);
        }
    }
    for band in bands {
        w = w.max(band.iter().map(|b| width(&placed[*b]) + APART).sum());
        let used: BTreeSet<usize> = band.iter().flat_map(|b| rows(&placed[*b])).collect();
        h += used.len() as i32 * each + 70;
    }
    (f64::from(w), f64::from(h))
}

/// The rows of the page from the top down, and where everything is in them.
#[derive(Default)]
struct Stack {
    rows: Vec<Row>,
    spots: BTreeMap<usize, Spot>,
    /// Frames: block, from, to, first and last row.
    frames: Vec<(usize, i32, i32, usize, usize)>,
    captions: Vec<(Caption, i32, i32, usize)>,
}

impl Stack {
    /// The rows of these blocks, which stand next to each other.
    fn boxes(&mut self, plan: &Plan, page: &Page, stands: &[Stand], x: i32, title: Option<usize>) {
        let mut used: BTreeMap<usize, usize> = BTreeMap::new();
        let mut apart: BTreeSet<usize> = BTreeSet::new();
        for s in stands {
            used.extend(rows(&page.placed[s.block]).into_iter().map(|r| (r, 0)));
            apart.extend(page.placed[s.block].not_linked);
        }
        let framed: Vec<(i32, i32, usize)> = if title.is_some() {
            stands.iter().map(|s| (x + s.from, x + s.to, s.block)).collect()
        } else {
            Vec::new()
        };
        for (r, at) in &mut used {
            if apart.contains(r) {
                let mut row = Row {
                    height: 16,
                    above: 24,
                    items: Vec::new(),
                    frames: framed.clone(),
                    band: None,
                };
                for s in stands
                    .iter()
                    .filter(|s| page.placed[s.block].not_linked == Some(*r))
                {
                    let owner = if title.is_some() {
                        Owner::Frame(s.block)
                    } else {
                        Owner::Outside
                    };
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
                self.rows.push(row);
            }
            *at = self.rows.len();
            let first = title.is_some_and(|t| t + 1 == *at) || apart.contains(r);
            let above = if first {
                16
            } else if self.rows.is_empty() {
                24
            } else {
                40
            };
            self.rows.push(Row {
                height: BOX,
                above,
                items: Vec::new(),
                frames: framed.clone(),
                band: None,
            });
        }
        for s in stands {
            let owner = if title.is_some() {
                Owner::Frame(s.block)
            } else {
                Owner::Outside
            };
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
        self.rows.push(Row {
            height: 26,
            above,
            items: names.collect(),
            frames: frames.clone(),
            band: None,
        });
        self.boxes(plan, page, stands, x, Some(title));
        let last = self.rows.len();
        self.rows.push(Row {
            height: 0,
            above: 16,
            items: Vec::new(),
            frames: frames.clone(),
            band: None,
        });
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
        for (block, from, to, first, last) in &self.frames {
            d.frames.push(Frame {
                site: plan.blocks[*block].frame.flatten(),
                rect: Rect::new(*from, top(*first), to - from, top(*last) - top(*first)),
                title: Rect::new(from + 12, top(*first) + 10, TITLE.0, TITLE.1),
            });
        }
        for (c, x, w, row) in &self.captions {
            let height = self.rows.get(*row).map_or(16, |r| r.height);
            d.captions
                .push((*c, Rect::new(*x, top(*row) + (height - 16) / 2, *w, 16)));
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

/// Which cables a wire stands for.
struct Drawn {
    join: usize,
    trunk: bool,
}

/// The lines of a map, and what each stands for.
type Connected = (Vec<Wire>, Vec<Bridge>, (Vec<Drawn>, Vec<usize>));

/// What kind of line every join becomes.
fn connect(plan: &Plan, stack: &Stack) -> Connected {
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
    for ((up, way, _), of) in &bundles {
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
        let trunk = of.len() > ALONE || (*way == 1 && of.len() > 1);
        for (n, c) in of {
            let words = plan.cells[*c].tier != Tier::Access || *way == 2;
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
            words: false,
        });
        drawn.push(Drawn {
            join: n,
            trunk: false,
        });
        net += 1;
    }
    (wires, bridges, (drawn, of_bridges))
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
