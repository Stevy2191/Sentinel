//! The checker finds faults that are put in on purpose. If it could miss
//! them, a clean result would say nothing about the layout.
#![allow(clippy::unwrap_used)]

use sentinel_map::bench::hard;
use sentinel_map::check::{Fault, check};
use sentinel_map::drawing::{Drawing, Noted, Point, Rect, Zoned};
use sentinel_map::{Network, Options, layout};

fn campus() -> (Network, Drawing) {
    let net = hard().into_iter().find(|n| n.0 == "campus").unwrap().1;
    let d = layout(&net, None, Options::default(), 0).0;
    assert!(!d.plain && check(&net, &d).is_empty());
    (net, d)
}

/// Spoils a good drawing, and expects a fault of this kind.
fn spoil(what: &str, change: impl FnOnce(&mut Drawing), found: impl Fn(&Fault) -> bool) {
    let (net, mut d) = campus();
    change(&mut d);
    let faults = check(&net, &d);
    assert!(faults.iter().any(found), "{what}: {faults:?}");
}

/// A line that turns at least twice, and one that shares a trunk.
fn bent(d: &Drawing) -> usize {
    d.lines
        .iter()
        .position(|l| l.trunk.is_none() && l.path.len() == 4)
        .unwrap()
}
fn shared(d: &Drawing) -> usize {
    d.lines
        .iter()
        .position(|l| l.trunk.is_some() && l.path.len() == 4)
        .unwrap()
}

#[test]
fn boxes_that_touch() {
    spoil(
        "on top",
        |d| d.nodes[4].rect = d.nodes[5].rect,
        |f| matches!(f, Fault::Close("box", _, "box", _)),
    );
    spoil(
        "too near",
        |d| {
            let (a, b) = (0..d.nodes.len())
                .flat_map(|a| (0..d.nodes.len()).map(move |b| (a, b)))
                .find(|(a, b)| {
                    let (a, b) = (d.nodes[*a].rect, d.nodes[*b].rect);
                    a.y == b.y && b.x > a.x
                })
                .unwrap();
            d.nodes[b].rect.x = d.nodes[a].rect.right() + 15;
        },
        |f| matches!(f, Fault::Close("box", _, "box", _)),
    );
    spoil(
        "frames",
        |d| {
            let r = d.frames[0].rect;
            d.frames[1].rect = Rect::new(r.right() + 10, r.y, r.w, r.h);
        },
        |f| matches!(f, Fault::Close("frame", 0, "frame", 1)),
    );
    spoil(
        "on the name of a site",
        |d| (d.nodes[4].rect.x, d.nodes[4].rect.y) = (d.frames[0].title.x, d.frames[0].title.y),
        |f| matches!(f, Fault::Close(_, _, "title", _) | Fault::Close("title", _, _, _)),
    );
    spoil(
        "off the page",
        |d| d.nodes[0].rect.x = -4,
        |f| matches!(f, Fault::Outside("box", 0)),
    );
    spoil(
        "over the edge of its frame",
        |d| {
            let i = d
                .nodes
                .iter()
                .position(|n| n.rect.x > d.frames[0].rect.x && n.rect.y > d.frames[0].rect.y);
            d.nodes[i.unwrap()].rect.x = d.frames[0].rect.x - 20;
        },
        |f| matches!(f, Fault::Close("box", _, "frame", _)),
    );
    spoil(
        "in the frame of another site",
        |d| d.frames[0].site = Some(77),
        |f| matches!(f, Fault::Frame(_)),
    );
}

#[test]
fn words_that_cover_something() {
    let labeled = |d: &Drawing| {
        d.lines
            .iter()
            .position(|l| l.label.is_some() && l.path.len() == 4)
            .unwrap()
    };
    spoil(
        "beside its line",
        |d| {
            let i = labeled(d);
            d.lines[i].label.as_mut().unwrap().x += 300;
        },
        |f| matches!(f, Fault::Adrift(_)),
    );
    spoil(
        "on a box",
        |d| {
            let i = labeled(d);
            d.lines[i].label.as_mut().unwrap().y += 12;
        },
        |f| matches!(f, Fault::Covered(_, "box", _)),
    );
    spoil(
        "on other words",
        |d| {
            let i = labeled(d);
            let r = d.lines[i].label;
            let j = d.lines.iter().rposition(|l| l.label.is_some()).unwrap();
            d.lines[j].label = r;
        },
        |f| matches!(f, Fault::Covered(_, "the words of line", _)),
    );
    spoil(
        "over another line",
        |d| {
            let (i, j) = (labeled(d), shared(d));
            let p = d.lines[j].path[3];
            d.lines[i].label = Some(Rect::new(p.x - 40, p.y - 14, 88, 10));
        },
        |f| matches!(f, Fault::Covered(_, "line", _)),
    );
}

