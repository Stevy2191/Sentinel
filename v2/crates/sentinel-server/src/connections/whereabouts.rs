//! Looks at which site every host runs, and keeps it. What counts is decided
//! in [`super::runs_at`]. Developer notes: `v2/docs/dev/where-a-host-runs.md`.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use sentinel_store::folders::{self, Folder};
use sentinel_store::whereabouts::{self as store, Arrival, Unclear};
use sentinel_store::{Store, StoreError, connected};
use sqlx::PgConnection;

use super::leads;
use super::runs_at::{self, Look, Sites, Spot, Station, Why};

/// The sites, and which one each folder belongs to.
#[derive(Debug, Default)]
pub struct Map {
    /// Which are apart.
    pub sites: Sites,
    nearest: HashMap<i64, i64>,
    names: HashMap<i64, String>,
}

impl Map {
    /// From all folders.
    pub fn new(all: &[Folder]) -> Self {
        let by_id: HashMap<i64, &Folder> = all.iter().map(|f| (f.id, f)).collect();
        // The sites from a folder up, the nearest first.
        let up = |id: i64| -> Vec<i64> {
            let parent = |f: &&Folder| f.parent_id.and_then(|p| by_id.get(&p).copied());
            std::iter::successors(by_id.get(&id).copied(), parent)
                .filter(|f| f.is_site)
                .map(|f| f.id)
                .collect()
        };
        let sites = all.iter().filter(|f| f.is_site);
        Self {
            sites: Sites::new(sites.map(|f| (f.id, up(f.id).split_off(1))).collect()),
            nearest: all
                .iter()
                .filter_map(|f| Some((f.id, *up(f.id).first()?)))
                .collect(),
            names: all.iter().map(|f| (f.id, f.name.clone())).collect(),
        }
    }

    /// Read from the database.
    pub async fn read(conn: &mut PgConnection) -> Result<Self, StoreError> {
        Ok(Self::new(&folders::list(conn).await?))
    }

    /// The site of a folder: itself or the nearest one above it.
    pub fn site_of(&self, folder: i64) -> Option<i64> {
        self.nearest.get(&folder).copied()
    }

    /// What a folder is called.
    pub fn name(&self, folder: i64) -> &str {
        self.names.get(&folder).map_or("", String::as_str)
    }
}

/// Every port that has one of these hosts.
async fn spots(
    conn: &mut PgConnection,
    map: &Map,
    movable: &HashSet<i64>,
    at: i64,
) -> Result<Vec<Spot>, StoreError> {
    let seen = store::sightings(conn).await?;
    let seen: Vec<_> = seen
        .into_iter()
        .filter(|s| movable.contains(&s.host_id))
        .collect();
    let new: Vec<(i64, i64, i64)> = seen
        .iter()
        .map(|s| (s.host_id, s.port_id, s.since.unwrap_or(s.read)))
        .collect();
    store::keep_sightings(conn, &new).await?;
    let ports: BTreeSet<i64> = seen.iter().map(|s| s.port_id).collect();
    let ports: Vec<i64> = ports.into_iter().collect();
    let said = connected::said_of(conn, &ports).await?;
    // The switches on each port, but not a server that says it is one, as those
    // do that have virtual machines.
    let mut switches: HashMap<i64, Vec<Option<i64>>> = HashMap::new();
    for s in said
        .iter()
        .filter(|s| matches!(s.kind.as_str(), "switch" | "router"))
        .filter(|s| s.host_id.is_none_or(|h| !movable.contains(&h)))
    {
        let site = s.folder_id.and_then(|f| map.site_of(f));
        switches.entry(s.port_id).or_default().push(site);
    }
    let circuits: HashMap<i64, i64> = store::circuits_lead(conn, &ports).await?.into_iter().collect();
    let stations = connected::stations_on(conn, &ports, at).await?;
    let ports = leads::leads(stations, said, &|_| false);
    Ok(seen
        .iter()
        .filter_map(|s| {
            let site = map.site_of(s.folder_id)?;
            let on = switches.get(&s.port_id);
            let far = |to: &i64| !map.sites.same(*to, site);
            let neighbor = on.into_iter().flatten().flatten().copied().find(|to| far(to));
            let port = ports.get(&s.port_id);
            Some(Spot {
                host: s.host_id,
                site,
                switch: s.switch_id,
                port: s.port_id,
                on_it: on.is_none() || port.is_some_and(|p| p.host_id == Some(s.host_id)),
                leads_to: circuits.get(&s.port_id).copied().filter(far).or(neighbor),
                stations: port.map_or(0, |p| p.stations),
                since: s.since.unwrap_or(s.read),
                read: s.read,
            })
        })
        .collect())
}

