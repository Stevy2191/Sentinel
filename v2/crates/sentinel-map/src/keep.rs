//! What a map remembers, so that things stay where they are: a slot for each
//! box inside the frame of its site, and which frame stands where. A new
//! device gets a free slot near what it is linked to; everybody else stays.
//!
//! A slot is a row and a place in it counted in half columns. Rows from
//! [`LONE`] on are the ones below everything else, for devices that nothing
//! is known to be linked to.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::hand::Put;
use crate::layout::{Arranged, Options, arrange, arrange_one, beside_or_below, deal};
use crate::network::{Network, Tier};
use crate::plan::{Cell, Ground, Plan, Survey, plan, shown, survey};

/// The first row for devices without a link.
pub const LONE: i32 = 1000;
/// How long the place of a removed device is held, in seconds.
const HELD: i64 = 7 * 24 * 3600;
/// So many new devices more than old ones are still a change of the old map.
const FEW: usize = 2;
/// The narrowest frame has room for a name with a line beside it.
const LEAST: i32 = 4;

/// Where something stands inside its frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Slot {
    /// The row.
    pub row: i32,
    /// The left edge, in half columns.
    pub column: i32,
}

/// The place of a box.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Place {
    /// Its devices: more than one are folded.
    pub devices: Vec<i64>,
    /// Where it is.
    pub slot: Slot,
    /// Its width in half columns.
    pub units: i32,
    /// Somebody put it there.
    #[serde(default)]
    pub pinned: bool,
    /// It is the "+ N more" of a row, also when it is only one so far.
    #[serde(default)]
    pub more: bool,
    /// Since when its device is gone, in unix seconds.
    #[serde(default)]
    pub gone: Option<i64>,
}

/// Something somebody wrote on the map. As high as a box.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    /// Which one.
    pub id: i64,
    /// Where it is.
    pub slot: Slot,
    /// Its width in half columns.
    pub units: i32,
}

/// A part of a frame with a name of its own. New devices do not end up in
/// it by themselves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Zone {
    /// Which one.
    pub id: i64,
    /// Its upper left corner.
    pub slot: Slot,
    /// How many rows it has.
    pub rows: i32,
    /// Its width in half columns.
    pub units: i32,
}

/// Everything in one frame, or in what all sites share.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Area {
    /// Which one.
    pub ground: Ground,
    /// Frames of the same band stand next to each other, in the order in
    /// which they are in the list.
    pub band: usize,
    /// Its width in half columns. It never gets smaller.
    pub units: i32,
    /// Every row that was ever used, so that none goes away.
    pub rows: BTreeSet<i32>,
    /// More room at the right for lines, in pixels.
    #[serde(default)]
    pub wider: i32,
    /// A line goes straight into the frame to the right.
    #[serde(default)]
    pub across: bool,
    /// The boxes.
    pub places: Vec<Place>,
    /// The notes.
    #[serde(default)]
    pub notes: Vec<Note>,
    /// The zones.
    #[serde(default)]
    pub zones: Vec<Zone>,
}

/// The site that the others stand around.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Center {
    /// Which one.
    pub site: i64,
    /// Somebody chose it. Else a new layout did.
    pub by_hand: bool,
}

/// Everything a map remembers. To be stored as it is.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Places {
    /// What was folded when it was laid out.
    pub fold: usize,
    /// The site that the others hang from, whose upper rows are shared.
    pub hub: Option<Option<i64>>,
    /// The frames, in order.
    pub areas: Vec<Area>,
    /// How high the space above each row is: band, row, pixels.
    pub heights: Vec<(usize, i32, i32)>,
    /// Boxes whose lines share a way: device, which way, standby. They keep
    /// doing so when there are fewer.
    #[serde(default)]
    pub trunks: BTreeSet<(i64, u8, bool)>,
    /// What people put somewhere, as far as it is done.
    #[serde(default)]
    pub by_hand: Vec<Put>,
    /// Where a pinned box was before.
    #[serde(default)]
    pub homes: BTreeMap<i64, Slot>,
    /// How wide it was there, in half columns. Elsewhere its lines may need
    /// more.
    #[serde(default)]
    pub home_units: BTreeMap<i64, i32>,
    /// The site in the middle.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub center: Option<Center>,
    /// How everything stood before somebody chose it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<Box<Places>>,
}

/// Why something cannot be put on the map.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Refused {
    /// The map has no such device, or no such frame.
    #[error("not on this map")]
    Unknown,
    /// Two zones would overlap, or one would cover a note in part.
    #[error("something is in the way")]
    InTheWay,
}

