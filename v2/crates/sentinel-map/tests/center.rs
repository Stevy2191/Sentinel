//! A site in the middle, with the others around it: found by itself, or
//! chosen by a person. And what else makes a map easy to read.
#![allow(clippy::unwrap_used)]

use sentinel_map::bench::{Build, numbered, random};
use sentinel_map::keep::{Center, Slot};
use sentinel_map::network::{Device, Kind, Link, Network, Tier};
use sentinel_map::{Drawing, Ground, Options, Places, Put, check, draw, layout_by_hand, tidy};

const NOW: i64 = 0;

/// Sites with a switch each, linked like this, and the internet at two of
/// them, so that no site stands above the others.
fn linked(sites: i64, links: &[(i64, i64)]) -> Network {
    let mut b = Build::default();
    let internet = b.device(None, Kind::Internet, None);
    let mut heads = vec![0];
    for n in 1..=sites {
        let s = b.site();
        let head = b.device(Some(s), Kind::Switch, Some(Tier::Core));
        b.below(s, head, n as usize % 4);
        if n <= 2 {
            let fw = b.device(Some(s), Kind::Firewall, None);
            b.link(internet, fw);
            b.link(fw, head);
        }
        heads.push(head);
    }
    for (x, y) in links {
        b.link(heads[*x as usize], heads[*y as usize]);
    }
    b.net
}

/// The sites of each band, from left to right.
fn bands(p: &Places) -> Vec<Vec<i64>> {
    let mut out: Vec<Vec<i64>> = Vec::new();
    for a in &p.areas {
        if let Ground::Site(s) = a.ground {
            out.resize(out.len().max(a.band), Vec::new());
            out[a.band - 1].push(s.unwrap_or(0));
        }
    }
    out
}

/// It has sites on both sides, and as many rows above as below.
fn is_in_the_middle(p: &Places, site: i64) -> bool {
    let all = bands(p);
    let at = all.iter().position(|b| b.contains(&site)).unwrap();
    let band = &all[at];
    let n = band.iter().position(|s| *s == site).unwrap();
    // With few sites, there may be none to put on one side.
    let sides = band.len() < 3 || (n > 0 && n + 1 < band.len());
    sides && at.abs_diff(all.len() - 1 - at) <= 1
}

fn site_of_center(p: &Places) -> Option<i64> {
    p.center.map(|c| c.site)
}

#[test]
fn the_site_that_most_are_linked_to_goes_to_the_middle() {
    for sites in 3..=30 {
        // Not the first one, and not the largest.
        let star: Vec<(i64, i64)> = (1..=sites).filter(|n| *n != 3).map(|n| (n, 3)).collect();
        let net = linked(sites, &star);
        let (d, p) = draw(&net, None, Options::default(), NOW).unwrap();
        assert_eq!(check(&net, &d), [], "{sites} sites");
        assert_eq!(
            p.center,
            Some(Center {
                site: 3,
                by_hand: false
            })
        );
        assert_eq!(d.center, Some(3));
        assert!(is_in_the_middle(&p, 3), "{sites} sites: {:?}", bands(&p));
    }
}

#[test]
fn without_a_clear_one_nothing_is_in_the_middle() {
    let ring = [(1, 2), (2, 3), (3, 4), (4, 1)];
    for net in [linked(2, &[(1, 2)]), linked(4, &ring), linked(4, &[])] {
        let (d, p) = draw(&net, None, Options::default(), NOW).unwrap();
        assert_eq!((p.center, d.center), (None, None));
    }
    // Two cables to one site count once.
    let mut net = linked(3, &[(1, 2), (2, 3)]);
    let again = net.links.len() as i64;
    let last = net.links[again as usize - 1].clone();
    net.links.extend((1..5).map(|n| Link {
        id: again + n,
        ..last.clone()
    }));
    assert_eq!(
        site_of_center(&draw(&net, None, Options::default(), NOW).unwrap().1),
        Some(2)
    );
}

#[test]
fn it_stays_in_the_middle_until_somebody_tidies_up() {
    let mut net = linked(6, &[(1, 2), (2, 3), (2, 4), (5, 6)]);
    let (_, places) = draw(&net, None, Options::default(), NOW).unwrap();
    assert_eq!(site_of_center(&places), Some(2));
    // Another one has more links now.
    let more = linked(6, &[(1, 2), (2, 3), (2, 4), (5, 6), (5, 1), (5, 3), (5, 4)]);
    net.links = more.links;
    let (_, later) = draw(&net, Some(&places), Options::default(), NOW).unwrap();
    assert_eq!((site_of_center(&later), bands(&later)), (Some(2), bands(&places)));
    let (_, tidied) = tidy(&net, Some(&later), Options::default()).unwrap();
    assert_eq!(site_of_center(&tidied), Some(5));
}