/// The ports that lead to another site though nobody said so. Only looked for
/// when a host seems to be, or to have been, at a site that is not its own.
/// `None`: that failed.
async fn ways(
    conn: &mut PgConnection,
    map: &Map,
    homes: &HashMap<i64, i64>,
    spots: &[Spot],
    at: i64,
) -> Result<Option<HashSet<i64>>, StoreError> {
    let own = |host: i64, site: i64| homes.get(&host).is_none_or(|h| map.sites.same(*h, site));
    if spots.iter().all(|s| own(s.host, s.site))
        && store::stays(conn, None)
            .await?
            .iter()
            .all(|s| own(s.host_id, s.site_id))
    {
        return Ok(Some(HashSet::new()));
    }
    let site: HashMap<i64, i64> = spots.iter().map(|s| (s.switch, s.site)).collect();
    let switches: Vec<i64> = site.keys().copied().collect();
    let stations: Vec<Station> = store::stations(conn, &switches, at)
        .await?
        .into_iter()
        .map(|s| Station {
            switch: s.switch_id,
            port: s.port_id,
            mac: s.mac,
            since: s.since,
            read: s.read,
        })
        .collect();
    let sites = map.sites.clone();
    // Up to a second for a large network.
    let found = tokio::task::spawn_blocking(move || runs_at::ways(&stations, &site, &sites)).await;
    Ok(found
        .inspect_err(|e| tracing::error!(error = %e, "looking for ports that lead to another site failed"))
        .ok())
}

fn why(host_id: i64, why: Why) -> Unclear {
    let (why, site_id, other_id) = match why {
        Why::Unread(site) => ("unread", site, None),
        Why::Behind(site) => ("behind", site, None),
        Why::Both(a, b) => ("both", a, Some(b)),
    };
    Unclear {
        host_id,
        why: why.to_owned(),
        site_id,
        other_id,
    }
}

/// Looks at every host once.
pub async fn round(s: &Store, at: i64) -> Result<(), StoreError> {
    let mut tx = s.pool().begin().await?;
    store::purge(&mut tx, at).await?;
    let map = Map::read(&mut tx).await?;
    if !map.sites.several() {
        // Nothing can move: no work, and nothing to show.
        store::set_away(&mut tx, &[]).await?;
        store::keep_unclear(&mut tx, &[]).await?;
        tx.commit().await?;
        return Ok(());
    }
    let hosts = store::movable(&mut tx).await?;
    let movable: HashSet<i64> = hosts.iter().map(|h| h.id).collect();
    let homes: HashMap<i64, i64> = hosts
        .iter()
        .filter_map(|h| Some((h.id, map.site_of(h.folder_id)?)))
        .collect();
    let mut spots = spots(&mut tx, &map, &movable, at).await?;
    let Some(ways) = ways(&mut tx, &map, &homes, &spots, at).await? else {
        // Without them a link would look like a place.
        return Ok(());
    };
    spots.retain(|s| !ways.contains(&s.port));
    let mut leads: Vec<i64> = spots
        .iter()
        .filter(|s| s.leads_to.is_some())
        .map(|s| s.port)
        .collect();
    leads.extend(&ways);
    store::take_back(&mut tx, &leads, at).await?;
    let mut of: HashMap<i64, Vec<Spot>> = HashMap::new();
    for s in spots {
        of.entry(s.host).or_default().push(s);
    }
    let mut now: BTreeMap<i64, store::Stay> = store::stays(&mut tx, None)
        .await?
        .into_iter()
        .map(|s| (s.host_id, s))
        .collect();
    let mut been: HashMap<i64, Vec<i64>> = HashMap::new();
    for (h, site) in store::been_at(&mut tx).await? {
        been.entry(h).or_default().push(site);
    }
    let (mut still, mut unclear) = (Vec::new(), Vec::new());
    for h in &hosts {
        let Some(&home) = homes.get(&h.id) else {
            continue;
        };
        let before = now.get(&h.id).map(|s| runs_at::Stay {
            site: s.site_id,
            seen: s.seen,
        });
        let spots = of.remove(&h.id).unwrap_or_default();
        let arrival = |s: &Spot| Arrival {
            host_id: h.id,
            site_id: s.site,
            switch_id: s.switch,
            port_id: s.port,
            since: s.since,
            seen: s.read,
        };
        match runs_at::look(home, before, &spots, h.up, &map.sites, at) {
            Look::Same(s) => still.push(arrival(&s)),
            Look::Moved(s) => {
                let a = arrival(&s);
                let was = been.entry(h.id).or_default();
                was.extend(before.map(|b| b.site));
                // Not seen at its own site until now: the switches there were
                // added later, or it was put where it belongs.
                let first = map.sites.same(s.site, home) && !was.iter().any(|b| map.sites.same(*b, home));
                if first {
                    was.clear();
                }
                store::arrive(&mut tx, &a, first).await?;
                if before.is_some() {
                    tracing::info!(
                        host_id = h.id,
                        site = map.name(s.site),
                        "a host runs at another site now"
                    );
                }
                now.insert(
                    h.id,
                    store::Stay {
                        id: 0,
                        host_id: h.id,
                        site_id: s.site,
                        switch_id: Some(s.switch),
                        port_id: Some(s.port),
                        since: s.since,
                        seen: s.read,
                        until: None,
                        away: false,
                    },
                );
            }
            Look::Unclear(w) => unclear.push(why(h.id, w)),
            Look::Nothing => {}
        }
    }
    store::still_there(&mut tx, &still).await?;
    store::keep_unclear(&mut tx, &unclear).await?;
    // By the folder it is in now: who moves a host to where it runs is done.
    let away: Vec<i64> = now
        .values()
        .filter(|s| {
            homes.get(&s.host_id).is_some_and(|home| {
                let at_home = |site: i64| map.sites.same(site, *home);
                let was = been.get(&s.host_id);
                !at_home(s.site_id) && was.is_some_and(|w| w.iter().any(|b| at_home(*b)))
            })
        })
        .map(|s| s.host_id)
        .collect();
    store::set_away(&mut tx, &away).await?;
    tx.commit().await?;
    Ok(())
}