fn overlap(a: Slot, wide: i32, b: Slot, units: i32) -> bool {
    a.row == b.row && a.column < b.column + units && b.column < a.column + wide
}

impl Zone {
    fn holds(&self, slot: Slot, units: i32) -> bool {
        (self.slot.row..self.slot.row + self.rows).contains(&slot.row)
            && slot.column >= self.slot.column
            && slot.column + units <= self.slot.column + self.units
    }
    fn meets(&self, slot: Slot, units: i32) -> bool {
        (self.slot.row..self.slot.row + self.rows).contains(&slot.row)
            && slot.column < self.slot.column + self.units
            && self.slot.column < slot.column + units
    }
}

/// Where a new box would like to be.
struct Wish {
    row: i32,
    /// Twice the middle, in half columns.
    middle: i32,
    /// The column of one that it should line up with.
    line_up: Option<i32>,
    /// Rows above the wished one are fine too, and so are zones.
    anywhere: bool,
}

impl Area {
    fn new(ground: Ground, band: usize) -> Self {
        Self {
            ground,
            band,
            units: LEAST,
            rows: BTreeSet::new(),
            wider: 0,
            across: false,
            places: Vec::new(),
            notes: Vec::new(),
            zones: Vec::new(),
        }
    }

    fn free(&self, slot: Slot, units: i32, zones: bool) -> bool {
        slot.column >= 0
            && self.places.iter().all(|p| !overlap(slot, units, p.slot, p.units))
            && self.notes.iter().all(|n| !overlap(slot, units, n.slot, n.units))
            && (zones || self.zones.iter().all(|z| !z.meets(slot, units)))
    }

    /// The lowest row that is not for devices without links.
    fn bottom(&self) -> i32 {
        self.rows.range(..LONE).next_back().copied().unwrap_or(-1)
    }

    /// The best free slot.
    fn nearest(&self, wish: &Wish, units: i32) -> Slot {
        let first = if wish.anywhere { 0 } else { wish.row };
        let last = self.bottom().max(wish.row) + 1;
        let mut best: Option<(i32, Slot)> = None;
        for row in first..=last {
            for column in 0..=self.units.max(wish.middle / 2) + units {
                let slot = Slot { row, column };
                if !self.free(slot, units, wish.anywhere) {
                    continue;
                }
                let grows = (column + units - self.units).max(0);
                let odd = wish.line_up.is_some_and(|l| (l - column) % 2 != 0);
                let cost = (column * 2 + units - wish.middle).abs()
                    + (row - wish.row).abs() * 8
                    + if grows > 0 { 12 + grows * 4 } else { 0 }
                    + if self.rows.contains(&row) || row == wish.row {
                        0
                    } else {
                        4
                    }
                    + if odd { 6 } else { 0 };
                if best.is_none_or(|b| cost < b.0) {
                    best = Some((cost, slot));
                }
            }
        }
        // The row below the last is always free.
        best.map_or(Slot { row: last, column: 0 }, |b| b.1)
    }

    /// The next free slot among the devices without links.
    fn lone(&self) -> Slot {
        (LONE..)
            .flat_map(|row| (0..self.units / 2).map(move |c| Slot { row, column: c * 2 }))
            .find(|s| self.free(*s, 2, true))
            .unwrap_or(Slot { row: LONE, column: 0 })
    }

    /// Makes room for what is in it now.
    fn grow(&mut self) {
        // Rows without links come and go with the devices in them.
        self.rows.retain(|r| *r < LONE);
        // One that was lifted out has none.
        let rows = self.places.iter().map(|p| p.slot.row);
        self.rows.extend(rows.filter(|r| *r >= 0));
        self.rows.extend(self.notes.iter().map(|n| n.slot.row));
        self.rows
            .extend(self.zones.iter().flat_map(|z| z.slot.row..z.slot.row + z.rows));
        let ends = self
            .places
            .iter()
            .map(|p| p.slot.column + p.units)
            .chain(self.notes.iter().map(|n| n.slot.column + n.units))
            .chain(self.zones.iter().map(|z| z.slot.column + z.units));
        self.units = ends.max().unwrap_or(0).max(self.units);
    }