#[test]
fn a_person_chooses_another_and_takes_it_back() {
    let runs = std::env::var("MAP_RUNS")
        .ok()
        .and_then(|n| n.parse::<u64>().ok())
        .map_or(60, |n| n / 10);
    let mut chosen = 0;
    for seed in 0..runs {
        let (mut net, fold) = if seed % 2 == 0 {
            numbered(seed)
        } else {
            (random(seed, 9, 60), 12)
        };
        let options = Options { fold };
        // Something that is pinned has to come through as well.
        let pins: Vec<Put> = net
            .devices
            .iter()
            .filter(|d| d.site.is_some())
            .take(1)
            .map(|d| Put::Pin {
                device: d.id,
                to: Slot { row: 2, column: 5 },
            })
            .collect();
        let ((d, first), _) = layout_by_hand(&net, None, &pins, options, NOW);
        let sites: Vec<i64> = net.sites.iter().map(|s| s.id).collect();
        let mut places = first.clone();
        for site in sites
            .iter()
            .filter(|s| net.devices.iter().any(|d| d.site == Some(**s)))
        {
            net.center = Some(*site);
            let ((e, after), done) = layout_by_hand(&net, Some(&places), &pins, options, NOW);
            assert!(done.refused.is_empty(), "{seed}, {site}");
            assert!(!e.plain, "{seed}, {site}");
            assert_eq!(check(&net, &e), [], "{seed}, {site}");
            assert_eq!(
                after.center,
                Some(Center {
                    site: *site,
                    by_hand: true
                })
            );
            assert!(
                is_in_the_middle(&after, *site),
                "{seed}, {site}: {:?}",
                bands(&after)
            );
            // The same again, also as it goes through the database.
            let stored: Places = serde_json::from_str(&serde_json::to_string(&after).unwrap()).unwrap();
            assert_eq!(stored, after);
            let ((f, _), _) = layout_by_hand(&net, Some(&stored), &pins, options, NOW);
            assert!(e == f, "{seed}, {site}: not the same again");
            places = after;
            chosen += 1;
        }
        net.center = None;
        let ((back, _), _) = layout_by_hand(&net, Some(&places), &pins, options, NOW);
        assert!(back == d, "{seed}: not as it was");
    }
    assert!(chosen > 100, "{chosen}");
}

#[test]
fn what_is_new_stays_when_the_choice_is_taken_back() {
    let mut net = linked(5, &[(1, 2), (2, 3), (2, 4), (2, 5)]);
    let (_, first) = draw(&net, None, Options::default(), NOW).unwrap();
    net.center = Some(4);
    let (_, chosen) = draw(&net, Some(&first), Options::default(), NOW).unwrap();
    net.devices.push(Device {
        id: 900,
        site: Some(4),
        kind: Kind::Switch,
        tier: None,
    });
    let up = net.devices.iter().find(|d| d.site == Some(4)).unwrap().id;
    net.links.push(Link {
        id: 900,
        a: up,
        b: 900,
        standby: false,
        pair: false,
        named: false,
    });
    let (_, later) = draw(&net, Some(&chosen), Options::default(), NOW).unwrap();
    net.center = None;
    let (d, back) = draw(&net, Some(&later), Options::default(), NOW).unwrap();
    assert_eq!(check(&net, &d), []);
    assert_eq!(bands(&back), bands(&first));
    assert!(d.nodes.iter().any(|n| n.devices.contains(&900)));
}

fn at(d: &Drawing, device: i64) -> sentinel_map::drawing::Rect {
    d.nodes.iter().find(|n| n.devices == [device]).unwrap().rect
}

#[test]
fn a_shared_line_goes_straight_down_before_it_splits() {
    // The row between them is only used in the other site.
    let mut b = Build::default();
    let (one, two) = (b.site(), b.site());
    let top = b.device(Some(one), Kind::Switch, Some(Tier::Core));
    let below: Vec<i64> = (0..2)
        .map(|_| b.device(Some(one), Kind::Switch, Some(Tier::Access)))
        .collect();
    below.iter().for_each(|x| b.link(top, *x));
    let other = b.device(Some(two), Kind::Switch, Some(Tier::Core));
    let between = b.device(Some(two), Kind::Switch, Some(Tier::Distribution));
    let last = b.device(Some(two), Kind::Switch, Some(Tier::Access));
    b.link(other, between);
    b.link(between, last);
    let (d, _) = draw(&b.net, None, Options::default(), NOW).unwrap();
    let passed = at(&d, between).bottom();
    for x in below {
        let line = d.lines.iter().find(|l| d.nodes[l.to].devices == [x]).unwrap();
        let (first, second) = (line.path[0], line.path[1]);
        assert_eq!(first.x, second.x);
        assert!(second.y > passed, "it turns at {}, above {passed}", second.y);
    }
}

#[test]
fn a_site_name_has_the_room_up_to_the_first_line() {
    let net = linked(3, &[(1, 2)]);
    let (d, _) = draw(&net, None, Options::default(), NOW).unwrap();
    // Nothing comes in from above.
    let free = d.frames.iter().find(|f| f.site == Some(3)).unwrap();
    assert_eq!(free.title.right(), free.rect.right() - 12);
    // The line from the internet does.
    let crossed = d.frames.iter().find(|f| f.site == Some(1)).unwrap();
    assert!(crossed.title.right() < crossed.rect.right() - 12);
}
