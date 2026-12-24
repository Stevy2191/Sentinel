//! What is known of devices from reading them over SNMP (migration 0066).
//! Developer notes: `v2/docs/dev/devices.md`.

use sqlx::PgConnection;

use crate::StoreError;

/// The credential a device accepted last.
pub async fn credential(conn: &mut PgConnection, host: i64) -> Result<Option<i64>, StoreError> {
    Ok(
        sqlx::query_scalar!("SELECT credential_id FROM snmp_devices WHERE host_id = $1", host)
            .fetch_optional(&mut *conn)
            .await?
            .flatten(),
    )
}

/// Notes the credential a device accepted. Nothing when either is gone.
pub async fn answered(conn: &mut PgConnection, host: i64, credential: i64) -> Result<(), StoreError> {
    sqlx::query!(
        "INSERT INTO snmp_devices (host_id, credential_id)
         SELECT h.id, c.id FROM hosts h, credentials c WHERE h.id = $1 AND c.id = $2
         ON CONFLICT (host_id) DO UPDATE SET credential_id = EXCLUDED.credential_id, answered_at = now()",
        host,
        credential
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}
