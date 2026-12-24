//! On-call rotations and covers (migration 0081). Developer notes:
//! `v2/docs/dev/on-call.md`.

use sqlx::PgConnection;

use crate::StoreError;

/// The turns of one user group.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rotation {
    /// The group.
    pub group_id: i64,
    /// Its name.
    pub group: String,
    /// Accounts in the order of their turns; some may be gone.
    pub people: Vec<i64>,
    /// Days in a turn.
    pub every_days: i32,
    /// The first turn begins on this day (`2026-12-28`)...
    pub starts_on: String,
    /// ...at this time (`08:00`).
    pub handover: String,
    /// Its own time zone.
    pub time_zone: Option<String>,
}

/// Someone is on duty for a while (Unix times).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Turn {
    /// The group.
    pub group_id: i64,
    /// The account.
    pub user_id: i64,
    /// Begins.
    pub starts_at: i64,
    /// Ends.
    pub ends_at: i64,
}

/// Someone takes over for a while.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cover {
    /// Id.
    pub id: i64,
    /// When, who and for which group.
    pub turn: Turn,
}

/// Every rotation, by the name of its group.
pub async fn rotations(conn: &mut PgConnection) -> Result<Vec<Rotation>, StoreError> {
    Ok(sqlx::query_as!(
        Rotation,
        r#"SELECT r.group_id, g.name AS "group", r.people, r.every_days, r.time_zone,
                  r.starts_on::TEXT AS "starts_on!", to_char(r.handover, 'HH24:MI') AS "handover!"
           FROM on_call_rotations r JOIN user_groups g ON g.id = r.group_id
           ORDER BY lower(g.name)"#
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// The turns of every rotation in a span of time, oldest first, without
/// covers.
pub async fn turns(conn: &mut PgConnection, from: i64, to: i64) -> Result<Vec<Turn>, StoreError> {
    Ok(sqlx::query_as!(
        Turn,
        r#"SELECT r.group_id, t.user_id AS "user_id!",
                  extract(epoch FROM t.starts_at)::BIGINT AS "starts_at!",
                  extract(epoch FROM t.ends_at)::BIGINT AS "ends_at!"
           FROM on_call_rotations r,
                on_call_turns(r, to_timestamp($1::BIGINT), to_timestamp($2::BIGINT)) t
           ORDER BY t.starts_at"#,
        from,
        to
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Covers that end after this time, oldest first.
pub async fn covers(conn: &mut PgConnection, from: i64) -> Result<Vec<Cover>, StoreError> {
    let rows = sqlx::query!(
        r#"SELECT id, group_id, user_id, extract(epoch FROM starts_at)::BIGINT AS "starts_at!",
                  extract(epoch FROM ends_at)::BIGINT AS "ends_at!"
           FROM on_call_covers WHERE ends_at > to_timestamp($1::BIGINT) ORDER BY on_call_covers.starts_at"#,
        from
    )
    .fetch_all(&mut *conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| Cover {
            id: r.id,
            turn: Turn {
                group_id: r.group_id,
                user_id: r.user_id,
                starts_at: r.starts_at,
                ends_at: r.ends_at,
            },
        })
        .collect())
}

/// Sets the turns of a group, replacing the old ones. Covers stay.
pub async fn save(conn: &mut PgConnection, r: &Rotation) -> Result<(), StoreError> {
    sqlx::query!(
        "INSERT INTO on_call_rotations (group_id, people, every_days, starts_on, handover, time_zone)
         VALUES ($1, $2, $3, $4::TEXT::DATE, $5::TEXT::TIME, $6)
         ON CONFLICT (group_id) DO UPDATE SET people = $2, every_days = $3, starts_on = $4::TEXT::DATE,
             handover = $5::TEXT::TIME, time_zone = $6, updated_at = now()",
        r.group_id,
        &r.people,
        r.every_days,
        r.starts_on,
        r.handover,
        r.time_zone
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Ends the turns of a group, with its covers.
pub async fn delete(conn: &mut PgConnection, group_id: i64) -> Result<(), StoreError> {
    sqlx::query!("DELETE FROM on_call_rotations WHERE group_id = $1", group_id)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// Adds a cover and forgets those that ended a month ago. `None` when one
/// overlaps it.
pub async fn add_cover(conn: &mut PgConnection, t: &Turn) -> Result<Option<i64>, StoreError> {
    sqlx::query!("DELETE FROM on_call_covers WHERE ends_at < now() - interval '30 days'")
        .execute(&mut *conn)
        .await?;
    // One at a time, so that two never overlap.
    sqlx::query!(
        "SELECT group_id FROM on_call_rotations WHERE group_id = $1 FOR UPDATE",
        t.group_id
    )
    .fetch_optional(&mut *conn)
    .await?;
    Ok(sqlx::query_scalar!(
        "INSERT INTO on_call_covers (group_id, user_id, starts_at, ends_at)
         SELECT $1, $2, to_timestamp($3::BIGINT), to_timestamp($4::BIGINT)
         WHERE NOT EXISTS (SELECT 1 FROM on_call_covers
                           WHERE group_id = $1 AND starts_at < to_timestamp($4::BIGINT)
                             AND ends_at > to_timestamp($3::BIGINT))
         RETURNING id",
        t.group_id,
        t.user_id,
        t.starts_at,
        t.ends_at
    )
    .fetch_optional(&mut *conn)
    .await?)
}

/// Takes a cover away.
pub async fn delete_cover(conn: &mut PgConnection, id: i64) -> Result<(), StoreError> {
    sqlx::query!("DELETE FROM on_call_covers WHERE id = $1", id)
        .execute(&mut *conn)
        .await?;
    Ok(())
}
