//! What a device offers to be watched, and what people decided about it
//! (migration 0074). Developer notes: `v2/docs/dev/devices.md`.

use std::collections::BTreeSet;

use sqlx::PgConnection;

use crate::StoreError;

/// The kind of check that watches what is read over SNMP.
pub const SNMP: &str = "snmp";
/// The same for what an agent reports.
pub const AGENT: &str = "agent";
/// The same for what a media server says.
pub const MEDIA: &str = "media";
/// The same for what a hypervisor says of a cluster, a node or a machine.
pub const VIRT: &str = "virt";

/// The metric and the instance of something that can be watched.
pub type Key = (String, String);

/// Something that a device offers now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offered {
    /// Metric.
    pub metric: String,
    /// Which one; `""` when there is one.
    pub instance: String,
    /// What a check of it would be called.
    pub name: String,
    /// `watch`, `graph` or `offer`.
    pub recommend: &'static str,
}

/// An offer, with what became of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    /// The kind of the check that would watch it.
    pub kind: String,
    /// Metric.
    pub metric: String,
    /// Which one.
    pub instance: String,
    /// What a check of it is called, or would be.
    pub name: String,
    /// `watch`, `graph` or `offer`.
    pub recommend: String,
    /// Worth watching, and nobody has decided about it yet.
    pub is_new: bool,
    /// When it was there first (Unix seconds).
    pub first_seen: i64,
    /// Since when it is gone (Unix seconds).
    pub gone_at: Option<i64>,
    /// Since when it is ignored (Unix seconds), by whom and why.
    pub ignored_at: Option<i64>,
    /// Who ignored it.
    pub ignored_by: Option<String>,
    /// Why.
    pub ignored_reason: String,
    /// The check of it.
    pub service_id: Option<i64>,
}

