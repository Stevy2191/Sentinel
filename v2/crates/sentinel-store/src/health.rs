//! What the database says about itself, for System health (task D10).
//! Developer notes: `v2/docs/dev/self-monitoring.md`.

use sqlx::PgConnection;

use crate::StoreError;

/// Sizes, versions and the cache hit ratio.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DbStats {
    /// The whole database (bytes).
    pub size_bytes: i64,
    /// The metrics hypertable, with indexes and compressed chunks (bytes).
    pub metrics_bytes: i64,
    /// PostgreSQL version (`16.6`).
    pub postgres: String,
    /// TimescaleDB version (`2.17.2`); empty without it.
    pub timescale: String,
    /// Share of block reads served from memory since statistics were last
    /// reset (0 to 1); `None` before any read.
    pub cache_hit: Option<f64>,
}

/// Reads [`DbStats`].
pub async fn db_stats(conn: &mut PgConnection) -> Result<DbStats, StoreError> {
    let size_bytes: i64 = sqlx::query_scalar("SELECT pg_database_size(current_database())")
        .fetch_one(&mut *conn)
        .await?;
    let metrics_bytes: Option<i64> = sqlx::query_scalar("SELECT hypertable_size('metrics')::BIGINT")
        .fetch_one(&mut *conn)
        .await?;
    let (postgres, timescale) = db_versions(&mut *conn).await?;
    let cache_hit: Option<f64> = sqlx::query_scalar(
        "SELECT (sum(blks_hit)::FLOAT8 / NULLIF(sum(blks_hit) + sum(blks_read), 0))
         FROM pg_stat_database WHERE datname = current_database()",
    )
    .fetch_one(&mut *conn)
    .await?;
    Ok(DbStats {
        size_bytes,
        metrics_bytes: metrics_bytes.unwrap_or_default(),
        postgres,
        timescale,
        cache_hit,
    })
}

/// The versions of PostgreSQL (`16.6`) and TimescaleDB (`2.17.2`; empty without it).
pub async fn db_versions(conn: &mut PgConnection) -> Result<(String, String), StoreError> {
    let postgres: String = sqlx::query_scalar("SELECT current_setting('server_version')")
        .fetch_one(&mut *conn)
        .await?;
    let timescale: Option<String> =
        sqlx::query_scalar("SELECT extversion::TEXT FROM pg_extension WHERE extname = 'timescaledb'")
            .fetch_optional(&mut *conn)
            .await?;
    let postgres = postgres.split_whitespace().next().unwrap_or_default().to_owned();
    Ok((postgres, timescale.unwrap_or_default()))
}

/// How many hosts, services and triggers are monitored (enabled).
pub async fn counts(conn: &mut PgConnection) -> Result<(i64, i64, i64), StoreError> {
    let row: (i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM hosts WHERE state = 'enabled'),
                (SELECT count(*) FROM services s JOIN hosts h ON h.id = s.host_id
                  WHERE s.state = 'enabled' AND h.state = 'enabled'),
                (SELECT count(*) FROM triggers t JOIN hosts h ON h.id = t.host_id
                  WHERE t.enabled AND h.state = 'enabled')",
    )
    .fetch_one(&mut *conn)
    .await?;
    Ok(row)
}

/// The value of a number series nearest to `at` (Unix seconds) at or
/// before it, for growth over a day.
pub async fn value_at(
    conn: &mut PgConnection,
    series_id: i64,
    at: i64,
) -> Result<Option<(i64, f64)>, StoreError> {
    let row: Option<(i64, f64)> = sqlx::query_as(
        "SELECT extract(epoch FROM at)::BIGINT, value FROM metrics
         WHERE series_id = $1 AND value IS NOT NULL AND at <= to_timestamp($2::BIGINT)
         ORDER BY at DESC LIMIT 1",
    )
    .bind(series_id)
    .bind(at)
    .fetch_optional(&mut *conn)
    .await?;
    Ok(row)
}

/// The id and unit of a host check's series, if it was ever measured.
pub async fn series_of(
    conn: &mut PgConnection,
    host_id: i64,
    metric: &str,
) -> Result<Option<(i64, String)>, StoreError> {
    Ok(sqlx::query_as(
        "SELECT id, unit FROM series
         WHERE host_id = $1 AND service = '' AND metric = $2 AND instance = ''",
    )
    .bind(host_id)
    .bind(metric)
    .fetch_optional(&mut *conn)
    .await?)
}
