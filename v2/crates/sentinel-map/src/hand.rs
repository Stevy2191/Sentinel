//! What people changed on a map by hand: where they put boxes, notes and
//! zones. The list of it is kept outside; this brings the places in line
//! with it, and moves nothing that is there already.

use serde::{Deserialize, Serialize};

use crate::keep::{Places, Refused, Slot, Zone};
use crate::plan::Ground;

/// Something that a person put somewhere.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Put {
    /// A device, which stays in its frame.
    Pin {
        /// Which one.
        device: i64,
        /// Where they let go of it.
        to: Slot,
    },
    /// A note.
    Note {
        /// Which one.
        id: i64,
        /// The frame it is in.
        ground: Ground,
        /// Where they put it.
        to: Slot,
        /// Its width in half columns.
        units: i32,
    },
    /// A zone.
    Zone {
        /// Which part of the frame.
        zone: Zone,
        /// The frame it is in.
        ground: Ground,
    },
}

/// What came of it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Applied {
    /// Something is in another place now.
    pub changed: bool,
    /// What could not be put there, and why. A device that is not on this map
    /// is not among them.
    pub refused: Vec<(Put, Refused)>,
}

impl Places {
    /// Puts everything where people want it, in this order. What they took
    /// back since the last time goes, and a box returns to where it was.
    pub fn apply(&mut self, puts: &[Put]) -> Applied {
        let mut out = Applied::default();
        // What was lost in a new layout is put there again.
        let mut before = std::mem::take(&mut self.by_hand);
        before.retain(|p| self.has(p));
        // Two that change places would be in each other's way.
        let gone = before.iter().filter(|p| !puts.contains(p));
        for put in gone.chain(puts.iter().filter(|p| !before.contains(p))) {
            if let Put::Pin { device, .. } = put {
                self.lift(*device);
            }
        }
        for old in before.iter().filter(|p| !puts.contains(p)) {
            out.changed = true;
            match old {
                Put::Pin { device, .. } => {
                    let again = |p: &Put| matches!(p, Put::Pin { device: d, .. } if d == device);
                    if !puts.iter().any(again) {
                        self.release(*device);
                    }
                }
                Put::Note { id, .. } => self.remove_note(*id),
                Put::Zone { zone, .. } => self.remove_zone(zone.id),
            }
        }
        for put in puts {
            if !before.contains(put) {
                let done = match put {
                    Put::Pin { device, to } => self.pin(*device, *to).map(|_| ()),
                    Put::Note {
                        id,
                        ground,
                        to,
                        units,
                    } => self.note(*id, *ground, *to, *units).map(|_| ()),
                    Put::Zone { zone, ground } => self.zone(*zone, *ground).map(|_| ()),
                };
                match done {
                    Ok(()) => out.changed = true,
                    Err(Refused::Unknown) if matches!(put, Put::Pin { .. }) => continue,
                    Err(why) => {
                        out.refused.push((*put, why));
                        continue;
                    }
                }
            }
            self.by_hand.push(*put);
        }
        out
    }

    fn has(&self, put: &Put) -> bool {
        self.areas.iter().any(|a| match put {
            Put::Pin { device, .. } => a.places.iter().any(|p| p.pinned && p.devices.contains(device)),
            Put::Note { id, ground, .. } => a.ground == *ground && a.notes.iter().any(|n| n.id == *id),
            Put::Zone { zone, ground } => a.ground == *ground && a.zones.iter().any(|z| z.id == zone.id),
        })
    }
}
