//! Draws made-up networks as SVG files, to look at them:
//! `cargo run --release -p sentinel-map --example drawings -- <folder>`.
//! Numbers after the folder draw those random networks of the tests instead.

use std::collections::BTreeMap;

use sentinel_map::bench::{hard, numbered};
use sentinel_map::network::{Kind, Network, Tier};
use sentinel_map::svg::{State, Words, svg};
use sentinel_map::{Options, check, layout};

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

fn main() -> std::io::Result<()> {
    let mut args = std::env::args().skip(1);
    let folder = args.next().unwrap_or_else(|| "drawings".into());
    std::fs::create_dir_all(&folder)?;
    let seeds: Vec<u64> = args.filter_map(|a| a.parse().ok()).collect();
    let mut all: Vec<(String, Network, usize)> = Vec::new();
    for seed in &seeds {
        let (net, fold) = numbered(*seed);
        all.push((format!("random {seed}"), net, fold));
    }
    if seeds.is_empty() {
        all.extend(
            hard()
                .into_iter()
                .map(|(name, net)| (name.into(), net, if name == "campus" { 3 } else { 12 })),
        );
    }
    for (name, net, fold) in all {
        let start = std::time::Instant::now();
        let d = layout(&net, Options { fold });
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