    /// Makes a box wider. What is to the right of it goes along when there
    /// is no room; nothing changes order. Returns from which column on
    /// everything moved, and how far.
    fn widen(&mut self, place: usize, units: i32) -> Option<(i32, i32)> {
        let p = self.places.get(place)?;
        let (from, more) = (p.slot.column + p.units, units - p.units);
        let beside = Slot {
            row: p.slot.row,
            column: from,
        };
        let inside = |z: &Zone| z.holds(p.slot, p.units);
        let edge = self
            .zones
            .iter()
            .any(|z| inside(z) && from + more > z.slot.column + z.units);
        let strange = self.zones.iter().any(|z| !inside(z) && z.meets(beside, more));
        let moves = edge || strange || !self.free(beside, more, true);
        if moves {
            for q in &mut self.places {
                if q.slot.column >= from {
                    q.slot.column += more;
                }
            }
            for n in &mut self.notes {
                if n.slot.column >= from {
                    n.slot.column += more;
                }
            }
            for z in &mut self.zones {
                if z.slot.column >= from {
                    z.slot.column += more;
                } else if z.slot.column + z.units >= from {
                    z.units += more;
                }
            }
            self.units += more;
        }
        if let Some(p) = self.places.get_mut(place) {
            p.units = units;
        }
        self.grow();
        moves.then_some((from, more))
    }

    /// Finds another slot for a box that has to be wider, unless somebody put
    /// it where it is.
    fn replace(&mut self, place: usize, units: i32) -> bool {
        if place >= self.places.len() || self.fixed(&self.places[place]) {
            return false;
        }
        let mut p = self.places.remove(place);
        let wish = Wish {
            row: p.slot.row,
            middle: p.slot.column * 2 + p.units,
            line_up: None,
            anywhere: false,
        };
        p.units = units;
        p.slot = self.nearest(&wish, units);
        self.places.insert(place, p);
        self.grow();
        true
    }

    /// Puts boxes in the slots they were given, around what is there
    /// already.
    fn fill(&mut self, wanted: Vec<Place>) {
        let mut later = Vec::new();
        for p in wanted {
            if self.free(p.slot, p.units, false) {
                self.places.push(p);
            } else {
                later.push(p);
            }
        }
        self.grow();
        for mut p in later {
            p.slot = if p.slot.row >= LONE {
                self.lone()
            } else {
                self.nearest(
                    &Wish {
                        row: p.slot.row,
                        middle: p.slot.column * 2 + p.units,
                        line_up: Some(p.slot.column),
                        anywhere: false,
                    },
                    p.units,
                )
            };
            self.places.push(p);
            self.grow();
        }
    }

    /// Whether somebody decided where this box is.
    fn fixed(&self, p: &Place) -> bool {
        p.pinned || self.zones.iter().any(|z| z.holds(p.slot, p.units))
    }
}

/// The site that somebody put in the middle, when it has a frame.
fn chosen(network: &Network) -> Option<i64> {
    let on = |c: &i64| network.devices.iter().any(|d| d.site == Some(*c));
    network.center.filter(|_| !network.whole).filter(on)
}

/// The slots of a ground as they come from a new layout.
fn wanted(plan: &Plan, block: usize, one: &crate::place::Placed) -> (Vec<Place>, i32) {
    // A narrow frame has its boxes in the middle.
    let shift = (LEAST + 1 - one.units).max(0) / 2;
    let mut out: Vec<Place> = one
        .slots
        .iter()
        .filter(|s| plan.cells[s.0].block == block)
        .map(|(c, r, u)| {
            let cell = &plan.cells[*c];
            let row = i32::try_from(*r).unwrap_or(0);
            let lone = one.lone.filter(|l| r >= l).and_then(|l| i32::try_from(l).ok());
            Place {
                devices: cell.devices.clone(),
                slot: Slot {
                    row: lone.map_or(row, |l| LONE + row - l),
                    column: u + shift,
                },
                units: cell.units,
                pinned: false,
                more: cell.devices.len() > 1,
                gone: None,
            }
        })
        .collect();
    out.sort_by_key(|p| (p.slot, p.devices.first().copied()));
    (out, one.units + 2 * shift)
}

impl Places {
    /// Lays everything out from nothing, around what somebody pinned.
    pub(crate) fn fresh(network: &Network, options: Options, old: Option<&Self>) -> Self {
        let survey = survey(network, None);
        let mut plan = plan(network, &survey, options.fold);
        let center = chosen(network)
            .map(|site| Center { site, by_hand: true })
            .or_else(|| survey.busiest().map(|site| Center { site, by_hand: false }));
        plan.center = center.and_then(|c| {
            let own = Ground::Site(Some(c.site));
            plan.blocks.iter().position(|b| b.ground == own)
        });
        let Arranged { placed, bands } = arrange(&plan);
        let mut out = Self {
            fold: options.fold,
            hub: survey.hub,
            center,
            ..Self::default()
        };
        let shared = (0..plan.blocks.len()).filter(|b| plan.blocks[*b].ground == Ground::Shared);
        let bands = std::iter::once(shared.collect()).chain(bands);
        // What is pinned goes first, wherever it is.
        let mut areas = Vec::new();
        for (band, blocks) in bands.enumerate() {
            for b in blocks {
                let mut area = Area::new(plan.blocks[b].ground, band);
                if let Some(o) = old.and_then(|o| o.areas.iter().find(|a| a.ground == area.ground)) {
                    area.take(o, &survey);
                }
                areas.push((b, area));
            }
        }
        let held: BTreeSet<i64> = areas.iter().flat_map(|(_, a)| a.devices()).collect();
        for (b, mut area) in areas {
            let (want, units) = wanted(&plan, b, &placed[b]);
            area.units = area.units.max(units);
            area.fill(without(want, &held));
            out.areas.push(area);
        }
        if let Some(old) = old {
            out.by_hand.clone_from(&old.by_hand);
        }
        out.finish(network, &survey, true);
        out
    }

