//! What went through ports, by month (phase 3, D6). Developer notes:
//! `v2/docs/dev/devices.md`.

use sqlx::PgConnection;

use crate::StoreError;

/// A month of one port, or of several together.
#[derive(Debug, Clone, PartialEq)]
pub struct Month {
    /// `2026-12`.
    pub month: String,
    /// 95 percent of the 5-minute averages are at or below this (bits per
    /// second).
    pub in_p95: Option<f64>,
    /// The same for what went out.
    pub out_p95: Option<f64>,
    /// Bytes.
    pub in_bytes: Option<f64>,
    /// Bytes.
    pub out_bytes: Option<f64>,
    /// How much of the month, up to now, was measured: 0 to 1.
    pub measured: f64,
}

/// This month and the 11 before it, as far as something was measured, the
/// latest first: the 5-minute averages are kept for a year, so an older month
/// would only be there in part. Months begin at midnight in `zone`.
///
/// A port that is read every 5 minutes skips a slot now and then, as no poll
/// is exactly on time. A gap of up to two slots goes on with the value before.
pub async fn months(
    conn: &mut PgConnection,
    host_id: i64,
    ports: &[i64],
    zone: &str,
) -> Result<Vec<Month>, StoreError> {
    let instances: Vec<String> = ports.iter().map(i64::to_string).collect();
    let series = |metric: &'static str| {
        sqlx::query_scalar!(
            "SELECT id FROM series
             WHERE host_id = $1 AND service = '@device' AND kind = 'gauge' AND metric = $2 AND instance = ANY($3)",
            host_id,
            metric,
            &instances
        )
    };
    let coming = series("port.in").fetch_all(&mut *conn).await?;
    let going = series("port.out").fetch_all(&mut *conn).await?;
    let start = sqlx::query_scalar!(
        r#"SELECT extract(epoch FROM (date_trunc('month', now() AT TIME ZONE $1) - interval '11 months')
                                     AT TIME ZONE $1)::BIGINT AS "start!""#,
        zone
    )
    .fetch_one(&mut *conn)
    .await?;
    // Ids and a moment, not a join: the database then reads only the pieces
    // of these series.
    Ok(sqlx::query_as!(
        Month,
        r#"WITH readings AS (
               SELECT series_id = ANY($1) AS coming, bucket, avg,
                      lead(bucket) OVER (PARTITION BY series_id ORDER BY bucket) AS next
               FROM metrics_5m
               WHERE series_id = ANY($1::BIGINT[] || $2::BIGINT[]) AND bucket >= to_timestamp($3::BIGINT)
           ), slots AS (
               SELECT coming, slot, sum(avg) AS bps
               FROM (SELECT coming, bucket AS slot, avg FROM readings
                     UNION ALL
                     SELECT r.coming, r.bucket + n * interval '5 minutes', r.avg
                     FROM readings r, generate_series(1, 2) n
                     WHERE r.next > r.bucket + n * interval '5 minutes' AND r.next <= r.bucket + interval '15 minutes') x
               GROUP BY coming, slot
           ), months AS (
               SELECT date_trunc('month', slot AT TIME ZONE $4) AS month,
                      percentile_cont(0.95) WITHIN GROUP (ORDER BY bps) FILTER (WHERE coming) AS in_p95,
                      percentile_cont(0.95) WITHIN GROUP (ORDER BY bps) FILTER (WHERE NOT coming) AS out_p95,
                      sum(bps) FILTER (WHERE coming) * 300 / 8 AS in_bytes,
                      sum(bps) FILTER (WHERE NOT coming) * 300 / 8 AS out_bytes,
                      greatest(count(*) FILTER (WHERE coming), count(*) FILTER (WHERE NOT coming)) * 300 AS seconds
               FROM slots GROUP BY 1
           )
           SELECT to_char(month, 'YYYY-MM') AS "month!", in_p95, out_p95, in_bytes, out_bytes,
                  least(1, seconds / greatest(300, extract(epoch FROM
                      least(now(), (month + interval '1 month') AT TIME ZONE $4) - month AT TIME ZONE $4)))::FLOAT8 AS "measured!"
           FROM months ORDER BY month DESC"#,
        &coming,
        &going,
        start,
        zone
    )
    .fetch_all(&mut *conn)
    .await?)
}
