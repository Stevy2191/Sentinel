//! Tells people of servers that run at another site than their own: one
//! problem for each pair of sites, carried by a check on the first server that
//! moved. Developer notes: `v2/docs/dev/where-a-host-runs.md`; user-facing:
//! `v2/help/running-at-another-site.md`.

use std::collections::BTreeMap;

use sentinel_store::moved::{self as store, Away, Group};
use sentinel_store::{Store, StoreError, services};
use serde_json::json;
use sqlx::PgConnection;

use crate::connections::whereabouts::Map;
use crate::ingest::{Judge, MovedResult};
use crate::services::remove_in;
use crate::tags;

/// The kind of the check, as stored.
pub const KIND: &str = "moved";
/// The setting that says of whom people are told.
pub const TELL: &str = "site.tell_moved";
/// Its values: hosts whose category is Servers, all, or none.
pub const WHOM: [&str; 3] = ["servers", "all", "none"];

/// How the name of the check begins. The site follows.
const NAME: &str = "Running at ";

/// What the check of a site is called.
pub fn name(site: &str) -> String {
    let site: String = site.chars().take(100).collect();
    format!("{NAME}{site}")
}

/// What it says while hosts are away.
pub fn output(members: &[&Away], home: &str, site: &str) -> String {
    match members {
        [] => format!("No server of {home} runs at {site}."),
        [one] => format!("{} is running at {site}. It belongs to {home}.", one.name),
        all => format!("{} servers of {home} are running at {site}.", all.len()),
    }
}

/// The first words of such a problem, which say more than the names of its
/// host and check: "3 servers of HQ are running at Annex".
pub fn headline<'a>(service: &str, output: &'a str) -> Option<&'a str> {
    let site = service.strip_prefix(NAME)?;
    let says = format!(" running at {site}");
    let end = output.find(&says)? + says.len();
    output.get(..end)
}

type Pair = (i64, i64);

/// One round: gives every pair of sites its check, judges it, and takes away
/// those that are of no more use.
pub async fn round(s: &Store, judge: &mut Judge, at: i64) -> Result<(), StoreError> {
    let mut tx = s.pool().begin().await?;
    for (id, host, name) in store::left_over(&mut tx).await? {
        remove_in(&mut tx, id, host, &name, "One of the two sites was deleted").await?;
    }
    let groups = store::groups(&mut tx).await?;
    let away = store::away(&mut tx, at).await?;
    if groups.is_empty() && away.is_empty() {
        tx.commit().await?;
        return Ok(());
    }
    let map = Map::read(&mut tx).await?;
    let categories = tags::by_built_in(&mut tx, "category")
        .await
        .map_err(tags::as_store)?;
    let mut pairs: BTreeMap<Pair, (Option<Group>, Vec<Away>)> = BTreeMap::new();
    for a in away {
        let server = categories
            .get(&a.host_id)
            .is_some_and(|c| c.built_in.as_deref() == Some("servers"));
        let told = match judge.word(&mut tx, a.host_id, TELL).await?.as_deref() {
            Some("all") => true,
            Some("none") => false,
            _ => server,
        };
        if let Some(home) = map.site_of(a.folder_id).filter(|_| told) {
            pairs.entry((home, a.site_id)).or_default().1.push(a);
        }
    }
    for g in groups {
        let pair = (g.home_id, g.site_id);
        pairs.entry(pair).or_default().0 = Some(g);
    }
    tx.commit().await?;
    for (pair, (group, members)) in pairs {
        if let Err(e) = one(s, judge, &map, pair, group, &members, at).await {
            tracing::warn!(home = pair.0, site = pair.1, error = %e, "telling of servers at another site failed");
        }
    }
    Ok(())
}

async fn one(
    s: &Store,
    judge: &mut Judge,
    map: &Map,
    (home, site): Pair,
    group: Option<Group>,
    members: &[Away],
    at: i64,
) -> Result<(), StoreError> {
    let mut tx = s.pool().begin().await?;
    let called = name(map.name(site));
    let check = group.as_ref().and_then(|g| g.check.clone());
    // Nobody would hear of it on a host that is turned off.
    let useless = group.as_ref().is_some_and(|g| !g.usable) && !members.is_empty();
    let check = match check {
        Some((id, host, was)) if useless => {
            remove_in(&mut tx, id, host, &was, "The check moved to another server").await?;
            None
        }
        Some((id, host, was)) => {
            if was != called {
                services::update(&mut tx, id, &called, &json!({ "home": home, "site": site })).await?;
                services::rename_history(&mut tx, host, &was, &called).await?;
            }
            Some((id, host))
        }
        None => None,
    };
    let (id, host) = match (check, members.first()) {
        (Some(check), _) => check,
        (None, Some(first)) => {
            let params = json!({ "home": home, "site": site });
            let id = services::insert(&mut tx, first.host_id, &called, KIND, &params).await?;
            store::set_check(&mut tx, home, site, id).await?;
            (id, first.host_id)
        }
        (None, None) => {
            store::forget(&mut tx, home, site).await?;
            tx.commit().await?;
            return Ok(());
        }
    };
    if members.is_empty() && !is_open(&mut tx, host, &called).await? {
        // Its problem ended in a round before this one.
        remove_in(&mut tx, id, host, &called, "All servers are back").await?;
        store::forget(&mut tx, home, site).await?;
        tx.commit().await?;
        return Ok(());
    }
    tx.commit().await?;
    let who: Vec<&Away> = members.iter().collect();
    let result = MovedResult {
        host_id: host,
        service: &called,
        home,
        site,
        site_name: map.name(site),
        output: output(&who, map.name(home), map.name(site)),
        members,
        at,
    };
    judge.moved(s, &result).await
}

async fn is_open(conn: &mut PgConnection, host_id: i64, service: &str) -> Result<bool, StoreError> {
    let key = sentinel_store::problems::ProblemKey {
        host_id,
        service,
        trigger: "",
    };
    Ok(sentinel_store::problems::open_for(conn, &key).await?.is_some())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn away(name: &str) -> Away {
        Away {
            host_id: 1,
            name: name.to_owned(),
            folder_id: 1,
            site_id: 2,
            switch_id: None,
            port_id: None,
            since: 0,
        }
    }

    #[test]
    fn the_first_words_say_it() {
        let (app, db) = (away("app-01"), away("db-01"));
        let check = name("Annex (west)");
        let one = output(&[&app], "HQ", "Annex (west)");
        assert_eq!(headline(&check, &one), Some("app-01 is running at Annex (west)"));
        let two = output(&[&app, &db], "HQ", "Annex (west)");
        assert_eq!(
            headline(&check, &two),
            Some("2 servers of HQ are running at Annex (west)")
        );
        assert_eq!(headline(&check, &output(&[], "HQ", "Annex (west)")), None);
        assert_eq!(headline("Backup", &two), None);
    }
}