    /// Brings the places up to date with the network, and moves nothing that
    /// has one.
    pub(crate) fn update(&self, network: &Network, options: Options, now: i64) -> Self {
        if self.areas.is_empty() || self.fold != options.fold {
            return Self::fresh(network, options, Some(self));
        }
        let (old, new) = (self.center.filter(|c| c.by_hand), chosen(network));
        if old.map(|c| c.site) == new {
            return self.renewed(network, options, now);
        }
        // What was before anybody chose one comes back first.
        let base = match (old, &self.before) {
            (None, _) => self,
            (Some(_), Some(before)) => before.as_ref(),
            (Some(_), None) => return Self::fresh(network, options, Some(self)),
        };
        match new {
            Some(site) if base.fold == options.fold => base.around(site, network, options, now),
            Some(_) => Self::fresh(network, options, Some(base)),
            None => base.update(network, options, now),
        }
    }

    /// The same with this site in the middle. Only frames move, unless its
    /// upper rows stood above all others.
    fn around(&self, site: i64, network: &Network, options: Options, now: i64) -> Self {
        let mut out = if self.hub == Some(Some(site)) {
            Self::fresh(network, options, Some(self))
        } else {
            self.renewed(network, options, now)
        };
        out.center = Some(Center { site, by_hand: true });
        out.before = Some(Box::new(Self {
            before: None,
            ..self.clone()
        }));
        let survey = survey(network, Some(out.hub));
        let (plan, _) = out.plan(network, &survey);
        let sizes: Vec<(i32, usize)> = out.areas.iter().map(|a| (a.units, a.rows.len())).collect();
        let mut areas: Vec<Area> = out
            .areas
            .iter()
            .filter(|a| a.ground == Ground::Shared)
            .cloned()
            .collect();
        for (band, of) in deal(&plan, &sizes).into_iter().enumerate() {
            areas.extend(of.iter().map(|a| Area {
                band: band + 1,
                across: false,
                ..out.areas[*a].clone()
            }));
        }
        out.areas = areas;
        // They are by band, and there is another line in each now.
        out.heights.clear();
        out
    }

    /// Finds places for what is new, and lets go of what is gone.
    fn renewed(&self, network: &Network, options: Options, now: i64) -> Self {
        let survey = survey(network, Some(self.hub));
        let mut out = self.clone();
        for area in &mut out.areas {
            area.stay(&survey, now);
        }
        // At first nothing is linked, and then most of it at once: that is a
        // new map, not a change of the old one.
        let at = out.at();
        let linked = survey.devices.iter().filter(|d| d.linked());
        let (have, new): (Vec<_>, Vec<_>) = linked.partition(|d| at.contains_key(&d.id));
        if new.len() > have.len() + FEW {
            return Self::fresh(network, options, Some(self));
        }
        let plan = plan(network, &survey, options.fold);
        for (b, block) in plan.blocks.iter().enumerate() {
            out.renew(&plan, &survey, b, block.ground);
        }
        out.newcomers(&survey);
        // The frame of a site that is gone goes too, and an empty one once
        // nothing is held in it.
        let sites: BTreeSet<Option<i64>> = network
            .sites
            .iter()
            .map(|s| Some(s.id))
            .chain(network.devices.iter().map(|d| d.site))
            .collect();
        out.areas.retain(|a| match a.ground {
            Ground::Shared => true,
            Ground::Site(s) => {
                sites.contains(&s) && !(a.places.is_empty() && a.notes.is_empty() && a.zones.is_empty())
            }
        });
        out.finish(network, &survey, false);
        out
    }

    fn at(&self) -> BTreeMap<i64, (usize, usize)> {
        let mut at = BTreeMap::new();
        for (a, area) in self.areas.iter().enumerate() {
            for (p, place) in area.places.iter().enumerate().filter(|p| p.1.gone.is_none()) {
                at.extend(place.devices.iter().map(|d| (*d, (a, p))));
            }
        }
        at
    }

