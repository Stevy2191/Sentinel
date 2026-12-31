//! Changes by hand on a network map (phase 4, D3): what a person may ask for,
//! and what it does to the devices, links and places of the map. Developer
//! notes: `v2/docs/dev/network-map.md`.

use std::collections::BTreeSet;

use sentinel_map::keep::{Slot, Zone};
use sentinel_map::{Ground, Put};
use sentinel_store::StoreError;
use sentinel_store::links_between::{self, Basis, End, Link as Cable};
use sentinel_store::map_changes::{self as store, Change};
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use sqlx::types::Json;

use super::{Group, World};

/// A drawn link that is no cable has the id of its change, and this much
/// more.
pub const LINE: i64 = 1 << 40;
/// The first of those that are not saved yet has this id, the next one more.
pub const UNSAVED: i64 = 1 << 39;
/// The longest name and the longest note.
pub const NAME: usize = 60;
/// The longest note.
pub const NOTE: usize = 120;

/// Where something is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Spot {
    /// The frame. A device is always in that of its site.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ground: Option<Ground>,
    /// The row.
    pub row: i32,
    /// The half column.
    pub column: i32,
    /// How many rows a zone has.
    #[serde(default)]
    pub rows: i32,
    /// How many half columns a note or zone has.
    #[serde(default)]
    pub units: i32,
}

/// Where a change is, when it is anywhere.
pub fn spot(c: &Change) -> Option<Spot> {
    serde_json::from_value(c.spot.clone()?.0).ok()
}

/// One that is not saved yet.
pub fn unsaved(kind: &str, by: &str, at: i64) -> Change {
    Change {
        id: UNSAVED,
        kind: kind.to_owned(),
        host_id: None,
        other_id: None,
        site_id: None,
        link_id: None,
        cable: false,
        words: String::new(),
        spot: None,
        service_id: None,
        by: by.to_owned(),
        at,
    }
}

/// As it is stored.
pub fn at(spot: Spot) -> Option<Json<serde_json::Value>> {
    serde_json::to_value(spot).ok().map(Json)
}

/// Both are about the same: a box has only one place and one name.
fn same(a: &Change, b: &Change) -> bool {
    a.kind == b.kind
        && match a.kind.as_str() {
            "move" => a.host_id == b.host_id,
            "name" => (a.host_id, a.site_id) == (b.host_id, b.site_id),
            "center" => true,
            "hide" => (a.host_id, a.link_id) == (b.host_id, b.link_id),
            _ => false,
        }
}

/// The list after some were taken back and others came.
pub fn merged(now: &[Change], remove: &[i64], add: Vec<Change>) -> Vec<Change> {
    let mut out: Vec<Change> = now.iter().filter(|c| !remove.contains(&c.id)).cloned().collect();
    for (id, c) in (UNSAVED..).zip(add) {
        out.retain(|o| !same(o, &c));
        out.push(Change { id, ..c });
    }
    out
}

/// About how much room a note needs, in half columns: two lines.
pub fn note_units(text: &str) -> i32 {
    let long = i32::try_from(text.chars().count()).unwrap_or(i32::MAX / 100);
    let longest = text.split_whitespace().map(|w| w.chars().count()).max();
    let longest = i32::try_from(longest.unwrap_or(0)).unwrap_or(0);
    // Two lines never fill up to the end.
    let line = (long / 2 + longest.min(12)).max(longest.min(60)).min(long.max(1));
    ((line * 7 + 20 + 32) / 88 + 1).clamp(2, 8)
}

/// The hosts that these changes hide.
pub fn hidden_hosts(changes: &[Change]) -> BTreeSet<i64> {
    let hosts = changes.iter().filter(|c| c.kind == "hide" && c.link_id.is_none());
    hosts.filter_map(|c| c.host_id).collect()
}

