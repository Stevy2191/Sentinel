//! From devices and cables to what is drawn: which row each device is in,
//! which boxes there are, and which lines between them. Nothing here knows
//! about pixels, and nothing depends on the order the data came in.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use crate::network::{Kind, Network, Tier};

/// A box to be: one device, or several that are folded.
#[derive(Debug, Clone)]
pub struct Cell {
    /// Its devices, the lowest id first.
    pub devices: Vec<i64>,
    pub tier: Tier,
    /// Its row; rows nobody uses go away later.
    pub row: usize,
    /// Its block, as a place in [`Plan::blocks`].
    pub block: usize,
    /// Its width in half columns.
    pub units: i32,
    /// Below the same switches as others that have nothing below them: such
    /// cells stand together in a grid.
    pub grid: Option<usize>,
}

/// Every cable between the same two cells.
#[derive(Debug, Clone)]
pub struct Join {
    /// The cell further up, or the first one in the same row.
    pub a: usize,
    pub b: usize,
    pub links: Vec<i64>,
    pub standby: bool,
    pub pair: bool,
}

/// Cells that stand together: a site, or what all sites share.
#[derive(Debug, Clone)]
pub struct Block {
    /// `None` when it has no frame.
    pub frame: Option<Option<i64>>,
    pub main: bool,
}

/// What is drawn.
#[derive(Debug, Clone, Default)]
pub struct Plan {
    pub blocks: Vec<Block>,
    pub cells: Vec<Cell>,
    pub joins: Vec<Join>,
}

impl Plan {
    /// Of a line from one block to another: the cell it goes out from, and
    /// the one it goes to. What all share comes first, then the cell with
    /// the most such lines.
    pub fn outward(&self, join: &Join, lines: &[usize]) -> (usize, usize) {
        let rank = |c: usize| {
            let block = &self.blocks[self.cells[c].block];
            (block.frame.is_none(), lines[c], block.main, std::cmp::Reverse(c))
        };
        if rank(join.a) > rank(join.b) {
            (join.a, join.b)
        } else {
            (join.b, join.a)
        }
    }

    /// How many lines to other blocks each cell has.
    pub fn outward_lines(&self) -> Vec<usize> {
        let mut out = vec![0; self.cells.len()];
        for j in &self.joins {
            if self.cells[j.a].block != self.cells[j.b].block {
                out[j.a] += 1;
                out[j.b] += 1;
            }
        }
        out
    }
}

struct Dev {
    id: i64,
    site: Option<i64>,
    kind: Kind,
    said: Option<Tier>,
    tier: Tier,
    /// How far down in a chain of access switches.
    depth: usize,
    /// Devices of the same site it has a cable to.
    near: BTreeSet<usize>,
    /// And those of others.
    far: BTreeSet<usize>,
}

/// Rows of a site before anything is folded: one for each tier, and more
/// when access switches hang from one another.
fn row(tier: Tier, depth: usize) -> usize {
    match tier {
        Tier::Internet => 0,
        Tier::Edge => 1,
        Tier::Core => 2,
        Tier::Distribution => 3,
        Tier::Access => 4 + depth,
    }
}

fn devices(network: &Network) -> Vec<Dev> {
    let by_id: BTreeMap<i64, _> = network.devices.iter().map(|d| (d.id, d)).collect();
    let place: BTreeMap<i64, usize> = by_id.keys().enumerate().map(|(i, id)| (*id, i)).collect();
    let mut all: Vec<Dev> = by_id
        .values()
        .map(|d| Dev {
            id: d.id,
            site: d.site,
            kind: d.kind,
            said: match d.kind {
                Kind::Internet => Some(Tier::Internet),
                // Only the internet is in the row of the internet.
                _ if d.tier == Some(Tier::Internet) => Some(Tier::Edge),
                _ if d.tier.is_some() => d.tier,
                Kind::Router | Kind::Firewall => Some(Tier::Edge),
                Kind::Other => Some(Tier::Access),
                Kind::Switch => None,
            },
            tier: Tier::Access,
            depth: 0,
            near: BTreeSet::new(),
            far: BTreeSet::new(),
        })
        .collect();
    for l in &network.links {
        let (Some(&a), Some(&b)) = (place.get(&l.a), place.get(&l.b)) else {
            continue;
        };
        if a == b {
            continue;
        }
        let same = all[a].site == all[b].site;
        for (x, y) in [(a, b), (b, a)] {
            if same {
                all[x].near.insert(y)
            } else {
                all[x].far.insert(y)
            };
        }
    }
    all
}

