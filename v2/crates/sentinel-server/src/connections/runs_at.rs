//! At which site a host runs, from the ports that have it. No database here.
//! Developer notes: `v2/docs/dev/where-a-host-runs.md`.

use std::collections::{HashMap, HashSet};

/// A switch that said nothing for this long is not heard now (seconds).
pub const FRESH: i64 = 900;
/// A switch that was read is read again within this time, or does not answer.
const NEXT_READING: i64 = 600;
/// Two readings lie at least this far apart. They are five minutes, less what
/// one of them came late.
const TWO_READINGS: i64 = 240;
/// Who left can be in the table of a switch for this long. A port that has a
/// host for longer while another site has it on a closer one is a way there.
const REMEMBERS: i64 = 600;

/// Which sites there are, and which are parts of others.
#[derive(Debug, Clone, Default)]
pub struct Sites {
    above: HashMap<i64, Vec<i64>>,
}

impl Sites {
    /// From `(site, sites above it)`.
    pub fn new(above: HashMap<i64, Vec<i64>>) -> Self {
        Self { above }
    }

    /// The same, or one is a part of the other: nobody can tell them apart.
    pub fn same(&self, a: i64, b: i64) -> bool {
        let part = |a: i64, b: i64| self.above.get(&a).is_some_and(|up| up.contains(&b));
        a == b || part(a, b) || part(b, a)
    }

    /// Two that are apart, so that something can move at all.
    pub fn several(&self) -> bool {
        self.above
            .keys()
            .any(|a| self.above.keys().any(|b| !self.same(*a, *b)))
    }
}

/// A port that has a host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spot {
    /// The host.
    pub host: i64,
    /// The site of the switch.
    pub site: i64,
    /// The switch.
    pub switch: i64,
    /// The port.
    pub port: i64,
    /// The host is on it, not behind another switch on it.
    pub on_it: bool,
    /// Another site that the port is known to lead to.
    pub leads_to: Option<i64>,
    /// How many stations the port has: of two, the one with fewer is closer.
    pub stations: i64,
    /// Since when the port has it without a break (Unix seconds).
    pub since: i64,
    /// When the switch said so last.
    pub read: i64,
}

impl Spot {
    fn far(&self) -> (bool, i64) {
        (!self.on_it, self.stations)
    }
}

/// Where a host is by what was found out before.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stay {
    /// The site.
    pub site: i64,
    /// When it was seen there last.
    pub seen: i64,
}

/// Why nobody can say where a host runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Why {
    /// It is behind a port that leads to this site, and no switch there has it.
    Unread(i64),
    /// It is behind another switch at this site, which Sentinel does not read.
    Behind(i64),
    /// Two sites have it at the same time, as with a copy for a test.
    Both(i64, i64),
}

/// What a look says of a host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Look {
    /// Still where it was.
    Same(Spot),
    /// At another site than before, or the first one that is known.
    Moved(Spot),
    /// Nothing new, for a reason that people should know.
    Unclear(Why),
    /// Nothing new.
    Nothing,
}

/// A station in the MAC table of a switch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Station {
    /// The switch.
    pub switch: i64,
    /// The port.
    pub port: i64,
    /// Its MAC address.
    pub mac: String,
    /// Since when the port has it without a break, as far as we know (Unix
    /// seconds).
    pub since: i64,
    /// When the switch said so last.
    pub read: i64,
}

