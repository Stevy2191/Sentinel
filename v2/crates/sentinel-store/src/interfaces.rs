//! Ports of devices (migration 0067). A port keeps its id when its number
//! changes. Which port is which is decided in `sentinel_server::devices::ports`;
//! this module only keeps it. Developer notes: `v2/docs/dev/devices.md`.

use sqlx::PgConnection;

use crate::StoreError;

/// What a port is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Kind {
    /// It has a connector.
    Physical,
    /// Several ports that work as one.
    Bundle,
    /// Something inside the device: a VLAN, a tunnel.
    #[default]
    Virtual,
}

impl Kind {
    /// As it is stored.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Physical => "physical",
            Self::Bundle => "bundle",
            Self::Virtual => "virtual",
        }
    }

    fn parse(s: &str) -> Self {
        match s {
            "physical" => Self::Physical,
            "bundle" => Self::Bundle,
            _ => Self::Virtual,
        }
    }
}

/// What a device says about a port.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Seen {
    /// What it is recognized by: its name, unique on the device.
    pub key: String,
    /// ifName.
    pub name: String,
    /// ifDescr.
    pub long_name: String,
    /// ifAlias: what people wrote on the device.
    pub description: String,
    /// MAC address, `02:00:00:00:00:01`.
    pub mac: Option<String>,
    /// Its number now.
    pub if_index: i64,
    /// IANAifType.
    pub if_type: Option<i32>,
    /// Bits per second.
    pub speed_bps: Option<i64>,
    /// `up`, `down`, `testing` or `unknown`.
    pub admin_status: String,
    /// `up`, `down`, `testing`, `unknown`, `dormant`, `not_present` or
    /// `lower_layer_down`.
    pub oper_status: String,
    /// What it is.
    pub kind: Kind,
    /// `half` or `full`.
    pub duplex: Option<String>,
    /// The VLAN of what comes in without a tag.
    pub vlan: Option<i32>,
    /// Those it carries with a tag, as in `10,20-30`.
    pub tagged_vlans: String,
}

/// A port as it is kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Interface {
    /// Id: never changes.
    pub id: i64,
    /// What the device said last. The number is 0 when it is gone.
    pub seen: Seen,
    /// The device does not have it any more.
    pub gone: bool,
}

/// The ports of a host, those that are gone too, by number and then name.
pub async fn list(conn: &mut PgConnection, host: i64) -> Result<Vec<Interface>, StoreError> {
    Ok(sqlx::query!(
        r#"SELECT id, key, name, long_name, description, mac::TEXT AS mac, if_index, if_type, speed_bps,
                  admin_status, oper_status, kind, duplex, vlan, tagged_vlans
           FROM interfaces WHERE host_id = $1 ORDER BY if_index NULLS LAST, key"#,
        host
    )
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .map(|r| Interface {
        id: r.id,
        gone: r.if_index.is_none(),
        seen: Seen {
            key: r.key,
            name: r.name,
            long_name: r.long_name,
            description: r.description,
            mac: r.mac,
            if_index: r.if_index.unwrap_or_default(),
            if_type: r.if_type,
            speed_bps: r.speed_bps,
            admin_status: r.admin_status,
            oper_status: r.oper_status,
            kind: Kind::parse(&r.kind),
            duplex: r.duplex,
            vlan: r.vlan,
            tagged_vlans: r.tagged_vlans,
        },
    })
    .collect())
}

/// Takes the numbers from ports that lost theirs: they are gone, or get
/// another one next. Before any [`add`] or [`change`], as two ports cannot
/// have the same number even for a moment.
pub async fn release(conn: &mut PgConnection, ids: &[i64], at: i64) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE interface_numbers SET until = greatest(to_timestamp($2::BIGINT), since + INTERVAL '1 second')
         WHERE interface_id = ANY($1) AND until IS NULL",
        ids,
        at
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!(
        "UPDATE interfaces SET if_index = NULL, gone_at = coalesce(gone_at, to_timestamp($2::BIGINT))
         WHERE id = ANY($1)",
        ids,
        at
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Adds a port; returns its id.
pub async fn add(conn: &mut PgConnection, host: i64, s: &Seen, at: i64) -> Result<i64, StoreError> {
    let id = sqlx::query_scalar!(
        "INSERT INTO interfaces (host_id, key, name, long_name, description, mac, if_index, if_type, speed_bps,
                                 admin_status, oper_status, first_seen, kind, duplex, vlan, tagged_vlans)
         VALUES ($1, $2, $3, $4, $5, $6::TEXT::MACADDR, $7, $8, $9, $10, $11,
                 to_timestamp($12::BIGINT), $13, $14, $15, $16)
         RETURNING id",
        host,
        s.key,
        s.name,
        s.long_name,
        s.description,
        s.mac,
        s.if_index,
        s.if_type,
        s.speed_bps,
        s.admin_status,
        s.oper_status,
        at,
        s.kind.as_str(),
        s.duplex,
        s.vlan,
        s.tagged_vlans
    )
    .fetch_one(&mut *conn)
    .await?;
    number(conn, id, s.if_index, at).await?;
    Ok(id)
}

/// Writes what changed about a port. `numbered`: it got a number after
/// [`release`].
pub async fn change(
    conn: &mut PgConnection,
    id: i64,
    s: &Seen,
    numbered: bool,
    at: i64,
) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE interfaces SET key = $2, name = $3, long_name = $4, description = $5, mac = $6::TEXT::MACADDR,
                if_index = $7, if_type = $8, speed_bps = $9, admin_status = $10, oper_status = $11, gone_at = NULL,
                kind = $12, duplex = $13, vlan = $14, tagged_vlans = $15
         WHERE id = $1",
        id,
        s.key,
        s.name,
        s.long_name,
        s.description,
        s.mac,
        s.if_index,
        s.if_type,
        s.speed_bps,
        s.admin_status,
        s.oper_status,
        s.kind.as_str(),
        s.duplex,
        s.vlan,
        s.tagged_vlans
    )
    .execute(&mut *conn)
    .await?;
    if numbered {
        number(conn, id, s.if_index, at).await?;
    }
    Ok(())
}

/// Writes how a port is, and nothing else about it.
pub async fn status(conn: &mut PgConnection, id: i64, s: &Seen) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE interfaces SET admin_status = $2, oper_status = $3, speed_bps = $4 WHERE id = $1",
        id,
        s.admin_status,
        s.oper_status,
        s.speed_bps
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

async fn number(conn: &mut PgConnection, id: i64, if_index: i64, at: i64) -> Result<(), StoreError> {
    sqlx::query!(
        "INSERT INTO interface_numbers (interface_id, if_index, since)
         SELECT $1, $2, greatest(to_timestamp($3::BIGINT), max(until))
         FROM interface_numbers WHERE interface_id = $1",
        id,
        if_index,
        at
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// The port that had this number at a time (Unix seconds): flows and traps
/// say only the number.
pub async fn at_number(
    conn: &mut PgConnection,
    host: i64,
    if_index: i64,
    at: i64,
) -> Result<Option<i64>, StoreError> {
    Ok(sqlx::query_scalar!(
        "SELECT n.interface_id FROM interface_numbers n JOIN interfaces i ON i.id = n.interface_id
         WHERE i.host_id = $1 AND n.if_index = $2 AND n.since <= to_timestamp($3::BIGINT)
           AND (n.until IS NULL OR n.until > to_timestamp($3::BIGINT))
         ORDER BY n.since DESC LIMIT 1",
        host,
        if_index,
        at
    )
    .fetch_optional(&mut *conn)
    .await?)
}
