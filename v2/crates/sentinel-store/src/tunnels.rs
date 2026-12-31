//! VPN tunnels of a firewall, as it told of them (phase 4, F6). Developer
//! notes: `v2/docs/dev/vpn-tunnels.md`.

use sqlx::PgConnection;

use crate::StoreError;

/// A tunnel.
#[derive(Debug, Clone, PartialEq)]
pub struct Tunnel {
    /// Name on the device.
    pub name: String,
    /// Its state in words: `Up`, `Down`, `Up, but not for phones (10.20.44.0/24)`.
    pub word: String,
    /// When that was read (Unix seconds).
    pub at: i64,
    /// Address of its other end.
    pub gateway: Option<String>,
    /// Address of its end here.
    pub local: Option<String>,
    /// Networks behind the other end, with commas between them.
    pub networks: Option<String>,
    /// Bits per second that come in.
    pub bps_in: Option<f64>,
    /// Bits per second that go out.
    pub bps_out: Option<f64>,
    /// The check of it.
    pub service_id: Option<i64>,
    /// `enabled`, `disabled` or `paused`.
    pub service_state: Option<String>,
    /// What the check says.
    pub status: Option<String>,
    /// Since when (Unix seconds).
    pub since: Option<i64>,
}

/// The tunnels of a host, by name.
pub async fn list(conn: &mut PgConnection, host: i64) -> Result<Vec<Tunnel>, StoreError> {
    Ok(sqlx::query_as!(
        Tunnel,
        r#"SELECT t.instance AS name, t.text AS "word!", extract(epoch FROM t.at)::BIGINT AS "at!",
                  g.text AS "gateway?", l.text AS "local?", n.text AS "networks?",
                  i.value AS "bps_in?", o.value AS "bps_out?",
                  s.id AS "service_id?", s.state AS "service_state?", c.state AS "status?",
                  (c.status ->> 'last_change')::BIGINT AS since
           FROM device_values t
           LEFT JOIN device_values g ON g.host_id = t.host_id AND g.instance = t.instance AND g.metric = 'tunnel_gateway'
           LEFT JOIN device_values l ON l.host_id = t.host_id AND l.instance = t.instance AND l.metric = 'tunnel_local'
           LEFT JOIN device_values n ON n.host_id = t.host_id AND n.instance = t.instance AND n.metric = 'tunnel_networks'
           -- What went through an hour ago says nothing about now.
           LEFT JOIN device_values i ON i.host_id = t.host_id AND i.instance = t.instance AND i.metric = 'tunnel_in'
                                    AND i.at > t.at - INTERVAL '15 minutes'
           LEFT JOIN device_values o ON o.host_id = t.host_id AND o.instance = t.instance AND o.metric = 'tunnel_out'
                                    AND o.at > t.at - INTERVAL '15 minutes'
           LEFT JOIN LATERAL (SELECT id, name, state FROM services
                              WHERE host_id = t.host_id AND kind = 'snmp' AND params ->> 'metric' = 'tunnel_state'
                                AND params ->> 'instance' = t.instance
                              ORDER BY id LIMIT 1) s ON true
           LEFT JOIN check_status c ON c.host_id = t.host_id AND c.service = s.name
           WHERE t.host_id = $1 AND t.metric = 'tunnel_state' AND t.text IS NOT NULL
             -- One that was deleted on the device.
             AND t.at > (SELECT max(at) FROM device_values WHERE host_id = $1 AND metric = 'tunnel_state') - INTERVAL '30 minutes'
           ORDER BY lower(t.instance), t.instance"#,
        host
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// A host at an end of a tunnel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Peer {
    /// Name of the tunnel here.
    pub tunnel: String,
    /// Host.
    pub host_id: i64,
    /// Its name.
    pub host: String,
    /// Its folder.
    pub folder_id: i64,
}

/// Hosts that are the other end of tunnels of a host: those with its
/// address, and those that tell of the same tunnel from their side.
pub async fn peers(conn: &mut PgConnection, host: i64) -> Result<Vec<Peer>, StoreError> {
    Ok(sqlx::query_as!(
        Peer,
        r#"SELECT DISTINCT ON (g.instance) g.instance AS tunnel, h.id AS host_id, h.name AS host, h.folder_id
           FROM device_values g
           LEFT JOIN device_values l ON l.host_id = g.host_id AND l.instance = g.instance AND l.metric = 'tunnel_local'
           JOIN hosts h ON h.id <> g.host_id
                AND (host(h.address) = g.text OR EXISTS (
                    SELECT 1 FROM device_values tl
                    JOIN device_values tg ON tg.host_id = tl.host_id AND tg.instance = tl.instance AND tg.metric = 'tunnel_gateway'
                    WHERE tl.host_id = h.id AND tl.metric = 'tunnel_local' AND tl.text = g.text AND tg.text = l.text))
           WHERE g.host_id = $1 AND g.metric = 'tunnel_gateway'
           ORDER BY g.instance, (host(h.address) IS NOT DISTINCT FROM g.text) DESC, h.id"#,
        host
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// A tunnel whose other end is a host.
#[derive(Debug, Clone, PartialEq)]
pub struct Between {
    /// Host.
    pub host_id: i64,
    /// Name of the tunnel there.
    pub tunnel: String,
    /// The host at the other end.
    pub peer_id: i64,
    /// Address of that end.
    pub gateway: String,
    /// Address of this end.
    pub local: Option<String>,
    /// Its state in words.
    pub word: String,
    /// When that was read (Unix seconds).
    pub at: i64,
    /// Bits per second that come in.
    pub bps_in: Option<f64>,
    /// Bits per second that go out.
    pub bps_out: Option<f64>,
    /// Somebody wants to know when it is down.
    pub watched: bool,
}

/// Every tunnel between two hosts, from each end that tells of it. As in
/// [`peers`], the addresses say who is at the other end, not a name.
pub async fn between(conn: &mut PgConnection) -> Result<Vec<Between>, StoreError> {
    Ok(sqlx::query_as!(
        Between,
        r#"WITH ends AS (
               SELECT t.host_id, t.instance AS tunnel, t.text AS word, t.at, g.text AS gateway, l.text AS local
               FROM device_values t
               JOIN device_values g ON g.host_id = t.host_id AND g.instance = t.instance AND g.metric = 'tunnel_gateway'
               LEFT JOIN device_values l ON l.host_id = t.host_id AND l.instance = t.instance AND l.metric = 'tunnel_local'
               WHERE t.metric = 'tunnel_state' AND t.text IS NOT NULL AND g.text IS NOT NULL
                 -- Not one that was deleted on the device.
                 AND t.at > (SELECT max(at) FROM device_values WHERE host_id = t.host_id AND metric = 'tunnel_state')
                            - INTERVAL '30 minutes'
           )
           SELECT DISTINCT ON (e.host_id, e.tunnel) e.host_id AS "host_id!", e.tunnel AS "tunnel!",
                  h.id AS peer_id, e.gateway AS "gateway!", e.local, e.word AS "word!",
                  extract(epoch FROM e.at)::BIGINT AS "at!", i.value AS "bps_in?", o.value AS "bps_out?",
                  EXISTS (SELECT 1 FROM services s WHERE s.host_id = e.host_id AND s.kind = 'snmp' AND s.state = 'enabled'
                            AND s.params ->> 'metric' = 'tunnel_state' AND s.params ->> 'instance' = e.tunnel) AS "watched!"
           FROM ends e
           JOIN hosts h ON h.id <> e.host_id
                AND (host(h.address) = e.gateway OR EXISTS (
                    SELECT 1 FROM ends f WHERE f.host_id = h.id AND f.local = e.gateway AND f.gateway = e.local))
           -- What went through an hour ago says nothing about now.
           LEFT JOIN device_values i ON i.host_id = e.host_id AND i.instance = e.tunnel AND i.metric = 'tunnel_in'
                                    AND i.at > e.at - INTERVAL '15 minutes'
           LEFT JOIN device_values o ON o.host_id = e.host_id AND o.instance = e.tunnel AND o.metric = 'tunnel_out'
                                    AND o.at > e.at - INTERVAL '15 minutes'
           ORDER BY e.host_id, e.tunnel, (host(h.address) IS NOT DISTINCT FROM e.gateway) DESC, h.id"#
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// What went through a tunnel in a quarter of an hour.
#[derive(Debug, Clone, PartialEq)]
pub struct Traffic {
    /// Name of the tunnel.
    pub tunnel: String,
    /// Start (Unix seconds).
    pub at: i64,
    /// In and out together, in bits per second.
    pub bps: f64,
}

/// Traffic of the last 24 hours, by tunnel and time.
pub async fn traffic(conn: &mut PgConnection, host: i64) -> Result<Vec<Traffic>, StoreError> {
    Ok(sqlx::query_as!(
        Traffic,
        r#"SELECT tunnel AS "tunnel!", at AS "at!", sum(bps) AS "bps!" FROM (
               SELECT s.instance AS tunnel, s.metric,
                      extract(epoch FROM time_bucket('15 minutes', m.bucket))::BIGINT AS at, avg(m.avg) AS bps
               FROM series s JOIN metrics_5m m ON m.series_id = s.id AND m.bucket > now() - INTERVAL '24 hours'
               WHERE s.host_id = $1 AND s.service = '@device' AND s.metric IN ('tunnel_in', 'tunnel_out')
               GROUP BY 1, 2, 3) x
           WHERE bps IS NOT NULL GROUP BY 1, 2 ORDER BY 1, 2"#,
        host
    )
    .fetch_all(&mut *conn)
    .await?)
}
