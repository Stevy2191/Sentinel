//! What a device consists of, and every change of it with its date
//! (migration 0067). Developer notes: `v2/docs/dev/devices.md`.

use std::collections::BTreeMap;

use serde_json::{Value, json};
use sqlx::PgConnection;

use crate::StoreError;

/// The item that is the device itself.
pub const ITSELF: &str = "device";

/// Facts by name: `{"serial": "..."}`.
pub type Facts = BTreeMap<String, String>;

/// A part of a device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    /// Its name on the device; [`ITSELF`] for the device.
    pub item: String,
    /// What is known of it.
    pub facts: Facts,
    /// When it was seen first (Unix seconds).
    pub first_seen: i64,
    /// Since when it is not there any more (Unix seconds).
    pub gone_at: Option<i64>,
}

/// A change of one fact.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InventoryChange {
    /// The part.
    pub item: String,
    /// Which fact; `""` when the part itself came or went.
    pub field: String,
    /// Before; `None` when there was nothing.
    pub before: Option<String>,
    /// After; `None` when it is gone.
    pub after: Option<String>,
    /// When it was noticed (Unix seconds).
    pub at: i64,
}

fn facts_of(v: &Value) -> Facts {
    v.as_object()
        .into_iter()
        .flatten()
        .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())))
        .collect()
}

/// The parts of a device, by name, those that are gone too.
pub async fn list(conn: &mut PgConnection, host: i64) -> Result<Vec<Item>, StoreError> {
    Ok(sqlx::query!(
        r#"SELECT item, facts, extract(epoch FROM first_seen)::BIGINT AS "first_seen!",
                  extract(epoch FROM gone_at)::BIGINT AS gone_at
           FROM host_inventory WHERE host_id = $1 ORDER BY item"#,
        host
    )
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .map(|r| Item {
        item: r.item,
        facts: facts_of(&r.facts),
        first_seen: r.first_seen,
        gone_at: r.gone_at,
    })
    .collect())
}