/// What a host's device offers, by name.
pub async fn list(conn: &mut PgConnection, host: i64) -> Result<Vec<Offer>, StoreError> {
    Ok(sqlx::query_as!(
        Offer,
        r#"SELECT o.kind, o.metric, o.instance, o.name, o.recommend, o.is_new,
                  extract(epoch FROM o.first_seen)::BIGINT AS "first_seen!",
                  extract(epoch FROM o.gone_at)::BIGINT AS gone_at,
                  extract(epoch FROM o.ignored_at)::BIGINT AS ignored_at,
                  o.ignored_by, o.ignored_reason, s.id AS "service_id?"
           FROM device_offers o
           LEFT JOIN LATERAL (
               SELECT min(id) AS id FROM services
               WHERE host_id = o.host_id AND kind = o.kind AND params ->> 'part' = 'health'
                 AND params ->> 'metric' = o.metric AND params ->> 'instance' = o.instance) s ON true
           WHERE o.host_id = $1 ORDER BY lower(o.name), o.kind, o.metric, o.instance"#,
        host
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// What was there when it was last written down.
pub async fn there(conn: &mut PgConnection, host: i64, kind: &str) -> Result<BTreeSet<Key>, StoreError> {
    let rows = sqlx::query!(
        "SELECT metric, instance FROM device_offers WHERE host_id = $1 AND kind = $2 AND gone_at IS NULL",
        host,
        kind
    )
    .fetch_all(&mut *conn)
    .await?;
    Ok(rows.into_iter().map(|r| (r.metric, r.instance)).collect())
}

/// Whether anything was ever offered: what comes first is not new.
pub async fn any(conn: &mut PgConnection, host: i64, kind: &str) -> Result<bool, StoreError> {
    Ok(sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM device_offers WHERE host_id = $1 AND kind = $2) AS "any!""#,
        host,
        kind
    )
    .fetch_one(&mut *conn)
    .await?)
}

/// Writes down what a device or an agent offers. Everything else of it is
/// gone.
///
/// What comes later than the rest is new, if it is worth watching. So is
/// everything of a host that has been here for an hour: nobody was asked.
/// Just after a host was added, someone has chosen a moment ago.
pub async fn sync(
    conn: &mut PgConnection,
    host: i64,
    kind: &str,
    now: &[Offered],
    at: i64,
) -> Result<(), StoreError> {
    let text = |f: fn(&Offered) -> &str| now.iter().map(|o| f(o).to_owned()).collect::<Vec<_>>();
    let (metrics, instances) = (text(|o| &o.metric), text(|o| &o.instance));
    sqlx::query!(
        "INSERT INTO device_offers AS d (host_id, kind, metric, instance, name, recommend, is_new, first_seen)
         SELECT h.id, $7, o.metric, o.instance, o.name, o.recommend,
                o.recommend = 'watch'
                AND (h.created_at < to_timestamp($6::BIGINT) - INTERVAL '1 hour'
                     OR EXISTS (SELECT 1 FROM device_offers e WHERE e.host_id = h.id AND e.kind = $7))
                AND NOT EXISTS (SELECT 1 FROM services s WHERE s.host_id = h.id AND s.kind = $7
                                  AND s.params ->> 'part' = 'health' AND s.params ->> 'metric' = o.metric
                                  AND s.params ->> 'instance' = o.instance),
                to_timestamp($6::BIGINT)
         FROM hosts h, unnest($2::TEXT[], $3::TEXT[], $4::TEXT[], $5::TEXT[])
              AS o (metric, instance, name, recommend)
         WHERE h.id = $1
         ON CONFLICT (host_id, kind, metric, instance) DO UPDATE
         SET name = EXCLUDED.name, recommend = EXCLUDED.recommend, gone_at = NULL",
        host,
        &metrics,
        &instances,
        &text(|o| &o.name),
        &text(|o| o.recommend),
        at,
        kind
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!(
        "UPDATE device_offers d SET gone_at = to_timestamp($4::BIGINT)
         WHERE d.host_id = $1 AND d.kind = $5 AND d.gone_at IS NULL
           AND NOT EXISTS (SELECT 1 FROM unnest($2::TEXT[], $3::TEXT[]) AS o (metric, instance)
                           WHERE o.metric = d.metric AND o.instance = d.instance)",
        host,
        &metrics,
        &instances,
        at,
        kind
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Someone decided about it, by watching it for example.
pub async fn decided(
    conn: &mut PgConnection,
    host: i64,
    kind: &str,
    metric: &str,
    instance: &str,
) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE device_offers SET is_new = false, ignored_at = NULL, ignored_by = NULL, ignored_reason = ''
         WHERE host_id = $1 AND kind = $4 AND metric = $2 AND instance = $3",
        host,
        metric,
        instance,
        kind
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Whoever offered this is gone for good.
pub async fn forget(conn: &mut PgConnection, host: i64, kind: &str) -> Result<(), StoreError> {
    sqlx::query!(
        "DELETE FROM device_offers WHERE host_id = $1 AND kind = $2",
        host,
        kind
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// These are watched in another way: nobody has to decide about them.
pub async fn not_new(
    conn: &mut PgConnection,
    host: i64,
    kind: &str,
    keys: &BTreeSet<Key>,
) -> Result<(), StoreError> {
    let (metrics, instances): (Vec<String>, Vec<String>) = keys.iter().cloned().unzip();
    sqlx::query!(
        "UPDATE device_offers d SET is_new = false FROM unnest($2::TEXT[], $3::TEXT[]) AS o (metric, instance)
         WHERE d.host_id = $1 AND d.kind = $4 AND d.is_new AND d.metric = o.metric AND d.instance = o.instance",
        host,
        &metrics,
        &instances,
        kind
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Nobody wants to hear of these. Returns the names of those there are.
pub async fn ignore(
    conn: &mut PgConnection,
    host: i64,
    kind: &str,
    keys: &[Key],
    by: &str,
    reason: &str,
) -> Result<Vec<String>, StoreError> {
    let (metrics, instances): (Vec<String>, Vec<String>) = keys.iter().cloned().unzip();
    Ok(sqlx::query_scalar!(
        "UPDATE device_offers d SET is_new = false, ignored_at = now(), ignored_by = $4, ignored_reason = $5
         FROM unnest($2::TEXT[], $3::TEXT[]) AS o (metric, instance)
         WHERE d.host_id = $1 AND d.kind = $6 AND d.metric = o.metric AND d.instance = o.instance
         RETURNING d.name",
        host,
        &metrics,
        &instances,
        by,
        reason,
        kind
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// The instances of a metric that nobody wants to hear of.
pub async fn ignored(
    conn: &mut PgConnection,
    host: i64,
    kind: &str,
    metric: &str,
) -> Result<BTreeSet<String>, StoreError> {
    let rows = sqlx::query_scalar!(
        "SELECT instance FROM device_offers
         WHERE host_id = $1 AND kind = $2 AND metric = $3 AND ignored_at IS NOT NULL",
        host,
        kind,
        metric
    )
    .fetch_all(&mut *conn)
    .await?;
    Ok(rows.into_iter().collect())
}

/// A host, and its folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Elsewhere {
    /// The host.
    pub host_id: i64,
    /// Its folder.
    pub folder_id: i64,
}

/// The other hosts that offer the same, where nobody ignores it and no check
/// is about it alone.
pub async fn elsewhere(
    conn: &mut PgConnection,
    host: i64,
    kind: &str,
    metric: &str,
    instance: &str,
) -> Result<Vec<Elsewhere>, StoreError> {
    Ok(sqlx::query_as!(
        Elsewhere,
        "SELECT h.id AS host_id, h.folder_id
         FROM device_offers o JOIN hosts h ON h.id = o.host_id
         WHERE o.host_id <> $1 AND o.kind = $2 AND o.metric = $3 AND o.instance = $4
           AND o.gone_at IS NULL AND o.ignored_at IS NULL
           AND NOT EXISTS (SELECT 1 FROM services s WHERE s.host_id = o.host_id AND s.kind = o.kind
                             AND s.params ->> 'part' = 'health' AND s.params ->> 'metric' = o.metric
                             AND s.params ->> 'instance' = o.instance)
         ORDER BY h.id",
        host,
        kind,
        metric,
        instance
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Checks of a host whose object is gone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gone {
    /// The check.
    pub service_id: i64,
    /// Its name.
    pub name: String,
    /// Its kind.
    pub kind: String,
    /// Since when (Unix seconds).
    pub since: i64,
}

/// The checks of a host that look at something that is not there any more.
pub async fn gone(conn: &mut PgConnection, host: i64) -> Result<Vec<Gone>, StoreError> {
    Ok(sqlx::query_as!(
        Gone,
        r#"SELECT s.id AS service_id, s.name, s.kind, extract(epoch FROM c.gone_at)::BIGINT AS "since!"
           FROM check_status c JOIN services s ON s.host_id = c.host_id AND s.name = c.service
           WHERE c.host_id = $1 AND c.gone_at IS NOT NULL ORDER BY lower(s.name)"#,
        host
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// A host whose device changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Changed {
    /// The host.
    pub host_id: i64,
    /// Its name.
    pub host: String,
    /// Its folder.
    pub folder_id: i64,
    /// Things worth watching that nobody has decided about.
    pub new: i64,
    /// Checks of things that are gone.
    pub gone: i64,
}

/// The hosts where there is something to decide, by name.
pub async fn changed(conn: &mut PgConnection) -> Result<Vec<Changed>, StoreError> {
    Ok(sqlx::query_as!(
        Changed,
        r#"SELECT h.id AS host_id, h.name AS host, h.folder_id, coalesce(n.n, 0) AS "new!", coalesce(g.n, 0) AS "gone!"
           FROM hosts h
           LEFT JOIN (SELECT host_id, count(*) AS n FROM device_offers
                      WHERE is_new AND gone_at IS NULL GROUP BY host_id) n ON n.host_id = h.id
           LEFT JOIN (SELECT c.host_id, count(*) AS n
                      FROM check_status c JOIN services s ON s.host_id = c.host_id AND s.name = c.service
                      WHERE c.gone_at IS NOT NULL GROUP BY c.host_id) g ON g.host_id = h.id
           WHERE h.state = 'enabled' AND (n.n > 0 OR g.n > 0) ORDER BY lower(h.name)"#
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Forgets what has been gone for 30 days, but not what people said of it.
pub async fn purge(conn: &mut PgConnection) -> Result<u64, StoreError> {
    let done = sqlx::query!(
        "DELETE FROM device_offers WHERE gone_at < now() - INTERVAL '30 days' AND ignored_at IS NULL"
    )
    .execute(&mut *conn)
    .await?;
    Ok(done.rows_affected())
}