    /// Lays out a frame that is new, or where most is.
    fn renew(&mut self, plan: &Plan, survey: &Survey, block: usize, ground: Ground) {
        let at = self.at();
        let old = self.areas.iter().position(|a| a.ground == ground);
        let linked: Vec<i64> = survey
            .devices
            .iter()
            .filter(|d| d.linked())
            .map(|d| d.id)
            .collect();
        if let Some(a) = old {
            let have = linked
                .iter()
                .filter(|d| at.get(d).is_some_and(|x| x.0 == a))
                .count();
            let new = survey
                .devices
                .iter()
                .filter(|d| d.linked() && survey.ground(d) == ground && !at.contains_key(&d.id))
                .count();
            if new <= have + FEW {
                return;
            }
        }
        let placed = arrange_one(plan, block);
        let (want, units) = wanted(plan, block, &placed);
        let mut area = Area::new(ground, 0);
        let elsewhere: BTreeSet<i64> = if let Some(a) = old {
            area = self.areas[a].clone();
            let before = std::mem::take(&mut area.places);
            area.places = before.iter().filter(|p| area.fixed(p)).cloned().collect();
            area.rows.clear();
            let kept = area.devices();
            at.iter()
                .filter(|(d, x)| x.0 != a || kept.contains(d))
                .map(|(d, _)| *d)
                .collect()
        } else {
            at.keys().copied().collect()
        };
        area.units = area.units.max(units);
        area.fill(without(want, &elsewhere));
        if area.places.is_empty() {
            return;
        }
        match (old, ground) {
            (Some(a), _) => self.areas[a] = area,
            (None, Ground::Shared) => self.areas.insert(0, area),
            (None, _) => {
                let bands: Vec<Vec<(i32, i32)>> = (1..=self.areas.iter().map(|a| a.band).max().unwrap_or(0))
                    .map(|b| {
                        self.areas
                            .iter()
                            .filter(|a| a.band == b)
                            .map(Area::size)
                            .collect()
                    })
                    .collect();
                area.band = beside_or_below(&bands, area.size()) + 1;
                self.areas.push(area);
            }
        }
    }

    /// Finds places for devices that have none.
    fn newcomers(&mut self, survey: &Survey) {
        let mut at = self.at();
        let ids: BTreeMap<i64, usize> = survey
            .devices
            .iter()
            .enumerate()
            .map(|(i, d)| (d.id, i))
            .collect();
        let mut new: Vec<usize> = (0..survey.devices.len())
            .filter(|i| !at.contains_key(&survey.devices[*i].id))
            .collect();
        new.sort_by_key(|i| (survey.devices[*i].row(), survey.devices[*i].id));
        let mut left: BTreeSet<usize> = new.iter().copied().collect();
        for i in new {
            if !left.contains(&i) {
                continue;
            }
            let dev = &survey.devices[i];
            let ground = survey.ground(dev);
            let a = match self.areas.iter().position(|a| a.ground == ground) {
                Some(a) => a,
                None if ground == Ground::Shared => {
                    self.areas.insert(0, Area::new(ground, 0));
                    at = self.at();
                    0
                }
                None => {
                    let band = self.areas.iter().map(|a| a.band).max().unwrap_or(0).max(1);
                    self.areas.push(Area::new(ground, band));
                    self.areas.len() - 1
                }
            };
            // Switches below the same one come together.
            let key = survey.leaf(i);
            let of: Vec<usize> = match &key {
                Some(k) => left
                    .iter()
                    .copied()
                    .filter(|j| {
                        survey.ground(&survey.devices[*j]) == ground
                            && survey.devices[*j].row() == dev.row()
                            && survey.leaf(*j).as_ref() == Some(k)
                    })
                    .collect(),
                None => vec![i],
            };
            for j in &of {
                left.remove(j);
            }
            let siblings: Vec<usize> = match &key {
                Some(k) => {
                    let same = |p: &Place| {
                        p.gone.is_none()
                            && p.devices
                                .iter()
                                .any(|d| ids.get(d).is_some_and(|j| survey.leaf(*j).as_ref() == Some(k)))
                    };
                    let places = self.areas[a].places.iter().enumerate();
                    places.filter(|(_, p)| same(p)).map(|(i, _)| i).collect()
                }
                None => Vec::new(),
            };
            let mut names: Vec<i64> = of.iter().map(|j| survey.devices[*j].id).collect();
            if let Some(more) = siblings.iter().find(|s| self.areas[a].places[**s].more) {
                let place = &mut self.areas[a].places[*more];
                place.devices.append(&mut names);
                place.devices.sort_unstable();
                at = self.at();
                continue;
            }
            let own = if siblings.len() >= self.fold.max(1) {
                0
            } else {
                shown(siblings.len() + names.len(), self.fold).saturating_sub(siblings.len())
            };
            let rest = names.split_off(own);
            let mut boxes: Vec<(Vec<i64>, bool)> = names.into_iter().map(|d| (vec![d], false)).collect();
            if !rest.is_empty() {
                boxes.push((rest, true));
            }
            for (devices, more) in boxes {
                let slot = if dev.linked() {
                    let wish = self.wish(survey, &at, a, i, &siblings);
                    self.areas[a].nearest(&wish, 2)
                } else {
                    self.areas[a].lone()
                };
                self.areas[a].places.push(Place {
                    devices,
                    slot,
                    units: 2,
                    pinned: false,
                    more,
                    gone: None,
                });
                self.areas[a].grow();
            }
            at = self.at();
        }
    }

