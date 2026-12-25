//! Redundancy groups: what backs each other up (migration 0077).
//! Developer notes: `v2/docs/dev/redundancy.md`.

use sqlx::PgConnection;

use crate::StoreError;

/// What a member is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Thing {
    /// A circuit, by its port.
    Circuit(i64),
    /// A port.
    Port(i64),
    /// A host.
    Host(i64),
}

/// What people choose for a group.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupFields {
    /// Name, one of a kind on its site.
    pub name: String,
    /// Severity when one is down; `None`: nobody is told.
    pub one_down: Option<String>,
    /// Severity when it runs on a backup.
    pub on_backup: Option<String>,
    /// Severity when all are down.
    pub all_down: String,
    /// The site that is cut off then.
    pub cuts_off: Option<i64>,
}

/// A group.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    /// Id.
    pub id: i64,
    /// The site whose page shows it.
    pub folder_id: i64,
    /// What people chose.
    pub fields: GroupFields,
    /// The name of the site that is cut off.
    pub cuts_off_name: Option<String>,
    /// Its check, and the host and name of that.
    pub service_id: Option<i64>,
    /// See `service_id`.
    pub check_host: Option<i64>,
    /// See `service_id`.
    pub check_name: Option<String>,
    /// `ok`, `one_down`, `on_backup` or `all_down`: the last that was known.
    pub state: String,
    /// It is known now.
    pub known: bool,
    /// Since when it is in this state (Unix seconds).
    pub since: i64,
}

/// A member as it is now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Member {
    /// Its group.
    pub group_id: i64,
    /// What it is.
    pub thing: Thing,
    /// `primary` or `backup`.
    pub used_for: String,
    /// What people call it: a circuit's name, "fw-hq-01 wan1", a host's name.
    pub name: String,
    /// Its port, unless it is a host.
    pub port_id: Option<i64>,
    /// The device that is asked about it, and the folder of that.
    pub device_id: Option<i64>,
    /// See `device_id`.
    pub folder_id: Option<i64>,
    /// The device is checked at all.
    pub device_enabled: bool,
    /// The hard state of the device, when it has a check of its own.
    pub device_state: Option<String>,
    /// The state of "SNMP answers", when it has that.
    pub answers: Option<String>,
    /// When the device was asked last (Unix seconds).
    pub asked_at: Option<i64>,
    /// `up`, `down` ... as in the interface table.
    pub admin_status: Option<String>,
    /// See `admin_status`.
    pub oper_status: Option<String>,
    /// The device does not have the port any more.
    pub gone: bool,
    /// The default route goes out here.
    pub way_out: bool,
}

/// The groups of a site, or one of them, or all; by name.
pub async fn list(
    conn: &mut PgConnection,
    folder: Option<i64>,
    only: Option<i64>,
) -> Result<Vec<Group>, StoreError> {
    Ok(sqlx::query!(
        r#"SELECT g.id, g.folder_id, g.name, g.one_down, g.on_backup, g.all_down, g.cuts_off,
                  f.name AS "cuts_off_name?", g.service_id, s.host_id AS "check_host?", s.name AS "check_name?",
                  g.state, g.known, extract(epoch FROM g.since)::BIGINT AS "since!"
           FROM redundancy_groups g
           LEFT JOIN folders f ON f.id = g.cuts_off
           LEFT JOIN services s ON s.id = g.service_id
           WHERE ($1::BIGINT IS NULL OR g.folder_id = $1) AND ($2::BIGINT IS NULL OR g.id = $2)
           ORDER BY lower(g.name), g.id"#,
        folder,
        only
    )
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .map(|r| Group {
        id: r.id,
        folder_id: r.folder_id,
        fields: GroupFields {
            name: r.name,
            one_down: r.one_down,
            on_backup: r.on_backup,
            all_down: r.all_down,
            cuts_off: r.cuts_off,
        },
        cuts_off_name: r.cuts_off_name,
        service_id: r.service_id,
        check_host: r.check_host,
        check_name: r.check_name,
        state: r.state,
        known: r.known,
        since: r.since,
    })
    .collect())
}

