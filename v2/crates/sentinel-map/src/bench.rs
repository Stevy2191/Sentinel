//! Made-up networks to try the layout on: the hard ones by name, and as
//! many random ones as you like. The same number always gives the same
//! network.

use crate::network::{Device, Kind, Link, Network, Site, Tier};

/// Random numbers that are the same everywhere (SplitMix64). Not for
/// secrets.
#[derive(Debug, Clone)]
pub struct Dice(u64);

impl Dice {
    /// Starts at this number.
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    /// A number from 0 up to, and without, `n`.
    pub fn below(&mut self, n: usize) -> usize {
        usize::try_from(self.next() % (n.max(1) as u64)).unwrap_or(0)
    }
    /// True this often out of a hundred times.
    pub fn percent(&mut self, n: usize) -> bool {
        self.below(100) < n
    }
    /// Puts a list in another order.
    pub fn shuffle<T>(&mut self, list: &mut [T]) {
        for i in (1..list.len()).rev() {
            list.swap(i, self.below(i + 1));
        }
    }
}

/// Puts a network together.
#[derive(Debug, Clone, Default)]
pub struct Build {
    /// What it is so far.
    pub net: Network,
}

impl Build {
    /// A new site.
    pub fn site(&mut self) -> i64 {
        let id = self.net.sites.len() as i64 + 1;
        self.net.sites.push(Site { id, main: id == 1 });
        id
    }
    /// A new device.
    pub fn device(&mut self, site: Option<i64>, kind: Kind, tier: Option<Tier>) -> i64 {
        let id = self.net.devices.len() as i64 + 1;
        self.net.devices.push(Device { id, site, kind, tier });
        id
    }
    /// A new switch, whose row is found out.
    pub fn switch(&mut self, site: i64) -> i64 {
        self.device(Some(site), Kind::Switch, None)
    }
    /// A cable.
    pub fn link(&mut self, a: i64, b: i64) {
        self.cable(a, b, false, false);
    }
    /// A cable of some kind.
    pub fn cable(&mut self, a: i64, b: i64, standby: bool, pair: bool) {
        let id = self.net.links.len() as i64 + 1;
        self.net.links.push(Link {
            id,
            a,
            b,
            standby,
            pair,
            named: id % 9 == 0,
        });
    }
    /// The internet, a firewall and a core switch, one below the other.
    fn top(&mut self, site: i64) -> i64 {
        let net = self.device(Some(site), Kind::Internet, None);
        let fw = self.device(Some(site), Kind::Firewall, None);
        let core = self.device(Some(site), Kind::Switch, Some(Tier::Core));
        self.link(net, fw);
        self.link(fw, core);
        core
    }
    /// Switches below a switch.
    pub fn below(&mut self, site: i64, up: i64, n: usize) {
        for _ in 0..n {
            let s = self.switch(site);
            self.link(up, s);
        }
    }
}

