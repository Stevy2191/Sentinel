//! Wall jacks: which switch port is patched to which jack in which room
//! (phase 4, F2). Developer notes: `v2/docs/dev/wall-jacks.md`.

use sqlx::PgConnection;

use crate::StoreError;

/// A jack and the port it is patched to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Jack {
    /// The switch.
    pub host_id: i64,
    /// Its name.
    pub host: String,
    /// Its folder.
    pub folder_id: i64,
    /// The port.
    pub port_id: i64,
    /// Its name.
    pub port: String,
    /// The room, as people call it.
    pub room: String,
    /// What is written on the jack.
    pub jack: String,
}

/// All of them.
pub async fn list(conn: &mut PgConnection) -> Result<Vec<Jack>, StoreError> {
    Ok(sqlx::query_as!(
        Jack,
        "SELECT h.id AS host_id, h.name AS host, h.folder_id, i.id AS port_id, i.name AS port, j.room, j.jack
         FROM wall_jacks j JOIN interfaces i ON i.id = j.interface_id JOIN hosts h ON h.id = i.host_id
         ORDER BY lower(h.name), h.id, i.if_index NULLS LAST, i.id"
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Port, room and jack of these ports.
pub async fn of_ports(
    conn: &mut PgConnection,
    ports: &[i64],
) -> Result<Vec<(i64, String, String)>, StoreError> {
    Ok(sqlx::query!(
        "SELECT interface_id, room, jack FROM wall_jacks WHERE interface_id = ANY($1)",
        ports
    )
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .map(|r| (r.interface_id, r.room, r.jack))
    .collect())
}

/// Jacks whose label or room has the text in it, those that are exactly it
/// first. `pattern` is for `LIKE`, in small letters. `folders`: only on
/// switches in these.
pub async fn find(
    conn: &mut PgConnection,
    pattern: &str,
    folders: Option<&[i64]>,
    limit: i64,
) -> Result<Vec<Jack>, StoreError> {
    Ok(sqlx::query_as!(
        Jack,
        "SELECT h.id AS host_id, h.name AS host, h.folder_id, i.id AS port_id, i.name AS port, j.room, j.jack
         FROM wall_jacks j JOIN interfaces i ON i.id = j.interface_id JOIN hosts h ON h.id = i.host_id
         WHERE ($2::BIGINT[] IS NULL OR h.folder_id = ANY($2))
           AND (lower(j.jack) LIKE '%' || $1 || '%' OR lower(j.room || ' ' || j.jack) LIKE '%' || $1 || '%')
         ORDER BY lower(j.jack) LIKE $1 DESC, lower(j.room) LIKE $1 DESC, lower(j.room), lower(j.jack), i.id
         LIMIT $3",
        pattern,
        folders,
        limit
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// The stations that are on these ports now.
pub async fn stations_on(conn: &mut PgConnection, ports: &[i64]) -> Result<Vec<(i64, String)>, StoreError> {
    Ok(sqlx::query!(
        r#"SELECT DISTINCT interface_id, mac::TEXT AS "mac!" FROM mac_stays
           WHERE interface_id = ANY($1) AND until IS NULL ORDER BY 1, 2"#,
        ports
    )
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .map(|r| (r.interface_id, r.mac))
    .collect())
}

/// A port that a cable can go into.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Port {
    /// Its id.
    pub id: i64,
    /// Its device.
    pub host_id: i64,
    /// Its name.
    pub name: String,
    /// `ifDescr`.
    pub long_name: String,
}

/// The ports of all devices that are there now.
pub async fn ports(conn: &mut PgConnection) -> Result<Vec<Port>, StoreError> {
    Ok(sqlx::query_as!(
        Port,
        "SELECT id, host_id, name, long_name FROM interfaces
         WHERE kind = 'physical' AND gone_at IS NULL ORDER BY host_id, if_index"
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Writes down the jacks of these ports: port, room and jack.
pub async fn save(conn: &mut PgConnection, all: &[(i64, String, String)]) -> Result<(), StoreError> {
    let ports: Vec<i64> = all.iter().map(|j| j.0).collect();
    let rooms: Vec<String> = all.iter().map(|j| j.1.clone()).collect();
    let jacks: Vec<String> = all.iter().map(|j| j.2.clone()).collect();
    sqlx::query!(
        "INSERT INTO wall_jacks (interface_id, room, jack)
         SELECT * FROM unnest($1::BIGINT[], $2::TEXT[], $3::TEXT[])
         ON CONFLICT (interface_id) DO UPDATE SET room = EXCLUDED.room, jack = EXCLUDED.jack, updated_at = now()",
        &ports,
        &rooms,
        &jacks
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Forgets the jacks of these ports.
pub async fn forget(conn: &mut PgConnection, ports: &[i64]) -> Result<(), StoreError> {
    sqlx::query!("DELETE FROM wall_jacks WHERE interface_id = ANY($1)", ports)
        .execute(&mut *conn)
        .await?;
    Ok(())
}