/// The members of these groups, in the order people gave them.
pub async fn members(conn: &mut PgConnection, groups: &[i64]) -> Result<Vec<Member>, StoreError> {
    Ok(sqlx::query!(
        r#"SELECT m.group_id, m.used_for, m.circuit_id, m.interface_id, m.host_id,
                  coalesce(c.name, CASE WHEN i.id IS NULL THEN h.name ELSE h.name || ' ' || i.name END, '') AS "name!",
                  i.id AS "port_id?", h.id AS "device_id?", h.folder_id AS "device_folder?",
                  coalesce(h.state = 'enabled', false) AS "device_enabled!",
                  hs.state AS "device_state?",
                  a.state AS "answers?",
                  extract(epoch FROM greatest(a.last_check, CASE WHEN m.host_id IS NOT NULL THEN own.last_check END))
                      ::BIGINT AS asked_at,
                  i.admin_status AS "admin_status?", i.oper_status AS "oper_status?",
                  coalesce(i.gone_at IS NOT NULL, false) AS "gone!",
                  coalesce(i.default_route, false) AS "way_out!"
           FROM redundancy_members m
           LEFT JOIN circuits c ON c.id = m.circuit_id
           LEFT JOIN interfaces i ON i.id = coalesce(m.interface_id, c.interface_id)
           LEFT JOIN hosts h ON h.id = coalesce(m.host_id, i.host_id)
           LEFT JOIN check_status own ON own.host_id = h.id AND own.service = ''
           LEFT JOIN check_status hs ON hs.host_id = h.id AND hs.service = '' AND hs.state_type = 'hard'
           LEFT JOIN LATERAL (
               SELECT cs.state, cs.last_check FROM services s
               JOIN check_status cs ON cs.host_id = s.host_id AND cs.service = s.name
               WHERE s.host_id = h.id AND s.kind = 'snmp' AND s.params ->> 'part' = 'answers'
                 AND s.state = 'enabled' LIMIT 1) a ON true
           WHERE m.group_id = ANY($1)
           ORDER BY m.group_id, m.place, m.id"#,
        groups
    )
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .filter_map(|r| {
        let thing = match (r.circuit_id, r.interface_id, r.host_id) {
            (Some(c), _, _) => Thing::Circuit(c),
            (_, Some(p), _) => Thing::Port(p),
            (_, _, Some(h)) => Thing::Host(h),
            _ => return None,
        };
        Some(Member {
            group_id: r.group_id,
            thing,
            used_for: r.used_for,
            name: r.name,
            port_id: r.port_id,
            device_id: r.device_id,
            folder_id: r.device_folder,
            device_enabled: r.device_enabled,
            device_state: r.device_state,
            answers: r.answers,
            asked_at: r.asked_at,
            admin_status: r.admin_status,
            oper_status: r.oper_status,
            gone: r.gone,
            way_out: r.way_out,
        })
    })
    .collect())
}

/// The site of a group; it stays as it is until the transaction ends.
pub async fn site(conn: &mut PgConnection, id: i64) -> Result<Option<i64>, StoreError> {
    Ok(sqlx::query_scalar!(
        "SELECT folder_id FROM redundancy_groups WHERE id = $1 FOR UPDATE",
        id
    )
    .fetch_optional(&mut *conn)
    .await?)
}

/// Adds a group without members. `None` when the site has `max` already.
pub async fn insert(
    conn: &mut PgConnection,
    folder: i64,
    f: &GroupFields,
    max: i64,
) -> Result<Option<i64>, StoreError> {
    Ok(sqlx::query_scalar!(
        "INSERT INTO redundancy_groups (folder_id, name, one_down, on_backup, all_down, cuts_off)
         SELECT $1, $2, $3, $4, $5, $6
         WHERE (SELECT count(*) FROM redundancy_groups WHERE folder_id = $1) < $7
         RETURNING id",
        folder,
        f.name,
        f.one_down,
        f.on_backup,
        f.all_down,
        f.cuts_off,
        max
    )
    .fetch_optional(&mut *conn)
    .await?)
}

