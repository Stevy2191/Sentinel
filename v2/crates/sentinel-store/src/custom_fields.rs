//! Custom fields and what hosts have in them (migration 0082). Developer
//! notes: `v2/docs/dev/custom-fields.md`.

use serde_json::Value;
use sqlx::PgConnection;

use crate::StoreError;

/// Unique index on field names (any case).
pub const NAME_TAKEN: &str = "custom_fields_name";

/// A field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    /// Id.
    pub id: i64,
    /// Name.
    pub name: String,
    /// `text`, `choice` or `date`.
    pub holds: String,
    /// Of a choice, in order.
    pub choices: Vec<String>,
    /// `all`, `devices` or `web`.
    pub shown_on: String,
    /// A date's first reminder, in days before it.
    pub warn_days: Option<i32>,
    /// The last one.
    pub high_days: Option<i32>,
}

/// How many hosts a field is for, and how many have something in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Use {
    /// The field.
    pub field_id: i64,
    /// Hosts it is shown on.
    pub hosts: i64,
    /// Of those, the ones where it is filled in.
    pub filled: i64,
}

/// A reminder: the service that should be on a host.
#[derive(Debug, Clone, PartialEq)]
pub struct Reminder {
    /// The host.
    pub host_id: i64,
    /// The field, whose name the service takes.
    pub field_id: i64,
    /// That name.
    pub name: String,
    /// The settings of the check.
    pub params: Value,
}

/// A reminder's service as it is.
#[derive(Debug, Clone, PartialEq)]
pub struct ReminderService {
    /// Service id.
    pub id: i64,
    /// The host.
    pub host_id: i64,
    /// The service's name.
    pub name: String,
    /// Its settings.
    pub params: Value,
}

