//! What services depend on (migration 0033). Developer notes:
//! `v2/docs/dev/one-outage-one-alert.md`.

use sqlx::PgConnection;

use crate::StoreError;

/// A service another one depends on, or that depends on it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dependency {
    /// Service id.
    pub id: i64,
    /// Its name.
    pub name: String,
    /// Its host.
    pub host_id: i64,
    /// The host's name.
    pub host: String,
    /// The host's folder.
    pub folder_id: i64,
    /// Its state (`ok`, `critical`, ...), once it has one.
    pub state: Option<String>,
}

/// Only one change at a time, so that two together cannot make a loop.
pub async fn lock(conn: &mut PgConnection) -> Result<(), StoreError> {
    sqlx::query!("SELECT pg_advisory_xact_lock(7334)")
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// What a service depends on, or with `turned` what depends on it, by host
/// and name.
pub async fn list(
    conn: &mut PgConnection,
    service: i64,
    turned: bool,
) -> Result<Vec<Dependency>, StoreError> {
    Ok(sqlx::query_as!(
        Dependency,
        r#"SELECT s.id, s.name, s.host_id, h.name AS host, h.folder_id, lower(cs.state) AS state
           FROM service_dependencies d
           JOIN services s ON s.id = CASE WHEN $2 THEN d.service_id ELSE d.depends_on_id END
           JOIN hosts h ON h.id = s.host_id
           LEFT JOIN check_status cs ON cs.host_id = s.host_id AND cs.service = s.name
           WHERE CASE WHEN $2 THEN d.depends_on_id ELSE d.service_id END = $1
           ORDER BY lower(h.name), lower(s.name)"#,
        service,
        turned
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Adds one.
pub async fn add(conn: &mut PgConnection, service: i64, on: i64) -> Result<(), StoreError> {
    sqlx::query!(
        "INSERT INTO service_dependencies (service_id, depends_on_id) VALUES ($1, $2) ON CONFLICT DO NOTHING",
        service,
        on
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Takes one away.
pub async fn remove(conn: &mut PgConnection, service: i64, on: i64) -> Result<(), StoreError> {
    sqlx::query!(
        "DELETE FROM service_dependencies WHERE service_id = $1 AND depends_on_id = $2",
        service,
        on
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Whether `on` is the service itself or depends on it, so that the service
/// cannot depend on it.
pub async fn depends(conn: &mut PgConnection, on: i64, service: i64) -> Result<bool, StoreError> {
    Ok(sqlx::query_scalar!(
        r#"WITH RECURSIVE up (id) AS (
               SELECT $2::bigint
               UNION
               SELECT d.service_id FROM up JOIN service_dependencies d ON d.depends_on_id = up.id
           )
           SELECT EXISTS (SELECT 1 FROM up WHERE id = $1) AS "x!""#,
        on,
        service
    )
    .fetch_one(&mut *conn)
    .await?)
}
