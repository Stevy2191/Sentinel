//! Hosts that are down for so long that they are likely gone (migration
//! 0083). Developer notes: `v2/docs/dev/retired-hosts.md`.

use sqlx::{AssertSqlSafe, FromRow, PgConnection};

use crate::StoreError;
use crate::status::{PLACES, TIME};

/// A host that may be gone.
#[derive(Debug, Clone, FromRow)]
pub struct Retired {
    /// Host id.
    pub id: i64,
    /// Name.
    pub name: String,
    /// Primary address.
    pub address: Option<String>,
    /// DNS name.
    pub dns_name: Option<String>,
    /// Folder.
    pub folder_id: i64,
    /// Nearest site at or above that folder.
    pub site: Option<String>,
    /// Down since (RFC 3339).
    pub since: String,
    /// Seconds it was up before that, as far as is known; `None` if it never
    /// was.
    pub up_seconds: Option<i64>,
    /// Its services.
    pub services: i64,
}

/// Hosts that are down for `days` or longer, not counting planned
/// downtime; the longest first. Those that are paused, behind something
/// that is down, in downtime, no longer checked, or kept by someone during
/// this outage are left out.
pub async fn list(conn: &mut PgConnection, days: i64) -> Result<Vec<Retired>, StoreError> {
    // Only fixed text goes into the statement; values are bound.
    let sql = format!(
        "WITH {PLACES}, down AS (
            SELECT h.*, to_timestamp((cs.status->>'last_change')::bigint) AS since
            FROM hosts h JOIN check_status cs ON cs.host_id = h.id AND cs.service = ''
            WHERE h.state = 'enabled' AND h.check_mode NOT IN ('none', 'self')
              AND cs.state = 'DOWN' AND cs.state_type = 'hard'
              -- Sentinel itself may have been off.
              AND cs.last_check > now() - interval '2 days'
        )
        SELECT d.id, d.name, host(d.address) AS address, d.dns_name, d.folder_id, p.site,
               to_char(d.since AT TIME ZONE 'UTC', {TIME}) AS since,
               CASE WHEN EXISTS (SELECT 1 FROM state_changes c
                                 WHERE c.host_id = d.id AND c.service = '' AND c.state = 'UP') THEN
                   extract(epoch FROM d.since - greatest(d.created_at, (
                       SELECT max(b.closed_at) FROM problems b
                       WHERE b.host_id = d.id AND b.service = '' AND b.trigger = '' AND b.closed_at <= d.since
                   )))::bigint END AS up_seconds,
               (SELECT count(*) FROM services s WHERE s.host_id = d.id) AS services
        FROM down d JOIN places p ON p.id = d.folder_id
        WHERE (d.kept_at IS NULL OR d.kept_at < d.since)
          AND now() - d.since - coalesce((
                  SELECT sum(least(t.ends_at, now()) - greatest(t.starts_at, d.since))
                  FROM downtime_hosts t
                  WHERE t.host_id = d.id AND t.service = '' AND t.starts_at < now() AND t.ends_at > d.since
              ), interval '0') >= make_interval(days => $1::int)
          AND downtime_at(d.id, '', now()) IS NULL
          AND NOT host_cut_off(d.id)
        ORDER BY d.since, lower(d.name)"
    );
    Ok(sqlx::query_as(AssertSqlSafe(sql))
        .bind(days)
        // The folder that PLACES can be limited to.
        .bind(None::<i64>)
        .fetch_all(&mut *conn)
        .await?)
}

/// Keeps a host although it is down, until it has been up again.
pub async fn keep(conn: &mut PgConnection, host: i64) -> Result<(), StoreError> {
    sqlx::query!("UPDATE hosts SET kept_at = now() WHERE id = $1", host)
        .execute(&mut *conn)
        .await?;
    Ok(())
}