/// Networks that are hard to draw, each with its name.
pub fn hard() -> Vec<(&'static str, Network)> {
    let mut all = Vec::new();
    let mut add = |name, make: &dyn Fn(&mut Build)| {
        let mut b = Build::default();
        make(&mut b);
        all.push((name, b.net));
    };
    add("nothing", &|_| {});
    add("one device", &|b| {
        let s = b.site();
        b.switch(s);
    });
    add("homelab", &|b| {
        let s = b.site();
        let (gw, sw) = (b.device(Some(s), Kind::Firewall, None), b.switch(s));
        b.link(gw, sw);
    });
    add("ring", &|b| {
        let s = b.site();
        let core = b.top(s);
        let ring: Vec<i64> = (0..6).map(|_| b.switch(s)).collect();
        b.link(core, ring[0]);
        b.link(core, ring[5]);
        for w in ring.windows(2) {
            b.link(w[0], w[1]);
        }
    });
    add("ring in one row", &|b| {
        let s = b.site();
        let core = b.top(s);
        let ring: Vec<i64> = (0..6)
            .map(|_| b.device(Some(s), Kind::Switch, Some(Tier::Distribution)))
            .collect();
        b.link(core, ring[0]);
        for i in 0..6 {
            b.link(ring[i], ring[(i + 1) % 6]);
        }
    });
    add("two cores", &|b| two_cores(b));
    add("full mesh", &|b| {
        let s = b.site();
        let all: Vec<i64> = (0..8)
            .map(|_| b.device(Some(s), Kind::Switch, Some(Tier::Core)))
            .collect();
        mesh(b, &all);
    });
    add("full mesh without roles", &|b| {
        let s = b.site();
        let all: Vec<i64> = (0..10).map(|_| b.switch(s)).collect();
        mesh(b, &all);
    });
    add("ten in a chain", &|b| {
        let s = b.site();
        let mut up = b.top(s);
        for _ in 0..10 {
            let next = b.switch(s);
            b.link(up, next);
            up = next;
        }
    });
    add("sixty on one", &|b| {
        let s = b.site();
        let core = b.top(s);
        b.below(s, core, 60);
    });
    add("no firewall", &|b| {
        let s = b.site();
        let core = b.switch(s);
        for n in [3, 5, 1, 8] {
            let d = b.switch(s);
            b.link(core, d);
            b.below(s, d, n);
        }
    });
    add("no links", &|b| {
        let s = b.site();
        for _ in 0..17 {
            b.switch(s);
        }
    });
    add("islands", &|b| {
        let s = b.site();
        let core = b.top(s);
        b.below(s, core, 5);
        for n in [3, 1, 4] {
            let lone = b.switch(s);
            b.below(s, lone, n);
        }
        for _ in 0..4 {
            b.switch(s);
        }
    });
    add("several cables", &|b| {
        let s = b.site();
        let core = b.top(s);
        let d = b.switch(s);
        for _ in 0..4 {
            b.link(d, core);
        }
        b.below(s, d, 2);
        b.link(d, d); // plugged into itself
        b.link(d, 999); // to nowhere
    });
    add("every access switch on two", &|b| {
        let s = b.site();
        let (one, two) = (b.top(s), b.device(Some(s), Kind::Switch, Some(Tier::Core)));
        b.link(one, two);
        for _ in 0..14 {
            let a = b.switch(s);
            b.link(one, a);
            b.link(two, a);
        }
    });
    add("campus", &|b| campus(b));
    add("production and recovery", &|b| {
        let mut cores = Vec::new();
        for _ in 0..2 {
            let s = b.site();
            let net = b.device(Some(s), Kind::Internet, None);
            let fw: Vec<i64> = (0..2).map(|_| b.device(Some(s), Kind::Firewall, None)).collect();
            let core: Vec<i64> = (0..2)
                .map(|_| b.device(Some(s), Kind::Switch, Some(Tier::Core)))
                .collect();
            for (i, wall) in fw.iter().enumerate() {
                b.cable(net, *wall, i == 1, false);
                b.cable(*wall, core[i], i == 1, false);
            }
            b.cable(fw[0], fw[1], true, true);
            b.link(core[0], core[1]);
            for _ in 0..4 {
                let rack = b.switch(s);
                b.link(core[0], rack);
                b.link(core[1], rack);
            }
            cores.push(core);
        }
        b.link(cores[0][1], cores[1][0]);
    });
    add("ten sites", &|b| branches(b, 10, 4));
    add("a hundred sites", &|b| branches(b, 100, 5));
    all
}

fn mesh(b: &mut Build, all: &[i64]) {
    for (i, x) in all.iter().enumerate() {
        for y in &all[i + 1..] {
            b.link(*x, *y);
        }
    }
}

fn two_cores(b: &mut Build) {
    let s = b.site();
    let net = b.device(Some(s), Kind::Internet, None);
    let fw: Vec<i64> = (0..2).map(|_| b.device(Some(s), Kind::Firewall, None)).collect();
    let core: Vec<i64> = (0..2)
        .map(|_| b.device(Some(s), Kind::Switch, Some(Tier::Core)))
        .collect();
    for (f, wall) in fw.iter().enumerate() {
        b.cable(net, *wall, f == 1, false);
        for c in &core {
            b.cable(*wall, *c, f == 1, false);
        }
    }
    b.cable(fw[0], fw[1], true, true);
    b.link(core[0], core[1]);
    for n in [4, 3, 6, 2] {
        let d = b.switch(s);
        b.link(core[0], d);
        b.link(core[1], d);
        b.below(s, d, n);
    }
}