/// The ports that lead to another site though nobody said so. `at`: the site
/// of each switch.
///
/// Take a switch here and one at another site, and the stations that both have
/// at the same time. Behind the port that leads there are stations that the
/// other switch has on many of its ports. Behind a port of a server are only
/// some that the other switch has on one, its own way here. How many stations
/// a port has says nothing: a link that carries one VLAN can have fewer than
/// the port of a busy server.
pub fn ways(stations: &[Station], at: &HashMap<i64, i64>, sites: &Sites) -> HashSet<i64> {
    let mut by_mac: HashMap<&str, Vec<&Station>> = HashMap::new();
    for s in stations {
        by_mac.entry(&s.mac).or_default().push(s);
    }
    let apart = |a: i64, b: i64| {
        at.get(&a)
            .zip(at.get(&b))
            .is_some_and(|(a, b)| !sites.same(*a, *b))
    };
    // How many stations two ports share, and how many a port shares with a
    // switch.
    let mut ports: HashMap<(i64, i64), i64> = HashMap::new();
    let mut with: HashMap<(i64, i64), i64> = HashMap::new();
    let mut switch: HashMap<i64, i64> = HashMap::new();
    for all in by_mac.values() {
        for a in all {
            for b in all.iter().filter(|b| apart(a.switch, b.switch)) {
                // One that moved is in the table that was read before too.
                if a.read.min(b.read) - a.since.max(b.since) >= REMEMBERS {
                    *ports.entry((a.port, b.port)).or_default() += 1;
                    *with.entry((a.port, b.switch)).or_default() += 1;
                    switch.insert(a.port, a.switch);
                }
            }
        }
    }
    // For and against: stations that are there, and those that are here.
    let mut says: HashMap<(i64, i64), (i64, i64)> = HashMap::new();
    for (&(here, there), n) in &ports {
        let (Some(own), Some(other)) = (switch.get(&here), switch.get(&there)) else {
            continue;
        };
        // What else is on this port that they have on others, and the reverse.
        let elsewhere_there = with.get(&(here, *other)).map_or(0, |all| all - n);
        let elsewhere_here = with.get(&(there, *own)).map_or(0, |all| all - n);
        let (yes, no) = says.entry((here, *other)).or_default();
        if elsewhere_there >= 2 && elsewhere_there > 2 * elsewhere_here {
            *yes += n;
        } else if elsewhere_there < 2 || elsewhere_here > 2 * elsewhere_there {
            *no += n;
        }
    }
    let more = |says: HashMap<(i64, i64), (i64, i64)>| {
        says.into_iter()
            .filter(|(_, (yes, no))| yes > no)
            .map(|(at, _)| at)
    };
    let sure: HashSet<(i64, i64)> = more(says).collect();
    // A switch has one way to another, so what it has on its other ports is
    // on its side. A port over there that has those leads here, even when they
    // are all on one port here.
    let mut way: HashMap<(i64, i64), HashSet<i64>> = HashMap::new();
    for (port, other) in &sure {
        if let Some(own) = switch.get(port) {
            way.entry((*own, *other)).or_default().insert(*port);
        }
    }
    let mut says: HashMap<(i64, i64), (i64, i64)> = HashMap::new();
    for (&(here, there), n) in &ports {
        let (Some(own), Some(other)) = (switch.get(&here), switch.get(&there)) else {
            continue;
        };
        if way.contains_key(&(*own, *other)) {
            continue;
        }
        if let Some(back) = way.get(&(*other, *own)) {
            let (yes, no) = says.entry((here, *other)).or_default();
            *(if back.contains(&there) { no } else { yes }) += n;
        }
    }
    let known: HashSet<i64> = sure.iter().map(|(port, _)| *port).collect();
    known
        .into_iter()
        .chain(more(says).map(|(port, _)| port))
        .collect()
}

