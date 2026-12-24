//! Time periods (migration 0034), such as business hours. Developer notes:
//! `v2/docs/dev/time-periods-and-groups.md`.

use serde_json::Value;
use sqlx::PgConnection;

use crate::StoreError;

/// Unique index on names (any case).
pub const NAME_TAKEN: &str = "time_periods_name";

/// A time period.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimePeriod {
    /// Id.
    pub id: i64,
    /// `always`, `business_hours` or `after_hours`.
    pub built_in: Option<String>,
    /// Name.
    pub name: String,
    /// What it is for.
    pub description: String,
    /// `None`: the top folder's.
    pub time_zone: Option<String>,
    /// Every time outside this other period.
    pub outside_of: Option<i64>,
    /// Weekly hours, as in the migration.
    pub hours: Value,
    /// Days that differ from the week.
    pub dates: Value,
    /// It is now in the period.
    pub now: bool,
}

/// What people set.
#[derive(Debug, Clone)]
pub struct Fields<'a> {
    /// Name.
    pub name: &'a str,
    /// What it is for.
    pub description: &'a str,
    /// `None`: the top folder's.
    pub time_zone: Option<&'a str>,
    /// Every time outside this other period.
    pub outside_of: Option<i64>,
    /// Weekly hours.
    pub hours: &'a Value,
    /// Days that differ.
    pub dates: &'a Value,
}

/// Every period, built-in ones first, then by name. `now`: Unix seconds.
pub async fn list(conn: &mut PgConnection, now: i64) -> Result<Vec<TimePeriod>, StoreError> {
    Ok(sqlx::query_as!(
        TimePeriod,
        r#"SELECT id, built_in, name, description, time_zone, outside_of, hours, dates,
                  in_time_period(id, to_timestamp($1::BIGINT)) AS "now!"
           FROM time_periods ORDER BY built_in IS NULL, CASE WHEN built_in IS NOT NULL THEN id END, lower(name)"#,
        now
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Whether a time (Unix seconds) is in a period.
pub async fn contains(conn: &mut PgConnection, id: i64, at: i64) -> Result<bool, StoreError> {
    Ok(sqlx::query_scalar!(
        r#"SELECT in_time_period($1, to_timestamp($2::BIGINT)) AS "in!""#,
        id,
        at
    )
    .fetch_one(&mut *conn)
    .await?)
}

/// Makes one; returns its id.
pub async fn insert(conn: &mut PgConnection, f: &Fields<'_>) -> Result<i64, StoreError> {
    Ok(sqlx::query_scalar!(
        "INSERT INTO time_periods (name, description, time_zone, outside_of, hours, dates)
         VALUES ($1, $2, $3, $4, $5, $6) RETURNING id",
        f.name,
        f.description,
        f.time_zone,
        f.outside_of,
        f.hours,
        f.dates
    )
    .fetch_one(&mut *conn)
    .await?)
}

/// Changes one.
pub async fn update(conn: &mut PgConnection, id: i64, f: &Fields<'_>) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE time_periods SET name = $2, description = $3, time_zone = $4, outside_of = $5,
                hours = $6, dates = $7, updated_at = now() WHERE id = $1",
        id,
        f.name,
        f.description,
        f.time_zone,
        f.outside_of,
        f.hours,
        f.dates
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Deletes one. Fails with a foreign key violation while something uses it.
pub async fn delete(conn: &mut PgConnection, id: i64) -> Result<(), StoreError> {
    sqlx::query!("DELETE FROM time_periods WHERE id = $1", id)
        .execute(&mut *conn)
        .await?;
    Ok(())
}
