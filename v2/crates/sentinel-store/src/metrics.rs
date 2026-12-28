//! Metrics: what is measured (`series`) and its points (`metrics`
//! hypertable, migration 0018), with 5-minute, hourly and daily
//! continuous aggregates. The ingest pipeline (D3) writes points in
//! batches; graphs read them with [`read`], which picks the resolution.
//! Developer notes: `v2/docs/dev/metrics.md`.

use sqlx::PgConnection;

use crate::StoreError;

/// What a series measures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A level (temperature, percent used, response time).
    Gauge,
    /// A growing count (bytes in); graphs and thresholds use its rate.
    Counter,
    /// Text (a status word, a version).
    Text,
}

impl Kind {
    /// The stored word.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Gauge => "gauge",
            Self::Counter => "counter",
            Self::Text => "text",
        }
    }
}

/// Names a series.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SeriesKey<'a> {
    /// The host.
    pub host_id: i64,
    /// The service; `""` for the host check.
    pub service: &'a str,
    /// The metric: lowercase letters, digits, `_` and `.` (`rtt_avg`,
    /// `if.in_octets`).
    pub metric: &'a str,
    /// Which one (an interface, a disk); `""` when there is one.
    pub instance: &'a str,
    /// Gauge, counter or text.
    pub kind: Kind,
    /// Unit shown after values.
    pub unit: &'a str,
}

/// The series' id, made on first use. A known series keeps its kind and
/// unit.
pub async fn series(conn: &mut PgConnection, key: &SeriesKey<'_>) -> Result<i64, StoreError> {
    let id = sqlx::query_scalar!(
        r#"INSERT INTO series (host_id, service, metric, instance, kind, unit)
           VALUES ($1, $2, $3, $4, $5, $6)
           ON CONFLICT (host_id, service, metric, instance) DO UPDATE SET host_id = EXCLUDED.host_id
           RETURNING id"#,
        key.host_id,
        key.service,
        key.metric,
        key.instance,
        key.kind.as_str(),
        key.unit
    )
    .fetch_one(&mut *conn)
    .await?;
    Ok(id)
}

/// The id of a series, if there is one.
pub async fn find(
    conn: &mut PgConnection,
    host_id: i64,
    service: &str,
    metric: &str,
    instance: &str,
) -> Result<Option<i64>, StoreError> {
    let id = sqlx::query_scalar!(
        "SELECT id FROM series WHERE host_id = $1 AND service = $2 AND metric = $3 AND instance = $4",
        host_id,
        service,
        metric,
        instance
    )
    .fetch_optional(&mut *conn)
    .await?;
    Ok(id)
}