/// Looks at one host. `spots` are those of the host, without the ports of
/// [`ways`]; `up`: it answers now.
pub fn look(home: i64, before: Option<Stay>, spots: &[Spot], up: bool, sites: &Sites, now: i64) -> Look {
    let fresh = |s: &Spot| now - s.read <= FRESH;
    let best = |all: &[&Spot]| {
        all.iter()
            .min_by_key(|s| (s.far(), -s.read, s.port))
            .map(|s| (*s).clone())
    };
    let is_at = |s: &Spot| before.is_some_and(|b| sites.same(b.site, s.site));
    // At its own site it can be behind a switch that nobody reads. While it is
    // away it can be behind a port there too, the one that leads to where it
    // is: that one has it since it left, not since it came back.
    let counts = |s: &Spot| {
        s.on_it || (sites.same(s.site, home) && before.is_none_or(|b| s.since >= b.seen - REMEMBERS))
    };
    let here = || spots.iter().filter(|s| s.leads_to.is_none());
    let still: Vec<&Spot> = here().filter(|s| is_at(s)).collect();
    let new: Vec<&Spot> = here().filter(|s| !is_at(s) && fresh(s) && counts(s)).collect();
    let now_there = best(&still.iter().copied().filter(|s| fresh(s)).collect::<Vec<_>>());
    let same = || now_there.clone().map_or(Look::Nothing, Look::Same);

    let twice: Vec<&Spot> = new
        .iter()
        .copied()
        .filter(|s| s.read - s.since >= TWO_READINGS)
        .collect();
    let own: Vec<&Spot> = new.iter().copied().filter(|s| sites.same(s.site, home)).collect();
    if before.is_none() && !own.is_empty() {
        // The first look: its own site goes before all others.
        let own: Vec<&Spot> = twice.into_iter().filter(|s| sites.same(s.site, home)).collect();
        return best(&own).map_or(Look::Nothing, Look::Moved);
    }
    let Some(to) = best(&twice) else {
        return match unclear(spots, sites, before.map_or(home, |b| b.site), now) {
            Some(why) if now_there.is_none() && new.is_empty() => Look::Unclear(why),
            _ => same(),
        };
    };
    if let Some(other) = new.iter().find(|s| !sites.same(s.site, to.site)) {
        return Look::Unclear(Why::Both(to.site, other.site));
    }
    for s in still {
        // The port that leads to where it is now: it has it since then.
        if s.since >= to.since - REMEMBERS && s.far() > to.far() {
            continue;
        }
        if s.read >= to.since + REMEMBERS && fresh(s) {
            return Look::Unclear(Why::Both(s.site, to.site));
        }
        // Not read since then, or too soon to have forgotten it. The next
        // reading says more, unless the switch does not answer any more.
        if now - s.read <= NEXT_READING {
            return same();
        }
    }
    if up { Look::Moved(to) } else { Look::Nothing }
}

