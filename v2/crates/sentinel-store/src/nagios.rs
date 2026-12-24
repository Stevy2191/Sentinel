//! What came from Nagios (`nagios_links`), and what an import looks at.

use sqlx::PgConnection;

use crate::StoreError;

/// A host already here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnownHost {
    /// Id.
    pub id: i64,
    /// Name.
    pub name: String,
    /// Primary address, without a prefix.
    pub address: Option<String>,
    /// Folder.
    pub folder_id: i64,
}

/// Every host.
pub async fn hosts(conn: &mut PgConnection) -> Result<Vec<KnownHost>, StoreError> {
    Ok(sqlx::query_as!(
        KnownHost,
        "SELECT id, name, host(address) AS address, folder_id FROM hosts ORDER BY id"
    )
    .fetch_all(conn)
    .await?)
}

/// A service already here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnownService {
    /// Id.
    pub id: i64,
    /// Its host.
    pub host_id: i64,
    /// Name.
    pub name: String,
}

/// Every service.
pub async fn services(conn: &mut PgConnection) -> Result<Vec<KnownService>, StoreError> {
    Ok(
        sqlx::query_as!(KnownService, "SELECT id, host_id, name FROM services ORDER BY id")
            .fetch_all(conn)
            .await?,
    )
}

/// Someone with an account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Person {
    /// Id.
    pub id: i64,
    /// Sign-in name.
    pub username: String,
    /// Name shown.
    pub display_name: String,
    /// Email.
    pub email: Option<String>,
}

/// Everyone with an account, by name.
pub async fn people(conn: &mut PgConnection) -> Result<Vec<Person>, StoreError> {
    Ok(sqlx::query_as!(
        Person,
        "SELECT id, username, display_name, email FROM users ORDER BY lower(display_name), id"
    )
    .fetch_all(conn)
    .await?)
}

/// Holds off changes and deletes of these until the transaction ends.
pub async fn hold(conn: &mut PgConnection, hosts: &[i64], services: &[i64]) -> Result<(), StoreError> {
    sqlx::query!(
        "SELECT id FROM hosts WHERE id = ANY($1) ORDER BY id FOR KEY SHARE",
        hosts
    )
    .fetch_all(&mut *conn)
    .await?;
    sqlx::query!(
        "SELECT id FROM services WHERE id = ANY($1) ORDER BY id FOR KEY SHARE",
        services
    )
    .fetch_all(&mut *conn)
    .await?;
    Ok(())
}

/// Remembers what a host or service was called in Nagios. A name that is
/// there already now means this one.
pub async fn link(
    conn: &mut PgConnection,
    nagios: (&str, Option<&str>),
    host: i64,
    service: Option<i64>,
) -> Result<(), StoreError> {
    sqlx::query!(
        "INSERT INTO nagios_links (nagios_host, nagios_service, host_id, service_id)
         VALUES ($1, $2, $3, $4)
         ON CONFLICT ON CONSTRAINT nagios_links_name
         DO UPDATE SET host_id = excluded.host_id, service_id = excluded.service_id, imported_at = now()",
        nagios.0,
        nagios.1,
        host,
        service
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// Something Sentinel checks, with the name it has in Nagios.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Watched {
    /// Host.
    pub host_id: i64,
    /// Its name.
    pub host: String,
    /// Service; `None` for the host's own check.
    pub service_id: Option<i64>,
    /// Its name.
    pub service: Option<String>,
    /// What Nagios calls the host.
    pub nagios_host: String,
    /// What Nagios calls the service.
    pub nagios_service: Option<String>,
    /// In Sentinel since (Unix seconds).
    pub since: i64,
}

/// Everything Sentinel checks. What did not come from Nagios has its own
/// name as the Nagios one.
pub async fn watched(conn: &mut PgConnection) -> Result<Vec<Watched>, StoreError> {
    Ok(sqlx::query_as!(
        Watched,
        r#"SELECT h.id AS "host_id!", h.name AS "host!", NULL::bigint AS service_id, NULL::text AS service,
                  coalesce(l.nagios_host, h.name) AS "nagios_host!", NULL::text AS nagios_service,
                  extract(epoch FROM h.created_at)::bigint AS "since!"
           FROM hosts h LEFT JOIN nagios_links l ON l.host_id = h.id AND l.service_id IS NULL
           WHERE h.check_mode NOT IN ('none', 'self')
           UNION ALL
           SELECT h.id, h.name, s.id, s.name, coalesce(l.nagios_host, h.name), coalesce(l.nagios_service, s.name),
                  extract(epoch FROM s.created_at)::bigint
           FROM services s JOIN hosts h ON h.id = s.host_id
           LEFT JOIN nagios_links l ON l.service_id = s.id
           WHERE s.kind <> 'self'"#
    )
    .fetch_all(conn)
    .await?)
}

/// A problem of a check itself (not of a trigger). Times are Unix seconds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trouble {
    /// Problem.
    pub id: i64,
    /// Host.
    pub host_id: i64,
    /// Service name; empty for the host.
    pub service: String,
    /// Severity shown.
    pub severity: String,
    /// What the check said.
    pub output: String,
    /// From.
    pub from: i64,
    /// Until.
    pub to: Option<i64>,
    /// People were told.
    pub told: bool,
    /// It was in downtime.
    pub downtime: bool,
}

/// Problems between two times (Unix seconds).
pub async fn troubles(conn: &mut PgConnection, from: i64, to: i64) -> Result<Vec<Trouble>, StoreError> {
    Ok(sqlx::query_as!(
        Trouble,
        r#"SELECT id, host_id, service, shown_severity AS "severity!", output,
                  extract(epoch FROM opened_at)::bigint AS "from!",
                  extract(epoch FROM closed_at)::bigint AS "to",
                  announced AS told, downtime_id IS NOT NULL AS "downtime!"
           FROM problems
           WHERE trigger = '' AND opened_at <= to_timestamp($2::bigint)
             AND (closed_at IS NULL OR closed_at >= to_timestamp($1::bigint))
           ORDER BY opened_at, id"#,
        from,
        to
    )
    .fetch_all(conn)
    .await?)
}

/// Times hosts were paused: (host, from, until), Unix seconds.
pub async fn pauses(
    conn: &mut PgConnection,
    from: i64,
    to: i64,
) -> Result<Vec<(i64, i64, Option<i64>)>, StoreError> {
    Ok(sqlx::query!(
        r#"SELECT host_id, extract(epoch FROM started_at)::bigint AS "from!",
                  extract(epoch FROM ended_at)::bigint AS "to"
           FROM host_pauses
           WHERE started_at <= to_timestamp($2::bigint) AND (ended_at IS NULL OR ended_at >= to_timestamp($1::bigint))"#,
        from,
        to
    )
    .fetch_all(conn)
    .await?
    .into_iter()
    .map(|r| (r.host_id, r.from, r.to))
    .collect())
}