/// The ids of several series of a service, in the order asked. Those that
/// are new are made. Much quicker than one at a time for a device with
/// hundreds.
pub async fn series_many(
    conn: &mut PgConnection,
    host_id: i64,
    service: &str,
    keys: &[SeriesKey<'_>],
) -> Result<Vec<Option<i64>>, StoreError> {
    let col = |f: fn(&SeriesKey<'_>) -> String| keys.iter().map(f).collect::<Vec<_>>();
    let (metrics, instances) = (col(|k| k.metric.to_owned()), col(|k| k.instance.to_owned()));
    sqlx::query!(
        "INSERT INTO series (host_id, service, metric, instance, kind, unit)
         SELECT $1, $2, u.metric, u.instance, u.kind, u.unit
         FROM unnest($3::TEXT[], $4::TEXT[], $5::TEXT[], $6::TEXT[]) AS u (metric, instance, kind, unit)
         WHERE NOT EXISTS (SELECT 1 FROM series s WHERE s.host_id = $1 AND s.service = $2
                             AND s.metric = u.metric AND s.instance = u.instance)
         ON CONFLICT DO NOTHING",
        host_id,
        service,
        &metrics,
        &instances,
        &col(|k| k.kind.as_str().to_owned()),
        &col(|k| k.unit.to_owned())
    )
    .execute(&mut *conn)
    .await?;
    Ok(sqlx::query_scalar!(
        r#"SELECT s.id AS "id?"
           FROM unnest($3::TEXT[], $4::TEXT[]) WITH ORDINALITY AS u (metric, instance, n)
           LEFT JOIN series s ON s.host_id = $1 AND s.service = $2 AND s.metric = u.metric
                             AND s.instance = u.instance
           ORDER BY u.n"#,
        host_id,
        service,
        &metrics,
        &instances
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// One point. `at` is seconds since the Unix epoch.
#[derive(Debug, Clone, PartialEq)]
pub struct Point {
    /// The series.
    pub series_id: i64,
    /// When.
    pub at: i64,
    /// A number, or ...
    pub value: Option<f64>,
    /// ... text (exactly one of the two).
    pub text: Option<String>,
}

/// Writes points in one statement. D3's pipeline batches them (COPY for
/// large batches); this is the simple path.
pub async fn insert(conn: &mut PgConnection, points: &[Point]) -> Result<u64, StoreError> {
    if points.is_empty() {
        return Ok(0);
    }
    let ids: Vec<i64> = points.iter().map(|p| p.series_id).collect();
    let ats: Vec<i64> = points.iter().map(|p| p.at).collect();
    let values: Vec<Option<f64>> = points.iter().map(|p| p.value).collect();
    let texts: Vec<Option<String>> = points.iter().map(|p| p.text.clone()).collect();
    let done = sqlx::query!(
        r#"INSERT INTO metrics (series_id, at, value, text)
           SELECT s, to_timestamp(a), v, t
           FROM unnest($1::BIGINT[], $2::BIGINT[], $3::FLOAT8[], $4::TEXT[]) AS u(s, a, v, t)"#,
        &ids,
        &ats,
        &values as &[Option<f64>],
        &texts as &[Option<String>]
    )
    .execute(&mut *conn)
    .await?;
    Ok(done.rows_affected())
}

/// How finely to read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Resolution {
    /// Every point.
    Raw,
    /// 5-minute buckets.
    FiveMinutes,
    /// Hourly buckets.
    Hour,
    /// Daily buckets.
    Day,
}

impl Resolution {
    /// The resolution for a time span (seconds) that keeps a graph to a
    /// few hundred to a few thousand points: up to 6 hours raw, up to 7
    /// days 5-minute, up to 90 days hourly, then daily. Retention also
    /// decides: raw points live 30 days, 5-minute buckets a year.
    pub fn for_span(seconds: i64) -> Self {
        match seconds {
            ..=21_600 => Self::Raw,
            21_601..=604_800 => Self::FiveMinutes,
            604_801..=7_776_000 => Self::Hour,
            _ => Self::Day,
        }
    }
}

/// A point or bucket for a graph. For raw points `avg`, `min` and `max`
/// are the value and `samples` is 1.
#[derive(Debug, Clone, PartialEq)]
pub struct Bucket {
    /// Start (seconds since the Unix epoch).
    pub at: i64,
    /// Average.
    pub avg: f64,
    /// Lowest.
    pub min: f64,
    /// Highest.
    pub max: f64,
    /// Points in it.
    pub samples: i64,
}

/// Number points of a series from `from` to `to` (seconds, `to`
/// excluded), oldest first.
pub async fn read(
    conn: &mut PgConnection,
    series_id: i64,
    from: i64,
    to: i64,
    resolution: Resolution,
) -> Result<Vec<Bucket>, StoreError> {
    let rows = match resolution {
        Resolution::Raw => {
            sqlx::query_as!(
                Bucket,
                r#"SELECT extract(epoch FROM at)::BIGINT AS "at!", value AS "avg!", value AS "min!",
                          value AS "max!", 1::BIGINT AS "samples!"
                   FROM metrics WHERE series_id = $1 AND value IS NOT NULL
                     AND at >= to_timestamp($2::BIGINT) AND at < to_timestamp($3::BIGINT)
                   ORDER BY at"#,
                series_id,
                from,
                to
            )
            .fetch_all(&mut *conn)
            .await?
        }
        Resolution::FiveMinutes => {
            sqlx::query_as!(
                Bucket,
                r#"SELECT extract(epoch FROM bucket)::BIGINT AS "at!", avg AS "avg!", min AS "min!",
                          max AS "max!", samples AS "samples!"
                   FROM metrics_5m WHERE series_id = $1
                     AND bucket >= to_timestamp($2::BIGINT) AND bucket < to_timestamp($3::BIGINT)
                   ORDER BY bucket"#,
                series_id,
                from,
                to
            )
            .fetch_all(&mut *conn)
            .await?
        }
        Resolution::Hour => {
            sqlx::query_as!(
                Bucket,
                r#"SELECT extract(epoch FROM bucket)::BIGINT AS "at!", avg AS "avg!", min AS "min!",
                          max AS "max!", samples AS "samples!"
                   FROM metrics_1h WHERE series_id = $1
                     AND bucket >= to_timestamp($2::BIGINT) AND bucket < to_timestamp($3::BIGINT)
                   ORDER BY bucket"#,
                series_id,
                from,
                to
            )
            .fetch_all(&mut *conn)
            .await?
        }
        Resolution::Day => {
            sqlx::query_as!(
                Bucket,
                r#"SELECT extract(epoch FROM bucket)::BIGINT AS "at!", avg AS "avg!", min AS "min!",
                          max AS "max!", samples AS "samples!"
                   FROM metrics_1d WHERE series_id = $1
                     AND bucket >= to_timestamp($2::BIGINT) AND bucket < to_timestamp($3::BIGINT)
                   ORDER BY bucket"#,
                series_id,
                from,
                to
            )
            .fetch_all(&mut *conn)
            .await?
        }
    };
    Ok(rows)
}

/// A series' latest point: (at, value, text).
pub async fn latest(
    conn: &mut PgConnection,
    series_id: i64,
) -> Result<Option<(i64, Option<f64>, Option<String>)>, StoreError> {
    let row = sqlx::query!(
        r#"SELECT extract(epoch FROM at)::BIGINT AS "at!", value, text FROM metrics
           WHERE series_id = $1 ORDER BY at DESC LIMIT 1"#,
        series_id
    )
    .fetch_optional(&mut *conn)
    .await?;
    Ok(row.map(|r| (r.at, r.value, r.text)))
}

/// The tables whose retention is a setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Retained {
    /// Raw points.
    Raw,
    /// 5-minute buckets.
    FiveMinutes,
    /// Hourly buckets.
    Hour,
}

impl Retained {
    /// The hypertable or continuous aggregate.
    pub fn table(self) -> &'static str {
        match self {
            Self::Raw => "metrics",
            Self::FiveMinutes => "metrics_5m",
            Self::Hour => "metrics_1h",
        }
    }
}

/// Sets how many days a table keeps, replacing its retention policy only
/// when the number changed. Returns whether it changed.
pub async fn set_retention(conn: &mut PgConnection, table: Retained, days: i32) -> Result<bool, StoreError> {
    let name = table.table();
    let current: Option<i32> = sqlx::query_scalar(
        "SELECT extract(day FROM (config->>'drop_after')::INTERVAL)::INT FROM timescaledb_information.jobs
         WHERE proc_name = 'policy_retention' AND hypertable_name = $1",
    )
    .bind(name)
    .fetch_optional(&mut *conn)
    .await?
    .flatten();
    if current == Some(days) {
        return Ok(false);
    }
    sqlx::query("SELECT remove_retention_policy($1::REGCLASS, if_exists => true)")
        .bind(name)
        .execute(&mut *conn)
        .await?;
    sqlx::query("SELECT add_retention_policy($1::REGCLASS, make_interval(days => $2))")
        .bind(name)
        .bind(days)
        .execute(&mut *conn)
        .await?;
    Ok(true)
}
