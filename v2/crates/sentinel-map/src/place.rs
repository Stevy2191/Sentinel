//! Puts the cells of a plan in slots: a row, and a place in it counted in
//! half columns, so that a switch can stand in the middle above an even
//! number of others. Two cells never get the same slot.

use std::collections::{BTreeMap, BTreeSet};

use crate::network::Tier;
use crate::plan::Plan;

/// How a map is spread out. The layout tries several.
#[derive(Debug, Clone, Copy)]
pub struct Shape {
    /// So many columns for switches below the same one.
    pub columns: usize,
    /// Half columns before a part goes below the others.
    pub wide: i32,
}

/// A block with its cells in slots.
#[derive(Debug, Clone, Default)]
pub struct Placed {
    /// Cell, row, half column of its left edge.
    pub slots: Vec<(usize, usize, i32)>,
    /// Its width in half columns.
    pub units: i32,
    /// The middle of its upper cells, in half columns.
    pub anchor: f64,
    /// The row above which it says that nothing is linked.
    pub not_linked: Option<usize>,
}

impl Placed {
    fn top(&self) -> usize {
        self.slots.iter().map(|s| s.1).min().unwrap_or(0)
    }
    fn bottom(&self) -> usize {
        self.slots.iter().map(|s| s.1).max().unwrap_or(0)
    }
    /// Puts parts next to each other, and below each other when they get too
    /// wide. Returns where the middle of each is.
    fn gather(parts: Vec<Self>, wide: i32) -> (Self, Vec<f64>) {
        let mut shelves: Vec<(i32, Vec<Self>)> = Vec::new();
        for p in parts {
            match shelves.last_mut() {
                Some((w, shelf)) if *w + p.units <= wide => {
                    *w += p.units;
                    shelf.push(p);
                }
                _ => shelves.push((p.units, vec![p])),
            }
        }
        let units = shelves.iter().map(|s| s.0).max().unwrap_or(0);
        let mut all = Self {
            units,
            ..Self::default()
        };
        let mut middles = Vec::new();
        let mut free = 0;
        for (w, shelf) in shelves {
            let top = shelf.iter().map(Self::top).min().unwrap_or(0);
            let down = free.max(top) - top;
            let mut x = (units - w) / 2;
            for p in shelf {
                middles.push(f64::from(x) + p.anchor);
                all.slots
                    .extend(p.slots.iter().map(|(c, r, u)| (*c, r + down, u + x)));
                x += p.units;
            }
            free = all.bottom() + 1;
        }
        (all, middles)
    }
}

fn find(root: &mut [usize], mut x: usize) -> usize {
    while root[x] != x {
        root[x] = root[root[x]];
        x = root[x];
    }
    x
}

fn unite(root: &mut [usize], a: usize, b: usize) {
    let (a, b) = (find(root, a), find(root, b));
    root[a.max(b)] = a.min(b);
}

/// What stands below a group of cells: another group, or a grid.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Part {
    Group(usize),
    Grid(usize),
}

struct Work<'a> {
    plan: &'a Plan,
    shape: Shape,
    /// The cells above each cell.
    above: BTreeMap<usize, Vec<usize>>,
    /// The cells of each group in the order they stand.
    groups: BTreeMap<usize, Vec<usize>>,
    grids: BTreeMap<usize, Vec<usize>>,
    /// What stands below each group.
    below: BTreeMap<usize, Vec<Part>>,
}

