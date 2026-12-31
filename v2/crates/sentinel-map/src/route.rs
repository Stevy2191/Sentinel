//! Lines. The map is a stack of rows, with a channel above each and one
//! below the last. A line runs sideways only in channels, each on a track
//! of its own, and up or down only at a place that no other line uses. So
//! no line can end up on a box or on another line: there is no step that
//! would put it there. Channels are made as high as their tracks and words
//! need.
//!
//! Every x is a multiple of 8.

use std::collections::{BTreeMap, BTreeSet};

/// From a line to a box, and between lines.
const STEP: i32 = 8;
/// From one track to the next.
const TRACK: i32 = 12;
/// Above the first track and below the last, and from one to the next: how it
/// should be, and what still can be told apart.
const LOOSE: (i32, i32) = (16, TRACK);
const TIGHT: (i32, i32) = (12, 8);
const TIGHTEST: (i32, i32) = (8, 7);
/// Room for words on a line, and for one row of them.
pub const WORDS: (i32, i32) = (88, 18);
const WORDS_ROW: i32 = 22;
/// The words between the two of a pair, and on a line from one frame to the
/// next.
pub const PAIR: i32 = 26;
pub const ACROSS: i32 = WORDS.0;

/// Where a line may pass: inside a frame, or outside all of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Owner {
    Outside,
    Frame(usize),
}

/// Something in a row that lines go around.
#[derive(Debug, Clone, Copy)]
pub struct Item {
    pub from: i32,
    pub to: i32,
    pub owner: Owner,
    pub cell: Option<usize>,
}

/// A row, from the top down.
#[derive(Debug, Clone, Default)]
pub struct Row {
    pub height: i32,
    /// The least room above it.
    pub above: i32,
    /// The room that was above it the last time, or 0.
    pub kept: i32,
    pub items: Vec<Item>,
    /// The frames it runs through: from, to, frame.
    pub frames: Vec<(i32, i32, usize)>,
    /// The first and the last row of those frames. Lines from outside pass
    /// all of them at one go, between two frames.
    pub band: Option<(usize, usize)>,
}

/// A line to draw, between cells.
#[derive(Debug, Clone, Copy)]
pub struct Wire {
    pub up: usize,
    pub down: usize,
    /// The channel in which it turns. Above the row of a cell it is reached
    /// from the cell's top, below it from its bottom.
    pub apex: usize,
    /// Wires with the same number share the way from `up`.
    pub net: usize,
    pub words: bool,
}

/// A line between neighbors in a row.
#[derive(Debug, Clone, Copy)]
pub struct Bridge {
    pub left: usize,
    pub right: usize,
    pub row: usize,
    /// The room for its words, from left to right.
    pub words: Option<(i32, i32)>,
}

/// Where a cell stands.
#[derive(Debug, Clone, Copy)]
pub struct Spot {
    pub row: usize,
    pub from: i32,
    pub to: i32,
    pub height: i32,
    pub owner: Owner,
    /// The row of the title of its frame, which is the way in.
    pub title: usize,
}

/// Why it did not work.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trouble {
    /// No room to pass in this frame: make it wider and try again.
    Narrow(usize),
    /// Lines that block each other.
    Stuck,
}

/// A finished line: its corners, and the room for its words.
#[derive(Debug, Clone, Default)]
pub struct Way {
    pub path: Vec<(i32, i32)>,
    pub words: Option<(i32, i32, i32, i32)>,
}

/// All lines, and where the rows ended up.
#[derive(Debug, Clone, Default)]
pub struct Routed {
    pub tops: Vec<i32>,
    /// The room above each row.
    pub above: Vec<i32>,
    pub height: i32,
    pub wires: Vec<Way>,
    pub bridges: Vec<Way>,
    pub right: i32,
}

/// A piece of a line that goes up or down at one x.
#[derive(Debug, Clone, Copy)]
struct Piece {
    net: usize,
    x: i32,
    /// The rows it is in or passes, from the first to the last.
    row: usize,
    last: usize,
    kind: PieceKind,
    /// The turn it leads to on the way to the apex.
    toward: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PieceKind {
    /// From the top edge of a cell up into the channel.
    Top(usize),
    /// From its bottom edge down.
    Bottom(usize),
    /// Past a row.
    Pass(Owner),
}

/// Rows that a line passes, and where.
type Climbed = ((usize, usize), i32);

/// Where a net runs sideways in a channel.
#[derive(Debug, Clone, Default)]
struct Turn {
    channel: usize,
    /// Pieces that come from above, and from below.
    above: Vec<usize>,
    below: Vec<usize>,
    /// The piece that leads on to the apex.
    toward: Option<usize>,
    track: Option<i32>,
}

struct Router<'a> {
    rows: &'a [Row],
    spots: &'a BTreeMap<usize, Spot>,
    pieces: Vec<Piece>,
    turns: Vec<Turn>,
    turn_at: BTreeMap<(usize, usize, Owner), usize>,
    stub: BTreeMap<(usize, usize, bool), usize>,
    /// Taken places in each row, for passing.
    passes: Vec<BTreeMap<i32, usize>>,
    /// The pieces at the top and at the bottom of each cell.
    sides: BTreeMap<(usize, bool), Vec<usize>>,
    /// Rooms in a row that hold the words of a bridge.
    held: BTreeMap<usize, Vec<(i32, i32)>>,
    far: i32,
}

