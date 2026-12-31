//! The organization view against made-up organizations.
#![allow(clippy::unwrap_used)]

use std::collections::{BTreeMap, BTreeSet};

use sentinel_map::bench::Dice;
use sentinel_map::drawing::Rect;
use sentinel_map::sites::{Site, SiteDrawing, Sites, check, sites};

fn star(n: i64) -> Sites {
    Sites {
        sites: (1..=n)
            .map(|id| Site {
                id,
                devices: if id == 1 { 200 } else { 10 },
            })
            .collect(),
        links: (2..=n).map(|id| (1, id)).collect(),
        internet: (1..=n).collect(),
        center: None,
    }
}

/// Mostly a star, with sites behind others, second ways, and some that
/// nobody knows a way to.
fn random(seed: u64) -> Sites {
    let mut dice = Dice::new(seed);
    let most = [6, 17, 20, 45, 110, 200][dice.below(6)];
    let n = 1 + dice.below(most) as i64;
    let mut net = star(n);
    if dice.percent(30) {
        net.internet.clear();
    }
    net.links.clear();
    let (behind, lone, second) = (dice.below(40), dice.below(15), dice.below(50));
    for id in 2..=n {
        if dice.percent(lone) {
            continue;
        }
        let to = if dice.percent(behind) {
            1 + dice.below(n as usize) as i64
        } else {
            1
        };
        net.links.push((id, to));
        if dice.percent(second) {
            net.links.push((1 + dice.below(n as usize) as i64, id));
        }
    }
    net
}

fn good(name: &str, net: &Sites, d: &SiteDrawing) {
    assert!(!d.plain, "{name}: only boxes");
    assert_eq!(check(net, d), Vec::<String>::new(), "{name}");
}

#[test]
fn a_few_stand_around_the_main_site_and_more_in_rows() {
    for n in 1..=130 {
        let net = star(n);
        let (d, places) = sites(&net, None);
        good(&format!("{n} sites"), &net, &d);
        assert_eq!(d.main, Some(1));
        assert_eq!(d.rows, n > 16, "{n} sites");
        assert_eq!(places.unwrap().main, 1);
        assert_eq!(d.more, 0);
    }
    let mut net = star(17);
    net.internet.clear();
    assert!(!sites(&net, None).0.rows, "sixteen fit without the internet");
    assert_eq!(sites(&Sites::default(), None).0, SiteDrawing::default());
}

#[test]
fn nothing_overlaps_whatever_comes_in() {
    let runs = std::env::var("MAP_RUNS")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(600);
    for seed in 0..runs {
        let net = random(seed);
        let (d, _) = sites(&net, None);
        good(&format!("{seed}"), &net, &d);
    }
}

#[test]
fn a_site_behind_another_stands_beside_it() {
    let mut net = star(41);
    net.links.retain(|l| *l != (1, 24) && *l != (1, 30));
    net.links.extend([(23, 24), (24, 30)]);
    let (d, _) = sites(&net, None);
    good("chain", &net, &d);
    let at = |id: i64| d.boxes.iter().find(|b| b.site == id).unwrap();
    assert_eq!(
        (at(24).through, at(30).through, at(23).through),
        (Some(23), Some(24), Some(1))
    );
    for (a, b) in [(23, 24), (24, 30)] {
        assert_eq!(at(a).rect.y, at(b).rect.y);
        assert!(at(b).rect.x - at(a).rect.right() < 30);
        let line = d.lines.iter().find(|l| (l.a, l.b) == (a, b)).unwrap();
        assert_eq!(line.path.len(), 2, "a short straight line");
    }
}

#[test]
fn sites_without_a_way_stand_apart() {
    let mut net = star(30);
    net.links.retain(|l| l.1 < 25);
    net.links.push((27, 28));
    let (d, _) = sites(&net, None);
    good("lone", &net, &d);
    let caption = d.not_linked.unwrap();
    for b in &d.boxes {
        assert_eq!(b.rect.y > caption.y, b.site >= 25, "{}", b.site);
    }
}