/// Places the cells of one block.
pub fn place(plan: &Plan, block: usize, shape: Shape) -> Placed {
    let mine: Vec<usize> = (0..plan.cells.len())
        .filter(|c| plan.cells[*c].block == block)
        .collect();
    let mut beside: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    let mut above: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    let mut under: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    let mut linked: BTreeSet<usize> = BTreeSet::new();
    for j in &plan.joins {
        linked.extend([j.a, j.b]);
        let (a, b) = (&plan.cells[j.a], &plan.cells[j.b]);
        if a.block != block || b.block != block {
            continue;
        }
        if a.row == b.row {
            beside.entry(j.a).or_default().push(j.b);
            beside.entry(j.b).or_default().push(j.a);
        } else {
            above.entry(j.b).or_default().push(j.a);
            under.entry(j.a).or_default().push(j.b);
        }
    }

    // Cells of a row that belong next to each other: linked, or with the
    // same switches below them.
    let mut root: Vec<usize> = (0..plan.cells.len()).collect();
    for (a, others) in &beside {
        for b in others {
            unite(&mut root, *a, *b);
        }
    }
    for ups in above.values() {
        for (i, a) in ups.iter().enumerate() {
            for b in &ups[i + 1..] {
                if plan.cells[*a].row == plan.cells[*b].row && plan.cells[*a].tier != Tier::Access {
                    unite(&mut root, *a, *b);
                }
            }
        }
    }
    let mut groups: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    let mut grids: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    let mut lone: Vec<usize> = Vec::new();
    for c in &mine {
        match plan.cells[*c].grid {
            Some(g) => grids.entry(g).or_default().push(*c),
            None if !linked.contains(c) => lone.push(*c),
            None => groups.entry(find(&mut root, *c)).or_default().push(*c),
        }
    }
    for of in groups.values_mut() {
        *of = in_a_row(of, &beside);
    }

    // What each hangs from: the nearest row above, then the most cables.
    let mut hangs = |cells: &[usize]| {
        let mut count: BTreeMap<usize, (usize, usize)> = BTreeMap::new();
        for up in cells.iter().filter_map(|c| above.get(c)).flatten() {
            let e = count
                .entry(find(&mut root, *up))
                .or_insert((plan.cells[*up].row, 0));
            e.1 += 1;
        }
        count
            .into_iter()
            .max_by_key(|(g, n)| (*n, std::cmp::Reverse(*g)))
            .map(|(g, _)| g)
    };
    let mut below: BTreeMap<usize, Vec<Part>> = BTreeMap::new();
    let mut tops: Vec<Part> = Vec::new();
    let parts = groups
        .iter()
        .map(|(g, c)| (Part::Group(*g), c))
        .chain(grids.iter().map(|(g, c)| (Part::Grid(*g), c)));
    for (part, cells) in parts {
        match hangs(cells) {
            Some(up) => below.entry(up).or_default().push(part),
            None => tops.push(part),
        }
    }
    let work = Work {
        plan,
        shape,
        above,
        groups,
        grids,
        below,
    };
    let parts = tops.iter().map(|p| work.part(*p)).collect();
    let (mut all, _) = Placed::gather(parts, shape.wide);

    if !lone.is_empty() {
        let start = if all.slots.is_empty() { 0 } else { all.bottom() + 1 };
        let square = (1..).find(|n| n * n >= lone.len()).unwrap_or(1);
        let columns = square.max(usize::try_from(all.units / 2).unwrap_or(1)).max(1);
        all.not_linked = (start > 0).then_some(start);
        let n = i32::try_from(columns.min(lone.len())).unwrap_or(1);
        let shift = ((all.units - n * 2) / 2).max(0);
        for (i, c) in lone.iter().enumerate() {
            let column = i32::try_from(i % columns).unwrap_or(0);
            all.slots.push((*c, start + i / columns, shift + column * 2));
        }
        all.units = all.units.max(n * 2);
    }
    all
}

/// An order in which cells that are linked stand next to each other as far
/// as that goes.
fn in_a_row(of: &[usize], beside: &BTreeMap<usize, Vec<usize>>) -> Vec<usize> {
    let degree = |c: &usize| beside.get(c).map_or(0, Vec::len);
    let mut left: BTreeSet<usize> = of.iter().copied().collect();
    let mut out = Vec::new();
    while let Some(start) = left.iter().copied().min_by_key(|c| (degree(c), *c)) {
        let mut at = Some(start);
        while let Some(c) = at {
            left.remove(&c);
            out.push(c);
            let near = beside.get(&c).into_iter().flatten().copied();
            at = near.filter(|n| left.contains(n)).min_by_key(|n| (degree(n), *n));
        }
    }
    out
}

