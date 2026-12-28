//! Front panels people put right, by device model (migration 0085).
//! Developer notes: `v2/docs/dev/front-panels.md`.

use sqlx::PgConnection;
use sqlx::types::Json;

use crate::StoreError;

/// How the ports of a model are drawn.
#[derive(Debug, Clone)]
pub struct FrontPanel {
    /// The model as it is compared.
    pub model_key: String,
    /// The model as the device says it.
    pub model: String,
    /// Groups of ports, from left to right.
    pub groups: Json<serde_json::Value>,
    /// Who saved it last.
    pub saved_by: String,
    /// When (Unix seconds).
    pub saved_at: i64,
}

/// All of them, by model.
pub async fn list(conn: &mut PgConnection) -> Result<Vec<FrontPanel>, StoreError> {
    Ok(sqlx::query_as!(
        FrontPanel,
        r#"SELECT model_key, model, groups AS "groups: Json<serde_json::Value>", saved_by,
                  extract(epoch FROM saved_at)::BIGINT AS "saved_at!"
           FROM front_panels ORDER BY model_key"#
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Saves how a model is drawn, in place of what was there. `false` when it
/// is new and there are `max` already.
pub async fn save(
    conn: &mut PgConnection,
    (key, model): (&str, &str),
    groups: &serde_json::Value,
    by: &str,
    max: i64,
) -> Result<bool, StoreError> {
    let done = sqlx::query!(
        "INSERT INTO front_panels (model_key, model, groups, saved_by)
         SELECT $1, $2, $3, $4
         WHERE (SELECT count(*) FROM front_panels WHERE model_key <> $1) < $5
         ON CONFLICT (model_key) DO UPDATE
         SET model = EXCLUDED.model, groups = EXCLUDED.groups, saved_by = EXCLUDED.saved_by, saved_at = now()",
        key,
        model,
        groups,
        by,
        max
    )
    .execute(&mut *conn)
    .await?;
    Ok(done.rows_affected() > 0)
}

/// Goes back to Sentinel's own drawing. `false` when nothing was saved.
pub async fn delete(conn: &mut PgConnection, key: &str) -> Result<bool, StoreError> {
    let done = sqlx::query!("DELETE FROM front_panels WHERE model_key = $1", key)
        .execute(&mut *conn)
        .await?;
    Ok(done.rows_affected() > 0)
}