#[test]
fn lines_through_things() {
    spoil(
        "through a box",
        |d| {
            let i = bent(d);
            let y = d.nodes[d.lines[i].to].rect.y;
            for p in &mut d.lines[i].path[1..3] {
                p.y = y + 20;
            }
        },
        |f| matches!(f, Fault::Through(_, "box", _)),
    );
    spoil(
        "through the frame of another site",
        |d| {
            // The core moves to the last site's frame, on paper.
            let other = d.frames.iter().map(|f| f.rect).max_by_key(|r| r.x).unwrap();
            let i = bent(d);
            let a = d.lines[i].path[0];
            let b = *d.lines[i].path.last().unwrap();
            let y = other.y + 60;
            let x = other.x + 4;
            d.lines[i].path = vec![a, Point { x, y: a.y }, Point { x, y }, Point { x: b.x, y }, b];
        },
        |f| matches!(f, Fault::Through(_, "frame", _)),
    );
    spoil(
        "along the edge of a frame",
        |d| {
            let i = bent(d);
            let y = d.frames[0].rect.y + 2;
            for p in &mut d.lines[i].path[1..3] {
                p.y = y;
            }
        },
        |f| matches!(f, Fault::Through(_, "frame", _)),
    );
}

#[test]
fn lines_that_cannot_be_told_apart() {
    let (a, b) = {
        let d = campus().1;
        let a = bent(&d);
        let far = |i: &usize| d.lines[*i].path[1].y == d.lines[a].path[1].y;
        (
            a,
            (0..d.lines.len())
                .filter(far)
                .find(|i| *i != a && d.lines[*i].path.len() == 4)
                .unwrap(),
        )
    };
    let over = |d: &mut Drawing, by: i32| {
        // Both run sideways in the same channel; now over the same stretch.
        let (x0, x1) = (d.lines[a].path[1].x, d.lines[a].path[2].x);
        let y = d.lines[a].path[1].y + by;
        d.lines[b].path[1] = Point { x: x0 + 8, y };
        d.lines[b].path[2] = Point { x: x1, y };
    };
    spoil("on top", |d| over(d, 0), |f| matches!(f, Fault::Together(..)));
    spoil("too near", |d| over(d, 6), |f| matches!(f, Fault::Together(..)));
    spoil(
        "a trunk that is none",
        |d| {
            let i = shared(d);
            d.lines[i].trunk = None;
        },
        |f| matches!(f, Fault::Together(..)),
    );
    spoil(
        "a trunk of strangers",
        |d| {
            let t = d.lines[shared(d)].trunk;
            d.lines[0].trunk = t;
        },
        |f| matches!(f, Fault::Trunk(..)),
    );
    spoil(
        "a corner on another line",
        |d| {
            let l = d.lines[bent(d)].clone();
            let mut other = l.clone();
            let y = l.path[1].y;
            let x = (l.path[1].x + l.path[2].x) / 2;
            other.path = vec![Point { x, y }, Point { x, y: y + 12 }];
            other.links = Vec::new();
            d.lines.push(other);
        },
        |f| matches!(f, Fault::Corner(..)),
    );
}

#[test]
fn lines_that_say_something_wrong() {
    spoil(
        "not up to the box",
        |d| {
            let i = bent(d);
            d.lines[i].path.last_mut().unwrap().y -= 5;
        },
        |f| matches!(f, Fault::Loose(_)),
    );
    spoil(
        "slanted",
        |d| {
            let i = bent(d);
            d.lines[i].path.remove(1);
        },
        |f| matches!(f, Fault::Loose(_)),
    );
    spoil(
        "to another box",
        |d| {
            let i = bent(d);
            d.lines[i].links = vec![d.lines[shared(d)].links[0]];
        },
        |f| matches!(f, Fault::Link(_)),
    );
    spoil(
        "a cable that is missing",
        |d| drop(d.lines.pop()),
        |f| matches!(f, Fault::Link(_)),
    );
    spoil(
        "a device that is missing",
        |d| drop(d.nodes.pop()),
        |f| matches!(f, Fault::Device(_, 0)),
    );
    spoil(
        "a device drawn twice",
        |d| {
            let id = d.nodes[0].devices[0];
            d.nodes[1].devices.push(id);
        },
        |f| matches!(f, Fault::Device(_, 2)),
    );
}

#[test]
fn notes_and_zones_in_the_way() {
    spoil(
        "a note on a box",
        |d| {
            d.notes.push(Noted {
                id: 1,
                rect: d.nodes[2].rect,
            })
        },
        |f| matches!(f, Fault::Close(_, _, "note", 0) | Fault::Close("note", 0, _, _)),
    );
    spoil(
        "a note on a line",
        |d| {
            let l = d.lines.iter().find(|l| l.path.len() > 2).unwrap();
            let p = l.path[1];
            d.notes.push(Noted {
                id: 1,
                rect: Rect::new(p.x - 4, p.y - 4, 8, 8),
            });
        },
        |f| matches!(f, Fault::Through(_, "note", 0)),
    );
    spoil(
        "a zone that cuts a box",
        |d| {
            let r = d.nodes[4].rect;
            d.zones.push(Zoned {
                id: 1,
                rect: Rect::new(r.x + 20, r.y - 40, 300, 200),
                title: Rect::new(r.x + 30, r.y - 36, 50, 16),
            });
        },
        |f| matches!(f, Fault::Close("zone", 0, "box", 4)),
    );
}
