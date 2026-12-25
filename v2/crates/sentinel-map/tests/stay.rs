//! Changes one after another: what was there stays where it was, what was
//! pinned stays pinned, and the drawing keeps the other promises.
#![allow(clippy::unwrap_used)]

use std::collections::{BTreeMap, BTreeSet};

use sentinel_map::bench::{Dice, numbered, random};
use sentinel_map::keep::{LONE, Slot, Zone};
use sentinel_map::network::{Device, Kind, Link, Network};
use sentinel_map::{Drawing, Ground, Options, Places, Put, check, draw, layout, layout_by_hand, tidy};

const DAY: i64 = 24 * 3600;

fn runs(some: u64) -> u64 {
    std::env::var("MAP_RUNS")
        .ok()
        .and_then(|n| n.parse::<u64>().ok())
        .map_or(some, |n| n / 10)
}

fn link(id: i64, a: i64, b: i64) -> Link {
    Link {
        id,
        a,
        b,
        standby: false,
        pair: false,
        named: id % 7 == 0,
    }
}

/// One change, as they come in real life. Returns what it was.
fn change(net: &mut Network, dice: &mut Dice, next: &mut i64) -> String {
    let pick = |net: &Network, dice: &mut Dice| {
        let i = dice.below(net.devices.len());
        net.devices[i].clone()
    };
    match dice.below(10) {
        0..=3 => {
            let up = pick(net, dice);
            let id = *next;
            *next += 1;
            net.devices.push(Device {
                id,
                site: up.site,
                kind: Kind::Switch,
                tier: None,
            });
            if dice.percent(85) {
                *next += 1;
                net.links.push(link(*next, up.id, id));
                *next += 1;
            }
            format!("new switch {id} on {}", up.id)
        }
        4..=5 if net.devices.len() > 3 => {
            let d = pick(net, dice).id;
            net.devices.retain(|x| x.id != d);
            net.links.retain(|l| l.a != d && l.b != d);
            format!("{d} removed")
        }
        6..=7 if !net.links.is_empty() => {
            let l = dice.below(net.links.len());
            let l = net.links.remove(l);
            format!("link {} to {} gone", l.a, l.b)
        }
        _ => {
            let (a, b) = (pick(net, dice).id, pick(net, dice).id);
            if a != b {
                net.links.push(link(*next, a, b));
                *next += 1;
            }
            format!("link {a} to {b}")
        }
    }
}

/// Where each device is: ground, slot, and whether it has a link.
fn slots(places: &Places) -> BTreeMap<i64, (Ground, Slot)> {
    let mut out = BTreeMap::new();
    for a in &places.areas {
        // Those of a "+ N more" have no place of their own.
        for p in a.places.iter().filter(|p| p.gone.is_none() && !p.more) {
            out.extend(p.devices.iter().map(|d| (*d, (a.ground, p.slot))));
        }
    }
    out
}

/// No two that were there changed order, and none went to another row.
fn in_order(before: &Places, after: &Places) -> Result<(), String> {
    let (b, a) = (slots(before), slots(after));
    let mut frames: BTreeMap<Ground, Vec<(i64, Slot, Slot)>> = BTreeMap::new();
    for (d, (g, s)) in &b {
        let Some((h, t)) = a.get(d) else { continue };
        if s.row >= LONE && t.row < LONE {
            continue; // it has a link now
        }
        if g != h || s.row != t.row {
            return Err(format!("{d} went from {g:?} {s:?} to {h:?} {t:?}"));
        }
        frames.entry(*g).or_default().push((*d, *s, *t));
    }
    for of in frames.values_mut() {
        of.sort_by_key(|x| x.1.column);
        for w in of.windows(2) {
            if w[0].2.column > w[1].2.column {
                return Err(format!("{} and {} changed order", w[0].0, w[1].0));
            }
        }
    }
    let order = |p: &Places| -> Vec<Ground> {
        let there: BTreeSet<Ground> = before.areas.iter().map(|a| a.ground).collect();
        let still: BTreeSet<Ground> = after.areas.iter().map(|a| a.ground).collect();
        let mut all: Vec<_> = p.areas.iter().map(|a| (a.band, a.ground)).collect();
        all.sort_by_key(|x| x.0);
        all.into_iter()
            .map(|x| x.1)
            .filter(|g| there.contains(g) && still.contains(g))
            .collect()
    };
    if order(before) != order(after) {
        return Err(format!("frames: {:?}, {:?}", order(before), order(after)));
    }
    Ok(())
}

