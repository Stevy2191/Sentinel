//! Latency targets: services of kind `latency`, and what they measured
//! (phase 4, F5). Developer notes: `v2/docs/dev/latency.md`.

use serde_json::Value;
use sqlx::PgConnection;

use crate::StoreError;
use crate::metrics::Resolution;

/// A latency check and the circuit it shows.
#[derive(Debug, Clone, PartialEq)]
pub struct Target {
    /// Service id.
    pub id: i64,
    /// Service name.
    pub name: String,
    /// Host.
    pub host_id: i64,
    /// Host name.
    pub host: String,
    /// The host's folder.
    pub folder_id: i64,
    /// The host's address or DNS name.
    pub host_address: Option<String>,
    /// Probe settings.
    pub params: Value,
    /// `enabled`, `disabled` or `paused`; the host's when that is not enabled.
    pub state: String,
    /// The latest state, once there is one.
    pub status: Option<String>,
    /// `soft` or `hard`.
    pub status_type: Option<String>,
    /// What the check said.
    pub output: Option<String>,
    /// Name of the circuit.
    pub circuit: Option<String>,
    /// The site of the circuit.
    pub circuit_folder: Option<i64>,
    /// Name of that site.
    pub circuit_site: Option<String>,
}

/// The latency checks of hosts in these folders (all when `None`), or one of
/// them.
pub async fn targets(
    conn: &mut PgConnection,
    folders: Option<&[i64]>,
    only: Option<i64>,
) -> Result<Vec<Target>, StoreError> {
    Ok(sqlx::query_as!(
        Target,
        r#"SELECT s.id, s.name, s.host_id, h.name AS host, h.folder_id,
                  coalesce(host(h.address), h.dns_name) AS host_address, s.params,
                  CASE WHEN h.state <> 'enabled' THEN h.state ELSE s.state END AS "state!",
                  cs.state AS "status?", cs.state_type AS "status_type?", cs.output AS "output?",
                  c.name AS "circuit?", c.folder_id AS "circuit_folder?", f.name AS "circuit_site?"
           FROM services s JOIN hosts h ON h.id = s.host_id
           LEFT JOIN check_status cs ON cs.host_id = s.host_id AND cs.service = s.name
           LEFT JOIN circuits c ON c.id::TEXT = s.params ->> 'circuit'
           LEFT JOIN folders f ON f.id = c.folder_id
           WHERE s.kind = 'latency' AND ($1::BIGINT[] IS NULL OR h.folder_id = ANY($1))
             AND ($2::BIGINT IS NULL OR s.id = $2)
           ORDER BY lower(s.name), lower(h.name), s.id"#,
        folders,
        only
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// The five numbers of a minute, or of a longer piece of time.
#[derive(Debug, Clone, PartialEq)]
pub struct Minute {
    /// Service id.
    pub service_id: i64,
    /// Start (Unix seconds).
    pub at: i64,
    /// Fastest answer (ms).
    pub best: Option<f64>,
    /// The one in the middle (ms), or the average of those.
    pub typical: Option<f64>,
    /// Slowest answer (ms).
    pub worst: Option<f64>,
    /// Average change from one answer to the next (ms).
    pub jitter: Option<f64>,
    /// Without an answer (%).
    pub lost: Option<f64>,
}

/// What these services measured, by service and time.
pub async fn read(
    conn: &mut PgConnection,
    services: &[i64],
    from: i64,
    to: i64,
    resolution: Resolution,
) -> Result<Vec<Minute>, StoreError> {
    // The five are separate series; a column for each. The queries differ
    // only in the table.
    Ok(match resolution {
        Resolution::Raw => {
            sqlx::query_as!(
                Minute,
                r#"SELECT s.id AS service_id, extract(epoch FROM date_trunc('minute', m.at))::BIGINT AS "at!",
                          min(m.value) FILTER (WHERE x.metric = 'rtt_min') AS best,
                          avg(m.value) FILTER (WHERE x.metric = 'rtt_median') AS typical,
                          max(m.value) FILTER (WHERE x.metric = 'rtt_max') AS worst,
                          avg(m.value) FILTER (WHERE x.metric = 'jitter') AS jitter,
                          avg(m.value) FILTER (WHERE x.metric = 'loss') AS lost
                   FROM services s
                   JOIN series x ON x.host_id = s.host_id AND x.service = s.name AND x.instance = ''
                   JOIN metrics m ON m.series_id = x.id AND m.value IS NOT NULL
                        AND m.at >= to_timestamp($2::BIGINT) AND m.at < to_timestamp($3::BIGINT)
                   WHERE s.id = ANY($1) GROUP BY 1, 2 ORDER BY 1, 2"#,
                services,
                from,
                to
            )
            .fetch_all(&mut *conn)
            .await?
        }
        Resolution::FiveMinutes => {
            sqlx::query_as!(
                Minute,
                r#"SELECT s.id AS service_id, extract(epoch FROM m.bucket)::BIGINT AS "at!",
                          min(m.min) FILTER (WHERE x.metric = 'rtt_min') AS best,
                          avg(m.avg) FILTER (WHERE x.metric = 'rtt_median') AS typical,
                          max(m.max) FILTER (WHERE x.metric = 'rtt_max') AS worst,
                          avg(m.avg) FILTER (WHERE x.metric = 'jitter') AS jitter,
                          avg(m.avg) FILTER (WHERE x.metric = 'loss') AS lost
                   FROM services s
                   JOIN series x ON x.host_id = s.host_id AND x.service = s.name AND x.instance = ''
                   JOIN metrics_5m m ON m.series_id = x.id
                        AND m.bucket >= to_timestamp($2::BIGINT) AND m.bucket < to_timestamp($3::BIGINT)
                   WHERE s.id = ANY($1) GROUP BY 1, 2 ORDER BY 1, 2"#,
                services,
                from,
                to
            )
            .fetch_all(&mut *conn)
            .await?
        }
        Resolution::Hour => {
            sqlx::query_as!(
                Minute,
                r#"SELECT s.id AS service_id, extract(epoch FROM m.bucket)::BIGINT AS "at!",
                          min(m.min) FILTER (WHERE x.metric = 'rtt_min') AS best,
                          avg(m.avg) FILTER (WHERE x.metric = 'rtt_median') AS typical,
                          max(m.max) FILTER (WHERE x.metric = 'rtt_max') AS worst,
                          avg(m.avg) FILTER (WHERE x.metric = 'jitter') AS jitter,
                          avg(m.avg) FILTER (WHERE x.metric = 'loss') AS lost
                   FROM services s
                   JOIN series x ON x.host_id = s.host_id AND x.service = s.name AND x.instance = ''
                   JOIN metrics_1h m ON m.series_id = x.id
                        AND m.bucket >= to_timestamp($2::BIGINT) AND m.bucket < to_timestamp($3::BIGINT)
                   WHERE s.id = ANY($1) GROUP BY 1, 2 ORDER BY 1, 2"#,
                services,
                from,
                to
            )
            .fetch_all(&mut *conn)
            .await?
        }
        Resolution::Day => {
            sqlx::query_as!(
                Minute,
                r#"SELECT s.id AS service_id, extract(epoch FROM m.bucket)::BIGINT AS "at!",
                          min(m.min) FILTER (WHERE x.metric = 'rtt_min') AS best,
                          avg(m.avg) FILTER (WHERE x.metric = 'rtt_median') AS typical,
                          max(m.max) FILTER (WHERE x.metric = 'rtt_max') AS worst,
                          avg(m.avg) FILTER (WHERE x.metric = 'jitter') AS jitter,
                          avg(m.avg) FILTER (WHERE x.metric = 'loss') AS lost
                   FROM services s
                   JOIN series x ON x.host_id = s.host_id AND x.service = s.name AND x.instance = ''
                   JOIN metrics_1d m ON m.series_id = x.id
                        AND m.bucket >= to_timestamp($2::BIGINT) AND m.bucket < to_timestamp($3::BIGINT)
                   WHERE s.id = ANY($1) GROUP BY 1, 2 ORDER BY 1, 2"#,
                services,
                from,
                to
            )
            .fetch_all(&mut *conn)
            .await?
        }
    })
}
