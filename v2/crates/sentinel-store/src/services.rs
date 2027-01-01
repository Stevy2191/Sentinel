//! Services: the checks on a host (migration 0020), and what the scheduler
//! loads to know what to run. Developer notes: `v2/docs/dev/scheduler.md`.

use ipnet::IpNet;
use serde_json::Value;
use sqlx::PgConnection;

use crate::StoreError;

/// The unique index behind "this host already has a service by that name".
pub const NAME_TAKEN: &str = "services_host_name";

/// The unique index that keeps "SNMP answers" to one per host.
pub const ANSWERS_TAKEN: &str = "services_snmp_answers";

/// The unique index that keeps media servers to one per host.
pub const MEDIA_TAKEN: &str = "services_media_answers";

/// The unique index that keeps hypervisors to one per host.
pub const VIRT_TAKEN: &str = "services_virt_answers";

/// A service row.
#[derive(Debug, Clone, PartialEq)]
pub struct Service {
    /// Id.
    pub id: i64,
    /// Host.
    pub host_id: i64,
    /// Name, unique on the host (any case).
    pub name: String,
    /// Probe kind (`icmp`, `tcp`, `http`, `tls`, `dns`, `domain`, `push`, `self`).
    pub kind: String,
    /// Probe settings.
    pub params: Value,
    /// `enabled`, `disabled` or `paused`.
    pub state: String,
    /// Why it was disabled or paused.
    pub state_note: String,
    /// Sealed secrets (field -> base64), migration 0021. Never shown.
    pub secrets: Value,
}

/// Adds a service. A duplicate name is a unique violation on [`NAME_TAKEN`].
pub async fn insert(
    conn: &mut PgConnection,
    host_id: i64,
    name: &str,
    kind: &str,
    params: &Value,
) -> Result<i64, StoreError> {
    Ok(sqlx::query_scalar!(
        "INSERT INTO services (host_id, name, kind, params) VALUES ($1, $2, $3, $4) RETURNING id",
        host_id,
        name,
        kind,
        params
    )
    .fetch_one(&mut *conn)
    .await?)
}

