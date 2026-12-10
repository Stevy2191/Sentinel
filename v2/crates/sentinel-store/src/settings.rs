//! Queries for the `settings` key/value table. Which keys exist, their
//! defaults and how they are validated live in the server's settings
//! registry; this module only stores JSON values.

use serde_json::Value;

use crate::{Store, StoreError};

impl Store {
    /// The stored value for `key`, or `None` if it was never set.
    pub async fn setting(&self, key: &str) -> Result<Option<Value>, StoreError> {
        let v = sqlx::query_scalar!(
            r#"SELECT value AS "value: Value" FROM settings WHERE key = $1"#,
            key
        )
        .fetch_optional(self.pool())
        .await?;
        Ok(v)
    }

    /// Stores `value` only if `key` has no value yet ("env seeds once, the
    /// stored value wins"). Returns whether it was stored.
    pub async fn seed_setting(&self, key: &str, value: &Value, by: &str) -> Result<bool, StoreError> {
        let res = sqlx::query!(
            "INSERT INTO settings (key, value, updated_by) VALUES ($1, $2, $3)
             ON CONFLICT (key) DO NOTHING",
            key,
            value,
            by
        )
        .execute(self.pool())
        .await?;
        Ok(res.rows_affected() == 1)
    }

    /// Stores `value` for `key`, replacing any earlier value.
    pub async fn set_setting(&self, key: &str, value: &Value, by: &str) -> Result<(), StoreError> {
        sqlx::query!(
            "INSERT INTO settings (key, value, updated_by) VALUES ($1, $2, $3)
             ON CONFLICT (key) DO UPDATE
             SET value = EXCLUDED.value, updated_by = EXCLUDED.updated_by, updated_at = now()",
            key,
            value,
            by
        )
        .execute(self.pool())
        .await?;
        Ok(())
    }

    /// Removes the stored value, so the setting falls back to its default.
    pub async fn clear_setting(&self, key: &str) -> Result<bool, StoreError> {
        let res = sqlx::query!("DELETE FROM settings WHERE key = $1", key)
            .execute(self.pool())
            .await?;
        Ok(res.rows_affected() == 1)
    }
}