impl Work<'_> {
    fn part(&self, part: Part) -> Placed {
        match part {
            Part::Group(g) => self.group(g),
            Part::Grid(g) => self.grid(self.grids.get(&g).map_or(&[], Vec::as_slice)),
        }
    }

    fn cells(&self, part: Part) -> &[usize] {
        match part {
            Part::Group(g) => self.groups.get(&g),
            Part::Grid(g) => self.grids.get(&g),
        }
        .map_or(&[], Vec::as_slice)
    }

    fn grid(&self, cells: &[usize]) -> Placed {
        let step = cells.iter().map(|c| self.plan.cells[*c].units).max().unwrap_or(2);
        let columns = self.shape.columns.clamp(1, cells.len().max(1));
        let slots = cells.iter().enumerate().map(|(i, c)| {
            let x = i32::try_from(i % columns).unwrap_or(0) * step;
            (*c, self.plan.cells[*c].row + i / columns, x)
        });
        Placed {
            slots: slots.collect(),
            units: i32::try_from(columns).unwrap_or(1) * step,
            anchor: f64::from(i32::try_from(columns).unwrap_or(1) * step) / 2.0,
            not_linked: None,
        }
    }

    /// A row of cells with everything that hangs from them.
    fn group(&self, g: usize) -> Placed {
        let cells = self.groups.get(&g).map_or(&[][..], Vec::as_slice);
        let order: BTreeMap<usize, usize> = cells.iter().enumerate().map(|(i, c)| (*c, i)).collect();
        // Below whom each part stands: the middle of the cells it is linked to.
        let ups = |part: Part| -> Vec<usize> {
            let up = self
                .cells(part)
                .iter()
                .filter_map(|c| self.above.get(c))
                .flatten();
            let set: BTreeSet<usize> = up.filter_map(|u| order.get(u).copied()).collect();
            set.into_iter().collect()
        };
        let mut parts: Vec<(Part, Vec<usize>)> = self
            .below
            .get(&g)
            .into_iter()
            .flatten()
            .map(|p| (*p, ups(*p)))
            .collect();
        let mean = |v: &[usize]| v.iter().sum::<usize>() * 1000 / v.len().max(1);
        parts.sort_by_key(|(p, v)| (mean(v), self.cells(*p).first().copied()));
        let placed = parts.iter().map(|(p, _)| self.part(*p)).collect();
        let (mut all, middles) = Placed::gather(placed, self.shape.wide);

        // Each cell wants to be in the middle above its own.
        let wants: Vec<f64> = (0..cells.len())
            .map(|i| {
                let own: Vec<f64> = parts
                    .iter()
                    .zip(&middles)
                    .filter(|(p, _)| p.1.contains(&i))
                    .map(|(_, m)| *m)
                    .collect();
                if own.is_empty() {
                    f64::NAN
                } else {
                    own.iter().sum::<f64>() / own.len() as f64
                }
            })
            .collect();
        let widths: Vec<i32> = cells.iter().map(|c| self.plan.cells[*c].units).collect();
        let mut at = spread(&wants, &widths, f64::from(all.units) / 2.0);
        let shift = -at.iter().copied().min().unwrap_or(0).min(0);
        for s in &mut all.slots {
            s.2 += shift;
        }
        for x in &mut at {
            *x += shift;
        }
        all.units = at
            .iter()
            .zip(&widths)
            .map(|(x, w)| x + w)
            .max()
            .unwrap_or(0)
            .max(all.units + shift);
        let ends = (
            at.first().copied().unwrap_or(0),
            at.last().zip(widths.last()).map_or(0, |(x, w)| x + w),
        );
        all.anchor = f64::from(ends.0 + ends.1) / 2.0;
        all.slots.extend(
            cells
                .iter()
                .zip(&at)
                .map(|(c, x)| (*c, self.plan.cells[*c].row, *x)),
        );
        all
    }
}

/// Left edges for cells in this order, as near as can be to where the
/// middle of each wants to be, and never on top of each other.
fn spread(wants: &[f64], widths: &[i32], middle: f64) -> Vec<i32> {
    // Where each would start if all stood shoulder to shoulder from 0.
    let mut starts = Vec::new();
    let mut sum = 0;
    for w in widths {
        starts.push(sum);
        sum += w;
    }
    // One that wants nothing goes with its neighbor.
    let known: Vec<usize> = (0..wants.len()).filter(|i| !wants[*i].is_nan()).collect();
    let near = |i: usize| known.iter().copied().min_by_key(|k| k.abs_diff(i));
    let shift = |i: usize| match near(i) {
        Some(k) => wants[k] - f64::from(widths[k]) / 2.0 - f64::from(starts[k]),
        None => middle - f64::from(sum) / 2.0,
    };
    // Shifts must not get smaller from left to right: neighbors that want to
    // pass each other are pooled and share the mean.
    let mut pools: Vec<(f64, usize)> = Vec::new();
    for i in 0..wants.len() {
        pools.push((shift(i), 1));
        while let [.., (a, n), (b, m)] = pools[..]
            && a > b
        {
            pools.truncate(pools.len() - 2);
            pools.push(((a * n as f64 + b * m as f64) / (n + m) as f64, n + m));
        }
    }
    let shifts = pools
        .iter()
        .flat_map(|(s, n)| std::iter::repeat_n((s + 0.5).floor() as i32, *n));
    starts.iter().zip(shifts).map(|(x, s)| x + s).collect()
}