/// The campus of the page design: one site with the internet, the firewalls
/// and the core, and two that hang from it.
fn campus(b: &mut Build) {
    let (hq, annex, dc) = (b.site(), b.site(), b.site());
    let net = b.device(None, Kind::Internet, None);
    let fw: Vec<i64> = (0..2).map(|_| b.device(Some(hq), Kind::Firewall, None)).collect();
    let core = b.device(Some(hq), Kind::Switch, Some(Tier::Core));
    b.link(net, fw[0]);
    b.cable(net, fw[1], true, false);
    b.cable(fw[0], fw[1], true, true);
    b.link(fw[0], core);
    b.cable(fw[1], core, true, false);
    for (site, n) in [(annex, 3), (hq, 8), (dc, 4)] {
        let d = b.device(Some(site), Kind::Switch, Some(Tier::Distribution));
        b.link(core, d);
        if site == dc {
            b.link(core, d);
        }
        b.below(site, d, n);
    }
}

/// A main site, and others that each have one switch on its core and a few
/// more below.
pub fn branches(b: &mut Build, sites: usize, each: usize) {
    let hq = b.site();
    let core = b.top(hq);
    for _ in 0..2 {
        let d = b.switch(hq);
        b.link(core, d);
        b.below(hq, d, 4);
    }
    for i in 1..sites {
        let s = b.site();
        let d = b.device(Some(s), Kind::Switch, Some(Tier::Distribution));
        b.link(core, d);
        b.below(s, d, (i * 7) % (each + 1));
    }
}

/// A random network of up to so many sites and devices: mostly a sensible
/// one, with things that nobody plans.
pub fn random(seed: u64, sites: usize, devices: usize) -> Network {
    let mut dice = Dice::new(seed);
    let mut b = Build::default();
    let mut heads: Vec<i64> = Vec::new();
    let mut left = devices;
    if dice.percent(30) {
        heads.push(b.device(None, Kind::Internet, None));
    }
    for n in 0..sites {
        let s = b.site();
        let share = (left / (sites - n)).max(1);
        let count = if n + 1 == sites {
            left
        } else {
            1 + dice.below(share * 2)
        }
        .min(left);
        if count == 0 {
            continue;
        }
        left -= count;
        let mut own: Vec<i64> = Vec::new();
        let edges = if dice.percent(50) {
            dice.below(3).min(count)
        } else {
            0
        };
        if edges > 0 && dice.percent(60) {
            own.push(b.device(Some(s), Kind::Internet, None));
        }
        let cores = 1 + dice.below(3);
        let tagged = dice.percent(60);
        // How many a switch has below it before the next one is used.
        let fan = 1 + dice.below(12);
        for i in 0..count {
            let kind = match i {
                _ if i < edges && dice.percent(70) => Kind::Firewall,
                _ if i < edges => Kind::Router,
                _ if dice.percent(3) => Kind::Other,
                _ => Kind::Switch,
            };
            let tier = (tagged && (edges..edges + cores).contains(&i))
                .then_some(Tier::Core)
                .or_else(|| {
                    dice.percent(4)
                        .then(|| [Tier::Edge, Tier::Core, Tier::Distribution, Tier::Access][dice.below(4)])
                });
            let new = b.device(Some(s), kind, tier);
            if !own.is_empty() && !dice.percent(4) {
                let to = own[(i / fan).min(own.len() - 1)];
                b.link(to, new);
                if dice.percent(12) {
                    b.link(new, to);
                }
                if dice.percent(20) {
                    let other = own[dice.below(own.len())];
                    b.cable(other, new, dice.percent(30), false);
                }
                if i < edges && dice.percent(50) {
                    b.cable(to, new, true, true);
                }
            }
            own.push(new);
        }
        heads.push(own[dice.below(own.len().min(4))]);
        if dice.percent(10) {
            heads.push(own[dice.below(own.len())]);
        }
    }
    // Sites on one another.
    let hub = heads.first().copied();
    for i in 1..heads.len() {
        if dice.percent(90) {
            let to = if dice.percent(80) {
                hub.unwrap_or(heads[i])
            } else {
                heads[dice.below(i)]
            };
            b.link(heads[i], to);
        }
        if dice.percent(10) {
            let to = heads[dice.below(heads.len())];
            b.cable(heads[i], to, true, false);
        }
    }
    b.net
}

/// The random network with this number, of any size up to 8 sites and 90
/// devices, and after how many switches in a row to fold.
pub fn numbered(seed: u64) -> (Network, usize) {
    let mut dice = Dice::new(seed);
    let (sites, devices) = (1 + dice.below(8), 1 + dice.below(90));
    (random(seed, sites, devices), [3, 12, 1000][dice.below(3)])
}