/// Changes a group.
pub async fn update(conn: &mut PgConnection, id: i64, f: &GroupFields) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE redundancy_groups SET name = $2, one_down = $3, on_backup = $4, all_down = $5, cuts_off = $6
         WHERE id = $1",
        id,
        f.name,
        f.one_down,
        f.on_backup,
        f.all_down,
        f.cuts_off
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Replaces the members of a group: what each is, and whether it is a
/// backup.
pub async fn set_members(
    conn: &mut PgConnection,
    group: i64,
    members: &[(Thing, bool)],
) -> Result<(), StoreError> {
    sqlx::query!("DELETE FROM redundancy_members WHERE group_id = $1", group)
        .execute(&mut *conn)
        .await?;
    for (place, (thing, backup)) in (0_i32..).zip(members) {
        let id = |of: fn(&Thing) -> Option<i64>| of(thing);
        sqlx::query!(
            "INSERT INTO redundancy_members (group_id, place, used_for, circuit_id, interface_id, host_id)
             VALUES ($1, $2, $3, $4, $5, $6)",
            group,
            place,
            if *backup { "backup" } else { "primary" },
            id(|t| if let Thing::Circuit(c) = t { Some(*c) } else { None }),
            id(|t| if let Thing::Port(p) = t { Some(*p) } else { None }),
            id(|t| if let Thing::Host(h) = t { Some(*h) } else { None }),
        )
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

/// Says which check is a group's.
pub async fn set_service(
    conn: &mut PgConnection,
    group: i64,
    service: Option<i64>,
) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE redundancy_groups SET service_id = $2, pending = false WHERE id = $1",
        group,
        service
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Deletes a group; its check is the caller's.
pub async fn delete(conn: &mut PgConnection, id: i64) -> Result<(), StoreError> {
    sqlx::query!("DELETE FROM redundancy_groups WHERE id = $1", id)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// What a look at a group found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Found<'a> {
    /// The new state; `None` when its devices do not say, which leaves it.
    pub state: Option<&'a str>,
    /// Its problem is about to open.
    pub pending: bool,
    /// Every device was asked since then (Unix seconds).
    pub read_at: Option<i64>,
    /// Now.
    pub at: i64,
}

/// Keeps what was found, with the state of each member.
pub async fn save_state(
    conn: &mut PgConnection,
    group: i64,
    found: &Found<'_>,
    members: &[(Thing, &str)],
) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE redundancy_groups
         SET since = CASE WHEN $2::TEXT IS NULL OR $2 = state THEN since ELSE to_timestamp($5::BIGINT) END,
             state = coalesce($2, state), known = $2 IS NOT NULL, pending = $3,
             read_at = to_timestamp($4::BIGINT)
         WHERE id = $1",
        group,
        found.state,
        found.pending,
        found.read_at,
        found.at
    )
    .execute(&mut *conn)
    .await?;
    for (thing, state) in members {
        let (circuit, port, host) = match thing {
            Thing::Circuit(id) => (Some(*id), None, None),
            Thing::Port(id) => (None, Some(*id), None),
            Thing::Host(id) => (None, None, Some(*id)),
        };
        sqlx::query!(
            "UPDATE redundancy_members SET state = $5
             WHERE group_id = $1 AND state <> $5 AND (circuit_id = $2 OR interface_id = $3 OR host_id = $4)",
            group,
            circuit,
            port,
            host,
            state
        )
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

/// The confirmed state of a check is still to come: its last result was bad
/// for the first times.
pub async fn is_soft(conn: &mut PgConnection, host: i64, service: &str) -> Result<bool, StoreError> {
    Ok(sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM check_status WHERE host_id = $1 AND service = $2 AND state_type = 'soft'
                             AND state IN ('WARNING', 'CRITICAL')) AS "x!""#,
        host,
        service
    )
    .fetch_one(&mut *conn)
    .await?)
}

/// Checks of groups that are no more, as (id, host, name).
pub async fn left_over(conn: &mut PgConnection) -> Result<Vec<(i64, i64, String)>, StoreError> {
    let rows = sqlx::query!(
        "SELECT s.id, s.host_id, s.name FROM services s
         WHERE s.kind = 'group' AND NOT EXISTS (SELECT 1 FROM redundancy_groups g WHERE g.service_id = s.id)"
    )
    .fetch_all(&mut *conn)
    .await?;
    Ok(rows.into_iter().map(|r| (r.id, r.host_id, r.name)).collect())
}

/// The site and name of the group a check belongs to.
pub async fn of_service(conn: &mut PgConnection, service: i64) -> Result<Option<(i64, String)>, StoreError> {
    let row = sqlx::query!(
        "SELECT folder_id, name FROM redundancy_groups WHERE service_id = $1",
        service
    )
    .fetch_optional(&mut *conn)
    .await?;
    Ok(row.map(|r| (r.folder_id, r.name)))
}

/// The devices to ask because a problem of these hosts waits for a group.
pub async fn awaited_devices(conn: &mut PgConnection) -> Result<Vec<i64>, StoreError> {
    Ok(sqlx::query_scalar!(
        r#"SELECT DISTINCT m.device_id AS "id!" FROM problems_held p
           CROSS JOIN LATERAL redundancy_awaited(p.host_id, p.service, p.since) AS w (group_id)
           JOIN redundancy_parts m ON m.group_id = w.group_id
           WHERE p.waits AND p.trigger = '' AND m.device_id IS NOT NULL"#
    )
    .fetch_all(&mut *conn)
    .await?)
}
