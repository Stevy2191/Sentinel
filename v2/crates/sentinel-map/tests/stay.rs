//! Changes one after another: what was there stays where it was, what was
//! pinned stays pinned, and the drawing keeps the other promises.
#![allow(clippy::unwrap_used)]

use std::collections::{BTreeMap, BTreeSet};

use sentinel_map::bench::{Dice, numbered, random};
use sentinel_map::keep::{LONE, Slot, Zone};
use sentinel_map::network::{Device, Kind, Link, Network};
use sentinel_map::{Drawing, Ground, Options, Places, check, draw, layout, tidy};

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