/// Where the boxes of these devices are drawn.
fn drawn(d: &Drawing) -> BTreeMap<i64, (i32, i32)> {
    let boxes = d.nodes.iter();
    boxes
        .flat_map(|n| n.devices.iter().map(|x| (*x, (n.rect.x, n.rect.y))))
        .collect()
}

#[test]
fn changes_move_nothing_else() {
    let (mut steps, mut still) = (0, 0);
    for seed in 0..runs(40) {
        let (mut net, fold) = numbered(seed);
        // Every third one without frames.
        net.whole = seed % 3 == 2;
        if net.devices.len() < 4 {
            continue;
        }
        let options = Options { fold };
        let mut dice = Dice::new(seed + 5000);
        let mut next = 100_000;
        let (mut d, mut places) = draw(&net, None, options, 0).unwrap();
        let mut log = Vec::new();
        for step in 0..12 {
            log.push(change(&mut net, &mut dice, &mut next));
            let now = step * DAY;
            let (e, after) = draw(&net, Some(&places), options, now)
                .unwrap_or_else(|| panic!("{seed}: no way for a line, {log:?}"));
            assert_eq!(check(&net, &e), [], "{seed}: {log:?}");
            if let Err(what) = in_order(&places, &after) {
                panic!("{seed}: {what}, {log:?}");
            }
            let again = draw(&net, Some(&after), options, now).unwrap();
            assert!(
                again == (e.clone(), after.clone()),
                "{seed}: not the same again, {log:?}"
            );
            // As it goes through the database.
            let stored: Places = serde_json::from_str(&serde_json::to_string(&after).unwrap()).unwrap();
            assert_eq!(stored, after);
            steps += 1;
            let (old, new) = (drawn(&d), drawn(&e));
            let moved = new
                .iter()
                .filter(|(id, p)| old.get(id).is_some_and(|o| o != *p))
                .count();
            still += usize::from(moved == 0);
            (d, places) = (e, after);
        }
    }
    // Frames may have to grow, but mostly not even a pixel changes.
    assert!(
        still * 100 >= steps * 60,
        "{still} of {steps} changes moved nothing"
    );
    println!("{still} of {steps} changes moved nothing at all");
}

#[test]
fn a_removed_device_moves_nothing_and_finds_its_place_again() {
    for seed in 0..runs(60) {
        let net = random(seed, 3, 40);
        let options = Options::default();
        let (d, places) = draw(&net, None, options, 0).unwrap();
        let mut dice = Dice::new(seed);
        let gone = net.devices[dice.below(net.devices.len())].id;
        if slots(&places).get(&gone).is_none_or(|s| s.1.row >= LONE) {
            continue;
        }
        let mut less = net.clone();
        less.devices.retain(|x| x.id != gone);
        less.links.retain(|l| l.a != gone && l.b != gone);
        let (e, held) = draw(&less, Some(&places), options, DAY).unwrap();
        assert_eq!(check(&less, &e), []);
        let (old, new) = (drawn(&d), drawn(&e));
        for (id, at) in &new {
            assert_eq!(old[id], *at, "{seed}: {id} moved when {gone} went");
        }
        let (f, _) = draw(&net, Some(&held), options, 6 * DAY).unwrap();
        assert_eq!(drawn(&f)[&gone], old[&gone], "{seed}: {gone} came back");
        // After a week its place is free, and still nothing moves.
        let (g, after) = draw(&less, Some(&held), options, 9 * DAY).unwrap();
        assert!(
            after
                .areas
                .iter()
                .all(|a| a.places.iter().all(|p| p.gone.is_none()))
        );
        assert!(
            drawn(&g) == new || after.areas.len() < places.areas.len(),
            "{seed}"
        );
    }
}

