//! Internet lines and other links of a site (migration 0076). Developer
//! notes: `v2/docs/dev/redundancy.md`.

use sqlx::PgConnection;

use crate::StoreError;

/// What people write down about a circuit.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CircuitFields {
    /// Name, one of a kind on its site.
    pub name: String,
    /// Who it is bought from.
    pub provider: String,
    /// Circuit or account number.
    pub reference: String,
    /// Where to call.
    pub phone: String,
    /// `primary` or `backup`.
    pub used_for: String,
    /// What was ordered toward the site (bits per second).
    pub down_bps: Option<i64>,
    /// And away from it, when that differs.
    pub up_bps: Option<i64>,
    /// The port it is plugged in.
    pub interface_id: Option<i64>,
    /// The site at the other end; `None` for the internet.
    pub leads_to: Option<i64>,
    /// Notes.
    pub notes: String,
}

/// The port of a circuit, as it is now.
#[derive(Debug, Clone, PartialEq)]
pub struct CircuitPort {
    /// The port.
    pub id: i64,
    /// Its name.
    pub name: String,
    /// Its device.
    pub host_id: i64,
    /// The name of that.
    pub host_name: String,
    /// And its folder.
    pub folder_id: i64,
    /// As in the interface table.
    pub admin_status: String,
    /// As in the interface table.
    pub oper_status: String,
    /// The device does not have it any more.
    pub gone: bool,
    /// Bits per second.
    pub speed_bps: Option<i64>,
    /// The device is up and answers over SNMP, so the rest is how it is now.
    pub known: bool,
    /// The device itself is down or cut off.
    pub host_down: bool,
    /// Bits per second in and out, when they were read in the last 15
    /// minutes.
    pub in_bps: Option<f64>,
    /// See `in_bps`.
    pub out_bps: Option<f64>,
}

/// A circuit.
#[derive(Debug, Clone, PartialEq)]
pub struct Circuit {
    /// Id.
    pub id: i64,
    /// Its site.
    pub folder_id: i64,
    /// What people wrote down.
    pub fields: CircuitFields,
    /// Its port.
    pub port: Option<CircuitPort>,
}

struct Row {
    id: i64,
    folder_id: i64,
    name: String,
    provider: String,
    reference: String,
    phone: String,
    used_for: String,
    down_bps: Option<i64>,
    up_bps: Option<i64>,
    interface_id: Option<i64>,
    leads_to: Option<i64>,
    notes: String,
    port_name: Option<String>,
    host_id: Option<i64>,
    host_name: Option<String>,
    host_folder_id: Option<i64>,
    admin_status: Option<String>,
    oper_status: Option<String>,
    gone: bool,
    speed_bps: Option<i64>,
    host_state: Option<String>,
    answers: Option<String>,
    in_bps: Option<f64>,
    out_bps: Option<f64>,
}

impl From<Row> for Circuit {
    fn from(r: Row) -> Self {
        let host_down = matches!(r.host_state.as_deref(), Some("DOWN" | "UNREACHABLE"));
        let known = !host_down && matches!(r.answers.as_deref(), Some("OK" | "WARNING"));
        let port = r
            .interface_id
            .zip(r.host_id)
            .zip(r.host_folder_id)
            .map(|((id, host_id), folder_id)| CircuitPort {
                id,
                name: r.port_name.unwrap_or_default(),
                host_id,
                host_name: r.host_name.unwrap_or_default(),
                folder_id,
                admin_status: r.admin_status.unwrap_or_default(),
                oper_status: r.oper_status.unwrap_or_default(),
                gone: r.gone,
                speed_bps: r.speed_bps,
                known,
                host_down,
                in_bps: r.in_bps.filter(|_| known),
                out_bps: r.out_bps.filter(|_| known),
            });
        Self {
            id: r.id,
            folder_id: r.folder_id,
            fields: CircuitFields {
                name: r.name,
                provider: r.provider,
                reference: r.reference,
                phone: r.phone,
                used_for: r.used_for,
                down_bps: r.down_bps,
                up_bps: r.up_bps,
                interface_id: r.interface_id,
                leads_to: r.leads_to,
                notes: r.notes,
            },
            port,
        }
    }
}