#[test]
fn a_change_moves_nobody() {
    for seed in 0..200 {
        let mut dice = Dice::new(seed + 5000);
        let mut net = random(seed);
        let (first, mut places) = sites(&net, None);
        let mut before = first;
        for _ in 0..8 {
            let last = net.sites.iter().map(|s| s.id).max().unwrap();
            let main = before.main.unwrap();
            let grows = dice.percent(60);
            if grows {
                net.sites.push(Site {
                    id: last + 1,
                    devices: 4,
                });
                net.links.push((main, last + 1));
            } else if net.sites.len() > 3 && last != main {
                net.sites.retain(|s| s.id != last);
                net.links.retain(|l| l.0 != last && l.1 != last);
            }
            let (now, kept) = sites(&net, places.as_ref());
            good(&format!("{seed}"), &net, &now);
            let old: BTreeMap<i64, Rect> = before.boxes.iter().map(|b| (b.site, b.rect)).collect();
            // A page may get wider or taller, but nobody changes places.
            if now.rows == before.rows && now.main == before.main && now.small == before.small {
                let order = |d: &SiteDrawing| -> Vec<i64> {
                    let mut all: Vec<_> = d.boxes.iter().filter(|b| old.contains_key(&b.site)).collect();
                    // One that lost its way to the main site does move.
                    let way = |d: &SiteDrawing, id: i64| {
                        d.boxes.iter().find(|b| b.site == id).map(|b| b.through.is_some())
                    };
                    all.retain(|b| way(&now, b.site) == way(&before, b.site));
                    all.sort_by_key(|b| (b.rect.y, b.rect.x));
                    all.iter().map(|b| b.site).collect()
                };
                assert_eq!(order(&before), order(&now), "{seed}");
            }
            assert_eq!(sites(&net, kept.as_ref()).0, now, "{seed}: the same again");
            (before, places) = (now, kept);
        }
    }
}

#[test]
fn a_very_dense_one_says_what_it_leaves_out() {
    let mut net = star(60);
    for a in 2..=60 {
        net.links.extend((a + 1..=60).map(|b| (a, b)));
    }
    let (d, _) = sites(&net, None);
    good("dense", &net, &d);
    assert!(d.more > 1000);
}

#[test]
fn the_check_finds_what_is_wrong() {
    let net = star(41);
    let (d, _) = sites(&net, None);
    let bad = |change: &dyn Fn(&mut SiteDrawing)| {
        let mut d = d.clone();
        change(&mut d);
        check(&net, &d)
    };
    assert!(bad(&|_| ()).is_empty());
    let names: BTreeSet<bool> = [
        bad(&|d| d.boxes[5].rect = d.boxes[6].rect),
        bad(&|d| d.boxes[5].rect.x -= 400_000),
        bad(&|d| d.boxes.truncate(d.boxes.len() - 1)),
        bad(&|d| d.lines.truncate(d.lines.len() - 1)),
        bad(&|d| d.lines[3].path = d.lines[4].path.clone()),
        bad(&|d| d.lines[3].path[1].y += 700),
        bad(&|d| d.internet = None),
        bad(&|d| d.internet_label = d.internet),
    ]
    .iter()
    .map(Vec::is_empty)
    .collect();
    assert_eq!(names, BTreeSet::from([false]));
}

#[test]
fn the_main_site_can_be_chosen_and_given_back() {
    let mut net = star(6);
    net.sites.push(Site { id: 7, devices: 1 });
    let (first, places) = sites(&net, None);
    net.center = Some(3);
    let (d, chosen) = sites(&net, places.as_ref());
    good("chosen", &net, &d);
    assert_eq!(d.main, Some(3));
    assert_eq!(sites(&net, chosen.as_ref()).0, d);
    // One that nothing is linked to cannot be the main one.
    net.center = Some(7);
    assert_eq!(sites(&net, chosen.as_ref()).0.main, Some(1));
    net.center = None;
    assert_eq!(sites(&net, chosen.as_ref()).0, first);
}
