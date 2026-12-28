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

/// What was read of a device last.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SnmpDevice {
    /// The credential it accepts, and its name.
    pub credential: Option<(i64, String)>,
    /// Its profile.
    pub profile: Option<String>,
    /// `sysObjectID`.
    pub object_id: Option<String>,
    /// `sysDescr`.
    pub description: Option<String>,
    /// When it started (Unix seconds).
    pub booted_at: Option<i64>,
    /// When it was looked at (Unix seconds).
    pub looked_at: Option<i64>,
}

/// What is known of a device, if it was ever read.
pub async fn get(conn: &mut PgConnection, host: i64) -> Result<Option<SnmpDevice>, StoreError> {
    let row = sqlx::query!(
        r#"SELECT c.id AS "credential_id?", c.name AS "credential?", d.profile, d.object_id, d.description,
                  extract(epoch FROM d.booted_at)::BIGINT AS booted_at,
                  extract(epoch FROM d.looked_at)::BIGINT AS looked_at
           FROM snmp_devices d LEFT JOIN credentials c ON c.id = d.credential_id WHERE d.host_id = $1"#,
        host
    )
    .fetch_optional(&mut *conn)
    .await?;
    Ok(row.map(|r| SnmpDevice {
        credential: r.credential_id.zip(r.credential),
        profile: r.profile,
        object_id: r.object_id,
        description: r.description,
        booted_at: r.booted_at,
        looked_at: r.looked_at,
    }))
}

/// Keeps what a look at a device found (not the credential). Nothing when
/// the host is gone.
pub async fn looked(conn: &mut PgConnection, host: i64, d: &SnmpDevice) -> Result<(), StoreError> {
    sqlx::query!(
        "INSERT INTO snmp_devices AS d (host_id, profile, object_id, description, booted_at, looked_at)
         SELECT id, $2, $3, $4, to_timestamp($5::BIGINT), to_timestamp($6::BIGINT) FROM hosts WHERE id = $1
         ON CONFLICT (host_id) DO UPDATE
         SET profile = EXCLUDED.profile, object_id = EXCLUDED.object_id, description = EXCLUDED.description,
             booted_at = coalesce(d.booted_at, EXCLUDED.booted_at), looked_at = EXCLUDED.looked_at",
        host,
        d.profile,
        d.object_id,
        d.description,
        d.booted_at,
        d.looked_at
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// How long a device has been up, as it was seen last.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Uptime {
    /// Hundredths of a second, going around at 2^32.
    pub ticks: i64,
    /// `system` or `agent`: whose uptime it is.
    pub of: String,
    /// When (Unix seconds).
    pub seen_at: i64,
    /// When it started.
    pub booted_at: i64,
    /// The last restart that was noticed.
    pub restarted_at: Option<i64>,
    /// How long it had been up before that (seconds).
    pub up_before: Option<i64>,
}

/// The uptime that was written down last.
pub async fn uptime(conn: &mut PgConnection, host: i64) -> Result<Option<Uptime>, StoreError> {
    Ok(sqlx::query_as!(
        Uptime,
        r#"SELECT uptime AS "ticks!", uptime_of AS "of!", extract(epoch FROM seen_at)::BIGINT AS "seen_at!",
                  extract(epoch FROM coalesce(booted_at, seen_at))::BIGINT AS "booted_at!",
                  extract(epoch FROM restarted_at)::BIGINT AS restarted_at, up_before
           FROM snmp_devices WHERE host_id = $1 AND uptime IS NOT NULL"#,
        host
    )
    .fetch_optional(&mut *conn)
    .await?)
}

/// Writes the uptime down. Nothing when the host is gone.
pub async fn set_uptime(conn: &mut PgConnection, host: i64, u: &Uptime) -> Result<(), StoreError> {
    sqlx::query!(
        "INSERT INTO snmp_devices (host_id, uptime, uptime_of, seen_at, booted_at, restarted_at, up_before)
         SELECT id, $2, $3, to_timestamp($4::BIGINT), to_timestamp($5::BIGINT), to_timestamp($6::BIGINT), $7
         FROM hosts WHERE id = $1
         ON CONFLICT (host_id) DO UPDATE
         SET uptime = EXCLUDED.uptime, uptime_of = EXCLUDED.uptime_of, seen_at = EXCLUDED.seen_at,
             booted_at = EXCLUDED.booted_at, restarted_at = EXCLUDED.restarted_at, up_before = EXCLUDED.up_before",
        host,
        u.ticks,
        u.of,
        u.seen_at,
        u.booted_at,
        u.restarted_at,
        u.up_before
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}
