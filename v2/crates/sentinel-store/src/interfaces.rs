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
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Interface {
    /// Id: never changes.
    pub id: i64,
    /// What the device said last. The number is 0 when it is gone.
    pub seen: Seen,
    /// The device does not have it any more.
    pub gone: bool,
    /// The bundle it is part of.
    pub bundle_id: Option<i64>,
    /// Since when it is down (Unix seconds).
    pub down_since: Option<i64>,
    /// `uplink`, `network_link`, `wan`, `server`, `access_point`, `phone`,
    /// `access` or `unused`.
    pub role: String,
    /// Why, in words.
    pub role_reason: String,
    /// A person chose the role.
    pub role_set: bool,
    /// The speed it has when nothing is wrong.
    pub usual_speed_bps: Option<i64>,
}

/// The ports of a host, those that are gone too, by number and then name.
pub async fn list(conn: &mut PgConnection, host: i64) -> Result<Vec<Interface>, StoreError> {
    Ok(sqlx::query!(
        r#"SELECT id, key, name, long_name, description, mac::TEXT AS mac, if_index, if_type, speed_bps,
                  admin_status, oper_status, kind, duplex, vlan, tagged_vlans, bundle_id,
                  extract(epoch FROM down_since)::BIGINT AS down_since, role, role_reason, role_set,
                  usual_speed_bps
           FROM interfaces WHERE host_id = $1 ORDER BY if_index NULLS LAST, key"#,
        host
    )
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .map(|r| Interface {
        id: r.id,
        gone: r.if_index.is_none(),
        bundle_id: r.bundle_id,
        down_since: r.down_since,
        role: r.role,
        role_reason: r.role_reason,
        role_set: r.role_set,
        usual_speed_bps: r.usual_speed_bps,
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
                                 admin_status, oper_status, first_seen, kind, duplex, vlan, tagged_vlans,
                                 down_since)
         VALUES ($1, $2, $3, $4, $5, $6::TEXT::MACADDR, $7, $8, $9, $10, $11,
                 to_timestamp($12::BIGINT), $13, $14, $15, $16,
                 CASE WHEN $11 IN ('up', 'unknown') THEN NULL ELSE to_timestamp($12::BIGINT) END)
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
                kind = $12, duplex = $13, vlan = $14, tagged_vlans = $15,
                down_since = CASE WHEN $11 IN ('up', 'unknown') THEN NULL
                                  ELSE coalesce(down_since, to_timestamp($16::BIGINT)) END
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
        s.tagged_vlans,
        at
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
        "UPDATE interfaces SET admin_status = $2, oper_status = $3, speed_bps = $4,
                down_since = CASE WHEN $3 IN ('up', 'unknown') THEN NULL ELSE coalesce(down_since, now()) END
         WHERE id = $1",
        id,
        s.admin_status,
        s.oper_status,
        s.speed_bps
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Since when ports are down that were down when they were first seen, for
/// a device that says so.
pub async fn were_down(conn: &mut PgConnection, ports: &[(i64, i64)], at: i64) -> Result<(), StoreError> {
    let (ids, since): (Vec<i64>, Vec<i64>) = ports.iter().copied().unzip();
    sqlx::query!(
        "UPDATE interfaces i SET down_since = to_timestamp(p.since)
         FROM unnest($1::BIGINT[], $2::BIGINT[]) AS p (id, since)
         WHERE i.id = p.id AND i.first_seen = to_timestamp($3::BIGINT) AND i.down_since > to_timestamp(p.since)",
        &ids,
        &since,
        at
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// What was found out about a port from what is around it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    /// The port.
    pub id: i64,
    /// The bundle it is part of.
    pub bundle_id: Option<i64>,
    /// What it is for.
    pub role: &'static str,
    /// Why.
    pub reason: String,
}

/// Writes these down. A role that a person chose stays.
pub async fn place(conn: &mut PgConnection, ports: &[Place]) -> Result<(), StoreError> {
    for p in ports {
        sqlx::query!(
            "UPDATE interfaces SET bundle_id = $2, role = CASE WHEN role_set THEN role ELSE $3 END,
                    role_reason = CASE WHEN role_set THEN role_reason ELSE left($4, 500) END
             WHERE id = $1",
            p.id,
            p.bundle_id,
            p.role,
            p.reason
        )
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

/// Writes down the ports that the default route goes out of. Nothing is
/// written while they stay the same.
pub async fn set_default_route(conn: &mut PgConnection, host: i64, ports: &[i64]) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE interfaces SET default_route = id = ANY($2)
         WHERE host_id = $1 AND default_route <> (id = ANY($2))",
        host,
        ports
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// A person says what a port is for, or (`None`) leaves it to Sentinel
/// again, which finds out at the next look at all ports.
pub async fn set_role(conn: &mut PgConnection, id: i64, role: Option<&str>) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE interfaces SET role = coalesce($2, 'access'), role_set = $2 IS NOT NULL, role_reason = ''
         WHERE id = $1",
        id,
        role as Option<&str>
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Learns how fast the ports of a host usually are. More than that is the
/// new normal at once, less only after a week.
pub async fn learn_speeds(conn: &mut PgConnection, host: i64) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE interfaces
         SET usual_speed_bps = CASE WHEN usual_speed_bps IS NULL OR speed_bps > usual_speed_bps
                                      OR slow_since < now() - INTERVAL '7 days'
                                    THEN speed_bps ELSE usual_speed_bps END,
             slow_since = CASE WHEN speed_bps < usual_speed_bps
                                AND (slow_since IS NULL OR slow_since >= now() - INTERVAL '7 days')
                               THEN coalesce(slow_since, now()) END
         WHERE host_id = $1 AND kind = 'physical' AND oper_status = 'up' AND speed_bps > 0
           AND (speed_bps IS DISTINCT FROM usual_speed_bps OR slow_since IS NOT NULL)",
        host
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// A person wants a check of a port, or does not.
pub async fn set_watch(conn: &mut PgConnection, host: i64, id: i64, watch: bool) -> Result<bool, StoreError> {
    let done = sqlx::query!(
        "UPDATE interfaces SET watch = $3 WHERE id = $2 AND host_id = $1",
        host,
        id,
        watch
    )
    .execute(&mut *conn)
    .await?;
    Ok(done.rows_affected() > 0)
}

/// Ports with one of these roles that have no check, unless a person did
/// not want one. A port of a bundle is watched with the bundle. One that is
/// down gets its check when it comes up: what was down before anybody watched
/// it is no news.
pub async fn unwatched(
    conn: &mut PgConnection,
    host: i64,
    roles: &[String],
) -> Result<Vec<Named>, StoreError> {
    Ok(sqlx::query!(
        "SELECT id, name, long_name, description FROM interfaces i
         WHERE host_id = $1 AND role = ANY($2) AND if_index IS NOT NULL AND watch IS NOT false
           AND admin_status <> 'down' AND down_since IS NULL AND bundle_id IS NULL
           AND NOT EXISTS (SELECT 1 FROM services s WHERE s.host_id = $1 AND s.kind = 'snmp'
                           AND s.params ->> 'part' = 'port' AND s.params ->> 'instance' = i.id::TEXT)
         ORDER BY if_index",
        host,
        roles
    )
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .map(|r| Named {
        id: r.id,
        name: r.name,
        long_name: r.long_name,
        description: r.description,
        ..Named::default()
    })
    .collect())
}

/// What a port is called.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Named {
    /// The port's id.
    pub id: i64,
    /// `ifName`.
    pub name: String,
    /// `ifDescr`.
    pub long_name: String,
    /// What people wrote on it (`ifAlias`).
    pub description: String,
    /// Its check, and what that is called.
    pub check: Option<(i64, String)>,
    /// The name that Sentinel gave the check, with a description.
    pub check_name: Option<String>,
}

/// The ports of a host that have a check.
pub async fn with_check(conn: &mut PgConnection, host: i64) -> Result<Vec<Named>, StoreError> {
    Ok(sqlx::query!(
        r#"SELECT i.id, i.name, i.long_name, i.description, i.check_name, s.id AS service, s.name AS service_name
           FROM interfaces i
           JOIN services s ON s.host_id = i.host_id AND s.kind = 'snmp' AND s.params ->> 'part' = 'port'
                          AND s.params ->> 'instance' = i.id::TEXT
           WHERE i.host_id = $1 ORDER BY i.id"#,
        host
    )
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .map(|r| Named {
        id: r.id,
        name: r.name,
        long_name: r.long_name,
        description: r.description,
        check: Some((r.service, r.service_name)),
        check_name: r.check_name,
    })
    .collect())
}

/// Writes down the name that Sentinel gave the check of a port.
pub async fn set_check_name(conn: &mut PgConnection, id: i64, name: &str) -> Result<(), StoreError> {
    sqlx::query!("UPDATE interfaces SET check_name = $2 WHERE id = $1", id, name)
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