/// One change of fields, values or reminders at a time, until the
/// transaction ends. Take it before locking a host.
pub async fn lock_all(conn: &mut PgConnection) -> Result<(), StoreError> {
    sqlx::query("LOCK TABLE custom_fields IN SHARE ROW EXCLUSIVE MODE")
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// Every field, oldest first.
pub async fn list(conn: &mut PgConnection) -> Result<Vec<Field>, StoreError> {
    Ok(sqlx::query_as!(
        Field,
        "SELECT id, name, holds, choices, shown_on, warn_days, high_days FROM custom_fields ORDER BY id"
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Where fields are filled in, counting hosts in these folders (`None`: all).
pub async fn uses(conn: &mut PgConnection, folders: Option<&[i64]>) -> Result<Vec<Use>, StoreError> {
    Ok(sqlx::query_as!(
        Use,
        r#"SELECT f.id AS field_id, count(h.id) AS "hosts!", count(v.host_id) AS "filled!"
           FROM custom_fields f
           LEFT JOIN hosts h ON custom_field_fits(f.shown_on, h.kind)
                            AND ($1::bigint[] IS NULL OR h.folder_id = ANY($1))
           LEFT JOIN host_custom_fields v ON v.field_id = f.id AND v.host_id = h.id
           GROUP BY f.id"#,
        folders
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Adds a field (its `id` is ignored); returns the id.
pub async fn insert(conn: &mut PgConnection, f: &Field) -> Result<i64, StoreError> {
    Ok(sqlx::query_scalar!(
        "INSERT INTO custom_fields (name, holds, choices, shown_on, warn_days, high_days)
         VALUES ($1, $2, $3, $4, $5, $6) RETURNING id",
        f.name,
        f.holds,
        &f.choices,
        f.shown_on,
        f.warn_days,
        f.high_days
    )
    .fetch_one(&mut *conn)
    .await?)
}

/// Replaces a field, except what it holds.
pub async fn update(conn: &mut PgConnection, f: &Field) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE custom_fields SET name = $2, choices = $3, shown_on = $4, warn_days = $5, high_days = $6,
             updated_at = now()
         WHERE id = $1",
        f.id,
        f.name,
        &f.choices,
        f.shown_on,
        f.warn_days,
        f.high_days
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Deletes a field with everything filled in.
pub async fn delete(conn: &mut PgConnection, id: i64) -> Result<(), StoreError> {
    sqlx::query!("DELETE FROM custom_fields WHERE id = $1", id)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// The fields for a host's kind, oldest first.
pub async fn for_host(conn: &mut PgConnection, host_id: i64) -> Result<Vec<Field>, StoreError> {
    Ok(sqlx::query_as!(
        Field,
        "SELECT f.id, f.name, f.holds, f.choices, f.shown_on, f.warn_days, f.high_days
         FROM custom_fields f JOIN hosts h ON custom_field_fits(f.shown_on, h.kind)
         WHERE h.id = $1 ORDER BY f.id",
        host_id
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// How many hosts have each of a field's values.
pub async fn value_counts(conn: &mut PgConnection, field: i64) -> Result<Vec<(String, i64)>, StoreError> {
    let rows = sqlx::query!(
        r#"SELECT value, count(*) AS "n!" FROM host_custom_fields WHERE field_id = $1 GROUP BY value"#,
        field
    )
    .fetch_all(&mut *conn)
    .await?;
    Ok(rows.into_iter().map(|r| (r.value, r.n)).collect())
}

/// Puts new names in place of choices, all at once: two can swap names.
pub async fn rename_choices(
    conn: &mut PgConnection,
    field: i64,
    from: &[String],
    to: &[String],
) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE host_custom_fields v SET value = r.new
         FROM unnest($2::text[], $3::text[]) AS r (old, new)
         WHERE v.field_id = $1 AND v.value = r.old",
        field,
        from,
        to
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// What one host has filled in: field and value.
pub async fn host_values(conn: &mut PgConnection, host_id: i64) -> Result<Vec<(i64, String)>, StoreError> {
    let rows = sqlx::query!(
        "SELECT field_id, value FROM host_custom_fields WHERE host_id = $1",
        host_id
    )
    .fetch_all(&mut *conn)
    .await?;
    Ok(rows.into_iter().map(|r| (r.field_id, r.value)).collect())
}

/// What these hosts show, for lists: host, field name and value.
pub async fn shown_values(
    conn: &mut PgConnection,
    hosts: &[i64],
) -> Result<Vec<(i64, String, String)>, StoreError> {
    let rows = sqlx::query!(
        "SELECT v.host_id, f.name, v.value FROM host_custom_fields v
         JOIN custom_fields f ON f.id = v.field_id
         JOIN hosts h ON h.id = v.host_id AND custom_field_fits(f.shown_on, h.kind)
         WHERE v.host_id = ANY($1) ORDER BY v.host_id, f.id",
        hosts
    )
    .fetch_all(&mut *conn)
    .await?;
    Ok(rows.into_iter().map(|r| (r.host_id, r.name, r.value)).collect())
}

/// Fills in a host's field, or empties it.
pub async fn set_value(
    conn: &mut PgConnection,
    host_id: i64,
    field: i64,
    value: Option<&str>,
) -> Result<(), StoreError> {
    match value {
        Some(v) => {
            sqlx::query!(
                "INSERT INTO host_custom_fields (host_id, field_id, value) VALUES ($1, $2, $3)
                 ON CONFLICT (host_id, field_id) DO UPDATE SET value = EXCLUDED.value",
                host_id,
                field,
                v
            )
            .execute(&mut *conn)
            .await?;
        }
        None => {
            sqlx::query!(
                "DELETE FROM host_custom_fields WHERE host_id = $1 AND field_id = $2",
                host_id,
                field
            )
            .execute(&mut *conn)
            .await?;
        }
    }
    Ok(())
}

/// The reminders there should be: of one host, or of all.
pub async fn reminders(conn: &mut PgConnection, host_id: Option<i64>) -> Result<Vec<Reminder>, StoreError> {
    Ok(sqlx::query_as!(
        Reminder,
        r#"SELECT v.host_id, v.field_id, f.name,
                  jsonb_build_object('field_id', f.id, 'date', v.value,
                                     'warn_days', f.warn_days, 'high_days', f.high_days) AS "params!"
           FROM host_custom_fields v
           JOIN custom_fields f ON f.id = v.field_id
           JOIN hosts h ON h.id = v.host_id
           WHERE f.holds = 'date' AND f.warn_days IS NOT NULL AND custom_field_fits(f.shown_on, h.kind)
             AND ($1::bigint IS NULL OR v.host_id = $1)
           ORDER BY v.host_id, v.field_id"#,
        host_id
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// The reminders' services there are: of one host, or of all.
pub async fn reminder_services(
    conn: &mut PgConnection,
    host_id: Option<i64>,
) -> Result<Vec<ReminderService>, StoreError> {
    Ok(sqlx::query_as!(
        ReminderService,
        "SELECT id, host_id, name, params FROM services
         WHERE kind = 'date' AND ($1::bigint IS NULL OR host_id = $1) ORDER BY id FOR UPDATE",
        host_id
    )
    .fetch_all(&mut *conn)
    .await?)
}
