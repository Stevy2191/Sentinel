//! The way to each outside service, over time (phase 4, F10). Developer
//! notes: `v2/docs/dev/outside-services.md`.

use serde_json::Value;
use sqlx::PgConnection;

use crate::StoreError;

/// An outside service whose way is followed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Due {
    /// Its host.
    pub host_id: i64,
    /// The host's address or DNS name.
    pub target: String,
}

/// Those that were not tried since `before` (Unix seconds), the longest
/// waiting first.
pub async fn due(conn: &mut PgConnection, before: i64) -> Result<Vec<Due>, StoreError> {
    Ok(sqlx::query_as!(
        Due,
        r#"SELECT o.host_id, coalesce(host(h.address), h.dns_name) AS "target!"
           FROM outside_services o JOIN hosts h ON h.id = o.host_id
           WHERE o.follow AND h.state = 'enabled' AND coalesce(host(h.address), h.dns_name) IS NOT NULL
             AND (o.route_tried_at IS NULL OR o.route_tried_at < to_timestamp($1::BIGINT))
           ORDER BY o.route_tried_at NULLS FIRST, o.host_id"#,
        before
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Notes a try, and why it found nothing (`''`: it did).
pub async fn tried(conn: &mut PgConnection, host: i64, at: i64, error: &str) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE outside_services SET route_tried_at = to_timestamp($2::BIGINT), route_error = left($3, 500)
         WHERE host_id = $1",
        host,
        at,
        error
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// A way as it was found.
#[derive(Debug, Clone, PartialEq)]
pub struct NewRoute<'a> {
    /// The host.
    pub host_id: i64,
    /// When (Unix seconds).
    pub at: i64,
    /// Where it leads.
    pub address: std::net::IpAddr,
    /// The end itself answered.
    pub reached: bool,
    /// The steps.
    pub steps: &'a Value,
}

/// Keeps a way. Nothing happens when the host was deleted meanwhile.
pub async fn add(conn: &mut PgConnection, r: &NewRoute<'_>) -> Result<(), StoreError> {
    sqlx::query!(
        "INSERT INTO outside_routes (host_id, at, address, reached, steps)
         SELECT h.id, to_timestamp($2::BIGINT), $3::TEXT::INET, $4, $5 FROM hosts h WHERE h.id = $1",
        r.host_id,
        r.at,
        r.address.to_string(),
        r.reached,
        r.steps
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// A way that was found.
#[derive(Debug, Clone, PartialEq)]
pub struct Route {
    /// Id.
    pub id: i64,
    /// When (Unix seconds).
    pub at: i64,
    /// Where it leads.
    pub address: String,
    /// The end itself answered.
    pub reached: bool,
    /// The steps.
    pub steps: Value,
}

/// The ways to a host since a moment, the oldest first.
pub async fn since(conn: &mut PgConnection, host: i64, from: i64) -> Result<Vec<Route>, StoreError> {
    Ok(sqlx::query_as!(
        Route,
        r#"SELECT id, extract(epoch FROM at)::BIGINT AS "at!", host(address) AS "address!", reached, steps
           FROM outside_routes WHERE host_id = $1 AND at >= to_timestamp($2::BIGINT) ORDER BY at, id"#,
        host,
        from
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// One of them.
pub async fn get(conn: &mut PgConnection, host: i64, id: i64) -> Result<Option<Route>, StoreError> {
    Ok(sqlx::query_as!(
        Route,
        r#"SELECT id, extract(epoch FROM at)::BIGINT AS "at!", host(address) AS "address!", reached, steps
           FROM outside_routes WHERE host_id = $1 AND id = $2"#,
        host,
        id
    )
    .fetch_optional(&mut *conn)
    .await?)
}

/// Whether it is followed, and why the last try found nothing.
pub async fn state(conn: &mut PgConnection, host: i64) -> Result<Option<(bool, String)>, StoreError> {
    Ok(sqlx::query!(
        "SELECT follow, route_error FROM outside_services WHERE host_id = $1",
        host
    )
    .fetch_optional(&mut *conn)
    .await?
    .map(|r| (r.follow, r.route_error)))
}

/// Removes those older than 30 days.
pub async fn purge(conn: &mut PgConnection) -> Result<u64, StoreError> {
    let done = sqlx::query!("DELETE FROM outside_routes WHERE at < now() - INTERVAL '30 days'")
        .execute(&mut *conn)
        .await?;
    Ok(done.rows_affected())
}