impl World {
    /// Changes the world by hand: what was hidden goes, links that were drawn
    /// come.
    pub fn apply(&mut self, changes: Vec<Change>) {
        let kept: BTreeSet<i64> = changes.iter().filter_map(|c| c.link_id).collect();
        // A cable that somebody is about to take back.
        let gone: BTreeSet<i64> = self
            .hand
            .iter()
            .filter(|c| c.kind == "link")
            .filter_map(|c| c.link_id)
            .filter(|l| !kept.contains(l))
            .collect();
        self.links
            .retain(|l| l.id < LINE && !(gone.contains(&l.id) && l.sources == ["person"]));
        for c in changes.iter().filter(|c| c.kind == "link" && c.link_id.is_none()) {
            let (Some(a), Some(b)) = (c.host_id, c.other_id) else {
                continue;
            };
            self.links.push(drawn(LINE + c.id, (a, None), (b, None), c.at));
        }
        self.hand = changes;
    }

    /// Links that were only worked out go when a person draws a cable between
    /// the same two devices, or on one of their ports. Until it is saved, the
    /// cable gets its ports from here.
    pub fn give_way(&mut self, cables: &[Drawn]) {
        for d in cables {
            let id = i64::try_from(d.index).map(|i| LINE + UNSAVED + i);
            for l in self.links.iter_mut().filter(|l| Ok(l.id) == id) {
                (l.a.port_id, l.b.port_id) = (d.from.1, d.to.1);
            }
        }
        self.links
            .retain(|l| l.basis != Basis::WorkedOut || !cables.iter().any(|d| d.replaces(l)));
    }

    /// Links that somebody gave a name, and those between devices that route:
    /// they are few, and say how busy they are.
    pub fn named_links(&self) -> BTreeSet<i64> {
        let links = self
            .hand
            .iter()
            .filter(|c| c.kind == "link" && !c.words.is_empty());
        let mut all: BTreeSet<i64> = links.map(|c| c.link_id.unwrap_or(LINE + c.id)).collect();
        if self.routing.is_some() {
            all.extend(self.links.iter().map(|l| l.id));
        }
        all
    }

    /// Hosts that somebody hid on this map.
    pub fn hidden_hosts(&self) -> BTreeSet<i64> {
        hidden_hosts(&self.hand)
    }

    /// Links that somebody hid on this map.
    pub fn hidden_links(&self) -> BTreeSet<i64> {
        let links = self.hand.iter().filter(|c| c.kind == "hide");
        links.filter_map(|c| c.link_id).collect()
    }

    /// What people put somewhere.
    pub fn puts(&self) -> Vec<Put> {
        // They are places among all devices, in the frames of sites.
        if self.group != Group::Site || self.routing.is_some() {
            return Vec::new();
        }
        self.hand
            .iter()
            .filter_map(|c| {
                let s = spot(c)?;
                let slot = Slot {
                    row: s.row,
                    column: s.column,
                };
                let ground = s.ground.unwrap_or(Ground::Shared);
                Some(match c.kind.as_str() {
                    "move" => Put::Pin {
                        device: c.host_id?,
                        to: slot,
                    },
                    "note" => Put::Note {
                        id: c.id,
                        ground,
                        to: slot,
                        units: s.units,
                    },
                    "zone" => Put::Zone {
                        zone: Zone {
                            id: c.id,
                            slot,
                            rows: s.rows,
                            units: s.units,
                        },
                        ground,
                    },
                    _ => return None,
                })
            })
            .collect()
    }

    /// The site that somebody put in the middle.
    pub fn center(&self) -> Option<i64> {
        self.hand
            .iter()
            .find(|c| c.kind == "center")
            .and_then(|c| c.site_id)
    }

    /// The change that drew this link.
    pub fn drew(&self, link: i64) -> Option<&Change> {
        self.hand.iter().find(|c| {
            c.kind == "link"
                && match c.link_id {
                    Some(l) => l == link,
                    None => LINE + c.id == link,
                }
        })
    }
}

/// Not only a line that somebody drew on one map.
pub fn is_cable(l: &Cable) -> bool {
    l.id < LINE
}