/// Finds a way for every line.
pub fn route(
    rows: &[Row],
    spots: &BTreeMap<usize, Spot>,
    wires: &[Wire],
    bridges: &[Bridge],
) -> Result<Routed, Trouble> {
    let right = rows
        .iter()
        .flat_map(|r| r.items.iter().map(|i| i.to).chain(r.frames.iter().map(|f| f.1)))
        .max()
        .unwrap_or(0);
    let mut r = Router {
        rows,
        spots,
        pieces: Vec::new(),
        turns: Vec::new(),
        turn_at: BTreeMap::new(),
        stub: BTreeMap::new(),
        passes: vec![BTreeMap::new(); rows.len()],
        sides: BTreeMap::new(),
        held: BTreeMap::new(),
        far: right + 8 * 4000,
    };
    for b in bridges {
        if let Some((from, to)) = b.words {
            r.held.entry(b.row).or_default().push((from - 4, to + 4));
        }
    }
    r.connect(wires)?;
    r.stubs();
    r.straighten();
    r.untangle()?;
    r.tracks();
    Ok(r.finish(wires, bridges))
}

fn center(s: &Spot) -> i32 {
    (s.from + s.to) / 2
}

impl Router<'_> {
    /// Where lines may pass these rows, from left to right.
    fn openings(&self, (row, last): (usize, usize), owner: Owner) -> Vec<(i32, i32)> {
        let Some(rows) = self.rows.get(row..=last) else {
            return Vec::new();
        };
        let mut blocked: Vec<(i32, i32)> = Vec::new();
        let mut bounds = (STEP, self.far);
        for (i, r) in rows.iter().enumerate() {
            match owner {
                Owner::Frame(f) => match r.frames.iter().find(|x| x.2 == f) {
                    Some(x) => bounds = (x.0 + STEP, x.1 - STEP),
                    None => return Vec::new(),
                },
                Owner::Outside => blocked.extend(r.frames.iter().map(|f| (f.0, f.1))),
            }
            blocked.extend(
                r.items
                    .iter()
                    .filter(|i| i.owner == owner)
                    .map(|i| (i.from, i.to)),
            );
            blocked.extend(
                self.held
                    .get(&(row + i))
                    .into_iter()
                    .flatten()
                    .map(|h| (h.0 - 4, h.1 + 4)),
            );
        }
        blocked.sort_unstable();
        let (from, to) = bounds;
        let mut out = Vec::new();
        let mut at = from;
        for (a, b) in blocked {
            if b < from || a > to {
                continue;
            }
            if a - STEP >= at {
                out.push((at, a - STEP));
            }
            at = at.max(b + STEP);
        }
        if at <= to {
            out.push((at, to));
        }
        // On the lattice.
        out.iter()
            .map(|(a, b)| ((a + 7).div_euclid(8) * 8, b.div_euclid(8) * 8))
            .filter(|(a, b)| a <= b)
            .collect()
    }

    /// The free place in an opening that is nearest to `x`.
    fn free(&self, rows: (usize, usize), open: (i32, i32), x: i32) -> Option<i32> {
        let used = self.passes.get(rows.0..=rows.1)?;
        let start = x.clamp(open.0, open.1).div_euclid(8) * 8;
        (0..)
            .map(|n| n * STEP)
            .take_while(|d| start - d >= open.0 || start + d <= open.1)
            .flat_map(|d| [start + d, start - d])
            .find(|x| (open.0..=open.1).contains(x) && used.iter().all(|u| !u.contains_key(x)))
    }

    fn turn(&mut self, net: usize, channel: usize, owner: Owner) -> usize {
        let next = self.turns.len();
        let t = *self.turn_at.entry((net, channel, owner)).or_insert(next);
        if t == next {
            self.turns.push(Turn {
                channel,
                ..Turn::default()
            });
        }
        t
    }

    fn connect(&mut self, wires: &[Wire]) -> Result<(), Trouble> {
        // Short ways first, so that they get the straight places.
        let span = |w: &Wire| {
            let row = |c: usize| self.spots.get(&c).map_or(0, |s| s.row);
            row(w.up).abs_diff(w.apex) + row(w.down).abs_diff(w.apex)
        };
        let mut longest: BTreeMap<usize, usize> = BTreeMap::new();
        for w in wires {
            let e = longest.entry(w.net).or_default();
            *e = (*e).max(span(w));
        }
        let mut order: Vec<&Wire> = wires.iter().collect();
        order.sort_by_key(|w| {
            let x = |c: usize| self.spots.get(&c).map_or(0, center);
            (
                longest.get(&w.net).copied(),
                w.net,
                span(w),
                (x(w.up) - x(w.down)).abs(),
                w.down,
            )
        });
        for w in order {
            let aim = self.spots.get(&w.up).map_or(0, center);
            for (first, cell) in [(true, w.up), (false, w.down)] {
                if first || !self.stub.contains_key(&(w.net, cell, false)) {
                    self.reach(w, cell, first, aim)?;
                }
            }
        }
        Ok(())
    }

    /// Joins a cell to its net.
    fn reach(&mut self, w: &Wire, cell: usize, up: bool, aim: i32) -> Result<(), Trouble> {
        if self.stub.contains_key(&(w.net, cell, up)) {
            return Ok(());
        }
        let Some(spot) = self.spots.get(&cell).copied() else {
            return Err(Trouble::Stuck);
        };
        let x = center(&spot);
        let piece = self.pieces.len();
        self.stub.insert((w.net, cell, up), piece);
        if spot.row < w.apex {
            let t = self.turn(w.net, w.apex, Owner::Outside.within(&spot, w.apex));
            self.pieces.push(Piece {
                net: w.net,
                x,
                row: spot.row,
                last: spot.row,
                kind: PieceKind::Bottom(cell),
                toward: t,
            });
            self.turns[t].above.push(piece);
            self.sides.entry((cell, false)).or_default().push(piece);
            return Ok(());
        }
        // Up from the top of the cell, row by row, to where the net already is.
        let owner = |channel: usize| Owner::Outside.within(&spot, channel);
        let mut goal = spot.row;
        while goal > w.apex && !self.turn_at.contains_key(&(w.net, goal, owner(goal))) {
            goal -= 1;
        }
        let aim = match self.turn_at.get(&(w.net, goal, owner(goal))) {
            Some(t) => {
                let xs = self.turns[*t]
                    .above
                    .iter()
                    .chain(&self.turns[*t].below)
                    .map(|p| self.pieces[*p].x);
                let (lo, hi) = xs.fold((i32::MAX, i32::MIN), |(lo, hi), x| (lo.min(x), hi.max(x)));
                if lo <= hi { x.clamp(lo, hi) } else { aim }
            }
            None => aim,
        };
        let way = self.climb(&spot, goal, x, aim)?;
        let t = self.turn(w.net, spot.row, owner(spot.row));
        self.pieces.push(Piece {
            net: w.net,
            x,
            row: spot.row,
            last: spot.row,
            kind: PieceKind::Top(cell),
            toward: t,
        });
        self.turns[t].below.push(piece);
        self.sides.entry((cell, true)).or_default().push(piece);
        let mut from = t;
        for ((row, last), x) in way {
            let t = self.turn(w.net, row, owner(row));
            let piece = self.pieces.len();
            let kind = PieceKind::Pass(self.pass_owner(&spot, row));
            self.pieces.push(Piece {
                net: w.net,
                x,
                row,
                last,
                kind,
                toward: t,
            });
            for used in &mut self.passes[row..=last] {
                used.insert(x, piece);
            }
            self.turns[from].above.push(piece);
            self.turns[from].toward = Some(piece);
            self.turns[t].below.push(piece);
            from = t;
        }
        Ok(())
    }

    fn pass_owner(&self, spot: &Spot, row: usize) -> Owner {
        if row >= spot.title {
            spot.owner
        } else {
            Owner::Outside
        }
    }

    /// The best places to pass the rows above a cell up to a channel: few
    /// bends, and little way sideways.
    fn climb(&self, spot: &Spot, goal: usize, x: i32, aim: i32) -> Result<Vec<Climbed>, Trouble> {
        const BEND: i32 = 60;
        let cost = |a: i32, b: i32| (a - b).abs() + if a == b { 0 } else { BEND };
        // For each row: a place, what it takes to get there, and from where.
        let mut layers: Vec<Vec<(i32, i32, usize)>> = vec![vec![(x, 0, 0)]];
        let mut rows: Vec<(usize, usize)> = Vec::new();
        for row in (goal..spot.row).rev() {
            if rows.last().is_some_and(|r| r.0 <= row) {
                continue;
            }
            let band = self.rows.get(row).and_then(|r| r.band);
            rows.push(
                band.filter(|_| self.pass_owner(spot, row) == Owner::Outside)
                    .unwrap_or((row, row)),
            );
        }
        for row in &rows {
            let owner = self.pass_owner(spot, row.0);
            let open = self.openings(*row, owner);
            let mut places: BTreeSet<i32> = BTreeSet::new();
            for near in [x, aim] {
                let mut by: Vec<&(i32, i32)> = open.iter().collect();
                by.sort_by_key(|o| (near - near.clamp(o.0, o.1)).abs());
                places.extend(by.iter().take(8).filter_map(|o| self.free(*row, **o, near)));
            }
            if places.is_empty() {
                places.extend(open.iter().filter_map(|o| self.free(*row, *o, x)));
            }
            let last = layers.last().map_or(&[][..], Vec::as_slice);
            let next: Vec<(i32, i32, usize)> = places
                .iter()
                .filter_map(|p| {
                    // Straight on as long as it goes: of two ways that cost
                    // the same, the one that turns nearer to the cell.
                    let best = last
                        .iter()
                        .enumerate()
                        .min_by_key(|(_, l)| (l.1 + cost(l.0, *p), (l.0 - aim).abs()))?;
                    Some((*p, best.1.1 + cost(best.1.0, *p), best.0))
                })
                .collect();
            if next.is_empty() {
                return Err(match owner {
                    Owner::Frame(f) => Trouble::Narrow(f),
                    Owner::Outside => Trouble::Stuck,
                });
            }
            layers.push(next);
        }
        let last = layers.last().map_or(&[][..], Vec::as_slice);
        let mut at = last
            .iter()
            .enumerate()
            .min_by_key(|(_, l)| (l.1 + cost(l.0, aim), (l.0 - aim).abs()))
            .map_or(0, |b| b.0);
        let mut way = Vec::new();
        for (layer, row) in layers.iter().skip(1).zip(&rows).rev() {
            let Some((x, _, from)) = layer.get(at) else {
                return Err(Trouble::Stuck);
            };
            way.push((*row, *x));
            at = *from;
        }
        way.reverse();
        Ok(way)
    }

    /// The turn at the channel end of a piece that is not `toward`: only a
    /// pass has one.
    fn touches(&self, piece: usize) -> Vec<(usize, bool)> {
        // Channel, and whether the piece comes into it from above.
        let p = &self.pieces[piece];
        match p.kind {
            PieceKind::Top(_) => vec![(p.row, false)],
            PieceKind::Bottom(_) => vec![(p.row + 1, true)],
            PieceKind::Pass(_) => vec![(p.row, false), (p.last + 1, true)],
        }
    }

    /// Spreads the lines over the side of a box, in the order in which they
    /// go away to the left and to the right.
    fn stubs(&mut self) {
        let sides: Vec<((usize, bool), Vec<usize>)> =
            self.sides.iter().map(|(k, v)| (*k, v.clone())).collect();
        for ((cell, _), mut of) in sides {
            let Some(spot) = self.spots.get(&cell) else {
                continue;
            };
            let middle = center(spot);
            let to = |p: usize| {
                let t = &self.turns[self.pieces[p].toward];
                let xs: Vec<i32> = t
                    .above
                    .iter()
                    .chain(&t.below)
                    .filter(|o| **o != p)
                    .map(|o| self.pieces[*o].x)
                    .collect();
                let n = i32::try_from(xs.len()).unwrap_or(1).max(1);
                xs.iter().sum::<i32>() / n
            };
            of.sort_by_key(|p| (to(*p), self.pieces[*p].net));
            let n = i32::try_from(of.len()).unwrap_or(1);
            let room = (spot.to - spot.from) / 2 - 16;
            // Two are far enough apart for words on both.
            let gap = if n == 2 { Some(48) } else { None }
                .into_iter()
                .chain([32, 16])
                .find(|g| (n - 1) * g <= room * 2)
                .unwrap_or(8);
            let first = if gap == 8 {
                -(n / 2) * 8
            } else {
                -(n - 1) * gap / 2
            };
            for (i, p) in of.iter().enumerate() {
                let i = i32::try_from(i).unwrap_or(0);
                self.pieces[*p].x = middle + first + i * gap;
            }
        }
    }

    /// Whether a piece could be at this x as far as its own row goes, with
    /// this much room to others on the same side of a box.
    fn fits(&self, piece: usize, x: i32, room: i32) -> bool {
        let p = &self.pieces[piece];
        match p.kind {
            PieceKind::Pass(owner) => {
                self.passes[p.row..=p.last]
                    .iter()
                    .all(|u| u.get(&x).is_none_or(|o| *o == piece))
                    && self
                        .openings((p.row, p.last), owner)
                        .iter()
                        .any(|o| (o.0..=o.1).contains(&x))
            }
            PieceKind::Top(cell) | PieceKind::Bottom(cell) => {
                let side = (cell, matches!(p.kind, PieceKind::Top(_)));
                let within = self
                    .spots
                    .get(&cell)
                    .is_some_and(|s| x >= s.from + 16 && x <= s.to - 16);
                let others = self.sides.get(&side).into_iter().flatten();
                within
                    && others
                        .filter(|o| **o != piece)
                        .all(|o| (self.pieces[*o].x - x).abs() >= room)
            }
        }
    }

    fn shift(&mut self, piece: usize, x: i32) {
        let p = &mut self.pieces[piece];
        if matches!(p.kind, PieceKind::Pass(_)) {
            for used in &mut self.passes[p.row..=p.last] {
                used.remove(&p.x);
                used.insert(x, piece);
            }
        }
        p.x = x;
    }

    /// Takes out small steps to the side.
    fn straighten(&mut self) {
        for _ in 0..3 {
            for t in 0..self.turns.len() {
                let (&[a], &[b]) = (self.turns[t].above.as_slice(), self.turns[t].below.as_slice()) else {
                    continue;
                };
                let (x, y) = (self.pieces[a].x, self.pieces[b].x);
                let passes = |p: usize| matches!(self.pieces[p].kind, PieceKind::Pass(_));
                let near = if passes(a) || passes(b) { 40 } else { 24 };
                if x == y || (x - y).abs() > near {
                    continue;
                }
                // A place to pass moves before a line at a box does.
                let tries = if passes(a) && !passes(b) {
                    [(a, y), (b, x)]
                } else {
                    [(b, x), (a, y)]
                };
                if let Some((p, x)) = tries.into_iter().find(|(p, x)| self.fits(*p, *x, 16)) {
                    self.shift(p, x);
                }
            }
        }
    }

    /// The turns of each channel.
    fn channels(&self) -> Vec<Vec<usize>> {
        let mut out = vec![Vec::new(); self.rows.len() + 1];
        for (i, t) in self.turns.iter().enumerate() {
            out[t.channel].push(i);
        }
        out
    }

    fn xs(&self, turn: usize) -> impl Iterator<Item = i32> + '_ {
        let t = &self.turns[turn];
        t.above.iter().chain(&t.below).map(|p| self.pieces[*p].x)
    }

    fn reach_of(&self, turn: usize) -> (i32, i32) {
        self.xs(turn)
            .fold((i32::MAX, i32::MIN), |(lo, hi), x| (lo.min(x), hi.max(x)))
    }

    /// Places where one line comes from above and another from below:
    /// the first must turn before the second does.
    fn meetings(&self, channel: &[usize]) -> Vec<(usize, usize, usize, usize)> {
        let mut from_above: BTreeMap<i32, (usize, usize)> = BTreeMap::new();
        for t in channel {
            from_above.extend(self.turns[*t].above.iter().map(|p| (self.pieces[*p].x, (*t, *p))));
        }
        let mut out = Vec::new();
        for t in channel {
            for p in &self.turns[*t].below {
                if let Some((u, q)) = from_above.get(&self.pieces[*p].x)
                    && u != t
                {
                    out.push((*u, *t, *q, *p));
                }
            }
        }
        out
    }

    /// Moves lines until no two in a channel each have to turn before the
    /// other.
    fn untangle(&mut self) -> Result<(), Trouble> {
        let channels = self.channels();
        for _ in 0..20 {
            let mut calm = true;
            for channel in &channels {
                let mut tries = 0;
                while let Some((above, below)) = self.knot(channel) {
                    calm = false;
                    tries += 1;
                    let moved = [below, above]
                        .into_iter()
                        .find_map(|p| self.elsewhere(p).map(|x| (p, x)));
                    match moved {
                        Some((p, x)) if tries < 400 => self.shift(p, x),
                        _ => return Err(self.blocked(channel)),
                    }
                }
            }
            if calm {
                return Ok(());
            }
        }
        Err(Trouble::Stuck)
    }

    fn blocked(&self, channel: &[usize]) -> Trouble {
        let mut frames = self
            .turn_at
            .iter()
            .filter(|(_, t)| channel.contains(t))
            .map(|(k, _)| k.2);
        frames
            .find_map(|o| {
                if let Owner::Frame(f) = o {
                    Some(Trouble::Narrow(f))
                } else {
                    None
                }
            })
            .unwrap_or(Trouble::Stuck)
    }

    /// Two pieces at the same x that cannot stay there.
    fn knot(&self, channel: &[usize]) -> Option<(usize, usize)> {
        let meet = self.meetings(channel);
        let straight = |t: usize| {
            let (lo, hi) = self.reach_of(t);
            lo == hi
        };
        if let Some(m) = meet.iter().find(|m| straight(m.0) || straight(m.1)) {
            return Some((m.2, m.3));
        }
        // Take away what nothing has to wait for; the rest goes in circles.
        let mut left: BTreeSet<usize> = meet.iter().flat_map(|m| [m.0, m.1]).collect();
        loop {
            let waits: BTreeSet<usize> = meet
                .iter()
                .filter(|m| left.contains(&m.0) && left.contains(&m.1))
                .map(|m| m.1)
                .collect();
            let leads: BTreeSet<usize> = meet
                .iter()
                .filter(|m| left.contains(&m.0) && left.contains(&m.1))
                .map(|m| m.0)
                .collect();
            let keep: BTreeSet<usize> = waits.intersection(&leads).copied().collect();
            if keep.len() == left.len() {
                break;
            }
            left = keep;
        }
        meet.iter()
            .find(|m| left.contains(&m.0) && left.contains(&m.1))
            .map(|m| (m.2, m.3))
    }

    /// Another place for a piece, where it meets nothing.
    fn elsewhere(&self, piece: usize) -> Option<i32> {
        let p = self.pieces[piece];
        let mut taken: BTreeSet<i32> = BTreeSet::new();
        for (channel, from_above) in self.touches(piece) {
            for t in self.turns.iter().filter(|t| t.channel == channel) {
                let other = if from_above { &t.below } else { &t.above };
                taken.extend(other.iter().map(|o| self.pieces[*o].x));
            }
        }
        let near: Vec<i32> = match p.kind {
            PieceKind::Pass(owner) => {
                let open = self.openings((p.row, p.last), owner);
                let mut all: Vec<i32> = open
                    .iter()
                    .flat_map(|(a, b)| (*a..=(*b).min(p.x.max(*a) + 800)).step_by(8))
                    .filter(|x| (x - p.x).abs() < 4000)
                    .collect();
                all.sort_by_key(|x| ((x - p.x).abs(), *x));
                all
            }
            _ => (1..60).flat_map(|n| [p.x + n * 8, p.x - n * 8]).collect(),
        };
        [16, 8].iter().find_map(|room| {
            near.iter()
                .copied()
                .find(|x| *x != p.x && !taken.contains(x) && self.fits(piece, *x, *room))
        })
    }

    /// Gives every line that runs sideways a track, so that few cross.
    fn tracks(&mut self) {
        for channel in self.channels() {
            let meet: BTreeSet<(usize, usize)> = self.meetings(&channel).iter().map(|m| (m.0, m.1)).collect();
            let all: Vec<(usize, i32, i32)> = channel
                .iter()
                .map(|t| (*t, self.reach_of(*t).0, self.reach_of(*t).1))
                .filter(|(_, lo, hi)| lo < hi)
                .collect();
            let within = |of: &[usize], lo: i32, hi: i32| {
                let n = of
                    .iter()
                    .filter(|p| (lo..=hi).contains(&self.pieces[**p].x))
                    .count();
                i32::try_from(n).unwrap_or(0)
            };
            // How many crossings there are more with i above j than below it.
            let n = all.len();
            let mut worse = vec![0; n * n];
            for (i, a) in all.iter().enumerate() {
                for (j, b) in all
                    .iter()
                    .enumerate()
                    .filter(|(j, b)| *j != i && a.1 <= b.2 && b.1 <= a.2)
                {
                    let over =
                        within(&self.turns[a.0].below, b.1, b.2) + within(&self.turns[b.0].above, a.1, a.2);
                    let under =
                        within(&self.turns[b.0].below, a.1, a.2) + within(&self.turns[a.0].above, b.1, b.2);
                    worse[i * n + j] = over - under;
                }
            }
            let mut left: Vec<usize> = (0..n).collect();
            let mut done: Vec<(usize, i32)> = Vec::new();
            while !left.is_empty() {
                let ready = left
                    .iter()
                    .copied()
                    .filter(|i| !left.iter().any(|j| meet.contains(&(all[*j].0, all[*i].0))));
                let best = ready.min_by_key(|i| (left.iter().map(|j| worse[i * n + j]).sum::<i32>(), *i));
                let Some(i) = best.or(left.first().copied()) else {
                    break;
                };
                left.retain(|x| *x != i);
                let near = |j: usize| all[j].1 <= all[i].2 + 16 && all[i].1 <= all[j].2 + 16;
                let track = done
                    .iter()
                    .filter(|(j, _)| near(*j))
                    .map(|d| d.1 + 1)
                    .max()
                    .unwrap_or(0);
                done.push((i, track));
            }
            for (i, track) in done {
                self.turns[all[i].0].track = Some(track);
            }
        }
    }

    /// Room for the words of lines, right above the boxes they lead to.
    fn labels(&self, wires: &[Wire]) -> BTreeMap<usize, (i32, i32)> {
        let mut rooms: BTreeMap<usize, (i32, i32)> = BTreeMap::new();
        // By channel and row of words: what is taken.
        let mut taken: BTreeMap<(usize, i32), Vec<i32>> = BTreeMap::new();
        for (i, w) in wires.iter().enumerate().filter(|(_, w)| w.words) {
            let Some(&piece) = self.stub.get(&(w.net, w.down, false)) else {
                continue;
            };
            let p = self.pieces[piece];
            let (PieceKind::Top(cell), Some(spot)) = (p.kind, self.spots.get(&w.down)) else {
                continue;
            };
            let others: Vec<i32> = self
                .turns
                .iter()
                .filter(|t| t.channel == p.row)
                .flat_map(|t| &t.below)
                .filter(|o| **o != piece)
                .map(|o| self.pieces[*o].x)
                .collect();
            debug_assert_eq!(cell, w.down);
            let shifts = [0, 8, -8, 16, -16, 24, -24, 32, -32];
            let spot_for = (0..2)
                .flat_map(|line| shifts.map(|s| (line, p.x - WORDS.0 / 2 + s)))
                .find(|(line, x)| {
                    *x >= spot.from - 12
                        && x + WORDS.0 <= spot.to + 12
                        && others.iter().all(|o| *o < x - 3 || *o > x + WORDS.0 + 3)
                        && taken
                            .get(&(p.row, *line))
                            .into_iter()
                            .flatten()
                            .all(|t| (t - x).abs() >= WORDS.0 + 4)
                });
            if let Some((line, x)) = spot_for {
                taken.entry((p.row, line)).or_default().push(x);
                rooms.insert(i, (line, x));
            }
        }
        rooms
    }

    fn finish(&self, wires: &[Wire], bridges: &[Bridge]) -> Routed {
        let mut labels = self.labels(wires);
        let row = |i: usize| wires.get(i).and_then(|w| self.spots.get(&w.down)).map(|s| s.row);
        let mut lines = vec![0; self.rows.len() + 1];
        // One row for words wherever there may be some, so that it is there
        // when they are.
        for i in (0..wires.len()).filter(|i| wires[*i].words) {
            if let Some(r) = row(i) {
                lines[r] = lines[r].max(1);
            }
        }
        for (i, (line, _)) in &labels {
            if let Some(r) = row(*i) {
                lines[r] = lines[r].max(line + 1);
            }
        }
        let mut tracks = vec![0; self.rows.len() + 1];
        for t in &self.turns {
            tracks[t.channel] = tracks[t.channel].max(t.track.map_or(0, |n| n + 1));
        }
        let mut tops = Vec::new();
        let mut channels = Vec::new();
        let mut above = Vec::new();
        let mut spread = Vec::new();
        let mut y = 0;
        for i in 0..=self.rows.len() {
            channels.push(y);
            let least = self.rows.get(i).map_or(20, |r| r.above);
            let kept = self.rows.get(i).map_or(0, |r| r.kept);
            let need = |lines: i32, (pad, step): (i32, i32)| {
                let run = if tracks[i] > 0 {
                    (tracks[i] - 1) * step + 2 * pad
                } else {
                    0
                };
                let least = if kept > 0 { 0 } else { least };
                least.max(run).max(24 * i32::from(lines > 0)) + lines * WORDS_ROW
            };
            // What was enough stays as it is, even if lines have to come
            // closer or words have to go. Else there is room for one line
            // more than now, so that the next one moves nothing.
            let ways = [LOOSE, TIGHT, TIGHTEST]
                .into_iter()
                .flat_map(|t| (0..=lines[i]).rev().map(move |n| (n, t)));
            let fits = ways
                .into_iter()
                .find(|(n, t)| need(*n, *t) <= kept)
                .filter(|_| kept > 0);
            let room = if let Some((n, tight)) = fits {
                lines[i] = n;
                spread.push(tight);
                kept
            } else {
                spread.push(LOOSE);
                need(lines[i], LOOSE) + if tracks[i] > 0 { TRACK } else { 0 }
            };
            above.push(room);
            y += room;
            if let Some(r) = self.rows.get(i) {
                tops.push(y);
                y += r.height;
            }
        }
        labels.retain(|i, (line, _)| row(*i).is_some_and(|r| *line < lines[r]));
        let mut right = 0;
        // From a cell to the apex: where it turns.
        let way = |net: usize, cell: usize, up: bool| {
            let mut out: Vec<(i32, usize)> = Vec::new();
            let mut at = self.stub.get(&(net, cell, up)).copied();
            while let Some(p) = at {
                out.push((self.pieces[p].x, self.pieces[p].toward));
                at = self.turns[self.pieces[p].toward].toward;
            }
            out
        };
        let edge = |cell: usize, apex: usize| {
            self.spots.get(&cell).map_or(0, |s| {
                let top = tops.get(s.row).copied().unwrap_or(0)
                    + (self.rows.get(s.row).map_or(0, |r| r.height) - s.height) / 2;
                if s.row < apex { top + s.height } else { top }
            })
        };
        let level = |t: usize| {
            let turn = &self.turns[t];
            let (pad, step) = spread.get(turn.channel).copied().unwrap_or(LOOSE);
            channels[turn.channel] + pad + turn.track.unwrap_or(0) * step
        };
        let mut out = Routed {
            tops: tops.clone(),
            above,
            height: y,
            ..Routed::default()
        };
        for (i, w) in wires.iter().enumerate() {
            let (a, mut b) = (way(w.net, w.up, true), way(w.net, w.down, false));
            // Both ways meet in the first turn they share.
            let meet = a
                .iter()
                .position(|(_, t)| b.iter().any(|(_, u)| u == t))
                .unwrap_or(0);
            let turn = a.get(meet).map_or(0, |m| m.1);
            b.truncate(b.iter().position(|(_, t)| *t == turn).map_or(0, |n| n + 1));
            let mut path = vec![(a.first().map_or(0, |p| p.0), edge(w.up, w.apex))];
            for (n, (x, t)) in a.iter().enumerate().take(meet + 1) {
                let next = if n < meet { a.get(n + 1) } else { b.last() };
                path.push((*x, level(*t)));
                path.push((next.map_or(*x, |p| p.0), level(*t)));
            }
            for n in (0..b.len().saturating_sub(1)).rev() {
                path.push((b[n + 1].0, level(b[n].1)));
                path.push((b[n].0, level(b[n].1)));
            }
            path.push((b.first().map_or(0, |p| p.0), edge(w.down, w.apex)));
            right = path.iter().map(|p| p.0).max().unwrap_or(0).max(right);
            let words = labels.get(&i).and_then(|(line, x)| {
                let s = self.spots.get(&w.down)?;
                let y = edge(w.down, w.apex).min(tops.get(s.row).copied()?) - 8 - WORDS.1 - line * WORDS_ROW;
                Some((*x, y, WORDS.0, WORDS.1))
            });
            out.wires.push(Way {
                path: simple(&path),
                words,
            });
        }
        for b in bridges {
            let (Some(l), Some(r)) = (self.spots.get(&b.left), self.spots.get(&b.right)) else {
                continue;
            };
            let y = tops.get(b.row).copied().unwrap_or(0) + self.rows.get(b.row).map_or(0, |r| r.height) / 2;
            let words = b.words.map(|(from, to)| (from, y - 8, to - from, 16));
            out.bridges.push(Way {
                path: vec![(l.to, y), (r.from, y)],
                words,
            });
        }
        out.right = right;
        out
    }
}

impl Owner {
    /// Who owns a channel on the way of this cell out of its frame.
    fn within(self, spot: &Spot, channel: usize) -> Self {
        if channel > spot.title { spot.owner } else { self }
    }
}

/// Without points that are no corners.
fn simple(path: &[(i32, i32)]) -> Vec<(i32, i32)> {
    let mut out: Vec<(i32, i32)> = Vec::new();
    for p in path {
        if out.last() == Some(p) {
            continue;
        }
        if let [.., a, b] = out[..]
            && ((a.0 == b.0 && b.0 == p.0) || (a.1 == b.1 && b.1 == p.1))
        {
            out.pop();
        }
        if out.last() != Some(p) {
            out.push(*p);
        }
    }
    out
}
