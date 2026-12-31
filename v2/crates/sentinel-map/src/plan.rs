//! From devices and cables to what is drawn: which row each device is in,
//! which boxes there are, and which lines between them. Nothing here knows
//! about pixels, and nothing depends on the order the data came in.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use serde::{Deserialize, Serialize};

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
    pub named: bool,
}

/// Where cells stand together.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum Ground {
    /// Above all sites, without a frame.
    Shared,
    /// In the frame of a site, or of the devices without one.
    Site(Option<i64>),
}

/// A ground of this map.
#[derive(Debug, Clone)]
pub struct Block {
    pub ground: Ground,
    pub main: bool,
}

/// What is drawn.
#[derive(Debug, Clone, Default)]
pub struct Plan {
    pub blocks: Vec<Block>,
    pub cells: Vec<Cell>,
    pub joins: Vec<Join>,
    /// The block that the others stand around.
    pub center: Option<usize>,
}

impl Plan {
    /// Of a line from one block to another: the cell it goes out from, and
    /// the one it goes to. What all share comes first, then the cell with
    /// the most such lines.
    pub fn outward(&self, join: &Join, lines: &[usize]) -> (usize, usize) {
        let rank = |c: usize| {
            let block = &self.blocks[self.cells[c].block];
            (
                block.ground == Ground::Shared,
                lines[c],
                block.main,
                std::cmp::Reverse(c),
            )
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

/// A device with what is known about its place in the network.
pub struct Dev {
    pub id: i64,
    pub site: Option<i64>,
    kind: Kind,
    said: Option<Tier>,
    pub tier: Tier,
    /// How far down in a chain of access switches.
    depth: usize,
    /// Devices of the same site it has a cable to.
    pub near: BTreeSet<usize>,
    /// And those of others.
    pub far: BTreeSet<usize>,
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

impl Dev {
    /// The row it belongs in as long as nothing else decides that.
    pub fn row(&self) -> usize {
        row(self.tier, self.depth)
    }

    /// Whether it has a cable to anything.
    pub fn linked(&self) -> bool {
        !self.near.is_empty() || !self.far.is_empty()
    }
}

/// All devices of a network, the lowest id first, and the site whose upper
/// rows the others hang from.
pub struct Survey {
    pub devices: Vec<Dev>,
    pub hub: Option<Option<i64>>,
    /// All of them stand on shared ground.
    pub whole: bool,
    main: BTreeSet<Option<i64>>,
}

/// Looks at a network. The site that all hang from is found once and then
/// stays: `hub` is what was found before.
pub fn survey(network: &Network, hub: Option<Option<Option<i64>>>) -> Survey {
    let mut all = devices(network);
    let main: BTreeSet<Option<i64>> = network
        .sites
        .iter()
        .filter(|s| s.main)
        .map(|s| Some(s.id))
        .collect();
    tiers(&mut all, &main);
    let upper = |d: &Dev| d.kind != Kind::Internet && d.tier <= Tier::Core;
    let with_top: BTreeSet<Option<i64>> = all.iter().filter(|d| upper(d)).map(|d| d.site).collect();
    let found = match with_top.first() {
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
    // A site that somebody put in the middle keeps all it has in its frame.
    let hub = hub
        .unwrap_or(found)
        .filter(|h| h.is_none() || *h != network.center);
    Survey {
        devices: all,
        hub,
        main,
        whole: network.whole,
    }
}

impl Survey {
    /// The site with links to the most other sites, when there is just one
    /// such. None when the upper rows of a site stand above all others anyway.
    pub fn busiest(&self) -> Option<i64> {
        if self.whole || self.hub.is_some() {
            return None;
        }
        let mut next: BTreeMap<i64, BTreeSet<i64>> = BTreeMap::new();
        for d in &self.devices {
            if let Some(site) = d.site {
                let others = d.far.iter().filter_map(|f| self.devices[*f].site);
                next.entry(site).or_default().extend(others);
            }
        }
        let most = next.values().map(BTreeSet::len).max().filter(|n| *n > 0)?;
        let mut with = next.iter().filter(|(_, n)| n.len() == most);
        match (with.next(), with.next()) {
            (Some((site, _)), None) => Some(*site),
            _ => None,
        }
    }

    /// What all sites share stands above them, without a frame: the internet
    /// when it is in no site, and the upper rows of the one site that the
    /// others hang from.
    pub fn ground(&self, d: &Dev) -> Ground {
        let shared = match self.hub {
            Some(site) if d.site == site => d.tier <= Tier::Core,
            _ => d.kind == Kind::Internet && d.site.is_none(),
        };
        if shared || self.whole {
            Ground::Shared
        } else {
            Ground::Site(d.site)
        }
    }

    /// Whether a device may stay on this ground.
    pub fn belongs(&self, d: &Dev, ground: Ground) -> bool {
        match ground {
            Ground::Site(site) => !self.whole && d.site == site,
            Ground::Shared => self.ground(d) == Ground::Shared || self.hub == Some(d.site),
        }
    }

    pub fn block(&self, ground: Ground) -> Block {
        Block {
            ground,
            main: match ground {
                Ground::Shared => true,
                Ground::Site(site) => self.main.contains(&site),
            },
        }
    }

    /// For a switch with nothing below it, what it hangs from. Those with
    /// the same above them stand together, and may be folded.
    pub fn leaf(&self, i: usize) -> Option<Vec<usize>> {
        let d = &self.devices[i];
        let ground = self.ground(d);
        let leaf = d.tier == Tier::Access
            && d.linked()
            && d.near.union(&d.far).all(|n| {
                let n = &self.devices[*n];
                self.ground(n) == ground && n.row() < d.row()
            });
        leaf.then(|| d.near.union(&d.far).copied().collect())
    }
}

/// Plans a map from nothing. A row of switches with nothing below them that
/// is longer than `fold` ends in a box with the rest.
pub fn plan(network: &Network, survey: &Survey, fold: usize) -> Plan {
    let all = &survey.devices;
    let grounds: BTreeSet<Ground> = all.iter().map(|d| survey.ground(d)).collect();
    let mut plan = Plan {
        blocks: grounds.iter().map(|g| survey.block(*g)).collect(),
        ..Plan::default()
    };
    let number: BTreeMap<Ground, usize> = grounds.into_iter().enumerate().map(|(i, g)| (g, i)).collect();
    let blocks: Vec<usize> = all
        .iter()
        .map(|d| number.get(&survey.ground(d)).copied().unwrap_or(0))
        .collect();

    // Devices with nothing below them, by the ones above.
    let mut grids: BTreeMap<(usize, usize, Vec<usize>), Vec<usize>> = BTreeMap::new();
    for (i, d) in all.iter().enumerate() {
        if let Some(above) = survey.leaf(i) {
            grids.entry((blocks[i], d.row(), above)).or_default().push(i);
        }
    }
    let mut cell = |of: &[usize], grid| {
        let Some(&first) = of.first() else { return };
        plan.cells.push(Cell {
            devices: of.iter().map(|d| all[*d].id).collect(),
            tier: all[first].tier,
            row: all[first].row(),
            block: blocks[first],
            units: 2,
            grid,
        });
    };
    let mut in_grid = vec![false; all.len()];
    for (g, of) in grids.values().enumerate() {
        let shown = shown(of.len(), fold);
        for d in &of[..shown] {
            cell(&[*d], Some(g));
        }
        cell(&of[shown..], Some(g));
        for d in of {
            in_grid[*d] = true;
        }
    }
    for d in (0..all.len()).filter(|d| !in_grid[*d]) {
        cell(&[d], None);
    }
    plan.join(network);
    for (c, units) in plan.needs().into_iter().enumerate() {
        plan.cells[c].units = units;
    }
    plan
}

/// How many of so many switches have a box of their own.
pub fn shown(of: usize, fold: usize) -> usize {
    if of > fold.max(1) { fold.max(1) - 1 } else { of }
}

impl Plan {
    /// One line for all cables between two cells.
    pub fn join(&mut self, network: &Network) {
        let cells = &self.cells;
        let place: BTreeMap<i64, usize> = cells
            .iter()
            .enumerate()
            .flat_map(|(c, cell)| cell.devices.iter().map(move |d| (*d, c)))
            .collect();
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
            let key = |c: usize| (cells[c].row, cells[c].devices.first().copied(), c);
            let (a, b) = if key(a) < key(b) { (a, b) } else { (b, a) };
            let join = joins.entry((a, b)).or_insert(Join {
                a,
                b,
                links: Vec::new(),
                standby: true,
                pair: true,
                named: false,
            });
            join.links.push(l.id);
            join.standby &= l.standby;
            join.pair &= l.pair;
            join.named |= l.named;
        }
        self.joins = joins.into_values().collect();
        self.joins.sort_by_key(|j| j.links.first().copied());
    }

    /// How wide each box has to be, in half columns, for the lines on one
    /// side of it.
    pub fn needs(&self) -> Vec<i32> {
        let mut up = vec![0; self.cells.len()];
        let mut beside = vec![0; self.cells.len()];
        let outward = self.outward_lines();
        for j in &self.joins {
            let (a, b) = (&self.cells[j.a], &self.cells[j.b]);
            if a.block != b.block {
                // Many that go out from here share a way.
                up[self.outward(j, &outward).1] += 1;
            } else if a.row == b.row {
                beside[j.a] += 1;
                beside[j.b] += 1;
            } else {
                up[j.b] += 1;
            }
        }
        let need = |lines: i32| (1..).map(|n| n * 2).find(|u| (u * 88 - 64) / 8 >= lines);
        up.iter()
            .zip(&beside)
            .map(|(u, b)| need(12.max(*u) + b).unwrap_or(2))
            .collect()
    }
}