/// A link as a person draws it.
pub fn drawn(id: i64, a: (i64, Option<i64>), b: (i64, Option<i64>), at: i64) -> Cable {
    let end = |(host_id, port_id)| End {
        host_id,
        port_id,
        bundle_id: None,
    };
    Cable {
        id,
        a: end(a),
        b: end(b),
        basis: Basis::Person,
        sources: vec!["person".to_owned()],
        by_person: true,
        hidden: false,
        first_seen: at,
        last_seen: None,
        unseen_since: None,
        faded: false,
    }
}

/// A cable that is drawn, with its ports, before it is kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Drawn {
    /// Which of the new changes it belongs to.
    pub index: usize,
    /// One end and its port.
    pub from: (i64, Option<i64>),
    /// The other.
    pub to: (i64, Option<i64>),
}

impl Drawn {
    /// As [`store::draw_cable`] does it.
    fn replaces(&self, l: &Cable) -> bool {
        let hosts = (l.a.host_id, l.b.host_id);
        let ports = [l.a.port_id, l.b.port_id];
        hosts == (self.from.0, self.to.0)
            || hosts == (self.to.0, self.from.0)
            || [self.from.1, self.to.1]
                .iter()
                .any(|p| p.is_some() && ports.contains(p))
    }
}

/// Keeps `after` in place of `before`. In a transaction that holds
/// [`sentinel_store::maps::lock`].
pub async fn save(
    conn: &mut PgConnection,
    folder: i64,
    before: &[Change],
    after: &[Change],
    cables: &[Drawn],
    by: &str,
) -> Result<(), StoreError> {
    let gone: Vec<&Change> = before
        .iter()
        .filter(|b| after.iter().all(|a| a.id != b.id))
        .collect();
    let undrawn: Vec<i64> = gone
        .iter()
        .filter(|c| c.kind == "link")
        .filter_map(|c| c.link_id)
        .collect();
    if !undrawn.is_empty() || !cables.is_empty() {
        links_between::lock(conn).await?;
    }
    let ids: Vec<i64> = gone.iter().map(|c| c.id).collect();
    store::remove(conn, folder, &ids).await?;
    store::undraw_cables(conn, &undrawn).await?;
    for c in after.iter().filter(|c| c.id >= UNSAVED) {
        let cable = cables
            .iter()
            .find(|d| i64::try_from(d.index).is_ok_and(|i| UNSAVED + i == c.id));
        let mut c = c.clone();
        if let Some(d) = cable {
            c.link_id = Some(store::draw_cable(conn, d.from, d.to).await?);
        }
        store::add(conn, folder, &c).await?;
    }
    store::saved(conn, folder, by).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change(id: i64, kind: &str, host: i64) -> Change {
        Change {
            id,
            host_id: Some(host),
            ..unsaved(kind, "sam", 0)
        }
    }

    #[test]
    fn the_later_one_counts_and_others_stay() {
        let now = [
            change(1, "move", 10),
            change(2, "name", 10),
            change(3, "move", 11),
        ];
        let add = vec![
            change(0, "move", 10),
            change(0, "hide", 12),
            change(0, "move", 10),
        ];
        let out = merged(&now, &[3], add);
        let ids: Vec<(i64, &str)> = out.iter().map(|c| (c.id, c.kind.as_str())).collect();
        assert_eq!(ids, [(2, "name"), (UNSAVED + 1, "hide"), (UNSAVED + 2, "move")]);
    }

    #[test]
    fn a_note_gets_room_for_its_words() {
        assert_eq!(note_units("Hi"), 2);
        // "Fiber moves on" and "January 12" need a little more than two.
        assert_eq!(note_units("Fiber moves on January 12"), 3);
        assert!(note_units(&"word ".repeat(24)) >= 5);
        // The longest one there can be is no wider than eight.
        assert!(note_units(&"x".repeat(NOTE)) <= 8);
        assert!(note_units(&"word ".repeat(NOTE / 5)) <= 8);
    }
}
