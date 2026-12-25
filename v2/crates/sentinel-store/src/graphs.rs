//! Graphs people put together (migration 0084), and what a graph needs:
//! which values there are, and when something was wrong or planned.
//! Developer notes: `v2/docs/dev/graphs.md`.

use sqlx::PgConnection;
use sqlx::types::Json;

use crate::StoreError;

/// A value that can be drawn.
#[derive(Debug, Clone)]
pub struct Value {
    /// Series id.
    pub id: i64,
    /// Its host.
    pub host_id: i64,
    /// The host's name.
    pub host: String,
    /// The service; `""` for the host check, `@device` for what is read
    /// from a device.
    pub service: String,
    /// Metric.
    pub metric: String,
    /// Which one: a port's name, a sensor's.
    pub instance: String,
    /// Unit.
    pub unit: String,
}

/// Which values to list.
#[derive(Debug, Default)]
pub struct Find<'a> {
    /// Only in these folders.
    pub folders: Option<&'a [i64]>,
    /// Only of this host.
    pub host: Option<i64>,
    /// Only of this port.
    pub port: Option<i64>,
    /// Exactly these, also when their service is gone.
    pub ids: Option<&'a [i64]>,
    /// Every word is in the names, as `LIKE` patterns.
    pub words: &'a [String],
    /// At most this many.
    pub limit: i64,
}

/// What someone typed as patterns for [`Find::words`].
pub fn words(typed: &str) -> Vec<String> {
    typed
        .split_whitespace()
        .filter_map(|w| crate::status::like(Some(w)))
        .collect()
}

