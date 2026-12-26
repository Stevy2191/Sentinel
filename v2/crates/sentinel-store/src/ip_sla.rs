//! What the IP SLA operations of a Cisco device measured, and its QoS
//! classes (phase 4, F8). Developer notes: `v2/docs/dev/ip-sla-and-qos.md`.

use sqlx::PgConnection;

use crate::StoreError;

/// An IP SLA operation.
#[derive(Debug, Clone, PartialEq)]
pub struct Operation {
    /// Its tag, or `Operation 10`.
    pub name: String,
    /// How it went, in words.
    pub word: String,
    /// When that was read (Unix seconds).
    pub at: i64,
    /// What it does: `Ping`, `UDP jitter`.
    pub kind: Option<String>,
    /// Where it goes.
    pub target: Option<String>,
    /// Every how many seconds it runs.
    pub every: Option<String>,
    /// How long the answer took, in ms.
    pub rtt: Option<f64>,
    /// In ms.
    pub jitter: Option<f64>,
    /// Lost packets, in percent.
    pub loss: Option<f64>,
    /// Call quality, 1 to 5.
    pub mos: Option<f64>,
    /// The check of it.
    pub service_id: Option<i64>,
    /// `enabled`, `disabled` or `paused`.
    pub service_state: Option<String>,
    /// What the check says.
    pub status: Option<String>,
    /// Since when (Unix seconds).
    pub since: Option<i64>,
}

