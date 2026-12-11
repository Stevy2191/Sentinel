//! Tag groups, choices, folder and host tags, and "Needs a look"
//! (migration 0013). Resolution and auto-fill live in the server crate.
//! Developer notes: `v2/docs/dev/tags.md`.

use sqlx::PgConnection;

use crate::StoreError;

/// A tag group.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagGroup {
    /// Id (1 to 7 are built in).
    pub id: i64,
    /// Built-in key (`role`, `site`, ...).
    pub built_in: Option<String>,
    /// Name.
    pub name: String,
    /// What it drives.
    pub description: String,
    /// How it is filled in.
    pub filled_by: String,
    /// Hidden from pickers.
    pub hidden: bool,
    /// Sort order.
    pub position: i32,
}

/// A choice in a group.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagChoice {
    /// Id.
    pub id: i64,
    /// Its group.
    pub group_id: i64,
    /// Built-in key (`core`, `production`, ...).
    pub built_in: Option<String>,
    /// Name.
    pub name: String,
    /// The group's default.
    pub is_default: bool,
    /// Sort order.
    pub position: i32,
}

/// A tag set on a host or folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tag {
    /// Host or folder id.
    pub target: i64,
    /// Group.
    pub group_id: i64,
    /// Choice.
    pub choice_id: i64,
    /// For host tags: set by a person (else by Sentinel).
    pub manual: bool,
}

/// A guess waiting in "Needs a look".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suggestion {
    /// Host.
    pub host_id: i64,
    /// Group.
    pub group_id: i64,
    /// Guessed choice.
    pub choice_id: i64,
    /// Why Sentinel was unsure.
    pub reason: String,
}

/// Every group, in order.
pub async fn groups(conn: &mut PgConnection) -> Result<Vec<TagGroup>, StoreError> {
    Ok(sqlx::query_as!(
        TagGroup,
        "SELECT id, built_in, name, description, filled_by, hidden, position FROM tag_groups ORDER BY position, id"
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Every choice, in order.
pub async fn choices(conn: &mut PgConnection) -> Result<Vec<TagChoice>, StoreError> {
    Ok(sqlx::query_as!(
        TagChoice,
        "SELECT id, group_id, built_in, name, is_default, position FROM tag_choices
         ORDER BY group_id, position, id"
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Every folder tag.
pub async fn folder_tags(conn: &mut PgConnection) -> Result<Vec<Tag>, StoreError> {
    Ok(sqlx::query_as!(
        Tag,
        r#"SELECT folder_id AS target, group_id, choice_id, true AS "manual!" FROM folder_tags"#
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Host tags: one host's, or every host's with `None`.
pub async fn host_tags(conn: &mut PgConnection, host_id: Option<i64>) -> Result<Vec<Tag>, StoreError> {
    Ok(sqlx::query_as!(
        Tag,
        r#"SELECT host_id AS target, group_id, choice_id, (source = 'manual') AS "manual!"
           FROM host_tags WHERE $1::bigint IS NULL OR host_id = $1"#,
        host_id
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Sets a folder's tag in a group.
pub async fn set_folder_tag(
    conn: &mut PgConnection,
    folder: i64,
    group: i64,
    choice: i64,
) -> Result<(), StoreError> {
    sqlx::query!(
        "INSERT INTO folder_tags (folder_id, group_id, choice_id) VALUES ($1, $2, $3)
         ON CONFLICT (folder_id, group_id) DO UPDATE SET choice_id = EXCLUDED.choice_id",
        folder,
        group,
        choice
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Removes a folder's tag in a group. False if there was none.
pub async fn unset_folder_tag(conn: &mut PgConnection, folder: i64, group: i64) -> Result<bool, StoreError> {
    let done = sqlx::query!(
        "DELETE FROM folder_tags WHERE folder_id = $1 AND group_id = $2",
        folder,
        group
    )
    .execute(&mut *conn)
    .await?;
    Ok(done.rows_affected() == 1)
}

/// Sets a host's tag in a group. Sentinel (`manual` false) never replaces
/// a person's choice.
pub async fn set_host_tag(
    conn: &mut PgConnection,
    host: i64,
    group: i64,
    choice: i64,
    manual: bool,
) -> Result<(), StoreError> {
    let source = if manual { "manual" } else { "auto" };
    sqlx::query!(
        "INSERT INTO host_tags (host_id, group_id, choice_id, source) VALUES ($1, $2, $3, $4)
         ON CONFLICT (host_id, group_id) DO UPDATE SET choice_id = EXCLUDED.choice_id, source = EXCLUDED.source
         WHERE $4 = 'manual' OR host_tags.source = 'auto'",
        host,
        group,
        choice,
        source
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Removes a host's tag in a group: any, or only Sentinel's
/// (`only_auto`). False if nothing was removed.
pub async fn unset_host_tag(
    conn: &mut PgConnection,
    host: i64,
    group: i64,
    only_auto: bool,
) -> Result<bool, StoreError> {
    let done = sqlx::query!(
        "DELETE FROM host_tags WHERE host_id = $1 AND group_id = $2 AND (NOT $3 OR source = 'auto')",
        host,
        group,
        only_auto
    )
    .execute(&mut *conn)
    .await?;
    Ok(done.rows_affected() == 1)
}

/// Open guesses (not dismissed), oldest first.
pub async fn suggestions(conn: &mut PgConnection) -> Result<Vec<Suggestion>, StoreError> {
    Ok(sqlx::query_as!(
        Suggestion,
        "SELECT host_id, group_id, choice_id, reason FROM tag_suggestions
         WHERE NOT dismissed ORDER BY created_at, host_id, group_id"
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Records a guess, unless the same guess was dismissed before.
pub async fn suggest(
    conn: &mut PgConnection,
    host: i64,
    group: i64,
    choice: i64,
    reason: &str,
) -> Result<(), StoreError> {
    sqlx::query!(
        "INSERT INTO tag_suggestions (host_id, group_id, choice_id, reason) VALUES ($1, $2, $3, $4)
         ON CONFLICT (host_id, group_id) DO UPDATE
           SET choice_id = EXCLUDED.choice_id, reason = EXCLUDED.reason, dismissed = false, created_at = now()
           WHERE tag_suggestions.choice_id <> EXCLUDED.choice_id OR NOT tag_suggestions.dismissed",
        host,
        group,
        choice,
        reason
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Forgets an open guess (once it is accepted or no longer applies).
pub async fn drop_suggestion(conn: &mut PgConnection, host: i64, group: i64) -> Result<(), StoreError> {
    sqlx::query!(
        "DELETE FROM tag_suggestions WHERE host_id = $1 AND group_id = $2 AND NOT dismissed",
        host,
        group
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Dismisses a guess so it is not made again. False if there was none.
pub async fn dismiss(conn: &mut PgConnection, host: i64, group: i64) -> Result<bool, StoreError> {
    let done = sqlx::query!(
        "UPDATE tag_suggestions SET dismissed = true WHERE host_id = $1 AND group_id = $2 AND NOT dismissed",
        host,
        group
    )
    .execute(&mut *conn)
    .await?;
    Ok(done.rows_affected() == 1)
}

/// Serializes tag changes (auto-fill reads several tables).
pub async fn lock(conn: &mut PgConnection) -> Result<(), StoreError> {
    sqlx::query!("SELECT pg_advisory_xact_lock(7313)")
        .execute(&mut *conn)
        .await?;
    Ok(())
}