/// The circuits of a site, or of all of them, or one; the primary ones first.
pub async fn list(
    conn: &mut PgConnection,
    folder: Option<i64>,
    only: Option<i64>,
) -> Result<Vec<Circuit>, StoreError> {
    let rows = sqlx::query_as!(
        Row,
        r#"SELECT c.id, c.folder_id, c.name, c.provider, c.reference, c.phone, c.used_for, c.down_bps, c.up_bps,
                  c.interface_id, c.leads_to, c.notes,
                  i.name AS "port_name?", h.id AS "host_id?", h.name AS "host_name?", h.folder_id AS "host_folder_id?",
                  i.admin_status AS "admin_status?", i.oper_status AS "oper_status?",
                  coalesce(i.gone_at IS NOT NULL, false) AS "gone!", 
                  -- That of a VLAN or a tunnel means nothing.
                  CASE WHEN i.kind <> 'virtual' THEN i.speed_bps END AS speed_bps,
                  hs.state AS "host_state?",
                  (SELECT cs.state FROM services s
                   JOIN check_status cs ON cs.host_id = s.host_id AND cs.service = s.name
                   WHERE s.host_id = h.id AND s.kind = 'snmp' AND s.params ->> 'part' = 'answers'
                     AND s.state = 'enabled' LIMIT 1) AS answers,
                  (SELECT v.value FROM device_values v WHERE v.host_id = h.id AND v.metric = 'port.in'
                     AND v.instance = i.id::TEXT AND v.at > now() - INTERVAL '15 minutes') AS in_bps,
                  (SELECT v.value FROM device_values v WHERE v.host_id = h.id AND v.metric = 'port.out'
                     AND v.instance = i.id::TEXT AND v.at > now() - INTERVAL '15 minutes') AS out_bps
           FROM circuits c
           LEFT JOIN interfaces i ON i.id = c.interface_id
           LEFT JOIN hosts h ON h.id = i.host_id
           LEFT JOIN check_status hs ON hs.host_id = h.id AND hs.service = ''
           WHERE ($1::BIGINT IS NULL OR c.folder_id = $1) AND ($2::BIGINT IS NULL OR c.id = $2)
           ORDER BY c.used_for = 'backup', lower(c.name)"#,
        folder,
        only
    )
    .fetch_all(&mut *conn)
    .await?;
    Ok(rows.into_iter().map(Circuit::from).collect())
}

/// A circuit to choose from a list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    /// Id.
    pub id: i64,
    /// Name.
    pub name: String,
    /// Its site.
    pub site: String,
    /// The device it is plugged into.
    pub host_id: Option<i64>,
    /// That device's folder.
    pub host_folder_id: Option<i64>,
}

/// The circuits of these sites (all when `None`), by site and name.
pub async fn choices(conn: &mut PgConnection, folders: Option<&[i64]>) -> Result<Vec<Choice>, StoreError> {
    Ok(sqlx::query_as!(
        Choice,
        r#"SELECT c.id, c.name, f.name AS site, h.id AS "host_id?", h.folder_id AS "host_folder_id?"
           FROM circuits c JOIN folders f ON f.id = c.folder_id
           LEFT JOIN interfaces i ON i.id = c.interface_id
           LEFT JOIN hosts h ON h.id = i.host_id
           WHERE $1::BIGINT[] IS NULL OR c.folder_id = ANY($1)
           ORDER BY lower(f.name), lower(c.name)"#,
        folders
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// The site of a circuit; it stays as it is until the transaction ends.
pub async fn site(conn: &mut PgConnection, id: i64) -> Result<Option<i64>, StoreError> {
    Ok(
        sqlx::query_scalar!("SELECT folder_id FROM circuits WHERE id = $1 FOR UPDATE", id)
            .fetch_optional(&mut *conn)
            .await?,
    )
}

/// Adds one. `None` when the site has `max` already.
pub async fn insert(
    conn: &mut PgConnection,
    folder: i64,
    f: &CircuitFields,
    max: i64,
) -> Result<Option<i64>, StoreError> {
    Ok(sqlx::query_scalar!(
        "INSERT INTO circuits (folder_id, name, provider, reference, phone, used_for, down_bps, up_bps,
                               interface_id, notes, leads_to)
         SELECT $1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11
         WHERE (SELECT count(*) FROM circuits WHERE folder_id = $1) < $12
         RETURNING id",
        folder,
        f.name,
        f.provider,
        f.reference,
        f.phone,
        f.used_for,
        f.down_bps,
        f.up_bps,
        f.interface_id,
        f.notes,
        f.leads_to,
        max
    )
    .fetch_optional(&mut *conn)
    .await?)
}

/// Changes one.
pub async fn update(conn: &mut PgConnection, id: i64, f: &CircuitFields) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE circuits SET name = $2, provider = $3, reference = $4, phone = $5, used_for = $6, down_bps = $7,
                up_bps = $8, interface_id = $9, notes = $10, leads_to = $11, updated_at = now()
         WHERE id = $1",
        id,
        f.name,
        f.provider,
        f.reference,
        f.phone,
        f.used_for,
        f.down_bps,
        f.up_bps,
        f.interface_id,
        f.notes,
        f.leads_to
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Deletes one.
pub async fn delete(conn: &mut PgConnection, id: i64) -> Result<(), StoreError> {
    sqlx::query!("DELETE FROM circuits WHERE id = $1", id)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// The host of a port, and the folder of that.
pub async fn port_host(conn: &mut PgConnection, port: i64) -> Result<Option<(i64, i64)>, StoreError> {
    let row = sqlx::query!(
        "SELECT h.id, h.folder_id FROM interfaces i JOIN hosts h ON h.id = i.host_id WHERE i.id = $1",
        port
    )
    .fetch_optional(&mut *conn)
    .await?;
    Ok(row.map(|r| (r.id, r.folder_id)))
}