/// The devices of a site that hang together, piece by piece.
fn pieces(all: &[Dev]) -> Vec<Vec<usize>> {
    let mut seen = vec![false; all.len()];
    let mut out = Vec::new();
    for start in 0..all.len() {
        if seen[start] {
            continue;
        }
        seen[start] = true;
        let mut piece = vec![start];
        let mut at = 0;
        while let Some(&d) = piece.get(at) {
            at += 1;
            for n in &all[d].near {
                if !seen[*n] {
                    seen[*n] = true;
                    piece.push(*n);
                }
            }
        }
        piece.sort_unstable();
        out.push(piece);
    }
    out
}

/// Gives every device its tier: what somebody said, else by how far it is
/// from the top of its site, and whether anything is below it.
fn tiers(all: &mut [Dev], main: &BTreeSet<Option<i64>>) {
    const FAR: usize = usize::MAX / 2;
    for piece in pieces(all) {
        let mut level: BTreeMap<usize, usize> = BTreeMap::new();
        for d in &piece {
            level.insert(*d, all[*d].said.map_or(FAR, |t| row(t, 0)));
        }
        let known = level.values().copied().min().unwrap_or(FAR);
        let open = piece.iter().copied().filter(|d| all[*d].said.is_none());
        if known == row(Tier::Distribution, 0) {
            // What several of them hang from is the core.
            let several = |d: &usize| {
                all[*d]
                    .near
                    .iter()
                    .filter(|n| level.get(n) == Some(&known))
                    .count()
            };
            let top = open
                .filter(|d| several(d) > 1)
                .max_by_key(|d| (several(d), std::cmp::Reverse(*d)));
            if let Some(d) = top {
                level.insert(d, row(Tier::Core, 0));
                all[d].said = Some(Tier::Core);
            }
        } else if known > row(Tier::Distribution, 0) {
            // Nobody said what is on top: the way to other sites, else
            // whatever has the most cables.
            let top = open.max_by_key(|d| (all[*d].far.len(), all[*d].near.len(), std::cmp::Reverse(*d)));
            if let Some(d) = top {
                let hangs = !all[d].far.is_empty() && !main.contains(&all[d].site);
                let tier = if hangs { Tier::Distribution } else { Tier::Core };
                level.insert(d, row(tier, 0));
                all[d].said = Some(tier);
            }
        }
        let mut queue: BTreeSet<(usize, usize)> = level.iter().map(|(d, l)| (*l, *d)).collect();
        while let Some((l, d)) = queue.pop_first() {
            for n in &all[d].near {
                let old = level.get(n).copied().unwrap_or(FAR);
                if all[*n].said.is_none() && l + 1 < old {
                    queue.remove(&(old, *n));
                    queue.insert((l + 1, *n));
                    level.insert(*n, l + 1);
                }
            }
        }
        for d in &piece {
            let own = level.get(d).copied().unwrap_or(FAR);
            let below = all[*d]
                .near
                .iter()
                .any(|n| level.get(n).is_some_and(|l| *l > own));
            all[*d].tier = match (all[*d].said, own) {
                (Some(t), _) => t,
                (None, 2) if below => Tier::Core,
                (None, 3) if below => Tier::Distribution,
                (None, _) => Tier::Access,
            };
        }
        // Access switches behind access switches go further down.
        let access: Vec<usize> = piece
            .iter()
            .copied()
            .filter(|d| all[*d].tier == Tier::Access)
            .collect();
        let mut queue: VecDeque<(usize, usize)> = access
            .iter()
            .filter(|d| {
                all[**d].near.iter().any(|n| all[*n].tier != Tier::Access) || !all[**d].far.is_empty()
            })
            .map(|d| (*d, 0))
            .collect();
        let mut done: BTreeSet<usize> = queue.iter().map(|q| q.0).collect();
        for d in access {
            // Only matters where a whole piece was said to be access.
            if queue.is_empty() && done.insert(d) {
                queue.push_back((d, 0));
            }
            while let Some((d, depth)) = queue.pop_front() {
                all[d].depth = depth;
                for n in all[d].near.clone() {
                    if all[n].tier == Tier::Access && done.insert(n) {
                        queue.push_back((n, depth + 1));
                    }
                }
            }
        }
    }
}