/// A host's services, by name.
pub async fn for_host(conn: &mut PgConnection, host_id: i64) -> Result<Vec<Service>, StoreError> {
    Ok(sqlx::query_as!(
        Service,
        "SELECT id, host_id, name, kind, params, state, state_note, secrets FROM services
         WHERE host_id = $1 ORDER BY lower(name)",
        host_id
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// The hosts with a media server.
pub async fn media_hosts(conn: &mut PgConnection) -> Result<Vec<i64>, StoreError> {
    Ok(sqlx::query_scalar!(
        "SELECT host_id FROM services WHERE kind = 'media' AND params ->> 'part' = 'answers'"
    )
    .fetch_all(conn)
    .await?)
}

/// One service; `lock` takes a row lock until the transaction ends.
pub async fn get(conn: &mut PgConnection, id: i64, lock: bool) -> Result<Option<Service>, StoreError> {
    let row = if lock {
        sqlx::query_as!(
            Service,
            "SELECT id, host_id, name, kind, params, state, state_note, secrets FROM services WHERE id = $1 FOR UPDATE",
            id
        )
        .fetch_optional(&mut *conn)
        .await?
    } else {
        sqlx::query_as!(
            Service,
            "SELECT id, host_id, name, kind, params, state, state_note, secrets FROM services WHERE id = $1",
            id
        )
        .fetch_optional(&mut *conn)
        .await?
    };
    Ok(row)
}

/// Renames a service and changes its probe settings. A duplicate name is
/// a unique violation on [`NAME_TAKEN`].
pub async fn update(
    conn: &mut PgConnection,
    id: i64,
    name: &str,
    params: &Value,
) -> Result<bool, StoreError> {
    let done = sqlx::query!(
        "UPDATE services SET name = $2, params = $3, updated_at = now() WHERE id = $1",
        id,
        name,
        params
    )
    .execute(&mut *conn)
    .await?;
    Ok(done.rows_affected() == 1)
}

/// Replaces a service's sealed secrets (field -> sealed base64).
pub async fn set_secrets(conn: &mut PgConnection, id: i64, secrets: &Value) -> Result<bool, StoreError> {
    let done = sqlx::query!(
        "UPDATE services SET secrets = $2, updated_at = now() WHERE id = $1",
        id,
        secrets
    )
    .execute(&mut *conn)
    .await?;
    Ok(done.rows_affected() == 1)
}

/// Moves a service's results, problems and measured values to its new
/// name (they are keyed by name).
pub async fn rename_history(
    conn: &mut PgConnection,
    host_id: i64,
    from: &str,
    to: &str,
) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE check_status SET service = $3 WHERE host_id = $1 AND service = $2",
        host_id,
        from,
        to
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!(
        "UPDATE problems SET service = $3 WHERE host_id = $1 AND service = $2",
        host_id,
        from,
        to
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!(
        "UPDATE series SET service = $3 WHERE host_id = $1 AND service = $2",
        host_id,
        from,
        to
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!(
        "UPDATE triggers SET service = $3 WHERE host_id = $1 AND service = $2",
        host_id,
        from,
        to
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!(
        "UPDATE state_changes SET service = $3 WHERE host_id = $1 AND service = $2",
        host_id,
        from,
        to
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Drops a removed service's measured values and state history (points age
/// out; the rest goes now so a new service of the same name starts clean).
pub async fn forget_series(conn: &mut PgConnection, host_id: i64, name: &str) -> Result<u64, StoreError> {
    sqlx::query!(
        "DELETE FROM state_changes WHERE host_id = $1 AND service = $2",
        host_id,
        name
    )
    .execute(&mut *conn)
    .await?;
    let done = sqlx::query!(
        "DELETE FROM series WHERE host_id = $1 AND service = $2",
        host_id,
        name
    )
    .execute(&mut *conn)
    .await?;
    Ok(done.rows_affected())
}

/// The latest result of each check on a host: (service, state, state
/// type, output, last check as RFC 3339). The host check is `""`.
pub async fn statuses(
    conn: &mut PgConnection,
    host_id: i64,
) -> Result<Vec<(String, String, String, String, Option<String>)>, StoreError> {
    Ok(sqlx::query!(
        r#"SELECT service, state, state_type, output,
                  to_char(last_check AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS last_check
           FROM check_status WHERE host_id = $1"#,
        host_id
    )
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .map(|r| (r.service, r.state, r.state_type, r.output, r.last_check))
    .collect())
}

/// Changes a service's probe settings.
pub async fn set_params(conn: &mut PgConnection, id: i64, params: &Value) -> Result<bool, StoreError> {
    let done = sqlx::query!(
        "UPDATE services SET params = $2, updated_at = now() WHERE id = $1",
        id,
        params
    )
    .execute(&mut *conn)
    .await?;
    Ok(done.rows_affected() == 1)
}

/// Enables, disables or pauses a service.
pub async fn set_state(
    conn: &mut PgConnection,
    id: i64,
    state: &str,
    note: &str,
) -> Result<bool, StoreError> {
    let done = sqlx::query!(
        "UPDATE services SET state = $2, state_note = $3, updated_at = now() WHERE id = $1",
        id,
        state,
        note
    )
    .execute(&mut *conn)
    .await?;
    Ok(done.rows_affected() == 1)
}

/// Removes a service.
pub async fn delete(conn: &mut PgConnection, id: i64) -> Result<bool, StoreError> {
    let done = sqlx::query!("DELETE FROM services WHERE id = $1", id)
        .execute(&mut *conn)
        .await?;
    Ok(done.rows_affected() == 1)
}

/// Stores the hash of a push service's token (replacing any old one).
pub async fn set_push_token(conn: &mut PgConnection, id: i64, hash: &[u8]) -> Result<bool, StoreError> {
    let done = sqlx::query!(
        "UPDATE services SET push_token_hash = $2, updated_at = now() WHERE id = $1 AND kind = 'push'",
        id,
        hash
    )
    .execute(&mut *conn)
    .await?;
    Ok(done.rows_affected() == 1)
}

/// The service a push token belongs to.
#[derive(Debug, Clone, PartialEq)]
pub struct PushTarget {
    /// Service.
    pub id: i64,
    /// Host.
    pub host_id: i64,
    /// Name.
    pub name: String,
    /// Settings.
    pub params: Value,
    /// The service is enabled and so is its host.
    pub enabled: bool,
}

/// Finds a push service by the hash of its token.
pub async fn by_push_token(conn: &mut PgConnection, hash: &[u8]) -> Result<Option<PushTarget>, StoreError> {
    Ok(sqlx::query!(
        r#"SELECT s.id, s.host_id, s.name, s.params,
                  (s.state = 'enabled' AND h.state = 'enabled') AS "enabled!"
           FROM services s JOIN hosts h ON h.id = s.host_id
           WHERE s.push_token_hash = $1 AND s.kind = 'push'"#,
        hash
    )
    .fetch_optional(&mut *conn)
    .await?
    .map(|r| PushTarget {
        id: r.id,
        host_id: r.host_id,
        name: r.name,
        params: r.params,
        enabled: r.enabled,
    }))
}

/// Records that a ping arrived at `at` (Unix seconds).
pub async fn push_seen(conn: &mut PgConnection, id: i64, at: i64) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE services SET push_last_at = to_timestamp($2::BIGINT) WHERE id = $1",
        id,
        at
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// When a push service last heard from its sender (RFC 3339, UTC).
pub async fn push_last(conn: &mut PgConnection, id: i64) -> Result<Option<String>, StoreError> {
    Ok(sqlx::query_scalar!(
        r#"SELECT to_char(push_last_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') FROM services WHERE id = $1"#,
        id
    )
    .fetch_optional(&mut *conn)
    .await?
    .flatten())
}

/// An enabled service on an enabled host, as the stale sweep sees it.
#[derive(Debug, Clone, PartialEq)]
pub struct SweepService {
    /// Host.
    pub host_id: i64,
    /// Name.
    pub name: String,
    /// Probe kind.
    pub kind: String,
    /// Settings (a push check's period and grace).
    pub params: Value,
    /// Push checks: the last ping (Unix seconds).
    pub push_last_at: Option<i64>,
}

/// A check that may have gone quiet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Quiet {
    /// Host.
    pub host_id: i64,
    /// Service; `""` for a host check that reports in (`agent`).
    pub service: String,
    /// Probe kind; `None` for a host check.
    pub kind: Option<String>,
    /// The last result (Unix seconds).
    pub last_check: i64,
}

/// Checks on enabled hosts with no result since `before`, and every push
/// check, which has its own times. Paused and disabled ones are left out.
pub async fn quiet(conn: &mut PgConnection, before: i64) -> Result<Vec<Quiet>, StoreError> {
    Ok(sqlx::query_as!(
        Quiet,
        r#"SELECT cs.host_id, cs.service, s.kind AS "kind?",
                  extract(epoch FROM cs.last_check)::BIGINT AS "last_check!"
           FROM check_status cs
           JOIN hosts h ON h.id = cs.host_id AND h.state = 'enabled'
           LEFT JOIN services s ON s.host_id = cs.host_id AND s.name = cs.service AND s.state = 'enabled'
           WHERE cs.last_check IS NOT NULL
             AND CASE WHEN cs.service = '' THEN h.check_mode = 'agent' ELSE s.id IS NOT NULL END
             -- That of a redundancy group says nothing while its devices do not; those
             -- of a configuration are judged when there is something new.
             AND (s.kind IS NULL OR s.kind NOT IN ('group', 'moved', 'config'))
             -- Nor does a media server whose own check is paused.
             AND (s.kind IS DISTINCT FROM 'media' OR s.params ->> 'part' = 'answers'
                  OR EXISTS (SELECT 1 FROM services a WHERE a.host_id = cs.host_id AND a.kind = 'media'
                                    AND a.params ->> 'part' = 'answers' AND a.state = 'enabled'))
             -- Nor what a cluster says whose own check is paused, or that is no more.
             AND (s.kind IS DISTINCT FROM 'virt' OR s.params ->> 'part' = 'answers'
                  OR EXISTS (SELECT 1 FROM services a JOIN hosts ah ON ah.id = a.host_id AND ah.state = 'enabled'
                             WHERE a.kind = 'virt' AND a.params ->> 'part' = 'answers' AND a.state = 'enabled'
                               AND (a.host_id = cs.host_id
                                    OR a.host_id IN (SELECT m.cluster_id FROM virt_members m WHERE m.host_id = cs.host_id))))
             AND (s.kind = 'push' OR cs.last_check <= to_timestamp($1::BIGINT))
           ORDER BY cs.host_id, cs.service"#,
        before
    )
    .fetch_all(&mut *conn)
    .await?)
}

/// Whether the host has this check, and it is turned on.
pub async fn enabled(conn: &mut PgConnection, host: i64, name: &str) -> Result<bool, StoreError> {
    Ok(sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM services WHERE host_id = $1 AND name = $2 AND state = 'enabled') AS "x!""#,
        host,
        name
    )
    .fetch_one(&mut *conn)
    .await?)
}

/// The enabled services on enabled hosts, for the stale sweep.
pub async fn sweep(conn: &mut PgConnection) -> Result<Vec<SweepService>, StoreError> {
    Ok(sqlx::query!(
        r#"SELECT s.host_id, s.name, s.kind, s.params,
                  extract(epoch FROM s.push_last_at)::BIGINT AS push_last_at
           FROM services s JOIN hosts h ON h.id = s.host_id
           WHERE s.state = 'enabled' AND h.state = 'enabled'"#
    )
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .map(|r| SweepService {
        host_id: r.host_id,
        name: r.name,
        kind: r.kind,
        params: r.params,
        push_last_at: r.push_last_at,
    })
    .collect())
}

/// An enabled host's own check, for the scheduler.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostCheck {
    /// Host.
    pub host_id: i64,
    /// `icmp`, `tcp`, `agent`, `none` or `self`.
    pub check_mode: String,
    /// TCP port.
    pub check_port: Option<i32>,
    /// What to reach: the address or the DNS name, per `check_target`.
    pub target: Option<String>,
}

/// An enabled service on an enabled host, for the scheduler.
#[derive(Debug, Clone, PartialEq)]
pub struct ServiceCheck {
    /// Service.
    pub id: i64,
    /// Host.
    pub host_id: i64,
    /// Name.
    pub name: String,
    /// Probe kind.
    pub kind: String,
    /// Probe settings.
    pub params: Value,
    /// Sealed secrets (opened by the probe).
    pub secrets: Value,
    /// What the port it watches is for.
    pub port_role: Option<String>,
    /// The host's address or DNS name, per its `check_target`.
    pub target: Option<String>,
}

/// When a check last ran, for the scheduler.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LastResult {
    /// Host.
    pub host_id: i64,
    /// Service; `None` for the host's own check.
    pub service_id: Option<i64>,
    /// Milliseconds since its last result.
    pub ago_ms: i64,
    /// The last result was a failure that is not confirmed yet (soft).
    pub retrying: bool,
    /// It is read over SNMP, with others of the host.
    pub snmp: bool,
}

/// The last result of each check on these hosts. Checks with no result yet
/// are left out.
pub async fn last_results(conn: &mut PgConnection, host_ids: &[i64]) -> Result<Vec<LastResult>, StoreError> {
    Ok(sqlx::query_as!(
        LastResult,
        r#"SELECT c.host_id AS "host_id!", s.id AS "service_id?",
                  (extract(epoch FROM clock_timestamp() - c.last_check) * 1000)::BIGINT AS "ago_ms!",
                  (c.state_type = 'soft' AND c.state NOT IN ('OK', 'UP')) AS "retrying!",
                  coalesce(s.kind = 'snmp', false) AS "snmp!"
           FROM check_status c
           LEFT JOIN services s ON s.host_id = c.host_id AND s.name = c.service
           WHERE c.host_id = ANY($1) AND c.last_check IS NOT NULL
             AND (c.service = '' OR s.id IS NOT NULL)"#,
        host_ids
    )
    .fetch_all(&mut *conn)
    .await?)
}

fn target(check_target: &str, address: Option<IpNet>, dns_name: Option<String>) -> Option<String> {
    if check_target == "dns_name" {
        dns_name
    } else {
        address.map(|a| a.addr().to_string())
    }
}

/// Everything there is to check: enabled hosts' own checks, and enabled
/// services on enabled hosts.
pub async fn schedule(conn: &mut PgConnection) -> Result<(Vec<HostCheck>, Vec<ServiceCheck>), StoreError> {
    let hosts = sqlx::query!(
        r#"SELECT id, check_mode, check_port, check_target, address AS "address: IpNet", dns_name
           FROM hosts WHERE state = 'enabled' ORDER BY id"#
    )
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .map(|r| HostCheck {
        host_id: r.id,
        check_mode: r.check_mode,
        check_port: r.check_port,
        target: target(&r.check_target, r.address, r.dns_name),
    })
    .collect();
    let services = sqlx::query!(
        r#"SELECT s.id, s.host_id, s.name, s.kind, s.params, s.secrets, h.check_target,
                  h.address AS "address: IpNet", h.dns_name, i.role AS "port_role?"
           FROM services s JOIN hosts h ON h.id = s.host_id
           LEFT JOIN interfaces i ON s.kind = 'snmp' AND s.params ->> 'part' = 'port'
                AND i.host_id = s.host_id AND i.id::TEXT = s.params ->> 'instance'
           WHERE s.state = 'enabled' AND h.state = 'enabled'
           ORDER BY s.id"#
    )
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .map(|r| ServiceCheck {
        id: r.id,
        host_id: r.host_id,
        name: r.name,
        kind: r.kind,
        params: r.params,
        secrets: r.secrets,
        port_role: r.port_role,
        target: target(&r.check_target, r.address, r.dns_name),
    })
    .collect();
    Ok((hosts, services))
}

/// The kind of a check, by its name.
pub async fn kind(conn: &mut PgConnection, host: i64, name: &str) -> Result<Option<String>, StoreError> {
    let kind = sqlx::query_scalar!(
        "SELECT kind FROM services WHERE host_id = $1 AND name = $2",
        host,
        name
    );
    Ok(kind.fetch_optional(&mut *conn).await?)
}

/// Writes down what a check of a device usually sees, unless it knows.
pub async fn set_usual(
    conn: &mut PgConnection,
    host: i64,
    name: &str,
    usual: &str,
) -> Result<(), StoreError> {
    sqlx::query!(
        "UPDATE services SET params = params || jsonb_build_object('usual', $3::TEXT)
         WHERE host_id = $1 AND name = $2 AND kind = 'snmp' AND NOT params ? 'usual'",
        host,
        name,
        usual
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}