/// The latest changes, newest first.
pub async fn changes(
    conn: &mut PgConnection,
    host: i64,
    limit: i64,
) -> Result<Vec<InventoryChange>, StoreError> {
    Ok(sqlx::query_as!(
        InventoryChange,
        r#"SELECT item, field, before, after, extract(epoch FROM at)::BIGINT AS "at!"
           FROM host_inventory_changes WHERE host_id = $1 ORDER BY at DESC, id DESC LIMIT $2"#,
        host,
        limit
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// What is different between what is kept and what a device says now. The
/// first look at a device is no change, nor is a fact that was not known
/// before. `complete`: parts that are not in `now` are gone; without it
/// they were not asked about.
pub fn compare(was: &[Item], now: &BTreeMap<String, Facts>, complete: bool, at: i64) -> Vec<InventoryChange> {
    let mut out = Vec::new();
    let mut note = |item: &str, field: &str, before: Option<&String>, after: Option<&String>| {
        if before != after {
            out.push(InventoryChange {
                item: item.to_owned(),
                field: field.to_owned(),
                before: before.cloned(),
                after: after.cloned(),
                at,
            });
        }
    };
    if was.is_empty() {
        return out;
    }
    let what = |item: &str, f: &Facts| {
        f.get("name")
            .or_else(|| f.get("model"))
            .cloned()
            .unwrap_or_else(|| item.to_owned())
    };
    // The first time its parts are looked at.
    let first_parts = was.iter().all(|w| w.item == ITSELF);
    for (item, facts) in now {
        match was.iter().find(|w| w.item == *item) {
            Some(w) => {
                if w.gone_at.is_some() {
                    note(item, "", None, Some(&what(item, facts)));
                }
                for (field, after) in facts {
                    if let Some(before) = w.facts.get(field) {
                        note(item, field, Some(before), Some(after));
                    }
                }
            }
            None if first_parts || item == ITSELF => {}
            None => note(item, "", None, Some(&what(item, facts))),
        }
    }
    for w in was {
        if complete && w.gone_at.is_none() && w.item != ITSELF && !now.contains_key(&w.item) {
            note(&w.item, "", Some(&what(&w.item, &w.facts)), None);
        }
    }
    out
}

/// Keeps what a device says now, and what changed ([`compare`]). Facts the
/// device does not give this time stay as they are.
pub async fn sync(
    conn: &mut PgConnection,
    host: i64,
    now: &BTreeMap<String, Facts>,
    complete: bool,
    at: i64,
) -> Result<Vec<InventoryChange>, StoreError> {
    let was = list(&mut *conn, host).await?;
    let changes = compare(&was, now, complete, at);
    for (item, facts) in now {
        sqlx::query!(
            "INSERT INTO host_inventory AS i (host_id, item, facts, first_seen, last_seen)
             VALUES ($1, $2, $3, to_timestamp($4::BIGINT), to_timestamp($4::BIGINT))
             ON CONFLICT (host_id, item) DO UPDATE
             SET facts = i.facts || EXCLUDED.facts, last_seen = EXCLUDED.last_seen, gone_at = NULL",
            host,
            item,
            json!(facts),
            at
        )
        .execute(&mut *conn)
        .await?;
    }
    for c in &changes {
        if c.field.is_empty() && c.after.is_none() {
            sqlx::query!(
                "UPDATE host_inventory SET gone_at = to_timestamp($3::BIGINT) WHERE host_id = $1 AND item = $2",
                host,
                c.item,
                at
            )
            .execute(&mut *conn)
            .await?;
        }
        sqlx::query!(
            "INSERT INTO host_inventory_changes (host_id, item, field, before, after, at)
             VALUES ($1, $2, $3, $4, $5, to_timestamp($6::BIGINT))",
            host,
            c.item,
            c.field,
            c.before,
            c.after,
            at
        )
        .execute(&mut *conn)
        .await?;
    }
    Ok(changes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts(all: &[(&str, &str)]) -> Facts {
        all.iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    fn item(name: &str, all: &[(&str, &str)], gone: bool) -> Item {
        Item {
            item: name.to_owned(),
            facts: facts(all),
            first_seen: 0,
            gone_at: gone.then_some(1),
        }
    }

    fn told(changes: &[InventoryChange]) -> Vec<String> {
        let side = |s: &Option<String>| s.clone().unwrap_or_else(|| "-".to_owned());
        changes
            .iter()
            .map(|c| format!("{} {}: {} > {}", c.item, c.field, side(&c.before), side(&c.after)))
            .collect()
    }

    #[test]
    fn only_real_changes_are_told() {
        let was = [
            item(ITSELF, &[("version", "17.6.4"), ("serial", "A1")], false),
            item("PSU 1", &[("model", "PWR-1"), ("serial", "P1")], false),
            item("PSU 2", &[("model", "PWR-1")], true),
        ];
        let now = BTreeMap::from([
            // The serial is not given this time, the model is new to us.
            (ITSELF.to_owned(), facts(&[("version", "17.9.3"), ("model", "X")])),
            ("PSU 2".to_owned(), facts(&[("model", "PWR-1")])),
            ("Fan 1".to_owned(), facts(&[("name", "Fan tray")])),
        ]);
        assert!(compare(&[], &now, true, 5).is_empty(), "the first look");
        assert_eq!(
            told(&compare(&was, &now, true, 5)),
            [
                "Fan 1 : - > Fan tray",
                "PSU 2 : - > PWR-1",
                "device version: 17.6.4 > 17.9.3",
                "PSU 1 : PWR-1 > -",
            ]
        );
        assert_eq!(
            compare(&was, &now, false, 5).len(),
            3,
            "not asked about all parts"
        );
        let parts = BTreeMap::from([("Fan 1".to_owned(), facts(&[]))]);
        assert!(compare(&was[..1], &parts, true, 5).is_empty(), "the first parts");
    }
}
