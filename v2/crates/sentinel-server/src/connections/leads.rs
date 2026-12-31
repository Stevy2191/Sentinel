//! What the ports of switches lead to, by what devices and people say.
//! Developer notes: `v2/docs/dev/connections.md`.

use std::collections::{BTreeSet, HashMap};

use sentinel_store::StoreError;
use sentinel_store::connected::{self as store, OnPort};
use sqlx::PgConnection;

use super::place::Port;

/// What each of these ports leads to.
pub async fn ports(
    conn: &mut PgConnection,
    ids: &[i64],
    at: i64,
    sees: &(dyn Fn(i64) -> bool + Sync),
) -> Result<HashMap<i64, Port>, StoreError> {
    let stations = store::stations_on(conn, ids, at).await?;
    Ok(leads(stations, store::said_of(conn, ids).await?, sees))
}

/// The same, from what was read of them.
pub fn leads(
    stations: Vec<(i64, i64)>,
    said: Vec<OnPort>,
    sees: &(dyn Fn(i64) -> bool + Sync),
) -> HashMap<i64, Port> {
    let mut out: HashMap<i64, Port> = HashMap::new();
    for (id, n) in stations {
        out.entry(id).or_default().stations = n;
    }
    let mut others: HashMap<i64, BTreeSet<String>> = HashMap::new();
    for s in said {
        let p = out.entry(s.port_id).or_default();
        match s.kind.as_str() {
            "switch" | "router" => p.switch = true,
            "access_point" => p.access_point = true,
            _ => p.end = true,
        }
        if s.kind != "phone" {
            others
                .entry(s.port_id)
                .or_default()
                .insert(s.host_id.map_or_else(|| s.name.clone(), |h| h.to_string()));
        }
        p.host_id = p.host_id.or(s.host_id);
        let host = s.host.filter(|_| s.folder_id.is_some_and(sees));
        let name = host.or(Some(s.name).filter(|n| !n.is_empty()));
        p.name = p.name.take().or(name);
    }
    for (id, names) in others {
        // Two that both speak: something that does not is in between.
        if names.len() > 1
            && let Some(p) = out.get_mut(&id)
        {
            *p = Port {
                switch: true,
                stations: p.stations,
                ..Port::default()
            };
        }
    }
    out
}