    /// Where a new device would best stand.
    fn wish(
        &self,
        survey: &Survey,
        at: &BTreeMap<i64, (usize, usize)>,
        area: usize,
        device: usize,
        siblings: &[usize],
    ) -> Wish {
        let dev = &survey.devices[device];
        let places = &self.areas[area].places;
        let natural = i32::try_from(dev.row()).unwrap_or(0);
        let near = |which: std::cmp::Ordering| -> Vec<&Place> {
            dev.near
                .union(&dev.far)
                .filter(|n| survey.devices[**n].row().cmp(&dev.row()) == which)
                .filter_map(|n| at.get(&survey.devices[*n].id))
                .filter(|x| x.0 == area)
                .filter_map(|x| places.get(x.1))
                .collect()
        };
        let ups = near(std::cmp::Ordering::Less);
        let sides = near(std::cmp::Ordering::Equal);
        let downs = near(std::cmp::Ordering::Greater);
        let siblings: Vec<&Place> = siblings.iter().filter_map(|s| places.get(*s)).collect();
        let under = ups.iter().map(|p| p.slot.row + 1).max().unwrap_or(0).max(natural);
        let row = siblings
            .iter()
            .chain(sides.iter().filter(|_| dev.tier != Tier::Access))
            .map(|p| p.slot.row)
            .min()
            .unwrap_or(under);
        let around = [&ups, &sides, &downs].into_iter().find(|v| !v.is_empty());
        let middle = around.map_or(self.areas[area].units, |v| {
            let sum: i32 = v.iter().map(|p| p.slot.column * 2 + p.units).sum();
            sum / i32::try_from(v.len()).unwrap_or(1)
        });
        Wish {
            row,
            middle,
            line_up: siblings.first().map(|s| s.slot.column),
            anywhere: false,
        }
    }

    /// Makes boxes as wide as their lines need, and puts all in order.
    fn finish(&mut self, network: &Network, survey: &Survey, fresh: bool) {
        for area in &mut self.areas {
            area.places
                .sort_by_key(|p| (p.gone.is_some(), p.devices.first().copied()));
            area.grow();
        }
        let (plan, of) = self.plan(network, survey);
        for (cell, need) in plan.needs().into_iter().enumerate() {
            let (a, p) = of[cell];
            if self.areas[a].places[p].units < need && !(fresh && self.areas[a].replace(p, need)) {
                let Some((from, more)) = self.areas[a].widen(p, need) else {
                    continue;
                };
                // Where a pinned box was before goes along with the rest.
                for q in self.areas[a].places.iter().filter(|q| q.pinned) {
                    for device in &q.devices {
                        if let Some(home) = self.homes.get_mut(device).filter(|h| h.column >= from) {
                            home.column += more;
                        }
                    }
                }
            }
        }
    }

    /// The plan with every box where it is, and which place each cell is.
    pub(crate) fn plan(&self, network: &Network, survey: &Survey) -> (Plan, Vec<(usize, usize)>) {
        let tier: BTreeMap<i64, Tier> = survey.devices.iter().map(|d| (d.id, d.tier)).collect();
        let mut plan = Plan::default();
        let mut of = Vec::new();
        for (a, area) in self.areas.iter().enumerate() {
            plan.blocks.push(survey.block(area.ground));
            if self
                .center
                .is_some_and(|c| area.ground == Ground::Site(Some(c.site)))
            {
                plan.center = Some(a);
            }
            for (p, place) in area.places.iter().enumerate().filter(|p| p.1.gone.is_none()) {
                of.push((a, p));
                plan.cells.push(Cell {
                    devices: place.devices.clone(),
                    tier: place
                        .devices
                        .first()
                        .and_then(|d| tier.get(d))
                        .copied()
                        .unwrap_or(Tier::Access),
                    row: usize::try_from(place.slot.row).unwrap_or(0),
                    block: a,
                    units: place.units,
                    grid: None,
                });
            }
        }
        plan.join(network);
        (plan, of)
    }

