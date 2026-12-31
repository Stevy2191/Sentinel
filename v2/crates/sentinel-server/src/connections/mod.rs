//! What is connected to what (phase 4, B), worked out from what devices were
//! read to say. Developer notes: `v2/docs/dev/connections.md`.

use std::collections::HashSet;
use std::time::Duration;

use sentinel_store::tags::TagChoice;
use sentinel_store::{Store, StoreError, links_between as store};
use sqlx::PgConnection;

pub mod address_use;
pub mod around;
pub mod asked;
pub mod been;
pub mod jacks;
pub mod leads;
pub mod links;
pub mod maker;
pub mod parents;
pub mod place;
pub mod runs_at;
pub mod station_names;
pub mod whereabouts;

/// How often it is worked out. It only reads the database, and a device is
/// read every five minutes.
const EVERY: Duration = Duration::from_secs(60);

/// Works everything out again, and again.
pub fn spawn(store: Store) {
    let names = store.clone();
    tokio::spawn(async move {
        let mut every = tokio::time::interval(EVERY);
        every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            every.tick().await;
            if let Err(e) = station_names::round(&names, crate::triggers::now()).await {
                tracing::warn!(error = %e, "looking up the names of stations failed");
            }
        }
    });
    tokio::spawn(async move {
        let mut every = tokio::time::interval(EVERY);
        every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut judge = crate::ingest::Judge::default();
        loop {
            every.tick().await;
            let at = crate::triggers::now();
            if let Err(e) = work_out(&store, at).await {
                tracing::warn!(error = %e, "working out the links between devices failed");
                continue;
            }
            if let Err(e) = whereabouts::round(&store, at).await {
                tracing::warn!(error = %e, "working out at which site hosts run failed");
            } else if let Err(e) = crate::moved::round(&store, &mut judge, at).await {
                tracing::warn!(error = %e, "telling of hosts at another site failed");
            }
            if let Err(e) = parents::round(&store, at).await {
                tracing::warn!(error = %e, "working out what hosts are reached through failed");
            }
        }
    });
}

/// Brings the links up to date with what devices say.
pub async fn work_out(s: &Store, at: i64) -> Result<(), StoreError> {
    let mut tx = s.pool().begin().await?;
    store::lock(&mut tx).await?;
    let kept = store::list(&mut tx).await?;
    let access_points = access_points(&mut tx).await?;
    let known = links::Known {
        said: store::said(&mut tx, at).await?,
        spotted: store::spotted(&mut tx, at).await?,
        unreadable: store::unreadable(&mut tx, at).await?.into_iter().collect(),
        bundles: store::bundles(&mut tx).await?.into_iter().collect(),
        access_points,
    };
    let change = links::work_out(&kept, &known, at);
    store::remove(&mut tx, &change.gone).await?;
    for l in &change.save {
        store::save(&mut tx, l).await?;
    }
    tx.commit().await?;
    Ok(())
}

/// The hosts whose Role says that they are access points.
async fn access_points(conn: &mut PgConnection) -> Result<HashSet<i64>, StoreError> {
    let roles = crate::tags::by_built_in(conn, "role")
        .await
        .map_err(crate::tags::as_store)?;
    let is = |c: &TagChoice| c.built_in.as_deref() == Some("wireless_ap");
    Ok(roles.into_iter().filter(|(_, c)| is(c)).map(|(h, _)| h).collect())
}