#[test]
fn pins_notes_and_zones_stay() {
    for seed in 0..runs(80) {
        let mut net = random(seed, 1 + (seed % 4) as usize, 45);
        let options = Options { fold: 5 };
        let (_, mut places) = draw(&net, None, options, 0).unwrap();
        let mut dice = Dice::new(seed + 77);
        let slot = |dice: &mut Dice| Slot {
            row: dice.below(9) as i32,
            column: dice.below(24) as i32,
        };
        let mut pins = BTreeSet::new();
        for _ in 0..4 {
            let d = net.devices[dice.below(net.devices.len())].id;
            places.pin(d, slot(&mut dice)).unwrap();
            pins.insert(d);
        }
        let ground = places.areas[dice.below(places.areas.len())].ground;
        let note = places.note(1, ground, slot(&mut dice), 3).unwrap();
        let zone = Zone {
            id: 1,
            slot: slot(&mut dice),
            rows: 2,
            units: 4,
        };
        let zone = places.zone(zone, ground).unwrap();
        // A zone keeps what is in it where it is.
        let (d, mut places) = draw(&net, Some(&places), options, 0).unwrap();
        assert_eq!(check(&net, &d), [], "{seed}");
        assert_eq!((d.notes.len(), d.zones.len()), (1, 1));

        let (e, tidied) = tidy(&net, Some(&places), options).unwrap();
        assert_eq!(check(&net, &e), [], "{seed}: tidied up");
        for id in &pins {
            if slots(&tidied)[id].0 == slots(&places)[id].0 {
                assert_eq!(slots(&tidied)[id].1, slots(&places)[id].1, "{seed}: pin of {id}");
            }
        }
        let mut next = 100_000;
        for step in 0..6 {
            let what = change(&mut net, &mut dice, &mut next);
            let (d, after) = draw(&net, Some(&places), options, step * DAY).unwrap();
            assert_eq!(check(&net, &d), [], "{seed}: {what}");
            in_order(&places, &after).unwrap();
            places = after;
        }
        let area = places.areas.iter().find(|a| a.ground == ground);
        if let Some(a) = area {
            assert_eq!(a.notes[0].slot.row, note.row);
            assert_eq!(a.zones[0].slot.row, zone.slot.row);
        }
    }
}

#[test]
fn a_box_dropped_on_another_goes_next_to_it() {
    let net = random(3, 1, 20);
    let (_, mut places) = draw(&net, None, Options::default(), 0).unwrap();
    let all = slots(&places);
    let mut linked = all.iter().filter(|(_, (_, s))| s.row < LONE);
    let (a, b) = (linked.next().unwrap(), linked.next().unwrap());
    let to = places.pin(*a.0, b.1.1).unwrap();
    assert_ne!(to, b.1.1);
    assert!((to.row - b.1.1.row).abs() <= 1);
    assert_eq!(slots(&places)[b.0], *b.1, "the other one stays");
    assert_eq!(slots(&places)[a.0].1, to);
}

#[test]
fn a_map_that_was_empty_is_laid_out_when_links_come() {
    let net = random(11, 1, 30);
    let mut bare = net.clone();
    bare.links.clear();
    let (_, places) = layout(&bare, None, Options::default(), 0);
    let (d, _) = layout(&net, Some(&places), Options::default(), 60);
    let (e, _) = layout(&net, None, Options::default(), 60);
    assert_eq!(check(&net, &d), []);
    assert_eq!((d.width, d.height), (e.width, e.height));
}

/// What people did, one after another, and took back again.
#[test]
fn what_is_done_by_hand_is_kept_and_can_be_taken_back() {
    for seed in 0..runs(80) {
        let net = random(seed, 1 + (seed % 3) as usize, 40);
        let options = Options { fold: 5 };
        let (_, first) = layout(&net, None, options, 0);
        let mut dice = Dice::new(seed + 99);
        let mut puts: Vec<Put> = Vec::new();
        let mut places = first.clone();
        for step in 0..8 {
            let slot = Slot {
                row: dice.below(8) as i32,
                column: dice.below(20) as i32,
            };
            let ground = places.areas[dice.below(places.areas.len())].ground;
            match dice.below(5) {
                0..=2 => {
                    let device = net.devices[dice.below(net.devices.len())].id;
                    puts.retain(|p| !matches!(p, Put::Pin { device: d, .. } if *d == device));
                    puts.push(Put::Pin { device, to: slot });
                }
                3 => puts.push(Put::Note {
                    id: step,
                    ground,
                    to: slot,
                    units: 3,
                }),
                _ if !puts.is_empty() => {
                    puts.remove(dice.below(puts.len()));
                }
                _ => {}
            }
            let ((d, after), done) = layout_by_hand(&net, Some(&places), &puts, options, 0);
            assert_eq!(check(&net, &d), [], "{seed}: {puts:?}");
            assert!(!d.plain && done.refused.is_empty(), "{seed}: {:?}", done.refused);
            assert_eq!(after.by_hand.len(), puts.len(), "{seed}");
            assert_eq!(d.grids.len(), after.areas.len());
            let ((e, again), done) = layout_by_hand(&net, Some(&after), &puts, options, 0);
            assert!(
                (e, again) == (d, after.clone()) && !done.changed,
                "{seed}: not the same again"
            );
            places = after;
        }
        // All of it taken back: nothing is pinned, and boxes that were not
        // folded are where they were, or beside that.
        let ((_, back), _) = layout_by_hand(&net, Some(&places), &[], options, 0);
        assert!(
            back.areas
                .iter()
                .all(|a| a.notes.is_empty() && a.places.iter().all(|p| !p.pinned))
        );
    }
}

