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
