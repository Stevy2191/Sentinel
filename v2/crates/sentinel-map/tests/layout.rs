//! The layout against made-up networks: whatever comes in, the checker
//! finds nothing wrong.
#![allow(clippy::unwrap_used)]

use sentinel_map::bench::{Dice, hard, numbered, random};
use sentinel_map::{Options, check, draw, layout, plain};

const FOLDS: [usize; 3] = [3, 12, 1000];

#[test]
fn hard_networks_keep_the_promises() {
    for (name, net) in hard() {
        for fold in FOLDS {
            let (d, _) =
                draw(&net, None, Options { fold }, 0).unwrap_or_else(|| panic!("{name}: no way for a line"));
            assert_eq!(check(&net, &d), [], "{name}, folded after {fold}");
            assert!(check(&net, &plain(&net)).is_empty(), "{name} as a plain grid");
        }
    }
}

#[test]
fn random_networks_keep_the_promises() {
    // Many more run with `MAP_RUNS=10000 cargo test --release`.
    let runs = std::env::var("MAP_RUNS")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(300);
    let mut bad = Vec::new();
    for (seed, whole) in (0..runs).flat_map(|n| [(n, false), (n, true)]) {
        let (mut net, fold) = numbered(seed);
        net.whole = whole;
        match draw(&net, None, Options { fold }, 0) {
            None => bad.push(format!("{seed}, whole {whole}: no way for a line")),
            Some((d, _)) => {
                if let Some(f) = check(&net, &d).first() {
                    bad.push(format!("{seed}, whole {whole}: {f}"));
                }
            }
        }
    }
    assert!(
        bad.is_empty(),
        "{} of twice {runs}: {:#?}",
        bad.len(),
        &bad[..bad.len().min(12)]
    );
}

#[test]
fn the_order_the_data_comes_in_changes_nothing() {
    for seed in 0..40 {
        let net = random(seed, 4, 60);
        let first = layout(&net, None, Options::default(), 0);
        let mut other = net.clone();
        let mut dice = Dice::new(seed + 1000);
        dice.shuffle(&mut other.devices);
        dice.shuffle(&mut other.links);
        dice.shuffle(&mut other.sites);
        for l in &mut other.links {
            if dice.percent(50) {
                std::mem::swap(&mut l.a, &mut l.b);
            }
        }
        assert_eq!(layout(&other, None, Options::default(), 0), first, "{seed}");
    }
}

#[test]
fn large_networks_are_quick() {
    // The real limit is one second; a debug build on a busy machine is much
    // slower than what people run.
    let most = if cfg!(debug_assertions) { 20 } else { 1 };
    for (sites, seed) in [(1, 1), (10, 2), (100, 3), (100, 4)] {
        let net = random(seed, sites, 500);
        assert_eq!(net.sites.len(), sites);
        let start = std::time::Instant::now();
        let (d, _) = draw(&net, None, Options { fold: 1000 }, 0).unwrap();
        assert!(
            start.elapsed().as_secs() < most,
            "{sites} sites: {:?}",
            start.elapsed()
        );
        assert_eq!(check(&net, &d), [], "{sites} sites");
    }
}