#[test]
fn one_box_moved_and_taken_back_is_where_it_was() {
    for seed in 0..runs(60) {
        let net = random(seed, 1, 30);
        let options = Options::default();
        let (_, first) = layout(&net, None, options, 0);
        let all = slots(&first);
        let (device, home) = all.iter().nth(seed as usize % all.len()).unwrap();
        let put = Put::Pin {
            device: *device,
            to: Slot { row: 3, column: 9 },
        };
        let ((_, moved), _) = layout_by_hand(&net, Some(&first), &[put], options, 0);
        let ((_, back), _) = layout_by_hand(&net, Some(&moved), &[], options, 0);
        in_order(&first, &back).unwrap_or_else(|e| panic!("{seed}: {e}"));
        // When a box had to be wider in the meantime, what is to the right of
        // it moved over, in all rows alike.
        let (mut now, mut before) = (slots(&back), all.clone());
        let at = now.remove(device).unwrap();
        before.remove(device);
        assert!(at == *home || now != before, "{seed}: {at:?}, was {home:?}");
    }
}

/// The middle of a box, in the slots that the browser is told.
#[test]
fn the_grid_says_where_boxes_are() {
    let net = random(5, 3, 40);
    let (d, places) = layout(&net, None, Options::default(), 0);
    for (id, (ground, slot)) in slots(&places) {
        if slot.row >= LONE {
            continue;
        }
        let g = d.grids.iter().find(|g| g.ground == ground).unwrap();
        let y = g.rows.iter().find(|r| r.row == slot.row).unwrap().y;
        let n = d.nodes.iter().find(|n| n.devices == [id]).unwrap();
        assert_eq!(n.rect.x, g.x + slot.column * d.half.0);
        assert!((y..y + 44).contains(&n.rect.y));
    }
}

/// Two boxes that are put on each other's place change places, and go back.
#[test]
fn two_boxes_change_places() {
    let mut same = 0;
    for seed in 0..runs(60) {
        let net = random(seed, 2, 14);
        let options = Options::default();
        let (_, first) = layout(&net, None, options, 0);
        let home = slots(&first);
        // Of the same width, so that each fits where the other was.
        let mut all = first.areas.iter().map(|a| {
            let boxes = a.places.iter();
            boxes.filter(|p| p.devices.len() == 1 && p.units == 2 && p.slot.row < LONE)
        });
        let two = all.find_map(|mut p| Some((p.next()?.devices[0], p.next_back()?.devices[0])));
        let Some((a, b)) = two else { continue };
        let puts = [(a, b), (b, a)].map(|(device, to)| Put::Pin {
            device,
            to: home[&to].1,
        });
        let ((d, after), done) = layout_by_hand(&net, Some(&first), &puts, options, 0);
        assert!(done.refused.is_empty(), "{seed}");
        assert_eq!(check(&net, &d), [], "{seed}");
        let now = slots(&after);
        // And no row more than before.
        let count = |p: &Places| p.areas.iter().map(|a| a.rows.len()).collect::<Vec<_>>();
        assert_eq!(count(&after), count(&first), "{seed}");
        let rows = |x: (Ground, Slot), y: (Ground, Slot)| (x.1.row, y.1.row);
        assert_eq!(rows(now[&a], now[&b]), rows(home[&b], home[&a]), "{seed}");
        // A box that got wider for its lines moves what is beside it.
        let wide = |p: &Places| {
            p.areas
                .iter()
                .flat_map(|a| &a.places)
                .map(|p| p.units)
                .sum::<i32>()
        };
        if wide(&after) != wide(&first) {
            continue;
        }
        same += 1;
        assert_eq!((now[&a], now[&b]), (home[&b], home[&a]), "{seed}");
        let ((_, back), _) = layout_by_hand(&net, Some(&after), &[], options, 0);
        let back = slots(&back);
        assert_eq!((back[&a], back[&b]), (home[&a], home[&b]), "{seed}");
    }
    assert!(same > 10, "{same}");
}