/// Number values by host, service and name.
pub async fn values(conn: &mut PgConnection, find: &Find<'_>) -> Result<Vec<Value>, StoreError> {
    Ok(sqlx::query_as!(
        Value,
        r#"SELECT x.id AS "id!", x.host_id AS "host_id!", x.host AS "host!", x.service AS "service!",
                  x.metric AS "metric!", x.instance AS "instance!", x.unit AS "unit!"
           FROM (
               SELECT s.id, s.host_id, h.name AS host, s.service, s.metric, s.unit,
                      coalesce(nullif(i.name, ''), i.long_name, nullif(v.label, ''), s.instance) AS instance,
                      coalesce(i.description, '') AS description, i.if_index
               FROM series s JOIN hosts h ON h.id = s.host_id
               LEFT JOIN interfaces i ON s.service = '@device' AND s.metric LIKE 'port.%'
                                     AND i.host_id = s.host_id AND i.id::TEXT = s.instance
               LEFT JOIN device_values v ON s.service = '@device' AND v.host_id = s.host_id
                                        AND v.metric = s.metric AND v.instance = s.instance
               WHERE s.kind = 'gauge'
                 AND ($1::BIGINT[] IS NULL OR h.folder_id = ANY($1))
                 AND ($2::BIGINT IS NULL OR s.host_id = $2)
                 AND ($6::BIGINT IS NULL OR (s.service = '@device' AND s.metric LIKE 'port.%' AND s.instance = $6::BIGINT::TEXT))
                 AND CASE WHEN $3::BIGINT[] IS NOT NULL THEN s.id = ANY($3)
                          ELSE s.service IN ('', '@device')
                               OR EXISTS (SELECT 1 FROM services c WHERE c.host_id = s.host_id AND c.name = s.service)
                     END
           ) x
           WHERE NOT EXISTS (
               SELECT 1 FROM unnest($4::TEXT[]) w
               WHERE concat_ws(' ', x.host, x.service, x.metric, x.instance, x.description,
                               CASE WHEN x.metric LIKE 'port.%' THEN 'port traffic'
                                    WHEN x.metric = 'rtt_avg' THEN 'round trip ping'
                                    WHEN x.metric = 'loss' THEN 'packet loss' END) NOT ILIKE w)
           ORDER BY lower(x.host), x.host_id, x.service, x.if_index NULLS FIRST, x.instance, x.metric, x.id
           LIMIT $5"#,
        find.folders,
        find.host,
        find.ids,
        find.words,
        find.limit,
        find.port
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// The 95th percentile of a value's 5-minute averages, as internet
/// providers bill.
pub async fn percentile_95(
    conn: &mut PgConnection,
    series: i64,
    from: i64,
    to: i64,
) -> Result<Option<f64>, StoreError> {
    Ok(sqlx::query_scalar!(
        "SELECT percentile_cont(0.95) WITHIN GROUP (ORDER BY avg) FROM metrics_5m
         WHERE series_id = $1 AND bucket >= to_timestamp($2::BIGINT) AND bucket < to_timestamp($3::BIGINT)",
        series,
        from,
        to
    )
    .fetch_one(&mut *conn)
    .await?)
}

/// Something that lasted: a problem or a downtime.
#[derive(Debug, Clone)]
pub struct Span {
    /// The problem or the downtime.
    pub id: i64,
    /// `problem` or `downtime`.
    pub kind: String,
    /// The host's name.
    pub host: String,
    /// The service of a problem, the reason of a downtime.
    pub what: String,
    /// Start (Unix seconds).
    pub from: i64,
    /// End; `None` while it goes on.
    pub to: Option<i64>,
}

/// Problems and downtimes of hosts between two moments, the newest first.
pub async fn spans(
    conn: &mut PgConnection,
    hosts: &[i64],
    from: i64,
    to: i64,
    limit: i64,
) -> Result<Vec<Span>, StoreError> {
    Ok(sqlx::query_as!(
        Span,
        r#"SELECT x.id AS "id!", x.kind AS "kind!", h.name AS "host!", x.what AS "what!",
                  extract(epoch FROM x.a)::BIGINT AS "from!", extract(epoch FROM x.b)::BIGINT AS "to?"
           FROM (
               SELECT id, 'problem' AS kind, host_id, service AS what, opened_at AS a, closed_at AS b
               FROM problems WHERE host_id = ANY($1)
               UNION ALL
               SELECT d.id, 'downtime', t.host_id, d.reason, t.starts_at, t.ends_at
               FROM downtime_hosts t JOIN downtimes d ON d.id = t.downtime_id
               WHERE t.host_id = ANY($1) AND t.service = '' AND t.ends_at > t.starts_at
           ) x JOIN hosts h ON h.id = x.host_id
           WHERE x.a < to_timestamp($3::BIGINT) AND (x.b IS NULL OR x.b > to_timestamp($2::BIGINT))
           ORDER BY x.a DESC, x.id LIMIT $4"#,
        hosts,
        from,
        to,
        limit
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// A saved graph.
#[derive(Debug, Clone)]
pub struct Saved {
    /// Id.
    pub id: i64,
    /// Whose it is; `None` when that person was deleted.
    pub owner_id: Option<i64>,
    /// Their name then.
    pub owner: String,
    /// Its name.
    pub name: String,
    /// Everyone sees it.
    pub shared: bool,
    /// The values and how to draw them.
    pub content: Json<serde_json::Value>,
}

/// A person's graphs and the shared ones, by name.
pub async fn list(conn: &mut PgConnection, user: i64) -> Result<Vec<Saved>, StoreError> {
    Ok(sqlx::query_as!(
        Saved,
        r#"SELECT id, owner_id, owner, name, shared, content AS "content: Json<serde_json::Value>"
           FROM saved_graphs WHERE shared OR owner_id = $1 ORDER BY lower(name), id"#,
        user
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// What to save.
#[derive(Debug)]
pub struct New<'a> {
    /// Name.
    pub name: &'a str,
    /// Everyone sees it.
    pub shared: bool,
    /// The values and how to draw them.
    pub content: &'a serde_json::Value,
}

/// Adds a graph. `None` when the person has `max` already.
pub async fn add(
    conn: &mut PgConnection,
    owner: (i64, &str),
    new: &New<'_>,
    max: i64,
) -> Result<Option<i64>, StoreError> {
    Ok(sqlx::query_scalar!(
        "INSERT INTO saved_graphs (owner_id, owner, name, shared, content)
         SELECT $1, $2, $3, $4, $5
         WHERE (SELECT count(*) FROM saved_graphs WHERE owner_id = $1) < $6
         RETURNING id",
        owner.0,
        owner.1,
        new.name,
        new.shared,
        new.content,
        max
    )
    .fetch_optional(&mut *conn)
    .await?)
}

/// Changes a graph.
pub async fn update(conn: &mut PgConnection, id: i64, new: &New<'_>) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE saved_graphs SET name = $2, shared = $3, content = $4, updated_at = now() WHERE id = $1",
        id,
        new.name,
        new.shared,
        new.content
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Deletes a graph.
pub async fn delete(conn: &mut PgConnection, id: i64) -> Result<(), StoreError> {
    sqlx::query!("DELETE FROM saved_graphs WHERE id = $1", id)
        .execute(&mut *conn)
        .await?;
    Ok(())
}
