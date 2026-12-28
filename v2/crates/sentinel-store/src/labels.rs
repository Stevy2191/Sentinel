//! Host labels: free `key:value` pairs (migration 0014). Developer notes:
//! `v2/docs/dev/tags.md`.

use sqlx::PgConnection;

use crate::StoreError;

/// A label on a host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Label {
    /// Host.
    pub host_id: i64,
    /// Key (lowercase).
    pub key: String,
    /// Value.
    pub value: String,
    /// Set by Sentinel from what it detects (people cannot change it).
    pub automatic: bool,
}

/// Labels on one host, or on every host with `None`, by key.
pub async fn list(conn: &mut PgConnection, host: Option<i64>) -> Result<Vec<Label>, StoreError> {
    Ok(sqlx::query_as!(
        Label,
        r#"SELECT host_id, key, value, source = 'auto' AS "automatic!" FROM host_labels
           WHERE $1::BIGINT IS NULL OR host_id = $1 ORDER BY host_id, key"#,
        host
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Replaces a host's manual labels with `labels` (key, value). Automatic
/// labels stay; a key that is set automatically is skipped.
pub async fn replace_manual(
    conn: &mut PgConnection,
    host: i64,
    labels: &[(String, String)],
) -> Result<(), StoreError> {
    sqlx::query!(
        "DELETE FROM host_labels WHERE host_id = $1 AND source = 'manual'",
        host
    )
    .execute(&mut *conn)
    .await?;
    for (key, value) in labels {
        sqlx::query!(
            "INSERT INTO host_labels (host_id, key, value, source) VALUES ($1, $2, $3, 'manual')
             ON CONFLICT (host_id, key) DO NOTHING",
            host,
            key,
            value
        )
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

/// Sets an automatic label (detection), replacing a manual one with the
/// same key; `None` removes the automatic label.
pub async fn set_auto(
    conn: &mut PgConnection,
    host: i64,
    key: &str,
    value: Option<&str>,
) -> Result<(), StoreError> {
    match value {
        Some(value) => {
            sqlx::query!(
                "INSERT INTO host_labels (host_id, key, value, source) VALUES ($1, $2, $3, 'auto')
                 ON CONFLICT (host_id, key) DO UPDATE SET value = $3, source = 'auto', updated_at = now()",
                host,
                key,
                value
            )
            .execute(&mut *conn)
            .await?;
        }
        None => {
            sqlx::query!(
                "DELETE FROM host_labels WHERE host_id = $1 AND key = $2 AND source = 'auto'",
                host,
                key
            )
            .execute(&mut *conn)
            .await?;
        }
    }
    Ok(())
}