    fn area_of(&self, device: i64) -> Option<(usize, usize)> {
        self.at().get(&device).copied()
    }

    /// Puts a device where somebody wants it: there, or in the nearest free
    /// slot. It stays in its frame.
    pub fn pin(&mut self, device: i64, to: Slot) -> Result<Slot, Refused> {
        let (a, p) = self.area_of(device).ok_or(Refused::Unknown)?;
        let area = &mut self.areas[a];
        let mut place = area.places[p].clone();
        if place.devices.len() > 1 {
            // It leaves the others behind.
            area.places[p].devices.retain(|d| *d != device);
            place.devices = vec![device];
            place.units = 2;
        } else {
            if !place.pinned {
                self.homes.insert(device, place.slot);
                self.home_units.insert(device, place.units);
            }
            area.places.remove(p);
        }
        place.pinned = true;
        place.more = false;
        place.slot = area.near(to, place.units);
        let slot = place.slot;
        area.places.push(place);
        area.places
            .sort_by_key(|p| (p.gone.is_some(), p.devices.first().copied()));
        area.grow();
        Ok(slot)
    }

    /// Takes a device out of its slot, for as long as it takes to put others
    /// there: two that change places would be in each other's way.
    pub(crate) fn lift(&mut self, device: i64) {
        let Some((a, p)) = self.area_of(device) else {
            return;
        };
        let place = &mut self.areas[a].places[p];
        if place.devices.len() > 1 {
            return;
        }
        if !place.pinned {
            self.homes.insert(device, place.slot);
            self.home_units.insert(device, place.units);
            place.pinned = true;
        }
        // No row has such a number, and no two devices share one.
        place.slot.row = -1 - i32::try_from(p).unwrap_or(0);
    }

    /// Lets go of a device. It goes back to where it was, or next to that.
    /// When that is not known any more, it is placed like a new one.
    pub fn release(&mut self, device: i64) {
        let Some((a, p)) = self.area_of(device) else {
            return;
        };
        let area = &mut self.areas[a];
        let mut place = area.places.remove(p);
        let units = self.home_units.remove(&device);
        if let Some(home) = self.homes.remove(&device) {
            place.pinned = false;
            place.units = units.filter(|u| area.free(home, *u, true)).unwrap_or(place.units);
            place.slot = if home.row >= LONE && area.free(home, place.units, true) {
                home
            } else if home.row >= LONE {
                area.lone()
            } else {
                area.near(home, place.units)
            };
            area.places.push(place);
            area.places
                .sort_by_key(|p| (p.gone.is_some(), p.devices.first().copied()));
        }
        area.grow();
    }

    /// Puts a note there, or in the nearest free slot. One that is there
    /// already moves.
    pub fn note(&mut self, id: i64, ground: Ground, to: Slot, units: i32) -> Result<Slot, Refused> {
        let a = self
            .areas
            .iter()
            .position(|a| a.ground == ground)
            .ok_or(Refused::Unknown)?;
        self.remove_note(id);
        let units = units.clamp(2, 12);
        let area = &mut self.areas[a];
        let slot = area.near(to, units);
        area.notes.push(Note { id, slot, units });
        area.notes.sort_by_key(|n| n.id);
        area.grow();
        Ok(slot)
    }

    /// Takes a note away.
    pub fn remove_note(&mut self, id: i64) {
        for area in &mut self.areas {
            area.notes.retain(|n| n.id != id);
        }
    }

    /// Makes a zone. It gets larger when its edge would cut a box or a note.
    pub fn zone(&mut self, zone: Zone, ground: Ground) -> Result<Zone, Refused> {
        let area = self
            .areas
            .iter_mut()
            .find(|a| a.ground == ground)
            .ok_or(Refused::Unknown)?;
        let mut zone = Zone {
            slot: Slot {
                row: zone.slot.row.clamp(0, LONE - 1),
                column: zone.slot.column.max(0),
            },
            rows: zone.rows.clamp(1, 50),
            units: zone.units.max(2),
            ..zone
        };
        let solid = area
            .places
            .iter()
            .map(|p| (p.slot, p.units))
            .chain(area.notes.iter().map(|n| (n.slot, n.units)));
        let solid: Vec<(Slot, i32)> = solid.collect();
        while let Some((s, units)) = solid
            .iter()
            .find(|(s, u)| zone.meets(*s, *u) && !zone.holds(*s, *u))
        {
            let end = (zone.slot.column + zone.units).max(s.column + units);
            zone.slot.column = zone.slot.column.min(s.column);
            zone.units = end - zone.slot.column;
        }
        let rows = |z: &Zone| (z.slot.row, z.slot.row + z.rows);
        let hits = |z: &Zone| {
            let (a, b) = (rows(z), rows(&zone));
            a.0 < b.1
                && b.0 < a.1
                && z.slot.column < zone.slot.column + zone.units
                && zone.slot.column < z.slot.column + z.units
        };
        if area.zones.iter().any(|z| z.id != zone.id && hits(z)) {
            return Err(Refused::InTheWay);
        }
        area.zones.retain(|z| z.id != zone.id);
        area.zones.push(zone);
        area.zones.sort_by_key(|z| z.id);
        area.grow();
        Ok(zone)
    }

