//! Every value read from a device, as it is now (migration 0067). Those
//! kept as graphs are series of the service [`DEVICE`] as well. Developer
//! notes: `v2/docs/dev/devices.md`.

use sqlx::PgConnection;

use crate::StoreError;

/// The service name of series that belong to the device itself. No service
/// can be called that.
pub const DEVICE: &str = "@device";

/// A value.
#[derive(Debug, Clone, PartialEq)]
pub struct DeviceValue {
    /// Metric.
    pub metric: String,
    /// Interface id or sensor name; `""` when there is one.
    pub instance: String,
    /// What people call it, when the metric alone does not say.
    pub label: String,
    /// `gauge`, `counter` or `text`.
    pub kind: String,
    /// Unit.
    pub unit: String,
    /// A number, or ...
    pub value: Option<f64>,
    /// ... text.
    pub text: Option<String>,
    /// The lowest of about a day.
    pub low: Option<f64>,
    /// The highest of about a day.
    pub high: Option<f64>,
    /// When it was read (Unix seconds).
    pub at: i64,
}

/// The values of a host, by metric and instance.
pub async fn list(conn: &mut PgConnection, host: i64) -> Result<Vec<DeviceValue>, StoreError> {
    Ok(sqlx::query_as!(
        DeviceValue,
        r#"SELECT metric, instance, label, kind, unit, value, text, low, high,
                  extract(epoch FROM at)::BIGINT AS "at!"
           FROM device_values WHERE host_id = $1 ORDER BY metric, instance"#,
        host
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Writes values of a host in one go.
pub async fn write(conn: &mut PgConnection, host: i64, values: &[DeviceValue]) -> Result<(), StoreError> {
    let text = |f: fn(&DeviceValue) -> &String| values.iter().map(|v| f(v).clone()).collect::<Vec<_>>();
    let numbers = |f: fn(&DeviceValue) -> Option<f64>| values.iter().map(f).collect::<Vec<_>>();
    sqlx::query!(
        "INSERT INTO device_values (host_id, metric, instance, label, kind, unit, value, text, low, high, at)
         SELECT $1, v.metric, v.instance, v.label, v.kind, v.unit, v.value, v.text, v.low, v.high,
                to_timestamp(v.at)
         FROM unnest($2::TEXT[], $3::TEXT[], $4::TEXT[], $5::TEXT[], $6::TEXT[], $7::FLOAT8[], $8::TEXT[],
                     $9::FLOAT8[], $10::FLOAT8[], $11::BIGINT[])
              AS v (metric, instance, label, kind, unit, value, text, low, high, at)
         ON CONFLICT (host_id, metric, instance) DO UPDATE SET
             label = EXCLUDED.label, kind = EXCLUDED.kind, unit = EXCLUDED.unit, value = EXCLUDED.value,
             text = EXCLUDED.text, low = EXCLUDED.low, high = EXCLUDED.high, at = EXCLUDED.at",
        host,
        &text(|v| &v.metric),
        &text(|v| &v.instance),
        &text(|v| &v.label),
        &text(|v| &v.kind),
        &text(|v| &v.unit),
        &numbers(|v| v.value) as &[Option<f64>],
        &values.iter().map(|v| v.text.clone()).collect::<Vec<_>>() as &[Option<String>],
        &numbers(|v| v.low) as &[Option<f64>],
        &numbers(|v| v.high) as &[Option<f64>],
        &values.iter().map(|v| v.at).collect::<Vec<_>>()
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Removes values of a host, by metric and instance.
pub async fn remove(conn: &mut PgConnection, host: i64, keys: &[(String, String)]) -> Result<(), StoreError> {
    let (metrics, instances): (Vec<String>, Vec<String>) = keys.iter().cloned().unzip();
    sqlx::query!(
        "DELETE FROM device_values v USING unnest($2::TEXT[], $3::TEXT[]) AS o (metric, instance)
         WHERE v.host_id = $1 AND v.metric = o.metric AND v.instance = o.instance",
        host,
        &metrics,
        &instances
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Removes values that no device has given for a week.
pub async fn purge(conn: &mut PgConnection) -> Result<u64, StoreError> {
    Ok(
        sqlx::query!("DELETE FROM device_values WHERE at < now() - INTERVAL '7 days'")
            .execute(&mut *conn)
            .await?
            .rows_affected(),
    )
}