/// The IP SLA operations of a host, by name.
pub async fn operations(conn: &mut PgConnection, host: i64) -> Result<Vec<Operation>, StoreError> {
    Ok(sqlx::query_as!(
        Operation,
        r#"WITH told AS (
               SELECT instance,
                      max(text) FILTER (WHERE metric = 'sla_state') AS word,
                      max(at) FILTER (WHERE metric = 'sla_state') AS at,
                      max(text) FILTER (WHERE metric = 'sla_kind') AS kind,
                      max(text) FILTER (WHERE metric = 'sla_target') AS target,
                      max(text) FILTER (WHERE metric = 'sla_every') AS every
               FROM device_values WHERE host_id = $1 AND metric LIKE 'sla\_%' GROUP BY instance
           ), latest AS (SELECT max(at) AS at FROM told)
           SELECT t.instance AS "name!", t.word AS "word!", extract(epoch FROM t.at)::BIGINT AS "at!",
                  t.kind, t.target, t.every, n.rtt, n.jitter, n.loss, n.mos,
                  s.id AS "service_id?", s.state AS "service_state?", c.state AS "status?",
                  (c.status ->> 'last_change')::BIGINT AS since
           FROM told t CROSS JOIN latest
           -- What was measured before it failed says nothing about now.
           LEFT JOIN LATERAL (
               SELECT max(value) FILTER (WHERE metric = 'sla_rtt') AS rtt,
                      max(value) FILTER (WHERE metric = 'sla_jitter') AS jitter,
                      max(value) FILTER (WHERE metric = 'sla_loss_pct') AS loss,
                      max(value) FILTER (WHERE metric = 'sla_mos') AS mos
               FROM device_values WHERE host_id = $1 AND instance = t.instance AND metric LIKE 'sla\_%'
                 AND at > t.at - INTERVAL '30 seconds') n ON true
           LEFT JOIN LATERAL (SELECT id, name, state FROM services
                              WHERE host_id = $1 AND kind = 'snmp' AND params ->> 'metric' = 'sla_state'
                                AND params ->> 'instance' = t.instance
                              ORDER BY id LIMIT 1) s ON true
           LEFT JOIN check_status c ON c.host_id = $1 AND c.service = s.name
           -- Not one that was deleted on the device.
           WHERE t.word IS NOT NULL AND t.at > latest.at - INTERVAL '30 minutes'
           ORDER BY lower(t.instance), t.instance"#,
        host
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// A QoS class on a port.
#[derive(Debug, Clone, PartialEq)]
pub struct Class {
    /// Port, way and class together, as its check knows it.
    pub instance: String,
    /// The port, as the device calls it.
    pub port: String,
    /// The port in Sentinel.
    pub port_id: Option<i64>,
    /// What people wrote on it.
    pub description: Option<String>,
    /// `in` or `out`.
    pub way: String,
    /// The class, with those it is in.
    pub class: String,
    /// When it was read (Unix seconds).
    pub at: i64,
    /// What wants to go through, in bits per second.
    pub bps: Option<f64>,
    /// How much of that is dropped, in percent.
    pub dropped: Option<f64>,
    /// The check of it.
    pub service_id: Option<i64>,
    /// `enabled`, `disabled` or `paused`.
    pub service_state: Option<String>,
    /// What the check says.
    pub status: Option<String>,
}

/// The QoS classes of a host, by port as the device counts them.
pub async fn classes(conn: &mut PgConnection, host: i64) -> Result<Vec<Class>, StoreError> {
    Ok(sqlx::query_as!(
        Class,
        r#"WITH told AS (
               SELECT instance,
                      max(text) FILTER (WHERE metric = 'qos_port') AS port,
                      max(text) FILTER (WHERE metric = 'qos_way') AS way,
                      max(text) FILTER (WHERE metric = 'qos_class') AS class,
                      max(at) FILTER (WHERE metric = 'qos_class') AS at
               FROM device_values WHERE host_id = $1 AND metric LIKE 'qos\_%' GROUP BY instance
           ), latest AS (SELECT max(at) AS at FROM told)
           SELECT t.instance AS "instance!", t.port AS "port!", i.id AS "port_id?", i.description AS "description?",
                  t.way AS "way!", t.class AS "class!", extract(epoch FROM t.at)::BIGINT AS "at!",
                  n.bps, n.dropped, s.id AS "service_id?", s.state AS "service_state?", c.state AS "status?"
           FROM told t CROSS JOIN latest
           LEFT JOIN interfaces i ON i.host_id = $1 AND i.key = t.port AND i.gone_at IS NULL
           -- What went through an hour ago says nothing about now.
           LEFT JOIN LATERAL (
               SELECT max(value) FILTER (WHERE metric = 'qos_offered') AS bps,
                      max(value) FILTER (WHERE metric = 'qos_dropped_pct') AS dropped
               FROM device_values WHERE host_id = $1 AND instance = t.instance AND metric LIKE 'qos\_%'
                 AND at > t.at - INTERVAL '15 minutes') n ON true
           LEFT JOIN LATERAL (SELECT id, name, state FROM services
                              WHERE host_id = $1 AND kind = 'snmp' AND params ->> 'metric' = 'qos_dropped_pct'
                                AND params ->> 'instance' = t.instance
                              ORDER BY id LIMIT 1) s ON true
           LEFT JOIN check_status c ON c.host_id = $1 AND c.service = s.name
           WHERE t.port IS NOT NULL AND t.way IS NOT NULL AND t.class IS NOT NULL
             AND t.at > latest.at - INTERVAL '30 minutes'
           ORDER BY i.if_index NULLS LAST, t.port, t.way DESC, t.class"#,
        host
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Whether the device has more classes than are read.
pub async fn left_out(conn: &mut PgConnection, host: i64) -> Result<bool, StoreError> {
    Ok(sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM device_values WHERE host_id = $1 AND metric = 'qos_left_out'
                          AND at > (SELECT max(at) FROM device_values WHERE host_id = $1 AND metric = 'qos_class')
                                   - INTERVAL '30 minutes') AS "is!""#,
        host
    )
    .fetch_one(&mut *conn)
    .await?)
}

/// A quarter of an hour of something measured.
#[derive(Debug, Clone, PartialEq)]
pub struct Point {
    /// Which operation or class.
    pub instance: String,
    /// Start (Unix seconds).
    pub at: i64,
    /// The average.
    pub value: f64,
}

/// The last 24 hours of a metric (`sla_rtt`, `qos_offered`), by instance and
/// time.
pub async fn day(conn: &mut PgConnection, host: i64, metric: &str) -> Result<Vec<Point>, StoreError> {
    Ok(sqlx::query_as!(
        Point,
        r#"SELECT s.instance AS "instance!", extract(epoch FROM time_bucket('15 minutes', m.bucket))::BIGINT AS "at!",
                  avg(m.avg) AS "value!"
           FROM series s JOIN metrics_5m m ON m.series_id = s.id AND m.bucket > now() - INTERVAL '24 hours'
           WHERE s.host_id = $1 AND s.service = '@device' AND s.metric = $2 AND m.avg IS NOT NULL
           GROUP BY 1, 2 ORDER BY 1, 2"#,
        host,
        metric
    )
    .fetch_all(&mut *conn)
    .await?)
}