    /// Takes a zone away. What is in it stays.
    pub fn remove_zone(&mut self, id: i64) {
        for area in &mut self.areas {
            area.zones.retain(|z| z.id != id);
        }
    }
}

impl Area {
    fn devices(&self) -> BTreeSet<i64> {
        self.places.iter().flat_map(|p| p.devices.clone()).collect()
    }

    /// Half columns and rows.
    fn size(&self) -> (i32, i32) {
        (self.units, i32::try_from(self.rows.len()).unwrap_or(0))
    }

    /// The free slot nearest to where somebody let go of something.
    fn near(&self, to: Slot, units: i32) -> Slot {
        let row = to.row.clamp(0, self.bottom() + 1);
        let column = to.column.max(0);
        // Part of a zone, or not at all.
        let cut = |s: Slot| self.zones.iter().any(|z| z.meets(s, units) && !z.holds(s, units));
        let last = self.bottom() + 1;
        let slots = (0..=last)
            .flat_map(|row| (0..=self.units.max(column) + units).map(move |column| Slot { row, column }));
        slots
            .filter(|s| self.free(*s, units, true) && !cut(*s))
            .min_by_key(|s| ((s.row - row).abs() * 4 + (s.column - column).abs(), *s))
            .unwrap_or(Slot {
                row: last + 1,
                column,
            })
    }

    /// What is pinned in the same frame of an older layout, the notes and
    /// the zones.
    fn take(&mut self, old: &Self, survey: &Survey) {
        self.notes.clone_from(&old.notes);
        self.zones.clone_from(&old.zones);
        let mut old = old.clone();
        old.stay(survey, i64::MAX);
        let fixed = old.places.iter().filter(|p| p.gone.is_none() && old.fixed(p));
        self.places = fixed.cloned().collect();
        self.grow();
    }

    /// Keeps the places of what is still there, and for a while those of
    /// what is not.
    fn stay(&mut self, survey: &Survey, now: i64) {
        let ids: BTreeMap<i64, usize> = survey
            .devices
            .iter()
            .enumerate()
            .map(|(i, d)| (d.id, i))
            .collect();
        let ground = self.ground;
        for p in &mut self.places {
            let there = |d: &i64| ids.get(d).map(|i| &survey.devices[*i]);
            let many = p.devices.len() > 1;
            // Moved to another site, or folded and gone.
            p.devices.retain(|d| match there(d) {
                Some(dev) => survey.belongs(dev, ground),
                None => !many,
            });
            if many {
                // Folded are only those with nothing below them, that hang
                // from the same.
                let mut keys: BTreeMap<Vec<usize>, Vec<i64>> = BTreeMap::new();
                for d in &p.devices {
                    if let Some(key) = ids.get(d).and_then(|i| survey.leaf(*i)) {
                        keys.entry(key).or_default().push(*d);
                    }
                }
                p.devices = keys
                    .into_values()
                    .max_by_key(|v| (v.len(), v.first().map(|d| -d)))
                    .unwrap_or_default();
            }
            let found = p.devices.first().and_then(there);
            if p.slot.row >= LONE && found.is_none_or(|d| d.linked()) {
                // It has a link now, and gets a better place.
                p.devices.clear();
            }
            p.gone = if found.is_some() {
                None
            } else {
                p.gone.or(Some(now))
            };
        }
        self.places
            .retain(|p| !p.devices.is_empty() && p.gone.is_none_or(|t| now.saturating_sub(t) < HELD));
    }
}

/// These boxes without devices that are somewhere else.
fn without(mut places: Vec<Place>, held: &BTreeSet<i64>) -> Vec<Place> {
    for p in &mut places {
        p.devices.retain(|d| !held.contains(d));
    }
    places.retain(|p| !p.devices.is_empty());
    places
}
