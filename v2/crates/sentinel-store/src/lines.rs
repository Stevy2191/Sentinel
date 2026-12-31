//! Which internet line a VPN tunnel runs over (migration 0280), so that a
//! line that is down is one problem with its tunnels as symptoms. Developer
//! notes: `v2/docs/dev/vpn-tunnels.md`.

use sqlx::PgConnection;

use crate::service_dependencies::{self, Dependency};
use crate::{Store, StoreError};

/// Finds the lines again, and keeps them. Returns how many links are new or
/// gone.
///
/// The line at this end is the port that has the tunnel's own address. The
/// one at the other end is the port of another host with the address the
/// tunnel goes to, when that address is public or that host tells of the same
/// tunnel: a private address alone is used at many places. What was found
/// stays while the tunnel keeps its addresses and no port has them, as a line
/// that is down can lose its address.
pub async fn refresh(store: &Store) -> Result<u64, StoreError> {
    let mut tx = store.pool().begin().await?;
    // Nobody makes a loop with these meanwhile.
    service_dependencies::lock(&mut tx).await?;
    let changed = sqlx::query_scalar!(
        r#"WITH RECURSIVE tunnels AS MATERIALIZED (
               -- A tunnel is watched as such, or as a member of an SD-WAN.
               SELECT s.id, s.host_id, l.text AS here, g.text AS there
               FROM services s
               JOIN device_values g ON g.host_id = s.host_id AND g.metric = 'tunnel_gateway'
                    AND CASE s.params ->> 'metric' WHEN 'tunnel_state' THEN g.instance = s.params ->> 'instance'
                             ELSE right(s.params ->> 'instance', length(g.instance) + 2) = ', ' || g.instance END
               LEFT JOIN device_values l ON l.host_id = g.host_id AND l.instance = g.instance AND l.metric = 'tunnel_local'
               WHERE s.kind = 'snmp' AND s.params ->> 'metric' IN ('tunnel_state', 'sdwan_line_state')
           ), seen AS MATERIALIZED (
               SELECT t.id, false AS far, t.here::INET AS address, a.interface_id
               FROM tunnels t JOIN interface_addresses a ON a.host_id = t.host_id AND host(a.address) = t.here
               UNION
               SELECT t.id, true, t.there::INET, a.interface_id
               FROM tunnels t JOIN interface_addresses a ON a.host_id <> t.host_id AND host(a.address) = t.there
               WHERE NOT (t.there::INET <<= ANY('{10.0.0.0/8,172.16.0.0/12,192.168.0.0/16,100.64.0.0/10,169.254.0.0/16}'::INET[]))
                  OR EXISTS (SELECT 1 FROM device_values tl
                             JOIN device_values tg ON tg.host_id = tl.host_id AND tg.instance = tl.instance
                                                  AND tg.metric = 'tunnel_gateway'
                             WHERE tl.host_id = a.host_id AND tl.metric = 'tunnel_local' AND tl.text = t.there
                               AND tg.text = t.here)
           ), known AS (
               SELECT * FROM seen
               UNION
               SELECT k.service_id, k.far, k.address, k.interface_id FROM line_links k
               LEFT JOIN tunnels t ON t.id = k.service_id
               WHERE k.address IS NOT NULL
                 AND coalesce(CASE WHEN k.far THEN t.there ELSE t.here END, host(k.address)) = host(k.address)
                 AND NOT EXISTS (SELECT 1 FROM seen n WHERE n.id = k.service_id AND n.far = k.far)
                 -- The address is still there, so something else speaks against it.
                 AND (t.id IS NULL OR NOT EXISTS (
                     SELECT 1 FROM interface_addresses a
                     WHERE a.interface_id = k.interface_id AND host(a.address) = host(k.address)))
           ), health AS MATERIALIZED (
               -- The firewall's own checks through a line ...
               SELECT s.id, i.id AS interface_id
               FROM services s JOIN interfaces i ON i.host_id = s.host_id
                    AND CASE s.params ->> 'metric'
                        WHEN 'sdwan_line_state' THEN right(s.params ->> 'instance', length(i.name) + 2) = ', ' || i.name
                        ELSE s.params ->> 'instance' = i.name END
               WHERE s.kind = 'snmp' AND s.params ->> 'metric' IN ('sdwan_line_state', 'link_monitor_state')
           ), tells AS MATERIALIZED (
               SELECT id, interface_id, false AS port FROM health
               UNION ALL
               -- ... and the check of its port.
               -- LIMIT: port by port, instead of all ports of all hosts first.
               SELECT p.id, l.interface_id, true
               FROM (SELECT interface_id FROM known UNION SELECT interface_id FROM health) l
               CROSS JOIN LATERAL (
                   SELECT s.id FROM services s
                   WHERE s.kind = 'snmp' AND s.params ->> 'part' = 'port' AND s.params ->> 'instance' = l.interface_id::TEXT
                     AND s.host_id = (SELECT host_id FROM interfaces WHERE id = l.interface_id)
                   ORDER BY s.id LIMIT 1) p
           ), wanted AS MATERIALIZED (
               SELECT DISTINCT ON (service_id, depends_on_id) * FROM (
                   SELECT k.id AS service_id, l.id AS depends_on_id, k.interface_id, k.far, k.address
                   FROM known k JOIN tells l ON l.interface_id = k.interface_id AND l.id <> k.id
                   UNION ALL
                   -- A port that is down explains a line that is dead.
                   SELECT l.id, p.id, l.interface_id, false, NULL
                   FROM tells l JOIN tells p ON p.interface_id = l.interface_id AND p.port AND NOT l.port
                   UNION ALL
                   -- Several health checks of one dead line are one problem.
                   SELECT l.id, f.id, l.interface_id, false, NULL
                   FROM tells l JOIN (SELECT interface_id, min(id) AS id FROM tells WHERE NOT port GROUP BY 1) f
                        ON f.interface_id = l.interface_id AND f.id < l.id AND NOT l.port
               ) w ORDER BY service_id, depends_on_id, address NULLS LAST, far, interface_id
           ), above (start, id) AS (
               -- Everything the lines depend on, so that no loop is made.
               SELECT DISTINCT depends_on_id, depends_on_id FROM wanted
               UNION
               SELECT u.start, d.depends_on_id FROM above u JOIN service_dependencies d ON d.service_id = u.id
           ), gone AS (
               DELETE FROM line_links k WHERE NOT EXISTS (
                   SELECT 1 FROM wanted w WHERE (w.service_id, w.depends_on_id) = (k.service_id, k.depends_on_id))
               RETURNING 1
           ), kept AS (
               INSERT INTO line_links AS k (service_id, depends_on_id, interface_id, far, address)
               SELECT service_id, depends_on_id, interface_id, far, address FROM wanted w
               WHERE NOT EXISTS (SELECT 1 FROM above u WHERE u.start = w.depends_on_id AND u.id = w.service_id)
               ON CONFLICT (service_id, depends_on_id) DO UPDATE
                   SET interface_id = EXCLUDED.interface_id, far = EXCLUDED.far, address = EXCLUDED.address
                   WHERE (k.interface_id, k.far, k.address) IS DISTINCT FROM
                         (EXCLUDED.interface_id, EXCLUDED.far, EXCLUDED.address)
               RETURNING 1
           )
           SELECT (SELECT count(*) FROM gone) + (SELECT count(*) FROM kept) AS "n!""#
    )
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(changed.unsigned_abs())
}

/// The checks of lines that a check needs, or with `turned` what needs the
/// line this check is of, by host and name. Those a person set too are left
/// out.
pub async fn list(
    conn: &mut PgConnection,
    service: i64,
    turned: bool,
) -> Result<Vec<Dependency>, StoreError> {
    Ok(sqlx::query_as!(
        Dependency,
        r#"SELECT s.id, s.name, s.host_id, h.name AS host, h.folder_id, lower(cs.state) AS state
           FROM line_links d
           JOIN services s ON s.id = CASE WHEN $2 THEN d.service_id ELSE d.depends_on_id END
           JOIN hosts h ON h.id = s.host_id
           LEFT JOIN check_status cs ON cs.host_id = s.host_id AND cs.service = s.name
           WHERE CASE WHEN $2 THEN d.depends_on_id ELSE d.service_id END = $1
             AND NOT EXISTS (SELECT 1 FROM service_dependencies p
                             WHERE p.service_id = d.service_id AND p.depends_on_id = d.depends_on_id)
           ORDER BY lower(h.name), lower(s.name)"#,
        service,
        turned
    )
    .fetch_all(&mut *conn)
    .await?)
}