/// Why nobody can say where a host is that no port at its place has.
fn unclear(spots: &[Spot], sites: &Sites, usual: i64, now: i64) -> Option<Why> {
    let why = |s: &Spot| match s.leads_to {
        Some(to) if !sites.same(to, usual) => Some(Why::Unread(to)),
        None if !s.on_it && !sites.same(s.site, usual) => Some(Why::Behind(s.site)),
        _ => None,
    };
    let fresh = spots.iter().filter(|s| now - s.read <= FRESH);
    fresh.filter_map(why).min()
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: i64 = 1_800_000_000;
    const HQ: i64 = 1;
    const RECOVERY: i64 = 2;
    const ANNEX: i64 = 3;
    const MIN: i64 = 60;

    fn sites() -> Sites {
        // 4 is a building of HQ.
        Sites::new(HashMap::from([
            (HQ, vec![]),
            (RECOVERY, vec![]),
            (ANNEX, vec![]),
            (4, vec![HQ]),
        ]))
    }

    /// On port 1 of the site's switch, from minute to minute.
    fn on(site: i64, since: i64, read: i64) -> Spot {
        Spot {
            host: 7,
            site,
            switch: site * 100,
            port: site * 100 + 1,
            on_it: true,
            leads_to: None,
            stations: 1,
            since: T + since * MIN,
            read: T + read * MIN,
        }
    }

    fn at(site: i64, seen: i64) -> Option<Stay> {
        Some(Stay {
            site,
            seen: T + seen * MIN,
        })
    }

    /// Its own site is HQ, and it answers.
    fn see(before: Option<Stay>, spots: &[Spot], now: i64) -> Look {
        look(HQ, before, spots, true, &sites(), T + now * MIN)
    }

    #[test]
    fn a_move_and_back() {
        assert_eq!(see(None, &[on(HQ, 0, 5)], 5), Look::Moved(on(HQ, 0, 5)));
        assert_eq!(see(at(HQ, 5), &[on(HQ, 0, 10)], 10), Look::Same(on(HQ, 0, 10)));
        // The switch at HQ still has it, then it does not.
        let both = [on(HQ, 0, 15), on(RECOVERY, 12, 17)];
        assert_eq!(see(at(HQ, 15), &both, 17), Look::Same(on(HQ, 0, 15)));
        let gone = [on(RECOVERY, 12, 17)];
        assert_eq!(see(at(HQ, 15), &gone, 20), Look::Moved(on(RECOVERY, 12, 17)));
        // One reading is not enough.
        let once = [on(RECOVERY, 12, 12)];
        assert_eq!(see(at(HQ, 10), &once, 16), Look::Nothing);
        // The way back is the same.
        let back = [on(HQ, 60, 65)];
        assert_eq!(see(at(RECOVERY, 57), &back, 66), Look::Moved(on(HQ, 60, 65)));
        assert_eq!(see(at(RECOVERY, 57), &[on(HQ, 60, 60)], 60), Look::Nothing);
    }

    #[test]
    fn a_copy_for_a_test_is_no_move() {
        // Both sites have the MAC address for as long as the test lasts.
        for now in [17, 22, 27, 32, 90] {
            let both = [on(HQ, 0, now - 2), on(RECOVERY, 12, now)];
            let said = see(at(HQ, now - 2), &both, now);
            assert!(!matches!(said, Look::Moved(_)), "{now}: {said:?}");
        }
        let both = [on(HQ, 0, 30), on(RECOVERY, 12, 32)];
        assert_eq!(see(at(HQ, 30), &both, 32), Look::Unclear(Why::Both(HQ, RECOVERY)));
    }

    #[test]
    fn a_silent_switch_at_home() {
        // HQ is down as a whole: its switch said nothing after minute 10.
        let spots = |read| [on(HQ, 0, 10), on(RECOVERY, 12, read)];
        assert_eq!(see(at(HQ, 10), &spots(17), 18), Look::Same(on(HQ, 0, 10)));
        assert_eq!(see(at(HQ, 10), &spots(17), 21), Look::Moved(on(RECOVERY, 12, 17)));
        // One that does not answer runs nowhere.
        let down = look(HQ, at(HQ, 10), &spots(17), false, &sites(), T + 21 * MIN);
        assert_eq!(down, Look::Nothing);
    }

    #[test]
    fn what_was_said_long_ago_does_not_count() {
        let old = [on(RECOVERY, 0, 20)];
        assert_eq!(see(at(HQ, 5), &old, 40), Look::Nothing);
    }

    #[test]
    fn a_port_that_leads_to_another_site() {
        let leads = |site, to| Spot {
            leads_to: Some(to),
            ..on(site, 0, 10)
        };
        // HQ has it on the line to the recovery site, whose switch nobody reads.
        let line = [leads(HQ, RECOVERY)];
        assert_eq!(see(at(HQ, 5), &line, 10), Look::Unclear(Why::Unread(RECOVERY)));
        // The recovery site has it on the line to HQ: that is where it is.
        let line = [leads(RECOVERY, HQ)];
        assert_eq!(see(at(HQ, 5), &line, 10), Look::Nothing);
        let both = [on(HQ, 0, 10), leads(RECOVERY, HQ)];
        assert_eq!(see(at(HQ, 5), &both, 10), Look::Same(on(HQ, 0, 10)));
    }

    #[test]
    fn behind_a_switch_that_nobody_reads() {
        let behind = |site, since, read| Spot {
            on_it: false,
            stations: 30,
            ..on(site, since, read)
        };
        // At another site that is not enough.
        let far = [behind(RECOVERY, 0, 10)];
        assert_eq!(see(at(HQ, 5), &far, 10), Look::Unclear(Why::Behind(RECOVERY)));
        // At its own it is, and coming back there too.
        let own = behind(HQ, 0, 10);
        assert_eq!(see(None, std::slice::from_ref(&own), 10), Look::Moved(own));
        let back = behind(HQ, 60, 65);
        let said = see(at(RECOVERY, 58), std::slice::from_ref(&back), 66);
        assert_eq!(said, Look::Moved(back));
        // Away, HQ has it on the port to there, and the switch there falls silent.
        let line = behind(HQ, 12, 90);
        assert_eq!(see(at(RECOVERY, 60), &[line], 90), Look::Unclear(Why::Behind(HQ)));
        // That port does not keep it at HQ either.
        let left = [behind(HQ, 13, 23), on(RECOVERY, 12, 22)];
        assert_eq!(see(at(HQ, 10), &left, 23), Look::Moved(on(RECOVERY, 12, 22)));
    }

    /// Stations on a port, all of them for the same time.
    fn have(site: i64, port: i64, macs: std::ops::Range<i64>, since: i64, read: i64) -> Vec<Station> {
        let one = |n: i64| Station {
            switch: site * 100,
            port: site * 100 + port,
            mac: format!("02:00:00:00:{:02x}:{:02x}", n / 256, n % 256),
            since: T + since * MIN,
            read: T + read * MIN,
        };
        macs.map(one).collect()
    }

    fn found(all: &[Vec<Station>]) -> HashSet<i64> {
        let at = HashMap::from([(100, HQ), (200, RECOVERY), (300, ANNEX)]);
        ways(&all.concat(), &at, &sites())
    }

    #[test]
    fn a_way_that_nobody_told_of() {
        // 40 machines on one port of HQ, PCs on others. Over there the link has
        // only three of the machines and two PCs: fewer than the port at HQ.
        let hq = [have(HQ, 1, 1..41, 0, 20), have(HQ, 2, 50..60, 0, 20)].concat();
        let link = [have(RECOVERY, 9, 1..4, 0, 20), have(RECOVERY, 9, 50..52, 0, 20)].concat();
        assert_eq!(found(&[hq.clone(), link.clone()]), HashSet::from([209]));
        // The same with machines of their own that HQ has on its link.
        let own = [have(RECOVERY, 3, 70..90, 0, 20), have(HQ, 9, 70..90, 0, 20)].concat();
        let both = HashSet::from([109, 209]);
        assert_eq!(found(&[hq.clone(), link.clone(), own.clone()]), both);
        // A third site hangs on HQ: its link is one too.
        let annex = [have(ANNEX, 9, 1..3, 0, 20), have(ANNEX, 9, 50..53, 0, 20)].concat();
        assert!(found(&[hq, link, own, annex]).contains(&309));
    }

    #[test]
    fn a_port_of_servers_is_no_way() {
        // Each site has two ports of its own; the link of each is port 9.
        let own = [
            have(RECOVERY, 3, 70..80, 0, 90),
            have(RECOVERY, 4, 80..90, 0, 90),
            have(HQ, 9, 70..90, 0, 90),
        ]
        .concat();
        // Machines of two ports of HQ moved there; HQ said nothing since.
        let hq = [have(HQ, 1, 1..5, 0, 10), have(HQ, 2, 5..9, 0, 10)].concat();
        let moved = have(RECOVERY, 3, 1..9, 12, 90);
        assert_eq!(found(&[own.clone(), hq, moved.clone()]), HashSet::from([109]));
        // HQ has them on its link now.
        let hq = have(HQ, 9, 1..9, 13, 90);
        assert_eq!(found(&[own.clone(), hq, moved]), HashSet::from([109]));
        // A copy among the machines that belong there.
        let copy = [have(HQ, 1, 1..2, 0, 90), have(RECOVERY, 3, 1..2, 12, 90)].concat();
        assert_eq!(found(&[own, copy]), HashSet::from([109]));
        // Too little to say.
        assert!(found(&[have(HQ, 1, 1..2, 0, 20), have(RECOVERY, 9, 1..2, 0, 20)]).is_empty());
        assert!(found(&[have(HQ, 1, 1..9, 0, 5), have(RECOVERY, 9, 1..9, 0, 5)]).is_empty());
    }

    #[test]
    fn the_first_look() {
        // In the wrong folder: it never was at HQ.
        let annex = [on(ANNEX, 0, 5)];
        assert_eq!(see(None, &annex, 5), Look::Moved(on(ANNEX, 0, 5)));
        // Its own site goes first, once it was read twice too.
        let both = [on(ANNEX, 0, 5), on(HQ, 4, 4)];
        assert_eq!(see(None, &both, 5), Look::Nothing);
        let both = [on(ANNEX, 0, 10), on(HQ, 4, 9)];
        assert_eq!(see(None, &both, 10), Look::Moved(on(HQ, 4, 9)));
    }

    #[test]
    fn a_part_of_a_site_is_that_site() {
        assert_eq!(see(at(HQ, 5), &[on(4, 6, 12)], 12), Look::Same(on(4, 6, 12)));
        assert!(sites().several());
        let one = Sites::new(HashMap::from([(HQ, vec![]), (4, vec![HQ])]));
        assert!(!one.several());
    }

    #[test]
    fn two_other_sites_have_it() {
        let two = [on(RECOVERY, 12, 17), on(ANNEX, 13, 18)];
        let said = see(at(HQ, 10), &two, 25);
        assert_eq!(said, Look::Unclear(Why::Both(ANNEX, RECOVERY)));
    }
}
