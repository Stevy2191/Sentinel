//! Draws made-up networks as SVG files, to look at them:
//! `cargo run --release -p sentinel-map --example drawings -- <folder>`.
//! Numbers after the folder draw those random networks of the tests instead.

use std::collections::BTreeMap;

use sentinel_map::bench::{hard, numbered};
use sentinel_map::keep::{Slot, Zone};
use sentinel_map::network::{Device, Kind, Link, Network, Tier};
use sentinel_map::svg::{State, Words, svg};
use sentinel_map::{Options, Places, check, draw, layout};

/// Made-up names and states.
struct Names<'a> {
    net: &'a Network,
    tiers: BTreeMap<i64, Tier>,
    down: Vec<i64>,
}

impl Names<'_> {
    fn site_name(&self, site: Option<i64>) -> String {
        match (self.net.sites.len(), site) {
            (3, Some(2)) => "Annex".into(),
            (3, Some(3)) => "Data center".into(),
            (_, None) => "No site".into(),
            (_, Some(1)) => "HQ".into(),
            (_, Some(n)) => format!("Branch {}", n - 1),
        }
    }
}

impl Words for Names<'_> {
    fn node(&self, devices: &[i64]) -> (String, String, State) {
        let is_down = devices.iter().any(|d| self.down.contains(d));
        let cut = !is_down
            && self
                .net
                .links
                .iter()
                .any(|l| self.down.contains(&l.a) && devices.contains(&l.b));
        let state = if is_down {
            State::Down
        } else if cut {
            State::Unreachable
        } else {
            State::Ok
        };
        if devices.len() > 1 {
            return (format!("+ {} more", devices.len()), "all OK".into(), State::Quiet);
        }
        let id = devices[0];
        let kind = self.net.devices.iter().find(|d| d.id == id).map(|d| d.kind);
        let what = match (kind, self.tiers.get(&id)) {
            (Some(Kind::Internet), _) => return ("Internet".into(), String::new(), State::Ok),
            (Some(Kind::Firewall), _) => "fw",
            (Some(Kind::Router), _) => "rtr",
            (_, Some(Tier::Core)) => "core-sw",
            (_, Some(Tier::Distribution)) => "dist-sw",
            _ => "acc-sw",
        };
        let more = match state {
            State::Unreachable => "unreachable".into(),
            State::Down => "down 14 min".into(),
            _ => format!("{} devices", 7 + (id * 13) % 38),
        };
        (format!("{what}-{id:02}"), more, state)
    }
    fn site(&self, site: Option<i64>) -> String {
        let n = self.net.devices.iter().filter(|d| d.site == site).count();
        format!("{} · {n} devices", self.site_name(site))
    }
    fn line(&self, links: &[i64]) -> (String, State) {
        let of = self.net.links.iter().find(|l| links.contains(&l.id));
        if of.is_some_and(|l| self.down.contains(&l.a) || self.down.contains(&l.b)) {
            return ("down".into(), State::Down);
        }
        let used = links.first().map_or(0, |l| (l * 37) % 61);
        let speed = if links.len() > 1 {
            format!("{}×10G", links.len())
        } else {
            "10G".into()
        };
        (format!("{used} % · {speed}"), State::Ok)
    }
}

/// The campus some days later: more switches, one gone, one pinned, a note
/// and a zone. All else stands where it did.
fn later(net: &mut Network, options: Options) -> Option<Places> {
    let (d, mut places) = draw(net, None, options, 0)?;
    let of = |tier| d.nodes.iter().filter(move |n| n.tier == tier);
    let dist: Vec<i64> = of(Tier::Distribution)
        .filter_map(|n| n.devices.first().copied())
        .collect();
    let ground = places.areas.last()?.ground;
    let slot = |row, column| Slot { row, column };
    places.note(1, ground, slot(3, 0), 2).ok()?;
    let zone = Zone {
        id: 1,
        slot: slot(7, 0),
        rows: 2,
        units: 4,
    };
    places.zone(zone, ground).ok()?;
    let gone = of(Tier::Access).find_map(|n| n.devices.first().copied())?;
    net.devices.retain(|x| x.id != gone);
    net.links.retain(|l| l.a != gone && l.b != gone);
    for (n, up) in dist.iter().cycle().take(5).enumerate() {
        let id = 90 + i64::try_from(n).ok()?;
        let site = net.devices.iter().find(|x| x.id == *up)?.site;
        net.devices.push(Device {
            id,
            site,
            kind: Kind::Switch,
            tier: None,
        });
        net.links.push(Link {
            id: 1000 + id,
            a: *up,
            b: id,
            standby: false,
            pair: false,
            named: false,
        });
        places = draw(net, Some(&places), options, 60)?.1;
    }
    places.pin(91, slot(7, 1)).ok()?;
    Some(places)
}

fn main() -> std::io::Result<()> {
    let mut args = std::env::args().skip(1);
    let folder = args.next().unwrap_or_else(|| "drawings".into());
    std::fs::create_dir_all(&folder)?;
    let seeds: Vec<u64> = args.filter_map(|a| a.parse().ok()).collect();
    let mut all: Vec<(String, Network, usize, Option<Places>)> = Vec::new();
    for seed in &seeds {
        let (net, fold) = numbered(*seed);
        all.push((format!("random {seed}"), net, fold, None));
    }
    if seeds.is_empty() {
        all.extend(
            hard()
                .into_iter()
                .map(|(name, net)| (name.into(), net, if name == "campus" { 3 } else { 12 }, None)),
        );
        if let Some((_, mut net)) = hard().into_iter().find(|n| n.0 == "campus") {
            let places = later(&mut net, Options { fold: 5 });
            all.push(("campus later".into(), net, 5, places));
        }
    }
    for (name, net, fold, places) in all {
        let start = std::time::Instant::now();
        let d = layout(&net, places.as_ref(), Options { fold }, 0).0;
        let took = start.elapsed();
        let tiers = d
            .nodes
            .iter()
            .flat_map(|n| n.devices.iter().map(|i| (*i, n.tier)))
            .collect();
        // In the campus, the first distribution switch is down.
        let first = d
            .nodes
            .iter()
            .find(|n| name == "campus" && n.tier == Tier::Distribution);
        let down = first.map(|n| n.devices.clone()).unwrap_or_default();
        let names = Names {
            net: &net,
            tiers,
            down,
        };
        std::fs::write(
            format!("{folder}/{}.svg", name.replace(' ', "-")),
            svg(&d, &names),
        )?;
        println!(
            "{name}: {} devices, {} × {}, {} lines, plain: {}, {took:?}",
            net.devices.len(),
            d.width,
            d.height,
            d.lines.len(),
            d.plain
        );
        for f in check(&net, &d) {
            println!("  {f}");
        }
    }
    Ok(())
}