/// Plans a map. A row of switches with nothing below them that is longer
/// than `fold` ends in a box with the rest.
pub fn plan(network: &Network, fold: usize) -> Plan {
    let mut all = devices(network);
    let main: BTreeSet<Option<i64>> = network
        .sites
        .iter()
        .filter(|s| s.main)
        .map(|s| Some(s.id))
        .collect();
    tiers(&mut all, &main);

    // What all sites share stands above them, without a frame: the internet
    // when it is in no site, and the upper rows of the one site that the
    // others hang from.
    let upper = |d: &Dev| d.kind != Kind::Internet && d.tier <= Tier::Core;
    let with_top: BTreeSet<Option<i64>> = all.iter().filter(|d| upper(d)).map(|d| d.site).collect();
    let hub = match with_top.first() {
        Some(site)
            if with_top.len() == 1
                && all.iter().any(|d| {
                    d.site == *site && upper(d) && d.far.iter().any(|f| all[*f].kind != Kind::Internet)
                }) =>
        {
            Some(*site)
        }
        _ => None,
    };
    let shared = |d: &Dev| match hub {
        Some(site) if d.site == site => d.tier <= Tier::Core,
        _ => d.kind == Kind::Internet && d.site.is_none(),
    };
    let mut plan = Plan::default();
    let mut block_of: BTreeMap<Option<Option<i64>>, usize> = BTreeMap::new();
    if all.iter().any(shared) {
        plan.blocks.push(Block {
            frame: None,
            main: true,
        });
        block_of.insert(None, 0);
    }
    let own: BTreeSet<Option<i64>> = all.iter().filter(|d| !shared(d)).map(|d| d.site).collect();
    for site in own {
        block_of.insert(Some(site), plan.blocks.len());
        plan.blocks.push(Block {
            frame: Some(site),
            main: main.contains(&site),
        });
    }
    let blocks: Vec<usize> = all
        .iter()
        .map(|d| {
            block_of
                .get(&(!shared(d)).then_some(d.site))
                .copied()
                .unwrap_or(0)
        })
        .collect();

    // Devices with nothing below them, by the ones above.
    let rows: Vec<usize> = all.iter().map(|d| row(d.tier, d.depth)).collect();
    let mut grids: BTreeMap<(usize, usize, Vec<usize>), Vec<usize>> = BTreeMap::new();
    for (i, d) in all.iter().enumerate() {
        let leaf = d.tier == Tier::Access
            && d.near
                .union(&d.far)
                .all(|n| blocks[*n] == blocks[i] && rows[*n] < rows[i]);
        if leaf && !(d.near.is_empty() && d.far.is_empty()) {
            let above = d.near.union(&d.far).copied().collect();
            grids.entry((blocks[i], rows[i], above)).or_default().push(i);
        }
    }
    let mut cell_of = vec![usize::MAX; all.len()];
    let mut cell = |plan: &mut Plan, of: &[usize], grid| {
        let Some(&first) = of.first() else { return };
        for d in of {
            cell_of[*d] = plan.cells.len();
        }
        plan.cells.push(Cell {
            devices: of.iter().map(|d| all[*d].id).collect(),
            tier: all[first].tier,
            row: rows[first],
            block: blocks[first],
            units: 2,
            grid,
        });
    };
    let mut in_grid = vec![false; all.len()];
    for (g, of) in grids.values().enumerate() {
        let shown = if of.len() > fold.max(1) {
            fold.max(1) - 1
        } else {
            of.len()
        };
        for d in &of[..shown] {
            cell(&mut plan, &[*d], Some(g));
        }
        cell(&mut plan, &of[shown..], Some(g));
        for d in of {
            in_grid[*d] = true;
        }
    }
    for d in (0..all.len()).filter(|d| !in_grid[*d]) {
        cell(&mut plan, &[d], None);
    }

    // One line for all cables between two cells.
    let place: BTreeMap<i64, usize> = all.iter().zip(&cell_of).map(|(d, c)| (d.id, *c)).collect();
    let mut joins: BTreeMap<(usize, usize), Join> = BTreeMap::new();
    let mut links: Vec<_> = network.links.iter().collect();
    links.sort_by_key(|l| l.id);
    for l in links {
        let (Some(&a), Some(&b)) = (place.get(&l.a), place.get(&l.b)) else {
            continue;
        };
        if a == b {
            continue;
        }
        let key = |c: usize| (plan.cells[c].row, plan.cells[c].devices[0], c);
        let (a, b) = if key(a) < key(b) { (a, b) } else { (b, a) };
        let join = joins.entry((a, b)).or_insert(Join {
            a,
            b,
            links: Vec::new(),
            standby: true,
            pair: true,
        });
        join.links.push(l.id);
        join.standby &= l.standby;
        join.pair &= l.pair;
    }
    plan.joins = joins.into_values().collect();
    plan.joins.sort_by_key(|j| j.links.first().copied());

    // A box is as wide as the lines on one side of it need.
    let mut up = vec![0; plan.cells.len()];
    let mut beside = vec![0; plan.cells.len()];
    let outward = plan.outward_lines();
    for j in &plan.joins {
        let (a, b) = (&plan.cells[j.a], &plan.cells[j.b]);
        if a.block != b.block {
            // Many that go out from here share a way.
            up[plan.outward(j, &outward).1] += 1;
        } else if a.row == b.row {
            beside[j.a] += 1;
            beside[j.b] += 1;
        } else {
            up[j.b] += 1;
        }
    }
    for (c, cell) in plan.cells.iter_mut().enumerate() {
        while (cell.units * 88 - 64) / 8 < up[c].max(12) + beside[c] {
            cell.units += 2;
        }
    }
    plan
}
